use crate::media::CropRect;
use crate::protocol::{FitMode, ImageTransform};
use crate::rgb::{CustomEffect, RgbApplyParams, keyboard::Strips};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum SavedLcd {
    Image {
        path: String,
        width: u16,
        height: u16,
        transform: ImageTransform,
    },
    Gif {
        path: String,
        width: u16,
        height: u16,
        transform: ImageTransform,
        speed: f32,
    },
    Video {
        path: String,
        width: u16,
        height: u16,
        rotate: u16,
        fps: u32,
        loop_video: bool,
    },
    Monitor {
        monitor_index: usize,
        width: u16,
        height: u16,
        rotate: u16,
        fps: u32,
        crop: Option<CropRect>,
    },
    Pet {
        width: u16,
        height: u16,
        rotate: u16,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PetAppRule {
    #[serde(default)]
    pub id: String,
    pub match_text: String,
    #[serde(default = "default_rule_emotion")]
    pub emotion: String,
    #[serde(default)]
    pub sprite_path: Option<String>,
}

fn default_rule_emotion() -> String {
    "happy".into()
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct PetLayout {
    #[serde(default)]
    pub offset_x: f32,
    #[serde(default)]
    pub offset_y: f32,
    #[serde(default = "default_pet_scale")]
    pub scale: f32,
}

fn default_pet_scale() -> f32 {
    1.0
}

impl Default for PetLayout {
    fn default() -> Self {
        Self {
            offset_x: 0.0,
            offset_y: 0.0,
            scale: 1.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PetAction {
    pub id: String,
    pub name: String,
    #[serde(default = "default_rule_emotion")]
    pub emotion: String,
    #[serde(default)]
    pub sprite_path: Option<String>,
    #[serde(default)]
    pub app_only: bool,
    #[serde(default)]
    pub app_match: String,
    /// Apagada no sale sola, pero se conserva.
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl PetAction {
    /// El reposo no se puede apagar: es a donde vuelven todas.
    pub fn is_on(&self) -> bool {
        self.enabled || self.emotion == "sleep"
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PetProfile {
    pub id: String,
    pub name: String,
    #[serde(default = "default_pet_personality")]
    pub personality: String,
    #[serde(default = "default_pet_id")]
    pub builtin_kind: String,
    #[serde(default)]
    pub avatar: Option<String>,
    #[serde(default)]
    pub actions: Vec<PetAction>,
    #[serde(default)]
    pub custom_sprites: HashMap<String, String>,
    #[serde(default)]
    pub app_rules: Vec<PetAppRule>,
    #[serde(default)]
    pub layout: PetLayout,
}

fn default_pet_personality() -> String {
    "un gatito tierno, curioso y dormilón".into()
}

pub fn default_pet_actions(
    sprites: &HashMap<String, String>,
    rules: &[PetAppRule],
) -> Vec<PetAction> {
    let base: &[(&str, &str)] = &[
        ("sleep", "Dormir"),
        ("happy", "Feliz"),
        ("curious", "Curioso"),
        ("surprised", "Sorpresa"),
        ("love", "Cariño"),
        ("minecraft", "Minecraft"),
        ("gaming", "Gaming"),
        ("angry", "Gruñón"),
        ("music", "Música"),
    ];
    let mut actions: Vec<PetAction> = base
        .iter()
        .map(|(emo, label)| PetAction {
            id: (*emo).to_string(),
            name: (*label).to_string(),
            emotion: (*emo).to_string(),
            sprite_path: sprites.get(*emo).cloned(),
            app_only: false,
            app_match: String::new(),
            enabled: true,
        })
        .collect();

    for r in rules {
        actions.push(PetAction {
            id: r.id.clone(),
            name: r.match_text.clone(),
            emotion: r.emotion.clone(),
            sprite_path: r.sprite_path.clone(),
            app_only: true,
            app_match: r.match_text.clone(),
            enabled: true,
        });
    }
    actions
}

pub fn default_cat_profile() -> PetProfile {
    let empty_sprites = HashMap::new();
    let empty_rules: Vec<PetAppRule> = Vec::new();
    PetProfile {
        id: "cat".into(),
        name: "Gatito".into(),
        personality: default_pet_personality(),
        builtin_kind: "cat".into(),
        avatar: None,
        actions: default_pet_actions(&empty_sprites, &empty_rules),
        custom_sprites: empty_sprites,
        app_rules: empty_rules,
        layout: PetLayout::default(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalendarConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_calendar_id")]
    pub calendar_id: String,
    #[serde(default)]
    pub access_token: String,
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
    #[serde(default)]
    pub refresh_token: String,
    #[serde(default = "default_remind_minutes")]
    pub remind_minutes_before: u32,
}

fn default_calendar_id() -> String {
    "primary".into()
}

fn default_remind_minutes() -> u32 {
    10
}

impl Default for CalendarConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            calendar_id: default_calendar_id(),
            access_token: String::new(),
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: String::new(),
            remind_minutes_before: default_remind_minutes(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PetConfig {
    #[serde(default = "default_pet_provider")]
    pub provider: String,
    #[serde(default = "default_pet_base_url")]
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub chat_provider_only: String,
    #[serde(default)]
    pub web_search: bool,
    #[serde(default = "default_pet_model")]
    pub model: String,
    #[serde(default = "default_true")]
    pub detect_games: bool,
    /// Baila cuando suena un reproductor.
    #[serde(default = "default_true")]
    pub detect_music: bool,
    /// Ya se añadieron las expresiones musicales a las mascotas que había antes de que existieran.
    #[serde(default)]
    pub music_added: bool,
    #[serde(default = "default_true")]
    pub random_moods: bool,
    /// Sin chat, voz, frases ni recordatorios: la mascota solo reacciona a programas y cambia de cara.
    #[serde(default)]
    pub no_ai: bool,
    /// Las luces acompañan a cada expresión.
    #[serde(default)]
    pub rgb_control: bool,
    /// Aparatos RGB que la mascota no toca.
    #[serde(default)]
    pub rgb_excluded: Vec<String>,
    #[serde(default)]
    pub voice_wake: bool,
    #[serde(default)]
    pub voice_speak: bool,
    #[serde(default)]
    pub mic_device: String,
    #[serde(default = "default_ptt_key")]
    pub ptt_key: String,
    #[serde(default)]
    pub stt_model: String,
    #[serde(default)]
    pub stt_provider_only: String,
    #[serde(default = "default_tts_mode")]
    pub tts_mode: String,
    #[serde(default)]
    pub tts_voice: String,
    #[serde(default = "default_tts_rate")]
    pub tts_rate: f32,
    #[serde(default = "default_tts_pitch")]
    pub tts_pitch: f32,
    #[serde(default)]
    pub tts_model: String,
    #[serde(default)]
    pub tts_api_voice: String,
    #[serde(default)]
    pub calendar: CalendarConfig,
    #[serde(default = "default_pet_id")]
    pub pet_id: String,
    /// Lista de mascotas configurables (incluye Gatito por defecto + las que cree el usuario)
    #[serde(default = "default_pets_list")]
    pub pets: Vec<PetProfile>,
    /// Campos legados para compatibilidad con perfiles anteriores
    #[serde(default)]
    pub custom_sprites: HashMap<String, String>,
    #[serde(default)]
    pub app_rules: Vec<PetAppRule>,
    #[serde(default)]
    pub layout: PetLayout,
}

fn default_ptt_key() -> String {
    "F8".to_string()
}

fn default_tts_mode() -> String {
    "windows".to_string()
}

fn default_tts_rate() -> f32 {
    1.0
}

fn default_tts_pitch() -> f32 {
    1.1
}

fn default_pets_list() -> Vec<PetProfile> {
    vec![default_cat_profile()]
}

impl PetConfig {
    pub fn ensure_valid(&mut self) {
        if self.pets.is_empty() {
            let mut cat = default_cat_profile();
            cat.custom_sprites = self.custom_sprites.clone();
            cat.app_rules = self.app_rules.clone();
            cat.layout = self.layout;
            self.pets.push(cat);
        }
        for p in &mut self.pets {
            if p.actions.is_empty() {
                p.actions = default_pet_actions(&p.custom_sprites, &p.app_rules);
            }
        }
        if !std::mem::replace(&mut self.music_added, true) {
            self.pets.iter_mut().for_each(add_music);
        }
        if !self.pets.iter().any(|p| p.id == self.pet_id) {
            self.pet_id = self.pets[0].id.clone();
        }
    }

    pub fn active_pet(&self) -> PetProfile {
        self.pets
            .iter()
            .find(|p| p.id == self.pet_id)
            .cloned()
            .unwrap_or_else(default_cat_profile)
    }
}

/// Expresiones musicales que vienen con las mascotas de ojos de gato.
pub const MUSIC_FACES: [(&str, &str); 8] = [
    ("musica_ritmo", "Música: ritmo"),
    ("musica_notas", "Música: notas"),
    ("musica_vaiven", "Música: vaivén"),
    ("musica_ecualizador", "Música: ecualizador"),
    ("musica_rock", "Música: rock"),
    ("musica_corazon", "Música: corazón"),
    ("musica_baile", "Música: baile"),
    ("musica_emocion", "Música: emoción"),
];

/// Da a una mascota guardada antes sus expresiones musicales: al gatito, la suya; a las que usan una carpeta de dibujos
/// que las trae, las de esa carpeta.
fn add_music(pet: &mut PetProfile) {
    if pet.actions.iter().any(|a| a.emotion == "music") {
        return;
    }
    let action = |id: &str, name: &str, sprite: Option<String>| PetAction {
        id: id.into(),
        name: name.into(),
        emotion: "music".into(),
        sprite_path: sprite,
        app_only: false,
        app_match: String::new(),
        enabled: true,
    };
    if pet.builtin_kind == "cat" {
        pet.actions.push(action("music", "Música", None));
        return;
    }
    let sprites = pet.actions.iter().filter_map(|a| a.sprite_path.as_deref()).chain(pet.custom_sprites.values().map(String::as_str));
    let folder = sprites.filter_map(|s| std::path::Path::new(s).parent()).find(|dir| dir.join("musica_ritmo.gif").is_file());
    let Some(folder) = folder.map(std::path::Path::to_path_buf) else { return };
    for (file, name) in MUSIC_FACES {
        let path = folder.join(format!("{file}.gif"));
        if path.is_file() {
            pet.actions.push(action(file, name, Some(path.to_string_lossy().replace('\\', "/"))));
        }
    }
}

fn default_pet_provider() -> String {
    "openrouter".into()
}

fn default_pet_base_url() -> String {
    "https://openrouter.ai/api/v1/chat/completions".into()
}

fn default_pet_model() -> String {
    "google/gemini-2.0-flash-001".into()
}

fn default_true() -> bool {
    true
}

fn default_pet_id() -> String {
    "cat".into()
}

impl Default for PetConfig {
    fn default() -> Self {
        Self {
            provider: default_pet_provider(),
            base_url: default_pet_base_url(),
            api_key: String::new(),
            chat_provider_only: String::new(),
            web_search: false,
            model: default_pet_model(),
            detect_games: true,
            detect_music: true,
            music_added: false,
            random_moods: true,
            no_ai: false,
            rgb_control: false,
            rgb_excluded: Vec::new(),
            voice_wake: false,
            voice_speak: false,
            mic_device: String::new(),
            ptt_key: default_ptt_key(),
            stt_model: String::new(),
            stt_provider_only: String::new(),
            tts_mode: default_tts_mode(),
            tts_voice: String::new(),
            tts_rate: default_tts_rate(),
            tts_pitch: default_tts_pitch(),
            tts_model: String::new(),
            tts_api_voice: String::new(),
            calendar: CalendarConfig::default(),
            pet_id: default_pet_id(),
            pets: default_pets_list(),
            custom_sprites: HashMap::new(),
            app_rules: Vec::new(),
            layout: PetLayout::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiPrefs {
    #[serde(default)]
    pub rotate: u16,
    #[serde(default = "default_fit")]
    pub fit: String,
    #[serde(default)]
    pub sidebar_collapsed: bool,
    /// Ventiladores arriba y al lado, para colocarlos igual en el lienzo.
    #[serde(default = "default_fans")]
    pub fans: [u8; 2],
}

fn default_fans() -> [u8; 2] {
    [3, 0]
}

fn default_fit() -> String {
    "cover".into()
}

impl Default for UiPrefs {
    fn default() -> Self {
        Self {
            rotate: 0,
            fit: default_fit(),
            sidebar_collapsed: false,
            fans: default_fans(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserPreset {
    pub id: String,
    pub name: String,
    pub lcd: Option<SavedLcd>,
    #[serde(default)]
    pub rgb: HashMap<String, RgbApplyParams>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SavedProfile {
    pub lcd: Option<SavedLcd>,
    /// Estado RGB guardado por ID de dispositivo (ej. "fury:smbus", "msi:0db0:0076", "asus:...")
    #[serde(default)]
    pub rgb: HashMap<String, RgbApplyParams>,
    /// Blanco ajustado a ojo en cada aparato.
    #[serde(default)]
    pub rgb_white: HashMap<String, [u8; 3]>,
    /// Lo que reconoce el modo pantalla.
    #[serde(default)]
    pub rgb_detect: crate::rgb::Detect,
    /// Imagen enviada a la pantalla del teclado.
    #[serde(default)]
    pub keyboard_picture: Option<(String, FitMode)>,
    /// Última orden dada a las tiras del teclado.
    #[serde(default)]
    pub keyboard_strips: Option<Strips>,
    /// Color guardado en ellas, en el orden de `keyboard::STRIP_COLORS`.
    #[serde(default)]
    pub keyboard_strip_color: Option<usize>,
    /// Efectos RGB creados por el usuario.
    #[serde(default)]
    pub rgb_effects: Vec<CustomEffect>,
    #[serde(default)]
    pub ui: UiPrefs,
    #[serde(default)]
    pub pet: PetConfig,
    /// Perfiles guardados por el usuario (pantalla + RGB)
    #[serde(default)]
    pub presets: Vec<UserPreset>,
    #[serde(default)]
    pub active_preset_id: Option<String>,
}

fn profile_path() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(base).join("LightRGB").join("profile.json"))
}

/// Marca de que la aplicación dejó desactivada la pantalla LCD.
pub fn lcd_pause_marker() -> Option<PathBuf> {
    Some(profile_path()?.with_file_name("lcd-en-pausa"))
}

fn legacy_profile_path() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(base).join("LightVoltio").join("profile.json"))
}

pub fn load_profile() -> SavedProfile {
    let path = profile_path()
        .filter(|p| p.exists())
        .or_else(legacy_profile_path);
    let mut prof: SavedProfile = path
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    prof.pet.ensure_valid();
    prof
}

pub fn save_profile(profile: &SavedProfile) {
    let Some(path) = profile_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(profile) {
        let _ = fs::write(path, json);
    }
}
