//! Mascotas: selector, chat, acciones, voz y editor.

use super::images::{Images, Key};
use super::theme::*;
use super::widgets::*;
use super::{App, View, svg};
use crate::backend::PickTarget;
use crate::config::{PetAction, PetLayout, PetProfile, default_cat_profile};
use crate::pet::PetEmotion;
use crate::system;
use crate::voice::{hotkey_name, is_vk_down};
use eframe::egui::{
    self, Align, Align2, Button, FontId, Frame, Key as KeyCode, Label, Layout, Margin, Painter, Rect, RichText, ScrollArea,
    Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, accesskit::Role, pos2, vec2,
};
use std::collections::HashMap;
use std::time::Duration;

pub(super) const IMAGE_EXT: &[&str] = &["gif", "png", "jpg", "jpeg", "webp"];
const MAX_CHAT: usize = 200;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Binding {
    Off,
    /// Espera a que se suelte la tecla con la que se pulsó el botón.
    Release,
    Listening,
}

#[derive(Default)]
struct NewPet {
    name: String,
    personality: String,
    avatar: Option<String>,
    sprite: Option<String>,
}

#[derive(Default)]
struct ActionEdit {
    /// `None` si es una acción nueva.
    id: Option<String>,
    name: String,
    emotion: String,
    sprite: Option<String>,
    app_only: bool,
    app_match: String,
}

pub struct PetUi {
    pub mics: Vec<String>,
    pub voice_level: u32,
    pub voice_status: String,
    pub listening: bool,
    pub chat_busy: bool,
    chat: Vec<(String, bool)>,
    input: String,
    new_pet: Option<NewPet>,
    edit: Option<ActionEdit>,
    /// El editor se acaba de abrir y hay que llevarlo a la vista.
    show_edit: bool,
    deleting: bool,
    binding: Binding,
}

impl PetUi {
    pub fn new() -> Self {
        Self {
            mics: Vec::new(),
            voice_level: 0,
            voice_status: "Inactivo".into(),
            listening: false,
            chat_busy: false,
            chat: vec![("Miau… pregúntame algo o abre un juego para verme reaccionar.".into(), false)],
            input: String::new(),
            new_pet: None,
            edit: None,
            show_edit: false,
            deleting: false,
            binding: Binding::Off,
        }
    }

    #[cfg(test)]
    pub fn set_edit_name(&mut self, name: &str) {
        self.edit.as_mut().expect("editor abierto").name = name.into();
    }

    pub fn chat(&self) -> &[(String, bool)] {
        &self.chat
    }

    pub fn set_chat(&mut self, chat: Vec<(String, bool)>) {
        self.chat = chat;
    }

    pub fn push_chat(&mut self, text: String, user: bool) {
        if self.chat.len() >= MAX_CHAT {
            self.chat.remove(0);
        }
        self.chat.push((text, user));
    }
}

fn base_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

pub(super) fn new_id(prefix: &str) -> String {
    let millis = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    format!("{prefix}_{millis}")
}

fn is_cat(pet: &PetProfile) -> bool {
    pet.builtin_kind == "cat" || pet.id == "cat"
}

fn has_text(path: &Option<String>) -> Option<&String> {
    path.as_ref().filter(|p| !p.trim().is_empty())
}

/// Miniatura cuadrada; con `key` vacía o sin cargar queda el hueco.
fn paint_thumb(p: &Painter, images: &mut Images, rect: Rect, key: Option<Key>) {
    p.rect_filled(rect, 5, WELL);
    if let Some(tex) = key.and_then(|k| images.thumb(p.ctx(), k)) {
        image_clipped(p, tex, rect, rect, 5.0);
    }
    p.rect_stroke(rect, 5, Stroke::new(1.0, BORDER_STRONG), StrokeKind::Inside);
}

fn action_key(cat: bool, sprite: &Option<String>, emotion: &str) -> Option<Key> {
    match has_text(sprite) {
        Some(path) => Some(Key::Thumb(path.clone())),
        None => cat.then(|| Key::Cat(PetEmotion::from_str_loose(emotion).key_name())),
    }
}

fn paint_avatar(p: &Painter, images: &mut Images, rect: Rect, pet: &PetProfile) {
    let photo = has_text(&pet.avatar).or(pet.custom_sprites.get("sleep").filter(|s| !s.is_empty()));
    if photo.is_some() {
        paint_thumb(p, images, rect, photo.map(|s| Key::Thumb(s.clone())));
        return;
    }
    p.rect(rect, 5, WELL, Stroke::new(1.0, BORDER_STRONG), StrokeKind::Inside);
    if is_cat(pet) {
        paint_icon(p, rect.shrink(rect.width() * 0.2), Icon::Cat, TEXT);
    } else {
        let initial = pet.name.trim().chars().next().unwrap_or('?').to_uppercase().to_string();
        p.text(rect.center(), Align2::CENTER_CENTER, initial, semibold(12.0), TEXT);
    }
}

pub(super) fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0, mix(BORDER, CYAN, 0.3)))
        .corner_radius(RADIUS)
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            // Los campos deben distinguirse del fondo de la tarjeta.
            ui.visuals_mut().text_edit_bg_color = Some(WELL);
            ui.visuals_mut().widgets.inactive.weak_bg_fill = SURFACE_HOVER;
            add(ui);
        });
}

impl App {
    fn active_index(&self) -> usize {
        self.pet.pets.iter().position(|p| p.id == self.pet.pet_id).unwrap_or(0)
    }

    pub(super) fn active_pet(&self) -> &PetProfile {
        &self.pet.pets[self.active_index()]
    }

    pub(super) fn active_pet_mut(&mut self) -> &mut PetProfile {
        if self.pet.pets.is_empty() {
            self.pet.pets.push(default_cat_profile());
        }
        let i = self.active_index();
        &mut self.pet.pets[i]
    }

    pub(super) fn pet_file_picked(&mut self, target: PickTarget, path: String) {
        match target {
            PickTarget::Media | PickTarget::KeyboardScreen => {}
            PickTarget::ActionSprite => {
                if let Some(e) = &mut self.pet_ui.edit {
                    e.sprite = Some(path);
                }
            }
            PickTarget::ActionExe => {
                if let Some(e) = &mut self.pet_ui.edit {
                    e.app_match = base_name(&path).into();
                }
            }
            PickTarget::NewPetAvatar => {
                if let Some(n) = &mut self.pet_ui.new_pet {
                    n.avatar = Some(path);
                }
            }
            PickTarget::NewPetSprite => {
                if let Some(n) = &mut self.pet_ui.new_pet {
                    n.sprite = Some(path);
                }
            }
            PickTarget::PetAvatar => {
                self.active_pet_mut().avatar = Some(path);
                self.save_pet(Some("Foto de perfil actualizada.".into()));
            }
        }
    }

    pub(super) fn pet_panel(&mut self, ui: &mut Ui) {
        // El estado cambia solo (juegos, ánimo): se consulta de vez en cuando.
        ui.ctx().request_repaint_after(Duration::from_secs(1));
        let state = self.backend.pet.snapshot();
        let status = if self.pet_ui.listening {
            "Grabando…".into()
        } else if self.pet_ui.chat_busy {
            "Pensando…".into()
        } else if let Some(game) = &state.detected_game {
            format!("{} ({game})", state.label)
        } else {
            state.label
        };
        label_value(ui, "Mascota activa", &status);
        self.pet_selector(ui);
        self.new_pet_box(ui);
        let toggled = ui.horizontal(|ui| {
            let on = switch(ui, &mut self.pet.no_ai, "Desactivar la IA").changed();
            ui.label("Sin IA: solo expresiones");
            on
        });
        if toggled.inner {
            self.save_pet(None);
            if self.pet.no_ai {
                self.backend.cancel_record();
            }
            self.backend.set_voice_hotkey(self.pet.voice_wake && !self.pet.no_ai);
        }
        if self.pet.no_ai {
            note(ui, "Reacciona a los programas que abres y cambia de cara cada 20 a 60 segundos; jugando, con expresiones más largas y seguidas. Sin chat, voz, frases ni recordatorios.");
        } else {
            self.chat(ui);
        }

        ui.add_space(6.0);
        self.actions(ui);
        self.action_editor(ui);

        ui.add_space(6.0);
        self.pet_dirty |= ui.checkbox(&mut self.pet.detect_games, "Detectar programas y juegos abiertos").changed();
        self.pet_dirty |= ui.checkbox(&mut self.pet.detect_music, "Bailar con la música").changed();
        if self.pet.detect_music && let Some(t) = self.backend.music.track() {
            let by = if t.artist.is_empty() { String::new() } else { format!(" · {}", t.artist) };
            note(ui, &format!("Sonando: {}{by}{}", t.title, if t.japanese { " (japonesa)" } else { "" }));
        }
        self.pet_dirty |= ui.checkbox(&mut self.pet.random_moods, "Cambios de ánimo aleatorios").changed();
        if !self.pet.no_ai {
            self.voice_controls(ui);
            self.pet_dirty |= ui.checkbox(&mut self.pet.voice_speak, "Hablar en voz alta").changed();
        }

        self.light_controls(ui);

        ui.horizontal(|ui| {
            let w = ui.available_width() - 40.0;
            if ui.add_sized([w, 32.0], Button::new("Foto de perfil")).clicked() {
                self.backend.pick_file(PickTarget::PetAvatar, "Foto de perfil (Imagen / GIF)", IMAGE_EXT);
            }
            if icon_button(ui, Icon::Close, "Quitar foto de perfil").clicked() {
                self.active_pet_mut().avatar = None;
                self.save_pet(Some("Foto de perfil restablecida.".into()));
            }
        });
        note(ui, "Usa Editar arriba para mover y escalar la mascota en la pantalla.");
        if !self.pet.no_ai && link(ui, "Configurar proveedor de IA en Ajustes").clicked() {
            self.open_view(View::Settings);
        }
    }

    /// Interruptor para que las luces sigan a la mascota y lista de aparatos que puede tocar.
    fn light_controls(&mut self, ui: &mut Ui) {
        ui.add_space(4.0);
        let label = "La mascota controla las luces";
        self.pet_dirty |= ui
            .horizontal(|ui| {
                let on = switch(ui, &mut self.pet.rgb_control, "Luces de la mascota").changed();
                ui.label(label);
                on
            })
            .inner;
        if !self.pet.rgb_control {
            return ui.add_space(4.0);
        }
        note(ui, "Cada expresión pone su color y su efecto. En reposo vuelve tu iluminación. Desmarca lo que no deba tocar.");
        for d in &self.rgb.devices {
            let excluded = self.pet.rgb_excluded.contains(&d.id);
            let ram = d.id.starts_with("fury:");
            let ready = ram || self.rgb.states.contains_key(&d.id);
            let (icon, name) = super::rgb::kind(&d.id);
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
            let p = ui.painter();
            let color = tile_background(p, rect, &resp, !excluded);
            let at = Rect::from_center_size(pos2(rect.left() + 22.0, rect.center().y), Vec2::splat(20.0));
            svg::paint(p, at, icon, if excluded { MUTED } else { CYAN });
            let detail = if ready { d.name.as_str() } else { "Elige antes su efecto en RGB" };
            for (text, font, color, y) in [
                (name, semibold(12.5), color, rect.top() + 6.0),
                (detail, FontId::proportional(11.0), MUTED, rect.top() + 23.0),
            ] {
                let g = elided(p, text, font, color, rect.width() - 84.0);
                p.galley(pos2(rect.left() + 42.0, y), g, color);
            }
            let mark = Rect::from_center_size(pos2(rect.right() - 20.0, rect.center().y), Vec2::splat(16.0));
            p.rect_stroke(mark, 4, Stroke::new(1.0, if excluded { BORDER_STRONG } else { CYAN }), StrokeKind::Inside);
            if !excluded {
                let c = mark.center();
                p.line(vec![c + vec2(-4.0, 0.0), c + vec2(-1.0, 3.0), c + vec2(4.0, -3.5)], Stroke::new(1.6, CYAN));
            }
            resp.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, !excluded, name));
            if resp.clicked() {
                if excluded {
                    self.pet.rgb_excluded.retain(|id| *id != d.id);
                } else {
                    self.pet.rgb_excluded.push(d.id.clone());
                }
                self.pet_dirty = true;
            }
        }
        ui.add_space(4.0);
    }

    fn pet_selector(&mut self, ui: &mut Ui) {
        let mut chosen = None;
        ui.horizontal(|ui| {
            let w = ui.available_width() - 88.0;
            let (rect, resp) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click());
            let pet = self.active_pet().clone();
            tile_background(ui.painter(), rect, &resp, false);
            let avatar = Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), Vec2::splat(24.0));
            paint_avatar(ui.painter(), &mut self.images, avatar, &pet);
            let g = elided(ui.painter(), &pet.name, semibold(13.0), TEXT, w - 68.0);
            ui.painter().galley(pos2(avatar.right() + 9.0, rect.center().y - g.size().y / 2.0), g, TEXT);
            let c = pos2(rect.right() - 16.0, rect.center().y);
            let chevron = vec![c + vec2(-4.0, -2.0), c + vec2(0.0, 2.0), c + vec2(4.0, -2.0)];
            ui.painter().line(chevron, Stroke::new(1.4, MUTED));
            resp.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, &pet.name));

            egui::Popup::menu(&resp).width(w).show(|ui| {
                for p in &self.pet.pets {
                    let (r, item) = ui.allocate_exact_size(vec2(w - 12.0, 34.0), Sense::click());
                    if item.hovered() || item.has_focus() || p.id == pet.id {
                        ui.painter().rect_filled(r, 6, SURFACE_HOVER);
                    }
                    let a = Rect::from_center_size(pos2(r.left() + 18.0, r.center().y), Vec2::splat(24.0));
                    paint_avatar(ui.painter(), &mut self.images, a, p);
                    let at = pos2(a.right() + 9.0, r.center().y);
                    ui.painter().text(at, Align2::LEFT_CENTER, &p.name, semibold(13.0), TEXT);
                    item.widget_info(|| WidgetInfo::selected(Role::MenuItem, true, p.id == pet.id, &p.name));
                    if item.clicked() {
                        chosen = Some(p.id.clone());
                    }
                }
            });

            if icon_button_tinted(ui, Icon::Plus, "Crear nueva mascota", 36.0, None).clicked() {
                self.pet_ui.new_pet = if self.pet_ui.new_pet.is_some() { None } else { Some(NewPet::default()) };
            }
            ui.add_enabled_ui(pet.id != "cat", |ui| {
                if icon_button_tinted(ui, Icon::Close, "Eliminar mascota actual", 36.0, None).clicked() {
                    self.pet.pets.retain(|p| p.id != pet.id);
                    self.pet.pet_id = "cat".into();
                    self.pet_ui.edit = None;
                    self.save_pet(Some(format!("Mascota \"{}\" eliminada.", pet.name)));
                }
            });
        });
        if let Some(id) = chosen.filter(|id| *id != self.pet.pet_id) {
            self.pet.pet_id = id;
            self.pet_ui.edit = None;
            let msg = format!("Mascota activa: {}.", self.active_pet().name);
            self.save_pet(Some(msg));
        }
    }

    fn new_pet_box(&mut self, ui: &mut Ui) {
        let Some(mut new) = self.pet_ui.new_pet.take() else {
            return;
        };
        let mut create = false;
        card(ui, |ui| {
            field_label(ui, "Nueva mascota");
            ui.horizontal(|ui| {
                let (rect, resp) = ui.allocate_exact_size(Vec2::splat(72.0), Sense::click());
                tile_background(ui.painter(), rect, &resp, false);
                match &new.avatar {
                    Some(path) => {
                        paint_thumb(ui.painter(), &mut self.images, rect.shrink(4.0), Some(Key::Thumb(path.clone())));
                    }
                    None => paint_icon(ui.painter(), Rect::from_center_size(rect.center(), Vec2::splat(20.0)), Icon::Plus, MUTED),
                }
                resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Elegir foto de perfil"));
                if resp.on_hover_text("Elegir foto de perfil").clicked() {
                    self.backend.pick_file(PickTarget::NewPetAvatar, "Foto de perfil (Imagen / GIF)", IMAGE_EXT);
                }
                ui.vertical(|ui| {
                    let w = ui.available_width();
                    text_field(ui, &mut new.name, "Nombre (ej. Kirby)", w);
                    text_field(ui, &mut new.personality, "Personalidad (ej. curioso)", w);
                });
            });
            let sprite = new.sprite.as_deref().map_or("Sprite de descanso (GIF/PNG)", base_name).to_string();
            if ui.add_sized([ui.available_width(), 32.0], Button::new(sprite).truncate()).clicked() {
                self.backend.pick_file(PickTarget::NewPetSprite, "Sprites (GIF / Imagen)", IMAGE_EXT);
            }
            note(ui, "La foto y el sprite son opcionales.");
            let w = ui.available_width();
            create = primary_button(ui, w, None, "Crear").clicked();
        });
        if create && new.name.trim().is_empty() {
            self.say("Escribe un nombre para la nueva mascota.");
            create = false;
        }
        if !create {
            self.pet_ui.new_pet = Some(new);
            return;
        }
        let name = new.name.trim().to_string();
        let personality = match new.personality.trim() {
            "" => format!("{name}, una mascota digital amigable y expresiva"),
            p => p.to_string(),
        };
        let id = new_id("pet");
        self.pet.pets.push(PetProfile {
            id: id.clone(),
            name: name.clone(),
            personality,
            builtin_kind: "custom".into(),
            avatar: new.avatar,
            actions: Vec::new(),
            custom_sprites: new.sprite.map(|s| ("sleep".to_string(), s)).into_iter().collect::<HashMap<_, _>>(),
            app_rules: Vec::new(),
            layout: PetLayout::default(),
        });
        self.pet.pet_id = id;
        self.pet_ui.edit = None;
        self.save_pet(Some(format!("Mascota \"{name}\" creada y seleccionada.")));
    }

    fn chat(&mut self, ui: &mut Ui) {
        Frame::new().fill(WELL).stroke(Stroke::new(1.0, BORDER)).corner_radius(RADIUS).inner_margin(Margin::same(8)).show(
            ui,
            |ui| {
                let area = ScrollArea::vertical().id_salt("chat").max_height(150.0).stick_to_bottom(true);
                area.auto_shrink([false, true]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    let max = ui.available_width() * 0.86;
                    for (text, user) in &self.pet_ui.chat {
                        let (align, color) = if *user { (Align::Max, CYAN) } else { (Align::Min, VIOLET) };
                        ui.with_layout(Layout::top_down(align), |ui| {
                            let bubble = Frame::new().fill(mix(WELL, color, 0.16)).corner_radius(6);
                            bubble.inner_margin(Margin::symmetric(8, 5)).show(ui, |ui| {
                                ui.set_max_width(max - 16.0);
                                ui.add(Label::new(RichText::new(text).size(12.5)).wrap());
                            });
                        });
                    }
                });
            },
        );
        let mut send = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let hint = format!("Pregúntale a {}…", self.active_pet().name);
            let w = ui.available_width() - 32.0 - 68.0 - 12.0;
            let field = text_field(ui, &mut self.pet_ui.input, &hint, w);
            if field.lost_focus() && ui.input(|i| i.key_pressed(KeyCode::Enter)) {
                send = true;
                field.request_focus();
            }
            let tint = self.pet_ui.listening.then_some(MAGENTA);
            let tip = if self.pet_ui.listening { "Terminar y enviar" } else { "Hablar" };
            if icon_button_tinted(ui, Icon::Mic, tip, 32.0, tint).clicked() {
                self.save_pet_if_dirty();
                self.backend.toggle_record();
            }
            ui.add_enabled_ui(!self.pet_ui.chat_busy, |ui| {
                send |= ui.add_sized([68.0, 32.0], Button::new("Enviar")).clicked();
            });
        });
        let msg = self.pet_ui.input.trim().to_string();
        if send && !msg.is_empty() && !self.pet_ui.chat_busy {
            self.pet_ui.input.clear();
            self.save_pet_if_dirty();
            self.backend.ask(msg);
        }
    }

    fn actions(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            field_label(ui, "Acciones y expresiones");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let tint = self.pet_ui.deleting.then_some(DANGER);
                let tip = if self.pet_ui.deleting { "Terminar de eliminar" } else { "Eliminar acciones" };
                if icon_button_tinted(ui, Icon::Minus, tip, 28.0, tint).clicked() {
                    self.pet_ui.deleting = !self.pet_ui.deleting;
                    self.pet_ui.edit = None;
                }
                if icon_button_tinted(ui, Icon::Plus, "Añadir nueva acción", 28.0, None).clicked() {
                    self.pet_ui.deleting = false;
                    let closing = self.pet_ui.edit.as_ref().is_some_and(|e| e.id.is_none());
                    let new = ActionEdit { emotion: "happy".into(), ..Default::default() };
                    self.pet_ui.edit = (!closing).then_some(new);
                    self.pet_ui.show_edit = !closing;
                }
            });
        });
        if self.pet_ui.deleting {
            note(ui, "Pulsa una acción para eliminarla.");
        }

        let cat = is_cat(self.active_pet());
        let actions = self.active_pet().actions.clone();
        let (apps, general): (Vec<_>, Vec<_>) = actions.into_iter().partition(|a| a.app_only);
        self.action_grid(ui, &general, cat);
        // Cada programa con su repertorio, plegado para que la lista no se haga eterna.
        let mut names: Vec<String> = Vec::new();
        for a in &apps {
            let name = a.app_match.trim().to_lowercase();
            if !names.contains(&name) {
                names.push(name);
            }
        }
        for name in names {
            let group: Vec<_> = apps.iter().filter(|a| a.app_match.trim().to_lowercase() == name).cloned().collect();
            let on = group.iter().filter(|a| a.is_on()).count();
            let title = RichText::new(format!("{} ({on} de {})", title_case(&name), group.len())).font(semibold(12.5));
            egui::CollapsingHeader::new(title).id_salt(&name).show_unindented(ui, |ui| self.action_grid(ui, &group, cat));
        }
    }

    fn action_grid(&mut self, ui: &mut Ui, actions: &[PetAction], cat: bool) {
        let w = half_width(ui);
        for row in actions.chunks(2) {
            ui.horizontal(|ui| {
                for act in row {
                    self.action_button(ui, act, w, cat);
                }
            });
        }
    }

    fn action_button(&mut self, ui: &mut Ui, act: &PetAction, w: f32, cat: bool) {
        let ready = cat || has_text(&act.sprite_path).is_some();
        let deleting = self.pet_ui.deleting;
        let (rect, resp) = ui.allocate_exact_size(vec2(w, 50.0), Sense::click());
        tile_background(ui.painter(), rect, &resp, false);
        if deleting {
            ui.painter().rect_stroke(rect, RADIUS, Stroke::new(1.0, alpha(DANGER, 0.6)), StrokeKind::Inside);
        }
        let thumb = Rect::from_center_size(pos2(rect.left() + 23.0, rect.center().y), Vec2::splat(32.0));
        paint_thumb(ui.painter(), &mut self.images, thumb, action_key(cat, &act.sprite_path, &act.emotion));
        let color = if ready && act.is_on() { TEXT } else { MUTED };
        if !act.is_on() {
            ui.painter().rect_filled(thumb, 5, alpha(WELL, 0.65));
        }
        let g = elided(ui.painter(), &act.name, FontId::proportional(12.0), color, rect.right() - thumb.right() - 14.0);
        let rest = act.emotion == "sleep";
        let y = if rest { rect.center().y - g.size().y / 2.0 } else { rect.top() + 7.0 };
        ui.painter().galley(pos2(thumb.right() + 7.0, y), g, color);
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &act.name));

        let mut on = act.enabled;
        let at = pos2(thumb.right() + 21.0, rect.bottom() - 14.0);
        if !rest && mini_switch(ui, resp.id.with("activa"), &mut on, &format!("Activar {}", act.name), at) {
            if let Some(a) = self.active_pet_mut().actions.iter_mut().find(|a| a.id == act.id) {
                a.enabled = on;
            }
            self.pet_dirty = true;
        }
        let side = Rect::from_center_size(pos2(rect.right() - 16.0, rect.bottom() - 14.0), Vec2::splat(24.0));
        let extra = ui.interact(side, resp.id.with("lado"), Sense::click());
        let tip = if deleting { "Eliminar acción" } else { "Editar acción" };
        extra.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{tip} {}", act.name)));
        let hot = extra.hovered() || extra.has_focus();
        let (icon, color) = match (deleting, hot) {
            (true, _) => (Icon::Close, DANGER),
            (_, true) => (Icon::Pencil, CYAN),
            _ => (Icon::Pencil, MUTED),
        };
        paint_icon(ui.painter(), side.shrink(7.0), icon, color);
        let extra = extra.on_hover_text(tip);

        let hint = if !ready {
            format!("{} (sin imagen o GIF asignado)", act.name)
        } else if act.app_only && !act.app_match.is_empty() {
            format!("{} ({})", act.name, act.app_match)
        } else {
            act.name.clone()
        };
        let clicked = resp.on_hover_text(hint).clicked();

        if deleting {
            if clicked || extra.clicked() {
                self.active_pet_mut().actions.retain(|a| a.id != act.id);
                self.save_pet(Some(format!("Acción \"{}\" eliminada.", act.name)));
            }
        } else if extra.clicked() {
            self.pet_ui.show_edit = true;
            self.pet_ui.edit = Some(ActionEdit {
                id: Some(act.id.clone()),
                name: act.name.clone(),
                emotion: act.emotion.clone(),
                sprite: act.sprite_path.clone(),
                app_only: act.app_only,
                app_match: act.app_match.clone(),
            });
        } else if clicked && ready {
            let emotion = PetEmotion::from_str_loose(&act.emotion);
            let sprite = has_text(&act.sprite_path).cloned();
            self.backend.pet.trigger_emotion_with_sprite(emotion, sprite, Duration::from_secs(6));
        } else if clicked {
            self.say(format!("Asigna una imagen o GIF a \"{}\" desde el ícono del lápiz.", act.name));
        }
    }

    fn action_editor(&mut self, ui: &mut Ui) {
        let Some(mut e) = self.pet_ui.edit.take() else {
            return;
        };
        let cat = is_cat(self.active_pet());
        let (mut save, mut cancel) = (false, false);
        card(ui, |ui| {
            field_label(ui, if e.id.is_some() { "Editar acción" } else { "Nueva acción" });
            let w = ui.available_width();
            text_field(ui, &mut e.name, "Nombre (ej. Bailar, Spotify)", w);
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::hover());
                paint_thumb(ui.painter(), &mut self.images, rect, action_key(cat, &e.sprite, &e.emotion));
                let w = ui.available_width() - 40.0;
                if ui.add_sized([w, 32.0], Button::new("Elegir imagen / GIF")).clicked() {
                    self.backend.pick_file(PickTarget::ActionSprite, "Imagen o GIF", IMAGE_EXT);
                }
                if icon_button(ui, Icon::Close, "Quitar imagen / GIF").clicked() {
                    e.sprite = None;
                }
            });
            note(ui, &match (&e.sprite, cat) {
                (Some(path), _) => format!("Sprite: {}", base_name(path)),
                (None, true) => "Usando animación del gatito.".into(),
                (None, false) => "Asigna una imagen o GIF para activar esta acción.".into(),
            });
            ui.checkbox(&mut e.app_only, "Activar solo con una aplicación");
            if e.app_only {
                ui.horizontal(|ui| {
                    let w = ui.available_width() - 96.0;
                    text_field(ui, &mut e.app_match, "Ej. Spotify.exe", w);
                    if ui.add_sized([88.0, 32.0], Button::new("Elegir .exe")).clicked() {
                        self.backend.pick_file(PickTarget::ActionExe, "Ejecutable de Windows (.exe)", &["exe"]);
                    }
                });
            }
            ui.horizontal(|ui| {
                let w = half_width(ui);
                cancel = ui.add_sized([w, 38.0], Button::new("Cancelar")).clicked();
                save = primary_button(ui, w, None, "Guardar").clicked();
            });
        });
        if std::mem::take(&mut self.pet_ui.show_edit) {
            let bottom = ui.min_rect().bottom();
            let rect = Rect::from_min_max(pos2(ui.min_rect().left(), bottom - 40.0), pos2(ui.min_rect().right(), bottom));
            ui.scroll_to_rect(rect, Some(Align::Max));
        }
        if cancel {
            return;
        }
        if save {
            let missing = if e.name.trim().is_empty() {
                Some("Escribe un nombre para la acción.")
            } else if e.app_only && e.app_match.trim().is_empty() {
                Some("Indica el nombre o .exe de la aplicación.")
            } else {
                None
            };
            match missing {
                Some(msg) => self.say(msg),
                None => return self.save_action(e),
            }
        }
        self.pet_ui.edit = Some(e);
    }

    fn save_action(&mut self, e: ActionEdit) {
        let name = e.name.trim().to_string();
        let app_match = if e.app_only { e.app_match.trim().to_string() } else { String::new() };
        let pet = self.active_pet_mut();
        match e.id {
            None => pet.actions.push(PetAction {
                id: new_id("act"),
                name: name.clone(),
                emotion: "happy".into(),
                sprite_path: e.sprite,
                app_only: e.app_only,
                app_match,
                enabled: true,
            }),
            Some(id) => {
                if let Some(a) = pet.actions.iter_mut().find(|a| a.id == id) {
                    a.name = name.clone();
                    a.sprite_path = e.sprite.clone();
                    a.app_only = e.app_only;
                    a.app_match = app_match;
                    if !e.app_only && !a.emotion.is_empty() {
                        // La imagen de una expresión se usa también cuando la mascota la pone sola.
                        match e.sprite {
                            Some(s) => pet.custom_sprites.insert(a.emotion.clone(), s),
                            None => pet.custom_sprites.remove(&a.emotion),
                        };
                    }
                }
            }
        }
        self.save_pet(Some(format!("Acción \"{name}\" guardada.")));
    }

    /* --------------------------------- Voz -------------------------------- */

    fn voice_controls(&mut self, ui: &mut Ui) {
        if ui.checkbox(&mut self.pet.voice_wake, "Atajo de teclado para hablar").changed() {
            self.save_pet(None);
            self.backend.set_voice_hotkey(self.pet.voice_wake);
        }
        ui.horizontal(|ui| {
            let label = match self.pet_ui.binding {
                Binding::Off => format!("Tecla: {}", key_label(&self.pet.ptt_key)),
                _ => "Pulsa una tecla… (Esc cancela)".into(),
            };
            let w = if self.pet_ui.listening { half_width(ui) } else { ui.available_width() };
            if ui.add_sized([w, 32.0], Button::new(label).truncate()).clicked() {
                self.pet_ui.binding = Binding::Release;
            }
            if self.pet_ui.listening && ui.add_sized([w, 32.0], Button::new("Cancelar")).clicked() {
                self.backend.cancel_record();
            }
        });
        ui.horizontal(|ui| {
            const DEFAULT: &str = "Micrófono predeterminado";
            let current = if self.pet.mic_device.is_empty() { DEFAULT } else { &self.pet.mic_device }.to_string();
            let before = self.pet.mic_device.clone();
            combo(ui, "Micrófono", ui.available_width() - 40.0, &current, |ui| {
                ui.selectable_value(&mut self.pet.mic_device, String::new(), DEFAULT);
                for m in &self.pet_ui.mics {
                    ui.selectable_value(&mut self.pet.mic_device, m.clone(), m);
                }
            });
            if icon_button(ui, Icon::Refresh, "Actualizar micrófonos").clicked() {
                self.backend.refresh_mics();
            }
            if before != self.pet.mic_device {
                self.save_pet(None);
                if self.pet.voice_wake {
                    self.backend.restart_voice_hotkey();
                }
            }
        });
        ui.horizontal(|ui| {
            ui.set_min_height(18.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.set_max_height(18.0);
                note(ui, &self.pet_ui.voice_status);
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 5.0), Sense::hover());
                ui.painter().rect_filled(rect, 2, BORDER_STRONG);
                let level = self.pet_ui.voice_level.min(100) as f32 / 100.0;
                let level = ui.ctx().animate_value_with_time(egui::Id::unique("mic-nivel"), level, 0.09);
                if level > 0.01 {
                    let fill = Rect::from_min_size(rect.min, vec2(rect.width() * level, rect.height()));
                    gradient_rect(ui.painter(), fill, 2.5, |t| brand(t * level));
                }
            });
        });
    }

    /// Mientras se asigna la tecla se mira el teclado directamente, porque algunas teclas no
    /// llegan a la ventana como texto.
    pub(super) fn poll_key_binding(&mut self, ctx: &egui::Context) {
        if self.pet_ui.binding == Binding::Off {
            return;
        }
        if !self.pet_visible() || !ctx.input(|i| i.focused) {
            self.pet_ui.binding = Binding::Off;
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(20));
        let key = system::pressed_key();
        match (self.pet_ui.binding, key) {
            (Binding::Release, None) => self.pet_ui.binding = Binding::Listening,
            (Binding::Listening, Some(vk)) => {
                self.pet_ui.binding = Binding::Off;
                if vk == 0x1B {
                    return;
                }
                self.pet.ptt_key = hotkey_name(vk, is_vk_down(0x11), is_vk_down(0x12), is_vk_down(0x10));
                self.save_pet(None);
                if self.pet.voice_wake {
                    self.backend.restart_voice_hotkey();
                }
            }
            _ => {}
        }
    }
}

/// «arc raiders» → «Arc Raiders»
fn title_case(name: &str) -> String {
    let word = |w: &str| w.chars().take(1).flat_map(char::to_uppercase).chain(w.chars().skip(1)).collect::<String>();
    name.split_whitespace().map(word).collect::<Vec<_>>().join(" ")
}

/// Nombre legible de la tecla guardada.
fn key_label(spec: &str) -> String {
    if spec.is_empty() {
        return "F8".into();
    }
    let parts = spec.split('+').map(|p| match p {
        "VK:0XC1" | "INTLRO" => "K56",
        "VK:0XE2" | "INTLBACKSLASH" => "OEM102",
        p => p,
    });
    parts.collect::<Vec<_>>().join("+")
}
