//! Iluminación RGB: visor de RAM y ventiladores con los colores en vivo, y panel de opciones.

use super::canvas::{self, Tool};
use super::pet::card;
use super::{App, svg};
use super::images::texture_options;
use super::theme::*;
use super::widgets::*;
use crate::rgb::keyboard::{self, KEY_HEIGHT, STRIP_COLORS, Strips};
use crate::rgb::{CustomEffect, Detect, MAX_COLORS, Motion, Paint, RgbApplyParams, RgbDeviceInfo, RgbEffect, default_white, White, effects::{self, Part}};
use eframe::egui::{
    self, Align2, Color32, FontId, Mesh, Painter, Pos2, Rect, Sense, Stroke, TextureHandle, TextureId, Ui, Vec2,
    WidgetInfo, accesskit::Role, pos2, vec2,
};
use std::collections::{BTreeSet, HashMap};
use std::f32::consts::TAU;
use std::time::Duration;

const FURY: &str = "fury:smbus";
/// Icono y nombre del tipo de aparato.
pub fn kind(id: &str) -> (&'static str, &'static str) {
    if id == FURY {
        (svg::RAM, "Memoria RAM")
    } else if keyboard::is(id) {
        (svg::KEYBOARD, "Teclado")
    } else {
        (svg::FAN, "Ventiladores y placa")
    }
}

/// Qué clases de aparato hay entre los elegidos.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Parts {
    pub ram: bool,
    pub fans: bool,
    pub keys: bool,
}

/// Agranda alrededor de un punto y desplaza.
pub(super) fn zoomed(r: Rect, center: Pos2, zoom: f32, pan: Vec2) -> Rect {
    let at = |p: Pos2| center + (p - center) * zoom + pan;
    Rect::from_min_max(at(r.min), at(r.max))
}

/// Todo el RGB a la vez; la pantalla LCD no cuenta.
pub const ALL: &str = "all";

macro_rules! icon {
    ($name:literal) => {
        include_str!(concat!("../../ui/assets/icons/rgb/", $name, ".svg"))
    };
}

/// Efecto, nombre e icono.
const EFFECTS: [(RgbEffect, &str, &str); 17] = [
    (RgbEffect::Static, "Estático", icon!("estatico")),
    (RgbEffect::Breathing, "Pulso", icon!("pulso")),
    (RgbEffect::Heartbeat, "Latido", icon!("latido")),
    (RgbEffect::Rainbow, "Arcoíris", icon!("arcoiris")),
    (RgbEffect::Cycle, "Ciclo", icon!("ciclo")),
    (RgbEffect::Wave, "Ola", icon!("ola")),
    (RgbEffect::Spin, "Giro", icon!("giro")),
    (RgbEffect::DoubleSpin, "Giro doble", icon!("giro-doble")),
    (RgbEffect::RainbowSpin, "Giro arcoíris", icon!("giro-arcoiris")),
    (RgbEffect::Bounce, "Vaivén", icon!("vaiven")),
    (RgbEffect::Fill, "Carga", icon!("carga")),
    (RgbEffect::Alternate, "Alterno", icon!("alterno")),
    (RgbEffect::Twinkle, "Destellos", icon!("destellos")),
    (RgbEffect::Fire, "Fuego", icon!("fuego")),
    (RgbEffect::Aurora, "Aurora", icon!("aurora")),
    (RgbEffect::Storm, "Tormenta", icon!("tormenta")),
    (RgbEffect::Off, "Apagar", icon!("apagar")),
];
/// Lo que saben hacer las tiras de los costados del teclado.
const STRIPS: [(Strips, &str, &str); 4] = [
    (Strips::Rainbow, "Colores", icon!("arcoiris")),
    (Strips::Cycle, "Cambiante", icon!("ciclo")),
    (Strips::Breathing, "Respirar", icon!("pulso")),
    (Strips::Off, "Apagadas", icon!("apagar")),
];
/// Movimientos para los efectos personalizados.
pub(super) const MOTIONS: [(Motion, &str, &str); 7] = [
    (Motion::Spin, "Girar", icon!("giro")),
    (Motion::Wave, "Recorrer", icon!("ola")),
    (Motion::Bounce, "Ir y venir", icon!("vaiven")),
    (Motion::Fade, "Cambiar", icon!("ciclo")),
    (Motion::Pulse, "Pulsar", icon!("pulso")),
    (Motion::Twinkle, "Destellar", icon!("destellos")),
    (Motion::Still, "Quieto", icon!("estatico")),
];
const SWATCHES: [(&str, [u8; 3]); 6] = [
    ("Cian RGB", [0x00, 0xE5, 0xFF]),
    ("Violeta", [0x8B, 0x5C, 0xF6]),
    ("Magenta", [0xFF, 0x2A, 0x85]),
    ("Menta", [0x00, 0xFF, 0xA3]),
    ("Ámbar", [0xFF, 0x6B, 0x00]),
    ("Blanco puro", [0xFF; 3]),
];

pub struct RgbState {
    pub devices: Vec<RgbDeviceInfo>,
    pub states: HashMap<String, RgbApplyParams>,
    pub target: String,
    pub customs: Vec<CustomEffect>,
    /// Ventiladores arriba y al lado.
    pub fans: [u8; 2],
    pub white: HashMap<String, White>,
    /// Lo elegido para las tiras del teclado; `None` si no se han tocado desde aquí.
    pub strips: Option<Strips>,
    /// Color guardado en ellas y hasta cuándo se está buscando.
    pub strip_color: Option<usize>,
    strip_until: f64,
    /// Aparato que enseña el blanco mientras se ajusta.
    tuning: Option<String>,
    /// Aparatos que están en el dibujo además del elegido.
    pub(super) extra: Vec<String>,
    /// Aumento y desplazamiento del lienzo.
    pub(super) view: (f32, Vec2),
    /// Lo que marcan los controles; la zona vacía es «todo».
    pub(super) zone: String,
    pub(super) edit: RgbApplyParams,
    pub(super) hex: String,
    pub(super) hex2: String,
    pub(super) tool: Tool,
    /// Dibujo guardado mientras se prueba el modo de paleta.
    stash: Option<Paint>,
    pub(super) picture: super::keyscreen::KeyboardPicture,
    /// Se está mirando de cerca la pantalla del teclado.
    pub(super) closeup: bool,
    zoom: f32,
    screen: effects::Sectors,
    /// Las luces que siguen la pantalla están ahora con la música.
    dancing: Option<RgbApplyParams>,
    /// Lo que reconoce el modo pantalla.
    pub detect: Detect,
    /// Aparatos que no siguen la pantalla aunque se ponga en todos.
    pub(super) out: BTreeSet<String>,
    /// Estilo al que se vuelve al quitar el modo pantalla.
    style: RgbEffect,
    textures: Option<(TextureHandle, TextureHandle)>,
}

pub fn to_hex(c: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

pub fn parse_hex(s: &str) -> Option<[u8; 3]> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let at = |i| u8::from_str_radix(&s[i..i + 2], 16).ok();
    Some([at(0)?, at(2)?, at(4)?])
}

impl RgbState {
    pub fn new() -> Self {
        let edit = RgbApplyParams::default();
        Self {
            devices: Vec::new(),
            states: HashMap::new(),
            target: ALL.into(),
            customs: Vec::new(),
            fans: [3, 0],
            white: HashMap::new(),
            tuning: None,
            extra: Vec::new(),
            view: (1.0, Vec2::ZERO),
            zone: String::new(),
            hex: to_hex(edit.color()),
            hex2: to_hex(edit.color2),
            edit,
            tool: Tool::default(),
            stash: None,
            strips: None,
            strip_color: None,
            strip_until: 0.0,
            picture: Default::default(),
            closeup: false,
            zoom: 1.0,
            screen: effects::sample_screen(0.0),
            dancing: None,
            detect: Detect::default(),
            out: BTreeSet::new(),
            style: RgbEffect::Static,
            textures: None,
        }
    }

    fn device(&self) -> Option<&RgbDeviceInfo> {
        self.devices.iter().find(|d| d.id == self.target)
    }

    pub fn set_devices(&mut self, list: Vec<RgbDeviceInfo>) {
        self.devices = list;
        if self.device().is_none() {
            let default = self.devices.iter().find(|d| d.default_selected).or(self.devices.first());
            self.target = default.map_or(ALL.into(), |d| d.id.clone());
        }
        self.reset_zone();
    }

    fn reset_zone(&mut self) {
        let zones = self.device().map(|d| d.zones.clone()).unwrap_or_default();
        if !zones.contains(&self.zone) {
            self.zone = zones.first().cloned().unwrap_or_default();
        }
    }

    #[cfg(test)]
    pub fn name_custom(&mut self, name: &str) {
        self.edit.custom.as_mut().expect("editor abierto").name = name.into();
    }

    pub fn free_textures(&mut self) {
        self.textures = None;
    }

    pub(super) fn open_screen(&mut self) {
        if let Some(id) = self.devices.iter().find(|d| keyboard::is(&d.id)).map(|d| d.id.clone()) {
            if self.target != id {
                self.select(&id);
            }
            self.closeup = true;
        }
    }

    pub fn select(&mut self, id: &str) {
        self.closeup = false;
        let before = self.included();
        self.target = id.into();
        self.zone.clear();
        self.reset_zone();
        self.extra.clear();
        if self.painting() {
            // El dibujo sigue abierto y el aparato se suma a él.
            if id != ALL {
                self.extra = before.into_iter().filter(|d| d != id).collect();
            }
            return;
        }
        self.load_state();
    }

    /// Aparatos a los que va lo que se edita.
    pub(super) fn included(&self) -> Vec<String> {
        if self.target == ALL {
            return self.devices.iter().map(|d| d.id.clone()).collect();
        }
        let extra = if self.painting() { self.extra.as_slice() } else { &[] };
        std::iter::once(&self.target).chain(extra).cloned().collect()
    }

    /// Mete o saca un aparato del dibujo. Siempre queda alguno.
    pub(super) fn toggle(&mut self, id: &str) {
        let mut list = self.included();
        if !list.iter().any(|d| d == id) {
            list.push(id.into());
        } else if list.len() > 1 {
            list.retain(|d| d != id);
        }
        self.target = list.remove(0);
        self.extra = list;
        self.zone.clear();
        self.reset_zone();
    }

    #[cfg(test)]
    pub fn set_zoom(&mut self, zoom: f32) {
        self.zoom = zoom;
    }

    pub fn close_editor(&mut self) {
        self.edit.custom = None;
        self.edit.effect = RgbEffect::Static;
    }

    pub fn set_states(&mut self, states: HashMap<String, RgbApplyParams>) {
        self.states = states;
        // Un dibujo a medias no se pierde porque se actualicen los aparatos.
        if !self.painting() {
            self.load_state();
        }
    }

    /// Pone en los controles lo que tiene aplicado el dispositivo elegido.
    fn load_state(&mut self) {
        let follows = |d: &&RgbDeviceInfo| self.states.get(&d.id).is_some_and(|s| s.effect == RgbEffect::Screen);
        let screen = self.devices.iter().find(follows).filter(|_| self.target == ALL);
        if screen.is_some() {
            self.out = self.devices.iter().filter(|d| !follows(d)).map(|d| d.id.clone()).collect();
        }
        // Global enseña el modo pantalla si alguno lo sigue; si no, lo del primer aparato encendido.
        let found = if let Some(d) = screen {
            self.states.get(&d.id)
        } else if self.target == ALL {
            let mut all = self.devices.iter().filter_map(|d| self.states.get(&d.id));
            all.clone().find(|s| s.effect != RgbEffect::Off).or_else(|| all.next())
        } else {
            self.states.get(&self.target)
        };
        let Some(st) = found.cloned() else {
            return;
        };
        let color = self.edit.color();
        self.edit = RgbApplyParams { brightness: st.brightness.min(100), speed: st.speed.min(2), ..st };
        if self.edit.effect == RgbEffect::Off || self.edit.color() == [0; 3] {
            self.edit.set_color(color);
        }
        if self.edit.effect != RgbEffect::Screen {
            self.style = self.edit.effect;
        }
        self.hex = to_hex(self.edit.color());
        self.hex2 = to_hex(self.edit.color2);
    }

    /// Pone o quita el modo pantalla, recordando el estilo que había.
    fn set_screen(&mut self, on: bool) {
        if on {
            self.style = self.edit.effect;
            self.edit.effect = RgbEffect::Screen;
        } else {
            let lost = matches!(self.style, RgbEffect::Screen | RgbEffect::Custom) && self.edit.custom.is_none();
            self.edit.effect = if lost { RgbEffect::Static } else { self.style };
        }
    }

    /// Lo que se quedan los aparatos excluidos: lo suyo o, si estaban siguiendo la pantalla, el estilo de antes.
    fn left_out(&self, id: &str) -> RgbApplyParams {
        let own = self.states.get(id).filter(|s| s.effect != RgbEffect::Screen);
        own.cloned().unwrap_or_else(|| {
            let effect = if self.style == RgbEffect::Screen { RgbEffect::Static } else { self.style };
            RgbApplyParams { effect, ..self.edit.clone() }
        })
    }

    /// Lo que enseña la vista previa en esa clase de aparato.
    fn look(&self, part: Part) -> &RgbApplyParams {
        if self.edit.effect != RgbEffect::Screen {
            return &self.edit;
        }
        let of_part = |id: &str| match kind(id).0 {
            svg::RAM => part == Part::Ram,
            svg::KEYBOARD => part == Part::Key,
            _ => part == Part::Fan,
        };
        if self.target == ALL
            && let Some(id) = self.out.iter().find(|id| of_part(id))
            && let Some(own) = self.states.get(id).filter(|s| s.effect != RgbEffect::Screen)
        {
            return own;
        }
        self.dancing.as_ref().unwrap_or(&self.edit)
    }

    pub(super) fn parts(&self) -> Parts {
        let mut parts = Parts::default();
        for id in self.included() {
            match kind(&id).0 {
                svg::RAM => parts.ram = true,
                svg::KEYBOARD => parts.keys = true,
                _ => parts.fans = true,
            }
        }
        // Sin aparatos se enseñan los ventiladores.
        parts.fans |= parts == Parts::default();
        parts
    }

    pub(super) fn ram_count(&self) -> usize {
        self.devices.iter().find(|d| d.id == FURY).map_or(2, |d| d.zones.len().saturating_sub(1).max(1))
    }

    /// Módulo de RAM elegido, si se edita solo uno.
    fn ram_index(&self) -> Option<usize> {
        if self.target != FURY {
            return None;
        }
        let n: usize = self.zone.strip_prefix("RAM ")?.split_whitespace().next()?.parse().ok()?;
        Some(n.saturating_sub(1))
    }

    /// Color puro e intensidad de un punto en el instante `t`.
    pub(super) fn led(&self, t: f64, part: Part, unit: usize, ring: f32) -> (Color32, f32) {
        let look = self.look(part);
        if look.effect == RgbEffect::Off {
            return (Color32::from_rgb(40, 46, 58), 0.0);
        }
        let c = effects::color(look, &self.screen, part, unit, ring, t);
        let peak = c.iter().copied().fold(0.0, f32::max);
        let [r, g, b] = c.map(|v| (v / peak.max(0.001) * 255.0) as u8);
        (Color32::from_rgb(r, g, b), peak * (look.brightness as f32 / 100.0).max(0.08))
    }
}

/// Color que tiñe el difusor blanco de la foto (equivale a multiplicar).
fn tint(c: Color32, level: f32, fade: f32) -> Color32 {
    mix(Color32::WHITE, c, (0.9 * level + 0.1).min(1.0)).gamma_multiply(fade)
}

/// Luz que se suma encima.
fn light(c: Color32, k: f32) -> Color32 {
    let f = |v: u8| (v as f32 * k.clamp(0.0, 1.0)) as u8;
    Color32::from_rgba_premultiplied(f(c.r()), f(c.g()), f(c.b()), 0)
}

/// Banda de triángulos entre dos bordes, cada punto con su color.
fn strip(mut mesh: Mesh, points: impl Iterator<Item = [(Pos2, Pos2, Color32); 2]>) -> Mesh {
    for (i, pair) in points.enumerate() {
        for (pos, uv, color) in pair {
            mesh.vertices.push(egui::epaint::Vertex { pos, uv, color });
        }
        if i > 0 {
            let n = i as u32 * 2;
            mesh.add_triangle(n - 2, n - 1, n);
            mesh.add_triangle(n - 1, n + 1, n);
        }
    }
    mesh
}

impl RgbState {
    fn paint_ram(&self, p: &Painter, tex: TextureId, r: Rect, idx: usize, selected: bool, t: f64) {
        let fade = if selected { 1.0 } else { 0.42 };
        let bar = 0.142;
        if selected && self.look(Part::Ram).effect != RgbEffect::Off {
            for i in 0..12 {
                let x = (i as f32 + 0.5) / 12.0;
                let (c, k) = self.led(t, Part::Ram, idx, x);
                let at = pos2(egui::lerp(r.x_range(), 0.04 + x * 0.92), r.top() + r.height() * bar / 2.0);
                radial_glow(p, at, Vec2::splat(r.width() * 0.24), light(c, 0.2 * k));
            }
        }
        let white = Color32::WHITE.gamma_multiply(fade);
        p.image(tex, r, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), white);

        // Contorno superior de la barra difusora, en proporciones de la foto.
        let top = |x: f32| {
            let edge = x.min(1.0 - x);
            if edge < 0.015 { 0.142 - (edge - 0.005).max(0.0) * 8.2 } else { (0.06 * (0.145 - edge) / 0.13).max(0.0) }
        };
        let cols = || (0..=60).map(|i| 0.005 + 0.99 * i as f32 / 60.0);
        let at = |x: f32, y: f32| r.min + vec2(x * r.width(), y * r.height());
        let mul = strip(Mesh::with_texture(tex), cols().map(|x| {
            let (c, k) = self.led(t, Part::Ram, idx, x);
            let c = if selected && k > 0.0 { tint(c, k, 1.0) } else { Color32::from_gray(90).gamma_multiply(fade) };
            [(at(x, top(x)), pos2(x, top(x)), c), (at(x, bar), pos2(x, bar), c)]
        }));
        p.add(mul);
        if selected && self.look(Part::Ram).effect != RgbEffect::Off {
            let uv = egui::epaint::WHITE_UV;
            let add = strip(Mesh::default(), cols().map(|x| {
                let (c, k) = self.led(t, Part::Ram, idx, x);
                [(at(x, top(x)), uv, light(c, 0.3 * k)), (at(x, bar), uv, light(c, 0.3 * k))]
            }));
            p.add(add);
        }
        let color = if selected { alpha(TEXT, 0.85) } else { alpha(MUTED, 0.6) };
        p.text(r.right_bottom() + vec2(-6.0, 3.0), Align2::RIGHT_TOP, format!("RAM {}", idx + 1), semibold(11.0), color);
    }

    /// El teclado con la luz que asoma alrededor de cada tecla.
    fn paint_keyboard(&self, p: &Painter, area: Rect, t: f64) {
        let k = area.width() / keyboard::model().size.0 as f32;
        p.rect_filled(area.expand(9.0 * k), 10.0 * k, Color32::from_rgb(16, 19, 27));
        p.rect_stroke(area.expand(9.0 * k), 10.0 * k, Stroke::new(1.0, BORDER_STRONG), egui::StrokeKind::Inside);
        self.paint_strips(p, area.expand(9.0 * k), k, t);
        for (i, r) in key_rects(area).into_iter().enumerate() {
            let (c, level) = self.led(t, Part::Key, i, 0.0);
            if level > 0.0 {
                p.rect_filled(r.expand(3.0 * k), 6.0 * k, light(c, 0.55 * level));
            }
            p.rect_filled(r, 5.0 * k, mix(Color32::from_rgb(30, 34, 45), c, 0.22 * level));
            let legend = Rect::from_center_size(r.center(), vec2(11.0, 4.0) * k);
            p.rect_filled(legend, 2.0 * k, mix(Color32::from_rgb(58, 64, 80), c, level.min(1.0)));
        }
    }

    /// Las tiras de los costados. Lo que hace cada modo es aproximado.
    fn paint_strips(&self, p: &Painter, body: Rect, k: f32, t: f64) {
        const PARTS: usize = 12;
        let color = |at: f32| match self.strips {
            Some(Strips::Rainbow) => effects::hue(at + t as f32 * 0.2),
            Some(Strips::Cycle) => effects::hue(t as f32 * 0.1),
            Some(Strips::Fixed) => self.strip_color.map_or([0.5; 3], |i| STRIP_COLORS[i].1.map(|v| v as f32 / 255.0)),
            Some(Strips::Breathing) => effects::hue((t as f32 * 0.3).floor() / 7.0).map(|v| v * (t as f32 * 0.3 * TAU / 2.0).sin().abs()),
            Some(Strips::Off) | None => [0.0; 3],
        };
        if !keyboard::model().strips || matches!(self.strips, Some(Strips::Off) | None) {
            return;
        }
        let height = body.height() * 0.8 / PARTS as f32;
        for i in 0..PARTS {
            let [r, g, b] = color(i as f32 / PARTS as f32).map(|v| (v * 255.0) as u8);
            for x in [body.left() - 4.0 * k, body.right() + 4.0 * k] {
                let at = pos2(x, body.top() + body.height() * 0.1 + (i as f32 + 0.5) * height);
                p.rect_filled(Rect::from_center_size(at, vec2(4.0 * k, height + 0.5)), 0.0, Color32::from_rgb(r, g, b));
            }
        }
    }

    fn paint_fan(&self, p: &Painter, tex: TextureId, center: Pos2, size: f32, idx: usize, t: f64) {
        // La luz que rodea al ventilador es la media de sus LEDs.
        let (main, level) = (0..8).fold(([0.0; 3], 0.0f32), |(sum, k), i| {
            let (c, l) = self.led(t, Part::Fan, idx, i as f32 / 8.0);
            let c = [c.r(), c.g(), c.b()].map(|v| v as f32 * l / 8.0);
            (std::array::from_fn(|n| sum[n] + c[n]), k + l / 8.0)
        });
        let [r, g, b] = main.map(|v| (v / level.max(0.001)) as u8);
        let main = Color32::from_rgb(r, g, b);
        let on = self.look(Part::Fan).effect != RgbEffect::Off;
        if on {
            radial_glow(p, center, Vec2::splat(size * 0.72), light(main, 0.3 * level));
        }
        let r = Rect::from_center_size(center, Vec2::splat(size));
        p.image(tex, r, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);

        let (inner, outer) = (0.448 - 0.026, 0.448 + 0.026);
        const STEPS: usize = 96;
        let ring = |mesh: Mesh, textured: bool, color: &dyn Fn(f32) -> Color32| {
            strip(mesh, (0..=STEPS).map(|i| {
                let a = i as f32 / STEPS as f32;
                let (s, c) = (a * TAU).sin_cos();
                let vertex = |k: f32| {
                    let d = vec2(c, s) * k;
                    let uv = if textured { pos2(0.5, 0.5) + d } else { egui::epaint::WHITE_UV };
                    (center + d * size, uv, color(a))
                };
                [vertex(inner), vertex(outer)]
            }))
        };
        let mul = ring(Mesh::with_texture(tex), true, &|a| {
            let (c, k) = self.led(t, Part::Fan, idx, a);
            if on { tint(c, k, 1.0) } else { Color32::from_gray(100) }
        });
        p.add(mul);
        if on {
            let add = ring(Mesh::default(), false, &|a| {
                let (c, k) = self.led(t, Part::Fan, idx, a);
                light(c, 0.4 * k)
            });
            p.add(add);
            // Reflejo sobre las aspas translúcidas
            radial_glow(p, center, Vec2::splat(size * 0.42), light(main, 0.24 * level));
        }
    }
}

/// Las teclas dentro del hueco del teclado.
pub(super) fn key_rects(area: Rect) -> Vec<Rect> {
    let k = area.width() / keyboard::model().size.0 as f32;
    let key = |&(_, x, y, w): &(u8, u16, u16, u16)| {
        Rect::from_min_size(area.min + vec2(x as f32, y as f32) * k, vec2(w as f32, KEY_HEIGHT as f32) * k)
    };
    keyboard::model().keys.iter().map(key).collect()
}

impl App {
    /// Deja de enseñar el blanco y guarda el ajuste.
    pub(super) fn end_white(&mut self) {
        if let Some(id) = self.rgb.tuning.take() {
            let white = self.rgb.white.get(&id).copied().unwrap_or(default_white(&id));
            self.backend.rgb_white(&id, white, false);
        }
    }

    /// Ajuste a ojo del blanco: cada marca de LED mezcla los colores de una forma.
    fn white_controls(&mut self, ui: &mut Ui) {
        let id = self.rgb.target.clone();
        if self.rgb.tuning.as_ref().is_some_and(|t| *t != id) {
            self.end_white();
        }
        if self.rgb.device().is_none() {
            return;
        }
        ui.add_space(6.0);
        let open = self.rgb.tuning.is_some();
        let label = if open { "Listo, guardar el blanco" } else { "Ajustar el blanco" };
        let usual = default_white(&id);
        let mut white = self.rgb.white.get(&id).copied().unwrap_or(usual);
        if tile_button(ui, vec2(ui.available_width(), 32.0), None, label, open).clicked() {
            if open {
                return self.end_white();
            }
            self.rgb.tuning = Some(id.clone());
            self.backend.rgb_white(&id, white, true);
        }
        if !open {
            return;
        }
        note(ui, "Mira las luces, que ahora están en blanco. Si se ven azuladas, baja el azul; si se ven verdosas, baja el verde; si se ven rosadas, súbelo; si se ven amarillas, sube el azul.");
        let mut moved = false;
        for (k, name) in ["Rojo", "Verde", "Azul"].into_iter().enumerate() {
            moved |= slider(ui, name, &mut white[k], 20..=100, 1.0, |v| format!("{v}%")).0;
        }
        if white != usual && tile_button(ui, vec2(ui.available_width(), 32.0), None, "Volver al valor recomendado", false).clicked() {
            (white, moved) = (usual, true);
        }
        if moved {
            self.rgb.white.insert(id.clone(), white);
            self.backend.rgb_white(&id, white, true);
        }
    }

    fn strip_controls(&mut self, ui: &mut Ui) {
        ui.add_space(8.0);
        field_label(ui, "Tiras de los costados");
        ui.horizontal(|ui| {
            for (strips, label, icon) in STRIPS {
                if effect_tile(ui, icon, label, self.rgb.strips == Some(strips), STRIPS.len()).clicked() {
                    self.rgb.strips = Some(strips);
                    self.rgb.strip_until = 0.0;
                    self.backend.set_keyboard_strips(strips);
                }
            }
        });
        let now = ui.input(|i| i.time);
        ui.horizontal(|ui| {
            let size = Vec2::splat(part_width(ui, STRIP_COLORS.len()).min(34.0));
            for (i, (name, [r, g, b])) in STRIP_COLORS.into_iter().enumerate() {
                let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
                let active = self.rgb.strips == Some(Strips::Fixed) && self.rgb.strip_color == Some(i);
                let edge = if active { Stroke::new(2.0, CYAN) } else { Stroke::new(1.0, if resp.hovered() { TEXT } else { BORDER_STRONG }) };
                ui.painter().circle(rect.center(), size.x / 2.0 - 3.0, Color32::from_rgb(r, g, b), edge);
                name_field(ui, &resp, name);
                if resp.on_hover_text(name).clicked() {
                    // Si es el que ya tiene guardado, basta con encenderlas.
                    if !active && self.rgb.strip_color == Some(i) && self.rgb.strip_until <= now {
                        self.backend.set_keyboard_strips(Strips::Fixed);
                    } else {
                        self.rgb.strip_until = now + keyboard::strip_wait(i).as_secs_f64() + 1.5;
                        self.backend.set_strip_color(i);
                    }
                    (self.rgb.strips, self.rgb.strip_color) = (Some(Strips::Fixed), Some(i));
                }
            }
        });
        let left = self.rgb.strip_until - now;
        if left > 0.0 {
            note(ui, &format!("Buscando el color: van pasando los demás y se paran solas en {left:.0} s."));
            ui.ctx().request_repaint_after(Duration::from_millis(500));
        } else {
            note(ui, "Se guardan en el teclado. Un color fijo tarda hasta medio minuto en ponerse.");
        }
        note(ui, "El brillo se cambia con el teclado: según el manual, Fn + Alt derecho. La tira de junto a la pantalla, con Fn+Z.");
    }

    pub(super) fn apply_rgb(&mut self) {
        self.end_white();
        let rgb = &self.rgb;
        if parse_hex(&rgb.hex).is_none() {
            return self.say("Código HEX inválido (usa formato #RRGGBB).");
        }
        let mut ids = rgb.included();
        if ids.is_empty() {
            return self.say("No hay dispositivos RGB seleccionados.");
        }
        let mut rest = Vec::new();
        if rgb.target == ALL && rgb.edit.effect == RgbEffect::Screen {
            (rest, ids) = ids.into_iter().partition(|id| rgb.out.contains(id));
            if ids.is_empty() {
                return self.say("Deja al menos un dispositivo siguiendo la pantalla.");
            }
            // Los que ya tenían su estilo se quedan como están.
            rest.retain(|id| rgb.states.get(id).is_none_or(|s| s.effect == RgbEffect::Screen));
        }
        let params = RgbApplyParams {
            zone: (rgb.target != ALL && ids.len() == 1 && !rgb.zone.is_empty()).then(|| rgb.zone.clone()),
            ..rgb.edit.clone()
        };
        let note = if rgb.edit.effect == RgbEffect::Off { "Apagado".into() } else { rgb.hex.clone() };
        for id in rest {
            let own = RgbApplyParams { zone: None, ..rgb.left_out(&id) };
            self.backend.apply_rgb(vec![id], own, note.clone());
        }
        self.backend.apply_rgb(ids, params, note);
    }

    pub(super) fn rgb_stage(&mut self, ui: &mut Ui) {
        let title = match self.rgb.device() {
            Some(d) => d.name.clone(),
            None => "Global".into(),
        };
        ui.horizontal(|ui| {
            ui.set_min_height(32.0);
            note(ui, &title);
        });

        let (ram_tex, fan_tex) = {
            let ctx = ui.ctx().clone();
            let (ram, fan) = self.rgb.textures.get_or_insert_with(|| {
                let load = |name: &str, bytes: &[u8]| {
                    let img = image::load_from_memory(bytes).expect("imagen incluida en el ejecutable").to_rgba8();
                    ctx.load_texture(name, super::images::to_color_image(&img), texture_options())
                };
                (
                    load("ram", include_bytes!("../../assets/hw/hw-ram-fury-ddr5.png")),
                    load("ventilador", include_bytes!("../../assets/hw/hw-fan-120-argb.png")),
                )
            });
            (ram.id(), fan.id())
        };

        let (area, resp) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
        let steps = wheel_steps(ui, &resp);
        if self.rgb.closeup && (self.rgb.painting() || ui.input(|i| i.key_pressed(egui::Key::Escape))) {
            self.rgb.closeup = false;
        }
        let near = ui.ctx().animate_bool_with_time(egui::Id::unique("rgb-closeup"), self.rgb.closeup, 0.35);
        let most = if self.rgb.painting() { 3.0 } else { 1.5 };
        self.rgb.zoom = (self.rgb.zoom + 0.1 * steps).clamp(0.65, most);
        let zoom = ui.ctx().animate_value_with_time(egui::Id::unique("rgb-zoom"), self.rgb.zoom, 0.15);

        let t = ui.input(|i| i.time);
        if self.rgb.edit.effect == RgbEffect::Screen {
            let music;
            (self.rgb.screen, music) = self.backend.rgb_screen().unwrap_or_else(|| (effects::sample_screen(t), false));
            let edit = &self.rgb.edit;
            self.rgb.dancing = music.then(|| RgbApplyParams { effect: RgbEffect::Music, custom: None, ..edit.clone() });
        }
        let p = ui.painter().with_clip_rect(area.expand2(vec2(20.0, 54.0)));
        let view = Rect::from_min_max(area.min, area.max - vec2(0.0, 44.0));
        if self.rgb.painting() {
            let p = p.with_clip_rect(view.expand2(vec2(12.0, 0.0)));
            let moving = self.canvas(ui, view, &p, zoom, t);
            let hint = "Arrastra para pintar · Rueda para acercar · Botón derecho para mover";
            p.text(area.center_bottom() - vec2(0.0, 4.0), Align2::CENTER_BOTTOM, hint, FontId::proportional(11.5), MUTED);
            if moving {
                ui.ctx().request_repaint_after(Duration::from_millis(33));
            }
            return;
        }
        let rgb = &self.rgb;
        let all = rgb.target == ALL;
        let parts = rgb.parts();
        // En Global se reparten el sitio de arriba abajo, y todo crece a la vez alrededor del centro.
        let rows: Vec<(Part, f32)> = [(parts.ram, Part::Ram, 1.0), (parts.fans, Part::Fan, 1.0), (parts.keys, Part::Key, 1.15)]
            .into_iter()
            .filter(|r| r.0)
            .map(|r| (r.1, r.2))
            .collect();
        let whole: f32 = rows.iter().map(|r| r.1).sum();
        let count = rgb.ram_count();
        let mut top = view.top();
        let mut screen = None;
        for (part, share) in rows {
            let height = view.height() * share / whole;
            let row = Rect::from_min_size(pos2(view.left(), top), vec2(view.width(), height));
            top += height;
            let grown = |r: Rect| zoomed(r, view.center(), zoom, Vec2::ZERO);
            match part {
                Part::Fan => {
                    let size = (row.width() * 0.42).min(row.height() * if all { 0.9 } else { 0.78 }).min(220.0);
                    for i in 0..2 {
                        let at = row.center() + vec2((i as f32 - 0.5) * size * 1.12, 0.0);
                        let r = grown(Rect::from_center_size(at, Vec2::splat(size)));
                        rgb.paint_fan(&p, fan_tex, r.center(), r.width(), i, t);
                    }
                }
                Part::Ram => {
                    const ASPECT: f32 = 920.0 / 278.0;
                    // Con más aparatos a la vista, los módulos van uno al lado del otro.
                    let (cols, lines) = if all { (count, 1) } else { (1, count) };
                    let w = (row.width() * if all { 0.9 / cols as f32 } else { 0.78 }).min(420.0);
                    let h = ((row.height() - 10.0) / lines as f32 - 24.0).min((w - 12.0) / ASPECT).min(124.0);
                    let cell = vec2(h * ASPECT + 16.0, h + (h * 0.26).max(24.0));
                    for i in 0..count {
                        let at = vec2((i % cols) as f32 - (cols - 1) as f32 / 2.0, (i / cols) as f32 - (lines - 1) as f32 / 2.0);
                        let r = grown(Rect::from_center_size(row.center() - vec2(0.0, 8.0) + at * cell, vec2(h * ASPECT, h)));
                        let selected = rgb.ram_index().is_none_or(|s| s == i);
                        rgb.paint_ram(&p, ram_tex, r, i, selected, t);
                    }
                }
                Part::Key => {
                    let model = keyboard::model();
                    let size = vec2(model.size.0 as f32, model.size.1 as f32);
                    let k = (row.width() * 0.9 / size.x).min((row.height() - 24.0) / size.y).min(620.0 / size.x);
                    let mut desk = grown(Rect::from_center_size(row.center(), size * k));
                    let place = |desk: Rect| {
                        let [x, y, w, h] = model.screen.as_ref()?.place.map(|v| v as f32 * desk.width() / size.x);
                        Some(Rect::from_min_size(desk.min + vec2(x, y), vec2(w, h)))
                    };
                    if let Some(from) = place(desk).filter(|_| near > 0.0) {
                        // De cerca, la pantalla queda en el centro y casi llena el alto.
                        let zoom = egui::lerp(1.0..=(view.height() * 0.8 / from.height()).min(view.width() * 0.6 / from.width()), near);
                        let center = from.center().lerp(view.center(), near);
                        let at = |p: Pos2| center + (p - from.center()) * zoom;
                        desk = Rect::from_min_max(at(desk.min), at(desk.max));
                    }
                    let clip = if near > 0.0 { p.with_clip_rect(view.expand2(vec2(20.0, 0.0))) } else { p.clone() };
                    rgb.paint_keyboard(&clip, desk, t);
                    screen = place(desk).map(|r| (clip, r));
                }
            }
        }
        let caption = match rgb.ram_index() {
            _ if rgb.closeup => format!("Pantalla del {title}").replace("del Teclado", "del teclado"),
            _ if all => format!("Todos los dispositivos RGB ({})", rgb.devices.len()),
            Some(i) => format!("Editando RAM {} de {count}", i + 1),
            None if parts.ram => format!("{count}× Memoria RAM DDR5 RGB · Aplicando a todas"),
            None if parts.keys => format!("{title} · Todas las teclas"),
            None => format!("{title} · {}", if rgb.zone.is_empty() { "Todas las zonas" } else { &rgb.zone }),
        };
        let base = area.center_bottom();
        let g = elided(&p, &caption, semibold(12.5), TEXT, area.width() - 20.0);
        p.galley(pos2(base.x - g.size().x / 2.0, base.y - 38.0), g, TEXT);
        let hint = match (rgb.closeup, screen.is_some()) {
            (true, _) => "Esc para volver al teclado",
            (_, true) => "Rueda para acercar o alejar · Pulsa la pantalla para cambiar su imagen",
            _ => "Rueda para acercar o alejar",
        };
        p.text(base - vec2(0.0, 4.0), Align2::CENTER_BOTTOM, hint, FontId::proportional(11.5), MUTED);
        if !matches!(rgb.edit.effect, RgbEffect::Static | RgbEffect::Off) {
            ui.ctx().request_repaint_after(Duration::from_millis(33));
        }
        if let Some((p, rect)) = screen {
            self.paint_keyboard_screen(ui, &p, rect);
        }
    }

    pub(super) fn rgb_inspector(&mut self, ui: &mut Ui) {
        if self.rgb.closeup {
            return self.keyboard_screen(ui);
        }
        field_label(ui, "Dispositivo");
        let all = format!("Global: todo el RGB ({})", self.rgb.devices.len());
        let title = |d: &RgbDeviceInfo| format!("{} ({})", d.name, d.protocol);
        let current = self.rgb.device().map_or(all.clone(), title);
        let mut target = self.rgb.target.clone();
        combo(ui, "Dispositivo", ui.available_width(), &current, |ui| {
            ui.selectable_value(&mut target, ALL.into(), all);
            for d in &self.rgb.devices {
                ui.selectable_value(&mut target, d.id.clone(), title(d));
            }
        });
        if target != self.rgb.target {
            self.rgb.select(&target);
        }

        let zones = self.rgb.device().map(|d| d.zones.clone()).unwrap_or_default();
        if !zones.is_empty() {
            ui.add_space(6.0);
            field_label(ui, "Zona / Módulo");
            let current = self.rgb.zone.clone();
            combo(ui, "Zona / Módulo", ui.available_width(), &current, |ui| {
                for z in zones {
                    ui.selectable_value(&mut self.rgb.zone, z.clone(), z);
                }
            });
        }

        ui.add_space(8.0);
        let mut on = self.rgb.edit.effect == RgbEffect::Screen;
        let detail = "Las luces siguen lo que se ve en tu pantalla, los juegos y la música.";
        if switch_row(ui, &mut on, icon!("pantalla"), "Modo pantalla", detail, true) {
            self.rgb.set_screen(on);
        }
        if on {
            ui.add_space(4.0);
            self.screen_mode(ui);
        }

        ui.add_space(8.0);
        field_label(ui, if on { "O elige un estilo" } else { "Estilos" });
        for row in EFFECTS.chunks(3) {
            ui.horizontal(|ui| {
                for (effect, label, icon) in row {
                    if effect_tile(ui, icon, label, self.rgb.edit.effect == *effect, 3).clicked() {
                        self.rgb.edit.effect = *effect;
                    }
                }
            });
        }

        ui.add_space(6.0);
        self.custom_effects(ui);
        let effect = self.rgb.edit.effect;
        if effect.uses_color() {
            let mut color = self.rgb.edit.color();
            color_field(ui, "Color principal", &mut color, &mut self.rgb.hex);
            self.rgb.edit.set_color(color);
            ui.add_space(6.0);
        }
        if effect.uses_second_color() {
            color_field(ui, "Segundo color", &mut self.rgb.edit.color2, &mut self.rgb.hex2);
            ui.add_space(6.0);
        }
        slider(ui, "Brillo", &mut self.rgb.edit.brightness, 0..=100, 1.0, |v| format!("{v}%"));
        ui.add_space(4.0);
        slider(ui, "Velocidad de efecto", &mut self.rgb.edit.speed, 0..=2, 1.0, |v| {
            ["Baja", "Media", "Alta"][v.min(2) as usize].into()
        });
        if effect.has_direction() {
            ui.add_space(4.0);
            ui.checkbox(&mut self.rgb.edit.reverse, "Girar al revés");
        }
        if effect.animated() && self.rgb.parts().fans {
            ui.add_space(4.0);
            let (_, released) =
                slider(ui, "LEDs por ventilador", &mut self.rgb.edit.leds, 4..=40, 1.0, |v| v.to_string());
            note(ui, "Muévelo hasta que la luz dé la vuelta completa sin saltos.");
            // Se ajusta mirando los ventiladores, así que se aplica al soltarlo.
            if released && self.rgb.states.get(&self.rgb.target).is_some_and(|s| s.effect == effect) {
                self.apply_rgb();
            }
        }
        self.white_controls(ui);
        if keyboard::is(&self.rgb.target) {
            let model = keyboard::model();
            if model.strips {
                self.strip_controls(ui);
            }
            if model.screen.is_some() {
                ui.add_space(8.0);
                if tile_button(ui, vec2(ui.available_width(), 34.0), None, "Pantalla del teclado", false).clicked() {
                    self.rgb.open_screen();
                }
            }
        }
    }
}

impl App {
    /// Lo que se puede elegir con el modo pantalla puesto.
    fn screen_mode(&mut self, ui: &mut Ui) {
        card(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            if self.rgb.target == ALL && self.rgb.devices.len() > 1 {
                field_label(ui, "Dispositivos que la siguen");
                let list: Vec<_> = self.rgb.devices.iter().map(|d| (d.id.clone(), d.name.clone())).collect();
                for (id, name) in list {
                    let mut on = !self.rgb.out.contains(&id);
                    let stays = self.rgb.left_out(&id).effect;
                    let detail = match EFFECTS.iter().find(|e| e.0 == stays) {
                        _ if on => String::new(),
                        Some((RgbEffect::Off, ..)) => "Se queda apagado".into(),
                        Some((_, style, _)) => format!("Se queda en {style}"),
                        None => "Se queda con tu efecto".into(),
                    };
                    if switch_row(ui, &mut on, kind(&id).0, &name, &detail, false) {
                        if on { self.rgb.out.remove(&id) } else { self.rgb.out.insert(id) };
                    }
                }
                ui.add_space(8.0);
            }
            let mut d = self.rgb.detect;
            field_label(ui, "Efectos en juegos");
            switch_row(ui, &mut d.sirens, icon!("alterno"), "Sirenas", "Rojo y azul cuando sale la policía", false);
            switch_row(ui, &mut d.lightning, icon!("tormenta"), "Rayos", "Un destello en las tormentas", false);
            switch_row(ui, &mut d.rain, icon!("lluvia"), "Lluvia (en pruebas)", "Gotas azules si se ve y se oye llover", false);
            ui.add_space(8.0);
            field_label(ui, "Música");
            let playing = self.backend.music.track().filter(|_| self.rgb.detect.music);
            let detail = match playing {
                Some(t) if t.artist.is_empty() => format!("Sonando: {}", t.title),
                Some(t) => format!("Sonando: {} · {}", t.title, t.artist),
                None => "Si suena un reproductor, las luces van con la música. En un juego manda la pantalla.".into(),
            };
            switch_row(ui, &mut d.music, icon!("musica"), "Detección musical", &detail, false);
            if d != self.rgb.detect {
                self.rgb.detect = d;
                self.backend.set_rgb_detect(d);
            }
        });
    }
}

/// Ancho para `n` botones por fila.
fn part_width(ui: &Ui, n: usize) -> f32 {
    ((ui.max_rect().width() - (n - 1) as f32 * ui.spacing().item_spacing.x) / n as f32).floor()
}

/// Botón con el icono encima del nombre, de los que caben `per_row` en una fila.
pub(super) fn effect_tile(ui: &mut Ui, icon: &str, label: &str, active: bool, per_row: usize) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(part_width(ui, per_row), 56.0), Sense::click());
    let p = ui.painter();
    let color = tile_background(p, rect, &resp, active);
    let at = Rect::from_center_size(rect.center_top() + vec2(0.0, 20.0), Vec2::splat(20.0));
    svg::paint(p, at, icon, if active { CYAN } else { color });
    let g = elided(p, label, FontId::proportional(11.5), color, rect.width() - 8.0);
    p.galley(pos2(rect.center().x - g.size().x / 2.0, rect.bottom() - 8.0 - g.size().y), g, color);
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, active, label));
    resp
}

impl App {
    /// Efectos creados por el usuario y, con uno elegido, su editor. La vista previa enseña los cambios al momento.
    fn custom_effects(&mut self, ui: &mut Ui) {
        field_label(ui, "Mis efectos");
        let rgb = &mut self.rgb;
        let editing = rgb.edit.custom.as_ref().filter(|_| rgb.edit.effect == RgbEffect::Custom).map(|c| c.id.clone());
        let mut chosen = None;
        for row in 0..=rgb.customs.len() / 3 {
            ui.horizontal(|ui| {
                for i in row * 3..row * 3 + 3 {
                    if let Some(c) = rgb.customs.get(i) {
                        let motion = MOTIONS.iter().find(|m| m.0 == c.motion).map_or("", |m| m.2);
                        let icon = if c.paint.is_some() { icon!("leds") } else { motion };
                        if effect_tile(ui, icon, &c.name, editing.as_ref() == Some(&c.id), 3).clicked() {
                            chosen = Some(c.clone());
                        }
                    } else if i == rgb.customs.len() {
                        let new = editing.as_ref().is_some_and(|id| rgb.customs.iter().all(|c| c.id != *id));
                        if effect_tile(ui, icon!("crear"), "Crear efecto", new, 3).clicked() {
                            chosen = Some(CustomEffect {
                                id: super::pet::new_id("efecto"),
                                name: String::new(),
                                colors: vec![SWATCHES[0].1, SWATCHES[2].1],
                                motion: Motion::Still,
                                smooth: true,
                                width: 100,
                                paint: Some(canvas::blank()),
                            });
                        }
                    }
                }
            });
        }
        if let Some(c) = chosen {
            rgb.edit.effect = RgbEffect::Custom;
            rgb.edit.custom = Some(c);
            rgb.stash = None;
        }
        ui.add_space(6.0);
        if rgb.edit.effect == RgbEffect::Custom && rgb.edit.custom.is_some() {
            card(ui, |ui| self.custom_editor(ui));
            ui.add_space(6.0);
        }
    }

    fn custom_editor(&mut self, ui: &mut Ui) {
        let Some(c) = &mut self.rgb.edit.custom else { return };
        let w = ui.available_width();
        text_field(ui, &mut c.name, "Nombre del efecto", w);
        let painted = c.paint.is_some();
        ui.horizontal(|ui| {
            if effect_tile(ui, icon!("leds"), "LED a LED", painted, 2).clicked() && !painted {
                c.paint = Some(self.rgb.stash.take().unwrap_or_else(canvas::blank));
            }
            if effect_tile(ui, icon!("ciclo"), "Con paleta", !painted, 2).clicked() && painted {
                self.rgb.stash = c.paint.take();
            }
        });
        if c.paint.is_some() {
            self.canvas_tools(ui);
        } else {
            self.palette_tools(ui);
        }
        self.save_custom(ui);
    }

    fn palette_tools(&mut self, ui: &mut Ui) {
        let Some(c) = &mut self.rgb.edit.custom else { return };
        field_label(ui, "Colores");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().interact_size = Vec2::splat(28.0);
            let count = c.colors.len();
            for (i, color) in c.colors.iter_mut().enumerate() {
                let resp = ui.color_edit_button_srgb(color);
                name_field(ui, &resp, &format!("Color {}", i + 1));
            }
            if count > 1 && icon_button(ui, Icon::Minus, "Quitar el último color").clicked() {
                c.colors.pop();
            }
            if count < MAX_COLORS && icon_button(ui, Icon::Plus, "Añadir color").clicked() {
                let fresh = SWATCHES.iter().find(|s| !c.colors.contains(&s.1)).unwrap_or(&SWATCHES[0]);
                c.colors.push(fresh.1);
            }
        });
        field_label(ui, "Movimiento");
        for row in MOTIONS.chunks(3) {
            ui.horizontal(|ui| {
                for (motion, label, icon) in row {
                    if effect_tile(ui, icon, label, c.motion == *motion, 3).clicked() {
                        c.motion = *motion;
                    }
                }
            });
        }
        ui.checkbox(&mut c.smooth, "Mezclar los colores");
        if c.motion.has_width() {
            slider(ui, "Tamaño de la luz", &mut c.width, 10..=100, 5.0, |v| format!("{v}%"));
        }
    }

    fn save_custom(&mut self, ui: &mut Ui) {
        let Some(c) = self.rgb.edit.custom.clone() else { return };
        let saved = self.rgb.customs.iter().position(|x| x.id == c.id);
        let (mut save, mut delete) = (false, false);
        ui.horizontal(|ui| {
            let w = ui.available_width() - if saved.is_some() { 40.0 } else { 0.0 };
            ui.add_enabled_ui(saved.is_none_or(|i| self.rgb.customs[i] != c), |ui| {
                save = tile_button(ui, vec2(w, 32.0), None, "Guardar efecto", false).clicked();
            });
            delete = saved.is_some() && icon_button(ui, Icon::Close, "Eliminar efecto").clicked();
        });
        if save && c.name.trim().is_empty() {
            return self.say("Escribe un nombre para el efecto.");
        }
        let done = match saved {
            Some(i) if delete => {
                self.rgb.customs.remove(i);
                format!("Efecto \"{}\" eliminado.", c.name)
            }
            Some(i) if save => {
                self.rgb.customs[i] = c.clone();
                format!("Efecto \"{}\" guardado.", c.name)
            }
            None if save => {
                self.rgb.customs.push(c.clone());
                format!("Efecto \"{}\" guardado. Pulsa Aplicar RGB para usarlo.", c.name)
            }
            _ => return,
        };
        self.backend.save_rgb_effects(self.rgb.customs.clone(), done);
    }
}

/// Muestras, código HEX y selector de un color.
pub(super) fn color_field(ui: &mut Ui, title: &str, color: &mut [u8; 3], hex: &mut String) {
    field_label(ui, title);
    let before = *color;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        for (name, c) in SWATCHES {
            if swatch(ui, name, c, *color == c).clicked() {
                *color = c;
            }
        }
    });
    ui.horizontal(|ui| {
        note(ui, "HEX");
        let w = ui.available_width() - 48.0;
        let field = egui::TextEdit::singleline(hex)
            .id_salt(title)
            .font(FontId::monospace(13.0))
            .char_limit(7)
            .margin(egui::Margin::symmetric(10, 7))
            .desired_width(w);
        let resp = ui.add(field);
        name_field(ui, &resp, &format!("{title} en HEX"));
        ui.spacing_mut().interact_size = vec2(40.0, 32.0);
        let picker = ui.color_edit_button_srgb(color).on_hover_text("Elegir color");
        name_field(ui, &picker, &format!("Elegir {}", title.to_lowercase()));
        if *color != before {
            *hex = to_hex(*color);
        } else if resp.changed()
            && let Some(c) = parse_hex(hex)
        {
            *color = c;
        }
    });
    if parse_hex(hex).is_none() {
        ui.colored_label(DANGER, "Usa el formato #RRGGBB.");
    }
}

fn swatch(ui: &mut Ui, name: &str, c: [u8; 3], active: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
    let color = Color32::from_rgb(c[0], c[1], c[2]);
    let p = ui.painter();
    let hot = resp.hovered() || resp.has_focus();
    radial_glow(p, rect.center(), Vec2::splat(22.0), alpha(color, if active { 0.5 } else { 0.22 }));
    p.circle_filled(rect.center(), if hot { 15.0 } else { 14.0 }, color);
    let border = if active { Color32::WHITE } else { alpha(Color32::WHITE, 0.2) };
    p.circle_stroke(rect.center(), 14.0, Stroke::new(2.0, border));
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, active, name));
    resp.on_hover_text(name)
}
