//! Efectos que calcula el programa, LED a LED. La vista previa de la ventana y los LEDs de verdad
//! usan estas mismas cuentas.

use super::fury::{MAX_MODULES, MODULE_LEDS};
use super::keyboard;
use super::{CustomEffect, Motion, Paint, RgbApplyParams, RgbEffect};
use crate::music::{BANDS, Sound};
use std::f32::consts::TAU;

/// LEDs que se calculan por aparato: de sobra para una cadena de ventiladores.
pub const LEDS: usize = 120;

pub type Rgb = [f32; 3];

/// Porciones de la pantalla, en el sentido de las agujas del reloj desde la derecha.
pub const SECTORS: usize = 12;
/// La RAM no es un anillo: cada módulo enseña una mitad de la pantalla, y cada LED, una franja.
pub const RAM_COLS: usize = 2;
/// Los sectores y, detrás, las franjas de la RAM.
pub type Sectors = [Rgb; SECTORS + RAM_COLS * MODULE_LEDS];
pub const DARK: Sectors = [[0.0; 3]; SECTORS + RAM_COLS * MODULE_LEDS];

/// Lo que enseña la vista previa si no se está siguiendo la pantalla.
pub fn sample_screen(t: f64) -> Sectors {
    std::array::from_fn(|i| dim(hue(0.5 + 0.35 * swing(i as f32 / SECTORS as f32 + turn(t, 0.05))), 0.9))
}

/// Los colores de la música: en los sectores, una franja del sonido en cada uno, de grave a agudo, con su fuerza. La
/// RAM es lenta, así que sus colores solo cambian cada 16 golpes y el ritmo lo lleva su brillo. `tone` es el tono de
/// esa canción.
pub fn music(sound: &Sound, tone: f32) -> Sectors {
    const { assert!(BANDS == SECTORS) };
    let tone = tone + (sound.beat / 16.0).floor() as f32 * 0.13;
    std::array::from_fn(|i| {
        if i < SECTORS {
            dim(hue(tone + i as f32 * 0.04), 0.04 + 0.96 * sound.bands[i].powf(1.4))
        } else {
            let (unit, led) = ((i - SECTORS) / MODULE_LEDS, (i - SECTORS) % MODULE_LEDS);
            hue(tone + led as f32 * 0.03 + unit as f32 * 0.12)
        }
    })
}

/// Lluvia sobre los colores de la escena: gotas azules sueltas que se encienden y se apagan; en la RAM, una gota que
/// baja por cada módulo.
pub fn rain(scene: &Sectors, t: f64) -> Sectors {
    const DROP: Rgb = [0.12, 0.45, 1.0];
    std::array::from_fn(|i| {
        let calm = dim(scene[i], 0.55);
        let drop = if i < SECTORS {
            let x = t * 2.2 + hash(i as u32, 77) as f64;
            let falls = hash(i as u32, x.floor() as i64 as u32) < 0.4;
            if falls { (1.0 - x.rem_euclid(1.0) as f32).powi(2) } else { 0.0 }
        } else {
            let (unit, led) = ((i - SECTORS) / MODULE_LEDS, (i - SECTORS) % MODULE_LEDS);
            // El LED 0 es el de abajo.
            let at = MODULE_LEDS - 1 - (t * 4.0 + unit as f64 * 5.0).rem_euclid(MODULE_LEDS as f64) as usize;
            (at == led) as u8 as f32
        };
        mix(calm, DROP, drop * 0.9)
    })
}

fn top(c: Rgb) -> f32 {
    c[0].max(c[1]).max(c[2])
}

/// Dónde está el LED: la RAM es una barra, el ventilador un anillo y la tecla está en su sitio del teclado.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Ram,
    Fan,
    /// `unit` es el número de tecla y `ring` no cuenta.
    Key,
}

fn rgb(c: [u8; 3]) -> Rgb {
    c.map(|v| v as f32 / 255.0)
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

fn dim(c: Rgb, k: f32) -> Rgb {
    c.map(|v| v * k)
}

/// Color puro del arcoíris para un tono de 0 a 1.
pub fn hue(h: f32) -> Rgb {
    [0.0, 4.0, 2.0].map(|n| (((h * 6.0 + n).rem_euclid(6.0) - 3.0).abs() - 1.0).clamp(0.0, 1.0))
}

/// Vueltas dadas a `hz` por segundo, de 0 a 1.
fn turn(t: f64, hz: f64) -> f32 {
    (t * hz).rem_euclid(1.0) as f32
}

/// Luz con cola: 1 en la cabeza y 0 a `len` vueltas por detrás.
fn tail(head: f32, at: f32, len: f32) -> f32 {
    (1.0 - (head - at).rem_euclid(1.0) / len).max(0.0).powi(2)
}

/// Número de 0 a 1 siempre igual para las mismas entradas.
fn hash(a: u32, b: u32) -> f32 {
    let mut x = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77);
    x = (x ^ (x >> 15)).wrapping_mul(0x2C1B_3C6D);
    ((x ^ (x >> 12)) & 0xFFFF) as f32 / 65535.0
}

/// Valor al azar que cambia con suavidad `hz` veces por segundo.
fn noise(seed: u32, t: f64, hz: f64) -> f32 {
    let x = t * hz;
    let (i, f) = (x.floor() as i64 as u32, x.rem_euclid(1.0) as f32);
    let (a, b) = (hash(seed, i), hash(seed, i.wrapping_add(1)));
    a + (b - a) * f * f * (3.0 - 2.0 * f)
}

/// Subida y bajada suave, de 0 a 1.
fn swing(x: f32) -> f32 {
    0.5 - 0.5 * (x * TAU).cos()
}

/// Color de la paleta en `x`, que da la vuelta de 1 a 0.
fn palette(c: &CustomEffect, x: f32) -> Rgb {
    let n = c.colors.len();
    if n == 0 {
        return [0.0; 3];
    }
    let x = x.rem_euclid(1.0) * n as f32;
    let i = (x as usize).min(n - 1);
    let f = if c.smooth { x - i as f32 } else { 0.0 };
    mix(rgb(c.colors[i]), rgb(c.colors[(i + 1) % n]), f)
}

/// Color del dibujo en ese punto. `ring` puede salirse de 0 a 1: el dibujo da la vuelta.
fn painted(c: &CustomEffect, paint: &Paint, part: Part, unit: usize, ring: f32, led: u32, t: f64) -> Rgb {
    let rows = if part == Part::Fan { &paint.fans } else { &paint.ram };
    let at = |unit: i64, ring: f32| {
        let Some(row) = rows.get(unit.rem_euclid(rows.len().max(1) as i64) as usize).filter(|r| !r.is_empty()) else {
            return [0.0; 3];
        };
        let n = row.len();
        // En el ventilador el LED 0 está en el punto 0; en la RAM, cada LED ocupa el centro de su tramo.
        let x = ring.rem_euclid(1.0) * n as f32 - if part == Part::Fan { 0.0 } else { 0.5 };
        if !c.smooth {
            return rgb(row[(x + 0.5 + 1e-3).floor().max(0.0) as usize % n]);
        }
        let i = x.floor();
        let get = |i: i64| rgb(row[i.rem_euclid(n as i64) as usize]);
        mix(get(i as i64), get(i as i64 + 1), x - i)
    };
    let still = || at(unit as i64, ring);
    match c.motion {
        // El pulso va en `pulse`.
        Motion::Still | Motion::Fade | Motion::Pulse => still(),
        Motion::Spin => at(unit as i64, ring - turn(t, 0.3)),
        Motion::Wave => {
            // Todo el dibujo pasa de un ventilador o módulo al siguiente.
            let n = rows.len().max(1) as f64;
            let x = unit as f32 + ring - turn(t, 0.4 / n) * n as f32;
            at(x.floor() as i64, x)
        }
        Motion::Bounce => at(unit as i64, ring + 0.25 - 0.5 * swing(turn(t, 0.25))),
        Motion::Twinkle => {
            let blink = swing(turn(t, 0.2 + 0.3 * hash(led, 1) as f64) + hash(led, 2));
            dim(still(), 0.1 + 0.9 * blink.powi(2))
        }
    }
}

/// Color del dibujo en una tecla. Al moverse, cada fila de teclas da la vuelta de un lado al otro.
fn painted_key(c: &CustomEffect, keys: &[[u8; 3]], key: usize, reverse: bool, t: f64) -> Rgb {
    let get = |i: usize| rgb(keys.get(i).copied().unwrap_or_default());
    let shift = match c.motion {
        Motion::Still | Motion::Fade | Motion::Pulse => return get(key),
        Motion::Twinkle => {
            let blink = swing(turn(t, 0.2 + 0.3 * hash(key as u32, 1) as f64) + hash(key as u32, 2));
            return dim(get(key), 0.1 + 0.9 * blink.powi(2));
        }
        Motion::Spin | Motion::Wave => turn(t, 0.3),
        Motion::Bounce => 0.5 * swing(turn(t, 0.25)) - 0.25,
    };
    let place = |i: usize| keyboard::place(i).0;
    let x = (place(key) + if reverse { shift } else { -shift }).rem_euclid(1.0);
    let all = keyboard::model().keys;
    let row = (0..all.len()).filter(|&i| all[i].2.abs_diff(all[key].2) < 10);
    get(row.min_by(|a, b| (place(*a) - x).abs().total_cmp(&(place(*b) - x).abs())).unwrap_or(key))
}

/// Punto del efecto que le toca a una tecla: los giros van alrededor del teclado y lo demás, de izquierda a derecha.
fn key_ring(p: &RgbApplyParams, key: usize) -> f32 {
    let (x, y) = keyboard::place(key);
    let turns = match p.effect {
        RgbEffect::Spin | RgbEffect::DoubleSpin | RgbEffect::RainbowSpin | RgbEffect::Screen => true,
        RgbEffect::Custom => p.custom.as_ref().is_some_and(|c| c.motion == Motion::Spin),
        _ => false,
    };
    if turns { ((y - 0.5).atan2(x - 0.5) / TAU).rem_euclid(1.0) } else { x }
}

fn custom(c: &CustomEffect, unit: usize, ring: f32, led: u32, t: f64) -> Rgb {
    let width = (c.width as f32 / 100.0).clamp(0.05, 1.0);
    match c.motion {
        Motion::Still => palette(c, ring),
        Motion::Spin if width == 1.0 => palette(c, ring - turn(t, 0.4)),
        Motion::Spin => {
            // Los colores se reparten desde la cabeza hasta el final de la cola.
            let x = (turn(t, 0.4) - ring).rem_euclid(1.0) / width;
            let n = c.colors.len().max(1) as f32;
            let last = if c.smooth { (n - 1.0) / n } else { 0.999 };
            dim(palette(c, x.min(1.0) * last), ((1.0 - x) / 0.2).clamp(0.0, 1.0))
        }
        Motion::Wave => palette(c, (ring + unit as f32) / 3.0 - turn(t, 0.2)),
        Motion::Bounce => {
            let far = (ring - swing(turn(t, 0.3))).abs();
            dim(palette(c, ring), (1.0 - far / width).max(0.0).powi(2))
        }
        Motion::Fade => palette(c, turn(t, 0.25 / c.colors.len().max(1) as f64)),
        Motion::Pulse => {
            let n = c.colors.len().max(1);
            let beat = turn(t, 0.4 / n as f64) * n as f32;
            let color = c.colors.get(beat as usize % n).copied().unwrap_or_default();
            dim(rgb(color), swing(beat.fract()))
        }
        Motion::Twinkle => {
            let blink = swing(turn(t, 0.2 + 0.3 * hash(led, 1) as f64) + hash(led, 2));
            dim(palette(c, hash(led, 5)), blink.powi(4))
        }
    }
}

/// Si un LED de la RAM está en el bloque que va y viene. Avanza de LED en LED: cada paso enciende uno y
/// apaga otro, y son tan pocos datos que no da tirones.
fn in_block(ring: f32, t: f64) -> bool {
    const BLOCK: usize = 3;
    let go = 1.0 - (2.0 * turn(t, 0.3) - 1.0).abs();
    let first = (go * (MODULE_LEDS - BLOCK + 1) as f32).min((MODULE_LEDS - BLOCK) as f32) as usize;
    (first..first + BLOCK).contains(&((ring * MODULE_LEDS as f32) as usize).min(MODULE_LEDS - 1))
}

/// Tiempo del efecto según su velocidad.
fn pace(p: &RgbApplyParams, part: Part, t: f64) -> f64 {
    // La RAM recibe pocos datos por segundo: más despacio se ve continuo.
    let slow = match p.painted() {
        _ if part != Part::Ram => 1.0,
        _ if p.effect == RgbEffect::Fill => 0.65,
        _ if p.bounces() => 0.7,
        _ if p.effect == RgbEffect::Heartbeat => 0.8,
        Some(Motion::Spin | Motion::Wave | Motion::Bounce | Motion::Twinkle) => 0.35,
        _ => 1.0,
    };
    t * slow * [0.6, 1.15, 2.0][p.speed.min(2) as usize]
}

/// Parte del brillo que sube y baja igual en todos los LEDs. Va separada porque en la RAM es un solo dato.
fn pulse(p: &RgbApplyParams, t: f64) -> f32 {
    match p.effect {
        RgbEffect::Fill => ((1.0 - turn(t, 0.3)) / 0.2).min(1.0),
        RgbEffect::Heartbeat => {
            let x = turn(t, 0.75);
            let beat = |at: f32| (-((x - at) / 0.06).powi(2)).exp();
            0.06 + 0.94 * (beat(0.12) + 0.65 * beat(0.34)).min(1.0)
        }
        _ if p.painted() == Some(Motion::Pulse) => 0.12 + 0.88 * swing(turn(t, 0.4)),
        _ => 1.0,
    }
}

/// Color de un punto, sin aplicar el brillo. `ring` va de 0 a 1 alrededor del ventilador número `unit`,
/// o a lo largo de ese módulo de RAM.
pub fn color(p: &RgbApplyParams, screen: &Sectors, part: Part, unit: usize, ring: f32, t: f64) -> Rgb {
    let t = pace(p, part, t);
    dim(shape(p, screen, part, unit, ring, t), pulse(p, t))
}

fn shape(p: &RgbApplyParams, screen: &Sectors, part: Part, unit: usize, ring: f32, t: f64) -> Rgb {
    if let (Part::Key, RgbEffect::Custom, Some(c)) = (part, p.effect, &p.custom)
        && let Some(paint) = c.paint.as_ref().filter(|x| !x.keys.is_empty())
    {
        return painted_key(c, &paint.keys, unit, p.reverse, t);
    }
    let (key, unit, ring) = if part == Part::Key { (Some(unit as u32), 0, key_ring(p, unit)) } else { (None, unit, ring) };
    let ring = if p.reverse { 1.0 - ring } else { ring };
    let (c1, c2) = (rgb([p.r, p.g, p.b]), rgb(p.color2));
    let led = key.unwrap_or((unit * 64 + (ring * p.leds.max(1) as f32) as usize) as u32);
    if part == Part::Ram && p.bounces() {
        let color = p.custom.as_ref().filter(|_| p.effect == RgbEffect::Custom).map_or(c1, |c| palette(c, ring));
        return if in_block(ring, t) { color } else { [0.0; 3] };
    }
    match p.effect {
        RgbEffect::Off => [0.0; 3],
        // El latido va en `pulse`.
        RgbEffect::Static | RgbEffect::Heartbeat => c1,
        RgbEffect::Breathing => dim(c1, 0.6 + 0.4 * (t as f32 * 2.2).sin()),
        RgbEffect::Rainbow => hue(turn(t, 0.2) + ring + unit as f32 * 0.2),
        RgbEffect::Spin => dim(c1, tail(turn(t, 0.55), ring, 0.65)),
        RgbEffect::DoubleSpin => {
            let head = turn(t, 0.45);
            let (a, b) = (tail(head, ring, 0.45), tail(head + 0.5, ring, 0.45));
            std::array::from_fn(|i| (c1[i] * a + c2[i] * b).min(1.0))
        }
        RgbEffect::RainbowSpin => hue(ring - turn(t, 0.4)),
        RgbEffect::Cycle => hue(turn(t, 0.08)),
        RgbEffect::Wave => mix(c1, c2, swing(ring + unit as f32 * 0.25 - turn(t, 0.3))),
        RgbEffect::Bounce => {
            let far = (ring - swing(turn(t, 0.3))).abs();
            dim(c1, (1.0 - far / 0.3).max(0.0).powi(2))
        }
        RgbEffect::Fill => {
            // Se llena, espera un poco y se apaga entero.
            let x = turn(t, 0.3);
            dim(c1, ((x / 0.65 * 1.1 - ring) / 0.1).clamp(0.0, 1.0))
        }
        RgbEffect::Alternate => if (ring < 0.5) == (turn(t, 0.9) < 0.5) { c1 } else { c2 },
        RgbEffect::Twinkle => {
            let blink = swing(turn(t, 0.2 + 0.3 * hash(led, 1) as f64) + hash(led, 2));
            mix(dim(c2, 0.15), c1, blink.powi(6))
        }
        RgbEffect::Fire => {
            let heat = 0.65 * noise(led, t, 5.0) + 0.35 * noise(led + 9000, t, 11.0);
            dim(mix([1.0, 0.06, 0.0], [1.0, 0.5, 0.04], heat), 0.3 + 0.7 * heat)
        }
        RgbEffect::Aurora => {
            let band = swing(ring + unit as f32 * 0.3 - turn(t, 0.09));
            let glow = swing(2.0 * ring + turn(t, 0.14));
            dim(hue(0.36 + 0.4 * band), 0.35 + 0.65 * glow)
        }
        RgbEffect::Storm => {
            let x = t * 1.6;
            let (slot, f) = (x.floor() as i64 as u32, x.rem_euclid(1.0) as f32);
            // Uno de cada cuatro huecos trae un rayo, con su segundo destello.
            let bolt = if hash(slot, 3) < 0.27 { (1.0 - f).powi(5).max((1.0 - (f - 0.3).abs() / 0.12).max(0.0) * 0.7) } else { 0.0 };
            mix(dim(c1, 0.1 + 0.08 * noise(led, t, 1.0)), [1.0; 3], bolt)
        }
        RgbEffect::Music if part != Part::Ram => {
            let kick = top(screen[0]).max(top(screen[1])).max(top(screen[2]));
            if let Some(key) = key {
                // Ecualizador: cada columna de teclas es una franja y sube con su fuerza.
                let (x, y) = keyboard::place(key as usize);
                let band = screen[((x * SECTORS as f32) as usize).min(SECTORS - 1)];
                let level = top(band);
                let lit = ((level * 1.15 - (1.0 - y)) / 0.18 + 1.0).clamp(0.0, 1.0);
                dim(band, (0.1 + 0.9 * lit) / level.max(0.04) * (0.55 + 0.45 * kick))
            } else {
                // Los graves abajo y los agudos arriba, igual por los dos lados; el bombo enciende todo.
                let x = (1.0 - (2.0 * (ring + 0.25).rem_euclid(1.0) - 1.0).abs()) * (SECTORS - 1) as f32;
                let i = (SECTORS - 1).min(x as usize);
                let c = mix(screen[i], screen[(i + 1).min(SECTORS - 1)], x.fract());
                mix(c, dim(screen[0], 1.0 / top(screen[0]).max(0.04)), 0.35 * kick * kick).map(|v| v * (0.45 + 0.55 * kick))
            }
        }
        RgbEffect::Screen | RgbEffect::Music if part == Part::Ram => {
            let led = ((ring * MODULE_LEDS as f32) as usize).min(MODULE_LEDS - 1);
            screen[SECTORS + unit % RAM_COLS * MODULE_LEDS + led]
        }
        RgbEffect::Screen | RgbEffect::Music => {
            let x = ring * SECTORS as f32;
            let i = x as usize;
            mix(screen[i % SECTORS], screen[(i + 1) % SECTORS], x.fract())
        }
        RgbEffect::Custom => p.custom.as_ref().map_or(c1, |c| match &c.paint {
            Some(paint) => painted(c, paint, part, unit, ring, led, t),
            None => custom(c, unit, ring, led, t),
        }),
    }
}

/// Un cuadro completo, con el brillo aplicado. Todos los ventiladores se suponen iguales.
pub fn frame(p: &RgbApplyParams, screen: &Sectors, t: f64, out: &mut Vec<[u8; 3]>) {
    let per_fan = p.leds.max(1) as usize;
    let level = p.brightness.min(100) as f32 / 100.0;
    out.clear();
    out.extend((0..LEDS).map(|i| {
        let ring = (i % per_fan) as f32 / per_fan as f32;
        color(p, screen, Part::Fan, i / per_fan, ring, t).map(|v| (v * level * 255.0).round() as u8)
    }));
}

/// Lo mismo para el teclado: un color por tecla.
pub fn keyboard_frame(p: &RgbApplyParams, screen: &Sectors, t: f64, out: &mut Vec<[u8; 3]>) {
    let level = p.brightness.min(100) as f32 / 100.0;
    out.clear();
    out.extend((0..keyboard::model().keys.len()).map(|k| color(p, screen, Part::Key, k, 0.0, t).map(|v| (v * level * 255.0).round() as u8)));
}

/// Lo mismo para la RAM, que recibe aparte el brillo.
pub fn ram_frame(p: &RgbApplyParams, screen: &Sectors, t: f64) -> (Vec<[u8; 3]>, u8) {
    let t = pace(p, Part::Ram, t);
    let leds = (0..MAX_MODULES * MODULE_LEDS).map(|i| {
        let ring = ((i % MODULE_LEDS) as f32 + 0.5) / MODULE_LEDS as f32;
        shape(p, screen, Part::Ram, i / MODULE_LEDS, ring, t).map(|v| (v * 255.0).round() as u8)
    });
    (leds.collect(), (p.brightness.min(100) as f32 * pulse(p, t)).round() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;


    #[test]
    fn todos_los_efectos_se_mueven_sin_salirse() {
        for effect in RgbEffect::ALL {
            let p = RgbApplyParams { effect, ..Default::default() };
            let mut seen = std::collections::HashSet::new();
            for i in 0..400 {
                let c = color(&p, &DARK, Part::Fan, i % 5, (i % 13) as f32 / 13.0, 1e6 + i as f64 * 0.05);
                assert!(c.iter().all(|v| (-1e-4..=1.0001).contains(v)), "{effect:?}: {c:?}");
                let mut leds = Vec::new();
                frame(&p, &DARK, 1e6 + i as f64 * 0.05, &mut leds);
                seen.insert(leds);
            }
            assert_eq!(seen.len() > 1, !matches!(effect, RgbEffect::Static | RgbEffect::Off | RgbEffect::Screen), "{effect:?}");
        }
    }

    #[test]
    fn la_musica_mueve_las_luces() {
        let p = RgbApplyParams { effect: RgbEffect::Music, brightness: 100, ..Default::default() };
        let look = |bass: f32, high: f32| {
            let mut sound = Sound { beat: 3.0, ..Default::default() };
            sound.bands[..3].fill(bass);
            sound.bands[8..].fill(high);
            let screen = music(&sound, 0.3);
            let (mut fan, mut keys) = (Vec::new(), Vec::new());
            frame(&p, &screen, 0.0, &mut fan);
            keyboard_frame(&p, &screen, 0.0, &mut keys);
            let sum = |v: &[[u8; 3]]| v.iter().flatten().map(|c| *c as u32).sum::<u32>();
            (sum(&fan), sum(&keys), ram_frame(&p, &screen, 0.0).0)
        };
        let (quiet, kick, both) = (look(0.0, 0.0), look(1.0, 0.0), look(1.0, 1.0));
        assert!(quiet.0 * 4 < kick.0 && kick.0 < both.0, "{} {} {}", quiet.0, kick.0, both.0);
        assert!(quiet.1 * 3 < kick.1 && kick.1 < both.1, "{} {} {}", quiet.1, kick.1, both.1);
        assert_eq!(quiet.2, both.2, "los colores de la RAM no cambian con cada golpe");
        let wet = rain(&[[0.2; 3]; SECTORS + RAM_COLS * MODULE_LEDS], 5.0);
        assert_eq!((0..MODULE_LEDS).filter(|i| wet[SECTORS + i][2] > 0.5).count(), 1, "una gota en cada módulo");
    }

    #[test]
    fn los_personalizados_usan_sus_colores() {
        let look = |motion, smooth, colors: &[[u8; 3]]| {
            let c = CustomEffect { id: "x".into(), name: "x".into(), colors: colors.into(), motion, smooth, width: 40, paint: None };
            let p = RgbApplyParams { effect: RgbEffect::Custom, custom: Some(c), brightness: 100, ..Default::default() };
            let mut all = Vec::new();
            for i in 0..200 {
                let mut leds = Vec::new();
                frame(&p, &DARK, i as f64 * 0.05, &mut leds);
                all.extend(leds);
            }
            all
        };
        for motion in [Motion::Spin, Motion::Wave, Motion::Bounce, Motion::Fade, Motion::Pulse, Motion::Twinkle, Motion::Still] {
            let leds = look(motion, true, &[[255, 0, 0], [0, 0, 255]]);
            assert!(leds.iter().all(|c| c[1] == 0), "{motion:?} saca un color que no se eligió");
            assert!(leds.iter().any(|c| c[0] > 180) && leds.iter().any(|c| c[2] > 180), "{motion:?} no usa los dos");
            look(motion, false, &[]);
        }
        let hard = look(Motion::Fade, false, &[[255, 0, 0], [0, 0, 255]]);
        assert!(hard.iter().all(|c| *c == [255, 0, 0] || *c == [0, 0, 255]), "sin mezcla");
    }

    #[test]
    fn el_dibujo_llega_a_cada_led() {
        let row = |s: u8| (0..12).map(|i| [s, i * 20, 255 - i * 9]).collect::<Vec<_>>();
        let paint = Paint { ram: vec![row(1), row(2)], fans: vec![row(3)[..8].to_vec(), row(4)[..8].to_vec()], keys: vec![] };
        for smooth in [true, false] {
            let mut c = CustomEffect { id: "x".into(), name: "x".into(), colors: vec![], motion: Motion::Still, smooth, width: 40, paint: Some(paint.clone()) };
            let mut p = RgbApplyParams { effect: RgbEffect::Custom, custom: Some(c.clone()), brightness: 100, leds: 8, ..Default::default() };
            let mut leds = Vec::new();
            frame(&p, &DARK, 3.3, &mut leds);
            assert_eq!(leds[..16], paint.fans.concat(), "cada LED con su color");
            assert_eq!(leds[16..32], leds[..16], "y se repite en los siguientes");
            let (ram, level) = ram_frame(&p, &DARK, 3.3);
            assert_eq!((&ram[..24], level), (&paint.ram.concat()[..], 100));
            for motion in [Motion::Spin, Motion::Wave, Motion::Bounce, Motion::Pulse, Motion::Twinkle] {
                c.motion = motion;
                p.custom = Some(c.clone());
                let mut seen = std::collections::HashSet::new();
                for i in 0..100 {
                    frame(&p, &DARK, i as f64 * 0.05, &mut leds);
                    seen.insert(leds.clone());
                }
                assert!(seen.len() > 4, "{motion:?} se mueve");
            }
        }
        let empty = CustomEffect { id: "x".into(), name: "x".into(), colors: vec![], motion: Motion::Wave, smooth: true, width: 40, paint: Some(Paint::default()) };
        let p = RgbApplyParams { effect: RgbEffect::Custom, custom: Some(empty), ..Default::default() };
        assert_eq!(color(&p, &DARK, Part::Fan, 1, 0.3, 1.0), [0.0; 3], "sin dibujo, apagado");
    }

    #[test]
    fn cada_tecla_tiene_su_color() {
        let mut out = Vec::new();
        for effect in RgbEffect::ALL {
            let p = RgbApplyParams { effect, brightness: 100, ..Default::default() };
            let mut seen = std::collections::HashSet::new();
            for i in 0..200 {
                keyboard_frame(&p, &DARK, i as f64 * 0.05, &mut out);
                assert_eq!(out.len(), keyboard::model().keys.len());
                seen.insert(out.clone());
            }
            assert_eq!(seen.len() > 1, !matches!(effect, RgbEffect::Static | RgbEffect::Off | RgbEffect::Screen), "{effect:?}");
        }
        let keys: Vec<[u8; 3]> = (0..keyboard::model().keys.len()).map(|i| [i as u8, 255 - i as u8, 7]).collect();
        let paint = Paint { keys: keys.clone(), ..Default::default() };
        let mut c = CustomEffect { id: "x".into(), name: "x".into(), colors: vec![], motion: Motion::Still, smooth: true, width: 40, paint: Some(paint) };
        let look = |c: &CustomEffect, t: f64| {
            let p = RgbApplyParams { effect: RgbEffect::Custom, custom: Some(c.clone()), brightness: 100, ..Default::default() };
            let mut out = Vec::new();
            keyboard_frame(&p, &DARK, t, &mut out);
            out
        };
        assert_eq!(look(&c, 2.0), keys, "quieto, tal como se pintó");
        c.motion = Motion::Wave;
        let moved = look(&c, 1.0);
        assert!(moved != keys && moved[..14].iter().all(|k| keys[..14].contains(k)), "cada fila se mueve en su sitio");
    }

    #[test]
    fn el_vaiven_de_la_ram_va_y_vuelve() {
        let p = RgbApplyParams { effect: RgbEffect::Bounce, r: 255, g: 255, b: 255, speed: 2, ..Default::default() };
        let lap = 1.0 / (0.3 * 0.7 * 2.0);
        let mut path: Vec<usize> = Vec::new();
        for i in 0..200 {
            let (leds, _) = ram_frame(&p, &DARK, lap * i as f64 / 200.0);
            let lit: Vec<usize> = (0..MODULE_LEDS).filter(|&l| leds[l] != [0; 3]).collect();
            assert!(lit.len() == 3 && lit[2] == lit[0] + 2, "un bloque entero: {lit:?}");
            if path.last() != Some(&lit[0]) {
                path.push(lit[0]);
            }
        }
        let there_and_back: Vec<usize> = (0..=9).chain((0..9).rev()).collect();
        assert_eq!(path, there_and_back, "de LED en LED, hasta el final y de vuelta");
        // Dos LEDs de tres colores más abrir, cerrar y elegir módulo caben en lo que dura un paso.
        assert!(lap / 20.0 > 8.0 * 0.014, "a la RAM le da tiempo");
    }

    #[test]
    fn el_latido_de_la_ram_da_dos_golpes() {
        for speed in 0..3 {
            let p = RgbApplyParams { effect: RgbEffect::Heartbeat, brightness: 100, speed, ..Default::default() };
            let lap = 1.0 / (0.75 * 0.8 * [0.6, 1.15, 2.0][speed as usize]);
            // Como llega a la RAM: un dato cada 60 ms o algo menos.
            let frames: Vec<_> = (0..(lap / 0.06) as usize).map(|i| ram_frame(&p, &DARK, i as f64 * 0.06)).collect();
            assert!(frames.iter().all(|f| f.0 == frames[0].0), "solo cambia el brillo");
            let level = |i: usize| frames.get(i).map_or(0, |f| f.1);
            let peaks = (1..frames.len()).filter(|&i| level(i) > 25 && level(i) > level(i - 1) && level(i) >= level(i + 1)).count();
            assert_eq!(peaks, 2, "velocidad {speed}: {:?}", frames.iter().map(|f| f.1).collect::<Vec<_>>());
        }
    }

    #[test]
    fn la_ram_se_llena_poco_a_poco() {
        let p = RgbApplyParams { effect: RgbEffect::Fill, r: 255, g: 0, b: 0, brightness: 80, ..Default::default() };
        let lap = 1.0 / (0.3 * 0.65 * 1.15);
        let frames: Vec<_> = (0..200).map(|i| ram_frame(&p, &DARK, lap * i as f64 / 200.0)).collect();
        for pair in frames.windows(2) {
            let changed = pair[0].0[..MODULE_LEDS].iter().zip(&pair[1].0).filter(|(a, b)| a != b).count();
            assert!(changed <= 2, "pocos datos por cuadro: {changed}");
            assert!(pair[0].0.iter().zip(&pair[1].0).all(|(a, b)| a[0] <= b[0]), "nunca retrocede");
        }
        assert!(frames[130].0.iter().all(|c| *c == [255, 0, 0]) && frames[100].1 == 80, "llena y a su brillo");
        assert!(frames[199].1 < 5, "se apaga con el brillo");
    }

    #[test]
    fn la_luz_da_la_vuelta_al_ventilador() {
        let mut p = RgbApplyParams { effect: RgbEffect::Spin, r: 255, brightness: 100, speed: 0, leds: 12, ..Default::default() };
        let brightest = |p: &RgbApplyParams, t: f64| {
            let mut leds = Vec::new();
            frame(p, &DARK, t, &mut leds);
            assert_eq!(leds.len(), LEDS);
            assert_eq!(leds[..12], leds[12..24], "todos los ventiladores van a la vez");
            (0..12).max_by_key(|&i| leds[i][0]).unwrap()
        };
        let lap = 1.0 / (0.55 * 0.6);
        let path: Vec<_> = (0..12).map(|i| brightest(&p, lap * (i as f64 + 0.5) / 12.0)).collect();
        assert_eq!(path, (0..12).collect::<Vec<_>>());
        p.reverse = true;
        assert!(brightest(&p, lap * 0.3) > brightest(&p, lap * 0.5), "al revés");
        p.brightness = 0;
        let mut leds = Vec::new();
        frame(&p, &DARK, 1.0, &mut leds);
        assert!(leds.iter().all(|c| *c == [0; 3]));
    }
}
