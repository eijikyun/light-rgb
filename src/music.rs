//! Lo que está sonando en el PC: qué canción es, según el reproductor, y su ritmo, según el sonido de ese
//! programa. No usa el micrófono, y el sonido se analiza al momento: no se guarda ni sale del equipo.

use std::f32::consts::{PI, TAU};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Franjas del sonido, de grave a agudo.
pub const BANDS: usize = 12;
/// Muestras de cada análisis y las que se avanza entre dos.
const WINDOW: usize = 1024;
const HOP: usize = 512;
/// Análisis que se recuerdan para buscar el ritmo: unos 14 segundos.
const MEMORY: usize = 1280;
/// Ritmos que se buscan, en golpes por minuto.
const SLOWEST: f32 = 65.0;
const FASTEST: f32 = 190.0;
/// Tope de las canciones en las que todos los golpes suenan igual de fuertes.
const FASTEST_CLEAR: f32 = 250.0;
/// Cada cuánto se mira el reproductor.
const LOOK: Duration = Duration::from_millis(1500);

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Track {
    pub title: String,
    pub artist: String,
    /// El título o quien canta apuntan a una canción japonesa o de anime.
    pub japanese: bool,
}

/// El sonido en un instante.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Sound {
    /// Golpes desde que se empezó a escuchar; la parte decimal dice cuánto falta para el siguiente.
    pub beat: f64,
    /// Lo claro que está el ritmo, de 0 a 1.
    pub sure: f32,
    /// Fuerza de cada franja, de 0 a 1, según lo fuerte que ha sonado hace poco.
    pub bands: [f32; BANDS],
    /// Golpe de los graves, de 0 a 1.
    pub bass: f32,
}

/// Quién necesita escuchar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    /// Las luces, si hay un reproductor sonando.
    Lights,
    /// La mascota, si hay un reproductor sonando.
    Pet,
    /// La detección de lluvia, suene lo que suene.
    Rain,
}

struct Heard {
    ear: Ear,
    /// Cuándo llegó el último trozo de sonido.
    at: Instant,
}

#[derive(Default)]
struct Shared {
    needs: Mutex<[bool; 3]>,
    track: Mutex<Option<Track>>,
    /// La música.
    heard: Slot,
    /// Todo lo que suena, para la lluvia.
    around: Slot,
}

type Slot = Arc<Mutex<Option<Heard>>>;

pub struct Listener {
    shared: Arc<Shared>,
    wake: Sender<()>,
}

impl Listener {
    /// Con `live` en falso (pruebas) no se escucha nada.
    pub fn new(live: bool) -> Arc<Self> {
        let (wake, rx) = channel();
        let shared = Arc::<Shared>::default();
        #[cfg(windows)]
        if live {
            let shared = Arc::clone(&shared);
            std::thread::spawn(move || {
                let mut watch = windows_audio::Watch::default();
                // Sin nadie escuchando, el hilo duerme y no queda nada abierto.
                while rx.recv().is_ok() {
                    while shared.needs.lock().unwrap().contains(&true) {
                        watch.look(&shared);
                        if rx.recv_timeout(LOOK) == Err(RecvTimeoutError::Disconnected) {
                            return;
                        }
                    }
                    watch.close(&shared);
                }
            });
        }
        #[cfg(not(windows))]
        let _ = (live, rx);
        Arc::new(Self { shared, wake })
    }

    pub fn need(&self, who: Need, on: bool) {
        let before = std::mem::replace(&mut self.shared.needs.lock().unwrap()[who as usize], on);
        if before != on {
            let _ = self.wake.send(());
        }
    }

    /// Canción que está sonando.
    pub fn track(&self) -> Option<Track> {
        self.shared.track.lock().unwrap().clone()
    }

    /// El sonido dentro de `ahead` segundos, si hay música. Adelantarse compensa lo que tarda en verse.
    pub fn now(&self, ahead: f32) -> Option<Sound> {
        self.shared.track.lock().unwrap().as_ref()?;
        let heard = self.shared.heard.lock().unwrap();
        let heard = heard.as_ref()?;
        let late = heard.at.elapsed().as_secs_f32();
        Some(heard.ear.sound(late, ahead))
    }

    /// Suena un ruido continuo, como el de la lluvia.
    pub fn hiss(&self) -> bool {
        self.shared.around.lock().unwrap().as_ref().is_some_and(|h| h.at.elapsed() < Duration::from_millis(500) && h.ear.hiss())
    }

    /// Hace como que suena algo.
    #[cfg(test)]
    pub fn pretend(&self, track: Option<Track>, ear: Option<Ear>) {
        *self.shared.track.lock().unwrap() = track;
        *self.shared.heard.lock().unwrap() = ear.map(|ear| Heard { ear, at: Instant::now() });
    }
}

/// Analiza el sonido según llega.
pub struct Ear {
    rate: f32,
    /// Lo que aún no llena una ventana.
    rest: Vec<f32>,
    window: Vec<f32>,
    /// Primer punto del espectro de cada franja, y el final de la última.
    edges: [usize; BANDS + 1],
    /// Espectro anterior, para ver qué ha aparecido.
    last: Vec<f32>,
    /// Lo que ha aparecido de golpe en cada análisis: ahí se marcan los golpes.
    onsets: Vec<f32>,
    /// Lo mismo, solo en los graves: el bombo dice cuál de los golpes es el bueno.
    lows: Vec<f32>,
    /// Análisis hechos.
    count: u64,
    loudest: [f32; BANDS],
    bands: [f32; BANDS],
    bass: f32,
    /// Análisis entre dos golpes, y el instante de uno de ellos con su número.
    period: f32,
    anchor: (f64, f64),
    sure: f32,
    /// Lo bien que encaja cada ritmo, sumando lo de hace un rato: un compás raro no lo cambia.
    fits: Vec<f32>,
    /// Lo fuertes que son los golpes de en medio, sumando lo de hace un rato.
    middle: f32,
    /// Media y varianza de la energía en las franjas del siseo, y desde cuándo es continua.
    steady: [(f32, f32); BANDS],
    peaky: f32,
    hiss_for: u32,
}

impl Ear {
    pub fn new(rate: u32) -> Self {
        let rate = rate.max(8000) as f32;
        let bin = |hz: f32| ((hz * WINDOW as f32 / rate).round() as usize).clamp(1, WINDOW / 2);
        let mut edges: [usize; BANDS + 1] = std::array::from_fn(|i| bin(45.0 * (14_000.0f32 / 45.0).powf(i as f32 / BANDS as f32)));
        for i in 1..=BANDS {
            edges[i] = edges[i].max(edges[i - 1] + 1);
        }
        let hops = rate / HOP as f32;
        Self {
            rate,
            rest: Vec::with_capacity(WINDOW * 4),
            window: (0..WINDOW).map(|i| 0.5 - 0.5 * (TAU * i as f32 / WINDOW as f32).cos()).collect(),
            edges,
            last: vec![0.0; WINDOW / 2 + 1],
            onsets: Vec::with_capacity(MEMORY),
            lows: Vec::with_capacity(MEMORY),
            count: 0,
            loudest: [-50.0; BANDS],
            bands: [0.0; BANDS],
            bass: 0.0,
            period: hops * 60.0 / 110.0,
            anchor: (0.0, 0.0),
            sure: 0.0,
            fits: Vec::new(),
            middle: 0.0,
            steady: [(0.0, 0.0); BANDS],
            peaky: 100.0,
            hiss_for: 0,
        }
    }

    fn hops(&self) -> f32 {
        self.rate / HOP as f32
    }

    /// Recibe sonido de un solo canal.
    pub fn feed(&mut self, samples: impl Iterator<Item = f32>) {
        self.rest.extend(samples);
        let mut from = 0;
        while from + WINDOW <= self.rest.len() {
            let mut re: Vec<f32> = self.rest[from..from + WINDOW].iter().zip(&self.window).map(|(s, w)| s * w).collect();
            self.step(&mut re);
            from += HOP;
        }
        self.rest.drain(..from);
    }

    fn step(&mut self, re: &mut [f32]) {
        let mut im = vec![0.0; WINDOW];
        fft(re, &mut im);
        let power: Vec<f32> = (0..=WINDOW / 2).map(|i| (re[i] * re[i] + im[i] * im[i]) / (WINDOW * WINDOW / 16) as f32).collect();
        let hops = self.hops();
        let mut peaky = 0.0f32;
        let mut even = true;
        for b in 0..BANDS {
            let range = &power[self.edges[b]..self.edges[b + 1]];
            let mean = range.iter().sum::<f32>() / range.len() as f32;
            let db = 10.0 * (mean * range.len() as f32 + 1e-12).log10();
            // Lo fuerte que ha sonado hace poco es el tope; baja 3 dB por segundo.
            self.loudest[b] = (self.loudest[b] - 3.0 / hops).max(db).max(-62.0);
            let now = ((db - self.loudest[b] + 24.0) / 24.0).clamp(0.0, 1.0);
            self.bands[b] = now.max(self.bands[b] - 4.5 / hops);
            // Franjas del siseo: de unos 700 Hz a unos 9 kHz.
            if (6..BANDS - 1).contains(&b) {
                let (m, v) = &mut self.steady[b];
                let k = 1.0 / hops;
                *v += ((mean - *m).powi(2) - *v) * k;
                *m += (mean - *m) * k;
                even &= *m > 1e-10 && v.sqrt() < 0.6 * *m;
                peaky = peaky.max(range.iter().fold(0.0f32, |a, p| a.max(*p)) / mean.max(1e-12) / (range.len() as f32).ln().max(1.0));
            }
        }
        let kick = self.bands[0].max(self.bands[1]).max(self.bands[2]);
        self.bass = (kick * kick).max(self.bass - 3.5 / hops);
        // En el ruido, el punto más fuerte cambia todo el rato y no destaca; en una nota, sí.
        self.peaky += (peaky - self.peaky) / hops;
        self.hiss_for = if even && self.peaky < 2.6 { self.hiss_for + 1 } else { 0 };

        // Lo nuevo que aparece, con más peso en los graves, que llevan el ritmo.
        let (mut onset, mut low) = (0.0, 0.0);
        for (i, p) in power.iter().enumerate().take(self.edges[BANDS]).skip(self.edges[0]) {
            let v = (1.0 + 3000.0 * p.sqrt()).ln();
            let weight = if i < self.edges[4] { 3.0 } else { 1.0 } / (1.0 + i as f32 / 40.0);
            let new = (v - self.last[i]).max(0.0);
            onset += new * weight;
            low += if i < self.edges[3] { new } else { 0.0 };
            self.last[i] = v;
        }
        self.push(onset, low);
    }

    fn push(&mut self, onset: f32, low: f32) {
        let hops = self.hops();
        if self.onsets.len() == MEMORY {
            self.onsets.remove(0);
            self.lows.remove(0);
        }
        self.onsets.push(onset);
        self.lows.push(low);
        self.count += 1;
        if self.count % (hops as u64 / 2) == 0 && self.onsets.len() as f32 > hops * 2.5 {
            self.find_beat();
        }
    }

    /// Busca cada cuánto se repiten los golpes y en qué momento caen.
    fn find_beat(&mut self) {
        let hops = self.hops();
        let n = self.onsets.len();
        // Lo que destaca sobre su entorno: un estribillo más fuerte no es un golpe.
        let near = (hops * 0.2) as usize;
        let stand_out = |list: &[f32]| -> (Vec<f32>, f32) {
            let mut sum = vec![0.0; n + 1];
            for i in 0..n {
                sum[i + 1] = sum[i] + list[i];
            }
            let clear: Vec<f32> = (0..n)
                .map(|i| {
                    let (a, b) = (i.saturating_sub(near), (i + near + 1).min(n));
                    (list[i] - (sum[b] - sum[a]) / (b - a) as f32).max(0.0)
                })
                .collect();
            // Un poco suavizado: si no, un ritmo que cae entre dos análisis parece encajar peor.
            let clear: Vec<f32> = (0..n).map(|i| 0.25 * clear[i.saturating_sub(1)] + 0.5 * clear[i] + 0.25 * clear[(i + 1).min(n - 1)]).collect();
            let whole = clear.iter().map(|v| v * v).sum::<f32>();
            (clear, whole)
        };
        let (clear, whole) = stand_out(&self.onsets);
        if whole < 1e-3 {
            self.sure *= 0.7;
            return;
        }
        // Entre dos análisis se reparte: así caben ritmos que no son un número entero.
        let read = |list: &[f32], x: f32| {
            let i = x as usize;
            let get = |i: usize| list.get(i).copied().unwrap_or(0.0);
            get(i) + (get(i + 1) - get(i)) * x.fract()
        };
        let (deep, deep_whole) = stand_out(&self.lows);
        let repeats = |list: &[f32], whole: f32, lag: f32| {
            let last = n as f32 - lag - 1.0;
            let sum: f32 = (0..last.max(0.0) as usize).map(|i| list[i] * read(list, i as f32 + lag)).sum();
            sum / whole.max(1e-3) * n as f32 / last.max(1.0)
        };
        // Los graves aparte: si no, un bombo que cae donde antes había un platillo parece el mismo golpe.
        let alike = |lag: f32| 0.4 * repeats(&clear, whole, lag) + 0.6 * repeats(&deep, deep_whole, lag);
        let (from, to) = (hops * 60.0 / FASTEST, hops * 60.0 / SLOWEST);
        let steps = ((to - from) / 0.5) as usize;
        let score = |lag: f32| {
            // Los compases enteros se repiten más que nada, y descartan los ritmos cruzados (tres contra cuatro).
            let bpm = hops * 60.0 / lag;
            // Entre 85 y 185 no se prefiere ninguno; fuera es más raro.
            let octaves = (bpm / bpm.clamp(85.0, 185.0)).log2();
            let (mut sum, mut all) = (alike(lag), 1.0);
            for (times, weight) in [(2.0, 0.7), (4.0, 0.8), (8.0, 0.8)] {
                if lag * times < n as f32 * 0.7 {
                    sum += weight * alike(lag * times);
                    all += weight;
                }
            }
            sum / all * (-0.5 * (octaves / 0.4).powi(2)).exp()
        };
        let scores: Vec<f32> = (0..=steps).map(|i| score(from + i as f32 * 0.5)).collect();
        self.fits.resize(steps + 1, 0.0);
        self.fits.iter_mut().zip(&scores).for_each(|(f, s)| *f = *f * 0.94 + s);
        let near = |lag: f32| {
            let i = ((lag - from) / 0.5).round() as usize;
            (i.saturating_sub(2)..(i + 3).min(steps + 1)).max_by(|a, b| self.fits[*a].total_cmp(&self.fits[*b]))
        };
        let Some(best) = (0..=steps).max_by(|a, b| self.fits[*a].total_cmp(&self.fits[*b])) else { return };
        // El ritmo que ya se sigue se queda mientras otro no encaje bastante mejor.
        let followed = if self.period < from { self.period * 2.0 } else { self.period };
        let kept = near(followed).filter(|i| self.anchor.0 > 0.0 && self.fits[*i] * 1.12 > self.fits[best]);
        let rough = from + kept.unwrap_or(best) as f32 * 0.5;
        // Una canción muy rápida (mucho Vocaloid pasa de 200) también encaja contando uno de cada dos golpes. Si los de
        // en medio son casi igual de fuertes, es la rápida.
        let half = rough / 2.0;
        let fast = (self.period / half - 1.0).abs() < 0.04 && self.anchor.0 > 0.0;
        let middle = (-2..=2).map(|i| alike(half + i as f32 * 0.25)).fold(0.0, f32::max) / alike(rough).max(1e-3);
        // Hace falta que dure: en una canción normal, un trozo suelto también lo parece.
        self.middle += (middle.min(1.2) - self.middle) * if self.middle > 0.0 { 0.2 } else { 1.0 };
        let allowed = (hops * 60.0 / FASTEST_CLEAR..hops * 60.0 / 140.0).contains(&half);
        let rough = if allowed && self.middle > if fast { 0.75 } else { 0.9 } + if half < hops * 60.0 / 200.0 { 0.05 } else { 0.0 } { half } else { rough };
        let fine = (-6..=6).map(|i| rough + i as f32 * 0.08).map(|l| (alike(l) + alike(l * 2.0) + 2.0 * alike(l * 4.0), l));
        let period = fine.max_by(|a, b| a.0.total_cmp(&b.0)).map_or(rough, |b| b.1);
        let sure = (1.6 * alike(period).max(alike(period * 2.0))).clamp(0.0, 1.0);
        self.sure += (sure - self.sure) * 0.4;

        // Momento de los golpes: el que más destaca, contando más lo último.
        let phases = 48;
        let (one, two) = (whole.sqrt(), deep_whole.sqrt().max(1e-3));
        let fall = hops * 4.0;
        let tooth = |phase: f32| {
            let mut x = n as f32 - 1.0 - phase * period;
            let mut sum = 0.0;
            while x >= 0.0 {
                sum += (read(&clear, x) / one + 2.0 * read(&deep, x) / two) * ((x - n as f32) / fall).exp();
                x -= period;
            }
            sum
        };
        // Entre dos momentos igual de buenos (el primer golpe y el tercero), el que ya se seguía.
        let kept = self.anchor.0 > 0.0 && (period / self.period - 1.0).abs() < 0.04;
        let expected = (self.anchor.1 + (self.count as f64 - self.anchor.0) / self.period as f64).fract() as f32;
        let habit = |p: f32| if kept { 1.0 + 0.2 * (TAU * (p - expected)).cos() } else { 1.0 };
        let phase = (0..phases).map(|i| i as f32 / phases as f32).map(|p| (tooth(p) * habit(p), p)).max_by(|a, b| a.0.total_cmp(&b.0)).map_or(0.0, |b| b.1);
        // El golpe se nota cuando está a mitad de la ventana.
        let hit = self.count as f64 - (phase * period) as f64;

        let same = (period / self.period - 1.0).abs() < 0.04;
        let expected = self.anchor.1 + (hit - self.anchor.0) / self.period as f64;
        let error = expected - expected.round();
        let gain = if same && self.anchor.0 > 0.0 { 0.4 } else { 1.0 };
        self.anchor = (hit, expected.round() + error * (1.0 - gain));
        self.period += (period - self.period) * if same { 0.3 } else { 1.0 };
    }

    /// Han pasado `late` segundos desde el último sonido.
    fn sound(&self, late: f32, ahead: f32) -> Sound {
        let hop = self.count as f64 + ((late.min(20.0) + ahead) * self.hops()) as f64;
        let quiet = (1.0 - (late - 0.1).max(0.0) * 4.0).max(0.0);
        Sound {
            beat: (self.anchor.1 + (hop - self.anchor.0) / self.period as f64).max(0.0),
            sure: self.sure,
            bands: self.bands.map(|b| b * quiet),
            bass: self.bass * quiet,
        }
    }

    /// El mismo ruido sin parar durante unos 4 segundos.
    fn hiss(&self) -> bool {
        self.hiss_for as f32 > 4.0 * self.hops()
    }

    #[cfg(test)]
    fn bpm(&self) -> f32 {
        self.hops() * 60.0 / self.period
    }
}

/// Transformada de Fourier en el sitio; el tamaño es una potencia de dos.
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let bits = n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut half = 1;
    while half < n {
        let (sr, si) = ((PI / half as f32).cos(), -(PI / half as f32).sin());
        for start in (0..n).step_by(half * 2) {
            let (mut wr, mut wi) = (1.0f32, 0.0f32);
            for a in start..start + half {
                let b = a + half;
                let (tr, ti) = (re[b] * wr - im[b] * wi, re[b] * wi + im[b] * wr);
                (re[b], im[b]) = (re[a] - tr, im[a] - ti);
                (re[a], im[a]) = (re[a] + tr, im[a] + ti);
                (wr, wi) = (wr * sr - wi * si, wr * si + wi * sr);
            }
        }
        half *= 2;
    }
}

/// Reproductores: lo que suena en ellos es música.
const PLAYERS: &[&str] = &[
    "spotify", "itunes", "applemusic", "zunemusic", "foobar", "aimp", "winamp", "musicbee", "tidal", "deezer", "amazonmusic",
    "amazon music", "youtube music", "youtubemusic", "youtube-music", "ytmdesktop", "cider", "mediamonkey", "qobuz", "strawberry",
];
/// Páginas de música, tal como salen en el título del navegador.
const SITES: &[&str] = &["youtube music", "spotify", "soundcloud", "deezer", "tidal", "apple music", "amazon music", "bandcamp", "qobuz"];

fn is_page(window: &str) -> bool {
    SITES.iter().any(|s| window.contains(s))
}

/// Si lo que suena es de un reproductor conocido. En un navegador puede ser cualquier vídeo, así que hace falta ver la
/// página; `before` dice que ya se había visto, porque el título solo enseña la pestaña de delante.
fn is_music(app: &str, title: &str, windows: &[(String, u32)], before: bool) -> bool {
    let app = app.to_lowercase();
    if PLAYERS.iter().any(|p| app.contains(p)) {
        return true;
    }
    // Lo que suena está en una ventana que no es de música: YouTube, Twitch…
    let title = title.trim().to_lowercase();
    let other = title.chars().count() > 2 && windows.iter().any(|(w, _)| w.contains(&title) && !is_page(w));
    !other && (before || windows.iter().any(|(w, _)| is_page(w)))
}

/// Proceso principal del programa al que Windows llama `app` («Spotify.exe», «Brave», «MSEdge»…). `list` lleva el
/// número, el padre y el ejecutable de cada proceso.
fn program(app: &str, list: &[(u32, u32, String)]) -> Option<u32> {
    let plain = |s: &str| s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let app = plain(app);
    let name = |exe: &str| plain(exe.to_lowercase().trim_end_matches(".exe"));
    let best = list.iter().map(|p| name(&p.2)).filter(|n| n.len() > 3 && app.contains(n.as_str())).max_by_key(String::len)?;
    let same: Vec<_> = list.iter().filter(|p| name(&p.2) == best).collect();
    // El que abrió a los demás: así entra también el que pone el sonido.
    let roots = same.iter().filter(|p| !same.iter().any(|q| q.0 == p.1));
    roots.max_by_key(|p| same.iter().filter(|q| q.1 == p.0).count()).map(|p| p.0)
}

/// Canción que anuncia el título de una página de música, por si el reproductor no la dice.
fn from_window(windows: &[(String, u32)]) -> Option<String> {
    windows.iter().find_map(|(w, _)| {
        let (song, _) = w.split_once(" | youtube music").or_else(|| w.split_once(" - youtube music"))?;
        Some(song.trim().to_string()).filter(|s| !s.is_empty())
    })
}

/// Gente y series que se escriben con letras latinas. En minúsculas y como palabras enteras.
const ANIME: &[&str] = &[
    "anime", "vocaloid", "hatsune miku", "j-pop", "jpop", "j-rock", "jrock", "city pop", "nightcore", "ghibli", "lisa", "yoasobi", "aimer", "ado",
    "kenshi yonezu", "radwimps", "zutomayo", "king gnu", "official hige dandism", "higedan", "linked horizon", "asian kung-fu generation",
    "spyair", "creepy nuts", "man with a mission", "reona", "claris", "kalafina", "yuki kajiura", "hiroyuki sawano", "sawanohiroyuki[nzk]",
    "joe hisaishi", "vaundy", "fujii kaze", "babymetal", "one ok rock", "mariya takeuchi", "tatsuro yamashita", "miki matsubara", "anri",
    "eve", "milet", "yorushika", "tuyu", "minami", "burnout syndromes", "granrodeo", "unison square garden", "ikimonogakari", "sukima switch",
    "nano ripe", "yui", "myth & roid", "konomi suzuki", "maaya sakamoto", "yoko kanno", "deco*27", "kanaria", "ryokuoushoku shakai",
    "mrs. green apple", "flow", "nico touches the walls", "t.m.revolution", "l'arc-en-ciel", "yoko takahashi", "aina the end", "atarashii gakko!",
    "naruto", "one piece", "bleach", "jujutsu kaisen", "kimetsu no yaiba", "demon slayer", "shingeki no kyojin", "attack on titan",
    "chainsaw man", "oshi no ko", "evangelion", "dragon ball", "death note", "fullmetal alchemist", "hunter x hunter", "my hero academia",
    "boku no hero academia", "sword art online", "tokyo ghoul", "spy x family", "frieren", "haikyuu", "blue lock", "your name", "kimi no na wa",
    "bocchi the rock", "sailor moon", "cowboy bebop", "solo leveling", "dandadan", "re:zero", "konosuba", "mob psycho", "one punch man",
];
/// Nombres cortos que también son palabras corrientes: solo valen si son quien canta.
const ONLY_ARTIST: &[&str] = &["lisa", "ado", "eve", "yui", "flow", "minami", "anri", "tuyu", "aimer", "milet", "reona"];

fn is_japanese(title: &str, artist: &str) -> bool {
    let kana = |c: char| matches!(c, '\u{3041}'..='\u{30FF}' | '\u{31F0}'..='\u{31FF}' | '\u{FF66}'..='\u{FF9D}');
    let kanji = |c: char| matches!(c, '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}');
    let korean = |c: char| matches!(c, '\u{AC00}'..='\u{D7AF}');
    let all = || title.chars().chain(artist.chars());
    if all().any(kana) || (all().any(kanji) && !all().any(korean)) {
        return true;
    }
    let (title, artist) = (title.to_lowercase(), artist.to_lowercase());
    let word = |text: &str, name: &str| {
        text.match_indices(name).any(|(i, _)| {
            let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
            edge(text[..i].chars().next_back()) && edge(text[i + name.len()..].chars().next())
        })
    };
    ANIME.iter().any(|name| {
        if ONLY_ARTIST.contains(name) {
            artist.split([',', '&', '·', '・']).any(|a| a.trim().trim_end_matches(" - topic") == *name)
        } else {
            word(&artist, name) || word(&title, name)
        }
    })
}

#[cfg(windows)]
mod windows_audio {
    use super::*;
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    };

    #[derive(Default)]
    pub struct Watch {
        manager: Option<Manager>,
        /// Programa en el que ya se vio una página de música.
        known: Option<String>,
        /// El programa que suena y su proceso. Se olvida al parar la música, por si se reinicia.
        owner: Option<(String, u32)>,
        /// Solo el programa que pone la música.
        player: Option<Capture>,
        /// Todo lo que suena: para la lluvia de los juegos, o si no se sabe qué programa es.
        mix: Option<Capture>,
    }

    /// Mientras existe, escucha.
    struct Capture {
        from: Source,
        broken: Arc<AtomicBool>,
        _keep: Keep,
    }

    #[derive(PartialEq, Clone, Debug)]
    enum Source {
        Program(u32),
        Speakers(String),
    }

    enum Keep {
        #[allow(dead_code)]
        Stream(cpal::Stream),
        Thread(Arc<AtomicBool>),
    }

    impl Drop for Keep {
        fn drop(&mut self) {
            if let Self::Thread(stop) = self {
                stop.store(true, Ordering::Relaxed);
            }
        }
    }

    /// Deja abierta la captura que hace falta, y ninguna otra.
    fn tune(capture: &mut Option<Capture>, want: Option<Source>, slot: &Slot) {
        let kept = capture.as_ref().is_some_and(|c| Some(&c.from) == want.as_ref() && !c.broken.load(Ordering::Relaxed));
        if kept {
            return;
        }
        if capture.take().is_some() {
            *slot.lock().unwrap() = None;
        }
        *capture = match want {
            Some(Source::Program(pid)) => Some(open_program(pid, slot)),
            Some(Source::Speakers(name)) => open_speakers(name, slot).ok(),
            None => None,
        };
    }

    impl Watch {
        pub fn look(&mut self, shared: &Arc<Shared>) {
            let [lights, pet, rain] = *shared.needs.lock().unwrap();
            let found = if lights || pet { self.playing() } else { None };
            let speakers = || cpal::default_host().default_output_device().and_then(|d| d.name().ok()).map(Source::Speakers);
            let source = found.as_ref().and_then(|(_, pid)| pid.map(Source::Program).or_else(speakers));
            let track = found.map(|f| f.0);
            if track.is_none() {
                self.owner = None;
            }
            {
                let mut now = shared.track.lock().unwrap();
                if *now != track {
                    // Otra canción: el ritmo de la anterior solo estorba.
                    if let Some(h) = shared.heard.lock().unwrap().as_mut() {
                        h.ear = Ear::new(h.ear.rate as u32);
                    }
                    *now = track;
                }
            }
            tune(&mut self.player, source, &shared.heard);
            tune(&mut self.mix, rain.then(speakers).flatten(), &shared.around);
        }

        pub fn close(&mut self, shared: &Shared) {
            *self = Self::default();
            *shared.track.lock().unwrap() = None;
            *shared.heard.lock().unwrap() = None;
            *shared.around.lock().unwrap() = None;
        }

        /// Canción que suena y el proceso que la pone.
        fn playing(&mut self) -> Option<(Track, Option<u32>)> {
            let windows = crate::pet::window_titles();
            let found = self.sessions().map(|sessions| {
                let any = !sessions.is_empty();
                let song = sessions.iter().find_map(|s| self.song(s, &windows));
                (any, song)
            });
            let (app, title, artist) = match found {
                Ok((_, Some(song))) => song,
                // El navegador puede no contarle a Windows lo que suena.
                Ok((false, None)) | Err(_) => (String::new(), from_window(&windows)?, String::new()),
                Ok((true, None)) => return None,
            };
            let japanese = is_japanese(&title, &artist);
            // Firefox no da su nombre: vale el dueño de la ventana con la página.
            let search = || program(&app, &processes()).or_else(|| windows.iter().find(|w| is_page(&w.0)).map(|w| w.1));
            let pid = self.owner.as_ref().filter(|o| o.0 == app).map(|o| o.1).or_else(search);
            self.owner = pid.map(|pid| (app, pid));
            Some((Track { title, artist, japanese }, pid))
        }

        fn sessions(&mut self) -> windows::core::Result<Vec<Session>> {
            if self.manager.is_none() {
                self.manager = Some(Manager::RequestAsync()?.join()?);
            }
            let list = self.manager.as_ref().unwrap().GetSessions().inspect_err(|_| self.manager = None)?;
            Ok(list.into_iter().collect())
        }

        fn song(&mut self, s: &Session, windows: &[(String, u32)]) -> Option<(String, String, String)> {
            let app = s.SourceAppUserModelId().ok()?.to_string();
            if s.GetPlaybackInfo().ok()?.PlaybackStatus().ok()? != Status::Playing {
                return None;
            }
            let info = s.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
            let text = |t: windows::core::Result<windows::core::HSTRING>| t.map(|t| t.to_string()).unwrap_or_default();
            let (title, artist) = (text(info.Title()), text(info.Artist()));
            let before = self.known.as_ref() == Some(&app);
            if !is_music(&app, &title, windows, before) {
                if before {
                    self.known = None;
                }
                return None;
            }
            self.known = Some(app.clone());
            Some((app, title, artist))
        }
    }

    /// Procesos en marcha: número, padre y ejecutable.
    pub fn processes() -> Vec<(u32, u32, String)> {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Diagnostics::ToolHelp::*;
        let mut out = Vec::new();
        unsafe {
            let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
            let mut p = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut more = Process32FirstW(list, &mut p).is_ok();
            while more {
                let len = p.szExeFile.iter().position(|c| *c == 0).unwrap_or(p.szExeFile.len());
                out.push((p.th32ProcessID, p.th32ParentProcessID, String::from_utf16_lossy(&p.szExeFile[..len])));
                more = Process32NextW(list, &mut p).is_ok();
            }
            let _ = CloseHandle(list);
        }
        out
    }

    fn hear(slot: &Slot, mono: impl Iterator<Item = f32>) {
        if let Some(h) = slot.lock().unwrap().as_mut() {
            h.ear.feed(mono);
            h.at = Instant::now();
        }
    }

    /// Escucha todo lo que sale por los altavoces.
    fn open_speakers(name: String, slot: &Slot) -> anyhow::Result<Capture> {
        let device = cpal::default_host().default_output_device().ok_or_else(|| anyhow::anyhow!("sin salida de sonido"))?;
        let config = device.default_output_config()?;
        anyhow::ensure!(config.sample_format() == cpal::SampleFormat::F32, "formato de sonido no admitido");
        let (rate, channels) = (config.sample_rate().0, config.channels().max(1) as usize);
        *slot.lock().unwrap() = Some(Heard { ear: Ear::new(rate), at: Instant::now() });
        let broken = Arc::new(AtomicBool::new(false));
        let (failed, slot) = (Arc::clone(&broken), Arc::clone(slot));
        let stream = device.build_input_stream(
            &config.into(),
            move |data: &[f32], _: &cpal::InputCallbackInfo| hear(&slot, data.chunks(channels).map(|c| c.iter().sum::<f32>() / channels as f32)),
            move |_| failed.store(true, Ordering::Relaxed),
            None,
        )?;
        stream.play()?;
        Ok(Capture { from: Source::Speakers(name), broken, _keep: Keep::Stream(stream) })
    }

    /// Escucha solo ese programa y los procesos que abre.
    fn open_program(pid: u32, slot: &Slot) -> Capture {
        *slot.lock().unwrap() = Some(Heard { ear: Ear::new(program_audio::RATE), at: Instant::now() });
        let (broken, stop) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (failed, stopped, slot) = (Arc::clone(&broken), Arc::clone(&stop), Arc::clone(slot));
        std::thread::spawn(move || {
            let result = program_audio::listen(pid, &stopped, |data| {
                // Tras parar, ese hueco puede ser ya de otra captura.
                if !stopped.load(Ordering::Relaxed) {
                    hear(&slot, data.as_chunks::<2>().0.iter().map(|c| (c[0] + c[1]) / 2.0));
                }
            });
            if result.is_err() {
                failed.store(true, Ordering::Relaxed);
            }
        });
        Capture { from: Source::Program(pid), broken, _keep: Keep::Thread(stop) }
    }
}

/// Captura del sonido de un solo programa (Windows 10 2004 o posterior). cpal no la ofrece.
#[cfg(windows)]
mod program_audio {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{Sender, channel};
    use std::time::Duration;
    use windows::Win32::Media::Audio::*;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};
    use windows::core::{HRESULT, IUnknown, Interface, Ref, Result, implement};

    pub const RATE: u32 = 48_000;
    /// Windows solo guarda unos 30 ms: recogerlo más tarde pierde sonido, y entonces la canción parece más lenta.
    const PAUSE: Duration = Duration::from_millis(12);
    const CONVERT: u32 = 0x8000_0000; // AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
    const FLOAT: u16 = 3; // WAVE_FORMAT_IEEE_FLOAT
    const VT_BLOB: u16 = 65;

    #[implement(IActivateAudioInterfaceCompletionHandler)]
    struct Ready(Mutex<Sender<()>>);

    impl IActivateAudioInterfaceCompletionHandler_Impl for Ready_Impl {
        fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
            let _ = self.0.lock().unwrap().send(());
            Ok(())
        }
    }

    /// Un PROPVARIANT con un bloque de datos dentro.
    #[repr(C)]
    struct Blob {
        kind: u16,
        reserved: [u16; 3],
        size: u32,
        data: *const AUDIOCLIENT_ACTIVATION_PARAMS,
    }

    fn activate(pid: u32) -> anyhow::Result<IAudioClient> {
        let params = AUDIOCLIENT_ACTIVATION_PARAMS {
            ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
            Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
                ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                    TargetProcessId: pid,
                    ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
                },
            },
        };
        let blob = Blob { kind: VT_BLOB, reserved: [0; 3], size: size_of_val(&params) as u32, data: &params };
        let (tx, rx) = channel();
        let ready: IActivateAudioInterfaceCompletionHandler = Ready(Mutex::new(tx)).into();
        unsafe {
            let op = ActivateAudioInterfaceAsync(
                VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
                &IAudioClient::IID,
                Some((&raw const blob).cast()),
                &ready,
            )?;
            // `params` vive hasta aquí, que es lo que tarda en usarse.
            rx.recv_timeout(Duration::from_secs(5))?;
            let (mut code, mut client) = (HRESULT(0), None::<IUnknown>);
            op.GetActivateResult(&mut code, &mut client)?;
            code.ok()?;
            Ok(client.ok_or_else(|| anyhow::anyhow!("sin captura"))?.cast()?)
        }
    }

    /// Entrega el sonido en estéreo hasta que `stop` lo pare.
    pub fn listen(pid: u32, stop: &AtomicBool, mut each: impl FnMut(&[f32])) -> anyhow::Result<()> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            let client = activate(pid)?;
            let format = WAVEFORMATEX {
                wFormatTag: FLOAT,
                nChannels: 2,
                nSamplesPerSec: RATE,
                nAvgBytesPerSec: RATE * 8,
                nBlockAlign: 8,
                wBitsPerSample: 32,
                cbSize: 0,
            };
            let flags = AUDCLNT_STREAMFLAGS_LOOPBACK | CONVERT;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 5_000_000, 0, &format, None)?;
            let capture: IAudioCaptureClient = client.GetService()?;
            // Con el procesador ocupado por un juego también hay que llegar a tiempo.
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
            client.Start()?;
            while !stop.load(Ordering::Relaxed) {
                std::thread::sleep(PAUSE);
                while capture.GetNextPacketSize()? > 0 {
                    let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                    capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                    if frames > 0 && !data.is_null() {
                        let len = frames as usize * 2;
                        if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                            each(&vec![0.0; len]);
                        } else {
                            each(std::slice::from_raw_parts(data.cast(), len));
                        }
                    }
                    capture.ReleaseBuffer(frames)?;
                }
            }
            client.Stop()?;
        }
        Ok(())
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn random(seed: &mut u32) -> f32 {
        *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (*seed >> 8) as f32 / 8_388_608.0 - 1.0
    }

    /// Bombo en cada golpe, platillo entre medias y un acorde detrás.
    pub fn song(bpm: f32, seconds: f32, start: f32) -> Vec<f32> {
        let (mut seed, rate) = (7, 48_000.0);
        (0..(seconds * rate) as usize)
            .map(|i| {
                let t = i as f32 / rate;
                let since = (t - start).rem_euclid(60.0 / bpm);
                let off = (t - start + 30.0 / bpm).rem_euclid(60.0 / bpm);
                let kick = (TAU * (55.0 * since + 6.0 * (1.0 - (-since * 40.0).exp()) / 4.0)).sin() * (-since * 14.0).exp();
                let hat = random(&mut seed) * (-off * 60.0).exp() * 0.25;
                let chord = [220.0, 277.2, 329.6].iter().map(|f| (TAU * f * t).sin()).sum::<f32>() * 0.05;
                0.5 * kick + hat + chord
            })
            .collect()
    }

    pub fn heard(samples: &[f32]) -> Ear {
        let mut ear = Ear::new(48_000);
        samples.chunks(480).for_each(|c| ear.feed(c.iter().copied()));
        ear
    }

    #[test]
    fn encuentra_el_ritmo_y_cuando_cae() {
        for (bpm, start) in [(84.0, 0.2), (100.0, 0.0), (128.0, 0.31), (150.0, 0.1), (174.0, 0.05)] {
            let ear = heard(&song(bpm, 14.0, start));
            let ratio = ear.bpm() / bpm;
            // A veces cuenta uno de cada dos golpes; sigue yendo a compás.
            assert!([1.0, 0.5, 2.0].iter().any(|k| (ratio / k - 1.0).abs() < 0.02), "{bpm}: {}", ear.bpm());
            // Lo que falta para el siguiente golpe que calcula, comparado con el bombo más cercano.
            let next = 14.0 + (1.0 - ear.sound(0.0, 0.0).beat.fract() as f32) * 60.0 / ear.bpm();
            let off = ((next - start) * bpm / 60.0).rem_euclid(1.0);
            let ms = off.min(1.0 - off) * 60_000.0 / bpm;
            assert!(ms < 45.0, "{bpm}: se va {ms} ms");
            assert!(ear.sure > 0.3, "{bpm}: {}", ear.sure);
        }
    }

    #[test]
    fn sigue_canciones_muy_rapidas_sin_acelerar_las_demas() {
        let mut bad = Vec::new();
        for bpm in [84.0, 94.0, 100.0, 110.0, 120.0, 128.0, 150.0, 174.0, 190.0, 200.0, 212.0, 225.0] {
            // Bombo en todos los golpes, y bombo y caja alternos, como en el rock.
            let plain = song(bpm, 14.0, 0.1);
            let (mut seed, each) = (3, 60.0 / bpm);
            let rock: Vec<f32> = (song(bpm / 2.0, 14.0, 0.1).iter().enumerate())
                .map(|(i, v)| {
                    let since = (i as f32 / 48_000.0 - 0.1 - each).rem_euclid(each * 2.0);
                    v + ((TAU * 190.0 * since).sin() * 0.3 + random(&mut seed) * 0.35) * (-since * 22.0).exp()
                })
                .collect();
            for (name, sound) in [("bombo", plain), ("rock", rock)] {
                let ratio = heard(&sound).bpm() / bpm;
                let got = ratio * bpm;
                // Con bombo y caja alternos o por encima de 200, contar uno de cada dos también es ir a compás.
                let half = (name == "rock" && bpm > 140.0 || bpm > 200.0) && (ratio * 2.0 - 1.0).abs() < 0.02;
                if (ratio - 1.0).abs() > 0.02 && !half {
                    bad.push(format!("{name} {bpm}: {got:.1}"));
                }
            }
        }
        assert!(bad.is_empty(), "{bad:?}");
    }

    #[test]
    fn los_graves_marcan_el_golpe() {
        let mut ear = Ear::new(48_000);
        let (mut hit, mut rest) = (0.0f32, 1.0f32);
        for (i, c) in song(120.0, 8.0, 0.0).chunks(480).enumerate() {
            ear.feed(c.iter().copied());
            let since = (i as f32 * 0.01).rem_euclid(0.5);
            if i > 400 {
                if (0.03..0.08).contains(&since) { hit = hit.max(ear.sound(0.0, 0.0).bass) }
                if since > 0.42 { rest = rest.min(ear.sound(0.0, 0.0).bass) }
            }
        }
        assert!(hit > 0.8 && rest < 0.3, "{hit} {rest}");
    }

    #[test]
    fn la_lluvia_es_un_ruido_continuo() {
        let mut seed = 3;
        let mut low = 0.0;
        let rain: Vec<f32> = (0..48_000 * 9).map(|_| { low += (random(&mut seed) - low) * 0.5; 0.08 * low }).collect();
        assert!(heard(&rain).hiss());
        assert!(!heard(&rain[..48_000 * 3]).hiss(), "hay que esperar un poco");
        assert!(!heard(&song(120.0, 9.0, 0.0)).hiss());
        assert!(!heard(&vec![0.0; 48_000 * 9]).hiss());
        // Una voz: ruido que se enciende y se apaga varias veces por segundo.
        let voice: Vec<f32> = rain.iter().enumerate().map(|(i, s)| s * (TAU * 4.0 * i as f32 / 48_000.0).sin().max(0.0)).collect();
        assert!(!heard(&voice).hiss());
        let hum: Vec<f32> = (0..48_000 * 9).map(|i| 0.2 * (TAU * 1000.0 * i as f32 / 48_000.0).sin()).collect();
        assert!(!heard(&hum).hiss());
    }

    #[test]
    fn reconoce_la_musica_y_la_japonesa() {
        let w = |s: &str| vec![(s.to_lowercase(), 1)];
        assert!(is_music("Spotify.exe", "x", &[], false));
        assert!(is_music("Brave", "そのまんま", &w("そのまんま | YouTube Music - Brave"), false));
        assert!(!is_music("Brave", "Receta de pan", &w("Receta de pan - YouTube - Brave"), false));
        assert!(is_music("Brave", "Otra", &w("Documento - Brave"), true), "la pestaña ya no está delante");
        assert!(!is_music("Brave", "Receta de pan", &w("Receta de pan - YouTube - Brave"), true));
        assert!(!is_music("Brave", "Directo de hoy", &w("Directo de hoy - Twitch - Brave"), true), "solo reproductores conocidos");
        assert!(!is_music("Brave", "Tema con disco", &w("Documento - Brave"), false));
        assert_eq!(from_window(&w("Idol - YOASOBI | YouTube Music - Brave")).as_deref(), Some("idol - yoasobi"));
        assert!(is_japanese("そのまんま - As it is", ""));
        assert!(is_japanese("Idol", "YOASOBI"));
        assert!(is_japanese("紅蓮華", "LiSA"));
        assert!(is_japanese("Unravel (Tokyo Ghoul OP)", "Alguien"));
        assert!(is_japanese("Usseewa", "Ado"));
        assert!(!is_japanese("Mona Lisa", "Nat King Cole"));
        assert!(!is_japanese("Go With The Flow", "Queens of the Stone Age"));
        assert!(!is_japanese("다이너마이트 愛", "BTS"));
        assert!(!is_japanese("Despacito", "Luis Fonsi"));
    }

    #[test]
    fn encuentra_el_programa_que_pone_la_musica() {
        let list = [(1, 0, "explorer.exe"), (10, 1, "brave.exe"), (11, 10, "brave.exe"), (12, 10, "brave.exe"), (20, 1, "Discord.exe"),
            (30, 1, "Spotify.exe"), (31, 30, "Spotify.exe"), (40, 1, "YouTube Music.exe"), (50, 99, "brave.exe")];
        let list = list.map(|(pid, parent, exe)| (pid, parent, exe.to_string()));
        assert_eq!(program("Brave", &list), Some(10));
        assert_eq!(program("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", &list), Some(30));
        assert_eq!(program("com.github.th-ch.youtube-music", &list), Some(40));
        assert_eq!(program("308046B0AF4A39CB", &list), None, "Firefox no da su nombre");
        assert_eq!(program("", &list), None);
    }

    /// `cargo test --release separa_los_programas -- --ignored --nocapture`, con música puesta: se oye en su programa y
    /// no en los demás.
    #[test]
    #[cfg(windows)]
    #[ignore = "escucha lo que suena en este PC"]
    fn separa_los_programas() {
        let mut roots = Vec::new();
        for app in ["brave", "spotify", "chrome", "msedge", "discord", "claude", "explorer"] {
            roots.extend(program(app, &windows_audio::processes()).map(|pid| (app, pid)));
        }
        std::thread::scope(|s| {
            for (app, pid) in roots {
                s.spawn(move || {
                    let stop = std::sync::atomic::AtomicBool::new(false);
                    let (start, mut n, mut sum) = (Instant::now(), 0usize, 0.0f64);
                    let end = program_audio::listen(pid, &stop, |d| {
                        n += d.len() / 2;
                        sum += d.iter().map(|v| (*v as f64).powi(2)).sum::<f64>();
                        stop.store(start.elapsed() > Duration::from_secs(4), std::sync::atomic::Ordering::Relaxed);
                    });
                    eprintln!("{app}: {n} muestras, volumen {:.4} {end:?}", (sum / (2 * n).max(1) as f64).sqrt());
                });
            }
            std::thread::sleep(Duration::from_secs(6));
        });
    }

    #[test]
    #[cfg(windows)]
    #[ignore = "graba la curva de golpes"]
    fn graba_golpes() {
        let l = Listener::new(true);
        l.need(Need::Rain, true);
        let (mut out, mut seen) = (String::new(), 0u64);
        for i in 0..std::env::var("SEG").unwrap().parse::<u32>().unwrap() {
            std::thread::sleep(Duration::from_secs(1));
            if let Some(h) = l.shared.around.lock().unwrap().as_ref() {
                let new = (h.ear.count - seen).min(h.ear.onsets.len() as u64) as usize;
                seen = h.ear.count;
                let from = h.ear.onsets.len() - new;
                h.ear.onsets[from..].iter().zip(&h.ear.lows[from..]).for_each(|(a, b)| out += &format!("{a:.3} {b:.3}\n"));
            }
            if i % 10 == 9 {
                std::fs::write(std::env::var("SALIDA").unwrap(), &out).unwrap();
            }
        }
    }

    /// Repite curvas guardadas empezando en varios momentos, y enseña el ritmo cada 3 s.
    #[test]
    #[ignore = "necesita curvas guardadas"]
    fn repite_golpes() {
        let text = std::fs::read_to_string(std::env::var("ENTRADA").unwrap()).unwrap();
        let all: Vec<(f32, f32)> = text.lines().filter_map(|l| l.split_once(' ')).map(|(a, b)| (a.parse().unwrap(), b.parse().unwrap())).collect();
        for start in (0..all.len().saturating_sub(1500)).step_by(700) {
            let mut ear = Ear::new(48_000);
            let mut line = String::new();
            for (i, (a, b)) in all[start..].iter().take(3400).enumerate() {
                ear.push(*a, *b);
                if i % 281 == 280 {
                    line += &format!("{:4.0}", ear.bpm());
                }
            }
            eprintln!("{:3} s:{line}", start * 512 / 48_000);
        }
    }

    /// `cargo test --release no_pierde_el_compas -- --ignored --nocapture`, solo con música puesta: el ritmo del
    /// programa tiene que ser el mismo que el de los altavoces, y no puede faltar sonido.
    #[test]
    #[cfg(windows)]
    #[ignore = "escucha lo que suena en este PC"]
    fn no_pierde_el_compas() {
        let l = Listener::new(true);
        l.need(Need::Pet, true);
        l.need(Need::Rain, true);
        let read = |slot: &Slot| slot.lock().unwrap().as_ref().map(|h| (h.ear.count as f32 / h.ear.hops(), h.ear.bpm(), h.ear.sound(h.at.elapsed().as_secs_f32(), 0.0).beat));
        std::thread::sleep(Duration::from_secs(3));
        let (start, first) = (Instant::now(), read(&l.shared.heard).expect("pon música").0);
        for _ in 0..8 {
            std::thread::sleep(Duration::from_secs(4));
            let (a, b) = (read(&l.shared.heard).unwrap(), read(&l.shared.around).unwrap());
            let off = (a.2 - b.2 + 0.5).rem_euclid(1.0) - 0.5;
            if a.0 < first {
                eprintln!("cambió la canción");
                return;
            }
            let kept = (a.0 - first) / start.elapsed().as_secs_f32();
            eprintln!("llega el {:.1} %, programa {:.1} bpm, altavoces {:.1} bpm, desfase {:.0} ms", kept * 100.0, a.1, b.1, off * 60_000.0 / b.1 as f64);
            assert!(kept > 0.985, "se pierde sonido");
        }
    }

    /// Lo que cuesta mirar el reproductor, que se hace cada segundo y medio.
    #[test]
    #[cfg(windows)]
    #[ignore = "mide, no comprueba"]
    fn cuesta_poco_mirar() {
        let shared = Arc::<Shared>::default();
        shared.needs.lock().unwrap()[Need::Pet as usize] = true;
        let mut watch = windows_audio::Watch::default();
        for _ in 0..4 {
            let t = Instant::now();
            let n = crate::pet::window_titles().len();
            let titles = t.elapsed();
            watch.look(&shared);
            eprintln!("{n} ventanas en {titles:?}, todo en {:?}, suena: {}", t.elapsed(), shared.track.lock().unwrap().is_some());
        }
        let sound = song(120.0, 10.0, 0.0);
        let t = Instant::now();
        heard(&sound);
        eprintln!("analizar 10 s de sonido: {:?}", t.elapsed());
        let l = Listener::new(true);
        l.need(Need::Pet, true);
        std::thread::sleep(Duration::from_secs(2));
        let tsc = || unsafe { std::arch::x86_64::_rdtsc() };
        let (cpu, t) = (crate::protocol::tests::cycles(), tsc());
        std::thread::sleep(Duration::from_secs(15));
        let pct = (crate::protocol::tests::cycles() - cpu) as f64 / (tsc() - t) as f64 * 100.0;
        eprintln!("escuchar: {pct:.2} % de un núcleo, suena: {}", l.now(0.0).is_some());
    }

    /// `cargo test --release oye_la_musica -- --ignored --nocapture`, con música puesta.
    #[test]
    #[ignore = "escucha lo que suena en este PC"]
    fn oye_la_musica() {
        let l = Listener::new(true);
        l.need(Need::Pet, true);
        for i in 0..150 {
            std::thread::sleep(Duration::from_millis(200));
            if let Some(s) = l.now(0.0) {
                let bpm = l.shared.heard.lock().unwrap().as_ref().map(|h| h.ear.bpm());
                let bars: String = s.bands.iter().map(|b| [' ', '.', ':', '|', '#'][(b * 4.0) as usize]).collect();
                eprintln!("{:.1} golpe {:.2} bpm {:.1?} claro {:.2} graves {:.2} [{bars}] japonés {:?}", i as f32 * 0.2, s.beat, bpm, s.sure, s.bass, l.track().map(|t| t.japanese));
            }
        }
        eprintln!("música detectada: {}", l.track().is_some());
    }
}
