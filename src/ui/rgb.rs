//! Iluminación RGB: visor de RAM y ventiladores con los colores en vivo, y panel de opciones.

use super::App;
use super::images::texture_options;
use super::theme::*;
use super::widgets::*;
use crate::rgb::{RgbApplyParams, RgbDeviceInfo, RgbEffect};
use eframe::egui::{
    self, Align2, Color32, FontId, Mesh, Painter, Pos2, Rect, Sense, Stroke, TextureHandle, TextureId, Ui, Vec2,
    WidgetInfo, accesskit::Role, pos2, vec2,
};
use std::collections::HashMap;
use std::f32::consts::TAU;
use std::time::Duration;

const FURY: &str = "fury:smbus";
const ALL: &str = "all";
const EFFECTS: [(RgbEffect, &str); 4] = [
    (RgbEffect::Static, "Estático"),
    (RgbEffect::Breathing, "Pulso"),
    (RgbEffect::Rainbow, "Arcoíris"),
    (RgbEffect::Off, "Apagar"),
];
const SWATCHES: [(&str, [u8; 3]); 6] = [
    ("Cian RGB", [0x00, 0xE5, 0xFF]),
    ("Violeta", [0x8B, 0x5C, 0xF6]),
    ("Magenta", [0xFF, 0x2A, 0x85]),
    ("Menta", [0x00, 0xFF, 0xA3]),
    ("Ámbar", [0xFF, 0x6B, 0x00]),
    ("Blanco puro", [0xEC, 0xEF, 0xF1]),
];

pub struct RgbState {
    pub devices: Vec<RgbDeviceInfo>,
    pub states: HashMap<String, RgbApplyParams>,
    pub target: String,
    zone: String,
    effect: RgbEffect,
    color: [u8; 3],
    hex: String,
    brightness: u8,
    speed: u8,
    zoom: f32,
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
        Self {
            devices: Vec::new(),
            states: HashMap::new(),
            target: ALL.into(),
            zone: String::new(),
            effect: RgbEffect::Static,
            color: SWATCHES[0].1,
            hex: to_hex(SWATCHES[0].1),
            brightness: 80,
            speed: 1,
            zoom: 1.0,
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

    pub fn free_textures(&mut self) {
        self.textures = None;
    }

    pub fn select(&mut self, id: &str) {
        self.target = id.into();
        self.zone.clear();
        self.reset_zone();
        self.load_state();
    }

    pub fn set_states(&mut self, states: HashMap<String, RgbApplyParams>) {
        self.states = states;
        self.load_state();
    }

    /// Pone en los controles lo que tiene aplicado el dispositivo elegido.
    fn load_state(&mut self) {
        let key = if self.target == ALL { FURY } else { &self.target };
        let Some(st) = self.states.get(key).cloned() else {
            return;
        };
        self.effect = st.effect;
        self.brightness = st.brightness.min(100);
        self.speed = st.speed.min(2);
        if st.effect != RgbEffect::Off && (st.r, st.g, st.b) != (0, 0, 0) {
            self.set_color([st.r, st.g, st.b]);
        }
    }

    fn set_color(&mut self, c: [u8; 3]) {
        self.color = c;
        self.hex = to_hex(c);
    }

    /// Módulo de RAM elegido, si se edita solo uno.
    fn ram_index(&self) -> Option<usize> {
        if self.target != FURY {
            return None;
        }
        let n: usize = self.zone.strip_prefix("RAM ")?.split_whitespace().next()?.parse().ok()?;
        Some(n.saturating_sub(1))
    }

    fn speed_factor(&self) -> f32 {
        [0.6, 1.15, 2.0][self.speed.min(2) as usize]
    }

    /// Color e intensidad de un LED en el instante `t`.
    fn led(&self, t: f32, phase: f32) -> (Color32, f32) {
        let level = (self.brightness as f32 / 100.0).max(0.08);
        let base = Color32::from_rgb(self.color[0], self.color[1], self.color[2]);
        let speed = self.speed_factor();
        match self.effect {
            RgbEffect::Off => (Color32::from_rgb(40, 46, 58), 0.0),
            RgbEffect::Static => (base, level),
            RgbEffect::Breathing => (base, level * (0.2 + 0.8 * (0.5 + 0.5 * (t * 2.2 * speed).sin()))),
            RgbEffect::Rainbow => (rainbow((t * 0.2 * speed + phase).rem_euclid(1.0)), level),
        }
    }
}

/// Tono (0..1) con saturación 0,94 y luminosidad 0,54.
fn rainbow(h: f32) -> Color32 {
    let (s, l) = (0.94_f32, 0.54_f32);
    let a = s * l.min(1.0 - l);
    let channel = |n: f32| {
        let k = (n + h * 12.0) % 12.0;
        let v = l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0);
        (v * 255.0).round() as u8
    };
    Color32::from_rgb(channel(0.0), channel(8.0), channel(4.0))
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
    fn paint_ram(&self, p: &Painter, tex: TextureId, r: Rect, idx: usize, selected: bool, t: f32) {
        let fade = if selected { 1.0 } else { 0.42 };
        let phase = |x: f32| x * 11.0 * 0.065 + idx as f32 * 0.18;
        let bar = 0.142;
        if selected && self.effect != RgbEffect::Off {
            for i in 0..12 {
                let x = (i as f32 + 0.5) / 12.0;
                let (c, k) = self.led(t, phase(x));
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
            let (c, k) = self.led(t, phase(x));
            let c = if selected && k > 0.0 { tint(c, k, 1.0) } else { Color32::from_gray(90).gamma_multiply(fade) };
            [(at(x, top(x)), pos2(x, top(x)), c), (at(x, bar), pos2(x, bar), c)]
        }));
        p.add(mul);
        if selected && self.effect != RgbEffect::Off {
            let uv = egui::epaint::WHITE_UV;
            let add = strip(Mesh::default(), cols().map(|x| {
                let (c, k) = self.led(t, phase(x));
                [(at(x, top(x)), uv, light(c, 0.3 * k)), (at(x, bar), uv, light(c, 0.3 * k))]
            }));
            p.add(add);
        }
        let color = if selected { alpha(TEXT, 0.85) } else { alpha(MUTED, 0.6) };
        p.text(r.right_bottom() + vec2(-6.0, 3.0), Align2::RIGHT_TOP, format!("RAM {}", idx + 1), semibold(11.0), color);
    }

    fn paint_fan(&self, p: &Painter, tex: TextureId, center: Pos2, size: f32, idx: usize, t: f32) {
        let (main, level) = self.led(t, idx as f32 * 0.25);
        let on = self.effect != RgbEffect::Off;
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
            let (c, k) = self.led(t, a + idx as f32 * 0.2);
            if on { tint(c, k, 1.0) } else { Color32::from_gray(100) }
        });
        p.add(mul);
        if on {
            let add = ring(Mesh::default(), false, &|a| {
                let (c, k) = self.led(t, a + idx as f32 * 0.2);
                light(c, 0.4 * k)
            });
            p.add(add);
            // Reflejo sobre las aspas translúcidas
            radial_glow(p, center, Vec2::splat(size * 0.42), light(main, 0.24 * level));
        }
    }
}

impl App {
    pub(super) fn apply_rgb(&mut self) {
        let rgb = &self.rgb;
        if parse_hex(&rgb.hex).is_none() {
            return self.say("Código HEX inválido (usa formato #RRGGBB).");
        }
        let all = rgb.target == ALL;
        let ids: Vec<String> =
            if all { rgb.devices.iter().map(|d| d.id.clone()).collect() } else { vec![rgb.target.clone()] };
        if ids.is_empty() {
            return self.say("No hay dispositivos RGB seleccionados.");
        }
        let params = RgbApplyParams {
            zone: (!all && !rgb.zone.is_empty()).then(|| rgb.zone.clone()),
            effect: rgb.effect,
            r: rgb.color[0],
            g: rgb.color[1],
            b: rgb.color[2],
            brightness: rgb.brightness,
            speed: rgb.speed,
        };
        let note = if rgb.effect == RgbEffect::Off { "Apagado".into() } else { rgb.hex.clone() };
        self.backend.apply_rgb(ids, params, note);
    }

    pub(super) fn rgb_stage(&mut self, ui: &mut Ui) {
        let title = match self.rgb.device() {
            Some(d) => d.name.clone(),
            None => format!("Todos los dispositivos RGB ({})", self.rgb.devices.len()),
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
        self.rgb.zoom = (self.rgb.zoom + 0.1 * steps).clamp(0.65, 1.5);
        let zoom = ui.ctx().animate_value_with_time(egui::Id::unique("rgb-zoom"), self.rgb.zoom, 0.15);

        let rgb = &self.rgb;
        let t = ui.input(|i| i.time) as f32;
        let p = ui.painter().with_clip_rect(area.expand2(vec2(20.0, 54.0)));
        let view = Rect::from_min_max(area.min, area.max - vec2(0.0, 44.0));
        let fans = rgb.target != FURY && rgb.target != ALL;
        let fury = rgb.devices.iter().find(|d| d.id == FURY);
        let count = fury.map_or(2, |d| d.zones.len().saturating_sub(1).max(1));
        let caption = if fans {
            let size = (view.width() * 0.42).min(view.height() * 0.78).min(220.0) * zoom;
            for i in 0..2 {
                let x = (i as f32 - 0.5) * size * 1.12;
                rgb.paint_fan(&p, fan_tex, view.center() + vec2(x, 0.0), size, i, t);
            }
            let zone = if rgb.zone.is_empty() { "Todas las zonas" } else { &rgb.zone };
            format!("{title} · {zone}")
        } else {
            const ASPECT: f32 = 920.0 / 278.0;
            let w = (view.width() * 0.78).min(420.0);
            let h = (view.height() * 0.76 / count as f32).min(w / ASPECT).min(124.0) * zoom;
            let gap = (h * 0.26).max(24.0);
            let total = count as f32 * h + (count - 1) as f32 * gap;
            for i in 0..count {
                let y = view.center().y - total / 2.0 + i as f32 * (h + gap);
                let r = Rect::from_min_size(pos2(view.center().x - h * ASPECT / 2.0, y), vec2(h * ASPECT, h));
                let selected = rgb.ram_index().is_none_or(|s| s == i);
                rgb.paint_ram(&p, ram_tex, r, i, selected, t);
            }
            match rgb.ram_index() {
                Some(i) => format!("Editando RAM {} de {count}", i + 1),
                None => format!("{count}× Memoria RAM DDR5 RGB · Aplicando a todas"),
            }
        };
        let base = area.center_bottom();
        let g = elided(&p, &caption, semibold(12.5), TEXT, area.width() - 20.0);
        p.galley(pos2(base.x - g.size().x / 2.0, base.y - 38.0), g, TEXT);
        let hint = "Rueda para acercar o alejar";
        p.text(base - vec2(0.0, 4.0), Align2::CENTER_BOTTOM, hint, FontId::proportional(11.5), MUTED);
        if matches!(rgb.effect, RgbEffect::Breathing | RgbEffect::Rainbow) {
            ui.ctx().request_repaint_after(Duration::from_millis(33));
        }
    }

    pub(super) fn rgb_inspector(&mut self, ui: &mut Ui) {
        field_label(ui, "Dispositivo");
        let all = format!("Todos los dispositivos RGB ({})", self.rgb.devices.len());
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

        ui.add_space(6.0);
        field_label(ui, "Efecto de iluminación");
        let w = half_width(ui);
        for row in EFFECTS.chunks(2) {
            ui.horizontal(|ui| {
                for (effect, label) in row {
                    if tile_button(ui, vec2(w, 36.0), None, label, self.rgb.effect == *effect).clicked() {
                        self.rgb.effect = *effect;
                    }
                }
            });
        }

        ui.add_space(6.0);
        field_label(ui, "Color principal");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            for (name, color) in SWATCHES {
                if swatch(ui, name, color, self.rgb.color == color).clicked() {
                    self.rgb.set_color(color);
                }
            }
        });
        ui.horizontal(|ui| {
            note(ui, "HEX");
            let w = ui.available_width() - 48.0;
            let field = egui::TextEdit::singleline(&mut self.rgb.hex)
                .font(FontId::monospace(13.0))
                .char_limit(7)
                .margin(egui::Margin::symmetric(10, 7))
                .desired_width(w);
            let resp = ui.add(field);
            name_field(ui, &resp, "Color en HEX");
            if resp.changed() {
                if let Some(c) = parse_hex(&self.rgb.hex) {
                    self.rgb.color = c;
                }
            }
            ui.spacing_mut().interact_size = vec2(40.0, 32.0);
            let mut c = self.rgb.color;
            let picker = ui.color_edit_button_srgb(&mut c).on_hover_text("Elegir color");
            name_field(ui, &picker, "Elegir color");
            if picker.changed() {
                self.rgb.set_color(c);
            }
        });
        if parse_hex(&self.rgb.hex).is_none() {
            ui.colored_label(DANGER, "Usa el formato #RRGGBB.");
        }

        ui.add_space(6.0);
        slider(ui, "Brillo", &mut self.rgb.brightness, 0..=100, 1.0, |v| format!("{v}%"));
        ui.add_space(4.0);
        slider(ui, "Velocidad de efecto", &mut self.rgb.speed, 0..=2, 1.0, |v| {
            ["Baja", "Media", "Alta"][v.min(2) as usize].into()
        });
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
