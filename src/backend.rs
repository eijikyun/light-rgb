//! Estado y operaciones de la aplicación. La interfaz pide trabajo con métodos que vuelven
//! enseguida; el resultado llega como `UiEvent`. Nada de aquí depende de la ventana, así que la
//! mascota, la voz y los recordatorios siguen funcionando con la aplicación en la bandeja.

use crate::calendar;
use crate::config::{CalendarConfig, PetConfig, PetLayout, SavedLcd, SavedProfile, UiPrefs, UserPreset, lcd_pause_marker, save_profile};
use crate::lcd_guard::{LcdGuard, MAX_FAILURES, PAUSED_LABEL};
use crate::media::{MonitorInfo, get_monitors, hold_static_image, play_gif, play_video, stream_monitor};
use crate::pet::{self, PetChatReply, PetController, PetEmotion, ask_pet_ai, run_pet_loop};
use crate::music::Listener;
use crate::hid::{UsbDevice, UsbError};
use crate::protocol::{DeviceInfo, FrameFormat, ThermalrightLcd, generate_test_pattern, prepare_image_for_panel, FitMode};
use crate::rgb::{self, CustomEffect, engine::Engine, keyboard::{Smoothness, Strips}, RgbApplyParams, RgbDeviceInfo, RgbEffect};
use crate::system;
use crate::tts::{self, Tts};
use crate::vdd::{self, VddStatus};
use crate::voice::{self, VoiceController, VoiceCtx};
use eframe::UserEvent;
use eframe::egui::{Context, ViewportId};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use winit::event_loop::EventLoopProxy;

/// Para qué se eligió un archivo en el diálogo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickTarget {
    Media,
    KeyboardScreen,
    ActionSprite,
    ActionExe,
    NewPetAvatar,
    NewPetSprite,
    PetAvatar,
}

pub enum UiEvent {
    Log { msg: String, error: bool },
    Feedback { msg: String, error: bool },
    LcdConnected(Option<DeviceInfo>),
    Live(Option<String>),
    Vdd(VddStatus),
    Monitors { list: Vec<MonitorInfo>, select_secondary: bool },
    VddIdle,
    RgbDevices(Vec<RgbDeviceInfo>),
    RgbStates(HashMap<String, RgbApplyParams>),
    Autostart(bool),
    RefreshDone,
    Presets { list: Vec<UserPreset>, active: Option<String> },
    PresetApplied(Box<UserPreset>),
    Mics(Vec<String>),
    Voices(Vec<(String, String)>),
    VoiceLevel(u32),
    VoiceState { listening: bool, status: String },
    Chat { text: String, user: bool },
    ChatBusy(bool),
    Calendar(CalendarConfig),
    CalendarNote { msg: String, needs_client: bool, done: bool },
    Picked(PickTarget, String),
    /// Parte enviada a la pantalla del teclado, de 0 a 1; `None` al acabar.
    KeyboardScreen(Option<f32>),
    Usb(Vec<UsbDevice>),
}

/// Avisa a la ventana si está abierta y, si no, al bucle de la bandeja.
struct Wake {
    window: Option<Context>,
    tray: Option<EventLoopProxy<UserEvent>>,
}

#[derive(Clone)]
pub struct EventSink {
    tx: Sender<UiEvent>,
    wake: Arc<Mutex<Wake>>,
}

impl EventSink {
    pub fn new(tx: Sender<UiEvent>, tray: Option<EventLoopProxy<UserEvent>>) -> Self {
        Self { tx, wake: Arc::new(Mutex::new(Wake { window: None, tray })) }
    }

    pub fn set_window(&self, ctx: Option<Context>) {
        self.wake.lock().unwrap().window = ctx;
    }

    pub fn wake(&self) {
        let wake = self.wake.lock().unwrap();
        if let Some(ctx) = &wake.window {
            ctx.request_repaint();
        } else if let Some(tray) = &wake.tray {
            let when = Instant::now();
            let _ = tray.send_event(UserEvent::RequestRepaint { viewport_id: ViewportId::ROOT, when, cumulative_pass_nr: 0 });
        }
    }

    pub fn send(&self, ev: UiEvent) {
        let _ = self.tx.send(ev);
        self.wake();
    }

    pub fn log(&self, msg: impl Into<String>, error: bool) {
        self.send(UiEvent::Log { msg: msg.into(), error });
    }

    pub fn feedback(&self, res: Result<String, String>) {
        let (msg, error) = match res {
            Ok(m) => (m, false),
            Err(m) => (m, true),
        };
        self.send(UiEvent::Feedback { msg, error });
    }
}

struct ActiveLcdTask {
    running: Arc<AtomicBool>,
    handle: JoinHandle<()>,
    label: &'static str,
}

type Job = Box<dyn FnOnce(&Arc<Backend>) + Send>;

pub struct Backend {
    lcd_task: Mutex<Option<ActiveLcdTask>>,
    lcd_guard: LcdGuard,
    profile: Mutex<SavedProfile>,
    pub pet: Arc<PetController>,
    voice: VoiceController,
    tts: Tts,
    pub events: EventSink,
    rgb: Engine,
    pub music: Arc<Listener>,
    /// Órdenes de hardware y perfil, en orden y de una en una.
    jobs: Sender<Job>,
    /// Órdenes de voz; van aparte porque pueden esperar a una transcripción.
    voice_jobs: Sender<Job>,
    /// Tareas largas en marcha.
    busy: AtomicUsize,
    /// Cuenta las órdenes a las tiras del teclado: una nueva deja sin efecto la que esté esperando.
    strips_turn: AtomicUsize,
    /// Citas ya avisadas.
    pub notified: Mutex<HashSet<String>>,
    /// En `false` (pruebas) no se toca hardware, disco ni red.
    pub live: bool,
}

pub fn lcd_label(cfg: &SavedLcd) -> &'static str {
    match cfg {
        SavedLcd::Image { .. } => "Imagen",
        SavedLcd::Gif { .. } => "GIF",
        SavedLcd::Video { .. } => "Video",
        SavedLcd::Monitor { .. } => "Mini monitor",
        SavedLcd::Pet { .. } => "Mascota",
    }
}

/// Tiempo sin fallos para dar por buena la conexión.
const STABLE: Duration = Duration::from_secs(60);

/// Espera entre reintentos: 1, 2, 4, 8, 16 y 30 s. Buscar la pantalla recorre todos los
/// aparatos USB, así que con una conexión inestable insistir molesta al teclado y al ratón.
fn retry_delay(failures: u32) -> Duration {
    Duration::from_secs((1u64 << failures.clamp(1, 6).saturating_sub(1)).min(30))
}

fn open_lcd() -> anyhow::Result<ThermalrightLcd> {
    let lcd = ThermalrightLcd::open()?;
    let _ = lcd.handshake();
    Ok(lcd)
}

/// Luz de cada expresión. En reposo no hay: manda la iluminación del usuario.
fn mood_light(emotion: PetEmotion) -> Option<RgbApplyParams> {
    use RgbEffect::*;
    let (effect, main, second, speed) = match emotion {
        PetEmotion::Sleep => return None,
        PetEmotion::Happy => (Wave, [255, 190, 0], [255, 80, 0], 1),
        PetEmotion::Curious => (Bounce, [0, 255, 120], [0; 3], 1),
        PetEmotion::Surprised => (Twinkle, [255, 255, 255], [0, 200, 255], 2),
        PetEmotion::Thinking => (Spin, [140, 60, 255], [0; 3], 0),
        PetEmotion::Love => (Heartbeat, [255, 20, 110], [0; 3], 1),
        PetEmotion::Sad => (Wave, [0, 60, 255], [0, 10, 50], 0),
        PetEmotion::Angry => (DoubleSpin, [255, 0, 0], [255, 45, 0], 2),
        PetEmotion::Minecraft => (Wave, [50, 200, 40], [120, 60, 15], 0),
        PetEmotion::Gaming => (RainbowSpin, [255, 0, 0], [0; 3], 1),
        PetEmotion::Music => (Music, [255; 3], [0; 3], 1),
    };
    let mut light = RgbApplyParams { effect, color2: second, speed, ..Default::default() };
    light.set_color(main);
    Some(light)
}

impl Backend {
    pub fn new(events: EventSink, profile: SavedProfile, live: bool) -> Arc<Self> {
        let (jobs, jobs_rx) = channel::<Job>();
        let (voice_jobs, voice_rx) = channel::<Job>();
        let music = Listener::new(live);
        let backend = Arc::new(Self {
            lcd_task: Mutex::new(None),
            lcd_guard: LcdGuard::new(if live { lcd_pause_marker() } else { None }),
            pet: Arc::new(PetController::new(&profile.pet, Arc::clone(&music))),
            profile: Mutex::new(profile),
            voice: VoiceController::new(),
            tts: Tts::default(),
            events,
            rgb: Engine::new(live, Arc::clone(&music)),
            music,
            jobs,
            voice_jobs,
            busy: AtomicUsize::new(0),
            strips_turn: AtomicUsize::new(0),
            notified: Mutex::default(),
            live,
        });
        if live {
            let b = Arc::downgrade(&backend);
            backend.pet.on_shown(move |emotion| {
                if let Some(b) = b.upgrade() {
                    b.light_mood(emotion);
                }
            });
            for rx in [jobs_rx, voice_rx] {
                let b = backend.clone();
                std::thread::spawn(move || {
                    for job in rx {
                        job(&b);
                    }
                });
            }
        }
        backend
    }

    fn job(&self, f: impl FnOnce(&Arc<Backend>) + Send + 'static) {
        let _ = self.jobs.send(Box::new(f));
    }

    fn voice_job(&self, f: impl FnOnce(&Arc<Backend>) + Send + 'static) {
        let _ = self.voice_jobs.send(Box::new(f));
    }

    /// Tareas largas (red, instaladores, diálogos) en su propio hilo.
    fn detached(self: &Arc<Self>, f: impl FnOnce(&Arc<Backend>) + Send + 'static) {
        if self.live {
            let b = self.clone();
            b.busy.fetch_add(1, Ordering::SeqCst);
            std::thread::spawn(move || {
                f(&b);
                b.busy.fetch_sub(1, Ordering::SeqCst);
            });
        }
    }

    pub fn profile(&self) -> SavedProfile {
        self.profile.lock().unwrap().clone()
    }

    fn edit_profile<R>(&self, f: impl FnOnce(&mut SavedProfile) -> R) -> R {
        let mut prof = self.profile.lock().unwrap();
        let out = f(&mut prof);
        if self.live {
            save_profile(&prof);
        }
        out
    }

    /// Restaura lo último aplicado y arranca la voz y los recordatorios.
    pub fn start(self: &Arc<Self>) {
        self.lcd_guard.resume(&self.events);
        self.job(|b| {
            let prof = b.profile();
            b.rgb.detect(prof.rgb_detect);
            for (id, white) in &prof.rgb_white {
                b.rgb.white(id, *white, false);
            }
            if let Some(lcd) = prof.lcd {
                let _ = b.start_lcd(lcd);
            }
            b.restore_rgb(&prof.rgb, false);
        });
        let pet = self.profile().pet;
        if pet.voice_wake && !pet.no_ai {
            self.set_voice_hotkey(true);
        }
        let b = self.clone();
        std::thread::spawn(move || b.calendar_reminders());
    }

    /// Nada a medias: se puede pasar el trabajo a otra copia del programa.
    pub fn idle(&self) -> bool {
        self.busy.load(Ordering::SeqCst) == 0
            && !self.voice.is_recording()
            && !self.pet.is_listening()
            && !self.tts.playing()
    }

    /// Suelta el hardware, llama a `f` y termina el programa. Si `f` falla, todo sigue como estaba.
    pub fn finish_with(&self, f: impl FnOnce() -> std::io::Result<()>) -> std::io::Result<()> {
        let (ready, is_ready) = channel();
        let (resume, resumed) = channel::<()>();
        self.job(move |b| {
            // Va en la cola del hardware para no cortar una escritura en la RAM.
            b.stop_current();
            b.rgb.stop(false);
            let _ = ready.send(());
            if resumed.recv().is_ok() {
                let prof = b.profile();
                if let Some(lcd) = prof.lcd {
                    let _ = b.start_lcd(lcd);
                }
                b.restore_rgb(&prof.rgb, false);
            }
        });
        let _ = is_ready.recv();
        f().inspect_err(|_| {
            let _ = resume.send(());
        })?;
        std::process::exit(0)
    }

    /// Lo que solo hace falta para enseñar la ventana. En la bandeja no se carga.
    pub fn load_window_data(self: &Arc<Self>) {
        self.refresh();
        self.refresh_mics();
        self.detached(|b| b.events.send(UiEvent::Voices(tts::list_voices())));
    }

    /// Pone en las luces la expresión de la mascota; en reposo vuelve la iluminación normal.
    fn light_mood(&self, emotion: PetEmotion) {
        let (on, excluded) = {
            let p = self.profile.lock().unwrap();
            (p.pet.rgb_control, p.pet.rgb_excluded.clone())
        };
        self.rgb.mood(mood_light(emotion).filter(|_| on), excluded);
    }

    /// Con `save`, los aparatos que guardan el efecto por sí mismos lo vuelven a guardar.
    fn restore_rgb(&self, states: &HashMap<String, RgbApplyParams>, save: bool) {
        for (id, params) in states {
            if let Err(e) = if save { self.rgb.apply(id, params) } else { self.rgb.restore(id, params) } {
                self.events.log(format!("{id}: {e}"), true);
            }
        }
    }

    /// Al salir del todo: la pantalla se suelta y las luces siguen con un efecto del propio aparato.
    pub fn quit(&self) {
        self.stop_current();
        self.rgb.stop(true);
    }

    /* ---------------------------- Pantalla LCD ---------------------------- */

    pub fn stop_current(&self) {
        if let Some(task) = self.lcd_task.lock().unwrap().take() {
            task.running.store(false, Ordering::SeqCst);
            let _ = task.handle.join();
            self.rgb.mood(None, Vec::new());
        }
    }

    fn spawn_lcd<F>(&self, label: &'static str, mut job: F)
    where
        F: FnMut(&ThermalrightLcd, Arc<AtomicBool>) -> anyhow::Result<()> + Send + 'static,
    {
        self.stop_current();
        let running = Arc::new(AtomicBool::new(true));
        let flag = running.clone();
        let events = self.events.clone();
        let guard = self.lcd_guard.clone();
        let handle = std::thread::spawn(move || {
            let mut failures = 0u32;
            let mut told = false;
            let mut was_connected = false;
            let mut was_paused = false;
            while flag.load(Ordering::SeqCst) {
                if guard.paused() {
                    was_paused = true;
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                }
                if std::mem::take(&mut was_paused) {
                    (failures, told) = (0, false);
                    events.send(UiEvent::Live(Some(label.into())));
                }
                let opened = open_lcd();
                let since = Instant::now();
                let connected = opened.is_ok();
                was_connected |= connected;
                if connected && told {
                    events.log("Pantalla LCD USB conectada de nuevo.", false);
                    told = false;
                }
                let Err(err) = opened.and_then(|lcd| job(&lcd, flag.clone())) else { break };
                if !flag.load(Ordering::SeqCst) {
                    break;
                }
                failures = if connected && since.elapsed() >= STABLE { 1 } else { failures + 1 };
                // Un archivo dañado o un monitor que ya no existe no son culpa de la conexión.
                let lost = !connected || err.chain().any(|c| c.is::<UsbError>());
                if failures == MAX_FAILURES && was_connected && lost && guard.pause(&events) {
                    continue;
                }
                let wait = retry_delay(failures);
                if !told {
                    events.log(format!("Se perdió la pantalla LCD. Reintento en {} s. {err:#}", wait.as_secs()), true);
                    told = true;
                }
                let until = Instant::now() + wait;
                while flag.load(Ordering::SeqCst) && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        });
        *self.lcd_task.lock().unwrap() = Some(ActiveLcdTask { running, handle, label });
    }

    fn start_lcd(&self, cfg: SavedLcd) -> Result<(), String> {
        let label = lcd_label(&cfg);
        if let SavedLcd::Image { path, .. } | SavedLcd::Gif { path, .. } | SavedLcd::Video { path, .. } = &cfg {
            if !PathBuf::from(path).exists() {
                return Err(format!("No existe el archivo: {path}"));
            }
        }
        match cfg {
            SavedLcd::Image { path, width, height, transform } => self.spawn_lcd(label, move |lcd, running| {
                let raw = image::open(&path)?;
                let filter = image::imageops::FilterType::Lanczos3;
                let img = prepare_image_for_panel(&raw, width, height, &transform, filter);
                hold_static_image(lcd, &img, width, height, FrameFormat::Rgb565, running)
            }),
            SavedLcd::Gif { path, width, height, transform, speed } => self.spawn_lcd(label, move |lcd, running| {
                play_gif(lcd, path.as_ref(), width, height, transform, FrameFormat::Rgb565, speed, running)
            }),
            SavedLcd::Video { path, width, height, rotate, fps, loop_video } => {
                self.spawn_lcd(label, move |lcd, running| {
                    play_video(lcd, path.as_ref(), width, height, rotate, fps, loop_video, running)
                })
            }
            SavedLcd::Monitor { monitor_index, width, height, rotate, fps, crop } => {
                self.spawn_lcd(label, move |lcd, running| {
                    stream_monitor(lcd, monitor_index, width, height, rotate, fps, crop, running)
                })
            }
            SavedLcd::Pet { width, height, rotate } => {
                let pet = self.pet.clone();
                self.spawn_lcd(label, move |lcd, running| {
                    run_pet_loop(lcd, pet.clone(), width, height, rotate, running)
                })
            }
        }
        Ok(())
    }

    pub fn apply_lcd(&self, cfg: SavedLcd, done: &'static str) {
        self.job(move |b| {
            let label = lcd_label(&cfg);
            let res = b.start_lcd(cfg.clone());
            if res.is_ok() {
                b.edit_profile(|p| p.lcd = Some(cfg));
                b.events.send(UiEvent::Live(Some(label.into())));
            }
            b.events.feedback(res.map(|_| done.into()));
        });
    }

    pub fn test_pattern(&self, width: u16, height: u16) {
        self.job(move |b| {
            let label = "Patrón de prueba";
            b.spawn_lcd(label, move |lcd, running| {
                let img = generate_test_pattern(width as u32, height as u32);
                hold_static_image(lcd, &img, width, height, FrameFormat::Rgb565, running)
            });
            b.events.send(UiEvent::Live(Some(label.into())));
            b.events.feedback(Ok("Patrón de prueba enviado.".into()));
        });
    }

    pub fn stop_lcd(&self) {
        self.job(|b| {
            b.stop_current();
            b.edit_profile(|p| p.lcd = None);
            b.events.send(UiEvent::Live(None));
            b.events.feedback(Ok("Transmisión detenida.".into()));
        });
    }

    fn active_label(&self) -> Option<&'static str> {
        let mut guard = self.lcd_task.lock().unwrap();
        if guard.as_ref().is_some_and(|t| t.handle.is_finished()) {
            guard.take();
        }
        guard.as_ref().map(|t| t.label)
    }

    /* ------------------------------ Hardware ------------------------------ */

    pub fn refresh(&self) {
        self.job(|b| {
            // Con una transmisión activa la pantalla está ocupada: no se vuelve a abrir.
            if b.lcd_guard.paused() {
                b.events.send(UiEvent::Live(Some(PAUSED_LABEL.into())));
                b.events.log("Pantalla LCD en pausa hasta que cierres el juego.", false);
            } else if let Some(label) = b.active_label() {
                b.events.send(UiEvent::Live(Some(label.into())));
                b.events.log("Pantalla LCD USB conectada.", false);
            } else {
                match ThermalrightLcd::open().and_then(|lcd| lcd.handshake()) {
                    Ok(info) => {
                        b.events.send(UiEvent::LcdConnected(Some(info)));
                        b.events.log("Pantalla LCD USB conectada.", false);
                    }
                    Err(e) => {
                        b.events.send(UiEvent::LcdConnected(None));
                        b.events.log(e.to_string(), true);
                    }
                }
            }

            b.send_vdd_and_monitors(false);

            let devices = rgb::discover_all();
            b.events.log(format!("Detectados {} dispositivos RGB nativos.", devices.len()), false);
            b.events.send(UiEvent::RgbDevices(devices));
            b.events.send(UiEvent::RgbStates(b.rgb_states()));
            b.events.send(UiEvent::Autostart(system::autostart_enabled()));
            b.events.send(UiEvent::RefreshDone);
        });
    }

    fn send_vdd_and_monitors(&self, select_secondary: bool) {
        self.events.send(UiEvent::Vdd(vdd::get_vdd_status()));
        if let Ok(list) = get_monitors() {
            self.events.send(UiEvent::Monitors { list, select_secondary });
        }
    }

    fn rgb_states(&self) -> HashMap<String, RgbApplyParams> {
        let mut map = self.profile().rgb;
        // Leyendo la RAM no se distinguen todos los efectos y puede llevar el de la mascota: manda lo guardado.
        if map.contains_key("fury:smbus") {
            return map;
        }
        if let Some(live) = rgb::fury::read_current_state() {
            map.insert("fury:smbus".into(), live);
        } else {
            map.entry("fury:smbus".into()).or_insert(RgbApplyParams {
                effect: RgbEffect::Off,
                ..Default::default()
            });
        }
        map
    }

    pub fn apply_rgb(&self, ids: Vec<String>, params: RgbApplyParams, note: String) {
        self.job(move |b| {
            let mut ok = Vec::new();
            let mut msgs = Vec::new();
            let mut errors = Vec::new();
            for id in ids {
                match b.rgb.apply(&id, &params) {
                    Ok(msg) => {
                        ok.push(id);
                        msgs.push(msg);
                    }
                    Err(e) => errors.push(format!("{id}: {e}")),
                }
            }
            if ok.is_empty() {
                return b.events.feedback(Err(errors.join(" | ")));
            }
            let states = b.edit_profile(|p| {
                for id in ok {
                    p.rgb.insert(id, params.clone());
                }
                p.rgb.clone()
            });
            b.events.send(UiEvent::RgbStates(states));
            let warn = if errors.is_empty() {
                String::new()
            } else {
                format!(" (Aviso: {})", errors.join(" | "))
            };
            b.events.feedback(Ok(format!("{}{warn} ({note}).", msgs.join(" · "))));
        });
    }

    /// Busca los aparatos USB para sugerir uno.
    pub fn list_usb(self: &Arc<Self>) {
        self.detached(|b| b.events.send(UiEvent::Usb(crate::hid::list_usb())));
    }

    pub fn browse(self: &Arc<Self>, url: String) {
        self.detached(move |b| {
            if let Err(e) = system::open_system_browser(&url) {
                b.events.log(e.to_string(), true);
            }
        });
    }

    /// Cambia las tiras de los costados del teclado. Lo que se estuviera haciendo con ellas se deja.
    pub fn set_keyboard_strips(self: &Arc<Self>, strips: Strips) {
        self.strips_turn.fetch_add(1, Ordering::SeqCst);
        self.detached(move |b| {
            let res = rgb::keyboard::save_strips(strips);
            if res.is_ok() {
                b.edit_profile(|p| p.keyboard_strips = Some(strips));
            }
            b.events.feedback(res.map(|()| "Tiras guardadas en el teclado.".into()).map_err(|e| e.to_string()));
        });
    }

    /// Deja las tiras fijas en un color de `STRIP_COLORS`. Tarda hasta medio minuto.
    pub fn set_strip_color(self: &Arc<Self>, color: usize) {
        let turn = self.strips_turn.fetch_add(1, Ordering::SeqCst) + 1;
        self.detached(move |b| {
            let name = rgb::keyboard::STRIP_COLORS[color].0;
            match rgb::keyboard::save_strip_color(color, || b.strips_turn.load(Ordering::SeqCst) != turn) {
                Ok(false) => {}
                Ok(true) => {
                    b.edit_profile(|p| (p.keyboard_strips, p.keyboard_strip_color) = (Some(Strips::Fixed), Some(color)));
                    b.events.feedback(Ok(format!("Tiras guardadas en el teclado: {}.", name.to_lowercase())));
                }
                Err(e) => b.events.feedback(Err(e.to_string())),
            }
        });
    }

    /// Guarda una imagen o un GIF en la pantalla del teclado.
    pub fn send_keyboard_picture(self: &Arc<Self>, path: String, fit: FitMode, smooth: Smoothness) {
        self.detached(move |b| {
            let last = Cell::new(-1.0);
            let progress = |part: f32| {
                if part - last.get() >= 0.01 {
                    last.set(part);
                    b.events.send(UiEvent::KeyboardScreen(Some(part)));
                }
            };
            let sent = rgb::keyboard::send_picture(path.as_ref(), fit, smooth, progress);
            b.events.send(UiEvent::KeyboardScreen(None));
            if sent.is_ok() {
                b.edit_profile(|p| p.keyboard_picture = Some((path, fit)));
            }
            b.events.feedback(sent.map(|()| "Imagen guardada en la pantalla del teclado.".into()).map_err(|e| e.to_string()));
        });
    }

    pub fn rgb_screen(&self) -> Option<(rgb::effects::Sectors, bool)> {
        self.rgb.screen()
    }

    /// Cambia y guarda lo que reconoce el modo pantalla.
    pub fn set_rgb_detect(&self, what: rgb::Detect) {
        self.edit_profile(|p| p.rgb_detect = what);
        self.rgb.detect(what);
    }

    /// Corrige el blanco de un aparato. Con `show` lo enseña para ajustarlo a ojo; sin él, se guarda.
    pub fn rgb_white(&self, id: &str, white: rgb::White, show: bool) {
        self.rgb.white(id, white, show);
        if !show {
            self.edit_profile(|p| p.rgb_white.insert(id.into(), white));
        }
    }

    pub fn save_rgb_effects(&self, list: Vec<CustomEffect>, done: String) {
        self.edit_profile(|p| p.rgb_effects = list);
        self.events.feedback(Ok(done));
    }

    /// Instala el monitor virtual si falta; si ya está, lo activa o desactiva.
    pub fn vdd_action(self: &Arc<Self>, status: VddStatus) {
        self.detached(move |b| {
            let (res, done, select) = if !status.installed {
                (vdd::install_vdd(), "Monitor secundario virtual instalado y listo.", true)
            } else if status.enabled {
                (vdd::toggle_vdd(false), "Monitor secundario virtual desactivado.", false)
            } else {
                (vdd::toggle_vdd(true), "Monitor secundario virtual activado y seleccionado.", true)
            };
            b.send_vdd_and_monitors(select && res.is_ok());
            b.events.send(UiEvent::VddIdle);
            b.events.feedback(res.map(|_| done.into()).map_err(|e| e.to_string()));
        });
    }

    pub fn set_autostart(&self, enabled: bool) {
        self.job(move |b| {
            let res = system::set_autostart(enabled);
            b.events.send(UiEvent::Autostart(*res.as_ref().unwrap_or(&!enabled)));
            b.events.feedback(res.map(|on| {
                if on { "Inicio automático activado." } else { "Inicio automático desactivado." }.into()
            }));
        });
    }

    pub fn save_ui_prefs(&self, prefs: UiPrefs) {
        self.job(move |b| b.edit_profile(|p| p.ui = prefs));
    }

    /* ------------------------------ Perfiles ------------------------------ */

    fn send_presets(&self) {
        let p = self.profile();
        self.events.send(UiEvent::Presets { list: p.presets, active: p.active_preset_id });
    }

    pub fn save_preset(&self, name: String) {
        self.job(move |b| {
            b.edit_profile(|p| {
                let millis = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis());
                let id = format!("preset_{millis}");
                p.presets.push(UserPreset {
                    id: id.clone(),
                    name: name.clone(),
                    lcd: p.lcd.clone(),
                    rgb: p.rgb.clone(),
                });
                p.active_preset_id = Some(id);
            });
            b.send_presets();
            b.events.feedback(Ok(format!("Perfil \"{name}\" guardado.")));
        });
    }

    pub fn delete_preset(&self, preset: UserPreset) {
        self.job(move |b| {
            b.edit_profile(|p| {
                p.presets.retain(|x| x.id != preset.id);
                if p.active_preset_id.as_ref() == Some(&preset.id) {
                    p.active_preset_id = None;
                }
            });
            b.send_presets();
            b.events.feedback(Ok(format!("Perfil \"{}\" eliminado.", preset.name)));
        });
    }

    pub fn apply_preset(&self, preset: UserPreset) {
        self.job(move |b| {
            b.edit_profile(|p| {
                p.lcd = preset.lcd.clone();
                if !preset.rgb.is_empty() {
                    p.rgb = preset.rgb.clone();
                }
                p.active_preset_id = Some(preset.id.clone());
            });
            if let Some(lcd) = preset.lcd.clone() {
                match b.start_lcd(lcd) {
                    Ok(()) => b.events.send(UiEvent::Live(b.active_label().map(Into::into))),
                    Err(e) => b.events.log(e, true),
                }
            }
            b.restore_rgb(&preset.rgb, true);
            b.send_presets();
            b.events.feedback(Ok(format!("Perfil \"{}\" aplicado.", preset.name)));
            b.events.send(UiEvent::PresetApplied(Box::new(preset)));
        });
    }

    /* ------------------------------- Mascota ------------------------------ */

    pub fn save_pet_config(&self, mut cfg: PetConfig, done: Option<String>) {
        cfg.ensure_valid();
        self.pet.apply_config(&cfg);
        // En el momento, para que lo que venga después (voz, calendario) ya use lo nuevo.
        let lights = self.edit_profile(|p| {
            let changed = (p.pet.rgb_control, &p.pet.rgb_excluded) != (cfg.rgb_control, &cfg.rgb_excluded);
            p.pet = cfg;
            changed
        });
        if lights {
            // Lo que estuviera puesto vuelve a lo suyo; la siguiente expresión ya usa lo nuevo.
            self.rgb.mood(None, Vec::new());
        }
        if let Some(msg) = done {
            self.events.feedback(Ok(msg));
        }
    }

    pub fn save_pet_layout(&self, layout: PetLayout) {
        self.job(move |b| {
            b.edit_profile(|p| {
                let id = p.pet.pet_id.clone();
                if let Some(pet) = p.pet.pets.iter_mut().find(|x| x.id == id) {
                    pet.layout = layout;
                }
            });
        });
    }

    pub fn ask(self: &Arc<Self>, message: String) {
        if self.profile().pet.no_ai {
            return;
        }
        self.events.send(UiEvent::Chat { text: message.clone(), user: true });
        self.detached(move |b| {
            b.events.send(UiEvent::ChatBusy(true));
            b.pet.set_listening(false);
            b.pet.trigger_emotion(PetEmotion::Thinking, Duration::from_secs(25));
            match b.ask_blocking(&message) {
                Ok(reply) => {
                    b.pet.trigger_emotion(reply.emotion, Duration::from_secs(7));
                    b.pet.set_speaking(Some(reply.reply.clone()), Duration::from_secs(6));
                    b.events.send(UiEvent::Chat { text: reply.reply.clone(), user: false });
                    b.speak(reply.reply, false);
                }
                Err(e) => {
                    b.pet.trigger_emotion(PetEmotion::Sleep, Duration::from_secs(1));
                    b.events.send(UiEvent::Chat {
                        text: "No pude conectar ahora mismo. Revisa la configuración en Ajustes.".into(),
                        user: false,
                    });
                    b.events.feedback(Err(e.to_string()));
                }
            }
            b.events.send(UiEvent::ChatBusy(false));
        });
    }

    fn ask_blocking(&self, message: &str) -> anyhow::Result<PetChatReply> {
        let cfg = self.profile().pet;
        let active = cfg.active_pet();
        let mut cal = cfg.calendar.clone();

        let cal_context = if !cal.enabled {
            String::new()
        } else {
            match calendar::list_upcoming_events(&mut cal, 8) {
                Ok(evts) if evts.is_empty() => "SIN_EVENTOS".into(),
                Ok(evts) => evts
                    .iter()
                    .map(|e| format!("- {} ({})", e.summary, calendar::format_event_time_local(&e.start)))
                    .collect::<Vec<_>>()
                    .join("\n"),
                Err(_) => String::new(),
            }
        };

        let mut reply = ask_pet_ai(
            &cfg.provider,
            &cfg.base_url,
            &cfg.api_key,
            &cfg.model,
            &active.name,
            &active.personality,
            &cal_context,
            message,
            &self.pet.get_history(),
            &cfg.chat_provider_only,
            cfg.web_search,
        )?;
        self.pet.push_history(message, &reply.reply);

        if let (true, Some(action)) = (cal.enabled, reply.calendar_action.clone()) {
            let has_data = !action.title.trim().is_empty() && !action.start.trim().is_empty();
            match action.kind.as_str() {
                "create" if has_data => {
                    if !pet::user_explicitly_requested_calendar_create(message) {
                        eprintln!("[Security] Bloqueada creación de evento no solicitada por el usuario.");
                    } else {
                        let clean = |s: &str, max| s.chars().filter(|c| !c.is_control()).take(max).collect::<String>();
                        let (title, desc) = (clean(&action.title, 80), clean(&action.description, 240));
                        reply.reply = match calendar::create_event(
                            &mut cal,
                            &title,
                            &action.start,
                            action.duration_minutes,
                            &desc,
                        ) {
                            Ok(ev) => format!(
                                "{} (Agendado: {} · {})",
                                reply.reply,
                                ev.summary,
                                calendar::format_event_time_local(&ev.start)
                            ),
                            Err(e) => format!("No pude agendarlo: {e}"),
                        };
                    }
                }
                "list" if !cal_context.is_empty() && cal_context != "SIN_EVENTOS" => {
                    reply.reply = format!("{}\n{}", reply.reply, cal_context);
                }
                _ => {}
            }
        }
        self.store_access_token(cal.access_token);
        Ok(reply)
    }

    /// Lee en voz alta si está activado en Ajustes (o siempre, con `force`).
    pub fn speak(self: &Arc<Self>, text: String, force: bool) {
        self.detached(move |b| {
            let cfg = b.profile().pet;
            if !force && (!cfg.voice_speak || cfg.no_ai) {
                return;
            }
            let res = if cfg.tts_mode == "api" {
                voice::synthesize_tts(&cfg, &text).and_then(|(bytes, mime)| b.tts.play_bytes(&bytes, mime))
            } else {
                b.tts.speak_windows(&text, &cfg.tts_voice, cfg.tts_rate, cfg.tts_pitch)
            };
            if let Err(e) = res {
                b.events.log(format!("Error al reproducir voz: {e:#}"), true);
            }
        });
    }

    /* --------------------------------- Voz -------------------------------- */

    fn voice_ctx(self: &Arc<Self>) -> VoiceCtx {
        let (for_cfg, for_text) = (self.clone(), self.clone());
        VoiceCtx {
            events: self.events.clone(),
            pet: self.pet.clone(),
            cfg: Arc::new(move || for_cfg.profile().pet),
            on_transcript: Arc::new(move |text| for_text.ask(text)),
        }
    }

    pub fn set_voice_hotkey(&self, enabled: bool) {
        self.voice_job(move |b| {
            if enabled {
                if b.voice.is_running() {
                    b.voice.emit_current_state(&b.events);
                } else {
                    b.voice.start(b.voice_ctx());
                }
            } else {
                b.voice.stop();
                b.pet.set_listening(false);
                b.events.send(UiEvent::VoiceLevel(0));
                b.events.send(UiEvent::VoiceState { listening: false, status: "Inactivo".into() });
            }
        });
    }

    /// Reinicia el atajo para que tome la tecla o el micrófono nuevos.
    pub fn restart_voice_hotkey(&self) {
        self.voice_job(|b| {
            b.voice.stop();
            b.voice.start(b.voice_ctx());
        });
    }

    pub fn toggle_record(&self) {
        self.voice_job(|b| b.voice.toggle_record(b.voice_ctx()));
    }

    pub fn cancel_record(&self) {
        self.voice_job(|b| b.voice.cancel_recording());
    }

    pub fn refresh_mics(self: &Arc<Self>) {
        self.detached(|b| b.events.send(UiEvent::Mics(voice::list_input_devices())));
    }

    /* --------------------------- Google Calendar -------------------------- */

    fn store_access_token(&self, token: String) {
        if token.is_empty() || self.profile().pet.calendar.access_token == token {
            return;
        }
        let cal = self.edit_profile(|p| {
            p.pet.calendar.access_token = token;
            p.pet.calendar.clone()
        });
        self.events.send(UiEvent::Calendar(cal));
    }

    pub fn connect_google(self: &Arc<Self>) {
        self.detached(|b| {
            let note = |msg: &str, needs_client, done| {
                b.events.send(UiEvent::CalendarNote { msg: msg.into(), needs_client, done });
            };
            note("Abriendo navegador para iniciar sesión…", false, false);
            let cal = b.profile().pet.calendar;
            let or_default = |v: &str, d: &str| if v.trim().is_empty() { d.to_string() } else { v.trim().to_string() };
            let id = or_default(&cal.client_id, calendar::default_client_id());
            let secret = or_default(&cal.client_secret, calendar::default_client_secret());
            match calendar::connect_google_oauth(&id, &secret) {
                Ok((access, refresh)) => {
                    let pet_cfg = b.edit_profile(|p| {
                        let cal = &mut p.pet.calendar;
                        cal.enabled = true;
                        cal.access_token = access;
                        if let Some(r) = refresh {
                            cal.refresh_token = r;
                        }
                        p.pet.clone()
                    });
                    b.pet.apply_config(&pet_cfg);
                    b.events.send(UiEvent::Calendar(pet_cfg.calendar));
                    note("Conectado con Google Calendar.", false, true);
                }
                Err(e) => {
                    let msg = e.to_string();
                    if msg.contains("Client ID") {
                        note("Configura tu Client ID en Configuración avanzada (ver README).", true, true);
                    } else {
                        note("Algo ha salido mal, para ver más información revisa los logs.", false, true);
                    }
                    b.events.feedback(Err(msg));
                }
            }
        });
    }

    fn calendar_reminders(self: &Arc<Self>) {
        loop {
            std::thread::sleep(Duration::from_secs(60));
            let pet = self.profile().pet;
            let mut cal = pet.calendar;
            if !cal.enabled || pet.no_ai {
                continue;
            }
            let Ok(events) = calendar::list_upcoming_events(&mut cal, 8) else {
                continue;
            };
            let remind_secs = cal.remind_minutes_before.max(1) as i64 * 60;
            self.store_access_token(cal.access_token);
            for ev in events {
                let Some(start) = calendar::parse_rfc3339_to_unix(&ev.start) else {
                    continue;
                };
                let left = start - calendar::now_unix();
                if left > -60 && left <= remind_secs && self.notified.lock().unwrap().insert(ev.id) {
                    let msg = format!("Recordatorio: {}", ev.summary);
                    self.events.send(UiEvent::Chat { text: msg.clone(), user: false });
                    self.pet.trigger_emotion(PetEmotion::Surprised, Duration::from_secs(8));
                    self.pet.set_speaking(Some(msg.clone()), Duration::from_secs(8));
                    self.speak(msg, false);
                }
            }
        }
    }

    /* ------------------------------- Archivos ----------------------------- */

    pub fn pick_file(self: &Arc<Self>, target: PickTarget, filter: &'static str, ext: &'static [&'static str]) {
        self.detached(move |b| {
            if let Some(path) = rfd::FileDialog::new().add_filter(filter, ext).pick_file() {
                b.events.send(UiEvent::Picked(target, path.display().to_string()));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn los_reintentos_se_espacian() {
        let secs: Vec<u64> = (1..=8).map(|n| super::retry_delay(n).as_secs()).collect();
        assert_eq!(secs, [1, 2, 4, 8, 16, 30, 30, 30]);
    }
}
