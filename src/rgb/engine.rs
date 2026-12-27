//! Hilo que maneja los aparatos RGB. Los efectos que ya trae cada aparato se mandan una vez; los que
//! calcula el programa se envían cuadro a cuadro. Si no hay ninguno de estos, el hilo duerme.

use super::effects::{self, SECTORS, Sectors};
use super::screen::{Scenes, Screen};
use super::fury::{self, Ram};
use super::{screen, Detect, Direct, RgbApplyParams, RgbEffect, White, balance, default_white, keyboard};
use crate::music::{Listener, Need, Sound};
use crate::system;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

/// 20 cuadros por segundo: el giro se ve continuo porque la luz se reparte entre LEDs vecinos.
const FRAME: Duration = Duration::from_millis(50);
/// Con todas las luces quietas solo se mira si algún aparato se ha desconectado.
const IDLE: Duration = Duration::from_secs(2);
/// Abrir un aparato recorre todos los USB, así que tras un fallo no se insiste.
const RETRY: Duration = Duration::from_secs(30);
/// Si iba bien y se corta, se prueba enseguida una vez.
const REOPEN: Duration = Duration::from_secs(1);
/// Un parón así solo ocurre al suspender el equipo, y entonces la placa olvida el modo.
const SUSPENDED: Duration = Duration::from_secs(4);
/// Identificador de la RAM, que va por su cuenta.
const RAM: &str = "fury:smbus";

/// Lo que tarda la RAM en recorrer dos tercios del camino hacia un color nuevo, en segundos.
const RAM_FADE: f32 = 0.3;
/// Luz, de 255, con la que la RAM cambia de un tono a otro sin que se note.
const DIM: f32 = 16.0;
/// Lo mínimo, de 255, con lo que un LED conserva el tono.
const FAINT: f32 = 3.0;
/// Tras perder la pantalla (bloqueo, cambio de resolución) se espera esto para reabrirla.
const SCREEN_RETRY: Duration = Duration::from_secs(2);

pub type Reply = Result<String, String>;

enum Cmd {
    /// El último dato es falso al arrancar: lo que un aparato guarda por sí mismo no se vuelve a escribir.
    Apply(String, RgbApplyParams, Sender<Reply>, bool),
    Mood(Option<RgbApplyParams>, Vec<String>),
    /// Blanco de un aparato y si hay que enseñarlo para ajustarlo a ojo.
    White(String, White, bool),
    Detect(Detect),
    Stop { lights_on: bool, done: Sender<()> },
}

pub struct Engine {
    tx: Sender<Cmd>,
    screen: Shown,
}

/// Lo que siguen las luces ahora y si es la música.
type Shown = Arc<Mutex<Option<(Sectors, bool)>>>;

impl Engine {
    /// En las pruebas (`live` en falso) nadie atiende las órdenes.
    pub fn new(live: bool, music: Arc<Listener>) -> Self {
        let (tx, rx) = channel();
        let screen = Shown::default();
        if live {
            let shared = Arc::clone(&screen);
            std::thread::spawn(move || Worker { shared, music: Some(music), ..Default::default() }.run(rx));
        }
        Self { tx, screen }
    }

    /// Colores que se están enviando ahora, si alguna luz sigue la pantalla, y si son los de la música.
    pub fn screen(&self) -> Option<(Sectors, bool)> {
        *self.screen.lock().unwrap()
    }

    pub fn apply(&self, id: &str, params: &RgbApplyParams) -> Reply {
        self.ask(id, params, true)
    }

    /// Recupera al arrancar lo que había puesto.
    pub fn restore(&self, id: &str, params: &RgbApplyParams) -> Reply {
        self.ask(id, params, false)
    }

    fn ask(&self, id: &str, params: &RgbApplyParams, save: bool) -> Reply {
        let (tx, rx) = channel();
        let _ = self.tx.send(Cmd::Apply(id.into(), params.clone(), tx, save));
        rx.recv().unwrap_or_else(|_| Err("El control RGB no responde".into()))
    }

    /// Luces de la expresión de la mascota en todos los aparatos menos `excluded`; con `None` vuelve cada
    /// uno a lo suyo. No espera a que se aplique.
    pub fn mood(&self, light: Option<RgbApplyParams>, excluded: Vec<String>) {
        let _ = self.tx.send(Cmd::Mood(light, excluded));
    }

    /// Corrige el blanco de un aparato. Con `show` se queda en blanco para verlo; sin él vuelve a su efecto.
    pub fn white(&self, id: &str, white: White, show: bool) {
        let _ = self.tx.send(Cmd::White(id.into(), white, show));
    }

    /// Qué reconoce el modo pantalla.
    pub fn detect(&self, what: Detect) {
        let _ = self.tx.send(Cmd::Detect(what));
    }

    /// Deja de animar. Con `lights_on` pasa cada aparato a un efecto propio parecido, para que las
    /// luces no se queden congeladas al cerrar el programa.
    pub fn stop(&self, lights_on: bool) {
        let (done, rx) = channel();
        let _ = self.tx.send(Cmd::Stop { lights_on, done });
        let _ = rx.recv_timeout(Duration::from_secs(3));
    }
}

struct Slot {
    params: RgbApplyParams,
    direct: Option<Box<dyn Direct>>,
    /// La RAM no admite `Direct`: se le encarga lo que cambia y tarda lo que necesite.
    ram: bool,
    last: Vec<[u8; 3]>,
    retry_at: Instant,
}

/// Lectura de la pantalla con los cambios suavizados.
struct Follow {
    source: Option<Screen>,
    retry_at: Option<Instant>,
    target: Sectors,
    shown: Sectors,
    odd: bool,
    scenes: Scenes,
    start: Instant,
    rain_until: f32,
}

impl Default for Follow {
    fn default() -> Self {
        Self { source: None, retry_at: None, target: effects::DARK, shown: effects::DARK, odd: false, scenes: Scenes::default(), start: Instant::now(), rain_until: 0.0 }
    }

}

impl Follow {
    /// Pide la pantalla uno de cada dos cuadros, la recoge en el siguiente y se acerca al color leído.
    fn step(&mut self, ease: f32, detect: Detect, hiss: bool) {
        self.odd = !self.odd;
        let t = self.start.elapsed().as_secs_f32();
        match &mut self.source {
            Some(s) => match s.read(self.odd) {
                Ok(Some((new, seen))) => {
                    self.target = new;
                    if self.scenes.see(&seen, t) && detect.lightning {
                        // Un rayo: destello inmediato que se va con el suavizado. La RAM no llega a tiempo.
                        self.shown[..SECTORS].fill([0.9; 3]);
                    }
                }
                Ok(None) => {}
                Err(_) => {
                    self.source = None;
                    self.retry_at = Some(Instant::now() + SCREEN_RETRY);
                }
            },
            None if self.retry_at.is_none_or(|t| Instant::now() >= t) => {
                self.source = Screen::open().ok();
                self.retry_at = Some(Instant::now() + SCREEN_RETRY);
            }
            None => {}
        }
        let siren = (detect.sirens && self.scenes.siren(t)).then(|| screen::siren(t));
        if hiss && self.scenes.gloomy() {
            self.rain_until = t + 5.0;
        }
        let ease = if siren.is_some() { 0.7 } else { ease };
        let target = siren.as_ref().unwrap_or(&self.target);
        for (i, (s, t)) in self.shown.iter_mut().zip(target).enumerate() {
            // La RAM ya tarda lo suyo en cambiar: un color de paso solo le haría perder tiempo.
            let ease = if i < SECTORS { ease } else { 1.0 };
            s.iter_mut().zip(t).for_each(|(s, t)| *s += (t - *s) * ease);
        }
    }
}

impl Follow {
    /// Lo que enseñan las luces, con la lluvia encima si llueve en la escena.
    fn look(&self) -> Sectors {
        let t = self.start.elapsed();
        if t.as_secs_f32() < self.rain_until { effects::rain(&self.shown, t.as_secs_f64()) } else { self.shown }
    }
}

fn peak(c: &[f32]) -> f32 {
    c[0].max(c[1]).max(c[2])
}

/// El color con el brillo ya aplicado, sin que cambie de tono. Con el brillo al 4 % solo quedan unos diez
/// escalones por color y redondear cada uno por su lado convierte un gris en verde: se busca el escalón cercano que
/// mejor conserva la proporción. Con 1 o 2 de 255 solo luce bien el rojo, así que o llega a `FAINT` o se apaga.
fn dimmed(c: [u8; 3], brightness: u8) -> [u8; 3] {
    let top = c.into_iter().max().unwrap_or(0) as f32;
    let want = top * brightness.min(100) as f32 / 100.0;
    if want < 0.5 * FAINT {
        return [0; 3];
    }
    let part = c.map(|v| v as f32 / top);
    let first = want.round().max(FAINT);
    let miss = |n: f32| part.iter().map(|p| (p * n - (p * n).round()).abs() / n).fold(0.0, f32::max) + 0.15 * (n - first) / first;
    let n = (first as u32..=(first * 1.4).ceil().min(255.0) as u32)
        .map(|n| n as f32)
        .min_by(|a, b| miss(*a).total_cmp(&miss(*b)))
        .unwrap_or(first);
    part.map(|p| (p * n).round() as u8)
}

/// Color fijo que tiene la RAM y hacia el que va, con el brillo como cuarto dato.
struct Fade {
    zone: Option<String>,
    shown: [f32; 4],
    at: Instant,
}

impl Fade {
    fn new(zone: Option<String>, shown: [u8; 4]) -> Self {
        Self { zone, shown: shown.map(f32::from), at: Instant::now() }
    }

    fn bytes(&self) -> [u8; 4] {
        self.shown.map(|v| v.round() as u8)
    }

    /// Entre dos colores vivos distintos, la mezcla pasa por otro que no es ninguno (del naranja al azul, un
    /// rosa).
    fn clashes(&self, to: &[f32; 4]) -> bool {
        let tint = |c: &[f32]| {
            let mean = c[..3].iter().sum::<f32>() / 3.0;
            let t = [c[0] - mean, c[1] - mean, c[2] - mean];
            let len = t.iter().map(|v| v * v).sum::<f32>().sqrt();
            (t.map(|v| v / len.max(0.001)), len > 0.45 * peak(c))
        };
        let ((a, vivid_a), (b, vivid_b)) = (tint(&self.shown), tint(to));
        vivid_a && vivid_b && a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>() < 0.75
    }

    /// Un paso hacia `to`. Devuelve lo que hay que mandar, si cambia algo.
    fn step(&mut self, to: [u8; 4], fade: f32) -> Option<[u8; 4]> {
        let before = self.bytes();
        // Tras un rato quieta no se da de golpe todo el salto.
        let dt = self.at.elapsed().as_secs_f32().min(0.15);
        self.at = Instant::now();
        let to = to.map(f32::from);
        let (mut goal, mut fade) = (to, fade);
        if self.clashes(&to) {
            // Se atenúa con su propio color y, casi apagada, vuelve a subir con el nuevo.
            let low = peak(&self.shown) / peak(&to).max(1.0);
            if peak(&self.shown) <= DIM {
                (0..3).for_each(|k| self.shown[k] = to[k] * low);
            } else {
                goal[..3].fill(0.0);
                fade = fade.min(0.2);
            }
        }
        let ease = 1.0 - (-dt / fade).exp();
        for (s, t) in self.shown.iter_mut().zip(goal) {
            *s = if (t - *s).abs() < 2.0 { t } else { *s + (t - *s) * ease };
        }
        Some(self.bytes()).filter(|b| *b != before)
    }
}

#[derive(Default)]
struct Worker {
    slots: BTreeMap<String, Slot>,
    /// Lo que eligió el usuario para cada aparato.
    base: BTreeMap<String, RgbApplyParams>,
    /// Aparatos que ahora llevan la luz de la mascota.
    mood: BTreeSet<String>,
    /// Conexiones sin usar que se guardan para no recorrer los USB en cada expresión.
    parked: BTreeMap<String, Box<dyn Direct>>,
    frame: Vec<[u8; 3]>,
    /// Solo existe mientras alguna luz sigue a la pantalla.
    follow: Option<Box<Follow>>,
    shared: Shown,
    detect: Detect,
    music: Option<Arc<Listener>>,
    /// Tono de la canción que suena.
    tune: (String, f32),
    /// Hay algo a pantalla completa, y cuándo se miró.
    full: Option<(Instant, bool)>,
    ram: Ram,
    /// Ya se comprobó que no hay RAM con luces.
    no_ram: bool,
    /// La RAM está en un color fijo y se puede pasar a otro poco a poco.
    fade: Option<Fade>,
    white: BTreeMap<String, White>,
    /// Lo que tiene guardado el teclado debajo de un efecto en vivo.
    backdrop: Option<keyboard::Saved>,
    /// Luz de la mascota que está puesta.
    light: Option<RgbApplyParams>,
}

impl Worker {
    fn run(mut self, rx: Receiver<Cmd>) {
        let start = Instant::now();
        let mut next = start;
        loop {
            let cmd = if !self.slots.is_empty() {
                rx.recv_timeout(next.saturating_duration_since(Instant::now()))
            } else {
                rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
            };
            if cmd.is_ok() {
                next = next.min(Instant::now() + FRAME);
            }
            match cmd {
                Ok(Cmd::Apply(id, params, reply, save)) => {
                    let _ = reply.send(self.apply(id, params, save));
                }
                Ok(Cmd::Mood(light, excluded)) => {
                    match light {
                        // Otra expresión con la misma luz: que siga sin saltos.
                        Some(l) if self.light.as_ref() == Some(&l) => {}
                        Some(l) => self.start_mood(l, &excluded),
                        None => self.end_mood(),
                    }
                }
                Ok(Cmd::White(id, white, show)) => self.set_white(id, white, show),
                Ok(Cmd::Detect(what)) => {
                    self.detect = what;
                    self.listen();
                }
                Ok(Cmd::Stop { lights_on, done }) => {
                    self.stop(lights_on);
                    let _ = done.send(());
                }
                Err(RecvTimeoutError::Timeout) => {
                    let now = Instant::now();
                    if now.saturating_duration_since(next) > SUSPENDED {
                        self.slots.values_mut().for_each(|s| s.direct = None);
                    }
                    self.draw((now - start).as_secs_f64());
                    next = (next + if self.at_rest() { IDLE } else { FRAME }).max(now);
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn apply(&mut self, id: String, params: RgbApplyParams, save: bool) -> Reply {
        self.mood.remove(&id);
        let reply = self.keep(&id, &params, save).unwrap_or_else(|| {
            if save && keyboard::is(&id) {
                self.save_backdrop(&id, &params);
            }
            self.set(id.clone(), params.clone(), true)
        });
        if reply.is_ok() {
            self.base.insert(id, params);
        }
        // Al dejar de seguir la pantalla se suelta la memoria de la tarjeta gráfica.
        if self.base.values().all(|p| p.effect != RgbEffect::Screen) {
            self.follow = None;
            *self.shared.lock().unwrap() = None;
        }
        self.listen();
        reply
    }

    fn balanced(&self, id: &str, params: &RgbApplyParams) -> RgbApplyParams {
        params.balanced(self.white.get(id).copied().unwrap_or(default_white(id)))
    }

    /// Deja al teclado con un efecto que hace él solo. Sin `save` ya lo tiene guardado y basta con soltarlo.
    /// `None` si no es un teclado o hay que mandárselo en vivo.
    fn keep(&mut self, id: &str, params: &RgbApplyParams, save: bool) -> Option<Reply> {
        let white = self.white.get(id).copied().unwrap_or(default_white(id));
        let saved = keyboard::is(id).then(|| keyboard::saved(params, white))??;
        let open = self.slots.remove(id).and_then(|s| s.direct).or_else(|| self.parked.remove(id));
        if save {
            self.backdrop = None;
            drop(open);
            return Some(keyboard::save(&saved).map(|()| "Guardado en el teclado".into()).map_err(|e| e.to_string()));
        }
        if let Some(mut direct) = open {
            // Tarda unos segundos en volver a lo guardado: mientras, se ve ya parecido.
            effects::keyboard_frame(params, &effects::DARK, 0.0, &mut self.frame);
            self.frame.iter_mut().for_each(|c| *c = balance(*c, white));
            let _ = direct.send(&self.frame);
        }
        Some(Ok(String::new()))
    }

    /// Solo se escribe si cambia: tarda cerca de un segundo.
    fn save_backdrop(&mut self, id: &str, params: &RgbApplyParams) {
        let white = self.white.get(id).copied().unwrap_or(default_white(id));
        let backdrop = keyboard::backdrop(params, white);
        if backdrop == self.backdrop {
            return;
        }
        drop(self.slots.remove(id));
        drop(self.parked.remove(id));
        self.backdrop = backdrop.filter(|b| keyboard::save(b).is_ok());
    }

    fn set_white(&mut self, id: String, white: White, show: bool) {
        self.white.insert(id.clone(), white);
        let base = self.base.get(&id).cloned();
        let params = if show {
            let (zone, brightness) = base.map_or((None, 60), |b| (b.zone, b.brightness.max(30)));
            RgbApplyParams { zone, brightness, effect: RgbEffect::Static, r: 255, g: 255, b: 255, ..Default::default() }
        } else if let Some(base) = base {
            if self.keep(&id, &base, true).is_some() {
                return;
            }
            base
        } else {
            return;
        };
        let _ = self.set(id, params, false);
    }

    /// Color fijo que le toca a la RAM, con su blanco corregido.
    fn ram_target(&self, params: &RgbApplyParams) -> [u8; 4] {
        let p = self.balanced(RAM, params);
        [p.r, p.g, p.b, p.brightness.min(100)]
    }

    /// Pone la RAM en un color fijo, sin transición.
    fn ram_solid(&mut self, params: &RgbApplyParams, look: [u8; 4]) -> RgbApplyParams {
        let [r, g, b, brightness] = look;
        self.fade = Some(Fade::new(params.zone.clone(), look));
        RgbApplyParams { zone: params.zone.clone(), effect: RgbEffect::Static, r, g, b, brightness, ..Default::default() }
    }

    fn start_mood(&mut self, light: RgbApplyParams, excluded: &[String]) {
        // La mascota puede usar la RAM aunque nunca se le haya puesto un efecto: al acabar se apaga.
        if !self.base.contains_key(RAM) && !self.no_ram && !excluded.iter().any(|id| id == RAM) {
            self.no_ram = !fury::present();
            self.ram.clear();
            if !self.no_ram {
                self.base.insert(RAM.into(), RgbApplyParams { effect: RgbEffect::Off, ..Default::default() });
            }
        }
        for (id, base) in self.base.clone() {
            if excluded.contains(&id) {
                continue;
            }
            // La zona, el brillo y los LEDs son los que eligió el usuario.
            let params = RgbApplyParams { effect: light.effect, r: light.r, g: light.g, b: light.b, color2: light.color2, speed: light.speed, custom: None, ..base };
            if self.set(id.clone(), params, false).is_ok() {
                self.mood.insert(id);
            }
        }
        self.light = Some(light);
    }

    fn end_mood(&mut self) {
        self.light = None;
        for id in std::mem::take(&mut self.mood) {
            let Some(base) = self.base.get(&id).cloned() else { continue };
            if self.keep(&id, &base, false).is_some() {
                continue;
            }
            if !base.effect.animated()
                && let Some(mut direct) = self.slots.remove(&id).and_then(|s| s.direct)
            {
                let restored = direct.leave().unwrap_or(false);
                self.parked.insert(id.clone(), direct);
                if restored {
                    continue;
                }
            }
            let _ = self.set(id, base, false);
        }
    }

    /// Con `wait` en falso, la RAM se pone al día por su cuenta y no se sabe si lo consigue.
    fn set(&mut self, id: String, params: RgbApplyParams, wait: bool) -> Reply {
        // Se reutiliza la conexión abierta: así cambiar de efecto no vuelve a recorrer los USB.
        let open = self.slots.remove(&id).and_then(|s| s.direct).or_else(|| self.parked.remove(&id));
        // Aquí el teclado va siempre en vivo; lo que puede guardar pasa antes por `keep`.
        if params.effect.animated() || keyboard::is(&id) {
            let direct = match open {
                Some(d) => Some(d),
                None => super::open_direct(&id).map_err(|e| e.to_string())?,
            };
            if let Some(mut direct) = direct {
                direct.enter(params.zone.as_deref()).map_err(|e| e.to_string())?;
                let slot = Slot { params, direct: Some(direct), ram: false, last: Vec::new(), retry_at: Instant::now() };
                self.slots.insert(id, slot);
                return Ok("Efecto animado en marcha".into());
            }
        } else if let Some(mut direct) = open {
            let _ = direct.leave();
        }
        if id == RAM {
            // Con algo a medias o fallido no se sabe qué color tiene.
            let pending = wait && self.ram.busy();
            if self.ram.failed() || pending {
                self.fade = None;
            }
            if wait {
                self.no_ram = false;
                self.ram.clear();
                if !fury::present() {
                    return Err("No se detectaron módulos Kingston FURY DDR5".into());
                }
            }
            let slot = Slot { params, direct: None, ram: true, last: Vec::new(), retry_at: Instant::now() };
            let solid = slot.params.effect == RgbEffect::Static;
            if solid && self.fade.as_ref().is_some_and(|f| f.zone == slot.params.zone) {
                self.slots.insert(id, slot);
                return Ok("La RAM cambia de color".into());
            }
            self.fade = None;
            if slot.params.drawn_on_ram() {
                self.slots.insert(id, slot);
                return Ok("Efecto animado en marcha".into());
            }
            let look = self.ram_target(&slot.params);
            let params = if solid { self.ram_solid(&slot.params, look) } else { self.balanced(&id, &slot.params) };
            if !wait {
                self.ram.effect(params);
                return Ok(String::new());
            }
            return super::apply_to_device(&id, &params).map_err(|e| {
                self.fade = None;
                e.to_string()
            });
        }
        let reply = super::apply_to_device(&id, &self.balanced(&id, &params)).map_err(|e| e.to_string());
        if params.effect == RgbEffect::Screen && reply.is_ok() {
            return Err("Este aparato no puede seguir la pantalla".into());
        }
        reply
    }

    /// Pide escuchar solo lo que hace falta ahora.
    fn listen(&mut self) {
        let Some(music) = &self.music else { return };
        let uses = |effect| self.slots.values().any(|s| s.params.effect == effect);
        let (screen, full) = (uses(RgbEffect::Screen), self.full.is_some_and(|f| f.1));
        music.need(Need::Lights, uses(RgbEffect::Music) || screen && self.detect.music);
        music.need(Need::Rain, screen && full && self.detect.rain);
    }

    /// El sonido, si las luces deben seguirlo. Con un juego a pantalla completa manda la pantalla, aunque haya música.
    fn heard(&mut self) -> Option<Sound> {
        if !self.slots.values().any(|s| matches!(s.params.effect, RgbEffect::Screen | RgbEffect::Music)) {
            return None;
        }
        if self.full.is_none_or(|f| f.0.elapsed() > Duration::from_secs(1)) {
            let full = system::fullscreen();
            let changed = self.full.is_none_or(|f| f.1 != full);
            self.full = Some((Instant::now(), full));
            if changed {
                self.listen();
            }
        }
        let music = self.music.as_ref()?;
        let sound = music.now(0.02)?;
        let title = music.track()?.title;
        if title != self.tune.0 {
            let mix = title.bytes().fold(0x811C_9DC5u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193));
            self.tune = (title, (mix >> 8) as f32 / 0x0100_0000 as f32);
        }
        Some(sound)
    }

    fn draw(&mut self, t: f64) {
        let sound = self.heard();
        // Si la mascota pide música y ya no suena, las luces se quedan con un pulso suave.
        let quiet = || Sound { beat: t * 1.5, bands: [0.25; SECTORS], bass: 0.3, ..Default::default() };
        let tune = effects::music(&sound.unwrap_or_else(quiet), self.tune.1);
        let bass = sound.unwrap_or_else(quiet).bass;
        let dance = sound.is_some() && self.detect.music && !self.full.is_some_and(|f| f.1);
        let speed = self.slots.values().filter(|s| s.params.effect == RgbEffect::Screen).map(|s| s.params.speed).max();
        if let Some(speed) = speed {
            let hiss = self.detect.rain && self.music.as_ref().is_some_and(|m| m.hiss());
            let follow = self.follow.get_or_insert_default();
            // Unos 600, 300 y 140 ms. Más deprisa, en un juego parpadea.
            follow.step([0.08, 0.16, 0.3][speed.min(2) as usize], self.detect, hiss);
            *self.shared.lock().unwrap() = Some(if dance { (tune, true) } else { (follow.look(), false) });
        }
        let screen = self.follow.as_ref().map_or(effects::DARK, |f| f.look());
        self.draw_ram(if dance { &tune } else { &screen }, &tune, dance, bass, t);
        for (id, slot) in &mut self.slots {
            if slot.ram {
                continue;
            }
            let white = self.white.get(id).copied().unwrap_or(default_white(id));
            if slot.direct.as_ref().is_some_and(|d| !d.alive()) {
                slot.direct = None;
                slot.retry_at = Instant::now() + REOPEN;
            }
            if slot.direct.is_none() {
                if Instant::now() < slot.retry_at {
                    continue;
                }
                slot.retry_at = Instant::now() + RETRY;
                slot.last.clear();
                slot.direct = super::open_direct(id).ok().flatten();
                if slot.direct.as_mut().is_some_and(|d| d.enter(slot.params.zone.as_deref()).is_err()) {
                    slot.direct = None;
                }
            }
            let Some(direct) = &mut slot.direct else { continue };
            // Siguiendo la pantalla, el brillo se aplica al final para no perder el tono.
            let effect = if dance && slot.params.effect == RgbEffect::Screen { RgbEffect::Music } else { slot.params.effect };
            let follows = matches!(effect, RgbEffect::Screen | RgbEffect::Music);
            let screen = if effect == RgbEffect::Music { &tune } else { &screen };
            let full = RgbApplyParams { effect, leds: slot.params.leds, brightness: 100, ..Default::default() };
            let params = if follows { &full } else { &slot.params };
            if keyboard::is(id) {
                effects::keyboard_frame(params, screen, t, &mut self.frame);
            } else {
                effects::frame(params, screen, t, &mut self.frame);
            }
            self.frame.iter_mut().for_each(|c| *c = balance(*c, white));
            if follows {
                self.frame.iter_mut().for_each(|c| *c = dimmed(*c, slot.params.brightness));
            }
            if self.frame != slot.last {
                if direct.send(&self.frame).is_err() {
                    slot.direct = None;
                    slot.retry_at = Instant::now() + RETRY;
                    continue;
                }
                slot.last.clone_from(&self.frame);
            }
        }
    }

    /// Todo lo que hay puesto está quieto y ya se mandó.
    fn at_rest(&self) -> bool {
        self.slots.values().all(|s| s.params.still() && (s.ram || s.direct.is_some()) && !s.last.is_empty())
    }

    /// `bass` lleva el ritmo en la RAM: su brillo es un solo dato y le da tiempo a seguirlo.
    fn draw_ram(&mut self, screen: &Sectors, tune: &Sectors, dance: bool, bass: f32, t: f64) {
        let Some(mut slot) = self.slots.remove(RAM) else { return };
        if self.ram.failed() {
            slot.last.clear();
            slot.retry_at = Instant::now() + RETRY;
            self.fade = None;
        }
        if Instant::now() < slot.retry_at {
            self.slots.insert(RAM.into(), slot);
            return;
        }
        let zone = slot.params.zone.clone();
        if slot.params.drawn_on_ram() {
            let music = slot.params.effect == RgbEffect::Music || dance && slot.params.effect == RgbEffect::Screen;
            let follows = music || slot.params.effect == RgbEffect::Screen;
            let full = RgbApplyParams { effect: RgbEffect::Screen, brightness: 100, ..Default::default() };
            let (mut leds, mut level) = effects::ram_frame(if follows { &full } else { &slot.params }, if music { tune } else { screen }, t);
            if music {
                // En cinco escalones, para no mandar cambios que no se ven.
                level = 20 + 20 * (4.0 * bass).round() as u8;
            }
            let white = self.white.get(RAM).copied().unwrap_or(default_white(RAM));
            leds.iter_mut().for_each(|c| *c = balance(*c, white));
            if follows {
                // Escribir cada color de cada LED le lleva 16 ms: los cambios que casi no se notan se saltan.
                let coarse = |v: u8| v - v % (v / 16).max(1);
                leds.iter_mut().for_each(|c| *c = dimmed(*c, slot.params.brightness).map(coarse));
            }
            leds.push([level; 3]);
            // Un cuadro nuevo sustituye al que esté esperando; así siempre se manda el último.
            if leds != slot.last {
                slot.last.clone_from(&leds);
                leds.pop();
                if follows {
                    self.ram.follow(zone, leds, level);
                } else {
                    self.ram.leds(zone, leds, level);
                }
            }
        } else if !self.ram.busy() {
            let to = self.ram_target(&slot.params);
            if let Some(f) = &mut self.fade {
                if let Some([r, g, b, brightness]) = f.step(to, RAM_FADE) {
                    self.ram.color(zone, [r, g, b], brightness);
                } else if f.bytes() == to {
                    // Ya está en su color: no hace falta seguir.
                    return;
                }
            } else {
                // Falló y toca volver a empezar.
                let first = self.ram_solid(&slot.params, to);
                self.ram.effect(first);
            }
        }
        self.slots.insert(RAM.into(), slot);
    }

    fn stop(&mut self, lights_on: bool) {
        self.end_mood();
        for (id, mut slot) in std::mem::take(&mut self.slots) {
            if slot.ram && lights_on {
                self.ram.clear();
                if slot.params.painted().is_some() {
                    // El dibujo se queda puesto; solo se espera a que termine lo que estaba escribiendo.
                    fury::present();
                } else {
                    let _ = super::apply_to_device(&id, &self.balanced(&id, &slot.params));
                }
            }
            if let Some(mut direct) = slot.direct.take()
                && lights_on
            {
                let _ = direct.leave();
                drop(direct);
                // El teclado vuelve solo a lo que tiene guardado.
                if !keyboard::is(&id) {
                    let _ = super::apply_to_device(&id, &self.balanced(&id, &slot.params));
                }
            }
        }
        self.follow = None;
        self.listen();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rgb::{RgbEffect, msi::MsiDirect};

    #[test]
    fn la_ram_pasa_de_un_color_a_otro_sin_saltos() {
        let mut f = Fade::new(None, [250, 90, 0, 35]);
        let (mut before, mut steps) = (f.bytes(), 0);
        while f.bytes() != [0, 0, 250, 80] {
            f.at = Instant::now() - Duration::from_millis(90);
            let now = f.step([0, 0, 250, 80], RAM_FADE).unwrap_or(before);
            assert!(now[0] <= before[0].max(20) && now[2].saturating_sub(before[2]) < 110, "{before:?} -> {now:?}");
            assert!(now[0] < 20 || now[2] < 20, "por el medio no sale rosa: {now:?}");
            (before, steps) = (now, steps + 1);
            assert!(steps < 30);
        }
        assert!(steps > 8, "{steps} pasos");
        assert_eq!(f.step([0, 0, 250, 80], RAM_FADE), None, "ya no se le manda nada");
        // Hacia el blanco no hace falta apagarse.
        for _ in 0..30 {
            f.at = Instant::now() - Duration::from_millis(90);
            assert!(f.step([250, 225, 125, 80], RAM_FADE).is_none_or(|c| c[0].max(c[2]) > 90));
        }
        assert_eq!(f.bytes(), [250, 225, 125, 80]);
    }

    #[test]
    fn con_poco_brillo_no_cambia_el_tono() {
        assert_eq!(dimmed([200, 100, 50], 100), [200, 100, 50]);
        assert_eq!(dimmed([10, 9, 5], 4), [0; 3]);
        assert_eq!(dimmed([50, 59, 54], 4), [3, 4, 4], "un gris muy bajo no se queda en rojo");
        // Un blanco corregido y un naranja, a cualquier altura de la subida.
        for color in [[255, 230, 128], [255, 90, 0], [30, 90, 255]] {
            for level in 20..=100u32 {
                let c = color.map(|v: u32| (v * level / 100) as u8);
                let out = dimmed(c, 4);
                let (top, was) = (*out.iter().max().unwrap(), *c.iter().max().unwrap() as f32);
                assert!(top == 0 || top >= 3);
                if top == 0 {
                    continue;
                }
                assert!(top as f32 <= (was * 0.04).max(3.0) * 1.4 + 1.0, "{c:?} -> {out:?}");
                for k in 0..3 {
                    let (a, b) = (out[k] as f32 / top as f32, c[k] as f32 / was);
                    assert!((a - b).abs() < 0.2, "{c:?} -> {out:?}");
                }
            }
        }
    }

    #[test]
    fn un_color_fijo_se_manda_una_vez() {
        struct Fake(Arc<Mutex<u32>>);
        impl Direct for Fake {
            fn enter(&mut self, _: Option<&str>) -> anyhow::Result<()> {
                Ok(())
            }
            fn leave(&mut self) -> anyhow::Result<bool> {
                Ok(false)
            }
            fn send(&mut self, _: &[[u8; 3]]) -> anyhow::Result<()> {
                *self.0.lock().unwrap() += 1;
                Ok(())
            }
        }
        let sent = Arc::new(Mutex::new(0));
        let mut w = Worker::default();
        let mut run = |effect| {
            *sent.lock().unwrap() = 0;
            let params = RgbApplyParams { effect, ..Default::default() };
            let direct: Option<Box<dyn Direct>> = Some(Box::new(Fake(Arc::clone(&sent))));
            w.slots.insert("aula:0c45:800a".into(), Slot { params, direct, ram: false, last: Vec::new(), retry_at: Instant::now() });
            assert!(!w.at_rest(), "falta mandarlo");
            (0..50).for_each(|i| w.draw(i as f64 * 0.05));
            (*sent.lock().unwrap(), w.at_rest())
        };
        assert_eq!(run(RgbEffect::Static), (1, true));
        assert_eq!(run(RgbEffect::Off), (1, true));
        assert_eq!(run(RgbEffect::Rainbow), (50, false));
    }

    fn cpu() -> Duration {
        use windows::Win32::{Foundation::FILETIME, System::Threading::*};
        let mut t = [FILETIME::default(); 4];
        let [a, b, k, u] = &mut t;
        unsafe { GetProcessTimes(GetCurrentProcess(), a, b, k, u) }.unwrap();
        let ns = |f: FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) * 100;
        Duration::from_nanos(ns(t[2]) + ns(t[3]))
    }

    /// La mascota toma la RAM sin efecto previo y luego la deja apagada. Necesita permisos de administrador.
    #[test]
    #[ignore = "cambia las luces de la RAM de este PC"]
    fn la_mascota_usa_la_ram() {
        let mut w = Worker::default();
        let look = |w: &Worker| {
            std::thread::sleep(Duration::from_millis(100));
            while w.ram.busy() {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(!w.ram.failed());
            let s = fury::read_current_state().expect("la RAM se sigue identificando");
            (s.effect, s.color())
        };
        let mut out = String::new();
        let light = |effect| RgbApplyParams { effect, r: 255, g: 40, b: 0, brightness: 60, ..Default::default() };
        for effect in [RgbEffect::Static, RgbEffect::Breathing] {
            w.start_mood(light(effect), &["msi:0db0:0076".into()]);
            assert!(w.mood.contains(RAM));
            let seen = look(&w);
            out += &format!("{effect:?}: {seen:?}\n");
            assert_eq!(seen, (effect, balance([255, 40, 0], default_white(RAM))));
        }
        for effect in [RgbEffect::Fill, RgbEffect::Heartbeat, RgbEffect::Bounce] {
            w.start_mood(light(effect), &["msi:0db0:0076".into()]);
            let (start, mut sent) = (Instant::now(), 0);
            while start.elapsed() < Duration::from_secs(6) {
                let before = w.slots[RAM].last.clone();
                w.draw(start.elapsed().as_secs_f64());
                sent += (w.slots[RAM].last != before) as u32;
                std::thread::sleep(FRAME);
            }
            out += &format!("{effect:?}: {:.1} cambios por segundo\n", sent as f32 / 6.0);
        }
        // De un color fijo a otro, poco a poco y sin quedarse a medias.
        w.start_mood(light(RgbEffect::Static), &["msi:0db0:0076".into()]);
        look(&w);
        w.start_mood(RgbApplyParams { r: 0, g: 40, b: 255, ..light(RgbEffect::Static) }, &["msi:0db0:0076".into()]);
        let (start, mut path) = (Instant::now(), Vec::new());
        while w.slots.contains_key(RAM) && start.elapsed() < Duration::from_secs(8) {
            w.draw(0.0);
            let now = w.fade.as_ref().unwrap().bytes();
            if path.last() != Some(&now) {
                path.push(now);
            }
            std::thread::sleep(FRAME);
        }
        out += &format!("transición: {} pasos en {:.1} s: {path:?}\n", path.len(), start.elapsed().as_secs_f32());
        assert!(path.iter().all(|c| c[0] < 20 || c[2] < 20), "por el medio no sale rosa: {path:?}");
        assert_eq!(look(&w), (RgbEffect::Static, balance([0, 40, 255], default_white(RAM))));
        w.end_mood();
        let seen = look(&w);
        out += &format!("al acabar: {seen:?}\n");
        std::fs::write(std::env::var("SALIDA").unwrap(), &out).unwrap();
        assert_eq!(seen.0, RgbEffect::Off);
    }

    /// Prueba dos efectos en los ventiladores de una placa MSI y la deja como estaba.
    #[test]
    #[ignore = "cambia las luces de este PC"]
    fn efectos_en_la_placa() {
        const BOARD: &str = "msi:0db0:0076";
        let before = MsiDirect::open(BOARD).unwrap().config().unwrap();
        let mut w = Worker::default();
        for effect in [RgbEffect::Spin, RgbEffect::Screen] {
            let p = RgbApplyParams { effect, brightness: 60, ..Default::default() };
            w.apply(BOARD.into(), p, true).unwrap();
            w.draw(0.0);
            let (start, used) = (Instant::now(), cpu());
            for i in 0..160 {
                w.draw(start.elapsed().as_secs_f64());
                assert!(w.slots[BOARD].direct.is_some(), "la placa rechazó el cuadro {i}");
                std::thread::sleep((FRAME * (i + 1)).saturating_sub(start.elapsed()));
            }
            let share = (cpu() - used).as_secs_f64() / start.elapsed().as_secs_f64() * 100.0;
            eprintln!("{effect:?}: {share:.2} % de un núcleo");
        }
        let shown = w.follow.as_ref().unwrap().shown;
        // La mascota toma las luces y las devuelve sin volver a abrir la placa.
        w.apply(BOARD.into(), RgbApplyParams { effect: RgbEffect::Static, brightness: 60, ..Default::default() }, true).unwrap();
        let fixed = MsiDirect::open(BOARD).unwrap().raw_config().unwrap();
        for _ in 0..2 {
            w.start_mood(RgbApplyParams { effect: RgbEffect::DoubleSpin, r: 255, ..Default::default() }, &[RAM.into()]);
            assert_eq!(w.slots[BOARD].params.brightness, 60);
            w.draw(1.0);
            w.end_mood();
            assert!(w.slots.is_empty() && w.parked.contains_key(BOARD));
            assert_eq!(MsiDirect::open(BOARD).unwrap().raw_config().unwrap(), fixed);
        }
        w.start_mood(RgbApplyParams::default(), &[BOARD.into(), RAM.into()]);
        assert!(w.mood.is_empty(), "excluida");
        MsiDirect::open(BOARD).unwrap().restore(&before);
        eprintln!("pantalla: {:.2?}", shown);
        assert_eq!(MsiDirect::open(BOARD).unwrap().raw_config().unwrap(), before);
    }
}
