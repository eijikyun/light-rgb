//! Ventana de Light RGB, dibujada con egui.

mod canvas;
mod images;
mod keyscreen;
mod suggest;
mod lcd;
mod pet;
mod rgb;
mod svg;
mod settings;
mod theme;
mod tray;
mod widgets;

#[cfg(test)]
pub(crate) mod tests;

use crate::backend::{Backend, EventSink, PickTarget, UiEvent};
use crate::calendar;
use crate::config::{PetConfig, SavedLcd, SavedProfile, UiPrefs, UserPreset, load_profile};
use crate::system;
use eframe::UserEvent;
use eframe::egui::{self, Align, CentralPanel, Frame, Key as KeyCode, Layout, Margin, Panel, RichText, ScrollArea, Sense, Stroke, Ui, vec2};
use images::{Images, PetPreview};
use std::cell::RefCell;
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use theme::*;
use widgets::*;
use winit::application::ApplicationHandler;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::platform::run_on_demand::EventLoopExtRunOnDemand;
use winit::window::WindowId;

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

#[derive(Serialize, Deserialize)]
struct LogLine {
    time: String,
    msg: String,
    error: bool,
}

/// Lo que una copia del programa le pasa a la siguiente y no está en el perfil guardado.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Session {
    log: VecDeque<LogLine>,
    chat: Vec<(String, bool)>,
    history: Vec<(String, String)>,
    notified: HashSet<String>,
    placement: Option<[f32; 4]>,
    /// Lo elegido para la pantalla, aunque no se haya aplicado.
    lcd: Option<SavedLcd>,
}

pub struct App {
    backend: Arc<Backend>,
    events: Receiver<UiEvent>,
    images: Images,
    pet_preview: PetPreview,
    /// Lo que solo se pide al abrir la ventana ya está cargado.
    loaded: bool,
    /// Sitio y tamaño que tenía la ventana al cerrarla.
    placement: Option<egui::Rect>,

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
    suggestion: Option<suggest::Suggestion>,

    lcd: lcd::LcdState,
    rgb: rgb::RgbState,
    pet: PetConfig,
    pet_ui: pet::PetUi,
    /// Hay cambios de la mascota o de Ajustes sin guardar.
    pet_dirty: bool,
    settings: settings::SettingsUi,
}

impl App {
    fn new(backend: Arc<Backend>, events: Receiver<UiEvent>, profile: SavedProfile) -> Self {
        let mut app = Self {
            images: Images::idle(),
            pet_preview: PetPreview::idle(),
            loaded: false,
            placement: None,
            view: View::Lcd,
            last_main: View::Lcd,
            sidebar_opened: None,
            feedback: ("Listo.".into(), false),
            log: VecDeque::new(),
            refreshing: false,
            autostart: false,
            presets: profile.presets,
            active_preset: profile.active_preset_id,
            preset_name: None,
            suggestion: None,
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
        app.rgb.customs = profile.rgb_effects;
        app.rgb.fans = profile.ui.fans;
        app.rgb.detect = profile.rgb_detect;
        app.rgb.white = profile.rgb_white;
        app.rgb.strips = profile.keyboard_strips;
        if let Some((file, fit)) = profile.keyboard_picture {
            (app.rgb.picture.file, app.rgb.picture.fit) = (file, fit);
        }
        app.rgb.strip_color = profile.keyboard_strip_color.filter(|c| *c < crate::rgb::keyboard::STRIP_COLORS.len());
        if let Some(lcd) = &profile.lcd {
            app.lcd.load_saved(lcd);
        }
        app
    }

    /// Prepara lo que necesita la ventana: letras, imágenes y vista previa.
    fn enter_window(&mut self, ctx: &egui::Context) {
        theme::install(ctx);
        self.images = Images::new(ctx);
        self.pet_preview = PetPreview::new(ctx, self.backend.pet.clone());
        self.backend.events.set_window(Some(ctx.clone()));
        if !self.loaded {
            self.loaded = true;
            self.refreshing = true;
            self.backend.load_window_data();
        }
    }

    /// Suelta todo lo anterior. Los ajustes, el chat y el registro se conservan.
    fn leave_window(&mut self) {
        self.end_white();
        self.save_pet_if_dirty();
        self.backend.events.set_window(None);
        self.images = Images::idle();
        self.pet_preview = PetPreview::idle();
        self.rgb.free_textures();
    }

    fn session(&self) -> Session {
        Session {
            log: self.log.iter().map(|l| LogLine { time: l.time.clone(), msg: l.msg.clone(), error: l.error }).collect(),
            chat: self.pet_ui.chat().to_vec(),
            history: self.backend.pet.get_history(),
            notified: self.backend.notified.lock().unwrap().clone(),
            placement: self.placement.map(|r| [r.min.x, r.min.y, r.max.x, r.max.y]),
            lcd: self.lcd.to_saved().ok(),
        }
    }

    fn restore(&mut self, s: Session) {
        self.log = s.log;
        if !s.chat.is_empty() {
            self.pet_ui.set_chat(s.chat);
        }
        for turn in s.history.chunks_exact(2) {
            self.backend.pet.push_history(&turn[0].1, &turn[1].1);
        }
        *self.backend.notified.lock().unwrap() = s.notified;
        self.placement = s.placement.map(|[x0, y0, x1, y1]| egui::Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1)));
        if let Some(lcd) = &s.lcd {
            self.lcd.load_saved(lcd);
        }
    }

    /// Los controladores gráficos no devuelven toda la memoria al cerrar la ventana (unos 100 MB).
    /// Una copia nueva del programa, que nunca ha abierto ventana, ocupa el sitio de esta.
    fn hand_over(&mut self) {
        let Ok(state) = serde_json::to_string(&self.session()) else { return };
        tray::set_visible(false);
        if let Err(e) = self.backend.finish_with(|| system::relaunch(&state)) {
            tray::set_visible(true);
            self.push_log(format!("No se pudo liberar la memoria de la ventana: {e}"), true);
        }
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
            fans: self.rgb.fans,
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
        if view != View::Rgb {
            self.end_white();
        }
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
                        self.rgb.close_editor();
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
                UiEvent::Picked(PickTarget::KeyboardScreen, path) => self.rgb.picture.file = path,
                UiEvent::KeyboardScreen(sent) => self.rgb.picture.sent = sent,
                UiEvent::Usb(list) => {
                    if let Some(s) = &mut self.suggestion {
                        s.list = list;
                    }
                }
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
                ui.add_space(6.0);
                if link(ui, "Sugerir un componente").clicked() {
                    self.open_suggestion();
                }
            });
        });
        let mut cards = Vec::new();
        if self.lcd.connected {
            let detail = format!("{}×{} · Conectada", self.lcd.width, self.lcd.height);
            cards.push((None, svg::SCREEN, "Pantalla LCD USB".to_string(), detail, self.view == View::Lcd));
        }
        for d in &self.rgb.devices {
            let active = self.view == View::Rgb && self.rgb.target == d.id;
            let icon = match rgb::kind(&d.id).0 {
                svg::FAN => svg::BOARD,
                icon => icon,
            };
            cards.push((Some(d.id.clone()), icon, d.name.clone(), format!("{} · {}", d.protocol, d.bus), active));
        }
        if !self.rgb.devices.is_empty() {
            let active = self.view == View::Rgb && self.rgb.target == rgb::ALL;
            cards.push((Some(rgb::ALL.into()), svg::GLOBAL, "Global".into(), "Todo el RGB a la vez".into(), active));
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
                    for (id, icon, name, detail, active) in row {
                        if two_line_card(ui, vec2(w, 54.0), icon, name, detail, *active).clicked() {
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
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_events();
        self.images.poll(ctx);
        self.poll_key_binding(ctx);
        self.flush_pet_layout(ctx);

        self.placement = ctx.input(|i| {
            let v = i.viewport();
            let normal = v.maximized != Some(true) && v.minimized != Some(true);
            let now = v.outer_rect.zip(v.inner_rect).map(|(o, i)| egui::Rect::from_min_size(o.min, i.size()));
            now.filter(|_| normal).or(self.placement)
        });
        // Lo escrito en Ajustes se guarda al salir del campo o de la ventana.
        let typing = ctx.egui_wants_keyboard_input() && ctx.input(|i| i.focused);
        if self.pet_dirty && !typing && !ctx.input(|i| i.pointer.any_down()) {
            self.save_pet(None);
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        background(ui);
        self.sidebar(ui);
        self.topbar(ui);
        if self.view == View::Settings {
            self.settings_view(ui);
        } else {
            self.main_view(ui);
        }
        self.suggestion_dialog(ui);
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        BG.to_normalized_gamma_f32()
    }
}

/// Cuándo volver a dibujar una animación. En otro programa va más despacio, y tapada se para: Windows no avisa de
/// que una ventana está tapada, así que se mira.
pub(super) fn animate(ctx: &egui::Context, every: Duration) {
    ctx.request_repaint_after(pace(ctx, every));
}

fn pace(ctx: &egui::Context, every: Duration) -> Duration {
    if ctx.input(|i| i.focused) {
        every
    } else if system::covered(tray::window()) {
        every.max(Duration::from_secs(1))
    } else {
        every.max(Duration::from_millis(100))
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
    let event_loop = EventLoop::with_user_event().build().map_err(|e| e.to_string())?;
    let mut session = Session::default();
    if std::env::args().any(|a| a == "--relay") {
        session = serde_json::from_reader(std::io::stdin()).unwrap_or_default();
    }
    run_app(load_profile(), session, minimized, true, event_loop)
}

/// La aplicación mientras no hay ventana: atiende los avisos y espera, sin gastar procesador.
struct InTray<'a> {
    app: &'a mut App,
    /// Cuándo soltar la memoria que dejó la ventana.
    release_at: Option<Instant>,
}

/// Margen por si la ventana se vuelve a abrir enseguida.
const RELEASE_AFTER: Duration = Duration::from_secs(10);
const RETRY_RELEASE: Duration = Duration::from_secs(300);

impl ApplicationHandler<UserEvent> for InTray<'_> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.attend(event_loop);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        event_loop.set_control_flow(self.release_at.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn new_events(&mut self, _: &ActiveEventLoop, _: StartCause) {
        if self.release_at.is_some_and(|t| Instant::now() >= t) && !tray::open_requested() {
            let quiet = self.app.backend.idle() && !self.app.pet_ui.chat_busy && !self.app.pet_ui.voice_status.ends_with('…');
            // Mientras se actualiza el programa, su archivo no está: se espera sin cortar nada.
            let ready = quiet && std::env::current_exe().is_ok_and(|exe| exe.exists());
            if ready {
                self.app.hand_over();
            }
            // Si se llega aquí tras intentarlo, ha fallado. Intentarlo corta la pantalla un momento, así que con calma.
            self.release_at = Some(Instant::now() + if ready { RETRY_RELEASE } else { RELEASE_AFTER });
        }
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}

    /// Llega con cada aviso (`EventSink::wake`).
    fn user_event(&mut self, event_loop: &ActiveEventLoop, _: UserEvent) {
        self.attend(event_loop);
    }
}

impl InTray<'_> {
    fn attend(&mut self, event_loop: &ActiveEventLoop) {
        self.app.handle_events();
        if tray::open_requested() {
            event_loop.exit();
        }
    }
}

type Home = Rc<RefCell<Option<App>>>;

/// La aplicación dentro de la ventana. Al cerrarse, vuelve a la bandeja con sus datos.
struct InWindow {
    app: Option<App>,
    home: Home,
}

impl eframe::App for InWindow {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if let Some(app) = &mut self.app {
            app.logic(ctx, frame);
        }
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        if let Some(app) = &mut self.app {
            app.ui(ui, frame);
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        BG.to_normalized_gamma_f32()
    }
}

impl Drop for InWindow {
    fn drop(&mut self) {
        tray::set_window(None);
        if let Some(mut app) = self.app.take() {
            app.leave_window();
            *self.home.borrow_mut() = Some(app);
        }
    }
}

/// Con `live` en falso (pruebas) la ventana funciona sin tocar hardware, disco ni red.
///
/// La ventana y el motor gráfico solo existen mientras se ven: al cerrarla se destruyen y queda el
/// icono de la bandeja con el trabajo en segundo plano.
fn run_app(
    profile: SavedProfile,
    session: Session,
    minimized: bool,
    live: bool,
    mut event_loop: EventLoop<UserEvent>,
) -> Result<(), String> {
    let (tx, rx) = channel();
    let events = EventSink::new(tx, Some(event_loop.create_proxy()));
    let backend = Backend::new(events.clone(), profile.clone(), live);
    let mut app = App::new(backend.clone(), rx, profile);
    app.restore(session);
    let in_tray = match tray::install(backend.clone()) {
        Ok(()) => true,
        Err(e) => {
            // Sin icono en la bandeja la X debe cerrar, o no habría forma de volver.
            app.push_log(format!("No se pudo crear el icono de la bandeja: {e}"), true);
            false
        }
    };
    if live {
        backend.start();
        system::on_second_launch(move || tray::request_open(&events));
    }

    let home: Home = Rc::new(RefCell::new(Some(app)));
    let mut open = !minimized || !in_tray;
    let mut opened = false;
    loop {
        if open {
            opened = true;
            show_window(&home, &mut event_loop)?;
            if !in_tray {
                backend.quit();
                return Ok(());
            }
        }
        tray::clear_request();
        let mut parked = home.borrow_mut();
        let app = parked.as_mut().ok_or("La ventana se cerró de forma inesperada")?;
        let release_at = (opened && live).then(|| Instant::now() + RELEASE_AFTER);
        event_loop.run_app_on_demand(&mut InTray { app, release_at }).map_err(|e| e.to_string())?;
        open = true;
    }
}

/// Abre la ventana y vuelve cuando se cierra.
fn show_window(home: &Home, event_loop: &mut EventLoop<UserEvent>) -> Result<(), String> {
    let placement = home.borrow().as_ref().and_then(|a| a.placement);
    let (rgba, width, height) = tray::app_icon();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(system::WINDOW_TITLE)
        .with_inner_size(placement.map_or(vec2(1180.0, 740.0), |r| r.size()))
        .with_min_inner_size([960.0, 640.0])
        .with_icon(egui::IconData { rgba, width, height });
    if let Some(r) = placement {
        viewport = viewport.with_position(r.min);
    }
    let options = eframe::NativeOptions {
        viewport,
        centered: placement.is_none(),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    let home = home.clone();
    let mut window = eframe::create_native(
        system::WINDOW_TITLE,
        options,
        Box::new(move |cc| {
            let mut app = home.borrow_mut().take().ok_or("la ventana ya está abierta")?;
            app.enter_window(&cc.egui_ctx);
            tray::set_window(native_handle(cc));
            Ok(Box::new(InWindow { app: Some(app), home }))
        }),
        event_loop,
    );
    event_loop.run_app_on_demand(&mut window).map_err(|e| e.to_string())
}
