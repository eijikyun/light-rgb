//! Ventana de Light RGB, dibujada con egui.

mod images;
mod lcd;
mod pet;
mod rgb;
mod settings;
mod theme;
mod tray;
mod widgets;

#[cfg(test)]
mod tests;

use crate::backend::{Backend, EventSink, PickTarget, UiEvent};
use crate::calendar;
use crate::config::{PetConfig, SavedProfile, UiPrefs, UserPreset, load_profile};
use crate::system;
use eframe::egui::{self, Align, CentralPanel, Frame, Key as KeyCode, Layout, Margin, Panel, RichText, ScrollArea, Sense, Stroke, Ui, vec2};
use images::{Images, PetPreview};
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use theme::*;
use widgets::*;

const SIDEBAR_CLOSED: f32 = 68.0;
const SIDEBAR_OPEN: f32 = 222.0;
const SIDEBAR_TIMEOUT: Duration = Duration::from_secs(6);
const MAX_LOGS: usize = 500;

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Lcd,
    Rgb,
    Settings,
}

struct LogLine {
    time: String,
    msg: String,
    error: bool,
}

pub struct App {
    backend: Arc<Backend>,
    events: Receiver<UiEvent>,
    images: Images,
    pet_preview: PetPreview,
    hwnd: Option<isize>,
    start_hidden: bool,
    frames: u32,

    view: View,
    last_main: View,
    sidebar_opened: Option<Instant>,
    feedback: (String, bool),
    log: VecDeque<LogLine>,
    refreshing: bool,
    autostart: bool,
    presets: Vec<UserPreset>,
    active_preset: Option<String>,
    preset_name: Option<String>,

    lcd: lcd::LcdState,
    rgb: rgb::RgbState,
    pet: PetConfig,
    pet_ui: pet::PetUi,
    /// Hay cambios de la mascota o de Ajustes sin guardar.
    pet_dirty: bool,
    settings: settings::SettingsUi,
}

impl App {
    fn new(ctx: &egui::Context, backend: Arc<Backend>, events: Receiver<UiEvent>, profile: SavedProfile) -> Self {
        theme::install(ctx);
        let mut app = Self {
            images: Images::new(ctx),
            pet_preview: PetPreview::new(ctx, backend.pet.clone()),
            hwnd: None,
            start_hidden: false,
            frames: 0,
            view: View::Lcd,
            last_main: View::Lcd,
            sidebar_opened: None,
            feedback: ("Listo.".into(), false),
            log: VecDeque::new(),
            refreshing: true,
            autostart: false,
            presets: profile.presets,
            active_preset: profile.active_preset_id,
            preset_name: None,
            lcd: lcd::LcdState::new(&profile.ui),
            rgb: rgb::RgbState::new(),
            settings: settings::SettingsUi::new(&profile.pet.calendar),
            pet: profile.pet,
            pet_ui: pet::PetUi::new(),
            pet_dirty: false,
            backend,
            events,
        };
        app.rgb.states = profile.rgb;
        if let Some(lcd) = &profile.lcd {
            app.lcd.load_saved(lcd);
        }
        app
    }

    fn say(&mut self, msg: impl Into<String>) {
        self.set_feedback(msg.into(), false);
    }

    fn set_feedback(&mut self, msg: String, error: bool) {
        let shown = if error {
            "Algo ha salido mal, para ver más información revisa los logs.".into()
        } else {
            msg.clone()
        };
        self.feedback = (shown, error);
        self.push_log(msg, error);
    }

    fn push_log(&mut self, msg: String, error: bool) {
        let now = calendar::now_rfc3339_local();
        let time = now.get(11..19).unwrap_or_default().to_string();
        self.log.push_front(LogLine { time, msg, error });
        self.log.truncate(MAX_LOGS);
    }

    fn save_prefs(&self) {
        self.backend.save_ui_prefs(UiPrefs {
            rotate: self.lcd.rotate,
            fit: lcd::fit_name(self.lcd.fit).into(),
            sidebar_collapsed: self.sidebar_opened.is_none(),
        });
    }

    /// Guarda la mascota y los ajustes. `done` se muestra como confirmación.
    fn save_pet(&mut self, done: Option<String>) {
        self.pet_dirty = false;
        self.pet.ensure_valid();
        self.backend.save_pet_config(self.pet.clone(), done);
    }

    fn save_pet_if_dirty(&mut self) {
        if self.pet_dirty {
            self.save_pet(None);
        }
    }

    fn open_view(&mut self, view: View) {
        if view != View::Settings {
            self.last_main = view;
        }
        self.view = view;
    }

    fn refresh(&mut self) {
        if !self.refreshing {
            self.refreshing = true;
            self.backend.refresh();
        }
    }

    fn handle_events(&mut self) {
        while let Ok(ev) = self.events.try_recv() {
            match ev {
                UiEvent::Log { msg, error } => self.push_log(msg, error),
                UiEvent::Feedback { msg, error } => self.set_feedback(msg, error),
                UiEvent::LcdConnected(info) => {
                    self.lcd.live = None;
                    self.lcd.checked = true;
                    self.lcd.connected = info.is_some();
                    if let Some(info) = info {
                        (self.lcd.width, self.lcd.height) = (info.width, info.height);
                    } else if self.view == View::Lcd {
                        self.open_view(View::Rgb);
                    }
                }
                UiEvent::Live(label) => {
                    if label.is_some() {
                        self.lcd.checked = true;
                        self.lcd.connected = true;
                    }
                    self.lcd.live = label;
                }
                UiEvent::Vdd(status) => self.lcd.vdd = Some(status),
                UiEvent::VddIdle => self.lcd.vdd_busy = false,
                UiEvent::Monitors { list, select_secondary } => {
                    if let Some(m) = list.iter().find(|m| select_secondary && !m.is_primary) {
                        self.lcd.monitor = m.index;
                    }
                    self.lcd.monitors = list;
                }
                UiEvent::RgbDevices(list) => self.rgb.set_devices(list),
                UiEvent::RgbStates(states) => self.rgb.set_states(states),
                UiEvent::Autostart(on) => self.autostart = on,
                UiEvent::RefreshDone => self.refreshing = false,
                UiEvent::Presets { list, active } => {
                    self.presets = list;
                    self.active_preset = active;
                }
                UiEvent::PresetApplied(p) => {
                    if let Some(saved) = &p.lcd {
                        self.lcd.load_saved(saved);
                    }
                    if !p.rgb.is_empty() {
                        let mut states = self.rgb.states.clone();
                        states.extend(p.rgb);
                        self.rgb.set_states(states);
                    }
                }
                UiEvent::Mics(list) => self.pet_ui.mics = list,
                UiEvent::Voices(list) => self.settings.voices = list,
                UiEvent::VoiceLevel(level) => self.pet_ui.voice_level = level,
                UiEvent::VoiceState { listening, status } => {
                    self.pet_ui.listening = listening;
                    if status == "Inactivo" {
                        self.pet_ui.voice_level = 0;
                    }
                    self.pet_ui.voice_status = status;
                }
                UiEvent::Chat { text, user } => self.pet_ui.push_chat(text, user),
                UiEvent::ChatBusy(busy) => self.pet_ui.chat_busy = busy,
                UiEvent::Calendar(cal) => self.pet.calendar = cal,
                UiEvent::CalendarNote { msg, needs_client, done } => {
                    self.settings.calendar_result(msg, needs_client, done);
                }
                UiEvent::Picked(PickTarget::Media, path) => self.lcd.file = path,
                UiEvent::Picked(target, path) => self.pet_file_picked(target, path),
            }
        }
    }

    /* ------------------------------- Marco ------------------------------- */

    fn sidebar(&mut self, ui: &mut Ui) {
        if let Some(at) = self.sidebar_opened {
            let left = SIDEBAR_TIMEOUT.saturating_sub(at.elapsed());
            if left.is_zero() {
                self.sidebar_opened = None;
            } else {
                ui.ctx().request_repaint_after(left);
            }
        }
        let t = ui.ctx().animate_bool(egui::Id::unique("sidebar"), self.sidebar_opened.is_some());
        let frame = Frame::new().fill(alpha(PANEL, 0.86)).inner_margin(Margin::symmetric(12, 14));
        Panel::left("sidebar")
            .exact_size(egui::lerp(SIDEBAR_CLOSED..=SIDEBAR_OPEN, t))
            .resizable(false)
            .show_separator_line(false)
            .frame(frame)
            .show(ui, |ui| {
                let edge = ui.max_rect().expand2(vec2(12.0, 14.0));
                ui.painter().vline(edge.right() - 0.5, edge.y_range(), Stroke::new(1.0, BORDER));
                ui.spacing_mut().item_spacing.y = 6.0;

                let (logo, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
                let mark = egui::Rect::from_center_size(egui::pos2(logo.left() + 22.0, logo.center().y), vec2(34.0, 34.0));
                brand_mark(ui.painter(), mark);
                if t > 0.6 {
                    let at = egui::pos2(mark.right() + 10.0, logo.center().y);
                    brand_text(ui.painter(), at, egui::Align2::LEFT_CENTER, "Light RGB", 15.0);
                }
                ui.add_space(10.0);

                let show_lcd = self.lcd.connected || !self.lcd.checked;
                for (view, icon, label) in [
                    (View::Lcd, Icon::Lcd, "Pantalla CPU"),
                    (View::Rgb, Icon::Rgb, "Iluminación RGB"),
                    (View::Settings, Icon::Gear, "Ajustes"),
                ] {
                    if (view != View::Lcd || show_lcd) && nav_item(ui, icon, label, self.view == view, t).clicked() {
                        self.open_view(view);
                    }
                }

                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    let open = self.sidebar_opened.is_some();
                    let (icon, tip) = if open {
                        (Icon::ChevronLeft, "Contraer menú")
                    } else {
                        (Icon::ChevronRight, "Expandir menú")
                    };
                    ui.horizontal(|ui| {
                        ui.add_space(6.0);
                        if icon_button(ui, icon, tip).clicked() {
                            self.sidebar_opened = (!open).then(Instant::now);
                        }
                    });
                });
            });
    }

    fn topbar(&self, ui: &mut Ui) {
        Panel::top("topbar")
            .exact_size(40.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(alpha(PANEL, 0.5)))
            .show(ui, |ui| {
                let r = ui.max_rect();
                ui.painter().hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, BORDER));
                brand_text(ui.painter(), r.center(), egui::Align2::CENTER_CENTER, "Light RGB", 14.0);
            });
    }

    fn main_view(&mut self, ui: &mut Ui) {
        Panel::right("inspector")
            .exact_size(318.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(alpha(PANEL, 0.86)))
            .show(ui, |ui| {
                let r = ui.max_rect();
                ui.painter().vline(r.left() + 0.5, r.y_range(), Stroke::new(1.0, BORDER));
                Frame::new().inner_margin(Margin { left: 18, right: 18, top: 18, bottom: 6 }).show(ui, |ui| {
                    let w = ui.available_width();
                    if self.view == View::Lcd {
                        if primary_button(ui, w, Some(Icon::Bolt), "Aplicar en pantalla").clicked() {
                            self.apply_lcd();
                        }
                        if self.lcd.live.is_some() && wide_button(ui, "Detener").clicked() {
                            self.backend.stop_lcd();
                        }
                    } else if primary_button(ui, w, Some(Icon::Bolt), "Aplicar RGB").clicked() {
                        self.apply_rgb();
                    }
                });
                ScrollArea::vertical().id_salt("inspector").auto_shrink(false).show(ui, |ui| {
                    Frame::new().inner_margin(Margin { left: 18, right: 18, top: 8, bottom: 18 }).show(ui, |ui| {
                        if self.view == View::Lcd {
                            self.lcd_inspector(ui);
                        } else {
                            self.rgb_inspector(ui);
                        }
                    });
                });
            });

        CentralPanel::default().frame(Frame::new().inner_margin(Margin::symmetric(22, 14))).show(ui, |ui| {
            Panel::bottom("stage-bottom")
                .resizable(false)
                .show_separator_line(false)
                .frame(Frame::new())
                .show(ui, |ui| {
                    self.stage_footer(ui);
                    ui.add_space(6.0);
                    self.devices(ui);
                    ui.add_space(6.0);
                    self.profiles(ui);
                });
            if self.view == View::Lcd {
                self.lcd_stage(ui);
            } else {
                self.rgb_stage(ui);
            }
        });
    }

    fn stage_footer(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.set_min_height(30.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.view == View::Lcd && link(ui, "Enviar patrón de prueba").clicked() {
                    self.backend.test_pattern(self.lcd.width, self.lcd.height);
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let (text, error) = &self.feedback;
                    let color = if *error { DANGER } else { MUTED };
                    ui.add(egui::Label::new(RichText::new(text).size(12.0).color(color)).truncate());
                });
            });
        });
    }

    fn refresh_button(&mut self, ui: &mut Ui, tip: &str) {
        if self.refreshing {
            ui.add_sized([32.0, 32.0], egui::Spinner::new().size(16.0).color(CYAN));
        } else if icon_button(ui, Icon::Refresh, tip).clicked() {
            self.refresh();
        }
    }

    fn devices(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Dispositivos").font(semibold(14.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.refresh_button(ui, "Actualizar dispositivos");
            });
        });
        let mut cards = Vec::new();
        if self.lcd.connected {
            let detail = format!("{}×{} · Conectada", self.lcd.width, self.lcd.height);
            cards.push((None, "Pantalla LCD USB".to_string(), detail, self.view == View::Lcd));
        }
        for d in &self.rgb.devices {
            let active = self.view == View::Rgb && self.rgb.target == d.id;
            cards.push((Some(d.id.clone()), d.name.clone(), format!("{} · {}", d.protocol, d.bus), active));
        }
        if cards.is_empty() {
            note(ui, if self.refreshing { "Buscando dispositivos…" } else { "No se encontró ningún dispositivo." });
            return;
        }
        let gap = 10.0;
        let cols = ((ui.available_width() + gap) / (175.0 + gap)).floor().max(1.0);
        let w = ((ui.available_width() - gap * (cols - 1.0)) / cols).floor();
        ScrollArea::vertical().id_salt("devices").max_height(118.0).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(gap, gap);
            for row in cards.chunks(cols as usize) {
                ui.horizontal(|ui| {
                    for (id, name, detail, active) in row {
                        if two_line_card(ui, vec2(w, 54.0), name, detail, *active).clicked() {
                            match id {
                                None => self.open_view(View::Lcd),
                                Some(id) => {
                                    self.rgb.select(id);
                                    self.open_view(View::Rgb);
                                }
                            }
                        }
                    }
                });
            }
        });
    }

    fn profiles(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Perfiles").font(semibold(14.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if tile_button(ui, vec2(128.0, 32.0), Some(Icon::Plus), "Guardar perfil", self.preset_name.is_some())
                    .on_hover_text("Guardar la configuración actual como perfil")
                    .clicked()
                {
                    self.preset_name = if self.preset_name.is_some() { None } else { Some(String::new()) };
                    if self.preset_name.is_some() {
                        ui.memory_mut(|m| m.request_focus(egui::Id::unique("preset-name")));
                    }
                }
                let mut save = false;
                if let Some(name) = &mut self.preset_name {
                    save = ui.button("Guardar").clicked();
                    let field = egui::TextEdit::singleline(name)
                        .id(egui::Id::unique("preset-name"))
                        .hint_text("Nombre del perfil…")
                        .char_limit(28)
                        .margin(Margin::symmetric(10, 7))
                        .desired_width(170.0);
                    let field = ui.add(field);
                    name_field(ui, &field, "Nombre del perfil");
                    save |= field.lost_focus() && ui.input(|i| i.key_pressed(KeyCode::Enter));
                }
                if save {
                    self.save_preset();
                }
            });
        });
        if self.presets.is_empty() {
            note(ui, "Aún no tienes perfiles guardados. Usa «Guardar perfil» para guardar tu pantalla y RGB actuales.");
            return;
        }
        ScrollArea::vertical().id_salt("profiles").max_height(74.0).auto_shrink([false, true]).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for p in self.presets.clone() {
                    let (apply, delete) = profile_chip(ui, &p.name, self.active_preset.as_ref() == Some(&p.id));
                    if delete {
                        self.backend.delete_preset(p);
                    } else if apply {
                        self.backend.apply_preset(p);
                    }
                }
            });
        });
    }

    fn save_preset(&mut self) {
        let name = self.preset_name.clone().unwrap_or_default().trim().to_string();
        if name.is_empty() {
            return self.say("Escribe un nombre para el perfil.");
        }
        self.preset_name = None;
        self.backend.save_preset(name);
    }
}

fn nav_item(ui: &mut Ui, icon: Icon, label: &str, active: bool, open: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
    let p = ui.painter();
    let hot = resp.hovered() || resp.has_focus();
    if active {
        p.rect_filled(rect, RADIUS, alpha(SURFACE, 0.6));
        gradient_rect(p, rect, RADIUS as f32, |t| alpha(brand(t), 0.17));
        p.rect_stroke(rect, RADIUS, Stroke::new(1.0, mix(BORDER, CYAN, 0.4)), egui::StrokeKind::Inside);
        let bar = egui::Rect::from_min_size(rect.min + vec2(0.0, 9.0), vec2(2.5, rect.height() - 18.0));
        p.rect_filled(bar, 1, CYAN);
    } else if hot {
        p.rect_filled(rect, RADIUS, SURFACE);
    }
    let color = if active || hot { TEXT } else { MUTED };
    let icon_rect = egui::Rect::from_center_size(egui::pos2(rect.left() + 22.0, rect.center().y), vec2(18.0, 18.0));
    paint_icon(p, icon_rect, icon, color);
    if open > 0.5 {
        let g = elided(p, label, semibold(13.5), color, rect.right() - icon_rect.right() - 18.0);
        p.galley(egui::pos2(icon_rect.right() + 12.0, rect.center().y - g.size().y / 2.0), g, color);
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::accesskit::Role::Button, true, active, label));
    if open < 0.5 { resp.on_hover_text(label) } else { resp }
}

/// Devuelve `(aplicar, eliminar)`.
fn profile_chip(ui: &mut Ui, name: &str, active: bool) -> (bool, bool) {
    let text = elided(ui.painter(), name, semibold(12.0), TEXT, 180.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(text.size().x + 44.0, 32.0), Sense::click());
    tile_background(ui.painter(), rect, &resp, active);
    ui.painter().galley(egui::pos2(rect.left() + 12.0, rect.center().y - text.size().y / 2.0), text, TEXT);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::accesskit::Role::Button, true, active, name));

    let x = egui::Rect::from_center_size(egui::pos2(rect.right() - 16.0, rect.center().y), vec2(24.0, 24.0));
    let del = ui.interact(x, resp.id.with("x"), Sense::click()).on_hover_text("Eliminar perfil");
    let tip = format!("Eliminar perfil {name}");
    del.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, &tip));
    let color = if del.hovered() || del.has_focus() { DANGER } else { MUTED };
    paint_icon(ui.painter(), x.shrink(6.0), Icon::Close, color);
    (resp.clicked(), del.clicked())
}

fn background(ui: &Ui) {
    let r = ui.max_rect();
    let p = ui.painter();
    p.rect_filled(r, 0, BG);
    let at = |x, y| r.min + vec2(r.width() * x, r.height() * y);
    radial_glow(p, at(0.18, 0.0), vec2(620.0, 420.0), alpha(CYAN, 0.055));
    radial_glow(p, at(0.72, 0.08), vec2(680.0, 460.0), alpha(VIOLET, 0.075));
    radial_glow(p, at(0.5, 1.05), vec2(720.0, 420.0), alpha(MAGENTA, 0.045));
}

impl eframe::App for App {
    /// También se ejecuta con la ventana escondida en la bandeja.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_events();
        self.images.poll(ctx);
        self.poll_key_binding(ctx);
        self.flush_pet_layout(ctx);

        if ctx.input(|i| i.viewport().close_requested()) {
            // La X esconde la ventana; para cerrar de verdad está «Salir» en la bandeja.
            if let Some(hwnd) = self.hwnd {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.save_pet_if_dirty();
                system::hide_window(hwnd);
            }
        }
        // Lo escrito en Ajustes se guarda al salir del campo o de la ventana.
        let typing = ctx.egui_wants_keyboard_input() && ctx.input(|i| i.focused);
        if self.pet_dirty && !typing && !ctx.input(|i| i.pointer.any_down()) {
            self.save_pet(None);
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        // eframe enseña la ventana tras el primer dibujo: si se pidió arrancar en la bandeja
        // nace fuera de la pantalla y aquí se esconde y se coloca en su sitio.
        self.frames = self.frames.saturating_add(1);
        if self.start_hidden {
            if self.frames >= 2 {
                self.start_hidden = false;
                if let Some(hwnd) = self.hwnd {
                    system::hide_window(hwnd);
                    system::center_window(hwnd);
                }
                return;
            }
            ui.ctx().request_repaint();
        }

        background(ui);
        self.sidebar(ui);
        self.topbar(ui);
        if self.view == View::Settings {
            self.settings_view(ui);
        } else {
            self.main_view(ui);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_pet_if_dirty();
        self.backend.stop_current();
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        BG.to_normalized_gamma_f32()
    }
}

fn native_handle(cc: &eframe::CreationContext<'_>) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match cc.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

pub fn run() -> Result<(), String> {
    if !system::acquire_or_focus() {
        return Ok(());
    }
    let minimized = std::env::args().any(|a| a == "--minimized");
    open_window(load_profile(), minimized, true, eframe::NativeOptions::default())
}

/// Con `live` en falso (pruebas) la ventana funciona sin tocar hardware, disco ni red.
fn open_window(
    profile: SavedProfile,
    minimized: bool,
    live: bool,
    mut options: eframe::NativeOptions,
) -> Result<(), String> {
    let (rgba, width, height) = tray::app_icon();
    options.viewport = egui::ViewportBuilder::default()
        .with_title(system::WINDOW_TITLE)
        .with_inner_size([1180.0, 740.0])
        .with_min_inner_size([960.0, 640.0])
        .with_icon(egui::IconData { rgba, width, height });
    options.centered = !minimized;
    if minimized {
        options.viewport = options.viewport.with_position([-30000.0, -30000.0]).with_active(false);
    }

    eframe::run_native(
        system::WINDOW_TITLE,
        options,
        Box::new(move |cc| {
            let (tx, rx) = channel();
            let backend = Backend::new(EventSink::new(tx, cc.egui_ctx.clone()), profile.clone(), live);
            let mut app = App::new(&cc.egui_ctx, backend.clone(), rx, profile);
            app.refreshing = live;
            app.hwnd = native_handle(cc);
            match app.hwnd.map(|h| tray::install(&cc.egui_ctx, backend.clone(), h)) {
                Some(Ok(())) => app.start_hidden = minimized,
                other => {
                    // Sin icono en la bandeja la X debe cerrar, o no habría forma de volver.
                    app.hwnd = None;
                    if let Some(Err(e)) = other {
                        app.push_log(format!("No se pudo crear el icono de la bandeja: {e}"), true);
                    }
                }
            }
            if live {
                backend.start();
            }
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| e.to_string())
}
