#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod calendar;
mod config;
mod media;
mod pet;
mod protocol;
mod rgb;
mod vdd;
mod voice;

use config::{PetConfig, PetLayout, SavedLcd, SavedProfile, UiPrefs, UserPreset, load_profile, save_profile};
use media::{CropRect, MonitorInfo, get_monitors, hold_static_image, play_gif, play_video, stream_monitor};
use pet::{PetChatReply, PetController, PetEmotion, PetRuntimeState, ask_pet_ai, run_pet_loop};
use protocol::{
    DeviceInfo, FrameFormat, ImageTransform, ThermalrightLcd, generate_test_pattern,
    prepare_image_for_panel,
};
use rgb::{RgbApplyParams, RgbDeviceInfo};
use vdd::VddStatus;
use voice::VoiceController;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Manager, State, WindowEvent};

struct ActiveLcdTask {
    stop_flag: Arc<AtomicBool>,
    handle: JoinHandle<()>,
    mode_label: String,
}

struct AppState {
    lcd_task: Mutex<Option<ActiveLcdTask>>,
    profile: Mutex<SavedProfile>,
    pet: Arc<PetController>,
    voice: Arc<VoiceController>,
}

impl AppState {
    fn stop_current(&self) {
        let mut guard = self.lcd_task.lock().unwrap();
        if let Some(task) = guard.take() {
            task.stop_flag.store(false, Ordering::SeqCst);
            let _ = task.handle.join();
        }
    }

    fn spawn_lcd<F>(&self, mode_label: impl Into<String>, mut job: F)
    where
        F: FnMut(Arc<AtomicBool>) -> anyhow::Result<()> + Send + 'static,
    {
        self.stop_current();
        let running = Arc::new(AtomicBool::new(true));
        let flag_clone = running.clone();
        let label = mode_label.into();

        let handle = std::thread::spawn(move || {
            let mut backoff_ms = 800u64;
            while flag_clone.load(Ordering::SeqCst) {
                match job(flag_clone.clone()) {
                    Ok(()) => break,
                    Err(err) => {
                        eprintln!("[LCD worker error - reintentando] {err:#}");
                        if !flag_clone.load(Ordering::SeqCst) {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(backoff_ms));
                        backoff_ms = (backoff_ms + 400).min(3000);
                    }
                }
            }
        });

        *self.lcd_task.lock().unwrap() = Some(ActiveLcdTask {
            stop_flag: running,
            handle,
            mode_label: label,
        });
    }
}

#[derive(serde::Serialize)]
struct LcdStatusResponse {
    connected: bool,
    active_mode: Option<String>,
    device: Option<DeviceInfo>,
    error: Option<String>,
}

#[tauri::command]
async fn get_lcd_status(state: State<'_, AppState>) -> Result<LcdStatusResponse, String> {
    let active_mode = {
        let mut guard = state.lcd_task.lock().unwrap();
        if let Some(ref task) = *guard {
            if task.handle.is_finished() {
                // La tarea ya terminó (ej. monitor eliminado): limpiar para no mostrar un estado fantasma
                let _ = guard.take();
                None
            } else {
                Some(task.mode_label.clone())
            }
        } else {
            None
        }
    };

    if active_mode.is_some() {
        return Ok(LcdStatusResponse {
            connected: true,
            active_mode,
            device: Some(DeviceInfo {
                interface_num: 0,
                ep_in: 0x81,
                ep_out: 0x02,
                pm: 0,
                sub: 58,
                serial_hex: "En transmisión activa".into(),
                width: 240,
                height: 320,
            }),
            error: None,
        });
    }

    let res = tauri::async_runtime::spawn_blocking(|| {
        match ThermalrightLcd::open().and_then(|lcd| lcd.handshake()) {
            Ok(info) => LcdStatusResponse {
                connected: true,
                active_mode: None,
                device: Some(info),
                error: None,
            },
            Err(e) => LcdStatusResponse {
                connected: false,
                active_mode: None,
                device: None,
                error: Some(e.to_string()),
            },
        }
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(res)
}

#[tauri::command]
async fn list_monitors() -> Result<Vec<MonitorInfo>, String> {
    tauri::async_runtime::spawn_blocking(|| get_monitors().map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn stop_lcd(state: State<AppState>) -> Result<(), String> {
    state.stop_current();
    let mut prof = state.profile.lock().unwrap();
    prof.lcd = None;
    save_profile(&prof);
    Ok(())
}

#[tauri::command]
fn lcd_test_pattern(state: State<AppState>, width: u16, height: u16) -> Result<(), String> {
    state.spawn_lcd("Patrón de prueba", move |running| {
        let lcd = ThermalrightLcd::open()?;
        let _ = lcd.handshake();
        let img = generate_test_pattern(width as u32, height as u32);
        hold_static_image(&lcd, &img, width, height, FrameFormat::Rgb565, running)
    });
    Ok(())
}

#[tauri::command]
fn lcd_show_image(
    state: State<AppState>,
    path: String,
    width: u16,
    height: u16,
    transform: ImageTransform,
) -> Result<(), String> {
    let img_path = PathBuf::from(&path);
    if !img_path.exists() {
        return Err(format!("No existe el archivo: {path}"));
    }
    {
        let mut prof = state.profile.lock().unwrap();
        prof.lcd = Some(SavedLcd::Image {
            path: path.clone(),
            width,
            height,
            transform,
        });
        save_profile(&prof);
    }
    state.spawn_lcd("Imagen", move |running| {
        let lcd = ThermalrightLcd::open()?;
        let _ = lcd.handshake();
        let raw = image::open(&img_path)?;
        let img = prepare_image_for_panel(
            &raw,
            width,
            height,
            &transform,
            image::imageops::FilterType::Lanczos3,
        );
        hold_static_image(&lcd, &img, width, height, FrameFormat::Rgb565, running)
    });
    Ok(())
}

#[tauri::command]
fn lcd_play_gif(
    state: State<AppState>,
    path: String,
    width: u16,
    height: u16,
    transform: ImageTransform,
    speed: f32,
) -> Result<(), String> {
    let gif_path = PathBuf::from(&path);
    if !gif_path.exists() {
        return Err(format!("No existe el GIF: {path}"));
    }
    {
        let mut prof = state.profile.lock().unwrap();
        prof.lcd = Some(SavedLcd::Gif {
            path: path.clone(),
            width,
            height,
            transform,
            speed,
        });
        save_profile(&prof);
    }
    state.spawn_lcd("GIF", move |running| {
        let lcd = ThermalrightLcd::open()?;
        let _ = lcd.handshake();
        play_gif(
            &lcd,
            &gif_path,
            width,
            height,
            transform,
            FrameFormat::Rgb565,
            speed,
            running,
        )
    });
    Ok(())
}

#[tauri::command]
fn lcd_play_video(
    state: State<AppState>,
    path: String,
    width: u16,
    height: u16,
    rotate: u16,
    fps: u32,
    loop_video: bool,
) -> Result<(), String> {
    let vid_path = PathBuf::from(&path);
    if !vid_path.exists() {
        return Err(format!("No existe el video: {path}"));
    }
    {
        let mut prof = state.profile.lock().unwrap();
        prof.lcd = Some(SavedLcd::Video {
            path: path.clone(),
            width,
            height,
            rotate,
            fps,
            loop_video,
        });
        save_profile(&prof);
    }
    state.spawn_lcd("Video", move |running| {
        let lcd = ThermalrightLcd::open()?;
        let _ = lcd.handshake();
        play_video(&lcd, &vid_path, width, height, rotate, fps, loop_video, running)
    });
    Ok(())
}

#[tauri::command]
fn lcd_start_monitor(
    state: State<AppState>,
    monitor_index: usize,
    width: u16,
    height: u16,
    rotate: u16,
    fps: u32,
    crop: Option<CropRect>,
) -> Result<(), String> {
    {
        let mut prof = state.profile.lock().unwrap();
        prof.lcd = Some(SavedLcd::Monitor {
            monitor_index,
            width,
            height,
            rotate,
            fps,
            crop,
        });
        save_profile(&prof);
    }
    state.spawn_lcd("Mini monitor", move |running| {
        let lcd = ThermalrightLcd::open()?;
        let _ = lcd.handshake();
        stream_monitor(&lcd, monitor_index, width, height, rotate, fps, crop, running)
    });
    Ok(())
}

#[tauri::command]
fn lcd_start_pet(
    state: State<AppState>,
    width: u16,
    height: u16,
    rotate: u16,
) -> Result<(), String> {
    {
        let mut prof = state.profile.lock().unwrap();
        prof.lcd = Some(SavedLcd::Pet {
            width,
            height,
            rotate,
        });
        save_profile(&prof);
    }
    let controller = state.pet.clone();
    state.spawn_lcd("Mascota", move |running| {
        let lcd = ThermalrightLcd::open()?;
        let _ = lcd.handshake();
        run_pet_loop(&lcd, controller.clone(), width, height, rotate, running)
    });
    Ok(())
}

#[tauri::command]
fn pet_get_config(state: State<AppState>) -> PetConfig {
    let mut prof = state.profile.lock().unwrap();
    prof.pet.ensure_valid();
    prof.pet.clone()
}

#[tauri::command]
fn pet_save_config(state: State<AppState>, mut config: PetConfig) -> Result<(), String> {
    config.ensure_valid();
    state.pet.apply_config(&config);
    let mut prof = state.profile.lock().unwrap();
    prof.pet = config;
    save_profile(&prof);
    Ok(())
}

#[tauri::command]
fn pet_set_layout(state: State<AppState>, layout: PetLayout) -> Result<(), String> {
    state.pet.set_layout(layout);
    let applied = state.pet.get_layout();
    let mut prof = state.profile.lock().unwrap();
    prof.pet.ensure_valid();
    let active_id = prof.pet.pet_id.clone();
    if let Some(p) = prof.pet.pets.iter_mut().find(|x| x.id == active_id) {
        p.layout = applied;
    }
    save_profile(&prof);
    Ok(())
}

#[tauri::command]
fn pet_trigger_emotion(
    state: State<AppState>,
    emotion: String,
    sprite_path: Option<String>,
    seconds: Option<u64>,
) -> PetRuntimeState {
    let emo = PetEmotion::from_str_loose(&emotion);
    let dur = std::time::Duration::from_secs(seconds.unwrap_or(6).clamp(2, 30));
    state.pet.trigger_emotion_with_sprite(emo, sprite_path, dur);
    state.pet.snapshot()
}

#[tauri::command]
fn pet_state(state: State<AppState>) -> PetRuntimeState {
    state.pet.snapshot()
}

#[tauri::command]
fn voice_list_devices() -> Vec<String> {
    voice::list_input_devices()
}

#[tauri::command]
fn voice_set_enabled(enabled: bool, app: tauri::AppHandle, state: State<'_, AppState>) {
    if enabled {
        if state.voice.is_running() {
            state.voice.emit_current_state(&app);
            return;
        }
        let app_for_cfg = app.clone();
        let pet = state.pet.clone();
        let getter: Arc<dyn Fn() -> PetConfig + Send + Sync> = Arc::new(move || {
            app_for_cfg
                .try_state::<AppState>()
                .map(|s| s.profile.lock().unwrap().pet.clone())
                .unwrap_or_default()
        });
        state.voice.start(app, pet, getter);
    } else {
        state.voice.stop();
    }
}

#[tauri::command]
fn voice_toggle_record(app: tauri::AppHandle, state: State<'_, AppState>) {
    let app_for_cfg = app.clone();
    let pet = state.pet.clone();
    let getter: Arc<dyn Fn() -> PetConfig + Send + Sync> = Arc::new(move || {
        app_for_cfg
            .try_state::<AppState>()
            .map(|s| s.profile.lock().unwrap().pet.clone())
            .unwrap_or_default()
    });
    state.voice.toggle_record(app, pet, getter);
}

#[tauri::command]
async fn voice_tts_speak(text: String, state: State<'_, AppState>) -> Result<String, String> {
    let cfg = state.profile.lock().unwrap().pet.clone();
    tauri::async_runtime::spawn_blocking(move || voice::synthesize_tts_mp3(&cfg, &text))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn voice_cancel_record(state: State<'_, AppState>) {
    state.voice.stop_recording(true);
}

#[tauri::command]
fn pet_set_listening(state: State<AppState>, listening: bool) -> PetRuntimeState {
    state.pet.set_listening(listening);
    if listening {
        state
            .pet
            .trigger_emotion(PetEmotion::Curious, std::time::Duration::from_secs(30));
    } else {
        state
            .pet
            .trigger_emotion(PetEmotion::Sleep, std::time::Duration::from_secs(1));
    }
    state.pet.snapshot()
}

#[derive(serde::Serialize)]
struct CalendarOAuthStatus {
    has_client: bool,
    connected: bool,
}

#[tauri::command]
fn calendar_oauth_status(state: State<'_, AppState>) -> CalendarOAuthStatus {
    let cal = &state.profile.lock().unwrap().pet.calendar;
    let has_client = !cal.client_id.trim().is_empty() || !calendar::default_client_id().is_empty();
    let connected = !cal.access_token.trim().is_empty() || !cal.refresh_token.trim().is_empty();
    CalendarOAuthStatus {
        has_client,
        connected,
    }
}

#[tauri::command]
async fn calendar_connect_google(
    client_id: String,
    client_secret: String,
    state: State<'_, AppState>,
) -> Result<bool, String> {
    let (saved_cid, saved_csec) = {
        let cal = &state.profile.lock().unwrap().pet.calendar;
        (cal.client_id.trim().to_string(), cal.client_secret.trim().to_string())
    };
    let cid = if !client_id.trim().is_empty() {
        client_id.trim().to_string()
    } else if !saved_cid.is_empty() {
        saved_cid
    } else {
        calendar::default_client_id().to_string()
    };
    let csec = if !client_secret.trim().is_empty() {
        client_secret.trim().to_string()
    } else if !saved_csec.is_empty() {
        saved_csec
    } else {
        calendar::default_client_secret().to_string()
    };

    let cid_req = cid.clone();
    let csec_req = csec.clone();
    let (access_token, refresh_token) = tauri::async_runtime::spawn_blocking(move || {
        calendar::connect_google_oauth(&cid_req, &csec_req)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;

    let mut profile = state.profile.lock().unwrap();
    profile.pet.calendar.enabled = true;
    if !client_id.trim().is_empty() {
        profile.pet.calendar.client_id = client_id.trim().to_string();
    }
    if !client_secret.trim().is_empty() {
        profile.pet.calendar.client_secret = client_secret.trim().to_string();
    }
    profile.pet.calendar.access_token = access_token;
    if let Some(rt) = refresh_token {
        profile.pet.calendar.refresh_token = rt;
    }
    let pet_cfg = profile.pet.clone();
    let _ = save_profile(&profile);
    drop(profile);
    state.pet.apply_config(&pet_cfg);
    Ok(true)
}

#[tauri::command]
async fn calendar_list_events(
    state: State<'_, AppState>,
) -> Result<Vec<calendar::CalendarEvent>, String> {
    let mut cal_cfg = state.profile.lock().unwrap().pet.calendar.clone();
    if !cal_cfg.enabled {
        return Ok(Vec::new());
    }
    let res = tauri::async_runtime::spawn_blocking(move || {
        let events = calendar::list_upcoming_events(&mut cal_cfg, 8)?;
        Ok::<_, anyhow::Error>((events, cal_cfg.access_token))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;

    {
        let mut prof = state.profile.lock().unwrap();
        prof.pet.calendar.access_token = res.1;
        save_profile(&prof);
    }
    Ok(res.0)
}

#[tauri::command]
async fn pet_ask(state: State<'_, AppState>, message: String) -> Result<PetChatReply, String> {
    let (provider, base_url, api_key, model, provider_only, web_search, pet_name, pet_personality, mut cal_cfg) = {
        let prof = state.profile.lock().unwrap();
        let active = prof.pet.active_pet();
        (
            prof.pet.provider.clone(),
            prof.pet.base_url.clone(),
            prof.pet.api_key.clone(),
            prof.pet.model.clone(),
            prof.pet.chat_provider_only.clone(),
            prof.pet.web_search,
            active.name,
            active.personality,
            prof.pet.calendar.clone(),
        )
    };
    let ctrl = state.pet.clone();
    let history = ctrl.get_history();
    let ctrl_save = ctrl.clone();
    ctrl.set_listening(false);
    ctrl.trigger_emotion(PetEmotion::Thinking, std::time::Duration::from_secs(25));

    let res = tauri::async_runtime::spawn_blocking(move || {
        let cal_context = if cal_cfg.enabled {
            calendar::list_upcoming_events(&mut cal_cfg, 8)
                .map(|evts| {
                    if evts.is_empty() {
                        "SIN_EVENTOS".to_string()
                    } else {
                        evts.iter()
                            .map(|e| {
                                format!(
                                    "- {} ({})",
                                    e.summary,
                                    calendar::format_event_time_local(&e.start)
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("\n")
                    }
                })
                .unwrap_or_default()
        } else {
            String::new()
        };

        let mut reply = ask_pet_ai(
            &provider,
            &base_url,
            &api_key,
            &model,
            &pet_name,
            &pet_personality,
            &cal_context,
            &message,
            &history,
            &provider_only,
            web_search,
        )?;
        ctrl_save.push_history(&message, &reply.reply);

        if cal_cfg.enabled {
            if let Some(ref action) = reply.calendar_action {
                match action.kind.as_str() {
                    "create" if !action.title.trim().is_empty() && !action.start.trim().is_empty() => {
                        if !pet::user_explicitly_requested_calendar_create(&message) {
                            eprintln!("[Security] Bloqueada creación de evento no solicitada por el usuario.");
                        } else {
                            let safe_title: String = action.title.chars().filter(|c| !c.is_control()).take(80).collect();
                            let safe_desc: String = action.description.chars().filter(|c| !c.is_control()).take(240).collect();
                            match calendar::create_event(
                                &mut cal_cfg,
                                &safe_title,
                                &action.start,
                                action.duration_minutes,
                                &safe_desc,
                            ) {
                                Ok(ev) => {
                                    let local_t = calendar::format_event_time_local(&ev.start);
                                    reply.reply = format!("{} (Agendado: {} · {})", reply.reply, ev.summary, local_t);
                                }
                                Err(e) => {
                                    reply.reply = format!("No pude agendarlo: {e}");
                                }
                            }
                        }
                    }
                    "list" => {
                        if !cal_context.is_empty() && cal_context != "SIN_EVENTOS" {
                            reply.reply = format!("{}\n{}", reply.reply, cal_context);
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok::<_, anyhow::Error>((reply, cal_cfg.access_token))
    })
    .await
    .map_err(|e| e.to_string())?;

    match res {
        Ok((reply, refreshed_token)) => {
            if !refreshed_token.is_empty() {
                let mut prof = state.profile.lock().unwrap();
                prof.pet.calendar.access_token = refreshed_token;
                save_profile(&prof);
            }
            ctrl.trigger_emotion(reply.emotion, std::time::Duration::from_secs(7));
            ctrl.set_speaking(Some(reply.reply.clone()), std::time::Duration::from_secs(6));
            Ok(reply)
        }
        Err(e) => {
            ctrl.trigger_emotion(PetEmotion::Sleep, std::time::Duration::from_secs(1));
            Err(e.to_string())
        }
    }
}

#[tauri::command]
async fn rgb_discover() -> Result<Vec<RgbDeviceInfo>, String> {
    tauri::async_runtime::spawn_blocking(rgb::discover_all)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn rgb_get_state(
    state: State<'_, AppState>,
) -> Result<std::collections::HashMap<String, RgbApplyParams>, String> {
    let mut map = state.profile.lock().unwrap().rgb.clone();
    if let Ok(Some(live_fury)) = tauri::async_runtime::spawn_blocking(rgb::fury::read_current_state).await {
        map.insert("fury:smbus".into(), live_fury);
    } else if !map.contains_key("fury:smbus") {
        map.insert(
            "fury:smbus".into(),
            RgbApplyParams {
                zone: None,
                effect: rgb::RgbEffect::Off,
                r: 0,
                g: 229,
                b: 255,
                brightness: 80,
                speed: 1,
            },
        );
    }
    Ok(map)
}

#[tauri::command]
async fn rgb_apply(
    state: State<'_, AppState>,
    device_ids: Vec<String>,
    params: RgbApplyParams,
) -> Result<String, String> {
    let ids = device_ids.clone();
    let p = params.clone();
    let (ok_ids, ok_msgs, err_msgs) = tauri::async_runtime::spawn_blocking(move || {
        let mut ok_ids = Vec::new();
        let mut ok_msgs = Vec::new();
        let mut err_msgs = Vec::new();
        for id in &ids {
            match rgb::apply_to_device(id, &p) {
                Ok(msg) => {
                    ok_ids.push(id.clone());
                    ok_msgs.push(msg);
                }
                Err(e) => err_msgs.push(format!("{id}: {e}")),
            }
        }
        (ok_ids, ok_msgs, err_msgs)
    })
    .await
    .map_err(|e| e.to_string())?;

    if !ok_ids.is_empty() {
        let mut prof = state.profile.lock().unwrap();
        for id in ok_ids {
            prof.rgb.insert(id, params.clone());
        }
        save_profile(&prof);
    }

    if ok_msgs.is_empty() && !err_msgs.is_empty() {
        Err(err_msgs.join(" | "))
    } else if !err_msgs.is_empty() {
        Ok(format!("{} (Aviso: {})", ok_msgs.join(" · "), err_msgs.join(" | ")))
    } else {
        Ok(ok_msgs.join(" · "))
    }
}

#[tauri::command]
fn get_saved_lcd(state: State<AppState>) -> Option<SavedLcd> {
    state.profile.lock().unwrap().lcd.clone()
}

#[derive(Debug, Clone, serde::Serialize)]
struct PresetsResponse {
    presets: Vec<UserPreset>,
    active_id: Option<String>,
}

#[tauri::command]
fn presets_list(state: State<AppState>) -> PresetsResponse {
    let prof = state.profile.lock().unwrap();
    PresetsResponse {
        presets: prof.presets.clone(),
        active_id: prof.active_preset_id.clone(),
    }
}

#[tauri::command]
fn preset_save(state: State<AppState>, name: String) -> Result<UserPreset, String> {
    let clean = name.trim().to_string();
    if clean.is_empty() {
        return Err("Escribe un nombre para el perfil.".into());
    }
    let mut prof = state.profile.lock().unwrap();
    let id = format!(
        "preset_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    );
    let preset = UserPreset {
        id: id.clone(),
        name: clean,
        lcd: prof.lcd.clone(),
        rgb: prof.rgb.clone(),
    };
    prof.presets.push(preset.clone());
    prof.active_preset_id = Some(id);
    save_profile(&prof);
    Ok(preset)
}

#[tauri::command]
fn preset_delete(state: State<AppState>, id: String) -> Result<(), String> {
    let mut prof = state.profile.lock().unwrap();
    prof.presets.retain(|p| p.id != id);
    if prof.active_preset_id.as_deref() == Some(&id) {
        prof.active_preset_id = None;
    }
    save_profile(&prof);
    Ok(())
}

#[tauri::command]
async fn preset_apply(state: State<'_, AppState>, id: String) -> Result<UserPreset, String> {
    let preset = {
        let mut prof = state.profile.lock().unwrap();
        let Some(found) = prof.presets.iter().find(|p| p.id == id).cloned() else {
            return Err("No se encontró el perfil seleccionado.".into());
        };
        prof.lcd = found.lcd.clone();
        if !found.rgb.is_empty() {
            prof.rgb = found.rgb.clone();
        }
        prof.active_preset_id = Some(id.clone());
        save_profile(&prof);
        found
    };

    // Aplicar LCD del perfil
    if let Some(lcd_cfg) = preset.lcd.clone() {
        match lcd_cfg {
            SavedLcd::Image { path, width, height, transform } => {
                let p = PathBuf::from(path);
                if p.exists() {
                    state.spawn_lcd("Imagen", move |running| {
                        let lcd = ThermalrightLcd::open()?;
                        let _ = lcd.handshake();
                        let raw = image::open(&p)?;
                        let img = prepare_image_for_panel(
                            &raw,
                            width,
                            height,
                            &transform,
                            image::imageops::FilterType::Lanczos3,
                        );
                        hold_static_image(&lcd, &img, width, height, FrameFormat::Rgb565, running)
                    });
                }
            }
            SavedLcd::Gif { path, width, height, transform, speed } => {
                let p = PathBuf::from(path);
                if p.exists() {
                    state.spawn_lcd("GIF", move |running| {
                        let lcd = ThermalrightLcd::open()?;
                        let _ = lcd.handshake();
                        play_gif(&lcd, &p, width, height, transform, FrameFormat::Rgb565, speed, running)
                    });
                }
            }
            SavedLcd::Video { path, width, height, rotate, fps, loop_video } => {
                let p = PathBuf::from(path);
                if p.exists() {
                    state.spawn_lcd("Video", move |running| {
                        let lcd = ThermalrightLcd::open()?;
                        let _ = lcd.handshake();
                        play_video(&lcd, &p, width, height, rotate, fps, loop_video, running)
                    });
                }
            }
            SavedLcd::Monitor { monitor_index, width, height, rotate, fps, crop } => {
                state.spawn_lcd("Mini monitor", move |running| {
                    let lcd = ThermalrightLcd::open()?;
                    let _ = lcd.handshake();
                    stream_monitor(&lcd, monitor_index, width, height, rotate, fps, crop, running)
                });
            }
            SavedLcd::Pet { width, height, rotate } => {
                let controller = state.pet.clone();
                state.spawn_lcd("Mascota", move |running| {
                    let lcd = ThermalrightLcd::open()?;
                    let _ = lcd.handshake();
                    run_pet_loop(&lcd, controller.clone(), width, height, rotate, running)
                });
            }
        }
    }

    // Aplicar RGB del perfil en hilo worker
    let rgb_map = preset.rgb.clone();
    if !rgb_map.is_empty() {
        let _ = tauri::async_runtime::spawn_blocking(move || {
            for (dev_id, params) in rgb_map {
                let _ = rgb::apply_to_device(&dev_id, &params);
            }
        })
        .await;
    }

    Ok(preset)
}

#[tauri::command]
fn get_ui_prefs(state: State<AppState>) -> UiPrefs {
    state.profile.lock().unwrap().ui.clone()
}

#[tauri::command]
fn save_ui_prefs(state: State<AppState>, prefs: UiPrefs) -> Result<(), String> {
    let mut prof = state.profile.lock().unwrap();
    prof.ui = prefs;
    save_profile(&prof);
    Ok(())
}

#[tauri::command]
async fn vdd_status() -> Result<VddStatus, String> {
    tauri::async_runtime::spawn_blocking(vdd::get_vdd_status)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn vdd_install() -> Result<VddStatus, String> {
    tauri::async_runtime::spawn_blocking(|| vdd::install_vdd().map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn vdd_toggle(enable: bool) -> Result<VddStatus, String> {
    tauri::async_runtime::spawn_blocking(move || vdd::toggle_vdd(enable).map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn get_autostart() -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let mut cmd = Command::new("schtasks");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        cmd.args(["/Query", "/TN", "LightRGB"])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_autostart(enabled: bool) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut cmd = Command::new("schtasks");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }

        if enabled {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let tr = format!("\"{}\" --minimized", exe.display());
            let out = cmd
                .args([
                    "/Create",
                    "/TN",
                    "LightRGB",
                    "/TR",
                    &tr,
                    "/SC",
                    "ONLOGON",
                    "/RL",
                    "HIGHEST",
                    "/F",
                ])
                .output()
                .map_err(|e| format!("Error ejecutando schtasks: {e}"))?;
            if !out.status.success() {
                return Err(format!(
                    "No se pudo activar el inicio automático: {}",
                    String::from_utf8_lossy(&out.stderr)
                ));
            }
            Ok(true)
        } else {
            let _ = cmd.args(["/Delete", "/TN", "LightRGB", "/F"]).output();
            let mut old = Command::new("schtasks");
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                old.creation_flags(0x08000000);
            }
            let _ = old.args(["/Delete", "/TN", "LightVoltio", "/F"]).output();
            Ok(false)
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(windows)]
mod single_instance {
    use std::ffi::c_void;
    const ERROR_ALREADY_EXISTS: u32 = 183;
    const SW_SHOW: i32 = 5;
    const SW_RESTORE: i32 = 9;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateMutexW(lp_attrs: *const c_void, b_initial_owner: i32, lp_name: *const u16) -> *mut c_void;
        fn GetLastError() -> u32;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn FindWindowW(lp_class: *const u16, lp_window: *const u16) -> isize;
        fn ShowWindow(hwnd: isize, n_cmd_show: i32) -> i32;
        fn SetForegroundWindow(hwnd: isize) -> i32;
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Devuelve `Some(handle)` si somos la única instancia; `None` si ya hay otra abierta (y la trae al frente).
    pub fn acquire_or_focus() -> Option<*mut c_void> {
        let name = to_wide("Global\\LightRGB_SingleInstance_v1");
        let handle = unsafe { CreateMutexW(std::ptr::null(), 1, name.as_ptr()) };
        if !handle.is_null() && unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            let title = to_wide("Light RGB");
            let hwnd = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
            if hwnd != 0 {
                unsafe {
                    ShowWindow(hwnd, SW_SHOW);
                    ShowWindow(hwnd, SW_RESTORE);
                    SetForegroundWindow(hwnd);
                }
            }
            return None;
        }
        Some(handle)
    }
}

fn main() {
    #[cfg(windows)]
    let _instance_guard = match single_instance::acquire_or_focus() {
        Some(h) => h,
        None => return,
    };

    let start_minimized = std::env::args().any(|a| a == "--minimized");
    let initial_profile = load_profile();
    let pet_ctrl = Arc::new(PetController::new(&initial_profile.pet));

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState {
            lcd_task: Mutex::new(None),
            profile: Mutex::new(initial_profile.clone()),
            pet: pet_ctrl,
            voice: Arc::new(VoiceController::new()),
        })
        .setup(move |app| {
            // Restaurar perfil guardado al iniciar
            if let Some(state) = app.try_state::<AppState>() {
                if let Some(lcd_cfg) = initial_profile.lcd.clone() {
                    match lcd_cfg {
                        SavedLcd::Image { path, width, height, transform } => {
                            let p = PathBuf::from(path);
                            if p.exists() {
                                state.spawn_lcd("Imagen", move |running| {
                                    let lcd = ThermalrightLcd::open()?;
                                    let _ = lcd.handshake();
                                    let raw = image::open(&p)?;
                                    let img = prepare_image_for_panel(
                                        &raw,
                                        width,
                                        height,
                                        &transform,
                                        image::imageops::FilterType::Lanczos3,
                                    );
                                    hold_static_image(&lcd, &img, width, height, FrameFormat::Rgb565, running)
                                });
                            }
                        }
                        SavedLcd::Gif { path, width, height, transform, speed } => {
                            let p = PathBuf::from(path);
                            if p.exists() {
                                state.spawn_lcd("GIF", move |running| {
                                    let lcd = ThermalrightLcd::open()?;
                                    let _ = lcd.handshake();
                                    play_gif(&lcd, &p, width, height, transform, FrameFormat::Rgb565, speed, running)
                                });
                            }
                        }
                        SavedLcd::Video { path, width, height, rotate, fps, loop_video } => {
                            let p = PathBuf::from(path);
                            if p.exists() {
                                state.spawn_lcd("Video", move |running| {
                                    let lcd = ThermalrightLcd::open()?;
                                    let _ = lcd.handshake();
                                    play_video(&lcd, &p, width, height, rotate, fps, loop_video, running)
                                });
                            }
                        }
                        SavedLcd::Monitor { monitor_index, width, height, rotate, fps, crop } => {
                            state.spawn_lcd("Mini monitor", move |running| {
                                let lcd = ThermalrightLcd::open()?;
                                let _ = lcd.handshake();
                                stream_monitor(&lcd, monitor_index, width, height, rotate, fps, crop, running)
                            });
                        }
                        SavedLcd::Pet { width, height, rotate } => {
                            let controller = state.pet.clone();
                            state.spawn_lcd("Mascota", move |running| {
                                let lcd = ThermalrightLcd::open()?;
                                let _ = lcd.handshake();
                                run_pet_loop(&lcd, controller.clone(), width, height, rotate, running)
                            });
                        }
                    }
                }

                if !initial_profile.rgb.is_empty() {
                    let saved_rgb = initial_profile.rgb.clone();
                    std::thread::spawn(move || {
                        for (dev_id, params) in saved_rgb {
                            let _ = rgb::apply_to_device(&dev_id, &params);
                        }
                    });
                }

                if initial_profile.pet.voice_wake {
                    let app_h = app.handle().clone();
                    let app_for_cfg = app_h.clone();
                    let pet = state.pet.clone();
                    let getter: Arc<dyn Fn() -> PetConfig + Send + Sync> = Arc::new(move || {
                        app_for_cfg
                            .try_state::<AppState>()
                            .map(|s| s.profile.lock().unwrap().pet.clone())
                            .unwrap_or_default()
                    });
                    state.voice.start(app_h, pet, getter);
                }
            }

            // Bandeja del sistema
            let show_i = MenuItem::with_id(app, "show", "Abrir Light RGB", true, None::<&str>)?;
            let quit_i = MenuItem::with_id(app, "quit", "Salir", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_i, &quit_i])?;

            let mut tray_builder = TrayIconBuilder::new()
                .menu(&menu)
                .tooltip("Light RGB — Pantalla y RGB")
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => {
                        if let Some(win) = app.get_webview_window("main") {
                            let _ = win.show();
                            let _ = win.unminimize();
                            let _ = win.set_focus();
                        }
                    }
                    "quit" => {
                        if let Some(state) = app.try_state::<AppState>() {
                            state.voice.stop();
                            state.stop_current();
                        }
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        let app = tray.app_handle();
                        if let Some(win) = app.get_webview_window("main") {
                            let _ = win.show();
                            let _ = win.unminimize();
                            let _ = win.set_focus();
                        }
                    }
                });

            if let Some(icon) = app.default_window_icon() {
                tray_builder = tray_builder.icon(icon.clone());
            }
            let _ = tray_builder.build(app)?;

            if start_minimized {
                if let Some(win) = app.get_webview_window("main") {
                    let _ = win.hide();
                }
            }

            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_lcd_status,
            list_monitors,
            stop_lcd,
            lcd_test_pattern,
            lcd_show_image,
            lcd_play_gif,
            lcd_play_video,
            lcd_start_monitor,
            lcd_start_pet,
            pet_get_config,
            pet_save_config,
            pet_set_layout,
            pet_trigger_emotion,
            pet_state,
            voice_list_devices,
            voice_set_enabled,
            voice_toggle_record,
            voice_cancel_record,
            voice_tts_speak,
            pet_set_listening,
            calendar_oauth_status,
            calendar_connect_google,
            calendar_list_events,
            pet_ask,
            rgb_discover,
            rgb_get_state,
            rgb_apply,
            vdd_status,
            vdd_install,
            vdd_toggle,
            get_ui_prefs,
            save_ui_prefs,
            get_saved_lcd,
            presets_list,
            preset_save,
            preset_delete,
            preset_apply,
            get_autostart,
            set_autostart,
        ])
        .run(tauri::generate_context!())
        .expect("Error ejecutando Light RGB");
}
