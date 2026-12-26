//! Conversación directa con la pantalla. Windows la trata como un aparato HID, así que basta con
//! escribir en ella como en un archivo, en trozos de 512 bytes.
//!
//! Los trozos se entregan en tandas y se espera solo al último de cada una: con un viaje de ida y
//! vuelta por trozo, un cuadro son 301 esperas y eso era casi todo el gasto del programa.

use anyhow::{Context, Result};
use std::cell::RefCell;
use std::ffi::c_void;
use std::io;
use std::time::Duration;

/// Trozo que admite la pantalla.
pub const CHUNK: usize = 512;
/// Windows antepone a cada trozo un byte con el número de informe (siempre 0).
const REPORT: usize = CHUNK + 1;

const GENERIC_READ_WRITE: u32 = 0xC000_0000;
const SHARE_READ_WRITE: u32 = 0x3;
const OPEN_EXISTING: u32 = 3;
const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
const ERROR_IO_PENDING: i32 = 997;
const WAIT_OBJECT_0: u32 = 0;

#[repr(C)]
struct Overlapped {
    internal: [usize; 2],
    offset: u64,
    event: *mut c_void,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(name: *const u16, access: u32, share: u32, sec: *const c_void, mode: u32, flags: u32, tpl: *mut c_void) -> *mut c_void;
    fn CreateEventW(sec: *const c_void, manual: i32, initial: i32, name: *const u16) -> *mut c_void;
    fn WriteFile(file: *mut c_void, buf: *const u8, len: u32, done: *mut u32, ov: *mut Overlapped) -> i32;
    fn ReadFile(file: *mut c_void, buf: *mut u8, len: u32, done: *mut u32, ov: *mut Overlapped) -> i32;
    fn GetOverlappedResult(file: *mut c_void, ov: *mut Overlapped, done: *mut u32, wait: i32) -> i32;
    fn WaitForSingleObject(handle: *mut c_void, ms: u32) -> u32;
    fn CancelIoEx(file: *mut c_void, ov: *mut Overlapped) -> i32;
    fn CloseHandle(handle: *mut c_void) -> i32;
}

#[link(name = "cfgmgr32")]
unsafe extern "system" {
    fn CM_Get_Device_Interface_List_SizeW(len: *mut u32, class: *const [u8; 16], id: *const u16, flags: u32) -> u32;
    fn CM_Get_Device_Interface_ListW(class: *const [u8; 16], id: *const u16, buf: *mut u16, len: u32, flags: u32) -> u32;
}

/// GUID_DEVINTERFACE_HID, {4D1E55B2-F16F-11CF-88CB-001111000030}, tal como está en memoria.
const HID_CLASS: [u8; 16] = [0xB2, 0x55, 0x1E, 0x4D, 0x6F, 0xF1, 0xCF, 0x11, 0x88, 0xCB, 0x00, 0x11, 0x11, 0x00, 0x00, 0x30];

/// Ruta del aparato, si está conectado. Solo consulta la lista de Windows: no abre ningún otro
/// aparato (teclado, ratón…), y eso importa porque se llama en cada intento de reconexión.
pub fn find(vid: u16, pid: u16) -> Option<Vec<u16>> {
    let mut len = 0;
    let mut list;
    unsafe {
        if CM_Get_Device_Interface_List_SizeW(&mut len, &HID_CLASS, std::ptr::null(), 0) != 0 {
            return None;
        }
        list = vec![0u16; len as usize];
        if CM_Get_Device_Interface_ListW(&HID_CLASS, std::ptr::null(), list.as_mut_ptr(), len, 0) != 0 {
            return None;
        }
    }
    let wanted = format!("vid_{vid:04x}&pid_{pid:04x}");
    list.split(|c| *c == 0)
        .find(|path| String::from_utf16_lossy(path).to_lowercase().contains(&wanted))
        .map(|path| path.iter().copied().chain([0]).collect())
}

/// La pantalla falló o se desconectó (frente a un archivo dañado, por ejemplo).
#[derive(Debug)]
pub struct UsbError(io::Error);

impl std::fmt::Display for UsbError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for UsbError {}

/// Una lectura o escritura en marcha. Va en su propia caja: Windows usa su dirección hasta que acaba.
struct Slot {
    ov: Overlapped,
    data: [u8; REPORT],
}

impl Slot {
    fn new() -> io::Result<Box<Self>> {
        let event = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        if event.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Box::new(Self { ov: Overlapped { internal: [0; 2], offset: 0, event }, data: [0; REPORT] }))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.ov.event) };
    }
}

pub struct HidPipe {
    file: *mut c_void,
    slots: RefCell<Vec<Box<Slot>>>,
}

impl HidPipe {
    /// `path` es lo que da `find`: termina en cero.
    pub fn open(path: &[u16]) -> Result<Self> {
        let file = unsafe {
            CreateFileW(path.as_ptr(), GENERIC_READ_WRITE, SHARE_READ_WRITE, std::ptr::null(), OPEN_EXISTING, FILE_FLAG_OVERLAPPED, std::ptr::null_mut())
        };
        if file as isize == -1 {
            return Err(UsbError(io::Error::last_os_error()).into());
        }
        Ok(Self { file, slots: RefCell::default() })
    }

    /// Lanza una operación por hueco y espera a que acaben todas. Al volver, Windows ya no usa
    /// ningún hueco, tampoco si algo falló.
    fn run(&self, slots: &mut [Box<Slot>], timeout: Duration, start: impl Fn(&mut Slot) -> i32) -> io::Result<u32> {
        let mut error = None;
        let mut started = 0;
        for slot in slots.iter_mut() {
            if start(slot) == 0 {
                let e = io::Error::last_os_error();
                if e.raw_os_error() != Some(ERROR_IO_PENDING) {
                    error = Some(e);
                    break;
                }
            }
            started += 1;
        }
        let Some(last) = slots[..started].last() else {
            return Err(error.unwrap_or_else(|| io::ErrorKind::InvalidInput.into()));
        };
        if error.is_none() && unsafe { WaitForSingleObject(last.ov.event, timeout.as_millis() as u32) } != WAIT_OBJECT_0 {
            error = Some(io::ErrorKind::TimedOut.into());
        }
        if error.is_some() {
            unsafe { CancelIoEx(self.file, std::ptr::null_mut()) };
        }
        let mut done = 0;
        for slot in &mut slots[..started] {
            if unsafe { GetOverlappedResult(self.file, &mut slot.ov, &mut done, 1) } == 0 {
                let e = io::Error::last_os_error();
                error.get_or_insert(e);
            }
        }
        error.map_or(Ok(done), Err)
    }

    /// Escribe `data` en trozos, con hasta `queue` en marcha a la vez y en orden.
    pub fn write(&self, data: &[u8], queue: usize, timeout: Duration) -> Result<()> {
        let mut slots = self.slots.borrow_mut();
        while slots.len() < queue {
            slots.push(Slot::new().map_err(UsbError)?);
        }
        for batch in data.chunks(CHUNK * queue) {
            let parts = batch.chunks(CHUNK);
            let n = parts.len();
            for (slot, part) in slots.iter_mut().zip(parts) {
                slot.data[1..=part.len()].copy_from_slice(part);
                slot.data[part.len() + 1..].fill(0);
            }
            self.run(&mut slots[..n], timeout, |s| unsafe {
                WriteFile(self.file, s.data.as_ptr(), REPORT as u32, std::ptr::null_mut(), &mut s.ov)
            })
            .map_err(UsbError)
            .context("La pantalla no aceptó los datos")?;
        }
        Ok(())
    }

    /// Lee una respuesta y devuelve cuántos bytes trae.
    pub fn read(&self, buf: &mut [u8; CHUNK], timeout: Duration) -> Result<usize> {
        let mut slot = [Slot::new().map_err(UsbError)?];
        let n = self
            .run(&mut slot, timeout, |s| unsafe {
                ReadFile(self.file, s.data.as_mut_ptr(), REPORT as u32, std::ptr::null_mut(), &mut s.ov)
            })
            .map_err(UsbError)
            .context("La pantalla no respondió")?;
        buf.copy_from_slice(&slot[0].data[1..]);
        Ok((n as usize).saturating_sub(1))
    }
}

impl Drop for HidPipe {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.file) };
    }
}

/// Aparato USB de los que hablan HID, con lo que hace falta para añadirlo. Sin números de serie.
#[derive(Debug, Clone, PartialEq)]
pub struct UsbDevice {
    pub name: String,
    pub ids: String,
    pub parts: Vec<String>,
}

pub fn list_usb() -> Vec<UsbDevice> {
    let Ok(api) = hidapi::HidApi::new() else { return Vec::new() };
    let mut out: Vec<UsbDevice> = Vec::new();
    for d in api.device_list().filter(|d| d.vendor_id() != 0) {
        let text = |t: Option<&str>| t.unwrap_or_default().trim().to_string();
        let (maker, product) = (text(d.manufacturer_string()), text(d.product_string()));
        let name = if product.starts_with(&maker) { product } else { format!("{maker} {product}").trim().to_string() };
        let name = if name.is_empty() { "Aparato sin nombre".into() } else { name };
        let ids = format!("{:04x}:{:04x}", d.vendor_id(), d.product_id());
        let part = format!("interfaz {}, uso {:04x}:{:04x}", d.interface_number(), d.usage_page(), d.usage());
        match out.iter_mut().find(|o| o.ids == ids && o.name == name) {
            Some(o) if o.parts.contains(&part) => {}
            Some(o) => o.parts.push(part),
            None => out.push(UsbDevice { name, ids, parts: vec![part] }),
        }
    }
    out.sort_by_key(|d| d.name.to_lowercase());
    out
}
