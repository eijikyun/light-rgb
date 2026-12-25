use crate::backend::{EventSink, UiEvent};
use crate::config::PetConfig;
use crate::pet::PetController;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const TARGET_SAMPLE_RATE: u32 = 16_000;
const MAX_RECORD_SECS: usize = 25;

/// Lo que necesita la grabación: a dónde avisar, la mascota y la configuración vigente.
#[derive(Clone)]
pub struct VoiceCtx {
    pub events: EventSink,
    pub pet: Arc<PetController>,
    pub cfg: Arc<dyn Fn() -> PetConfig + Send + Sync>,
    pub on_transcript: Arc<dyn Fn(String) + Send + Sync>,
}

struct ActiveRecording {
    stop_flag: Arc<AtomicBool>,
    cancel_flag: Arc<AtomicBool>,
    handle: JoinHandle<()>,
}

pub struct VoiceController {
    hotkey_running: Arc<AtomicBool>,
    hotkey_handle: Mutex<Option<JoinHandle<()>>>,
    recording: Mutex<Option<ActiveRecording>>,
    last_state: Arc<Mutex<(bool, String)>>,
}

impl VoiceController {
    pub fn new() -> Self {
        Self {
            hotkey_running: Arc::new(AtomicBool::new(false)),
            hotkey_handle: Mutex::new(None),
            recording: Mutex::new(None),
            last_state: Arc::new(Mutex::new((false, "Listo".to_string()))),
        }
    }

    pub fn is_running(&self) -> bool {
        self.hotkey_running.load(Ordering::SeqCst)
    }

    pub fn is_recording(&self) -> bool {
        self.recording
            .lock()
            .unwrap()
            .as_ref()
            .map(|r| !r.handle.is_finished())
            .unwrap_or(false)
    }

    pub fn emit_current_state(&self, events: &EventSink) {
        let (listening, status) = self.last_state.lock().unwrap().clone();
        emit_state(events, listening, &status);
    }

    pub fn start(
        &self,
        ctx: VoiceCtx,
    ) {
        self.stop();
        self.hotkey_running.store(true, Ordering::SeqCst);
        let flag = self.hotkey_running.clone();
        let last_state = self.last_state.clone();
        let key_name = (ctx.cfg)().ptt_key;
        let idle = format!("Listo (pulsa {})", if key_name.trim().is_empty() { "F8" } else { key_name.trim() });
        *last_state.lock().unwrap() = (false, idle.clone());
        emit_state(&ctx.events, false, &idle);

        let jh = std::thread::spawn(move || {
            #[cfg(windows)]
            run_hotkey_loop(ctx, flag, last_state);
            #[cfg(not(windows))]
            let _ = (ctx, flag, last_state);
        });
        *self.hotkey_handle.lock().unwrap() = Some(jh);
    }

    pub fn stop(&self) {
        self.hotkey_running.store(false, Ordering::SeqCst);
        if let Some(jh) = self.hotkey_handle.lock().unwrap().take() {
            let _ = jh.join();
        }
        self.cancel_recording();
    }

    pub fn toggle_record(
        &self,
        ctx: VoiceCtx,
    ) {
        if self.is_recording() {
            self.finish_recording();
            return;
        }
        self.start_recording(ctx);
    }

    /// Deja de grabar y transcribe lo dicho, sin esperar a que termine la transcripción.
    fn finish_recording(&self) {
        if let Some(rec) = self.recording.lock().unwrap().as_ref() {
            rec.stop_flag.store(false, Ordering::SeqCst);
        }
    }

    pub fn cancel_recording(&self) {
        let taken = self.recording.lock().unwrap().take();
        if let Some(rec) = taken {
            rec.cancel_flag.store(true, Ordering::SeqCst);
            rec.stop_flag.store(false, Ordering::SeqCst);
            let _ = rec.handle.join();
        }
    }

    fn start_recording(
        &self,
        ctx: VoiceCtx,
    ) {
        self.cancel_recording();
        let stop_flag = Arc::new(AtomicBool::new(true));
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let s_clone = stop_flag.clone();
        let c_clone = cancel_flag.clone();
        let last_state = self.last_state.clone();

        let handle = std::thread::spawn(move || {
            #[cfg(windows)]
            run_record_once(ctx, s_clone, c_clone, last_state);
            #[cfg(not(windows))]
            let _ = (ctx, s_clone, c_clone, last_state);
        });

        *self.recording.lock().unwrap() = Some(ActiveRecording {
            stop_flag,
            cancel_flag,
            handle,
        });
    }
}

/// Lista los nombres de todos los micrófonos disponibles en Windows (WASAPI).
pub fn list_input_devices() -> Vec<String> {
    #[cfg(windows)]
    {
        use cpal::traits::{DeviceTrait, HostTrait};
        let host = cpal::default_host();
        let mut names = Vec::new();
        if let Ok(devs) = host.input_devices() {
            for d in devs {
                if let Ok(name) = d.name() {
                    if !name.trim().is_empty() && !names.contains(&name) {
                        names.push(name);
                    }
                }
            }
        }
        return names;
    }
    #[cfg(not(windows))]
    Vec::new()
}

fn emit_state(events: &EventSink, listening: bool, status: &str) {
    events.send(UiEvent::VoiceState {
        listening,
        status: status.to_string(),
    });
}

#[cfg(windows)]
fn parse_hotkey(spec: &str) -> (bool, bool, bool, i32) {
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut vk: i32 = 0x77; // F8 por defecto

    for part in spec.split('+').map(|s| s.trim().to_uppercase()) {
        match part.as_str() {
            "CTRL" | "CONTROL" => ctrl = true,
            "ALT" => alt = true,
            "SHIFT" => shift = true,
            "F1" => vk = 0x70,
            "F2" => vk = 0x71,
            "F3" => vk = 0x72,
            "F4" => vk = 0x73,
            "F5" => vk = 0x74,
            "F6" => vk = 0x75,
            "F7" => vk = 0x76,
            "F8" => vk = 0x77,
            "F9" => vk = 0x78,
            "F10" => vk = 0x79,
            "F11" => vk = 0x7A,
            "F12" => vk = 0x7B,
            "SPACE" | "ESPACIO" => vk = 0x20,
            "TAB" => vk = 0x09,
            "CAPS" | "CAPSLOCK" => vk = 0x14,
            "INSERT" => vk = 0x2D,
            "HOME" => vk = 0x24,
            "END" => vk = 0x23,
            "PAGEUP" => vk = 0x21,
            "PAGEDOWN" => vk = 0x22,
            "K56" | "INTLRO" => vk = 0xC1,
            "INTLBACKSLASH" | "OEM102" => vk = 0xE2,
            s if s.starts_with("VK:0X") => {
                if let Ok(v) = i32::from_str_radix(&s[5..], 16) {
                    vk = v;
                }
            }
            s if s.starts_with("VK:") => {
                if let Ok(v) = s[3..].parse::<i32>() {
                    vk = v;
                }
            }
            s if s.len() == 1 => {
                let b = s.as_bytes()[0];
                if b.is_ascii_alphanumeric() {
                    vk = b as i32;
                }
            }
            _ => {}
        }
    }
    (ctrl, alt, shift, vk)
}

/// Nombre de una tecla en el formato que entiende `parse_hotkey`.
pub fn hotkey_name(vk: i32, ctrl: bool, alt: bool, shift: bool) -> String {
    let key = match vk {
        0x70..=0x7B => format!("F{}", vk - 0x6F),
        0x30..=0x39 | 0x41..=0x5A => ((vk as u8) as char).to_string(),
        0x20 => "SPACE".into(),
        0x09 => "TAB".into(),
        0x14 => "CAPSLOCK".into(),
        0x2D => "INSERT".into(),
        0x24 => "HOME".into(),
        0x23 => "END".into(),
        0x21 => "PAGEUP".into(),
        0x22 => "PAGEDOWN".into(),
        0xC1 => "K56".into(),
        0xE2 => "OEM102".into(),
        _ => format!("VK:0X{vk:X}"),
    };
    let mut out = String::new();
    for (on, name) in [(ctrl, "CTRL+"), (alt, "ALT+"), (shift, "SHIFT+")] {
        if on {
            out.push_str(name);
        }
    }
    out + &key
}

#[cfg(windows)]
pub fn is_vk_down(vk: i32) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 }
}

#[cfg(windows)]
fn run_hotkey_loop(
    ctx: VoiceCtx,
    running: Arc<AtomicBool>,
    last_state: Arc<Mutex<(bool, String)>>,
) {
    let mut was_down = false;
    let mut was_esc = false;
    let mut active_stop: Option<Arc<AtomicBool>> = None;
    let mut active_cancel: Option<Arc<AtomicBool>> = None;
    let mut active_handle: Option<JoinHandle<()>> = None;
    // Cambiar la tecla reinicia este hilo (`restart_voice_hotkey`).
    let (need_ctrl, need_alt, need_shift, vk) = parse_hotkey(&(ctx.cfg)().ptt_key);

    while running.load(Ordering::SeqCst) {
        // Limpiar si el hilo de grabación ya terminó solo
        if active_handle
            .as_ref()
            .map(|h| h.is_finished())
            .unwrap_or(false)
        {
            if let Some(h) = active_handle.take() {
                let _ = h.join();
            }
            active_stop = None;
            active_cancel = None;
        }

        let ctrl_ok = !need_ctrl || is_vk_down(0x11);
        let alt_ok = !need_alt || is_vk_down(0x12);
        let shift_ok = !need_shift || is_vk_down(0x10);
        let down = ctrl_ok && alt_ok && shift_ok && is_vk_down(vk);
        let esc_down = is_vk_down(0x1B);

        // Escape cancela una grabación en curso sin enviar
        if esc_down && !was_esc && active_stop.is_some() {
            if let Some(c) = active_cancel.take() {
                c.store(true, Ordering::SeqCst);
            }
            if let Some(s) = active_stop.take() {
                s.store(false, Ordering::SeqCst);
            }
        }
        was_esc = esc_down;

        // Pulsar la tecla asignada alterna grabar / detener y enviar
        if down && !was_down {
            if let Some(s) = active_stop.take() {
                s.store(false, Ordering::SeqCst);
                active_cancel = None;
            } else {
                let stop_flag = Arc::new(AtomicBool::new(true));
                let cancel_flag = Arc::new(AtomicBool::new(false));
                let s_clone = stop_flag.clone();
                let c_clone = cancel_flag.clone();
                let ctx_r = ctx.clone();
                let ls_r = last_state.clone();
                let handle = std::thread::spawn(move || {
                    run_record_once(ctx_r, s_clone, c_clone, ls_r);
                });
                active_stop = Some(stop_flag);
                active_cancel = Some(cancel_flag);
                active_handle = Some(handle);
            }
        }
        was_down = down;

        std::thread::sleep(Duration::from_millis(22));
    }

    if let Some(c) = active_cancel.take() {
        c.store(true, Ordering::SeqCst);
    }
    if let Some(s) = active_stop.take() {
        s.store(false, Ordering::SeqCst);
    }
    if let Some(h) = active_handle.take() {
        let _ = h.join();
    }
}

#[cfg(windows)]
fn run_record_once(
    ctx: VoiceCtx,
    running: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
    last_state: Arc<Mutex<(bool, String)>>,
) {
    use cpal::SampleFormat;
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

    let cfg = (ctx.cfg)();
    let key_label = if cfg.ptt_key.trim().is_empty() {
        "F8"
    } else {
        cfg.ptt_key.trim()
    };
    let idle_status = format!("Listo (pulsa {key_label})");

    let host = cpal::default_host();
    let desired = cfg.mic_device.trim().to_string();
    let device = if !desired.is_empty() {
        host.input_devices()
            .ok()
            .and_then(|mut it| it.find(|d| d.name().map(|n| n == desired).unwrap_or(false)))
            .or_else(|| host.default_input_device())
    } else {
        host.default_input_device()
    };
    let Some(device) = device else {
        ctx.events.log("No se encontró micrófono", true);
        return;
    };

    let supported = match device.default_input_config() {
        Ok(c) => c,
        Err(e) => {
            ctx.events.log(format!("Error abriendo micrófono: {e}"), true);
            return;
        }
    };

    let src_rate = supported.sample_rate().0;
    let channels = supported.channels() as usize;
    let sample_format = supported.sample_format();
    let stream_cfg: cpal::StreamConfig = supported.into();

    let samples: Arc<Mutex<Vec<f32>>> = Arc::new(Mutex::new(Vec::with_capacity(
        src_rate as usize * 6,
    )));
    let last_emit = Arc::new(Mutex::new(Instant::now()));

    let push_mono = {
        let samples = samples.clone();
        let events = ctx.events.clone();
        let last_emit = last_emit.clone();
        move |mono: Vec<f32>| {
            if mono.is_empty() {
                return;
            }
            let sum: f32 = mono.iter().map(|s| s * s).sum();
            let rms = (sum / mono.len() as f32).sqrt();
            samples.lock().unwrap().extend_from_slice(&mono);

            let mut t = last_emit.lock().unwrap();
            if t.elapsed() >= Duration::from_millis(100) {
                *t = Instant::now();
                drop(t);
                let level = ((rms / 0.08).clamp(0.0, 1.0) * 100.0).round() as u32;
                events.send(UiEvent::VoiceLevel(level));
            }
        }
    };

    let err_fn = |err| eprintln!("[Voice stream] {err}");
    let stream = match sample_format {
        SampleFormat::F32 => {
            let cb = push_mono.clone();
            device.build_input_stream(
                &stream_cfg,
                move |data: &[f32], _| {
                    let ch = channels.max(1);
                    let mono: Vec<f32> = data
                        .chunks(ch)
                        .map(|f| f.iter().copied().sum::<f32>() / f.len() as f32)
                        .collect();
                    cb(mono);
                },
                err_fn,
                None,
            )
        }
        SampleFormat::I16 => {
            let cb = push_mono.clone();
            device.build_input_stream(
                &stream_cfg,
                move |data: &[i16], _| {
                    let ch = channels.max(1);
                    let mono: Vec<f32> = data
                        .chunks(ch)
                        .map(|f| {
                            f.iter().map(|&v| v as f32 / 32768.0).sum::<f32>() / f.len() as f32
                        })
                        .collect();
                    cb(mono);
                },
                err_fn,
                None,
            )
        }
        SampleFormat::U16 => {
            let cb = push_mono.clone();
            device.build_input_stream(
                &stream_cfg,
                move |data: &[u16], _| {
                    let ch = channels.max(1);
                    let mono: Vec<f32> = data
                        .chunks(ch)
                        .map(|f| {
                            f.iter()
                                .map(|&v| (v as f32 - 32768.0) / 32768.0)
                                .sum::<f32>()
                                / f.len() as f32
                        })
                        .collect();
                    cb(mono);
                },
                err_fn,
                None,
            )
        }
        _ => {
            ctx.events.log("Formato de micrófono no soportado", true);
            return;
        }
    };

    let Ok(stream) = stream else {
        ctx.events.log("No se pudo iniciar la grabación de audio", true);
        return;
    };

    if stream.play().is_err() {
        return;
    }

    ctx.pet.set_listening(true);
    *last_state.lock().unwrap() = (true, "Grabando…".to_string());
    emit_state(&ctx.events, true, "Grabando…");

    let start = Instant::now();
    while running.load(Ordering::SeqCst) && start.elapsed() < Duration::from_secs(MAX_RECORD_SECS as u64) {
        std::thread::sleep(Duration::from_millis(40));
    }

    drop(stream);
    ctx.pet.set_listening(false);
    ctx.events.send(UiEvent::VoiceLevel(0));

    if cancelled.load(Ordering::SeqCst) {
        *last_state.lock().unwrap() = (false, idle_status.clone());
        emit_state(&ctx.events, false, &idle_status);
        return;
    }

    let raw = samples.lock().unwrap().clone();
    if raw.len() < (src_rate as usize / 4) {
        *last_state.lock().unwrap() = (false, idle_status.clone());
        emit_state(&ctx.events, false, &idle_status);
        return;
    }

    // Descartar si el clip fue prácticamente silencio (ahorra tokens y evita alucinaciones 00:01...)
    let sum_sq: f64 = raw.iter().map(|&s| (s as f64) * (s as f64)).sum();
    let clip_rms = (sum_sq / raw.len() as f64).sqrt();
    if clip_rms < 0.004 {
        ctx.events.log("Audio en silencio descartado (0 tokens).", false);
        *last_state.lock().unwrap() = (false, idle_status.clone());
        emit_state(&ctx.events, false, &idle_status);
        return;
    }

    // Remuestrear a 16 kHz mono PCM16
    let step = (src_rate as f64) / (TARGET_SAMPLE_RATE as f64);
    let mut pcm16 = Vec::with_capacity((raw.len() as f64 / step) as usize + 4);
    let mut acc = 0.0f64;
    while (acc as usize) < raw.len() {
        let s = raw[acc as usize].clamp(-1.0, 1.0);
        pcm16.push((s * 32767.0) as i16);
        acc += step;
    }

    let wav = encode_wav_16k_mono(&pcm16);
    let cfg = (ctx.cfg)();

    *last_state.lock().unwrap() = (false, "Transcribiendo…".to_string());
    emit_state(&ctx.events, false, "Transcribiendo…");

    match transcribe_via_api(&cfg, &wav) {
        Ok(text) => {
            let trimmed = text.trim();
            if is_valid_transcript(trimmed) {
                ctx.events.log(format!("Voz oída: \"{trimmed}\""), false);
                (ctx.on_transcript)(trimmed.to_string());
            } else if !trimmed.is_empty() {
                ctx.events.log("Sin habla clara detectada.", false);
            }
            *last_state.lock().unwrap() = (false, idle_status.clone());
            emit_state(&ctx.events, false, &idle_status);
        }
        Err(err) => {
            ctx.events.log(format!("Error al transcribir voz: {err:#}"), true);
            *last_state.lock().unwrap() = (false, "Error al transcribir (ver logs)".to_string());
            emit_state(&ctx.events, false, "Error al transcribir (ver logs)");
        }
    }
}

fn is_valid_transcript(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() {
        return false;
    }
    let up = t.to_uppercase();
    if matches!(up.as_str(), "VACIO" | "VACÍO" | "SILENCIO" | "NADA" | "EMPTY") {
        return false;
    }
    // Filtrar alucinaciones de marcas de tiempo de Gemini (ej. "00:01 00:02 00:03...")
    let tokens: Vec<&str> = t.split_whitespace().collect();
    if !tokens.is_empty()
        && tokens
            .iter()
            .all(|tok| tok.contains(':') && tok.chars().all(|c| c.is_ascii_digit() || c == ':' || c == '.' || c == ','))
    {
        return false;
    }
    true
}

fn encode_wav_16k_mono(samples: &[i16]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let byte_rate = TARGET_SAMPLE_RATE * 2;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&TARGET_SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for &s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(((input.len() + 2) / 3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 0x3F) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(n & 0x3F) as usize] as char } else { '=' });
    }
    out
}

fn transcribe_via_api(cfg: &PetConfig, wav: &[u8]) -> anyhow::Result<String> {
    let api_key = cfg.api_key.trim();
    if api_key.is_empty() {
        anyhow::bail!("Falta API Key en Ajustes.");
    }

    let provider = cfg.provider.trim().to_lowercase();
    if provider == "openai" || provider == "groq" {
        let (url, model) = if provider == "groq" {
            ("https://api.groq.com/openai/v1/audio/transcriptions", "whisper-large-v3-turbo")
        } else {
            ("https://api.openai.com/v1/audio/transcriptions", "whisper-1")
        };
        let boundary = "----LightRGBVoiceBoundary7MA4YWxkTrZu0gW";
        let mut body = Vec::with_capacity(wav.len() + 512);
        body.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"model\"\r\n\r\n{model}\r\n").as_bytes(),
        );
        body.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"language\"\r\n\r\nes\r\n").as_bytes(),
        );
        body.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"voice.wav\"\r\nContent-Type: audio/wav\r\n\r\n").as_bytes(),
        );
        body.extend_from_slice(wav);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

        let resp = ureq::post(url)
            .set("Authorization", &format!("Bearer {api_key}"))
            .set("Content-Type", &format!("multipart/form-data; boundary={boundary}"))
            .timeout(Duration::from_secs(25))
            .send_bytes(&body)
            .map_err(|e| match e {
                ureq::Error::Status(code, r) => {
                    let b = r.into_string().unwrap_or_default();
                    anyhow::anyhow!("HTTP {code}: {b}")
                }
                other => anyhow::anyhow!("{other}"),
            })?;
        let val: serde_json::Value = resp.into_json()?;
        return Ok(val["text"].as_str().unwrap_or("").to_string());
    }

    // Usa el modelo de voz dedicado si está configurado, o el modelo principal (sin fallback oculto)
    let endpoint = if cfg.base_url.trim().is_empty() {
        "https://openrouter.ai/api/v1/chat/completions"
    } else {
        cfg.base_url.trim()
    };
    let model = if !cfg.stt_model.trim().is_empty() {
        cfg.stt_model.trim()
    } else {
        cfg.model.trim()
    };
    if model.is_empty() {
        anyhow::bail!("Falta el modelo de voz/IA en Ajustes.");
    }
    let b64 = base64_encode(wav);
    let mut payload = serde_json::json!({
        "model": model,
        "messages": [{
            "role": "user",
            "content": [
                { "type": "text", "text": "Transcribe literalmente el habla humana en español de este audio. Devuelve solo las palabras habladas, sin comillas ni marcas de tiempo. Si solo hay silencio o ruido sin palabras claras, responde exactamente: VACIO" },
                { "type": "input_audio", "input_audio": { "data": b64, "format": "wav" } }
            ]
        }],
        "temperature": 0.0,
        "max_tokens": 180
    });
    let forced = cfg.stt_provider_only.trim();
    if !forced.is_empty() {
        payload["provider"] = serde_json::json!({
            "only": [forced],
            "allow_fallbacks": false
        });
    }
    let resp = ureq::post(endpoint)
        .set("Authorization", &format!("Bearer {api_key}"))
        .set("Content-Type", "application/json")
        .set("HTTP-Referer", "https://github.com/eijikyun/light-rgb")
        .set("X-Title", "Light RGB")
        .timeout(Duration::from_secs(25))
        .send_json(payload)
        .map_err(|e| match e {
            ureq::Error::Status(code, r) => {
                let b = r.into_string().unwrap_or_default();
                anyhow::anyhow!("HTTP {code} ({model} puede no aceptar audio): {b}")
            }
            other => anyhow::anyhow!("{other}"),
        })?;
    let val: serde_json::Value = resp.into_json()?;
    Ok(val["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or("")
        .trim()
        .to_string())
}

/// Sintetiza voz mediante `/audio/speech` (OpenRouter / OpenAI compatible) y devuelve un data URL listo para reproducir (`mp3` o `pcm`→`wav`).
/// Pide el audio a la API y lo devuelve con su tipo MIME.
pub fn synthesize_tts(cfg: &PetConfig, text: &str) -> anyhow::Result<(Vec<u8>, &'static str)> {
    let api_key = cfg.api_key.trim();
    if api_key.is_empty() {
        anyhow::bail!("Falta API Key en Ajustes.");
    }
    let model = cfg.tts_model.trim();
    if model.is_empty() {
        anyhow::bail!("Falta el modelo de voz (TTS) en Ajustes.");
    }
    let text = text.trim();
    if text.is_empty() {
        anyhow::bail!("Texto vacío.");
    }

    let endpoint = if cfg.provider.trim().eq_ignore_ascii_case("openai") {
        "https://api.openai.com/v1/audio/speech".to_string()
    } else if cfg.base_url.contains("/chat/completions") {
        cfg.base_url.replace("/chat/completions", "/audio/speech")
    } else {
        "https://openrouter.ai/api/v1/audio/speech".to_string()
    };

    let prefer_pcm = model.to_lowercase().contains("heygen");
    let first_fmt = if prefer_pcm { "pcm" } else { "mp3" };

    let call = |fmt: &str| -> Result<(String, Vec<u8>), (bool, anyhow::Error)> {
        let mut payload = serde_json::json!({
            "model": model,
            "input": text,
            "response_format": fmt
        });
        let voice_id = cfg.tts_api_voice.trim();
        if !voice_id.is_empty() {
            payload["voice"] = serde_json::Value::String(voice_id.to_string());
        }
        let speed = cfg.tts_rate;
        if (speed - 1.0).abs() > 0.01 {
            payload["speed"] = serde_json::json!(speed.clamp(0.5, 2.0));
        }

        let resp = ureq::post(&endpoint)
            .set("Authorization", &format!("Bearer {api_key}"))
            .set("Content-Type", "application/json")
            .set("HTTP-Referer", "https://github.com/eijikyun/light-rgb")
            .set("X-Title", "Light RGB")
            .timeout(Duration::from_secs(25))
            .send_json(payload)
            .map_err(|e| match e {
                ureq::Error::Status(code, r) => {
                    let b = r.into_string().unwrap_or_default();
                    let retry_pcm = code == 400 && fmt == "mp3" && b.to_lowercase().contains("pcm");
                    (retry_pcm, anyhow::anyhow!("HTTP {code} TTS ({model}): {b}"))
                }
                other => (false, anyhow::anyhow!("Error TTS: {other}")),
            })?;

        use std::io::Read;
        let mut bytes = Vec::new();
        resp.into_reader()
            .read_to_end(&mut bytes)
            .map_err(|e| (false, anyhow::anyhow!("Error leyendo audio TTS: {e}")))?;
        Ok((fmt.to_string(), bytes))
    };

    let (used_fmt, bytes) = match call(first_fmt) {
        Ok(ok) => ok,
        Err((true, _)) => call("pcm").map_err(|(_, e)| e)?,
        Err((false, e)) => return Err(e),
    };

    if bytes.is_empty() {
        anyhow::bail!("La API devolvió un audio vacío.");
    }

    if used_fmt == "pcm" {
        Ok((wrap_pcm16_mono_wav(&bytes, 44_100), "audio/wav"))
    } else {
        Ok((bytes, "audio/mpeg"))
    }
}

fn wrap_pcm16_mono_wav(pcm_bytes: &[u8], sample_rate: u32) -> Vec<u8> {
    let data_len = pcm_bytes.len() as u32;
    let byte_rate = sample_rate * 2;
    let mut out = Vec::with_capacity(44 + pcm_bytes.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.extend_from_slice(pcm_bytes);
    out
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn toda_tecla_asignable_se_vuelve_a_leer_igual() {
        for vk in 0x08..=0xFE {
            let name = hotkey_name(vk, true, false, true);
            assert_eq!(parse_hotkey(&name), (true, false, true, vk), "{name}");
        }
    }
}
