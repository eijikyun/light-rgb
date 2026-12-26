//! Imagen o GIF para la pantalla del teclado.

use super::App;
use super::images::{Key, Picture};
use super::lcd::{file_picker, fit_tiles, placed_image};
use super::pet::{IMAGE_EXT, card};
use super::theme::*;
use super::widgets::*;
use crate::backend::PickTarget;
use crate::protocol::FitMode;
use crate::rgb::keyboard::{self, Smoothness};
use eframe::egui::{Align2, Color32, CursorIcon, FontId, Painter, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, vec2};

pub struct KeyboardPicture {
    pub file: String,
    pub fit: FitMode,
    pub smooth: Smoothness,
    /// Parte enviada, de 0 a 1, mientras se envía.
    pub sent: Option<f32>,
}

impl Default for KeyboardPicture {
    fn default() -> Self {
        Self { file: String::new(), fit: FitMode::Cover, smooth: Smoothness::default(), sent: None }
    }
}

/// Del tamaño de la pantalla, para no cargar más de lo que enseña.
fn small(file: &str) -> Key {
    Key::Small(file.into(), keyboard::model().screen.as_ref().map_or(0, |s| s.size.0.max(s.size.1)))
}

impl App {
    /// Controles de la pantalla del teclado. Lo elegido se ve en el dibujo.
    pub(super) fn keyboard_screen(&mut self, ui: &mut Ui) {
        let Some(shape) = &keyboard::model().screen else { return };
        if wide_button(ui, "Volver al teclado").clicked() {
            self.rgb.closeup = false;
        }
        ui.add_space(6.0);
        field_label(ui, "Pantalla del teclado");
        card(ui, |ui| {
            note(ui, &format!("{} × {} puntos", shape.size.0, shape.size.1));
            if !shape.sends {
                note(ui, "Todavía no se sabe cómo enviar imágenes a la pantalla de este modelo. Si lo tienes, cuéntanoslo con «Sugerir un componente».");
                return;
            }
            if file_picker(ui, &self.rgb.picture.file) {
                self.backend.pick_file(PickTarget::KeyboardScreen, "Imagen o GIF", IMAGE_EXT);
            }
            let KeyboardPicture { file, fit, smooth, sent } = &mut self.rgb.picture;
            if file.is_empty() {
                note(ui, "Elige una imagen o un GIF. Se guarda en el teclado y sigue ahí con el programa cerrado.");
                return;
            }
            fit_tiles(ui, fit);
            if file.to_lowercase().ends_with(".gif") {
                ui.add_space(4.0);
                field_label(ui, "Movimiento del GIF");
                ui.horizontal(|ui| {
                    let w = ((ui.available_width() - 2.0 * ui.spacing().item_spacing.x) / 3.0).floor();
                    for (value, label) in [(Smoothness::Fast, "Rápido"), (Smoothness::Medium, "Medio"), (Smoothness::Full, "Fluido")] {
                        if tile_button(ui, vec2(w, 32.0), None, label, *smooth == value).clicked() {
                            *smooth = value;
                        }
                    }
                });
                note(ui, match smooth {
                    Smoothness::Fast => "Hasta 10 imágenes por segundo. Tarda alrededor de 1 minuto.",
                    Smoothness::Medium => "Hasta 15 imágenes por segundo. Tarda unos 2 minutos.",
                    Smoothness::Full => "Todas las que caben. Tarda unos 3 minutos.",
                });
            }
            ui.add_space(4.0);
            let ready = matches!(self.images.get(ui.ctx(), &small(file), 1.0), Picture::Ready(..));
            let label = sent.map_or("Enviar a la pantalla".into(), |part| format!("Enviando… {:.0} %", part * 100.0));
            let (file, fit, smooth, idle) = (file.clone(), *fit, *smooth, sent.is_none());
            ui.add_enabled_ui(idle && ready, |ui| {
                if tile_button(ui, vec2(ui.available_width(), 34.0), None, &label, false).clicked() {
                    self.rgb.picture.sent = Some(0.0);
                    self.backend.send_keyboard_picture(file, fit, smooth);
                }
            });
            note(ui, "Sustituye la imagen que tenga el teclado. No lo desconectes mientras se envía.");
        });
    }

    /// Pinta la pantalla en su sitio del dibujo y, al pulsarla, se acerca a ella.
    pub(super) fn paint_keyboard_screen(&mut self, ui: &Ui, p: &Painter, rect: Rect) {
        let k = rect.width() / keyboard::model().screen.as_ref().map_or(1.0, |s| s.place[2] as f32);
        let resp = ui.interact(rect.intersect(p.clip_rect()), ui.scope_id().with("pantalla-teclado"), Sense::click());
        name_field(ui, &resp, "Pantalla en el teclado");
        if resp.clicked() {
            self.rgb.open_screen();
        }
        let edge = if self.rgb.closeup || resp.hovered() { CYAN } else { BORDER_STRONG };
        p.rect(rect, 3.0 * k, Color32::BLACK, Stroke::new(1.0, edge), StrokeKind::Outside);
        let KeyboardPicture { file, fit, .. } = &self.rgb.picture;
        let text = |text: &str| p.text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional((6.0 * k).min(13.0)), MUTED);
        if file.is_empty() {
            text("Pantalla");
        } else {
            match self.images.get(ui.ctx(), &small(file), 1.0) {
                Picture::Ready(tex, img) => image_clipped(p, tex, placed_image(rect, img, *fit, 1.0, Vec2::ZERO), rect, 3.0 * k),
                Picture::Failed => { text("No se pudo abrir"); }
                Picture::Loading => { text("Cargando…"); }
            }
        }
        resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Cambiar la imagen de la pantalla");
    }
}
