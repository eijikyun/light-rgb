//! Pausa de la pantalla LCD cuando falla durante un juego.
//!
//! Con una conexión inestable la pantalla se cae y vuelve cada pocos segundos, y cada vez Windows
//! y el juego repasan los aparatos conectados: el teclado y el ratón responden tarde. Desactivarla
//! en Windows corta ese ciclo. Al cerrar el juego se vuelve a activar.

use crate::backend::{EventSink, UiEvent};
use crate::pet::game_running;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Fallos seguidos que hacen saltar la pausa.
pub const MAX_FAILURES: u32 = 3;
pub const PAUSED_LABEL: &str = "En pausa";
/// Algunos juegos cierran y abren su ventana al arrancar: se espera un poco antes de reactivar.
const GAME_GONE: Duration = Duration::from_secs(10);

#[derive(Clone)]
pub struct LcdGuard {
    paused: Arc<AtomicBool>,
    /// Existe mientras la pantalla está desactivada por la aplicación. Windows recuerda la
    /// desactivación al reiniciar, así que esta marca también tiene que sobrevivir.
    marker: Option<PathBuf>,
}

impl LcdGuard {
    pub fn new(marker: Option<PathBuf>) -> Self {
        Self { paused: Arc::new(AtomicBool::new(false)), marker }
    }

    pub fn paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    /// Si la aplicación se cerró con la pantalla en pausa, retoma la vigilancia.
    pub fn resume(&self, events: &EventSink) {
        if self.marker.as_deref().is_some_and(Path::exists) {
            self.watch(events.clone());
        }
    }

    /// Desactiva la pantalla si hay un juego abierto. Devuelve si quedó en pausa.
    pub fn pause(&self, events: &EventSink) -> bool {
        let Some(marker) = &self.marker else { return false };
        let Some(game) = game_running() else { return false };
        // Si ya estaba desactivada, fue el usuario: no es cosa nuestra volver a activarla.
        if device::find().is_some_and(device::is_disabled) || std::fs::write(marker, "").is_err() {
            return false;
        }
        events.log(
            format!("La pantalla LCD falla con {game} abierto. Queda en pausa hasta que cierres el juego."),
            true,
        );
        self.watch(events.clone());
        true
    }

    fn watch(&self, events: EventSink) {
        if self.paused.swap(true, Ordering::SeqCst) {
            return;
        }
        events.send(UiEvent::Live(Some(PAUSED_LABEL.into())));
        let guard = self.clone();
        std::thread::spawn(move || {
            let mut last_seen: Option<Instant> = None;
            let mut told = false;
            loop {
                let playing = game_running().is_some();
                if playing {
                    last_seen = Some(Instant::now());
                }
                let result = if playing {
                    // Si se cae justo ahora no se puede desactivar: se intenta cuando reaparezca.
                    device::find().filter(|d| !device::is_disabled(*d)).map_or(Ok(false), |d| device::disable(d).map(|_| false))
                } else if last_seen.is_none_or(|t| t.elapsed() >= GAME_GONE) {
                    device::find().map_or(Ok(false), |d| device::enable(d).map(|_| true))
                } else {
                    Ok(false)
                };
                match result {
                    Ok(true) => break,
                    Ok(false) => {}
                    Err(code) if !told => {
                        told = true;
                        events.log(format!("Windows no dejó cambiar el estado de la pantalla LCD (código {code})."), true);
                    }
                    Err(_) => {}
                }
                std::thread::sleep(Duration::from_secs(1));
            }
            if let Some(marker) = &guard.marker {
                let _ = std::fs::remove_file(marker);
            }
            events.log("Pantalla LCD activada de nuevo.", false);
            events.send(UiEvent::Live(None));
            guard.paused.store(false, Ordering::SeqCst);
        });
    }
}

/// Activar y desactivar el aparato en Windows (hace falta ser administrador).
#[cfg(windows)]
pub mod device {
    use crate::protocol::{PID, VID};

    const FILTER_ENUMERATOR: u32 = 0x1;
    const FILTER_PRESENT: u32 = 0x100;
    const DISABLE_UI_NOT_OK: u32 = 0x4;
    /// Sin esto la desactivación se pierde en cuanto la pantalla se cae y reaparece.
    const DISABLE_PERSIST: u32 = 0x8;
    const HAS_PROBLEM: u32 = 0x400;
    const PROBLEM_DISABLED: u32 = 22;

    #[link(name = "cfgmgr32")]
    unsafe extern "system" {
        fn CM_Get_Device_ID_List_SizeW(len: *mut u32, filter: *const u16, flags: u32) -> u32;
        fn CM_Get_Device_ID_ListW(filter: *const u16, buf: *mut u16, len: u32, flags: u32) -> u32;
        fn CM_Locate_DevNodeW(dev: *mut u32, id: *const u16, flags: u32) -> u32;
        fn CM_Get_DevNode_Status(status: *mut u32, problem: *mut u32, dev: u32, flags: u32) -> u32;
        fn CM_Disable_DevNode(dev: u32, flags: u32) -> u32;
        fn CM_Enable_DevNode(dev: u32, flags: u32) -> u32;
    }

    /// La pantalla, si está conectada (aunque esté desactivada).
    pub fn find() -> Option<u32> {
        let filter: Vec<u16> = format!("USB\\VID_{VID:04X}&PID_{PID:04X}").encode_utf16().chain([0]).collect();
        let flags = FILTER_ENUMERATOR | FILTER_PRESENT;
        unsafe {
            let mut len = 0;
            if CM_Get_Device_ID_List_SizeW(&mut len, filter.as_ptr(), flags) != 0 || len < 2 {
                return None;
            }
            let mut ids = vec![0u16; len as usize];
            if CM_Get_Device_ID_ListW(filter.as_ptr(), ids.as_mut_ptr(), len, flags) != 0 || ids[0] == 0 {
                return None;
            }
            let mut dev = 0;
            // La lista son textos terminados en cero: esto lee el primero.
            (CM_Locate_DevNodeW(&mut dev, ids.as_ptr(), 0) == 0).then_some(dev)
        }
    }

    pub fn is_disabled(dev: u32) -> bool {
        let (mut status, mut problem) = (0, 0);
        let code = unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, dev, 0) };
        code == 0 && status & HAS_PROBLEM != 0 && problem == PROBLEM_DISABLED
    }

    fn check(code: u32) -> Result<(), u32> {
        if code == 0 { Ok(()) } else { Err(code) }
    }

    pub fn disable(dev: u32) -> Result<(), u32> {
        check(unsafe { CM_Disable_DevNode(dev, DISABLE_PERSIST | DISABLE_UI_NOT_OK) })
    }

    pub fn enable(dev: u32) -> Result<(), u32> {
        check(unsafe { CM_Enable_DevNode(dev, 0) })
    }
}

#[cfg(not(windows))]
pub mod device {
    pub fn find() -> Option<u32> {
        None
    }
    pub fn is_disabled(_: u32) -> bool {
        false
    }
    pub fn disable(_: u32) -> Result<(), u32> {
        Ok(())
    }
    pub fn enable(_: u32) -> Result<(), u32> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pausa la pantalla de verdad con un juego simulado (una ventana llamada «ARC Raiders») y
    /// comprueba que vuelve al cerrarlo. Como administrador y con la aplicación cerrada:
    /// `cargo test --lib pausa_real -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore = "desactiva la pantalla real"]
    fn pausa_real() {
        let wait_for = |what: &str, secs: u64, ok: &dyn Fn() -> bool| {
            let t = Instant::now();
            while !ok() {
                assert!(t.elapsed().as_secs() < secs, "no se cumplió: {what}");
                std::thread::sleep(Duration::from_millis(100));
            }
            eprintln!("bien  {what} ({:.1} s)", t.elapsed().as_secs_f32());
        };
        let disabled = || device::find().is_some_and(device::is_disabled);
        let (tx, _rx) = std::sync::mpsc::channel();
        let events = EventSink::new(tx, eframe::egui::Context::default());
        let marker = std::env::temp_dir().join("light-rgb-prueba-pausa");
        let guard = LcdGuard::new(Some(marker.clone()));
        assert!(device::find().is_some() && !disabled(), "la pantalla tiene que estar conectada y activa");
        assert!(game_running().is_none(), "cierra los juegos");
        assert!(!guard.pause(&events), "sin juego no se pausa");

        let script = "Add-Type -AssemblyName System.Windows.Forms; $f = New-Object Windows.Forms.Form; \
                      $f.Text = 'ARC Raiders'; [Windows.Forms.Application]::Run($f)";
        let mut game = std::process::Command::new("powershell").args(["-NoProfile", "-Command", script]).spawn().unwrap();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            wait_for("detecta el juego", 15, &|| game_running().is_some());
            assert!(guard.pause(&events) && marker.exists());
            wait_for("queda desactivada", 10, &disabled);
            std::thread::sleep(Duration::from_secs(4));
            assert!(disabled() && guard.paused(), "sigue en pausa mientras dura el juego");
        }));
        let _ = game.kill();
        let _ = game.wait();
        if result.is_ok() {
            wait_for("se reactiva al cerrar el juego", 25, &|| !guard.paused());
        }
        // Pase lo que pase, la pantalla se queda activada.
        if disabled() {
            let _ = device::enable(device::find().unwrap());
        }
        result.unwrap();
        assert!(!marker.exists());
        wait_for("la pantalla responde", 15, &|| {
            crate::protocol::ThermalrightLcd::open().and_then(|l| l.handshake()).is_ok()
        });
    }
}
