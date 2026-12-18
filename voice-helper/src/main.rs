#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Proceso auxiliar de Light RGB para el reconocimiento de voz de Windows.
//! El reconocedor de voz de Windows no funciona en procesos elevados, así que la app
//! principal (que necesita admin para el RGB) lanza este ejecutable sin privilegios.
//! Protocolo: una línea por mensaje `TIPO\ttexto` enviada por TCP a 127.0.0.1:<puerto>.

use std::io::{Read, Write};
use std::net::TcpStream;

fn main() {
    let mut args = std::env::args().skip(1);
    let port: u16 = args.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let lang_tag = args.next().unwrap_or_else(|| "es-MX".to_string());
    if port == 0 {
        return;
    }

    let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) else {
        return;
    };
    let _ = stream.set_nodelay(true);

    // Si la app principal cierra la conexión, este proceso termina solo.
    if let Ok(mut rd) = stream.try_clone() {
        std::thread::spawn(move || {
            let mut buf = [0u8; 64];
            loop {
                match rd.read(&mut buf) {
                    Ok(0) | Err(_) => std::process::exit(0),
                    Ok(_) => {}
                }
            }
        });
    }

    #[cfg(windows)]
    if let Err(e) = run(&mut stream, &lang_tag) {
        send(&mut stream, "ERR", &e.to_string());
    }
    #[cfg(not(windows))]
    {
        let _ = lang_tag;
        send(&mut stream, "ERR", "Solo disponible en Windows");
    }
}

fn send(stream: &mut TcpStream, kind: &str, text: &str) -> bool {
    let clean = text.replace(['\r', '\n', '\t'], " ");
    writeln!(stream, "{kind}\t{clean}").is_ok() && stream.flush().is_ok()
}

#[cfg(windows)]
fn run(stream: &mut TcpStream, lang_tag: &str) -> windows::core::Result<()> {
    use std::time::Duration;
    use windows::Globalization::Language;
    use windows::Media::SpeechRecognition::{
        ISpeechRecognitionConstraint, SpeechRecognitionResultStatus, SpeechRecognitionScenario,
        SpeechRecognitionTopicConstraint, SpeechRecognizer,
    };
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    use windows::core::{HSTRING, Interface};

    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    let recognizer = match Language::CreateLanguage(&HSTRING::from(lang_tag)) {
        Ok(lang) => SpeechRecognizer::Create(&lang).or_else(|_| SpeechRecognizer::new())?,
        Err(_) => SpeechRecognizer::new()?,
    };

    // Restricción explícita de dictado en español (evita Status=Unknown / Confidence=Rejected)
    if let Ok(topic) = SpeechRecognitionTopicConstraint::Create(
        SpeechRecognitionScenario::Dictation,
        &HSTRING::from("dictation"),
    ) {
        if let Ok(constraint) = topic.cast::<ISpeechRecognitionConstraint>() {
            if let Ok(list) = recognizer.Constraints() {
                let _ = list.Append(&constraint);
            }
        }
    }

    if let Ok(t) = recognizer.Timeouts() {
        let _ = t.SetInitialSilenceTimeout(Duration::from_secs(15).into());
        let _ = t.SetEndSilenceTimeout(Duration::from_millis(850).into());
        let _ = t.SetBabbleTimeout(Duration::from_secs(10).into());
    }

    let compile_res = recognizer.CompileConstraintsAsync()?.join()?;
    let compile_status = compile_res.Status()?;
    if compile_status != windows::Media::SpeechRecognition::SpeechRecognitionCompilationResultStatus::Success {
        send(stream, "STATUS", &format!("COMPILE: {compile_status:?}"));
    }

    if !send(stream, "READY", "") {
        return Ok(());
    }

    loop {
        let result = match recognizer.RecognizeAsync()?.join() {
            Ok(r) => r,
            Err(e) => {
                std::thread::sleep(Duration::from_millis(150));
                if !send(stream, "STATUS", &format!("JOIN_ERR: {e}")) {
                    return Ok(());
                }
                continue;
            }
        };

        let status = result.Status().unwrap_or(SpeechRecognitionResultStatus::Unknown);
        let text = result.Text().map(|h| h.to_string()).unwrap_or_default();
        let text = text.trim();

        let alive = if !text.is_empty() {
            send(stream, "TEXT", text)
        } else if status == SpeechRecognitionResultStatus::Success {
            send(stream, "SILENCE", "")
        } else {
            let conf = result.Confidence().map(|c| format!("{c:?}")).unwrap_or_default();
            send(stream, "STATUS", &format!("{status:?} ({conf})"))
        };
        if !alive {
            return Ok(());
        }
    }
}
