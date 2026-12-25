//! Ajustes: inicio con Windows, IA, voz, calendario, hardware conectado y registro.

use super::App;
use super::theme::*;
use super::widgets::*;
use crate::calendar;
use crate::config::CalendarConfig;
use eframe::egui::{
    self, Align, CentralPanel, Color32, DragValue, FontId, Frame, Layout, Margin, RichText, ScrollArea, Stroke,
    TextEdit, Ui, vec2,
};
use std::time::{Duration, Instant};

/// (clave, nombre, dirección, modelo sugerido)
const PROVIDERS: [(&str, &str, &str, &str); 8] = [
    ("openrouter", "OpenRouter", "https://openrouter.ai/api/v1/chat/completions", "google/gemini-2.0-flash-001"),
    ("nanogpt", "NanoGPT", "https://nano-gpt.com/api/v1/chat/completions", "gpt-4o-mini"),
    ("openai", "OpenAI", "https://api.openai.com/v1/chat/completions", "gpt-4o-mini"),
    (
        "gemini",
        "Google Gemini",
        "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions",
        "gemini-2.0-flash",
    ),
    ("groq", "Groq", "https://api.groq.com/openai/v1/chat/completions", "llama-3.3-70b-versatile"),
    ("deepseek", "DeepSeek", "https://api.deepseek.com/chat/completions", "deepseek-chat"),
    ("xai", "xAI (Grok)", "https://api.x.ai/v1/chat/completions", "grok-2-latest"),
    ("custom", "OpenAI Compatible (URL personalizada)", "", ""),
];
const AUTO_VOICE: &str = "Automática (Español)";

/// Aviso corto junto a un botón que se borra solo.
#[derive(Default)]
struct Flash(Option<Instant>);

impl Flash {
    fn show(&mut self, ui: &mut Ui) {
        const TIME: Duration = Duration::from_millis(2500);
        match self.0 {
            Some(at) if at.elapsed() < TIME => {
                note(ui, "Guardado.");
                ui.ctx().request_repaint_after(TIME - at.elapsed());
            }
            _ => self.0 = None,
        }
    }

    fn now() -> Self {
        Self(Some(Instant::now()))
    }
}

pub struct SettingsUi {
    pub voices: Vec<(String, String)>,
    ai_saved: Flash,
    voice_saved: Flash,
    cal_saved: Flash,
    cal_note: String,
    cal_busy: bool,
    cal_advanced: bool,
}

impl SettingsUi {
    pub fn new(cal: &CalendarConfig) -> Self {
        let connected = !cal.access_token.trim().is_empty() || !cal.refresh_token.trim().is_empty();
        Self {
            voices: Vec::new(),
            ai_saved: Flash::default(),
            voice_saved: Flash::default(),
            cal_saved: Flash::default(),
            cal_note: if connected { "Conectado".into() } else { String::new() },
            cal_busy: false,
            cal_advanced: false,
        }
    }

    pub fn calendar_result(&mut self, msg: String, needs_client: bool, done: bool) {
        self.cal_note = msg;
        self.cal_busy = !done;
        self.cal_advanced |= needs_client;
    }
}

fn card(ui: &mut Ui, title: &str, right: impl FnOnce(&mut Ui), body: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(alpha(PANEL, 0.86))
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(11)
        .inner_margin(Margin::symmetric(18, 16))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(32.0);
                ui.label(RichText::new(title).font(semibold(15.0)));
                ui.with_layout(Layout::right_to_left(Align::Center), right);
            });
            ui.add_space(2.0);
            body(ui);
        });
}

/// Coloca los campos en dos columnas. `true` si alguno cambió.
fn two_columns(ui: &mut Ui, left: impl FnOnce(&mut Ui) -> bool, right: impl FnOnce(&mut Ui) -> bool) -> bool {
    let changed = ui.columns(2, |c| left(&mut c[0]) | right(&mut c[1]));
    ui.add_space(4.0);
    changed
}

/// Campo de texto con etiqueta. `true` si cambió.
fn field(ui: &mut Ui, label: &str, value: &mut String, hint: &str, secret: bool) -> bool {
    let name = field_label(ui, label);
    let w = ui.available_width() - 22.0;
    let edit = TextEdit::singleline(value)
        .hint_text(RichText::new(hint).color(mix(MUTED, SURFACE, 0.35)))
        .password(secret)
        .font(FontId::monospace(12.5))
        .margin(Margin::symmetric(10, 8))
        .desired_width(w);
    ui.add(edit).labelled_by(name.id).changed()
}

impl App {
    pub(super) fn settings_view(&mut self, ui: &mut Ui) {
        CentralPanel::default().frame(Frame::new().inner_margin(Margin { left: 26, right: 12, top: 16, bottom: 0 })).show(
            ui,
            |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Ajustes").font(semibold(18.0)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_space(14.0);
                        let close = tile_button(ui, vec2(96.0, 32.0), Some(Icon::Close), "Cerrar", false);
                        if close.clicked() {
                            self.open_view(self.last_main);
                        }
                    });
                });
                ui.add_space(6.0);
                ScrollArea::vertical().id_salt("ajustes").auto_shrink(false).show(ui, |ui| {
                    ui.set_max_width(ui.available_width() - 14.0);
                    ui.spacing_mut().item_spacing.y = 10.0;
                    self.system_card(ui);
                    self.ai_card(ui);
                    self.voice_card(ui);
                    self.calendar_card(ui);
                    self.hardware_card(ui);
                    self.log_card(ui);
                    ui.add_space(16.0);
                });
            },
        );
    }

    fn system_card(&mut self, ui: &mut Ui) {
        let backend = self.backend.clone();
        let on = &mut self.autostart;
        card(
            ui,
            "Iniciar Light RGB con Windows",
            |ui| {
                if switch(ui, on, "Iniciar Light RGB con Windows").changed() {
                    backend.set_autostart(*on);
                }
            },
            |ui| {
                note(ui, "Arranca automáticamente en segundo plano dentro de la bandeja del sistema.");
            },
        );
    }

    fn ai_card(&mut self, ui: &mut Ui) {
        let mut save = false;
        let mut dirty = false;
        let (pet, ui_state) = (&mut self.pet, &mut self.settings);
        card(ui, "Mascotas · Proveedor de IA", |_| {}, |ui| {
            let provider = PROVIDERS.iter().find(|p| p.0 == pet.provider).unwrap_or(&PROVIDERS[0]);
            dirty |= two_columns(
                ui,
                |ui| {
                    let mut dirty = false;
                    field_label(ui, "Proveedor");
                    combo(ui, "Proveedor", ui.available_width(), provider.1, |ui| {
                        for (key, name, url, model) in PROVIDERS {
                            if ui.selectable_label(key == provider.0, name).clicked() {
                                pet.provider = key.into();
                                if !url.is_empty() {
                                    pet.base_url = url.into();
                                    pet.model = model.into();
                                }
                                dirty = true;
                            }
                        }
                    });
                    dirty
                },
                |ui| field(ui, "API Key", &mut pet.api_key, "sk-…", true),
            );
            dirty |= two_columns(
                ui,
                |ui| field(ui, "Modelo", &mut pet.model, PROVIDERS[0].3, false),
                |ui| {
                    let label = "Forzar proveedor de chat (opcional)";
                    field(ui, label, &mut pet.chat_provider_only, "Ej. google-ai-studio/flex", false)
                },
            );
            if pet.provider == "custom" {
                let label = "URL del endpoint (OpenAI compatible)";
                dirty |= field(ui, label, &mut pet.base_url, "https://…/v1/chat/completions", false);
            }
            ui.horizontal(|ui| {
                save = ui.button("Guardar configuración IA").clicked();
                ui_state.ai_saved.show(ui);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    dirty |= ui.checkbox(&mut pet.web_search, "Buscar en internet").changed();
                });
            });
        });
        self.pet_dirty |= dirty;
        if save {
            self.settings.ai_saved = Flash::now();
            self.save_pet(None);
        }
    }

    fn voice_card(&mut self, ui: &mut Ui) {
        let (mut save, mut test, mut dirty) = (false, false, false);
        let (pet, ui_state) = (&mut self.pet, &mut self.settings);
        card(ui, "Mascotas · Voz", |_| {}, |ui| {
            dirty |= two_columns(
                ui,
                |ui| {
                    let label = "Modelo para transcribir voz (opcional)";
                    field(ui, label, &mut pet.stt_model, "Si está vacío usa el del chat", false)
                },
                |ui| {
                    let label = "Forzar proveedor de voz (opcional)";
                    field(ui, label, &mut pet.stt_provider_only, "Ej. google-ai-studio/flex", false)
                },
            );
            let api = pet.tts_mode == "api";
            dirty |= two_columns(
                ui,
                |ui| {
                    const MODES: [(&str, &str); 2] =
                        [("windows", "Windows (gratis)"), ("api", "API (modelo personalizado)")];
                    let mut dirty = false;
                    field_label(ui, "Voz de respuesta");
                    combo(ui, "Voz de respuesta", ui.available_width(), MODES[api as usize].1, |ui| {
                        for (key, name) in MODES {
                            dirty |= ui.selectable_value(&mut pet.tts_mode, key.into(), name).changed();
                        }
                    });
                    dirty
                },
                |ui| {
                    if api {
                        let hint = "qwen/qwen-audio-3.1-tts-flash";
                        return field(ui, "Modelo de voz (API)", &mut pet.tts_model, hint, false);
                    }
                    let mut dirty = false;
                    field_label(ui, "Voz de Windows");
                    let current = if pet.tts_voice.is_empty() { AUTO_VOICE } else { &pet.tts_voice }.to_string();
                    combo(ui, "Voz de Windows", ui.available_width(), &current, |ui| {
                        dirty |= ui.selectable_value(&mut pet.tts_voice, String::new(), AUTO_VOICE).changed();
                        for (name, lang) in &ui_state.voices {
                            let label = format!("{name} ({lang})");
                            dirty |= ui.selectable_value(&mut pet.tts_voice, name.clone(), label).changed();
                        }
                    });
                    dirty
                },
            );
            if api {
                dirty |= field(ui, "Voz (API)", &mut pet.tts_api_voice, "longanhuan_v3.1", false);
            } else {
                dirty |= two_columns(
                    ui,
                    |ui| slider(ui, "Velocidad", &mut pet.tts_rate, 0.6..=1.6, 0.05, |v| format!("{v:.2}×")).0,
                    |ui| slider(ui, "Tono", &mut pet.tts_pitch, 0.5..=1.8, 0.05, |v| format!("{v:.2}")).0,
                );
            }
            ui.horizontal(|ui| {
                test = ui.button("Probar voz").clicked();
                save = ui.button("Guardar voz").clicked();
                ui_state.voice_saved.show(ui);
            });
        });
        self.pet_dirty |= dirty;
        if save {
            self.settings.voice_saved = Flash::now();
        }
        if save || test {
            self.save_pet(None);
        }
        if test {
            let text = format!("Hola, soy {}. Así suena mi voz.", self.active_pet().name);
            self.backend.speak(text, true);
        }
    }

    fn calendar_card(&mut self, ui: &mut Ui) {
        let (mut save, mut connect, mut dirty) = (false, false, false);
        let cal = &mut self.pet.calendar;
        let ui_state = &mut self.settings;
        let mut enabled = cal.enabled;
        card(
            ui,
            "Mascotas · Google Calendar",
            |ui| {
                switch(ui, &mut enabled, "Usar Google Calendar");
            },
            |ui| {
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(!ui_state.cal_busy, |ui| {
                        connect = primary_button(ui, 190.0, None, "Conectar con Google").clicked();
                    });
                    note(ui, &ui_state.cal_note);
                });
                // Con un cliente ya configurado no hace falta enseñar los datos técnicos.
                let has_client = !cal.client_id.trim().is_empty() || !calendar::default_client_id().is_empty();
                if has_client && !ui_state.cal_advanced {
                    return;
                }
                ui.add_space(4.0);
                let arrow = if ui_state.cal_advanced { "Ocultar configuración avanzada" } else { "Configuración avanzada" };
                if link(ui, arrow).clicked() {
                    ui_state.cal_advanced = !ui_state.cal_advanced;
                }
                if !ui_state.cal_advanced {
                    return;
                }
                dirty |= two_columns(
                    ui,
                    |ui| field(ui, "ID de calendario", &mut cal.calendar_id, "primary", false),
                    |ui| {
                        let name = field_label(ui, "Avisar minutos antes");
                        let minutes = DragValue::new(&mut cal.remind_minutes_before).range(1..=120);
                        ui.add_sized([90.0, 32.0], minutes).labelled_by(name.id).changed()
                    },
                );
                dirty |= two_columns(
                    ui,
                    |ui| {
                        let label = "Client ID (Aplicación de escritorio)";
                        field(ui, label, &mut cal.client_id, "….apps.googleusercontent.com", false)
                    },
                    |ui| field(ui, "Client Secret (opcional)", &mut cal.client_secret, "GOCSPX-…", true),
                );
                dirty |= two_columns(
                    ui,
                    |ui| field(ui, "Access Token (Bearer)", &mut cal.access_token, "ya29.…", true),
                    |ui| field(ui, "Refresh Token (opcional)", &mut cal.refresh_token, "1//…", true),
                );
                ui.horizontal(|ui| {
                    save = ui.button("Guardar").clicked();
                    ui_state.cal_saved.show(ui);
                });
            },
        );
        dirty |= enabled != cal.enabled;
        cal.enabled = enabled;
        self.pet_dirty |= dirty;
        if save {
            self.settings.cal_saved = Flash::now();
        }
        if save || connect {
            self.save_pet(None);
        }
        if connect {
            self.settings.cal_busy = true;
            self.backend.connect_google();
        }
    }

    fn hardware_card(&mut self, ui: &mut Ui) {
        let vdd = match &self.lcd.vdd {
            Some(v) if v.installed && v.enabled => (true, "Activo"),
            Some(v) if v.installed => (false, "Desactivado"),
            _ => (false, "No instalado"),
        };
        let lcd = if self.lcd.connected {
            format!("{}×{} · USB", self.lcd.width, self.lcd.height)
        } else {
            "Desconectada".into()
        };
        let mut items = vec![(self.lcd.connected, "Pantalla LCD USB".to_string(), lcd)];
        let rgb = self.rgb.devices.iter().map(|d| (true, d.name.clone(), format!("{} · {}", d.protocol, d.bus)));
        items.extend(rgb);
        items.push((vdd.0, "Monitor secundario virtual".into(), vdd.1.into()));

        card(ui, "Hardware conectado", |ui| self.refresh_button(ui, "Volver a escanear hardware"), |ui| {
            for row in items.chunks(2) {
                ui.columns(2, |c| {
                    for (ui, (ok, name, detail)) in c.iter_mut().zip(row) {
                        Frame::new().fill(SURFACE).stroke(Stroke::new(1.0, BORDER)).corner_radius(RADIUS).inner_margin(Margin::symmetric(12, 9)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let (dot, _) = ui.allocate_exact_size(vec2(12.0, 12.0), egui::Sense::hover());
                                ui.painter().circle_filled(dot.center(), 4.0, if *ok { MINT } else { MUTED });
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 1.0;
                                    ui.add(egui::Label::new(RichText::new(name).font(semibold(13.0))).truncate());
                                    ui.add(egui::Label::new(RichText::new(detail).size(11.5).color(MUTED)).truncate());
                                });
                            });
                        });
                    }
                });
            }
        });
    }

    fn log_card(&mut self, ui: &mut Ui) {
        let mut clear = false;
        let log = &self.log;
        card(ui, "Registro de actividad (Logs)", |ui| clear = link(ui, "Limpiar").clicked(), |ui| {
            let frame = Frame::new().fill(WELL).stroke(Stroke::new(1.0, BORDER)).corner_radius(RADIUS);
            frame.inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
                let area = ScrollArea::vertical().id_salt("logs").max_height(220.0).min_scrolled_height(220.0);
                area.auto_shrink([false, true]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    if log.is_empty() {
                        note(ui, "Sin actividad.");
                    }
                    for l in log {
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().interact_size.y = 14.0;
                            let mono = |t: &str, c: Color32| RichText::new(t).monospace().color(c);
                            ui.label(mono(&format!("[{}]", l.time), MUTED));
                            let color = if l.error { DANGER } else { TEXT };
                            ui.add(egui::Label::new(mono(&l.msg, color)).wrap());
                        });
                    }
                });
            });
        });
        if clear {
            self.log.clear();
        }
    }
}
