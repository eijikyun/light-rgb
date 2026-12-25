//! Dibuja los iconos SVG de `ui/assets/icons`. Entiende justo lo que usan: círculos y trazos con las
//! órdenes `M`, `L`, `C` y `Z`, a línea o rellenos. Así no hace falta una biblioteca de SVG.

use eframe::egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2};

pub const RAM: &str = include_str!("../../ui/assets/icons/device/ram.svg");
pub const KEYBOARD: &str = include_str!("../../ui/assets/icons/device/teclado.svg");
pub const FAN: &str = include_str!("../../ui/assets/icons/device/ventilador.svg");
pub const SCREEN: &str = include_str!("../../ui/assets/icons/device/pantalla.svg");
pub const BOARD: &str = include_str!("../../ui/assets/icons/device/placa.svg");
pub const GLOBAL: &str = include_str!("../../ui/assets/icons/device/global.svg");

const CURVE_STEPS: usize = 8;

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let start = tag.find(&format!(" {name}=\""))? + name.len() + 3;
    tag[start..].split('"').next()
}

/// Trazos de una orden `d`, y si cada uno está cerrado.
fn path(d: &str) -> Vec<(Vec<Pos2>, bool)> {
    let mut out: Vec<(Vec<Pos2>, bool)> = Vec::new();
    let mut cuts: Vec<usize> = d.match_indices(|c: char| c.is_ascii_alphabetic()).map(|(i, _)| i).collect();
    cuts.push(d.len());
    for part in cuts.windows(2).map(|w| &d[w[0]..w[1]]) {
        let n: Vec<f32> = part[1..].split_whitespace().filter_map(|v| v.parse().ok()).collect();
        let points: Vec<Pos2> = n.chunks_exact(2).map(|c| pos2(c[0], c[1])).collect();
        match (&part[..1], out.last_mut()) {
            ("M", _) => out.push((points, false)),
            ("L", Some((line, _))) => line.extend(points),
            ("C", Some((line, _))) => {
                for c in points.chunks_exact(3) {
                    let from = *line.last().expect("un trazo empieza por M");
                    line.extend((1..=CURVE_STEPS).map(|i| {
                        let t = i as f32 / CURVE_STEPS as f32;
                        let u = 1.0 - t;
                        let at = from.to_vec2() * (u * u * u)
                            + c[0].to_vec2() * (3.0 * u * u * t)
                            + c[1].to_vec2() * (3.0 * u * t * t)
                            + c[2].to_vec2() * (t * t * t);
                        at.to_pos2()
                    }));
                }
            }
            ("Z", Some((_, closed))) => *closed = true,
            _ => debug_assert!(false, "orden de SVG sin soporte: {part}"),
        }
    }
    out
}

/// Pinta un SVG de 16×16 con un solo color.
pub fn paint(p: &Painter, rect: Rect, svg: &str, color: Color32) {
    let k = rect.width() / 16.0;
    let at = |q: Pos2| rect.min + q.to_vec2() * k;
    let stroke = Stroke::new(1.4 * k, color);
    for tag in svg.split('<') {
        let filled = attr(tag, "fill") == Some("currentColor");
        if tag.starts_with("circle") {
            let num = |name| attr(tag, name).and_then(|v| v.parse::<f32>().ok()).unwrap_or_default();
            let center = rect.min + vec2(num("cx"), num("cy")) * k;
            if filled {
                p.circle_filled(center, num("r") * k, color);
            } else {
                p.circle_stroke(center, num("r") * k, stroke);
            }
        } else if tag.starts_with("path") {
            for (points, closed) in path(attr(tag, "d").unwrap_or_default()) {
                let points: Vec<Pos2> = points.into_iter().map(at).collect();
                if filled {
                    let shape = eframe::egui::epaint::PathShape { points, closed: true, fill: color, stroke: Stroke::NONE.into() };
                    p.add(shape);
                } else if closed {
                    p.add(Shape::closed_line(points, stroke));
                } else {
                    p.line(points, stroke);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_leen_los_trazos() {
        let p = path("M1 2L3 4 5 6C5 7 6 8 7 8Z M9 9L10 10");
        assert_eq!(p.len(), 2);
        assert!(p[0].1 && !p[1].1);
        assert_eq!((p[0].0.len(), p[0].0[2], *p[0].0.last().unwrap()), (3 + CURVE_STEPS, pos2(5.0, 6.0), pos2(7.0, 8.0)));
    }
}
