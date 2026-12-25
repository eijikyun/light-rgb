//! Hilo que maneja los aparatos RGB. Los efectos que ya trae cada aparato se mandan una vez; los que
//! calcula el programa se envían cuadro a cuadro. Si no hay ninguno de estos, el hilo duerme.

use super::effects::{self, SECTORS, Sectors};
use super::screen::Screen;
use super::fury::{self, Ram};
use super::{Direct, RgbApplyParams, RgbEffect};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

/// 20 cuadros por segundo: el giro se ve continuo porque la luz se reparte entre LEDs vecinos.
const FRAME: Duration = Duration::from_millis(50);
/// Abrir un aparato recorre todos los USB, así que tras un fallo no se insiste.
const RETRY: Duration = Duration::from_secs(30);
/// Un parón así solo ocurre al suspender el equipo, y entonces la placa olvida el modo.
const SUSPENDED: Duration = Duration::from_secs(4);
/// Identificador de la RAM, que va por su cuenta.
const RAM: &str = "fury:smbus";

/// La RAM es lenta: sigue a la pantalla con un solo color y como mucho a este ritmo.
const RAM_STEP: Duration = Duration::from_millis(350);
/// Cambio de color por debajo del cual no merece la pena escribir en la RAM.
const RAM_MIN_CHANGE: u8 = 10;
/// Tras perder la pantalla (bloqueo, cambio de resolución) se espera esto para reabrirla.
const SCREEN_RETRY: Duration = Duration::from_secs(2);

pub type Reply = Result<String, String>;

enum Cmd {
    Apply(String, RgbApplyParams, Sender<Reply>),
    Mood(Option<RgbApplyParams>, Vec<String>),
    Stop { lights_on: bool, done: Sender<()> },
}

pub struct Engine {
    tx: Sender<Cmd>,
    screen: Arc<Mutex<Option<Sectors>>>,
}

impl Engine {
    /// En las pruebas (`live` en falso) nadie atiende las órdenes.
    pub fn new(live: bool) -> Self {
        let (tx, rx) = channel();
        let screen = Arc::default();
        if live {
            let shared = Arc::clone(&screen);
            std::thread::spawn(move || Worker { shared, ..Default::default() }.run(rx));
        }
        Self { tx, screen }
    }

    /// Colores de la pantalla que se están enviando ahora, si alguna luz la sigue.
    pub fn screen(&self) -> Option<Sectors> {
        *self.screen.lock().unwrap()
    }

    pub fn apply(&self, id: &str, params: &RgbApplyParams) -> Reply {
        let (tx, rx) = channel();
        let _ = self.tx.send(Cmd::Apply(id.into(), params.clone(), tx));
        rx.recv().unwrap_or_else(|_| Err("El control RGB no responde".into()))
    }

    /// Luces de la expresión de la mascota en todos los aparatos menos `excluded`; con `None` vuelve cada
    /// uno a lo suyo. No espera a que se aplique.
    pub fn mood(&self, light: Option<RgbApplyParams>, excluded: Vec<String>) {
        let _ = self.tx.send(Cmd::Mood(light, excluded));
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
#[derive(Default)]
struct Follow {
    source: Option<Screen>,
    retry_at: Option<Instant>,
    target: Sectors,
    shown: Sectors,
    odd: bool,
}

impl Follow {
    /// Lee la pantalla uno de cada dos cuadros y se acerca al color leído.
    fn step(&mut self, ease: f32) {
        self.odd = !self.odd;
        if self.odd {
            match &mut self.source {
                Some(s) => match s.read() {
                    Ok(Some(new)) => self.target = new,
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
        }
        for (s, t) in self.shown.iter_mut().flatten().zip(self.target.iter().flatten()) {
            *s += (t - *s) * ease;
        }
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
    shared: Arc<Mutex<Option<Sectors>>>,
    ram: Ram,
    /// Ya se comprobó que no hay RAM con luces.
    no_ram: bool,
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
            match cmd {
                Ok(Cmd::Apply(id, params, reply)) => {
                    let _ = reply.send(self.apply(id, params));
                }
                Ok(Cmd::Mood(light, excluded)) => {
                    match light {
                        // Otra expresión con la misma luz: que siga sin saltos.
                        Some(l) if self.light.as_ref() == Some(&l) => {}
                        Some(l) => self.start_mood(l, &excluded),
                        None => self.end_mood(),
                    }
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
                    next = (next + FRAME).max(now);
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn apply(&mut self, id: String, params: RgbApplyParams) -> Reply {
        self.mood.remove(&id);
        let reply = self.set(id.clone(), params.clone(), true);
        if reply.is_ok() {
            self.base.insert(id, params);
        }
        // Al dejar de seguir la pantalla se suelta la memoria de la tarjeta gráfica.
        if self.base.values().all(|p| p.effect != RgbEffect::Screen) {
            self.follow = None;
            *self.shared.lock().unwrap() = None;
        }
        reply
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
        if params.effect.animated() {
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
            if wait {
                self.no_ram = false;
                self.ram.clear();
                if !fury::present() {
                    return Err("No se detectaron módulos Kingston FURY DDR5".into());
                }
            }
            let slot = Slot { params, direct: None, ram: true, last: Vec::new(), retry_at: Instant::now() };
            if slot.params.drawn_on_ram() {
                self.slots.insert(id, slot);
                return Ok("Efecto animado en marcha".into());
            }
            if slot.params.effect == RgbEffect::Screen {
                self.ram.effect(slot.params.clone());
                self.slots.insert(id, slot);
                return Ok("La RAM sigue la pantalla".into());
            }
            if !wait {
                self.ram.effect(slot.params);
                return Ok(String::new());
            }
            return super::apply_to_device(&id, &slot.params).map_err(|e| e.to_string());
        }
        let reply = super::apply_to_device(&id, &params).map_err(|e| e.to_string());
        if params.effect == RgbEffect::Screen && reply.is_ok() {
            return Err("Este aparato no puede seguir la pantalla".into());
        }
        reply
    }

    fn draw(&mut self, t: f64) {
        let speed = self.slots.values().filter(|s| s.params.effect == RgbEffect::Screen).map(|s| s.params.speed).max();
        if let Some(speed) = speed {
            let follow = self.follow.get_or_insert_default();
            follow.step([0.12, 0.25, 0.5][speed.min(2) as usize]);
            *self.shared.lock().unwrap() = Some(follow.shown);
        }
        let screen = self.follow.as_ref().map_or([[0.0; 3]; SECTORS], |f| f.shown);
        for (id, slot) in &mut self.slots {
            if slot.ram {
                if self.ram.failed() {
                    slot.last.clear();
                    slot.retry_at = Instant::now() + RETRY;
                }
                // Un cuadro nuevo sustituye al que esté esperando; así siempre se manda el último.
                let wait = slot.params.effect == RgbEffect::Screen && self.ram.busy();
                if Instant::now() < slot.retry_at || wait {
                    continue;
                }
                let zone = slot.params.zone.clone();
                if slot.params.effect != RgbEffect::Screen {
                    let (mut leds, level) = effects::ram_frame(&slot.params, &screen, t);
                    leds.push([level; 3]);
                    if leds != slot.last {
                        slot.last.clone_from(&leds);
                        leds.pop();
                        self.ram.leds(zone, leds, level);
                    }
                    continue;
                }
                slot.retry_at = Instant::now() + RAM_STEP;
                let mean = |k: usize| screen.iter().map(|c| c[k]).sum::<f32>() / SECTORS as f32;
                let color = [0, 1, 2].map(|k| (mean(k) * 255.0) as u8);
                let far = |a: &[u8; 3]| a.iter().zip(color).any(|(a, b)| a.abs_diff(b) >= RAM_MIN_CHANGE);
                if slot.last.first().is_none_or(far) {
                    self.ram.color(zone, color);
                    slot.last = vec![color];
                }
                continue;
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
            effects::frame(&slot.params, &screen, t, &mut self.frame);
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

    fn stop(&mut self, lights_on: bool) {
        self.end_mood();
        for (id, mut slot) in std::mem::take(&mut self.slots) {
            if slot.ram && lights_on {
                self.ram.clear();
                if slot.params.painted().is_some() {
                    // El dibujo se queda puesto; solo se espera a que termine lo que estaba escribiendo.
                    fury::present();
                } else {
                    let _ = super::apply_to_device(&id, &slot.params);
                }
            }
            if let Some(mut direct) = slot.direct.take()
                && lights_on
            {
                let _ = direct.leave();
                drop(direct);
                let _ = super::apply_to_device(&id, &slot.params);
            }
        }
        self.follow = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rgb::{RgbEffect, msi::MsiDirect};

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
            assert_eq!(seen, (effect, [255, 40, 0]));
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
            w.apply(BOARD.into(), p).unwrap();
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
        w.apply(BOARD.into(), RgbApplyParams { effect: RgbEffect::Static, brightness: 60, ..Default::default() }).unwrap();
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
