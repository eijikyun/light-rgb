//! Integración con Windows: ventana, instancia única, teclado e inicio automático.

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

    const ERROR_ALREADY_EXISTS: u32 = 183;
    const SW_HIDE: i32 = 0;
    const SW_SHOW: i32 = 5;
    const SW_RESTORE: i32 = 9;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateMutexW(attrs: *const c_void, initial_owner: i32, name: *const u16) -> *mut c_void;
        fn GetLastError() -> u32;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn FindWindowW(class: *const u16, window: *const u16) -> isize;
        fn ShowWindow(hwnd: isize, cmd: i32) -> i32;
        fn SetForegroundWindow(hwnd: isize) -> i32;
        fn IsIconic(hwnd: isize) -> i32;
        fn GetSystemMetrics(index: i32) -> i32;
        fn GetWindowRect(hwnd: isize, rect: *mut [i32; 4]) -> i32;
        fn SetWindowPos(hwnd: isize, after: isize, x: i32, y: i32, w: i32, h: i32, flags: u32) -> i32;
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// `true` si somos la única instancia; si ya hay otra abierta, la trae al frente.
    pub fn acquire_or_focus() -> bool {
        let name = to_wide("Global\\LightRGB_SingleInstance_v1");
        // El mutex se libera solo al terminar el proceso, por eso no se guarda el handle.
        let handle = unsafe { CreateMutexW(std::ptr::null(), 1, name.as_ptr()) };
        if !handle.is_null() && unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            let title = to_wide(super::WINDOW_TITLE);
            let hwnd = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
            if hwnd != 0 {
                show_window(hwnd);
            }
            return false;
        }
        true
    }

    pub fn show_window(hwnd: isize) {
        unsafe {
            ShowWindow(hwnd, if IsIconic(hwnd) != 0 { SW_RESTORE } else { SW_SHOW });
            SetForegroundWindow(hwnd);
        }
    }

    pub fn hide_window(hwnd: isize) {
        unsafe {
            ShowWindow(hwnd, SW_HIDE);
        }
    }

    /// Centra la ventana en el monitor principal sin mostrarla.
    pub fn center_window(hwnd: isize) {
        const NOSIZE_NOZORDER_NOACTIVATE: u32 = 0x0001 | 0x0004 | 0x0010;
        let mut r = [0i32; 4];
        unsafe {
            GetWindowRect(hwnd, &mut r);
            let x = (GetSystemMetrics(0) - (r[2] - r[0])) / 2;
            let y = (GetSystemMetrics(1) - (r[3] - r[1])) / 2;
            SetWindowPos(hwnd, 0, x.max(0), y.max(0), 0, 0, NOSIZE_NOZORDER_NOACTIVATE);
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
    pub fn show_window(_: isize) {}
    pub fn hide_window(_: isize) {}
    pub fn center_window(_: isize) {}
    pub fn pressed_key() -> Option<i32> {
        None
    }
}

#[cfg(not(windows))]
pub use other::*;
