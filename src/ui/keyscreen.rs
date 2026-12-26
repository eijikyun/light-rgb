//! Imagen o GIF para la pantalla del teclado.

use super::App;
use super::images::{Key, Picture};
use super::lcd::{file_picker, fit_tiles, placed_image};
use super::pet::{IMAGE_EXT, card};
use super::theme::*;
use super::widgets::*;
use crate::backend::PickTarget;
use crate::protocol::FitMode;
use crate::rgb::keyboard;
use eframe::egui::{Align2, Color32, FontId, Sense, Stroke, StrokeKind, Ui, Vec2, vec2};

pub struct KeyboardPicture {
    pub file: String,
    pub fit: FitMode,
    /// Parte enviada, de 0 a 1, mientras se envía.
    pub sent: Option<f32>,
}

impl Default for KeyboardPicture {
    fn default() -> Self {
        Self { file: String::new(), fit: FitMode::Cover, sent: None }
    }
}

impl App {
    pub(super) fn keyboard_screen(&mut self, ui: &mut Ui) {
        ui.add_space(8.0);
        field_label(ui, "Pantalla del teclado");
        card(ui, |ui| {
            if file_picker(ui, &self.rgb.picture.file) {
                self.backend.pick_file(PickTarget::KeyboardScreen, "Imagen o GIF", IMAGE_EXT);
            }
            let Some(shape) = &keyboard::model().screen else { return };
            let KeyboardPicture { file, fit, sent } = &mut self.rgb.picture;
            if file.is_empty() {
                note(ui, "Elige una imagen o un GIF. Se guarda en el teclado y sigue ahí con el programa cerrado.");
                return;
            }
            fit_tiles(ui, fit);
            ui.add_space(4.0);
            let size = vec2(shape.size.0 as f32, shape.size.1 as f32) * (180.0 / shape.size.1 as f32);
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), size.y), Sense::hover());
            let screen = Align2::CENTER_CENTER.anchor_size(row.center(), size);
            let p = ui.painter();
            p.rect(screen, 6, Color32::BLACK, Stroke::new(1.0, BORDER), StrokeKind::Outside);
            let ctx = ui.ctx().clone();
            let mut ready = false;
            match self.images.get(&ctx, &Key::Media(file.clone()), 1.0) {
                Picture::Ready(tex, img) => {
                    ready = true;
                    image_clipped(p, tex, placed_image(screen, img, *fit, 1.0, Vec2::ZERO), screen, 6.0);
                }
                other => {
                    let text = if matches!(other, Picture::Failed) { "No se pudo abrir" } else { "Cargando…" };
                    p.text(screen.center(), Align2::CENTER_CENTER, text, FontId::proportional(11.5), MUTED);
                }
            }
            ui.add_space(4.0);
            let label = sent.map_or("Enviar a la pantalla".into(), |part| format!("Enviando… {:.0} %", part * 100.0));
            let (file, fit, idle) = (file.clone(), *fit, sent.is_none());
            ui.add_enabled_ui(idle && ready, |ui| {
                if tile_button(ui, vec2(ui.available_width(), 34.0), None, &label, false).clicked() {
                    self.rgb.picture.sent = Some(0.0);
                    self.backend.send_keyboard_picture(file, fit);
                }
            });
            note(ui, "Sustituye la imagen que tenga el teclado. Un GIF tarda unos 2 segundos por cuadro; no lo desconectes mientras tanto.");
        });
    }
}
