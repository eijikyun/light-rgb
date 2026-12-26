//! Teclados AULA de la familia del S75 Pro, por cable. Lo que él sabe hacer solo se guarda en su memoria al aplicarlo. Lo que
//! calcula el programa se le manda en vivo, con la orden que usa el programa oficial en su modo música.
//!
//! Protocolo descrito por los proyectos AulaToolkit (livvaa) y aula-s75-controller (onlyKaizz).

use super::effects::{SECTORS, keyboard_frame};
use super::{Direct, RgbApplyParams, RgbBackend, RgbDeviceInfo, RgbEffect, White, balance};
use crate::pet::{CachedSprite, load_sprite_asset};
use crate::protocol::{FitMode, ImageTransform, prepare_image_for_panel};
use anyhow::{Context, Result, bail};
use hidapi::{HidApi, HidDevice};
use image::{DynamicImage, imageops::FilterType};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, TryLockError};
use std::thread;
use std::time::{Duration, Instant};

/// Tecla: número de LED, izquierda, arriba y ancho. Todas miden `KEY_HEIGHT` de alto.
pub type Key = (u8, u16, u16, u16);

#[rustfmt::skip]
const S75_KEYS: [Key; 80] = [
    (1, 0, 0, 30), (2, 46, 0, 30), (3, 83, 0, 30), (4, 120, 0, 30), (5, 157, 0, 30), (6, 205, 0, 30),
    (7, 242, 0, 30), (8, 279, 0, 30), (9, 316, 0, 30), (10, 364, 0, 30), (11, 401, 0, 30), (12, 438, 0, 30),
    (13, 475, 0, 30), (119, 521, 0, 30), (19, 0, 51, 30), (20, 37, 51, 30), (21, 74, 51, 30), (22, 111, 51, 30),
    (23, 148, 51, 30), (24, 185, 51, 30), (25, 222, 51, 30), (26, 259, 51, 30), (27, 296, 51, 30), (28, 334, 51, 30),
    (29, 372, 51, 30), (30, 409, 51, 30), (31, 446, 51, 30), (103, 484, 51, 67), (117, 575, 51, 30), (37, 0, 89, 48),
    (38, 56, 89, 30), (39, 93, 89, 30), (40, 130, 89, 30), (41, 167, 89, 30), (42, 204, 89, 30), (43, 241, 89, 30),
    (44, 279, 89, 30), (45, 316, 89, 30), (46, 353, 89, 30), (47, 390, 89, 30), (48, 427, 89, 30), (49, 465, 89, 30),
    (67, 503, 89, 48), (120, 575, 89, 30), (55, 0, 125, 58), (56, 65, 125, 30), (57, 102, 125, 30), (58, 140, 125, 30),
    (59, 177, 125, 30), (60, 214, 125, 30), (61, 251, 125, 30), (62, 288, 125, 30), (63, 325, 125, 30), (64, 363, 125, 30),
    (65, 400, 125, 30), (66, 437, 125, 30), (85, 474, 125, 77), (73, 0, 163, 77), (74, 84, 163, 30), (75, 122, 163, 30),
    (76, 159, 163, 30), (77, 196, 163, 30), (78, 233, 163, 30), (79, 270, 163, 30), (80, 307, 163, 30), (81, 345, 163, 30),
    (82, 382, 163, 30), (83, 419, 163, 30), (84, 457, 163, 58), (101, 529, 170, 30), (91, 0, 201, 40), (92, 47, 201, 40),
    (93, 94, 201, 40), (94, 140, 201, 224), (95, 374, 201, 30), (96, 411, 201, 30), (98, 448, 201, 30), (99, 491, 206, 30),
    (100, 529, 206, 30), (102, 567, 206, 30),
];
#[rustfmt::skip]
const L99_KEYS: [Key; 84] = [
    (1, 0, 0, 30), (2, 63, 0, 30), (3, 100, 0, 30), (4, 137, 0, 30), (5, 174, 0, 30), (6, 236, 0, 30),
    (7, 273, 0, 30), (8, 310, 0, 30), (9, 347, 0, 30), (10, 410, 0, 30), (11, 447, 0, 30), (12, 484, 0, 30),
    (13, 521, 0, 30), (119, 562, 0, 30), (112, 610, 0, 30), (113, 652, 0, 30), (115, 694, 0, 30), (19, 0, 51, 30),
    (20, 37, 51, 30), (21, 74, 51, 30), (22, 111, 51, 30), (23, 148, 51, 30), (24, 185, 51, 30), (25, 222, 51, 30),
    (26, 259, 51, 30), (27, 296, 51, 30), (28, 333, 51, 30), (29, 370, 51, 30), (30, 407, 51, 30), (31, 444, 51, 30),
    (103, 484, 51, 67), (117, 562, 51, 30), (37, 0, 89, 48), (38, 56, 89, 30), (39, 93, 89, 30), (40, 130, 89, 30),
    (41, 167, 89, 30), (42, 204, 89, 30), (43, 241, 89, 30), (44, 278, 89, 30), (45, 315, 89, 30), (46, 352, 89, 30),
    (47, 389, 89, 30), (48, 426, 89, 30), (49, 463, 89, 30), (67, 503, 89, 48), (118, 562, 89, 30), (55, 0, 125, 58),
    (56, 65, 125, 30), (57, 102, 125, 30), (58, 139, 125, 30), (59, 176, 125, 30), (60, 213, 125, 30), (61, 250, 125, 30),
    (62, 287, 125, 30), (63, 324, 125, 30), (64, 361, 125, 30), (65, 398, 125, 30), (66, 435, 125, 30), (85, 474, 125, 77),
    (121, 562, 125, 30), (73, 0, 163, 77), (74, 84, 163, 30), (75, 121, 163, 30), (76, 158, 163, 30), (77, 195, 163, 30),
    (78, 232, 163, 30), (79, 269, 163, 30), (80, 306, 163, 30), (81, 343, 163, 30), (82, 380, 163, 30), (83, 417, 163, 30),
    (84, 457, 163, 58), (101, 525, 163, 30), (120, 562, 163, 30), (91, 0, 201, 40), (92, 47, 201, 40), (93, 94, 201, 40),
    (94, 140, 201, 224), (96, 374, 201, 40), (98, 421, 201, 40), (99, 488, 201, 30), (100, 525, 201, 30), (102, 562, 201, 30),
];
pub const KEY_HEIGHT: u16 = 30;

pub struct Screen {
    /// En puntos, tal como se le envía.
    pub size: (u16, u16),
    /// Izquierda, arriba, ancho y alto en el plano de las teclas.
    pub place: [u16; 4],
    /// Se sabe cómo mandarle imágenes.
    pub sends: bool,
}

pub struct Model {
    pub id: &'static str,
    pub name: &'static str,
    /// Lo que lleva su nombre USB, en mayúsculas y sin signos.
    product: &'static str,
    pub keys: &'static [Key],
    /// Tamaño del plano en el que se colocan las teclas.
    pub size: (u16, u16),
    pub screen: Option<Screen>,
    /// Tiras de luz en los costados.
    pub strips: bool,
    /// Probado en uno de verdad.
    pub tested: bool,
}

/// Todos comparten números USB y órdenes. Para añadir uno basta con describirlo aquí.
pub static MODELS: [Model; 3] = [
    Model {
        id: "aula:0c45:800a",
        name: "AULA S75 Pro",
        product: "S75PRO",
        keys: &S75_KEYS,
        size: (606, 236),
        screen: Some(Screen { size: (135, 240), place: [569, 126, 37, 66], sends: true }),
        strips: true,
        tested: true,
    },
    // Teclas como las del S75 Pro, según open-aula.
    Model {
        id: "aula:0c45:800a:f75max",
        name: "AULA F75 Max",
        product: "F75MAX",
        keys: &S75_KEYS,
        size: (606, 236),
        screen: Some(Screen { size: (128, 128), place: [569, 140, 37, 37], sends: true }),
        strips: false,
        tested: false,
    },
    // Según AulaToolkit. Su pantalla guarda las imágenes de otra forma.
    Model {
        id: "aula:0c45:800a:l99",
        name: "AULA L99",
        product: "L99",
        keys: &L99_KEYS,
        size: (724, 236),
        screen: Some(Screen { size: (320, 480), place: [608, 52, 116, 174], sends: false }),
        strips: false,
        tested: false,
    },
];

/// El que está conectado, o el último que lo estuvo.
#[cfg(not(test))]
static CURRENT: AtomicUsize = AtomicUsize::new(0);
#[cfg(test)]
thread_local!(static CURRENT: AtomicUsize = const { AtomicUsize::new(0) });

#[cfg(not(test))]
fn current<T>(f: impl FnOnce(&AtomicUsize) -> T) -> T {
    f(&CURRENT)
}
/// Las pruebas van a la vez y cada una puede tener su teclado.
#[cfg(test)]
fn current<T>(f: impl FnOnce(&AtomicUsize) -> T) -> T {
    CURRENT.with(f)
}

pub fn model() -> &'static Model {
    &MODELS[current(|c| c.load(Ordering::Relaxed))]
}

fn use_model(index: usize) {
    current(|c| c.store(index, Ordering::Relaxed));
}

fn recognize(product: &str) -> Option<usize> {
    let plain: String = product.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_uppercase();
    MODELS.iter().position(|m| plain.contains(m.product))
}

/// Pone el teclado de una prueba.
#[cfg(test)]
pub fn pretend(id: &str) {
    use_model(MODELS.iter().position(|m| m.id == id).unwrap());
}

/// Centro de una tecla, de 0 a 1 a lo ancho y a lo alto.
pub fn place(key: usize) -> (f32, f32) {
    let Model { keys, size, .. } = model();
    let (_, x, y, w) = keys[key];
    ((x as f32 + w as f32 / 2.0) / size.0 as f32, (y + KEY_HEIGHT / 2) as f32 / size.1 as f32)
}

pub fn is(device_id: &str) -> bool {
    device_id.starts_with(MODELS[0].id)
}

const VID: u16 = 0x0C45;
const PID: u16 = 0x800A;
const USAGE_PAGE: u16 = 0xFF13;

const LIVE: u8 = 0x20;
const LIVE_PACKETS: usize = 8;
const END: u8 = 0x02;
const BEGIN: u8 = 0x18;
const LIGHT: u8 = 0x13;
const KEY_COLORS: u8 = 0x23;
const KEY_COLORS_PACKETS: usize = 9;
const COMMIT: u8 = 0xF0;
/// Al guardar necesita más calma que en vivo.
const SAVE_PAUSE: Duration = Duration::from_millis(35);
/// Lo que necesita para preparar cada respuesta.
const PAUSE: Duration = Duration::from_millis(5);
/// Sin este respiro entre paquetes rechaza uno de cada tres cuadros.
const PACKET_PAUSE: Duration = Duration::from_millis(1);

/// El teclado suelta el color en vivo entre 4 y 5 s después del último cuadro y vuelve a su propio efecto.
/// Un color quieto se repasa antes: si se llega tarde, parpadea.
const HOLD: Duration = Duration::from_secs(2);

/// Efectos propios del teclado que se parecen a los del programa.
const MODE_OFF: u8 = 0;
const MODE_STATIC: u8 = 1;
const MODE_BREATHING: u8 = 7;
const MODE_CYCLE: u8 = 8;
const MODE_RAINBOW: u8 = 11;
/// Cada tecla con el color de la tabla que se manda después.
const MODE_KEYS: u8 = 0x80;

/// Efecto que el teclado puede guardar y hacer solo.
#[derive(Debug, Clone, PartialEq)]
pub struct Saved {
    mode: [u8; 12],
    keys: Vec<[u8; 3]>,
}

/// `None` si el teclado no sabe hacerlo y hay que mandárselo en vivo.
pub fn saved(params: &RgbApplyParams, white: White) -> Option<Saved> {
    let speed = [1, 3, 5][params.speed.min(2) as usize];
    let make = |mode, [r, g, b]: [u8; 3], colorful, level| {
        Saved { mode: [mode, r, g, b, 0, 0, 0, 0, colorful, level, speed, params.reverse as u8], keys: Vec::new() }
    };
    // Con el nivel más alto enseña el color tal cual, así que el brillo va en el propio color.
    let level = params.brightness.min(100).div_ceil(20).max(1);
    match params.effect {
        RgbEffect::Rainbow | RgbEffect::Cycle if params.brightness == 0 => Some(make(MODE_OFF, [0; 3], 0, 0)),
        RgbEffect::Rainbow => Some(make(MODE_RAINBOW, [255; 3], 1, level)),
        RgbEffect::Cycle => Some(make(MODE_CYCLE, [255; 3], 0, level)),
        RgbEffect::Breathing => {
            let color = balance([params.r, params.g, params.b], white);
            Some(make(MODE_BREATHING, color.map(|v| (v as u16 * params.brightness.min(100) as u16 / 100) as u8), 0, 5))
        }
        _ if params.still() => {
            let mut keys = Vec::new();
            keyboard_frame(params, &[[0.0; 3]; SECTORS], 0.0, &mut keys);
            keys.iter_mut().for_each(|c| *c = balance(*c, white));
            Some(match keys[0] {
                _ if keys.iter().any(|c| *c != keys[0]) => Saved { keys, ..make(MODE_KEYS, [255; 3], 0, 5) },
                [0, 0, 0] => make(MODE_OFF, [0; 3], 0, 0),
                color => make(MODE_STATIC, color, 0, 5),
            })
        }
        _ => None,
    }
}

/// Lo que se le deja guardado mientras sigue un efecto en vivo: es lo que se ve si el programa se reinicia o se
/// cierra. Sin esto volvería a salir el último que guardó, que puede no tener nada que ver.
pub fn backdrop(params: &RgbApplyParams, white: White) -> Option<Saved> {
    let mut p = RgbApplyParams { effect: params.effect.basic(), custom: None, ..params.clone() };
    if params.effect == RgbEffect::Screen {
        (p.r, p.g, p.b) = (255, 255, 255);
    }
    saved(&p, white)
}

/// Lo guarda en la memoria del teclado, en lugar del efecto que tuviera.
pub fn save(effect: &Saved) -> Result<()> {
    let _line = line()?;
    let keyboard = Keyboard::open()?;
    let mut mode = [0u8; 64];
    mode[..12].copy_from_slice(&effect.mode);
    keyboard.store(LIGHT, &mut mode)?;
    if !effect.keys.is_empty() {
        let mut table = [0u8; KEY_COLORS_PACKETS * 64];
        for (key, c) in model().keys.iter().zip(&effect.keys) {
            table[key.0 as usize * 4..][..4].copy_from_slice(&[key.0, c[0], c[1], c[2]]);
        }
        keyboard.store(KEY_COLORS, &mut table)?;
    }
    Ok(())
}

/// Mientras se envía una imagen no se le puede mandar otra cosa.
static LINE: Mutex<()> = Mutex::new(());

/// Espera a que acabe un cuadro en vivo, pero no una imagen.
fn line() -> Result<MutexGuard<'static, ()>> {
    for _ in 0..50 {
        match LINE.try_lock() {
            Ok(line) => return Ok(line),
            Err(TryLockError::Poisoned(e)) => return Ok(e.into_inner()),
            Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(10)),
        }
    }
    bail!("El teclado está recibiendo una imagen: prueba cuando acabe")
}

/// Lo que hacen las dos tiras de los costados. `Fixed` enseña el color que el teclado tenga guardado.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Strips {
    Rainbow = 0x20,
    Cycle = 0x21,
    #[serde(alias = "blue")]
    Fixed = 0x22,
    Breathing = 0x23,
    Off = 0x24,
}

/// Lo guarda en el teclado, sin tocar el efecto de las teclas.
pub fn save_strips(strips: Strips) -> Result<()> {
    store_strips(&[strips])
}

/// Colores de las tiras, en el orden en que los recorre la respiración.
pub const STRIP_COLORS: [(&str, [u8; 3]); 7] = [
    ("Fucsia", [255, 0, 160]),
    ("Azul", [0, 40, 255]),
    ("Turquesa", [0, 220, 255]),
    ("Verde", [0, 255, 60]),
    ("Naranja", [255, 130, 0]),
    ("Blanco", [255; 3]),
    ("Rojo", [255, 0, 0]),
];

/// Lo que se deja respirar para llegar a un color.
pub fn strip_wait(color: usize) -> Duration {
    Duration::from_millis(2000 + 4700 * color as u64)
}

/// Deja las tiras fijas en un color. No hay orden para pedirlo, pero la respiración empieza siempre por el
/// primero y, al apagarlas, el teclado guarda el color por el que iba. Si `cancelled`, lo deja como esté.
pub fn save_strip_color(color: usize, cancelled: impl Fn() -> bool) -> Result<bool> {
    store_strips(&[Strips::Breathing])?;
    let end = Instant::now() + strip_wait(color);
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        if cancelled() {
            return Ok(false);
        }
        thread::sleep(left.min(Duration::from_millis(100)));
    }
    store_strips(&[Strips::Off, Strips::Fixed])?;
    Ok(true)
}

fn store_strips(steps: &[Strips]) -> Result<()> {
    let _line = line()?;
    let keyboard = Keyboard::open()?;
    for strips in steps {
        let mut mode = [0u8; 64];
        mode[0] = *strips as u8;
        keyboard.store(LIGHT, &mut mode)?;
    }
    Ok(())
}

const SCREEN_USAGE_PAGE: u16 = 0xFF68;
const SCREEN_OP: u8 = 0x72;
/// Hueco que usa el programa oficial.
const SCREEN_SLOT: u8 = 1;
const SCREEN_HEAD: usize = 256;
const SCREEN_CHUNK: usize = 4096;
/// Caben 141, pero al enviar se añade un bloque.
const MAX_FRAMES: usize = 140;
/// Lo que puede durar un cuadro, en ms.
const FRAME_MS: (f32, f32) = (30.0, 500.0);

/// Cuántos cuadros de un GIF se mandan: menos cuadros, menos espera.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Smoothness {
    #[default]
    Fast,
    Medium,
    Full,
}

impl Smoothness {
    /// Cuadros como mucho y lo que dura cada uno como poco, en ms.
    fn limits(self) -> (usize, f32) {
        match self {
            Self::Fast => (48, 100.0),
            Self::Medium => (80, 66.0),
            Self::Full => (MAX_FRAMES, FRAME_MS.0),
        }
    }
}

/// Junta los cuadros seguidos que se ven iguales.
fn merge_repeated(frames: &mut Vec<(Vec<u8>, Duration)>) {
    let same = |a: &[u8], b: &[u8]| {
        let (a, b) = (a.as_chunks::<2>().0, b.as_chunks::<2>().0);
        a.iter().zip(b).filter(|(a, b)| a != b).count() * 500 <= a.len()
    };
    frames.dedup_by(|next, kept| {
        let repeated = same(&next.0, &kept.0);
        if repeated {
            kept.1 = next.1;
        }
        repeated
    });
}

/// Qué cuadros se mandan y cuántos ms dura cada uno. `ends` es cuándo acaba cada cuadro del original. Los
/// largos se repiten; si no caben todos, se eligen repartidos y se conserva el ritmo.
fn plan(ends: &[Duration], smooth: Smoothness) -> Vec<(usize, f32)> {
    let (most, least) = smooth.limits();
    if ends.len() == 1 {
        return vec![(0, FRAME_MS.1)];
    }
    let ms: Vec<f32> = ends.iter().map(|e| e.as_secs_f32() * 1000.0).collect();
    let mut all = Vec::new();
    let mut from = 0.0;
    for (i, end) in ms.iter().enumerate() {
        let parts = ((end - from) / FRAME_MS.1).ceil().max(1.0);
        all.extend((0..parts as usize).map(|_| (i, (end - from) / parts)));
        from = *end;
    }
    if all.len() <= most && all.iter().all(|f| f.1 >= least - 0.5) {
        return all;
    }
    // Uno muy largo necesita más cuadros para no ir acelerado.
    let n = ((from / least) as usize).clamp(1, most).max((from / FRAME_MS.1).ceil() as usize).min(MAX_FRAMES);
    let step = from / n as f32;
    let at = |k: usize| ms.partition_point(|end| *end <= (k as f32 + 0.5) * step).min(ms.len() - 1);
    (0..n).map(|k| (at(k), step.clamp(FRAME_MS.0, FRAME_MS.1))).collect()
}

/// Cabecera con el número de cuadros y lo que dura cada uno, y detrás los cuadros.
fn screen_data(sprite: &CachedSprite<Vec<u8>>, smooth: Smoothness) -> Vec<u8> {
    let ends: Vec<Duration> = sprite.frames.iter().map(|f| f.1).collect();
    let plan = plan(&ends, smooth);
    let mut data = vec![0xFF; SCREEN_HEAD];
    data[0] = plan.len() as u8;
    for (slot, (_, ms)) in data[1..].iter_mut().zip(&plan) {
        *slot = (ms / 2.0).round().clamp(1.0, 255.0) as u8;
    }
    plan.iter().for_each(|(i, _)| data.extend(&sprite.frames[*i].0));
    data.resize(data.len().next_multiple_of(SCREEN_CHUNK), 0xFF);
    data
}

/// Guarda una imagen o un GIF en la pantalla del teclado. `progress` va de 0 a 1.
pub fn send_picture(path: &Path, fit: FitMode, smooth: Smoothness, progress: impl Fn(f32)) -> Result<()> {
    let (w, h) = model().screen.as_ref().filter(|s| s.sends).context("A esta pantalla aún no se le pueden enviar imágenes")?.size;
    let transform = ImageTransform { fit, ..Default::default() };
    let mut sprite = load_sprite_asset(path, |img| {
        let img = prepare_image_for_panel(&DynamicImage::ImageRgba8(img), w, h, &transform, FilterType::Triangle);
        let mut out = Vec::with_capacity(w as usize * h as usize * 2);
        for px in img.to_rgba8().pixels() {
            // Lo transparente queda sobre negro.
            let [r, g, b] = [0, 1, 2].map(|k| px[k] as u16 * px[3] as u16 / 255);
            out.extend(((r & 0xF8) << 8 | (g & 0xFC) << 3 | b >> 3).to_le_bytes());
        }
        out
    })
    .context("No se pudo abrir la imagen")?;
    merge_repeated(&mut sprite.frames);
    let data = screen_data(&sprite, smooth);
    let _line = LINE.lock().unwrap_or_else(|e| e.into_inner());
    let keyboard = Keyboard::open()?;
    let screen = Keyboard::find(SCREEN_USAGE_PAGE)?;
    keyboard.insist(BEGIN, 0)?;
    keyboard.insist(SCREEN_OP, data.len() / SCREEN_CHUNK + 1)?;
    let sent = send_chunks(&screen, &data, progress);
    keyboard.insist(END, 0)?;
    sent
}

/// Un bloque tarda 64 ms en viajar y unos 80 en guardarse. Para no sumar los dos, cada uno sale mientras se guarda
/// el anterior. El teclado los recibe en el mismo sitio, así que guarda el que acaba de llegar en lugar del que
/// tenía: todo queda corrido un bloque, y por eso el segundo va repetido. El primero borra la memoria y se espera.
fn send_chunks(screen: &HidDevice, data: &[u8], progress: impl Fn(f32)) -> Result<()> {
    const LOST: &str = "Se cortó el envío a la pantalla del teclado";
    let mut answer = [0u8; 64];
    let mut confirmed = |wait: i32| Ok::<_, anyhow::Error>(screen.read_timeout(&mut answer, wait).context(LOST)? > 0);
    while confirmed(0)? {}
    let mut report = [0u8; SCREEN_CHUNK + 1];
    let chunks = data.as_chunks::<SCREEN_CHUNK>().0;
    let order: Vec<usize> = std::iter::once(0).chain([1.min(chunks.len() - 1)]).chain(1..chunks.len()).collect();
    for (sent, chunk) in order.iter().enumerate() {
        progress(sent as f32 / order.len() as f32);
        report[1..].copy_from_slice(&chunks[*chunk]);
        screen.write(&report).context(LOST)?;
        if sent != 1 && !confirmed(2000)? {
            bail!(LOST);
        }
    }
    if !confirmed(2000)? {
        bail!(LOST);
    }
    Ok(())
}

struct Keyboard {
    dev: HidDevice,
}

impl Keyboard {
    fn open() -> Result<Self> {
        Ok(Self { dev: Self::find(USAGE_PAGE)? })
    }

    fn find(usage_page: u16) -> Result<HidDevice> {
        let api = HidApi::new()?;
        // Otros teclados comparten los números, pero no el nombre.
        let (info, index) = api
            .device_list()
            .filter(|d| (d.vendor_id(), d.product_id(), d.usage_page()) == (VID, PID, usage_page))
            .find_map(|d| Some((d, recognize(d.product_string()?)?)))
            .context("El teclado no está conectado por cable")?;
        use_model(index);
        info.open_device(&api).context("No se pudo abrir el teclado")
    }

    fn send(&self, data: &[u8]) -> Result<()> {
        let mut report = [0u8; 65];
        report[1..1 + data.len()].copy_from_slice(data);
        self.dev.send_feature_report(&report).context("El teclado dejó de responder")
    }

    fn read(&self) -> Result<[u8; 64]> {
        let mut report = [0u8; 65];
        self.dev.get_feature_report(&mut report).context("El teclado dejó de responder")?;
        Ok(std::array::from_fn(|i| report[i + 1]))
    }

    /// Manda una orden y devuelve si la acepta. En falso, está ocupado.
    fn command(&self, op: u8, packets: usize) -> Result<bool> {
        let mut data = [0u8; 10];
        (data[0], data[1]) = (0x04, op);
        data[8..].copy_from_slice(&(packets as u16).to_le_bytes());
        if op == SCREEN_OP {
            data[2] = SCREEN_SLOT;
        }
        self.send(&data)?;
        thread::sleep(PAUSE);
        let ack = self.read()?;
        match (ack[1] == op, ack[3]) {
            (true, 0x01) => Ok(true),
            (_, 0xFF) => Ok(false),
            _ => bail!("El teclado no reconoce la orden {op:02x}: {:02x?}", &ack[..8]),
        }
    }

    fn insist(&self, op: u8, packets: usize) -> Result<()> {
        for _ in 0..8 {
            thread::sleep(SAVE_PAUSE);
            if self.command(op, packets)? {
                return Ok(());
            }
        }
        bail!("El teclado está ocupado")
    }

    fn store(&self, op: u8, data: &mut [u8]) -> Result<()> {
        let end = data.len() - 2;
        data[end..].copy_from_slice(&[0xAA, 0x55]);
        self.insist(BEGIN, 0)?;
        self.insist(op, data.len() / 64)?;
        for packet in data.as_chunks::<64>().0 {
            thread::sleep(SAVE_PAUSE);
            self.send(packet)?;
        }
        self.insist(END, 0)?;
        thread::sleep(SAVE_PAUSE);
        // A esta no contesta.
        self.send(&[0x04, COMMIT])?;
        thread::sleep(SAVE_PAUSE * 3);
        Ok(())
    }

    /// Un cuadro: un color por tecla, en el orden de `Model::keys`. En falso, estaba ocupado y se ha saltado.
    fn show(&self, colors: &[[u8; 3]]) -> Result<bool> {
        let _line = match LINE.try_lock() {
            Err(TryLockError::WouldBlock) => {
                thread::sleep(PAUSE * 20);
                return Ok(false);
            }
            line => line,
        };
        for retry in 0..3 {
            if retry > 0 {
                thread::sleep(PAUSE * 4);
            }
            if !self.command(LIVE, LIVE_PACKETS)? {
                continue;
            }
            let mut data = [0u8; LIVE_PACKETS * 64];
            for ((slot, key), c) in data.as_chunks_mut::<4>().0.iter_mut().zip(model().keys).zip(colors) {
                *slot = [key.0, c[0], c[1], c[2]];
            }
            for packet in data.as_chunks::<64>().0 {
                self.send(packet)?;
                thread::sleep(PACKET_PAUSE);
            }
            thread::sleep(PAUSE);
            // Al terminar a veces contesta que está ocupado; el cuadro ya está puesto.
            let _ = self.command(END, 0);
            return Ok(true);
        }
        Ok(false)
    }
}

#[derive(Default)]
struct Desk {
    frame: Option<Vec<[u8; 3]>>,
    closed: bool,
    lost: bool,
}

/// Cada cuadro ocupa al teclado la mitad del tiempo, así que se le habla desde su propio hilo. Solo se
/// guarda el último.
pub struct KeyboardDirect {
    desk: Arc<(Mutex<Desk>, Condvar)>,
    thread: Option<thread::JoinHandle<()>>,
}

impl KeyboardDirect {
    pub fn open() -> Result<Self> {
        let keyboard = Keyboard::open()?;
        let desk = Arc::new((Mutex::new(Desk::default()), Condvar::new()));
        let shared = Arc::clone(&desk);
        let thread = thread::spawn(move || {
            if serve(&keyboard, &shared).is_err() {
                shared.0.lock().unwrap().lost = true;
            }
        });
        Ok(Self { desk, thread: Some(thread) })
    }
}

/// Errores seguidos con los que se da por perdido. A veces contesta algo sin sentido y al momento sigue bien.
const MAX_ERRORS: u32 = 5;

fn serve(keyboard: &Keyboard, (desk, bell): &(Mutex<Desk>, Condvar)) -> Result<()> {
    let mut last: Option<Vec<[u8; 3]>> = None;
    let mut errors = 0;
    loop {
        let (mut d, _) = bell.wait_timeout_while(desk.lock().unwrap(), HOLD, |d| d.frame.is_none() && !d.closed).unwrap();
        // Al cerrar, antes se manda lo que quede.
        if d.closed && d.frame.is_none() {
            return Ok(());
        }
        let frame = d.frame.take().or(last.take());
        drop(d);
        if let Some(frame) = frame {
            let shown = match keyboard.show(&frame) {
                Ok(shown) => {
                    errors = 0;
                    shown
                }
                Err(e) => {
                    errors += 1;
                    if errors >= MAX_ERRORS {
                        return Err(e);
                    }
                    thread::sleep(PAUSE * 20);
                    false
                }
            };
            if !shown {
                let mut d = desk.lock().unwrap();
                if d.closed {
                    return Ok(());
                }
                d.frame.get_or_insert_with(|| frame.clone());
            }
            last = Some(frame);
        }
    }
}

impl Direct for KeyboardDirect {
    fn enter(&mut self, _zone: Option<&str>) -> Result<()> {
        Ok(())
    }

    /// No hay nada que devolver: al dejar de mandarle colores, vuelve solo a lo que tiene guardado.
    fn leave(&mut self) -> Result<bool> {
        Ok(false)
    }

    fn send(&mut self, leds: &[[u8; 3]]) -> Result<()> {
        if !self.alive() {
            bail!("El teclado dejó de responder");
        }
        self.desk.0.lock().unwrap().frame = Some(leds.to_vec());
        self.desk.1.notify_one();
        Ok(())
    }

    fn alive(&self) -> bool {
        !self.desk.0.lock().unwrap().lost
    }
}

impl Drop for KeyboardDirect {
    fn drop(&mut self) {
        self.desk.0.lock().unwrap().closed = true;
        self.desk.1.notify_one();
        // Quien venga después no debe encontrarlo a medias.
        let _ = self.thread.take().map(thread::JoinHandle::join);
    }
}

pub struct KeyboardBackend;

impl RgbBackend for KeyboardBackend {
    fn probe(&self) -> Vec<RgbDeviceInfo> {
        if Keyboard::open().is_err() {
            return Vec::new();
        }
        let model = model();
        vec![RgbDeviceInfo {
            id: model.id.into(),
            vendor: "Teclado".into(),
            name: format!("Teclado {}", model.name),
            bus: if model.tested { "USB HID" } else { "sin probar" }.into(),
            protocol: format!("{} teclas", model.keys.len()),
            zones: Vec::new(),
            default_selected: false,
        }]
    }

    fn handles(&self, device_id: &str) -> bool {
        is(device_id)
    }

    /// Los demás efectos los mueve el motor.
    fn apply(&self, _device_id: &str, params: &RgbApplyParams) -> Result<String> {
        save(&saved(params, [100; 3]).context("El teclado no sabe hacer solo este efecto")?)?;
        Ok("Guardado en el teclado".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rgb::{CustomEffect, DEFAULT_WHITE, Motion, Paint};

    const READ: u8 = 0xF5;

    impl Keyboard {
        /// Color que muestra ahora cada tecla.
        fn shown(&self) -> Option<Vec<[u8; 3]>> {
            (0..6).find_map(|_| {
                thread::sleep(Duration::from_millis(20));
                self.command(READ, 9).ok().filter(|ok| *ok)?;
                let mut all = Vec::new();
                for _ in 0..9 {
                    thread::sleep(Duration::from_millis(1));
                    all.extend(self.read().ok()?);
                }
                self.command(END, 0).ok()?;
                let at = |led: u8| all.as_chunks::<4>().0.iter().find(|c| c[0] == led).map(|c| [c[1], c[2], c[3]]);
                model().keys.iter().map(|k| at(k.0)).collect()
            })
        }
    }

    /// Mueve un arcoíris, comprueba que llega y que un color fijo se mantiene.
    #[test]
    #[ignore = "cambia las luces del teclado de este PC"]
    fn el_teclado_sigue_los_colores() {
        let mut direct = KeyboardDirect::open().unwrap();
        let mut leds = Vec::new();
        let p = RgbApplyParams { effect: RgbEffect::Rainbow, brightness: 80, ..Default::default() };
        let start = Instant::now();
        let mut taken = 0;
        for i in 1..=100u32 {
            keyboard_frame(&p, &[[0.0; 3]; SECTORS], start.elapsed().as_secs_f64(), &mut leds);
            taken += direct.desk.0.lock().unwrap().frame.is_none() as u32;
            direct.send(&leds).unwrap();
            thread::sleep((Duration::from_millis(50) * i).saturating_sub(start.elapsed()));
        }
        eprintln!("{taken} de 100 cuadros a tiempo");
        // Va justo de tiempo: alguno se salta y sale el siguiente.
        assert!(taken > 75 && direct.alive());
        let last: Vec<[u8; 3]> = (0..80).map(|i| [i * 3, 90, 200 - i * 2]).collect();
        direct.send(&last).unwrap();
        // Aguanta quieto más de lo que dura un cuadro suelto.
        thread::sleep(HOLD * 5 + Duration::from_secs(1));
        assert!(direct.alive());
        drop(direct);
        thread::sleep(Duration::from_millis(400));
        assert_eq!(Keyboard::open().unwrap().shown().unwrap(), last, "cada tecla enseña su color");
    }

    fn painted(motion: Motion) -> RgbApplyParams {
        let paint = Paint { keys: (0..80).map(|i| [i * 3, 90, 200 - i * 2]).collect(), ..Default::default() };
        let custom = CustomEffect { id: "x".into(), name: "x".into(), colors: vec![[255; 3]], motion, smooth: false, width: 50, paint: Some(paint) };
        RgbApplyParams { effect: RgbEffect::Custom, brightness: 100, custom: Some(custom), ..Default::default() }
    }

    #[test]
    fn guarda_lo_que_el_teclado_sabe_hacer() {
        let with = |effect, brightness| RgbApplyParams { effect, r: 255, g: 255, b: 255, brightness, ..Default::default() };
        let mode = |p: &RgbApplyParams| saved(p, DEFAULT_WHITE).map(|s| s.mode);
        assert_eq!(mode(&with(RgbEffect::Static, 100)).unwrap()[..4], [MODE_STATIC, 255, 230, 128]);
        assert_eq!(mode(&with(RgbEffect::Breathing, 50)).unwrap()[..4], [MODE_BREATHING, 127, 115, 64]);
        assert_eq!(mode(&with(RgbEffect::Cycle, 35)).unwrap()[9], 2);
        for p in [with(RgbEffect::Off, 80), with(RgbEffect::Static, 0), with(RgbEffect::Rainbow, 0)] {
            assert_eq!(mode(&p).unwrap()[..4], [MODE_OFF, 0, 0, 0]);
        }
        for effect in [RgbEffect::Screen, RgbEffect::Twinkle, RgbEffect::Wave] {
            assert_eq!(mode(&with(effect, 80)), None);
        }
        assert_eq!(saved(&painted(Motion::Still), [100; 3]).unwrap().keys[1], [3, 90, 198]);
        assert_eq!(saved(&painted(Motion::Spin), [100; 3]), None);
        // Debajo de un efecto en vivo nunca queda un arcoíris que no se ha pedido.
        assert_eq!(backdrop(&with(RgbEffect::Screen, 100), [100; 3]).unwrap().mode[..4], [MODE_STATIC, 255, 255, 255]);
        assert_eq!(backdrop(&painted(Motion::Spin), [100; 3]).unwrap().mode[0], MODE_BREATHING);
    }

    /// Guarda un dibujo y un color fijo justo después de un cuadro en vivo, y mira que sigan ahí.
    #[test]
    #[ignore = "cambia las luces guardadas en el teclado de este PC"]
    fn el_teclado_guarda_el_efecto() {
        let shown = || Keyboard::open().unwrap().shown().unwrap();
        // Enseña una pizca menos de lo que se le pide.
        let close = |a: &[[u8; 3]], b: &[[u8; 3]]| a.iter().flatten().zip(b.iter().flatten()).all(|(a, b)| a.abs_diff(*b) <= 3);
        let live = || {
            let mut direct = KeyboardDirect::open().unwrap();
            direct.send(&[[0, 60, 90]; 80]).unwrap();
        };
        let fixed = RgbApplyParams { r: 255, g: 0, b: 0, brightness: 35, ..Default::default() };
        for p in [painted(Motion::Still), fixed] {
            live();
            let start = Instant::now();
            KeyboardBackend.apply(model().id, &p).unwrap();
            eprintln!("guardado en {:.1?}", start.elapsed());
            let mut want = Vec::new();
            keyboard_frame(&p, &[[0.0; 3]; SECTORS], 0.0, &mut want);
            for wait in [0, 6] {
                thread::sleep(Duration::from_secs(wait));
                let now = shown();
                assert!(close(&now, &want), "a los {wait} s: {now:?}");
            }
        }
        // Al soltar las luces en vivo vuelve lo guardado.
        live();
        assert_eq!(shown()[0], [0, 60, 90]);
        thread::sleep(Duration::from_secs(6));
        assert!(close(&shown()[..1], &[[89, 0, 0]]));
    }

    #[test]
    fn reconoce_cada_modelo_por_su_nombre() {
        for (name, id) in [("AULA-S75Pro", Some(0)), ("AULA F75 Max", Some(1)), ("AULA L99", Some(2)), ("Gaming Keyboard", None)] {
            assert_eq!(recognize(name), id, "{name}");
        }
        for m in &MODELS {
            let mut leds: Vec<u8> = m.keys.iter().map(|k| k.0).collect();
            leds.sort();
            leds.dedup();
            assert!(leds.len() == m.keys.len() && *leds.last().unwrap() < 128, "{}: cada tecla tiene su LED", m.name);
            let s = m.screen.as_ref().unwrap();
            let [x, y, w, h] = s.place;
            assert!(x + w <= m.size.0 && y + h <= m.size.1);
            for k in m.keys {
                assert!(k.1 + k.3 <= m.size.0 && k.2 + KEY_HEIGHT <= m.size.1);
                assert!(k.1 + k.3 <= x || k.1 >= x + w || k.2 + KEY_HEIGHT <= y || k.2 >= y + h, "{}: la tecla {k:?} pisa la pantalla", m.name);
            }
        }
    }

    #[test]
    fn los_cuadros_caben_y_conservan_el_ritmo() {
        let ends = |ms: &[u64]| -> Vec<Duration> {
            ms.iter().scan(0, |t, v| { *t += v; Some(Duration::from_millis(*t)) }).collect()
        };
        assert_eq!(plan(&ends(&[100, 60]), Smoothness::Full).iter().map(|f| (f.0, f.1.round())).collect::<Vec<_>>(), [(0, 100.0), (1, 60.0)]);
        assert_eq!(plan(&ends(&[1000]), Smoothness::Full), [(0, 500.0)]);
        // Un cuadro largo se reparte en varios iguales.
        assert_eq!(plan(&ends(&[1200, 100]), Smoothness::Full).iter().map(|f| f.0).collect::<Vec<_>>(), [0, 0, 0, 1]);
        for (count, ms) in [(400, 40), (300, 20), (3, 60_000), (140, 30)] {
            let frames = plan(&ends(&vec![ms; count]), Smoothness::Full);
            assert!(frames.len() <= MAX_FRAMES && frames.iter().all(|f| f.1 >= 29.0 && f.1 <= 500.0));
            let total: f32 = frames.iter().map(|f| f.1).sum();
            let want = (count as u64 * ms) as f32;
            assert!((total - want.min(MAX_FRAMES as f32 * 500.0)).abs() < want * 0.01, "{count}: {total}");
            assert!(frames.is_sorted_by_key(|f| f.0) && frames.last().unwrap().0 + 3 >= count);
        }
        // El rápido manda menos y dura lo mismo.
        for (count, ms, most) in [(161, 33, 48), (20, 50, 10), (100, 300, 60), (10, 200, 10)] {
            let frames = plan(&ends(&vec![ms; count]), Smoothness::Fast);
            let total: f32 = frames.iter().map(|f| f.1).sum();
            assert!(frames.len() <= most, "{count}: {}", frames.len());
            assert!((total - (count as u64 * ms) as f32).abs() < 2.0, "{count}: {total}");
        }
        let shade = |v: u8, ms| (vec![v; 2000], Duration::from_millis(ms));
        let mut frames = vec![shade(1, 50), shade(1, 90), shade(2, 120), shade(2, 200), shade(1, 210)];
        merge_repeated(&mut frames);
        assert_eq!(frames, [shade(1, 90), shade(2, 200), shade(1, 210)]);
        let frame = vec![7u8; 135 * 240 * 2];
        let data = screen_data(&CachedSprite { frames: vec![(frame.clone(), Duration::from_millis(100)), (frame, Duration::from_millis(300))], total_nanos: 1 }, Smoothness::Full);
        assert_eq!((data[0], data[1], data[2], data[3]), (2, 50, 100, 0xFF));
        assert_eq!((data.len() % SCREEN_CHUNK, data[SCREEN_HEAD], data[SCREEN_HEAD - 1]), (0, 7, 0xFF));
    }

    /// Envía el archivo de la variable `IMAGEN`.
    #[test]
    #[ignore = "cambia la imagen de la pantalla del teclado de este PC"]
    fn envia_una_imagen_a_la_pantalla() {
        let start = Instant::now();
        send_picture(std::env::var("IMAGEN").unwrap().as_ref(), FitMode::Cover, Smoothness::Fast, |_| {}).unwrap();
        eprintln!("enviada en {:.1?}", start.elapsed());
        assert!(Keyboard::open().unwrap().shown().is_some(), "el teclado sigue atendiendo");
    }

    /// Las recorre y las deja apagadas. Lo que se ve en las tiras hay que mirarlo.
    #[test]
    #[ignore = "cambia las tiras del teclado de este PC"]
    fn las_tiras_no_tocan_las_teclas() {
        let before = Keyboard::open().unwrap().shown().unwrap();
        for strips in [Strips::Rainbow, Strips::Cycle, Strips::Fixed, Strips::Breathing, Strips::Off] {
            save_strips(strips).unwrap();
            thread::sleep(Duration::from_secs(2));
            assert_eq!(Keyboard::open().unwrap().shown().unwrap(), before, "{strips:?}");
        }
    }

    /// Las deja en el color de la variable `COLOR`, contado desde 0.
    #[test]
    #[ignore = "cambia las tiras del teclado de este PC"]
    fn las_tiras_se_quedan_en_un_color() {
        assert!(save_strip_color(std::env::var("COLOR").unwrap().parse().unwrap(), || false).unwrap());
        assert!(!save_strip_color(6, || true).unwrap(), "se puede dejar a medias");
        save_strips(Strips::Fixed).unwrap();
    }
}
