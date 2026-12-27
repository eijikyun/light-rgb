//! Integración con Windows: ventana, instancia única, teclado e inicio automático.

use anyhow::{Context, Result};
use std::process::Command;

const TASK_NAME: &str = "LightRGB";
const LEGACY_TASK_NAME: &str = "LightVoltio";
pub const WINDOW_TITLE: &str = "Light RGB";

fn schtasks(args: &[&str]) -> std::io::Result<std::process::Output> {
    let mut cmd = Command::new("schtasks");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    cmd.args(args).output()
}

pub fn autostart_enabled() -> bool {
    schtasks(&["/Query", "/TN", TASK_NAME])
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub fn set_autostart(enabled: bool) -> Result<bool, String> {
    if !enabled {
        let _ = schtasks(&["/Delete", "/TN", TASK_NAME, "/F"]);
        let _ = schtasks(&["/Delete", "/TN", LEGACY_TASK_NAME, "/F"]);
        return Ok(false);
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let tr = format!("\"{}\" --minimized", exe.display());
    let out = schtasks(&[
        "/Create", "/TN", TASK_NAME, "/TR", &tr, "/SC", "ONLOGON", "/RL", "HIGHEST", "/F",
    ])
    .map_err(|e| format!("Error ejecutando schtasks: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "No se pudo activar el inicio automático: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(true)
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicPtr, Ordering};

    /// Lo que marca que esta es la única instancia.
    static INSTANCE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

    const ERROR_ALREADY_EXISTS: u32 = 183;
    const SW_SHOW: i32 = 5;
    const SW_RESTORE: i32 = 9;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateMutexW(attrs: *const c_void, initial_owner: i32, name: *const u16) -> *mut c_void;
        fn GetLastError() -> u32;
        fn CloseHandle(handle: *mut c_void) -> i32;
        fn CreateEventW(attrs: *const c_void, manual: i32, initial: i32, name: *const u16) -> *mut c_void;
        fn SetEvent(event: *mut c_void) -> i32;
        fn WaitForSingleObject(handle: *mut c_void, ms: u32) -> u32;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn AllowSetForegroundWindow(pid: u32) -> i32;
        fn ShowWindow(hwnd: isize, cmd: i32) -> i32;
        fn SetForegroundWindow(hwnd: isize) -> i32;
        fn IsIconic(hwnd: isize) -> i32;
        fn GetForegroundWindow() -> isize;
        fn WindowFromPoint(point: Point) -> isize;
        fn GetAncestor(hwnd: isize, which: u32) -> isize;
        fn GetShellWindow() -> isize;
        fn GetClassNameW(hwnd: isize, name: *mut u16, max: i32) -> i32;
        fn GetWindowRect(hwnd: isize, rect: *mut [i32; 4]) -> i32;
        fn MonitorFromWindow(hwnd: isize, flags: u32) -> isize;
        fn GetMonitorInfoW(monitor: isize, info: *mut MonitorInfo) -> i32;
    }

    #[repr(C)]
    #[derive(Default)]
    struct MonitorInfo {
        size: u32,
        whole: [i32; 4],
        work: [i32; 4],
        flags: u32,
    }

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    /// Hay otras ventanas encima y no se ve nada de esta. Se mira en 25 puntos repartidos.
    pub fn covered(hwnd: isize) -> bool {
        const ROOT: u32 = 2;
        let mut r = [0i32; 4];
        if hwnd == 0 || unsafe { GetWindowRect(hwnd, &mut r) } == 0 {
            return false;
        }
        let at = |from: i32, to: i32, i: i32| from + (to - from) * (2 * i + 1) / 10;
        let seen = |i: i32| unsafe { GetAncestor(WindowFromPoint(Point { x: at(r[0], r[2], i % 5), y: at(r[1], r[3], i / 5) }), ROOT) == hwnd };
        !(0..25).any(seen)
    }

    /// La ventana de delante ocupa su pantalla entera: un juego, casi siempre.
    pub fn fullscreen() -> bool {
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd == 0 || hwnd == GetShellWindow() {
                return false;
            }
            let mut name = [0u16; 32];
            let len = GetClassNameW(hwnd, name.as_mut_ptr(), name.len() as i32).max(0) as usize;
            if String::from_utf16_lossy(&name[..len]) == "WorkerW" {
                return false;
            }
            let mut info = MonitorInfo { size: size_of::<MonitorInfo>() as u32, ..Default::default() };
            let mut rect = [0i32; 4];
            GetMonitorInfoW(MonitorFromWindow(hwnd, 2), &mut info) != 0
                && GetWindowRect(hwnd, &mut rect) != 0
                && rect[0] <= info.whole[0]
                && rect[1] <= info.whole[1]
                && rect[2] >= info.whole[2]
                && rect[3] >= info.whole[3]
        }
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn show_event() -> *mut c_void {
        let name = to_wide("Global\\LightRGB_Show_v1");
        unsafe { CreateEventW(std::ptr::null(), 0, 0, name.as_ptr()) }
    }

    /// Llama a `f` cada vez que se abre el programa estando ya en marcha.
    pub fn on_second_launch(f: impl Fn() + Send + 'static) {
        std::thread::spawn(move || {
            let event = show_event();
            while !event.is_null() && unsafe { WaitForSingleObject(event, u32::MAX) } == 0 {
                f();
            }
        });
    }

    /// `true` si somos la única instancia; si ya hay otra abierta, le pide que enseñe la ventana.
    pub fn acquire_or_focus() -> bool {
        let name = to_wide("Global\\LightRGB_SingleInstance_v1");
        let handle = unsafe { CreateMutexW(std::ptr::null(), 1, name.as_ptr()) };
        if !handle.is_null() && unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            unsafe {
                AllowSetForegroundWindow(u32::MAX);
                SetEvent(show_event());
            }
            return false;
        }
        INSTANCE.store(handle, Ordering::SeqCst);
        true
    }

    /// Arranca otra copia escondida que sigue desde `state` y ocupa el sitio de esta.
    pub fn relaunch(state: &str) -> std::io::Result<()> {
        use std::io::Write;
        let exe = std::env::current_exe()?;
        unsafe { CloseHandle(INSTANCE.swap(std::ptr::null_mut(), Ordering::SeqCst)) };
        let started = std::process::Command::new(exe)
            .args(["--minimized", "--relay"])
            .stdin(std::process::Stdio::piped())
            .spawn()
            .map(|mut child| {
                // La copia ya está en marcha: si no llega a leer el estado, sigue con el perfil guardado.
                let _ = child.stdin.take().map(|mut pipe| pipe.write_all(state.as_bytes()));
            });
        if started.is_err() {
            acquire_or_focus();
        }
        started
    }

    pub fn show_window(hwnd: isize) {
        unsafe {
            ShowWindow(hwnd, if IsIconic(hwnd) != 0 { SW_RESTORE } else { SW_SHOW });
            SetForegroundWindow(hwnd);
        }
    }

    /// Primera tecla pulsada que no sea modificadora ni botón de ratón.
    pub fn pressed_key() -> Option<i32> {
        (0x08..=0xFE)
            .filter(|vk| !matches!(vk, 0x10..=0x12 | 0x5B | 0x5C | 0xA0..=0xA5))
            .find(|vk| crate::voice::is_vk_down(*vk))
    }
}

#[cfg(windows)]
pub use win::*;

#[cfg(not(windows))]
mod other {
    pub fn acquire_or_focus() -> bool {
        true
    }
    pub fn relaunch(_: &str) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    pub fn show_window(_: isize) {}
    pub fn covered(_: isize) -> bool {
        false
    }
    pub fn on_second_launch(_: impl Fn() + Send + 'static) {}
    pub fn pressed_key() -> Option<i32> {
        None
    }
}

#[cfg(not(windows))]
pub use other::*;

pub fn open_system_browser(url: &str) -> Result<()> {
    #[cfg(windows)]
    {
        std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .spawn()
            .context("No se pudo abrir el navegador")?;
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .context("No se pudo abrir el navegador")?;
    }
    Ok(())
}

pub fn urlencoded(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}
