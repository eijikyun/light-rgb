//! Efectos que calcula el programa, LED a LED. La vista previa de la ventana y los LEDs de verdad
//! usan estas mismas cuentas.

use super::{RgbApplyParams, RgbEffect};

/// LEDs que se calculan por aparato: de sobra para una cadena de ventiladores.
pub const LEDS: usize = 120;

pub type Rgb = [f32; 3];

fn rgb(c: [u8; 3]) -> Rgb {
    c.map(|v| v as f32 / 255.0)
}

#[allow(dead_code)]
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

/// Color de un punto, sin aplicar el brillo. `ring` va de 0 a 1 alrededor del ventilador número `unit`.
pub fn color(p: &RgbApplyParams, unit: usize, ring: f32, t: f64) -> Rgb {
    let ring = if p.reverse { 1.0 - ring } else { ring };
    let (c1, c2) = (rgb([p.r, p.g, p.b]), rgb(p.color2));
    let t = t * [0.6, 1.15, 2.0][p.speed.min(2) as usize];
    match p.effect {
        RgbEffect::Off => [0.0; 3],
        RgbEffect::Static => c1,
        RgbEffect::Breathing => dim(c1, 0.6 + 0.4 * (t as f32 * 2.2).sin()),
        RgbEffect::Rainbow => hue(turn(t, 0.2) + ring + unit as f32 * 0.2),
        RgbEffect::Spin => dim(c1, tail(turn(t, 0.55), ring, 0.65)),
        RgbEffect::DoubleSpin => {
            let head = turn(t, 0.45);
            let (a, b) = (tail(head, ring, 0.45), tail(head + 0.5, ring, 0.45));
            std::array::from_fn(|i| (c1[i] * a + c2[i] * b).min(1.0))
        }
        RgbEffect::RainbowSpin => hue(ring - turn(t, 0.4)),
    }
}

/// Un cuadro completo, con el brillo aplicado. Todos los ventiladores se suponen iguales.
pub fn frame(p: &RgbApplyParams, t: f64, out: &mut Vec<[u8; 3]>) {
    let per_fan = p.leds.max(1) as usize;
    let level = p.brightness.min(100) as f32 / 100.0;
    out.clear();
    out.extend((0..LEDS).map(|i| {
        let ring = (i % per_fan) as f32 / per_fan as f32;
        color(p, i / per_fan, ring, t).map(|v| (v * level * 255.0).round() as u8)
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_luz_da_la_vuelta_al_ventilador() {
        let mut p = RgbApplyParams { effect: RgbEffect::Spin, r: 255, brightness: 100, speed: 0, leds: 12, ..Default::default() };
        let brightest = |p: &RgbApplyParams, t: f64| {
            let mut leds = Vec::new();
            frame(p, t, &mut leds);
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
        frame(&p, 1.0, &mut leds);
        assert!(leds.iter().all(|c| *c == [0; 3]));
    }
}
