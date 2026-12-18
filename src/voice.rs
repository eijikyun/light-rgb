use crate::config::PetConfig;
use crate::pet::PetController;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

const TARGET_SAMPLE_RATE: u32 = 16_000;
const VAD_RMS_THRESHOLD: f32 = 0.016;
const MIN_SPEECH_MS: usize = 380;
const MAX_CLIP_SECS: usize = 12;
const END_SILENCE_MS: u64 = 1_100;
const LISTEN_SILENCE_TIMEOUT: Duration = Duration::from_secs(3);

struct VoiceTask {
    stop_flag: Arc<AtomicBool>,
    handle: JoinHandle<()>,
}

pub struct VoiceController {
    task: Mutex<Option<VoiceTask>>,
}

impl VoiceController {
    pub fn new() -> Self {
        Self {
            task: Mutex::new(None),
        }
    }

    pub fn start(
        &self,
        app: AppHandle,
        pet: Arc<PetController>,
        cfg_getter: Arc<dyn Fn() -> PetConfig + Send + Sync>,
    ) {
        self.stop();
        let flag = Arc::new(AtomicBool::new(true));
        let flag_clone = flag.clone();
        let handle = std::thread::spawn(move || {
            #[cfg(windows)]
            if let Err(err) = run_capture_loop(app, pet, cfg_getter, flag_clone) {
                eprintln!("[Voice error] {err:#}");
            }
            #[cfg(not(windows))]
            let _ = (app, pet, cfg_getter, flag_clone);
        });
        *self.task.lock().unwrap() = Some(VoiceTask {
            stop_flag: flag,
            handle,
        });
    }

    pub fn stop(&self) {
        let taken = self.task.lock().unwrap().take();
        if let Some(task) = taken {
            task.stop_flag.store(false, Ordering::SeqCst);
            let _ = task.handle.join();
        }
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

#[cfg(windows)]
fn run_capture_loop(
    app: AppHandle,
    pet: Arc<PetController>,
    cfg_getter: Arc<dyn Fn() -> PetConfig + Send + Sync>,
    running: Arc<AtomicBool>,
) -> anyhow::Result<()> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::SampleFormat;

    let host = cpal::default_host();
    let desired = cfg_getter().mic_device.trim().to_string();
    let device = if !desired.is_empty() {
        host.input_devices()
            .ok()
            .and_then(|mut it| {
                it.find(|d| d.name().map(|n| n == desired).unwrap_or(false))
            })
            .or_else(|| host.default_input_device())
    } else {
        host.default_input_device()
    }
    .ok_or_else(|| anyhow::anyhow!("No se encontró micrófono"))?;
    let active_dev_name = device.name().unwrap_or_else(|_| "Predeterminado".to_string());
    let supported = device.default_input_config()?;
    let src_rate = supported.sample_rate().0;
    let channels = supported.channels() as usize;
    let sample_format = supported.sample_format();
    let stream_cfg: cpal::StreamConfig = supported.into();

    let (tx, rx) = mpsc::sync_channel::<Vec<f32>>(64);

    let err_fn = |err| eprintln!("[Voice stream error] {err}");
    let stream = match sample_format {
        SampleFormat::F32 => {
            let tx = tx.clone();
            device.build_input_stream(
                &stream_cfg,
                move |data: &[f32], _| {
                    let mono = to_mono_f32(data, channels);
                    let _ = tx.try_send(mono);
                },
                err_fn,
                None,
            )?
        }
        SampleFormat::I16 => {
            let tx = tx.clone();
            device.build_input_stream(
                &stream_cfg,
                move |data: &[i16], _| {
                    let mono = to_mono_i16(data, channels);
                    let _ = tx.try_send(mono);
                },
                err_fn,
                None,
            )?
        }
        SampleFormat::U16 => {
            let tx = tx.clone();
            device.build_input_stream(
                &stream_cfg,
                move |data: &[u16], _| {
                    let mono = to_mono_u16(data, channels);
                    let _ = tx.try_send(mono);
                },
                err_fn,
                None,
            )?
        }
        other => anyhow::bail!("Formato de audio no soportado: {other:?}"),
    };

    stream.play()?;
    eprintln!("[Voice] Captura nativa iniciada: {active_dev_name} ({src_rate} Hz, {channels} ch)");
    let _ = app.emit(
        "voice-log",
        serde_json::json!({
            "message": format!("Micrófono activo: {active_dev_name}"),
            "isError": false
        }),
    );
    let _ = app.emit(
        "voice-state",
        serde_json::json!({ "listening": false, "active": true, "status": "Escuchando nombre…" }),
    );

    let pre_roll_cap = (TARGET_SAMPLE_RATE as usize) / 4; // 250ms
    let min_samples = (TARGET_SAMPLE_RATE as usize * MIN_SPEECH_MS) / 1000;
    let max_samples = (TARGET_SAMPLE_RATE as usize) * MAX_CLIP_SECS;

    let mut pre_roll: VecDeque<i16> = VecDeque::with_capacity(pre_roll_cap);
    let mut clip: Vec<i16> = Vec::new();
    let mut in_speech = false;
    let mut last_voice_at = Instant::now();
    let mut resample_acc: f64 = 0.0;
    let step = (src_rate as f64) / (TARGET_SAMPLE_RATE as f64);

    let mut active_listening = false;
    let mut listen_deadline: Option<Instant> = None;
    let mut last_level_emit = Instant::now();

    while running.load(Ordering::SeqCst) {
        // Expirar modo escucha tras 3s de silencio
        if active_listening {
            if let Some(dl) = listen_deadline {
                if !in_speech && Instant::now() >= dl {
                    active_listening = false;
                    listen_deadline = None;
                    pet.set_listening(false);
                    let _ = app.emit("voice-state", serde_json::json!({ "listening": false }));
                }
            }
        }

        match rx.recv_timeout(Duration::from_millis(120)) {
            Ok(chunk) => {
                // Calcular energía RMS del chunk
                let rms = if chunk.is_empty() {
                    0.0
                } else {
                    let sum: f32 = chunk.iter().map(|s| s * s).sum();
                    (sum / chunk.len() as f32).sqrt()
                };

                // Remuestrear a 16 kHz mono PCM16
                let mut pcm16 = Vec::with_capacity(chunk.len() / 2 + 2);
                while (resample_acc as usize) < chunk.len() {
                    let s = chunk[resample_acc as usize].clamp(-1.0, 1.0);
                    pcm16.push((s * 32767.0) as i16);
                    resample_acc += step;
                }
                resample_acc -= chunk.len() as f64;
                if resample_acc < 0.0 {
                    resample_acc = 0.0;
                }

                let is_voice = rms >= VAD_RMS_THRESHOLD;
                if last_level_emit.elapsed() >= Duration::from_millis(120) {
                    last_level_emit = Instant::now();
                    let level = ((rms / 0.08).clamp(0.0, 1.0) * 100.0).round() as u32;
                    let _ = app.emit(
                        "voice-level",
                        serde_json::json!({
                            "level": level,
                            "speaking": is_voice || in_speech,
                            "listening": active_listening,
                        }),
                    );
                }
                if is_voice {
                    last_voice_at = Instant::now();
                    if active_listening {
                        listen_deadline = Some(Instant::now() + LISTEN_SILENCE_TIMEOUT);
                    }
                    if !in_speech {
                        in_speech = true;
                        clip.clear();
                        clip.extend(pre_roll.iter().copied());
                    }
                }

                if in_speech {
                    clip.extend_from_slice(&pcm16);
                    let silence_done = last_voice_at.elapsed() >= Duration::from_millis(END_SILENCE_MS);
                    let clip_full = clip.len() >= max_samples;
                    if silence_done || clip_full {
                        in_speech = false;
                        if clip.len() >= min_samples {
                            let wav = encode_wav_16k_mono(&clip);
                            let cfg = cfg_getter();
                            if cfg.api_key.trim().is_empty() {
                                let _ = app.emit(
                                    "voice-state",
                                    serde_json::json!({ "listening": false, "active": true, "status": "Falta API Key en Ajustes" }),
                                );
                                clip.clear();
                                continue;
                            }
                            let _ = app.emit(
                                "voice-state",
                                serde_json::json!({ "listening": active_listening, "active": true, "status": "Transcribiendo…" }),
                            );
                            let active_pet_name = cfg
                                .pets
                                .iter()
                                .find(|p| p.id == cfg.pet_id)
                                .map(|p| p.name.clone())
                                .unwrap_or_else(|| "Gatito".to_string());

                            match transcribe_via_api(&cfg, &wav) {
                                Ok(raw_text) => {
                                    let text = raw_text.trim();
                                    if !text.is_empty() {
                                        let _ = app.emit(
                                            "voice-heard",
                                            serde_json::json!({ "text": text }),
                                        );
                                        let lower = text.to_lowercase();
                                        let wake = active_pet_name.trim().to_lowercase();
                                        if active_listening {
                                            active_listening = false;
                                            listen_deadline = None;
                                            pet.set_listening(false);
                                            let _ = app.emit(
                                                "voice-state",
                                                serde_json::json!({ "listening": false, "active": true, "status": "Enviado" }),
                                            );
                                            let _ = app.emit(
                                                "voice-transcript",
                                                serde_json::json!({ "text": text }),
                                            );
                                        } else if !wake.is_empty() && lower.contains(&wake) {
                                            let after = extract_after_wake(text, &active_pet_name);
                                            if !after.is_empty() {
                                                pet.set_listening(false);
                                                let _ = app.emit(
                                                    "voice-state",
                                                    serde_json::json!({ "listening": false, "active": true, "status": "Enviado" }),
                                                );
                                                let _ = app.emit(
                                                    "voice-transcript",
                                                    serde_json::json!({ "text": after }),
                                                );
                                            } else {
                                                active_listening = true;
                                                listen_deadline =
                                                    Some(Instant::now() + LISTEN_SILENCE_TIMEOUT);
                                                pet.set_listening(true);
                                                let _ = app.emit(
                                                    "voice-state",
                                                    serde_json::json!({ "listening": true, "active": true, "status": "Te escucho…" }),
                                                );
                                            }
                                        } else {
                                            let _ = app.emit(
                                                "voice-state",
                                                serde_json::json!({ "listening": false, "active": true, "status": "Escuchando nombre…" }),
                                            );
                                        }
                                    } else if active_listening {
                                        active_listening = false;
                                        listen_deadline = None;
                                        pet.set_listening(false);
                                        let _ = app.emit(
                                            "voice-state",
                                            serde_json::json!({ "listening": false, "active": true, "status": "Escuchando nombre…" }),
                                        );
                                    } else {
                                        let _ = app.emit(
                                            "voice-state",
                                            serde_json::json!({ "listening": false, "active": true, "status": "Escuchando nombre…" }),
                                        );
                                    }
                                }
                                Err(err) => {
                                    eprintln!("[Voice transcribe error] {err:#}");
                                    let _ = app.emit(
                                        "voice-log",
                                        serde_json::json!({
                                            "message": format!("Error al transcribir voz: {err:#}"),
                                            "isError": true
                                        }),
                                    );
                                    let _ = app.emit(
                                        "voice-state",
                                        serde_json::json!({ "listening": active_listening, "active": true, "status": "Error al transcribir (ver logs)" }),
                                    );
                                }
                            }
                        }
                        clip.clear();
                    }
                } else {
                    for s in pcm16 {
                        if pre_roll.len() >= pre_roll_cap {
                            pre_roll.pop_front();
                        }
                        pre_roll.push_back(s);
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }

    drop(stream);
    pet.set_listening(false);
    let _ = app.emit(
        "voice-state",
        serde_json::json!({ "listening": false, "active": false, "status": "Inactivo" }),
    );
    eprintln!("[Voice] Captura nativa detenida");
    Ok(())
}

fn to_mono_f32(data: &[f32], channels: usize) -> Vec<f32> {
    if channels <= 1 {
        return data.to_vec();
    }
    data.chunks(channels)
        .map(|f| f.iter().copied().sum::<f32>() / f.len() as f32)
        .collect()
}

fn to_mono_i16(data: &[i16], channels: usize) -> Vec<f32> {
    let ch = channels.max(1);
    data.chunks(ch)
        .map(|f| f.iter().map(|&v| v as f32 / 32768.0).sum::<f32>() / f.len() as f32)
        .collect()
}

fn to_mono_u16(data: &[u16], channels: usize) -> Vec<f32> {
    let ch = channels.max(1);
    data.chunks(ch)
        .map(|f| {
            f.iter()
                .map(|&v| (v as f32 - 32768.0) / 32768.0)
                .sum::<f32>()
                / f.len() as f32
        })
        .collect()
}

fn extract_after_wake(text: &str, wake: &str) -> String {
    let lower_text = text.to_lowercase();
    let lower_wake = wake.trim().to_lowercase();
    if let Some(pos) = lower_text.find(&lower_wake) {
        let after_idx = pos + lower_wake.len();
        if let Some(slice) = text.get(after_idx..) {
            return slice
                .trim_start_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ':' | ';' | '.'))
                .trim()
                .to_string();
        }
    }
    String::new()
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
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&TARGET_SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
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
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn transcribe_via_api(cfg: &PetConfig, wav: &[u8]) -> anyhow::Result<String> {
    let api_key = cfg.api_key.trim();
    if api_key.is_empty() {
        anyhow::bail!("Falta API Key para transcribir voz");
    }

    let provider = cfg.provider.trim().to_lowercase();

    // OpenAI / Groq Whisper multipart
    if provider == "openai" || provider == "groq" {
        let (url, model) = if provider == "groq" {
            (
                "https://api.groq.com/openai/v1/audio/transcriptions",
                "whisper-large-v3-turbo",
            )
        } else {
            (
                "https://api.openai.com/v1/audio/transcriptions",
                "whisper-1",
            )
        };
        let boundary = "----LightRGBVoiceBoundary7MA4YWxkTrZu0gW";
        let mut body = Vec::with_capacity(wav.len() + 512);
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"model\"\r\n\r\n{model}\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"language\"\r\n\r\nes\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"voice.wav\"\r\nContent-Type: audio/wav\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(wav);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

        let resp = ureq::post(url)
            .set("Authorization", &format!("Bearer {api_key}"))
            .set(
                "Content-Type",
                &format!("multipart/form-data; boundary={boundary}"),
            )
            .timeout(Duration::from_secs(20))
            .send_bytes(&body)
            .map_err(|e| match e {
                ureq::Error::Status(code, r) => {
                    let body = r.into_string().unwrap_or_default();
                    anyhow::anyhow!("HTTP {code} ({url}): {body}")
                }
                other => anyhow::anyhow!("API Whisper error: {other}"),
            })?;
        let val: serde_json::Value = resp.into_json()?;
        return Ok(val["text"].as_str().unwrap_or("").to_string());
    }

    // OpenRouter / Gemini / compatibles con input_audio base64
    let endpoint = if cfg.base_url.trim().is_empty() {
        "https://openrouter.ai/api/v1/chat/completions"
    } else {
        cfg.base_url.trim()
    };
    let model = if provider == "openrouter" {
        let m = cfg.model.trim();
        let ml = m.to_lowercase();
        if ml.contains("gemini") || ml.contains("audio") || ml.contains("voxtral") {
            m
        } else {
            // Los modelos solo texto (ej. DeepSeek) no aceptan input_audio en OpenRouter
            "google/gemini-2.0-flash-001"
        }
    } else if cfg.model.trim().is_empty() {
        "google/gemini-2.0-flash-001"
    } else {
        cfg.model.trim()
    };
    let b64 = base64_encode(wav);
    let payload = serde_json::json!({
        "model": model,
        "messages": [{
            "role": "user",
            "content": [
                {
                    "type": "text",
                    "text": "Transcribe literalmente lo que dice el audio en español. Devuelve solo el texto transcrito, sin comillas ni explicaciones. Si no se escucha habla clara o solo hay ruido, devuelve una cadena vacía."
                },
                {
                    "type": "input_audio",
                    "input_audio": {
                        "data": b64,
                        "format": "wav"
                    }
                }
            ]
        }],
        "temperature": 0.0,
        "max_tokens": 120
    });

    let resp = ureq::post(endpoint)
        .set("Authorization", &format!("Bearer {api_key}"))
        .set("Content-Type", "application/json")
        .set("HTTP-Referer", "https://github.com/eijikyun/light-rgb")
        .set("X-Title", "Light RGB")
        .timeout(Duration::from_secs(20))
        .send_json(payload)
        .map_err(|e| match e {
            ureq::Error::Status(code, r) => {
                let body = r.into_string().unwrap_or_default();
                anyhow::anyhow!("HTTP {code} ({model}): {body}")
            }
            other => anyhow::anyhow!("API audio error: {other}"),
        })?;
    let val: serde_json::Value = resp.into_json()?;
    let txt = val["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or("")
        .trim()
        .to_string();
    Ok(txt)
}
