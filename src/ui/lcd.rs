//! Pantalla LCD: vista previa, edición sobre el lienzo y panel de opciones.

use super::images::{Key, Picture};
use super::theme::*;
use super::widgets::*;
use super::{App, View};
use crate::backend::{PickTarget, lcd_label};
use crate::config::{PetLayout, SavedLcd, UiPrefs};
use crate::media::{CropRect, MonitorInfo};
use crate::protocol::{MAX_FPS, FitMode, ImageTransform};
use crate::vdd::VddStatus;
use eframe::egui::{
    self, Align, Align2, Color32, DragValue, FontId, Frame, Layout, Margin, Painter, Rect, RichText, Sense, Stroke,
    StrokeKind, Ui, Vec2, epaint::Shadow, pos2, vec2,
};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Image,
    Gif,
    Video,
    Monitor,
    Pet,
}

impl Mode {
    fn editable(self) -> bool {
        matches!(self, Mode::Image | Mode::Gif | Mode::Pet)
    }
}

pub fn fit_name(fit: FitMode) -> &'static str {
    match fit {
        FitMode::Cover => "cover",
        FitMode::Contain => "contain",
        FitMode::Fill => "fill",
    }
}

fn fit_from_name(name: &str) -> FitMode {
    match name {
        "contain" => FitMode::Contain,
        "fill" => FitMode::Fill,
        _ => FitMode::Cover,
    }
}

pub struct LcdState {
    /// Ya se sabe si la pantalla está conectada.
    pub checked: bool,
    pub connected: bool,
    pub width: u16,
    pub height: u16,
    /// Qué se está transmitiendo ahora.
    pub live: Option<String>,
    pub mode: Mode,
    pub file: String,
    pub rotate: u16,
    pub fit: FitMode,
    pub zoom: f32,
    pub pan: Vec2,
    pub gif_speed: f32,
    pub video_fps: u32,
    pub video_loop: bool,
    pub monitors: Vec<MonitorInfo>,
    pub monitor: usize,
    pub monitor_fps: u32,
    pub crop_on: bool,
    pub crop: CropRect,
    pub vdd: Option<VddStatus>,
    pub vdd_busy: bool,
    pub editing: bool,
    /// La posición de la mascota cambió y falta guardarla.
    pub pet_layout_changed: Option<Instant>,
}

impl LcdState {
    pub fn new(prefs: &UiPrefs) -> Self {
        Self {
            checked: false,
            connected: false,
            width: 240,
            height: 320,
            live: None,
            mode: Mode::Image,
            file: String::new(),
            rotate: prefs.rotate,
            fit: fit_from_name(&prefs.fit),
            zoom: 1.0,
            pan: Vec2::ZERO,
            gif_speed: 1.0,
            video_fps: MAX_FPS,
            video_loop: true,
            monitors: Vec::new(),
            monitor: 0,
            monitor_fps: MAX_FPS,
            crop_on: false,
            crop: CropRect { x: 0, y: 0, w: 640, h: 480 },
            vdd: None,
            vdd_busy: false,
            editing: false,
            pet_layout_changed: None,
        }
    }

    fn landscape(&self) -> bool {
        self.rotate == 90 || self.rotate == 270
    }

    /// Tamaño de la pantalla tal como se mira, según la orientación.
    fn view_size(&self) -> (u16, u16) {
        if self.landscape() { (self.height, self.width) } else { (self.width, self.height) }
    }

    /// Rellena los controles con lo que está (o estaba) aplicado.
    pub fn load_saved(&mut self, saved: &SavedLcd) {
        match saved {
            SavedLcd::Image { path, transform, .. } => {
                self.file = path.clone();
                self.load_transform(transform);
                self.set_mode(Mode::Image);
            }
            SavedLcd::Gif { path, transform, speed, .. } => {
                self.file = path.clone();
                self.gif_speed = *speed;
                self.load_transform(transform);
                self.set_mode(Mode::Gif);
            }
            SavedLcd::Video { path, rotate, fps, loop_video, .. } => {
                self.file = path.clone();
                self.rotate = *rotate;
                self.video_fps = (*fps).min(MAX_FPS);
                self.video_loop = *loop_video;
                self.set_mode(Mode::Video);
            }
            SavedLcd::Monitor { monitor_index, rotate, fps, crop, .. } => {
                self.monitor = *monitor_index;
                self.rotate = *rotate;
                self.monitor_fps = (*fps).min(MAX_FPS);
                self.crop_on = crop.is_some();
                self.crop = crop.unwrap_or(self.crop);
                self.set_mode(Mode::Monitor);
            }
            SavedLcd::Pet { rotate, .. } => {
                self.rotate = *rotate;
                self.set_mode(Mode::Pet);
            }
        }
    }

    fn load_transform(&mut self, t: &ImageTransform) {
        self.fit = t.fit;
        self.zoom = t.zoom;
        self.pan = vec2(t.pan_x, t.pan_y);
        self.rotate = t.rotate;
    }

    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.editing &= mode.editable();
    }

    fn transform(&self) -> ImageTransform {
        ImageTransform {
            fit: self.fit,
            zoom: self.zoom,
            pan_x: self.pan.x,
            pan_y: self.pan.y,
            rotate: self.rotate,
        }
    }

    /// Lo que se enviaría a la pantalla, o qué falta para poder enviarlo.
    pub fn to_saved(&self) -> Result<SavedLcd, &'static str> {
        let (width, height, rotate, path) = (self.width, self.height, self.rotate, self.file.clone());
        let need_file = |msg| if path.is_empty() { Err(msg) } else { Ok(()) };
        Ok(match self.mode {
            Mode::Image => {
                need_file("Selecciona una imagen primero.")?;
                SavedLcd::Image { path, width, height, transform: self.transform() }
            }
            Mode::Gif => {
                need_file("Selecciona un GIF primero.")?;
                SavedLcd::Gif { path, width, height, transform: self.transform(), speed: self.gif_speed }
            }
            Mode::Video => {
                need_file("Selecciona un video primero.")?;
                SavedLcd::Video { path, width, height, rotate, fps: self.video_fps, loop_video: self.video_loop }
            }
            Mode::Monitor => SavedLcd::Monitor {
                monitor_index: self.monitor,
                width,
                height,
                rotate,
                fps: self.monitor_fps,
                crop: self.crop_on.then_some(self.crop),
            },
            Mode::Pet => SavedLcd::Pet { width, height, rotate },
        })
    }

    fn change_zoom(&mut self, delta: f32) {
        self.zoom = (self.zoom + delta).clamp(1.0, 3.0);
    }
}

/// Dónde queda la imagen dentro de la pantalla; mismas cuentas que `prepare_image_for_panel`.
pub fn placed_image(screen: Rect, img: Vec2, fit: FitMode, zoom: f32, pan: Vec2) -> Rect {
    let ratio = screen.size() / img;
    let size = match fit {
        FitMode::Cover => img * ratio.x.max(ratio.y) * zoom,
        FitMode::Contain => img * ratio.x.min(ratio.y) * zoom,
        FitMode::Fill => screen.size() * zoom,
    };
    let room = (size - screen.size()).abs() / 2.0;
    Rect::from_center_size(screen.center() + pan * room, size)
}

fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// Archivo elegido y el botón para elegir otro. Devuelve si se pulsa.
pub(super) fn file_picker(ui: &mut Ui, path: &str) -> bool {
    ui.horizontal(|ui| {
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width() - 78.0, 32.0), Sense::hover());
        let p = ui.painter();
        p.rect(rect, RADIUS, SURFACE, Stroke::new(1.0, BORDER), StrokeKind::Inside);
        let (text, color) = if path.is_empty() { ("Selecciona un archivo…", MUTED) } else { (file_name(path), TEXT) };
        let g = elided(p, text, FontId::proportional(13.0), color, rect.width() - 20.0);
        p.galley(pos2(rect.left() + 10.0, rect.center().y - g.size().y / 2.0), g, color);
        if !path.is_empty() {
            resp.on_hover_text(path);
        }
        ui.add_sized([70.0, 32.0], egui::Button::new("Elegir")).clicked()
    })
    .inner
}

/// Cómo ocupa la imagen la pantalla. Devuelve si cambia.
pub(super) fn fit_tiles(ui: &mut Ui, fit: &mut FitMode) -> bool {
    let w = ((ui.available_width() - 16.0) / 3.0).floor();
    let before = *fit;
    ui.horizontal(|ui| {
        for (new, label) in [(FitMode::Cover, "Recortar"), (FitMode::Contain, "Encajar"), (FitMode::Fill, "Estirar")] {
            if tile_button(ui, vec2(w, 34.0), None, label, *fit == new).clicked() {
                *fit = new;
            }
        }
    });
    before != *fit
}

/// Escritorio de muestra para el modo «Mini monitor».
fn monitor_art(p: &Painter, center: egui::Pos2) {
    let o = center - vec2(70.0, 44.0);
    let r = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(o + vec2(x, y), vec2(w, h));
    let slate = Color32::from_rgb(148, 163, 184);
    p.rect(r(4.0, 4.0, 132.0, 80.0), 8, Color32::from_rgb(12, 16, 27), Stroke::new(1.5, alpha(CYAN, 0.45)), StrokeKind::Middle);
    p.rect(r(14.0, 14.0, 60.0, 46.0), 4, Color32::from_rgb(21, 28, 46), Stroke::new(1.0, alpha(slate, 0.28)), StrokeKind::Middle);
    p.rect_filled(r(14.0, 14.0, 60.0, 9.0), 4, Color32::from_rgb(30, 39, 64));
    p.circle_filled(o + vec2(20.0, 18.5), 1.6, MAGENTA);
    p.circle_filled(o + vec2(25.5, 18.5), 1.6, CYAN);
    p.rect_filled(r(20.0, 29.0, 38.0, 4.0), 2, alpha(CYAN, 0.45));
    p.rect_filled(r(20.0, 37.0, 46.0, 3.0), 1, alpha(slate, 0.3));
    p.rect_filled(r(20.0, 44.0, 32.0, 3.0), 1, alpha(slate, 0.22));
    p.rect(r(80.0, 14.0, 46.0, 46.0), 4, Color32::from_rgb(20, 25, 40), Stroke::new(1.0, alpha(VIOLET, 0.35)), StrokeKind::Middle);
    p.circle_stroke(o + vec2(103.0, 34.0), 10.0, Stroke::new(2.0, VIOLET));
    p.rect_filled(r(88.0, 50.0, 30.0, 3.5), 1, alpha(VIOLET, 0.45));
    p.rect_filled(r(14.0, 68.0, 112.0, 8.0), 3, Color32::from_rgb(20, 26, 41));
    p.rect_filled(r(54.0, 70.5, 32.0, 3.0), 1, alpha(CYAN, 0.55));
    let arrow = [(90.0, 36.0), (90.0, 50.0), (93.8, 46.8), (101.0, 45.2)];
    let pts = arrow.iter().map(|&(x, y)| o + vec2(x, y)).collect();
    p.add(egui::Shape::convex_polygon(pts, Color32::WHITE, Stroke::new(1.0, BG)));
}

fn screen_message(p: &Painter, screen: Rect, title: &str, text: &str) {
    let w = screen.width() - 28.0;
    let title = elided(p, title, semibold((screen.width() / 9.0).min(17.0)), TEXT, w);
    let body = p.layout(text.into(), FontId::proportional(12.0), MUTED, w);
    let top = screen.center().y - (title.size().y + body.size().y + 6.0) / 2.0;
    let below = top + title.size().y + 6.0;
    p.galley(pos2(screen.center().x - title.size().x / 2.0, top), title, TEXT);
    p.galley(pos2(screen.center().x - body.size().x / 2.0, below), body, MUTED);
}

fn grid_overlay(p: &Painter, r: Rect) {
    let st = Stroke::new(1.0, alpha(CYAN, 0.28));
    for i in 1..3 {
        let f = i as f32 / 3.0;
        p.vline(egui::lerp(r.x_range(), f), r.y_range(), st);
        p.hline(r.x_range(), egui::lerp(r.y_range(), f), st);
    }
    let edge = r.shrink(0.5);
    let pts = [edge.left_top(), edge.right_top(), edge.right_bottom(), edge.left_bottom(), edge.left_top()];
    p.extend(egui::Shape::dashed_line(&pts, Stroke::new(1.0, alpha(CYAN, 0.65)), 4.0, 4.0));
}

impl App {
    pub(super) fn apply_lcd(&mut self) {
        let cfg = match self.lcd.to_saved() {
            Ok(cfg) => cfg,
            Err(missing) => return self.say(missing),
        };
        let done = match self.lcd.mode {
            Mode::Image => "Imagen aplicada en la pantalla.",
            Mode::Gif => "Reproduciendo GIF en bucle.",
            Mode::Video => "Reproduciendo video en la pantalla.",
            Mode::Monitor => "Proyectando monitor en vivo.",
            Mode::Pet => "Mascota activa en la pantalla.",
        };
        self.say(format!("Enviando a la pantalla: {}…", lcd_label(&cfg)));
        self.backend.apply_lcd(cfg, done);
    }

    fn edit_pet_layout(&mut self, f: impl FnOnce(&mut PetLayout)) {
        let layout = &mut self.active_pet_mut().layout;
        f(layout);
        layout.scale = layout.scale.clamp(0.4, 1.8);
        layout.offset_x = layout.offset_x.clamp(-1.0, 1.0);
        layout.offset_y = layout.offset_y.clamp(-1.0, 1.0);
        let layout = *layout;
        self.backend.pet.set_layout(layout);
        self.lcd.pet_layout_changed = Some(Instant::now());
    }

    /// Guarda la posición de la mascota cuando se deja de mover.
    pub(super) fn flush_pet_layout(&mut self, ctx: &egui::Context) {
        const QUIET: Duration = Duration::from_millis(250);
        let Some(at) = self.lcd.pet_layout_changed else {
            return;
        };
        if at.elapsed() >= QUIET {
            self.lcd.pet_layout_changed = None;
            let layout = self.active_pet_mut().layout;
            self.backend.save_pet_layout(layout);
        } else {
            ctx.request_repaint_after(QUIET - at.elapsed());
        }
    }

    fn zoom_step(&mut self, image_step: f32, pet_step: f32) {
        if self.lcd.mode == Mode::Pet {
            self.edit_pet_layout(|l| l.scale += pet_step);
        } else {
            self.lcd.change_zoom(image_step);
        }
    }

    pub(super) fn lcd_stage(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.set_min_height(32.0);
            note(ui, &format!("Panel LCD USB · {}×{}", self.lcd.width, self.lcd.height));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some(live) = &self.lcd.live {
                    let text = ui.label(RichText::new(live).font(semibold(12.0)).color(MINT));
                    let dot = pos2(text.rect.left() - 10.0, text.rect.center().y);
                    radial_glow(ui.painter(), dot, vec2(9.0, 9.0), alpha(MINT, 0.5));
                    ui.painter().circle_filled(dot, 3.0, MINT);
                    ui.add_space(20.0);
                }
                if self.lcd.mode.editable() {
                    let label = if self.lcd.editing { "Salir" } else { "Editar" };
                    if tile_button(ui, vec2(88.0, 30.0), Some(Icon::Expand), label, self.lcd.editing)
                        .on_hover_text("Editar posición y tamaño")
                        .clicked()
                    {
                        self.lcd.editing = !self.lcd.editing;
                    }
                }
            });
        });

        let area = ui.available_rect_before_wrap();
        let toolbar_h = if self.lcd.editing { 56.0 } else { 0.0 };
        let (vw, vh) = self.lcd.view_size();
        // El lado largo mide 280 puntos, como mucho 1,5 veces más si hay sitio.
        let native = vec2(vw as f32, vh as f32);
        let base = native * (280.0 / native.x.max(native.y));
        let room = area.size() - vec2(60.0, 50.0 + toolbar_h);
        let k = (room.x / base.x).min(room.y / base.y).clamp(0.35, 1.5);
        let center = area.center() - vec2(0.0, toolbar_h / 2.0);
        let screen = Rect::from_center_size(center, (base * k).round());
        self.bezel(ui, screen);
        self.lcd_screen(ui, screen, (vw as u32, vh as u32));
        if self.lcd.editing {
            self.edit_toolbar(ui, pos2(center.x, screen.bottom() + 13.0 + 32.0));
        }
    }

    fn bezel(&self, ui: &Ui, screen: Rect) {
        let p = ui.painter();
        let body = screen.expand(13.0);
        for (blur, dy, a) in [(46, 22, 0.55), (18, 8, 0.45)] {
            let shadow = Shadow { offset: [0, dy], blur, spread: 0, color: alpha(Color32::BLACK, a) };
            p.add(shadow.as_shape(body, 20));
        }
        let glow = if self.lcd.editing { 0.26 } else { 0.1 };
        let halo = Shadow { offset: [0, 0], blur: 34, spread: 0, color: alpha(mix(CYAN, VIOLET, 0.4), glow) };
        p.add(halo.as_shape(body, 20));
        gradient_rect(p, body, 20.0, |t| mix(Color32::from_rgb(32, 38, 54), Color32::from_rgb(12, 15, 24), t));
        let edge = if self.lcd.editing { CYAN } else { alpha(Color32::WHITE, 0.16) };
        p.rect_stroke(body, 20, Stroke::new(1.5, edge), StrokeKind::Inside);
        p.rect_filled(screen, 10, Color32::from_rgb(6, 8, 12));
    }

    fn lcd_screen(&mut self, ui: &mut Ui, screen: Rect, native: (u32, u32)) {
        let p = ui.painter().with_clip_rect(screen);
        let resolution = format!("{} × {}", native.0, native.1);
        match self.lcd.mode {
            Mode::Image | Mode::Gif if !self.lcd.file.is_empty() => {
                let speed = if self.lcd.mode == Mode::Gif { self.lcd.gif_speed } else { 1.0 };
                match self.images.get(ui.ctx(), &Key::Media(self.lcd.file.clone()), speed) {
                    Picture::Ready(tex, size) => {
                        let img = placed_image(screen, size, self.lcd.fit, self.lcd.zoom, self.lcd.pan);
                        p.rect_filled(screen, 10, Color32::BLACK);
                        image_clipped(&p, tex, img, screen, 10.0);
                    }
                    Picture::Loading => screen_message(&p, screen, "Abriendo…", file_name(&self.lcd.file)),
                    Picture::Failed => {
                        screen_message(&p, screen, "No se pudo abrir", "Revisa que el archivo exista y sea una imagen.");
                    }
                }
            }
            Mode::Image | Mode::Gif => {
                screen_message(&p, screen, &resolution, "Elige una imagen, GIF, video o monitor");
            }
            Mode::Video => {
                let text = if self.lcd.file.is_empty() { "Elige un video" } else { file_name(&self.lcd.file) };
                screen_message(&p, screen, &resolution, text);
            }
            Mode::Monitor => {
                monitor_art(&p, screen.center() - vec2(0.0, 24.0));
                let name = self.lcd.monitors.iter().find(|m| m.index == self.lcd.monitor);
                let name = name.map_or("Monitor principal".into(), |m| format!("{} ({}×{})", m.name, m.width, m.height));
                let g = elided(&p, &name, semibold(12.5), TEXT, screen.width() - 20.0);
                let y = screen.center().y + 32.0;
                p.galley(pos2(screen.center().x - g.size().x / 2.0, y), g, TEXT);
                let sub = format!("Captura a {} FPS", self.lcd.monitor_fps);
                p.text(pos2(screen.center().x, y + 20.0), Align2::CENTER_TOP, sub, FontId::proportional(11.5), MUTED);
            }
            Mode::Pet => {
                if let Some(tex) = self.pet_preview.texture(ui.ctx(), native.0, native.1) {
                    image_clipped(&p, tex, screen, screen, 10.0);
                }
                let pet = self.active_pet();
                if pet.builtin_kind != "cat" && self.backend.pet.current_target().2.is_none() {
                    screen_message(&p, screen, &pet.name, "Sin sprite asignado");
                }
            }
        }
        if !self.lcd.editing {
            return;
        }
        grid_overlay(&p, screen);
        let resp = ui.interact(screen, egui::Id::unique("lcd-lienzo"), Sense::drag()).on_hover_cursor(egui::CursorIcon::Grab);
        let (steps, moved) = (wheel_steps(ui, &resp), resp.drag_delta());
        if steps != 0.0 {
            self.zoom_step(0.08 * steps, 0.08 * steps);
        }
        if moved != Vec2::ZERO {
            if self.lcd.mode == Mode::Pet {
                let d = moved / 105.0;
                self.edit_pet_layout(|l| {
                    l.offset_x += d.x;
                    l.offset_y += d.y;
                });
            } else {
                self.lcd.pan = (self.lcd.pan + moved / 100.0).clamp(vec2(-1.0, -1.0), vec2(1.0, 1.0));
            }
        }
    }

    fn edit_toolbar(&mut self, ui: &mut Ui, center: egui::Pos2) {
        let size = vec2(400.0_f32.min(ui.available_width()), 44.0);
        let rect = Rect::from_center_size(center, size);
        let mut bar = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
        let ui = &mut bar;
        ui.painter().rect(rect, RADIUS, PANEL, Stroke::new(1.0, mix(BORDER, CYAN, 0.3)), StrokeKind::Inside);
        ui.add_space(8.0);
        if icon_button_tinted(ui, Icon::Minus, "Alejar", 28.0, None).clicked() {
            self.zoom_step(-0.15, -0.1);
        }
        let pet = self.lcd.mode == Mode::Pet;
        let zoom = if pet { self.active_pet().layout.scale } else { self.lcd.zoom };
        let label = RichText::new(format!("{zoom:.2}×")).font(semibold(12.0));
        ui.add_sized([44.0, 28.0], egui::Label::new(label));
        if icon_button_tinted(ui, Icon::Plus, "Acercar", 28.0, None).clicked() {
            self.zoom_step(0.15, 0.1);
        }
        if link(ui, "Centrar").clicked() {
            if pet {
                self.edit_pet_layout(|l| *l = PetLayout::default());
            } else {
                self.lcd.zoom = 1.0;
                self.lcd.pan = Vec2::ZERO;
            }
        }
        if size.x >= 390.0 {
            note(ui, "Arrastra para mover · Rueda para zoom");
        }
    }

    /* ------------------------------- Opciones ------------------------------ */

    pub(super) fn lcd_inspector(&mut self, ui: &mut Ui) {
        field_label(ui, "Tipo de pantalla");
        let w = half_width(ui);
        for row in [
            &[(Mode::Image, Icon::Image, "Imagen"), (Mode::Gif, Icon::Gif, "GIF")][..],
            &[(Mode::Video, Icon::Video, "Video"), (Mode::Monitor, Icon::Monitor, "Mini monitor")],
            &[(Mode::Pet, Icon::Cat, "Mascotas")],
        ] {
            ui.horizontal(|ui| {
                for &(mode, icon, label) in row {
                    let w = if row.len() == 1 { ui.available_width() } else { w };
                    if tile_button(ui, vec2(w, 38.0), Some(icon), label, self.lcd.mode == mode).clicked() {
                        self.lcd.set_mode(mode);
                    }
                }
            });
        }
        ui.add_space(8.0);

        match self.lcd.mode {
            Mode::Image => self.file_row(ui),
            Mode::Gif => {
                self.file_row(ui);
                slider(ui, "Velocidad", &mut self.lcd.gif_speed, 0.25..=3.0, 0.25, |v| format!("{v:.2}×"));
            }
            Mode::Video => {
                self.file_row(ui);
                slider(ui, "Fotogramas por segundo", &mut self.lcd.video_fps, 5..=MAX_FPS, 1.0, |v| format!("{v} FPS"));
                ui.checkbox(&mut self.lcd.video_loop, "Repetir en bucle");
            }
            Mode::Monitor => self.monitor_options(ui),
            Mode::Pet => self.pet_panel(ui),
        }
        ui.add_space(8.0);
        self.orientation(ui);

        if matches!(self.lcd.mode, Mode::Image | Mode::Gif) {
            ui.add_space(8.0);
            field_label(ui, "Ajuste de imagen");
            if fit_tiles(ui, &mut self.lcd.fit) {
                self.save_prefs();
            }
            note(ui, "Pulsa Editar en la vista previa para mover y acercar la imagen directamente.");
        }
    }

    fn file_row(&mut self, ui: &mut Ui) {
        field_label(ui, "Archivo multimedia");
        if file_picker(ui, &self.lcd.file) {
            let (name, ext): (_, &'static [&'static str]) = match self.lcd.mode {
                Mode::Gif => ("GIF animado", &["gif"]),
                Mode::Video => ("Video", &["mp4", "webm", "mkv", "mov", "avi"]),
                _ => ("Imagen", &["png", "jpg", "jpeg", "webp"]),
            };
            self.backend.pick_file(PickTarget::Media, name, ext);
        }
    }

    fn monitor_options(&mut self, ui: &mut Ui) {
        Frame::new().fill(SURFACE).stroke(Stroke::new(1.0, BORDER)).corner_radius(RADIUS).inner_margin(Margin::same(10)).show(
            ui,
            |ui| {
                let (state, action) = match &self.lcd.vdd {
                    _ if self.lcd.vdd_busy => ("Un momento…", "Configurando monitor…"),
                    None => ("Revisando…", "Crear monitor virtual"),
                    Some(v) if !v.installed => ("No instalado", "Crear monitor virtual"),
                    Some(v) if v.enabled => ("Activo", "Desactivar monitor virtual"),
                    Some(_) => ("Desactivado", "Activar monitor virtual"),
                };
                label_value(ui, "Monitor virtual", state);
                ui.add_enabled_ui(!self.lcd.vdd_busy && self.lcd.vdd.is_some(), |ui| {
                    if wide_button(ui, action).clicked() {
                        if let Some(status) = self.lcd.vdd.clone() {
                            self.lcd.vdd_busy = true;
                            self.say("Configurando monitor secundario virtual…");
                            self.backend.vdd_action(status);
                        }
                    }
                });
            },
        );
        ui.add_space(4.0);

        field_label(ui, "Monitor de origen");
        let title = |m: &MonitorInfo| {
            let main = if m.is_primary { " · Principal" } else { "" };
            format!("[{}] {} ({}×{}){main}", m.index, m.name, m.width, m.height)
        };
        let current = self.lcd.monitors.iter().find(|m| m.index == self.lcd.monitor);
        let current = current.map_or("Sin monitores".into(), title);
        combo(ui, "Monitor de origen", ui.available_width(), &current, |ui| {
            for m in &self.lcd.monitors {
                ui.selectable_value(&mut self.lcd.monitor, m.index, title(m));
            }
        });
        slider(ui, "Frecuencia de captura", &mut self.lcd.monitor_fps, 5..=MAX_FPS, 1.0, |v| format!("{v} FPS"));
        ui.checkbox(&mut self.lcd.crop_on, "Recortar región específica");
        if self.lcd.crop_on {
            let w = half_width(ui);
            let c = &mut self.lcd.crop;
            for row in [[("X", &mut c.x, 0), ("Y", &mut c.y, 0)], [("Ancho", &mut c.w, 16), ("Alto", &mut c.h, 16)]] {
                ui.horizontal(|ui| {
                    for (label, value, min) in row {
                        ui.vertical(|ui| {
                            ui.set_width(w);
                            let name = field_label(ui, label);
                            let number = DragValue::new(value).range(min..=16384);
                            ui.add_sized([w, 32.0], number).labelled_by(name.id);
                        });
                    }
                });
            }
        }
    }

    fn orientation(&mut self, ui: &mut Ui) {
        const OPTIONS: [(u16, &str); 4] =
            [(0, "0° · Vertical"), (90, "90° · Horiz."), (180, "180° · Inv."), (270, "270° · Horiz. inv.")];
        field_label(ui, "Orientación");
        let before = self.lcd.rotate;
        ui.horizontal(|ui| {
            if icon_button(ui, Icon::RotateLeft, "Rotar -90°").clicked() {
                self.lcd.rotate = (self.lcd.rotate + 270) % 360;
            }
            let label = OPTIONS.iter().find(|o| o.0 == self.lcd.rotate).map_or("", |o| o.1);
            combo(ui, "Orientación", ui.available_width() - 40.0, label, |ui| {
                for (deg, label) in OPTIONS {
                    ui.selectable_value(&mut self.lcd.rotate, deg, label);
                }
            });
            if icon_button(ui, Icon::RotateRight, "Rotar +90°").clicked() {
                self.lcd.rotate = (self.lcd.rotate + 90) % 360;
            }
        });
        if before != self.lcd.rotate {
            self.save_prefs();
        }
    }

    pub(super) fn pet_visible(&self) -> bool {
        self.view == View::Lcd && self.lcd.mode == Mode::Pet
    }
}
