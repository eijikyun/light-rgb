use crate::config::PetConfig;
use crate::pet::PetController;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

const LISTEN_SILENCE_TIMEOUT: Duration = Duration::from_secs(3);

struct VoiceTask {
    stop_flag: Arc<AtomicBool>,
    meter_handle: JoinHandle<()>,
    stt_handle: JoinHandle<()>,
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

        let app_m = app.clone();
        let cfg_m = cfg_getter.clone();
        let flag_m = flag.clone();
        let meter_handle = std::thread::spawn(move || {
            #[cfg(windows)]
            if let Err(err) = run_meter_loop(app_m, cfg_m, flag_m) {
                eprintln!("[Voice meter error] {err:#}");
            }
            #[cfg(not(windows))]
            let _ = (app_m, cfg_m, flag_m);
        });

        let flag_s = flag.clone();
        let stt_handle = std::thread::spawn(move || {
            #[cfg(windows)]
            if let Err(err) = run_winrt_speech_loop(app.clone(), pet, cfg_getter, flag_s) {
                eprintln!("[Voice WinRT error] {err:#}");
                let _ = app.emit(
                    "voice-log",
                    serde_json::json!({
                        "message": format!("Error en reconocimiento de voz local: {err:#}"),
                        "isError": true
                    }),
                );
                let _ = app.emit(
                    "voice-state",
                    serde_json::json!({
                        "listening": false,
                        "active": false,
                        "status": "Error de voz (ver logs)"
                    }),
                );
            }
            #[cfg(not(windows))]
            let _ = (app, pet, cfg_getter, flag_s);
        });

        *self.task.lock().unwrap() = Some(VoiceTask {
            stop_flag: flag,
            meter_handle,
            stt_handle,
        });
    }

    pub fn stop(&self) {
        let taken = self.task.lock().unwrap().take();
        if let Some(task) = taken {
            task.stop_flag.store(false, Ordering::SeqCst);
            let _ = task.meter_handle.join();
            let _ = task.stt_handle.join();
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

/// Hilo ligero solo para la barra de nivel RMS del micrófono elegido (sin enviar nada a ninguna API).
#[cfg(windows)]
fn run_meter_loop(
    app: AppHandle,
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
            .and_then(|mut it| it.find(|d| d.name().map(|n| n == desired).unwrap_or(false)))
            .or_else(|| host.default_input_device())
    } else {
        host.default_input_device()
    }
    .ok_or_else(|| anyhow::anyhow!("No se encontró micrófono"))?;

    let active_dev_name = device.name().unwrap_or_else(|_| "Predeterminado".to_string());
    let supported = device.default_input_config()?;
    let sample_format = supported.sample_format();
    let stream_cfg: cpal::StreamConfig = supported.into();

    let last_emit = Arc::new(Mutex::new(Instant::now()));
    let emit_level = {
        let app = app.clone();
        let last_emit = last_emit.clone();
        move |rms: f32| {
            let mut t = last_emit.lock().unwrap();
            if t.elapsed() < Duration::from_millis(120) {
                return;
            }
            *t = Instant::now();
            drop(t);
            let level = ((rms / 0.08).clamp(0.0, 1.0) * 100.0).round() as u32;
            let _ = app.emit(
                "voice-level",
                serde_json::json!({
                    "level": level,
                    "speaking": rms >= 0.016,
                }),
            );
        }
    };

    let err_fn = |err| eprintln!("[Voice meter stream] {err}");
    let stream = match sample_format {
        SampleFormat::F32 => {
            let cb = emit_level.clone();
            device.build_input_stream(
                &stream_cfg,
                move |data: &[f32], _| {
                    if data.is_empty() {
                        return;
                    }
                    let sum: f32 = data.iter().map(|s| s * s).sum();
                    cb((sum / data.len() as f32).sqrt());
                },
                err_fn,
                None,
            )?
        }
        SampleFormat::I16 => {
            let cb = emit_level.clone();
            device.build_input_stream(
                &stream_cfg,
                move |data: &[i16], _| {
                    if data.is_empty() {
                        return;
                    }
                    let sum: f32 = data
                        .iter()
                        .map(|&s| {
                            let f = s as f32 / 32768.0;
                            f * f
                        })
                        .sum();
                    cb((sum / data.len() as f32).sqrt());
                },
                err_fn,
                None,
            )?
        }
        SampleFormat::U16 => {
            let cb = emit_level.clone();
            device.build_input_stream(
                &stream_cfg,
                move |data: &[u16], _| {
                    if data.is_empty() {
                        return;
                    }
                    let sum: f32 = data
                        .iter()
                        .map(|&s| {
                            let f = (s as f32 - 32768.0) / 32768.0;
                            f * f
                        })
                        .sum();
                    cb((sum / data.len() as f32).sqrt());
                },
                err_fn,
                None,
            )?
        }
        other => anyhow::bail!("Formato de audio no soportado: {other:?}"),
    };

    stream.play()?;
    let _ = app.emit(
        "voice-log",
        serde_json::json!({
            "message": format!("Micrófono activo (0 tokens en espera): {active_dev_name}"),
            "isError": false
        }),
    );

    while running.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(120));
    }
    drop(stream);
    let _ = app.emit("voice-level", serde_json::json!({ "level": 0, "speaking": false }));
    Ok(())
}

/// Reconocimiento de voz nativo de Windows (WinRT SpeechRecognizer) dentro de `lcd-rgb-ctl.exe`.
/// - 0 tokens de API para detectar el nombre de la mascota y transcribir la pregunta.
/// - Solo envía el texto final al modelo de IA elegido por el usuario (sin fallback a Gemini).
#[cfg(windows)]
fn run_winrt_speech_loop(
    app: AppHandle,
    pet: Arc<PetController>,
    cfg_getter: Arc<dyn Fn() -> PetConfig + Send + Sync>,
    running: Arc<AtomicBool>,
) -> anyhow::Result<()> {
    use windows::core::HSTRING;
    use windows::Globalization::Language;
    use windows::Media::SpeechRecognition::{
        SpeechRecognitionResultStatus, SpeechRecognizer, SpeechRecognizerTimeouts,
    };
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }

    let result = (|| -> anyhow::Result<()> {
        let lang = Language::CreateLanguage(&HSTRING::from("es-MX")).ok();
        let recognizer = match lang {
            Some(ref l) => SpeechRecognizer::Create(l)
                .or_else(|_| SpeechRecognizer::new())?,
            None => SpeechRecognizer::new()?,
        };

        // Timeouts cortos para respuesta rápida y cierre a los 3s de silencio
        if let Ok(timeouts) = recognizer.Timeouts() {
            let _ = timeouts.SetInitialSilenceTimeout(Duration::from_secs(3).into());
            let _ = timeouts.SetEndSilenceTimeout(Duration::from_millis(1100).into());
            let _ = timeouts.SetBabbleTimeout(Duration::from_secs(8).into());
            let _: SpeechRecognizerTimeouts = timeouts;
        }

        let compile_op = recognizer.CompileConstraintsAsync()?;
        let _ = compile_op.join()?;

        let _ = app.emit(
            "voice-state",
            serde_json::json!({
                "listening": false,
                "active": true,
                "status": "Escuchando nombre (0 tokens)…"
            }),
        );

        let mut active_listening = false;
        let mut listen_deadline: Option<Instant> = None;

        while running.load(Ordering::SeqCst) {
            if active_listening {
                if let Some(dl) = listen_deadline {
                    if Instant::now() >= dl {
                        active_listening = false;
                        listen_deadline = None;
                        pet.set_listening(false);
                        let _ = app.emit(
                            "voice-state",
                            serde_json::json!({
                                "listening": false,
                                "active": true,
                                "status": "Escuchando nombre (0 tokens)…"
                            }),
                        );
                    }
                }
            }

            let op = match recognizer.RecognizeAsync() {
                Ok(o) => o,
                Err(err) => {
                    return Err(anyhow::anyhow!("RecognizeAsync error: {err}"));
                }
            };

            let rec = match op.join() {
                Ok(r) => r,
                Err(_) => {
                    std::thread::sleep(Duration::from_millis(150));
                    continue;
                }
            };

            if !running.load(Ordering::SeqCst) {
                break;
            }

            let status = rec.Status().unwrap_or(SpeechRecognitionResultStatus::Unknown);
            if status != SpeechRecognitionResultStatus::Success {
                continue;
            }

            let text = rec.Text().map(|h| h.to_string()).unwrap_or_default();
            let text = text.trim();
            if text.is_empty() {
                if active_listening {
                    active_listening = false;
                    listen_deadline = None;
                    pet.set_listening(false);
                    let _ = app.emit(
                        "voice-state",
                        serde_json::json!({
                            "listening": false,
                            "active": true,
                            "status": "Escuchando nombre (0 tokens)…"
                        }),
                    );
                }
                continue;
            }

            let _ = app.emit("voice-heard", serde_json::json!({ "text": text }));

            let cfg = cfg_getter();
            let active_pet_name = cfg
                .pets
                .iter()
                .find(|p| p.id == cfg.pet_id)
                .map(|p| p.name.clone())
                .unwrap_or_else(|| "Gatito".to_string());
            let wake = active_pet_name.trim().to_lowercase();
            let lower = text.to_lowercase();

            if active_listening {
                active_listening = false;
                listen_deadline = None;
                pet.set_listening(false);
                let _ = app.emit(
                    "voice-state",
                    serde_json::json!({
                        "listening": false,
                        "active": true,
                        "status": "Enviado"
                    }),
                );
                let _ = app.emit("voice-transcript", serde_json::json!({ "text": text }));
            } else if !wake.is_empty() && lower.contains(&wake) {
                let after = extract_after_wake(text, &active_pet_name);
                if !after.is_empty() {
                    pet.set_listening(false);
                    let _ = app.emit(
                        "voice-state",
                        serde_json::json!({
                            "listening": false,
                            "active": true,
                            "status": "Enviado"
                        }),
                    );
                    let _ = app.emit("voice-transcript", serde_json::json!({ "text": after }));
                } else {
                    active_listening = true;
                    listen_deadline = Some(Instant::now() + LISTEN_SILENCE_TIMEOUT);
                    pet.set_listening(true);
                    let _ = app.emit(
                        "voice-state",
                        serde_json::json!({
                            "listening": true,
                            "active": true,
                            "status": "Te escucho…"
                        }),
                    );
                }
            }
        }

        let _ = recognizer.Close();
        pet.set_listening(false);
        let _ = app.emit(
            "voice-state",
            serde_json::json!({
                "listening": false,
                "active": false,
                "status": "Inactivo"
            }),
        );
        Ok(())
    })();

    unsafe {
        CoUninitialize();
    }
    result
}

fn extract_after_wake(text: &str, wake: &str) -> String {
    let lower_text = text.to_lowercase();
    let lower_wake = wake.trim().to_lowercase();
    if let Some(pos) = lower_text.find(&lower_wake) {
        let after_idx = pos + lower_wake.len();
        if let Some(slice) = text.get(after_idx..) {
            return slice
                .trim_start_matches(|c: char| {
                    c.is_whitespace() || matches!(c, ',' | ':' | ';' | '.')
                })
                .trim()
                .to_string();
        }
    }
    String::new()
}
