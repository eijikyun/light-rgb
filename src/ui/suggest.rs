//! Sugerir un componente que falta: prepara un aviso en el repositorio con los datos del aparato elegido.
//! Lo publica el usuario desde su navegador, después de leerlo.

use super::App;
use super::theme::*;
use super::widgets::*;
use crate::hid::UsbDevice;
use eframe::egui::{self, Color32, Frame, Id, Margin, Modal, RichText, ScrollArea, Ui, vec2};

const NEW_ISSUE: &str = "https://github.com/eijikyun/light-rgb/issues/new";
/// Con direcciones más largas, Windows no abre el navegador.
const MAX_URL: usize = 1900;

#[derive(Default)]
pub struct Suggestion {
    pub name: String,
    pub details: String,
    pub list: Vec<UsbDevice>,
    pub chosen: Option<usize>,
}

impl Suggestion {
    fn url(&self) -> String {
        let device = self.chosen.and_then(|i| self.list.get(i));
        let name = match (self.name.trim(), device) {
            ("", Some(d)) => d.name.as_str(),
            (name, _) => name,
        };
        let mut lines = vec![format!("**Componente:** {name}")];
        if !self.details.trim().is_empty() {
            lines.push(format!("**Qué pasa:** {}", self.details.trim()));
        }
        if let Some(d) = device {
            lines.push(format!("**USB:** `{}` {}", d.ids, d.name));
            lines.extend(d.parts.iter().map(|p| format!("- {p}")));
        }
        lines.push(format!("Light RGB {}", env!("CARGO_PKG_VERSION")));
        loop {
            let title = crate::system::urlencoded(&format!("Añadir: {name}"));
            let url = format!("{NEW_ISSUE}?title={title}&body={}", crate::system::urlencoded(&lines.join("\n")));
            if url.len() <= MAX_URL || lines.len() <= 2 {
                return url;
            }
            // Lo último antes de la versión es lo que menos importa.
            lines.remove(lines.len() - 2);
        }
    }
}

impl App {
    pub(super) fn open_suggestion(&mut self) {
        self.suggestion = Some(Suggestion::default());
        self.backend.list_usb();
    }

    pub(super) fn suggestion_dialog(&mut self, ui: &mut Ui) {
        let Some(s) = &mut self.suggestion else { return };
        let (mut close, mut open) = (false, None);
        let frame = Frame::new().fill(PANEL).stroke(egui::Stroke::new(1.0, BORDER_STRONG)).corner_radius(12.0).inner_margin(Margin::same(20));
        let shown = Modal::new(Id::unique("sugerir")).frame(frame).backdrop_color(Color32::from_black_alpha(150)).show(ui.ctx(), |ui| {
            ui.set_width(440.0);
            ui.label(RichText::new("Sugerir un componente").font(semibold(16.0)));
            note(ui, "Para pedir un teclado, unos ventiladores o cualquier aparato que falte o que no se vea bien.");
            ui.add_space(6.0);
            let w = ui.available_width();
            field_label(ui, "Marca y modelo");
            text_field(ui, &mut s.name, "Por ejemplo: AULA F87 Pro", w);
            ui.add_space(4.0);
            field_label(ui, "Qué le pasa (opcional)");
            text_field(ui, &mut s.details, "No aparece, le faltan teclas, los colores no son…", w);
            ui.add_space(4.0);
            field_label(ui, "¿Cuál es de estos aparatos USB?");
            ScrollArea::vertical().id_salt("usb").max_height(170.0).auto_shrink([false, true]).show(ui, |ui| {
                ui.selectable_value(&mut s.chosen, None, "Ninguno, o no lo sé");
                for (i, d) in s.list.iter().enumerate() {
                    ui.selectable_value(&mut s.chosen, Some(i), format!("{}  ·  {}", d.name, d.ids));
                }
            });
            ui.add_space(4.0);
            note(ui, "Se abrirá GitHub en tu navegador con el aviso escrito, y solo con los datos del aparato que elijas. Es público y no se publica hasta que tú lo confirmes allí con tu cuenta.");
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let half = half_width(ui);
                close = tile_button(ui, vec2(half, 36.0), None, "Cancelar", false).clicked();
                ui.add_enabled_ui(s.chosen.is_some() || !s.name.trim().is_empty(), |ui| {
                    if tile_button(ui, vec2(half, 36.0), None, "Seguir en GitHub", true).clicked() {
                        open = Some(s.url());
                    }
                });
            });
        });
        if let Some(url) = open {
            self.backend.browse(url);
            close = true;
        }
        if close || shown.should_close() {
            self.suggestion = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_aviso_lleva_solo_el_aparato_elegido_y_cabe() {
        let device = |name: &str, parts| UsbDevice { name: name.into(), ids: "1234:abcd".into(), parts: vec!["interfaz 1, uso ff13:0001, ratón y ñ".into(); parts] };
        let mut s = Suggestion { list: vec![device("Uno", 2), device("Dos", 60)], ..Default::default() };
        s.name = "F87 & Pro".into();
        assert!(s.url().starts_with("https://github.com/eijikyun/light-rgb/issues/new?title=A%C3%B1adir%3A%20F87%20%26%20Pro&body="));
        assert!(!s.url().contains("1234"));
        s.chosen = Some(1);
        let url = s.url();
        assert!(url.len() <= MAX_URL && url.contains("1234%3Aabcd") && url.contains("Light%20RGB") && !url.contains("Uno"));
    }
}
