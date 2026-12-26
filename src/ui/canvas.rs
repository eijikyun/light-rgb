//! Lienzo para pintar un efecto LED a LED: todos los LEDs en un plano y las herramientas para darles color.

use super::rgb::{MOTIONS, Parts, RgbState, color_field, effect_tile, key_rects, kind, zoomed};
use super::theme::*;
use super::widgets::*;
use super::{App, svg};
use crate::rgb::effects::Part;
use crate::rgb::fury::MODULE_LEDS;
use crate::rgb::keyboard::{self, KEY_HEIGHT};
use crate::rgb::{Motion, Paint};
use eframe::egui::{self, Align2, Color32, Painter, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use std::f32::consts::TAU;

const MAX_FANS: u8 = 6;
type Color = [u8; 3];

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Tool {
    #[default]
    Brush,
    Fill,
    Gradient,
    Erase,
}

const TOOLS: [(Tool, &str, &str); 4] = [
    (Tool::Brush, "Pincel", include_str!("../../ui/assets/icons/rgb/pincel.svg")),
    (Tool::Fill, "Rellenar", include_str!("../../ui/assets/icons/rgb/rellenar.svg")),
    (Tool::Gradient, "Degradado", include_str!("../../ui/assets/icons/rgb/degradado.svg")),
    (Tool::Erase, "Borrar", include_str!("../../ui/assets/icons/rgb/borrador.svg")),
];

/// Un módulo de RAM, un ventilador o el teclado en el plano.
struct Piece {
    part: Part,
    unit: usize,
    rect: Rect,
    leds: Vec<Pos2>,
    /// Forma de cada tecla, si es el teclado.
    caps: Vec<Rect>,
    /// Radio de cada LED.
    size: f32,
}

/// Mismo dibujo con otra cantidad de LEDs.
fn resample(row: &mut Vec<Color>, n: usize) {
    if row.len() != n {
        *row = (0..n).map(|i| row.get(i * row.len() / n).copied().unwrap_or_default()).collect();
    }
}

pub fn blank() -> Paint {
    Paint { ram: vec![vec![[0; 3]; MODULE_LEDS]; 2], fans: vec![Vec::new()], keys: vec![[0; 3]; keyboard::model().keys.len()] }
}

/// Lugar de cada pieza, como en la caja del PC: ventiladores en fila arriba y en columna a la derecha, la RAM en
/// el hueco que dejan y el teclado debajo.
fn layout(area: Rect, ram: usize, [top, side]: [usize; 2], leds: usize, keys: bool) -> Vec<Piece> {
    let mut out = Vec::new();
    let (row, column) = (top.min(1) as f32, side.min(1) as f32);
    let ratio = keyboard::model().size.0 as f32 / keyboard::model().size.1 as f32;
    let desk = match (keys, ram + top + side) {
        (false, _) => 0.0,
        (true, 0) => area.height().min(area.width() / ratio),
        _ => (area.height() * 0.42).min(area.width() * 0.7 / ratio),
    };
    // El ventilador más grande con el que cabe todo.
    let bars = ram as f32 * 34.0;
    let cell = (area.height() / side.max(1) as f32)
        .min((area.height() - bars - desk) / row.max(0.01))
        .min(area.width() / (top as f32 + column).max(0.01))
        .min(if ram > 0 || keys { area.width() * 0.3 } else { f32::MAX })
        .min(230.0);
    let least = if ram > 0 || keys { (area.width() - column * cell).min(620.0) } else { 0.0 };
    let across = (top as f32 * cell).max(least.max(desk * ratio).min(area.width() - column * cell));
    let bar = ((area.height() - row * cell - desk) / ram.max(1) as f32).min(76.0);
    let tall = (row * cell + ram as f32 * bar + desk).max(side as f32 * cell);
    let from = area.center() - vec2(across + column * cell, tall) / 2.0;
    if keys {
        let w = (across - 24.0).min((desk - 28.0) * ratio);
        let center = pos2(from.x + across / 2.0, from.y + tall - desk / 2.0);
        let rect = Rect::from_center_size(center, vec2(w, w / ratio));
        let caps = key_rects(rect);
        let size = KEY_HEIGHT as f32 / 2.0 * w / keyboard::model().size.0 as f32;
        out.push(Piece { part: Part::Key, unit: 0, rect: rect.expand(10.0), leds: caps.iter().map(Rect::center).collect(), caps, size });
    }
    for unit in 0..top + side {
        let center = if unit < top {
            from + vec2((across - top as f32 * cell) / 2.0 + (unit as f32 + 0.5) * cell, cell / 2.0)
        } else {
            from + vec2(across + cell / 2.0, (tall - side as f32 * cell) / 2.0 + ((unit - top) as f32 + 0.5) * cell)
        };
        let rect = Rect::from_center_size(center, Vec2::splat(cell - 12.0));
        // Los LEDs casi se tocan, sin montarse unos sobre otros.
        let half = (std::f32::consts::PI / leds.max(3) as f32).sin();
        let size = ((rect.width() / 2.0 - 6.0) * half / (1.0 + half) * 0.88).min(rect.width() * 0.1);
        let ring = rect.width() / 2.0 - size - 6.0;
        let at = |i: usize| center + Vec2::angled(i as f32 / leds as f32 * TAU) * ring;
        out.push(Piece { part: Part::Fan, unit, rect, leds: (0..leds).map(at).collect(), caps: Vec::new(), size });
    }
    let rest = tall - row * cell - desk;
    for unit in 0..ram {
        let y = from.y + row * cell + (rest - ram as f32 * bar) / 2.0 + bar * (unit as f32 + 0.5);
        // A la izquierda va el nombre.
        let rect = Rect::from_min_max(pos2(from.x + 52.0, y - bar / 2.0 + 6.0), pos2(from.x + across - 10.0, y + bar / 2.0 - 6.0));
        let step = (rect.width() - 16.0) / MODULE_LEDS as f32;
        let leds = (0..MODULE_LEDS).map(|i| pos2(rect.left() + 8.0 + step * (i as f32 + 0.5), y)).collect();
        out.push(Piece { part: Part::Ram, unit, rect, leds, caps: Vec::new(), size: (step * 0.42).min(rect.height() * 0.36) });
    }
    out
}

impl Piece {
    /// Todo el dibujo crece y se mueve junto.
    fn zoom(mut self, center: Pos2, zoom: f32, pan: Vec2) -> Self {
        self.rect = zoomed(self.rect, center, zoom, pan);
        self.leds.iter_mut().for_each(|p| *p = center + (*p - center) * zoom + pan);
        self.caps.iter_mut().for_each(|r| *r = zoomed(*r, center, zoom, pan));
        self.size *= zoom;
        self
    }

    fn touches(&self, led: usize, at: Pos2, margin: f32) -> bool {
        match self.caps.get(led) {
            Some(cap) => cap.expand(margin).contains(at),
            None => self.leds[led].distance(at) <= self.size + margin,
        }
    }
}

impl Paint {
    fn row(&mut self, part: Part, unit: usize) -> &mut Vec<Color> {
        match part {
            Part::Ram => &mut self.ram[unit],
            Part::Fan => &mut self.fans[unit],
            Part::Key => &mut self.keys,
        }
    }
}

impl RgbState {
    pub fn painting(&self) -> bool {
        self.edit.effect == crate::rgb::RgbEffect::Custom && self.edit.custom.as_ref().is_some_and(|c| c.paint.is_some())
    }

    /// Pinta lo que toca el puntero entre dos posiciones.
    fn stroke(&mut self, pieces: &[Piece], from: Pos2, to: Pos2) {
        let (first, second) = (self.edit.color(), self.edit.color2);
        let (tool, reverse) = (self.tool, self.edit.reverse);
        let Some(paint) = self.edit.custom.as_mut().and_then(|c| c.paint.as_mut()) else { return };
        let steps = ((to - from).length() / 4.0).ceil().max(1.0) as usize;
        for s in 0..=steps {
            let at = from.lerp(to, s as f32 / steps as f32);
            for piece in pieces.iter().filter(|p| p.rect.expand(4.0).contains(at)) {
                let row = paint.row(piece.part, piece.unit);
                match tool {
                    Tool::Fill => row.fill(first),
                    Tool::Gradient => {
                        let n = row.len();
                        for (i, led) in row.iter_mut().enumerate() {
                            // En el anillo va y vuelve, para que no haya un corte.
                            let x = match piece.part {
                                Part::Ram => i as f32 / (n - 1).max(1) as f32,
                                Part::Key => keyboard::place(i).0,
                                Part::Fan => 1.0 - (2.0 * i as f32 / n as f32 - 1.0).abs(),
                            };
                            *led = std::array::from_fn(|k| egui::lerp(first[k] as f32..=second[k] as f32, x).round() as u8);
                        }
                    }
                    Tool::Brush | Tool::Erase => {
                        let near = |i: &usize| piece.touches(*i, at, 4.0);
                        let count = row.len();
                        let hit = (0..count).filter(near).min_by(|a, b| {
                            piece.leds[*a].distance(at).total_cmp(&piece.leds[*b].distance(at))
                        });
                        if let Some(i) = hit {
                            row[led_index(piece.part, i, count, reverse)] = if tool == Tool::Erase { [0; 3] } else { first };
                        }
                    }
                }
            }
        }
    }
}

/// LED del dibujo que se ve en la posición `i`; al revés, el dibujo está girado.
fn led_index(part: Part, i: usize, n: usize, reverse: bool) -> usize {
    match (reverse, part) {
        (false, _) | (_, Part::Key) => i,
        (true, Part::Ram) => n - 1 - i,
        (true, Part::Fan) => (n - i) % n,
    }
}

impl App {
    /// El plano con todos los LEDs. Devuelve si algo se está moviendo.
    pub(super) fn canvas(&mut self, ui: &mut Ui, area: Rect, p: &Painter, zoom: f32, t: f64) -> bool {
        let rgb = &mut self.rgb;
        let Parts { ram, fans, keys } = rgb.parts();
        let places = if fans { rgb.fans.map(usize::from) } else { [0; 2] };
        let leds = rgb.edit.leds.max(1) as usize;
        let modules = rgb.ram_count();
        let reverse = rgb.edit.reverse;
        let Some(custom) = &mut rgb.edit.custom else { return false };
        let moving = custom.motion != Motion::Still;
        let Some(paint) = &mut custom.paint else { return false };
        if paint.ram.len() < modules {
            let last = paint.ram.last().cloned().unwrap_or_else(|| vec![[0; 3]; MODULE_LEDS]);
            paint.ram.resize(modules, last);
        }
        paint.ram.iter_mut().for_each(|r| resample(r, MODULE_LEDS));
        paint.fans.iter_mut().for_each(|r| resample(r, leds));
        if keys {
            resample(&mut paint.keys, keyboard::model().keys.len());
        }
        // Un dibujo con menos ventiladores se repite, igual que hacen las luces.
        for i in paint.fans.len()..places.iter().sum() {
            let row = if i == 0 { vec![[0; 3]; leds] } else { paint.fans[i % paint.fans.len()].clone() };
            paint.fans.push(row);
        }

        let resp = ui.interact(area, ui.scope_id().with("lienzo"), Sense::click_and_drag());
        name_field(ui, &resp, "Lienzo de LEDs");
        let resp = resp.on_hover_cursor(egui::CursorIcon::Crosshair);
        // Al acercar, lo que hay bajo el puntero se queda en su sitio.
        let (before, mut pan) = rgb.view;
        if let Some(at) = resp.hover_pos() {
            let from = at - area.center();
            pan = from - (from - pan) * (zoom / before);
        }
        if resp.dragged_by(egui::PointerButton::Secondary) {
            pan += resp.drag_delta();
        }
        let most = area.size() / 2.0 * (zoom - 1.0).max(0.0);
        pan = pan.clamp(-most, most);
        rgb.view = (zoom, pan);
        let pieces: Vec<Piece> = layout(area.shrink(4.0), if ram { modules } else { 0 }, places, leds, keys)
            .into_iter()
            .map(|p| p.zoom(area.center(), zoom, pan))
            .collect();
        if let Some(to) = resp.interact_pointer_pos().filter(|_| resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down())) {
            // Al empezar el trazo no hay nada que unir con lo anterior.
            let from = ui.input(|i| if i.pointer.any_pressed() { to } else { to - i.pointer.delta() });
            rgb.stroke(&pieces, from, to);
        }

        // Cuadrícula de puntos, para que se lea como un plano.
        let (cols, rows) = ((area.width() / 24.0) as usize, (area.height() / 24.0) as usize);
        for i in 0..=cols * rows {
            let at = area.min + vec2((i % cols.max(1)) as f32 + 0.5, (i / cols.max(1)) as f32 + 0.5) * 24.0;
            p.circle_filled(at, 0.8, alpha(MUTED, 0.22));
        }
        let hover = ui.input(|i| i.pointer.hover_pos()).filter(|_| resp.hovered());
        let rgb = &self.rgb;
        let Some(paint) = rgb.edit.custom.as_ref().and_then(|c| c.paint.as_ref()) else { return false };
        for piece in &pieces {
            let (row, name) = match piece.part {
                Part::Ram => (&paint.ram[piece.unit], format!("RAM {}", piece.unit + 1)),
                Part::Fan => (&paint.fans[piece.unit], format!("{}", piece.unit + 1)),
                Part::Key => (&paint.keys, String::new()),
            };
            let hot = hover.is_some_and(|h| piece.rect.expand(4.0).contains(h));
            let whole = hot && matches!(rgb.tool, Tool::Fill | Tool::Gradient);
            let border = Stroke::new(1.0, if whole { CYAN } else { BORDER_STRONG });
            match piece.part {
                Part::Ram | Part::Key => {
                    p.rect_filled(piece.rect, 9.0, alpha(WELL, 0.9));
                    p.rect_stroke(piece.rect, 9.0, border, StrokeKind::Inside);
                    p.text(piece.rect.left_center() - vec2(8.0, 0.0), Align2::RIGHT_CENTER, name, semibold(11.0), MUTED);
                }
                Part::Fan => {
                    p.circle(piece.rect.center(), piece.rect.width() / 2.0, alpha(WELL, 0.9), border);
                    // En uno pequeño solo cabe el número.
                    let roomy = piece.rect.width() > 120.0;
                    if roomy {
                        let icon = Rect::from_center_size(piece.rect.center() - vec2(0.0, 8.0), Vec2::splat(22.0));
                        svg::paint(p, icon, svg::FAN, alpha(MUTED, 0.8));
                    }
                    p.text(piece.rect.center() + vec2(0.0, if roomy { 13.0 } else { 0.0 }), Align2::CENTER_CENTER, name, semibold(11.0), MUTED);
                }
            }
            for (i, at) in piece.leds.iter().enumerate() {
                let n = piece.leds.len();
                let [r, g, b] = row[led_index(piece.part, i, n, reverse)];
                let lit = [r, g, b] != [0; 3];
                // El halo enseña el movimiento; el centro, lo pintado.
                let ring = if piece.part == Part::Ram { (i as f32 + 0.5) / n as f32 } else { i as f32 / n as f32 };
                let unit = if piece.part == Part::Key { i } else { piece.unit };
                let (live, level) = rgb.led(t, piece.part, unit, ring);
                if level > 0.0 {
                    radial_glow(p, *at, Vec2::splat(piece.size * 2.6), alpha(live, 0.55 * level.min(1.0)));
                }
                let fill = if lit { Color32::from_rgb(r, g, b) } else { Color32::from_rgb(24, 28, 38) };
                let over = hover.is_some_and(|h| piece.touches(i, h, 2.0));
                let edge = if over { Color32::WHITE } else { alpha(Color32::WHITE, 0.25) };
                let edge = Stroke::new(if over { 2.0 } else { 1.0 }, edge);
                match piece.caps.get(i) {
                    Some(cap) => p.rect(*cap, piece.size * 0.35, fill, edge, StrokeKind::Inside),
                    None => p.circle(*at, piece.size, fill, edge),
                };
            }
        }
        moving
    }

    /// Herramientas del lienzo.
    pub(super) fn canvas_tools(&mut self, ui: &mut Ui) {
        let rgb = &mut self.rgb;
        if rgb.devices.len() > 1 {
            field_label(ui, "En el dibujo");
            let (list, on) = (rgb.devices.iter().map(|d| d.id.clone()).collect::<Vec<_>>(), rgb.included());
            for row in list.chunks(3) {
                ui.horizontal(|ui| {
                    for id in row {
                        let (icon, name) = kind(id);
                        let short = if icon == svg::FAN { "Ventiladores" } else { name };
                        if effect_tile(ui, icon, short, on.contains(id), 3).clicked() {
                            rgb.toggle(id);
                        }
                    }
                });
            }
        }
        let Parts { ram: with_ram, fans: with_fans, keys: with_keys } = rgb.parts();
        note(ui, "Elige un color y pinta sobre los LEDs del plano; arrastra para pintar varios.");
        for row in TOOLS.chunks(2) {
            ui.horizontal(|ui| {
                for (tool, label, icon) in row {
                    if effect_tile(ui, icon, label, rgb.tool == *tool, 2).clicked() {
                        rgb.tool = *tool;
                    }
                }
            });
        }
        if rgb.tool != Tool::Erase {
            let mut color = rgb.edit.color();
            color_field(ui, "Color del pincel", &mut color, &mut rgb.hex);
            rgb.edit.set_color(color);
        }
        if rgb.tool == Tool::Gradient {
            color_field(ui, "Color final", &mut rgb.edit.color2, &mut rgb.hex2);
        }
        let color = rgb.edit.color();
        let mut save = false;
        let Some(paint) = rgb.edit.custom.as_mut().and_then(|c| c.paint.as_mut()) else { return };
        ui.horizontal(|ui| {
            let w = half_width(ui);
            for (label, with) in [("Pintar todo", color), ("Limpiar todo", [0; 3])] {
                if tile_button(ui, vec2(w, 32.0), None, label, false).clicked() {
                    // Solo lo que está a la vista.
                    let ram = paint.ram.iter_mut().filter(|_| with_ram);
                    let fans = paint.fans.iter_mut().filter(|_| with_fans);
                    let keys = Some(&mut paint.keys).into_iter().filter(|_| with_keys);
                    ram.chain(fans).chain(keys).for_each(|r| r.fill(with));
                }
            }
        });
        if with_fans {
            let mut moved = false;
            for (i, label) in ["Ventiladores arriba", "Ventiladores al lado"].into_iter().enumerate() {
                moved |= slider(ui, label, &mut rgb.fans[i], 0..=MAX_FANS, 1.0, |v| v.to_string()).1;
            }
            if rgb.fans == [0, 0] {
                rgb.fans[0] = 1;
            }
            let count = rgb.fans.iter().map(|v| *v as usize).sum::<usize>();
            if moved && paint.fans.len() > count {
                paint.fans.truncate(count);
            }
            note(ui, "La placa no dice cuántos hay conectados. Ponlos como los tienes y se recordará.");
            save = moved;
        }
        field_label(ui, "Movimiento");
        let Some(c) = &mut rgb.edit.custom else { return };
        for row in [Motion::Still, Motion::Spin, Motion::Wave, Motion::Bounce, Motion::Pulse, Motion::Twinkle].chunks(3) {
            ui.horizontal(|ui| {
                for motion in row {
                    let (_, label, icon) = MOTIONS.iter().find(|m| m.0 == *motion).expect("está en la lista");
                    if effect_tile(ui, icon, label, c.motion == *motion, 3).clicked() {
                        c.motion = *motion;
                    }
                }
            });
        }
        if with_ram && !matches!(c.motion, Motion::Still | Motion::Pulse) {
            note(ui, "La RAM admite pocos cambios por segundo: ahí este movimiento va más lento.");
        }
        ui.checkbox(&mut c.smooth, "Mezclar un LED con el siguiente al moverse");
        if save {
            self.save_prefs();
        }
    }
}
