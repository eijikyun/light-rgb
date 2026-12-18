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
    last_state: Arc<Mutex<(bool, String)>>,
}

impl VoiceController {
    pub fn new() -> Self {
        Self {
            task: Mutex::new(None),
            last_state: Arc::new(Mutex::new((false, "Inactivo".to_string()))),
        }
    }

    pub fn emit_current_state(&self, app: &AppHandle) {
        let (listening, status) = self.last_state.lock().unwrap().clone();
        emit_state(app, listening, self.is_running(), &status);
    }

    pub fn is_running(&self) -> bool {
        self.task
            .lock()
            .unwrap()
            .as_ref()
            .map(|t| !t.stt_handle.is_finished())
            .unwrap_or(false)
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
        let last_state = self.last_state.clone();
        *last_state.lock().unwrap() = (false, "Iniciando…".to_string());
        let stt_handle = std::thread::spawn(move || {
            #[cfg(windows)]
            if let Err(err) = run_helper_speech_loop(app.clone(), pet, cfg_getter, flag_s, last_state.clone()) {
                eprintln!("[Voice helper error] {err:#}");
                *last_state.lock().unwrap() = (false, "Error de voz (ver logs)".to_string());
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


/// Lanza `light-rgb-voice.exe` SIN privilegios de administrador usando el token del
/// explorador de Windows (el reconocedor de voz de Windows falla en procesos elevados).
#[cfg(windows)]
fn spawn_unelevated(exe: &std::path::Path, args: &str) -> anyhow::Result<()> {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{
        DuplicateTokenEx, SecurityImpersonation, TOKEN_ACCESS_MASK, TOKEN_ADJUST_DEFAULT,
        TOKEN_ADJUST_SESSIONID, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_QUERY, TokenPrimary,
    };
    use windows::Win32::System::Threading::{
        CREATE_NO_WINDOW, CREATE_PROCESS_LOGON_FLAGS, CreateProcessWithTokenW, OpenProcess,
        OpenProcessToken, PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, STARTUPINFOW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};
    use windows::core::{PCWSTR, PWSTR};

    unsafe {
        let shell = GetShellWindow();
        if shell.0.is_null() {
            anyhow::bail!("No se encontró el escritorio de Windows");
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(shell, Some(&mut pid));
        if pid == 0 {
            anyhow::bail!("No se pudo obtener el proceso del escritorio");
        }

        let hproc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)?;
        let mut shell_token = HANDLE::default();
        let r = OpenProcessToken(hproc, TOKEN_DUPLICATE, &mut shell_token);
        let _ = CloseHandle(hproc);
        r?;

        let mut primary = HANDLE::default();
        let access = TOKEN_ACCESS_MASK(
            TOKEN_QUERY.0
                | TOKEN_ASSIGN_PRIMARY.0
                | TOKEN_DUPLICATE.0
                | TOKEN_ADJUST_DEFAULT.0
                | TOKEN_ADJUST_SESSIONID.0,
        );
        let r = DuplicateTokenEx(
            shell_token,
            access,
            None,
            SecurityImpersonation,
            TokenPrimary,
            &mut primary,
        );
        let _ = CloseHandle(shell_token);
        r?;

        let mut desktop: Vec<u16> = "winsta0\\default\0".encode_utf16().collect();
        let si = STARTUPINFOW {
            cb: std::mem::size_of::<STARTUPINFOW>() as u32,
            lpDesktop: PWSTR(desktop.as_mut_ptr()),
            ..Default::default()
        };
        let mut pi = PROCESS_INFORMATION::default();
        let cmd = format!("\"{}\" {}", exe.display(), args);
        let mut wide: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();

        let r = CreateProcessWithTokenW(
            primary,
            CREATE_PROCESS_LOGON_FLAGS(0),
            PCWSTR::null(),
            Some(PWSTR(wide.as_mut_ptr())),
            CREATE_NO_WINDOW,
            None,
            PCWSTR::null(),
            &si,
            &mut pi,
        );
        let _ = CloseHandle(primary);
        r?;
        let _ = CloseHandle(pi.hThread);
        let _ = CloseHandle(pi.hProcess);
    }
    Ok(())
}

fn emit_state(app: &AppHandle, listening: bool, active: bool, status: &str) {
    let _ = app.emit(
        "voice-state",
        serde_json::json!({ "listening": listening, "active": active, "status": status }),
    );
}

/// Reconocimiento de voz local de Windows a través del proceso auxiliar sin privilegios.
/// - 0 tokens de API para detectar el nombre de la mascota y transcribir la pregunta.
/// - Solo se envía el texto final al modelo de IA elegido por el usuario.
#[cfg(windows)]
fn run_helper_speech_loop(
    app: AppHandle,
    pet: Arc<PetController>,
    cfg_getter: Arc<dyn Fn() -> PetConfig + Send + Sync>,
    running: Arc<AtomicBool>,
    last_state: Arc<Mutex<(bool, String)>>,
) -> anyhow::Result<()> {
    use std::io::{BufRead, BufReader, ErrorKind};
    use std::net::{Shutdown, TcpListener};
    use std::os::windows::process::CommandExt;

    const IDLE_STATUS: &str = "Escuchando nombre (0 tokens)…";

    let exe = std::env::current_exe()?.with_file_name("light-rgb-voice.exe");
    if !exe.exists() {
        anyhow::bail!("Falta light-rgb-voice.exe junto a la aplicación");
    }

    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    listener.set_nonblocking(true)?;
    let args = format!("{port} es-MX");

    if let Err(err) = spawn_unelevated(&exe, &args) {
        let _ = app.emit(
            "voice-log",
            serde_json::json!({
                "message": format!("No se pudo iniciar la voz sin privilegios ({err:#}), probando modo directo"),
                "isError": true
            }),
        );
        std::process::Command::new(&exe)
            .args([port.to_string(), "es-MX".to_string()])
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .spawn()?;
    }

    // Esperar a que el helper se conecte
    let deadline = Instant::now() + Duration::from_secs(10);
    let stream = loop {
        if !running.load(Ordering::SeqCst) {
            return Ok(());
        }
        match listener.accept() {
            Ok((s, _)) => break s,
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                if Instant::now() > deadline {
                    anyhow::bail!("El proceso de voz no respondió");
                }
                std::thread::sleep(Duration::from_millis(80));
            }
            Err(e) => return Err(e.into()),
        }
    };
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_millis(200)))?;
    let mut reader = BufReader::new(stream.try_clone()?);

    let mut line = String::new();
    let mut active_listening = false;
    let mut listen_deadline: Option<Instant> = None;
    let mut outcome: anyhow::Result<()> = Ok(());

    while running.load(Ordering::SeqCst) {
        if active_listening {
            if let Some(dl) = listen_deadline {
                if Instant::now() >= dl {
                    active_listening = false;
                    listen_deadline = None;
                    pet.set_listening(false);
                    *last_state.lock().unwrap() = (false, IDLE_STATUS.to_string());
                    emit_state(&app, false, true, IDLE_STATUS);
                }
            }
        }

        match reader.read_line(&mut line) {
            Ok(0) => {
                outcome = Err(anyhow::anyhow!("El proceso de voz se cerró"));
                break;
            }
            Ok(_) => {}
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => continue,
            Err(e) => {
                outcome = Err(e.into());
                break;
            }
        }

        let msg = std::mem::take(&mut line);
        let msg = msg.trim_end_matches(['\r', '\n']);
        let (kind, text) = msg.split_once('\t').unwrap_or((msg, ""));
        let text = text.trim();

        match kind {
            "READY" => {
                let _ = app.emit(
                    "voice-log",
                    serde_json::json!({
                        "message": "Reconocimiento de voz local listo (es-MX, 0 tokens)",
                        "isError": false
                    }),
                );
                *last_state.lock().unwrap() = (false, IDLE_STATUS.to_string());
                emit_state(&app, false, true, IDLE_STATUS);
            }
            "ERR" => {
                outcome = Err(anyhow::anyhow!("{text}"));
                break;
            }
            "STATUS" if !text.is_empty() && !text.contains("TimeoutExceeded") => {
                let _ = app.emit(
                    "voice-log",
                    serde_json::json!({
                        "message": format!("Estado voz Windows: {text}"),
                        "isError": true
                    }),
                );
            }
            "TEXT" if !text.is_empty() => {
                let _ = app.emit("voice-heard", serde_json::json!({ "text": text }));
                let _ = app.emit(
                    "voice-log",
                    serde_json::json!({
                        "message": format!("Voz oída: \"{text}\""),
                        "isError": false
                    }),
                );

                let cfg = cfg_getter();
                let pet_name = cfg
                    .pets
                    .iter()
                    .find(|p| p.id == cfg.pet_id)
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| "Gatito".to_string());
                let wake = normalize(&pet_name);
                let heard = normalize(text);
                let wake_nospace: String = wake.chars().filter(|c| !c.is_whitespace()).collect();
                let heard_nospace: String = heard.chars().filter(|c| !c.is_whitespace()).collect();
                let wake_hit = !wake.is_empty()
                    && (heard.contains(&wake) || (!wake_nospace.is_empty() && heard_nospace.contains(&wake_nospace)));

                if active_listening {
                    active_listening = false;
                    listen_deadline = None;
                    pet.set_listening(false);
                    *last_state.lock().unwrap() = (false, "Enviado".to_string());
                    emit_state(&app, false, true, "Enviado");
                    let _ = app.emit("voice-transcript", serde_json::json!({ "text": text }));
                } else if wake_hit {
                    let after = extract_after_wake(text, &pet_name);
                    let _ = app.emit(
                        "voice-log",
                        serde_json::json!({
                            "message": format!("Nombre detectado: \"{pet_name}\""),
                            "isError": false
                        }),
                    );
                    if !after.is_empty() {
                        pet.set_listening(false);
                        *last_state.lock().unwrap() = (false, "Enviado".to_string());
                        emit_state(&app, false, true, "Enviado");
                        let _ = app.emit("voice-transcript", serde_json::json!({ "text": after }));
                    } else {
                        active_listening = true;
                        listen_deadline = Some(Instant::now() + LISTEN_SILENCE_TIMEOUT);
                        pet.set_listening(true);
                        *last_state.lock().unwrap() = (true, "Te escucho…".to_string());
                        emit_state(&app, true, true, "Te escucho…");
                    }
                }
            }
            _ => {}
        }
    }

    // Cerrar la conexión hace que el helper termine solo
    let _ = stream.shutdown(Shutdown::Both);
    pet.set_listening(false);
    emit_state(&app, false, false, "Inactivo");
    outcome
}

/// Minúsculas y sin tildes para comparar el nombre de la mascota de forma tolerante.
fn normalize(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' => 'a',
            'é' | 'è' | 'ë' => 'e',
            'í' | 'ì' | 'ï' => 'i',
            'ó' | 'ò' | 'ö' => 'o',
            'ú' | 'ù' | 'ü' => 'u',
            other => other,
        })
        .collect::<String>()
        .trim()
        .to_string()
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
