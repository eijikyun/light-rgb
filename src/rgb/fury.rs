use super::{RgbApplyParams, RgbBackend, RgbDeviceInfo, RgbEffect};
use anyhow::{Context, Result, bail};
use libloading::{Library, Symbol};
use std::ffi::{CString, c_char, c_void};
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;

const SMBUS_PIIX4_BIN: &[u8] = include_bytes!("../../assets/SmbusPIIX4.bin");

const I2C_SMBUS_WRITE: u64 = 0;
const I2C_SMBUS_READ: u64 = 1;
const I2C_SMBUS_BYTE_DATA: u64 = 2;
const I2C_SMBUS_WORD_DATA: u64 = 3;

const FURY_BASE_ADDR_DDR5: u8 = 0x60;
const FURY_REG_MODEL: u8 = 0x06;
const FURY_REG_APPLY: u8 = 0x08;
const FURY_REG_MODE: u8 = 0x09;
const FURY_REG_INDEX: u8 = 0x0B;
const FURY_REG_DIRECTION: u8 = 0x0C;
const FURY_REG_DELAY: u8 = 0x0D;
const FURY_REG_SPEED: u8 = 0x0E;
const FURY_REG_BRIGHTNESS: u8 = 0x20;
const FURY_REG_LENGTH: u8 = 0x26;
const FURY_REG_NUM_SLOTS: u8 = 0x27;
const FURY_REG_NUM_COLORS: u8 = 0x30;
const FURY_REG_MODE_BASE_RED: u8 = 0x31;
const FURY_REG_MODE_BASE_GREEN: u8 = 0x32;
const FURY_REG_MODE_BASE_BLUE: u8 = 0x33;

const FURY_BEGIN_TRANSFER: u8 = 0x53;
const FURY_END_TRANSFER: u8 = 0x44;
const FURY_STEP_DELAY: Duration = Duration::from_millis(5);

type Handle = *mut c_void;
type HResult = i32;

type FnPawnIoOpen = unsafe extern "system" fn(*mut Handle) -> HResult;
type FnPawnIoLoad = unsafe extern "system" fn(Handle, *const u8, usize) -> HResult;
type FnPawnIoExecute = unsafe extern "system" fn(
    Handle,
    *const c_char,
    *const u64,
    usize,
    *mut u64,
    usize,
    *mut usize,
) -> HResult;
type FnPawnIoClose = unsafe extern "system" fn(Handle) -> HResult;

struct PawnIoSmbus {
    _lib: Library,
    handle: Handle,
    exec_fn: FnPawnIoExecute,
    close_fn: FnPawnIoClose,
    cached_slots: Vec<u8>,
    cached_model: String,
}

unsafe impl Send for PawnIoSmbus {}

static SMBUS_CACHE: OnceLock<Mutex<Option<PawnIoSmbus>>> = OnceLock::new();

fn smbus_mutex() -> &'static Mutex<Option<PawnIoSmbus>> {
    SMBUS_CACHE.get_or_init(|| Mutex::new(None))
}

/// Cierra PawnIO hasta que vuelva a hacer falta. Su librería carga una copia del núcleo de Windows
/// (6 MB), más de lo que ocupa el resto del programa en la bandeja.
pub fn release() {
    *smbus_mutex().lock().unwrap() = None;
}

impl PawnIoSmbus {
    fn open_piix4() -> Result<Self> {
        let dll_path = Path::new(r"C:\Program Files\PawnIO\PawnIOLib.dll");
        if !dll_path.exists() {
            bail!("PawnIO no está instalado");
        }

        unsafe {
            let lib = Library::new(dll_path).context("No se pudo cargar PawnIOLib.dll")?;
            let open_fn: Symbol<FnPawnIoOpen> = lib.get(b"pawnio_open\0")?;
            let load_fn: Symbol<FnPawnIoLoad> = lib.get(b"pawnio_load\0")?;
            let exec_sym: Symbol<FnPawnIoExecute> = lib.get(b"pawnio_execute\0")?;
            let close_sym: Symbol<FnPawnIoClose> = lib.get(b"pawnio_close\0")?;

            let exec_fn = *exec_sym;
            let close_fn = *close_sym;

            let mut handle: Handle = std::ptr::null_mut();
            let hr = open_fn(&mut handle);
            if hr != 0 || handle.is_null() {
                bail!("pawnio_open falló (0x{hr:08X})");
            }

            let hr_load = load_fn(handle, SMBUS_PIIX4_BIN.as_ptr(), SMBUS_PIIX4_BIN.len());
            if hr_load != 0 {
                let _ = close_fn(handle);
                bail!("pawnio_load(SmbusPIIX4.bin) falló (0x{hr_load:08X})");
            }

            let mut bus = Self {
                _lib: lib,
                handle,
                exec_fn,
                close_fn,
                cached_slots: Vec::new(),
                cached_model: String::new(),
            };

            let _ = bus.execute("ioctl_piix4_port_sel", &[0], 1);
            let _ = bus.execute("ioctl_set_sleep_mode", &[1], 0);
            bus.rescan_slots();
            Ok(bus)
        }
    }

    fn execute(&self, name: &str, input: &[u64], out_len: usize) -> Result<Vec<u64>> {
        let cname = CString::new(name)?;
        let mut out = vec![0u64; out_len.max(1)];
        let mut ret_size: usize = 0;

        let hr = unsafe {
            (self.exec_fn)(
                self.handle,
                cname.as_ptr(),
                input.as_ptr(),
                input.len(),
                if out_len == 0 {
                    std::ptr::null_mut()
                } else {
                    out.as_mut_ptr()
                },
                out_len,
                &mut ret_size,
            )
        };

        if hr != 0 {
            bail!("PawnIO '{name}' falló (0x{hr:08X})");
        }
        out.truncate(ret_size.min(out.len()));
        Ok(out)
    }

    fn read_byte_data(&self, addr: u8, reg: u8) -> Result<u8> {
        let mut inp = [0u64; 9];
        inp[0] = addr as u64;
        inp[1] = I2C_SMBUS_READ;
        inp[2] = reg as u64;
        inp[3] = I2C_SMBUS_BYTE_DATA;
        let out = self.execute("ioctl_smbus_xfer", &inp, 5)?;
        Ok((out.first().copied().unwrap_or(0) & 0xFF) as u8)
    }

    fn read_word_data(&self, addr: u8, reg: u8) -> Result<u16> {
        let mut inp = [0u64; 9];
        inp[0] = addr as u64;
        inp[1] = I2C_SMBUS_READ;
        inp[2] = reg as u64;
        inp[3] = I2C_SMBUS_WORD_DATA;
        let out = self.execute("ioctl_smbus_xfer", &inp, 5)?;
        Ok((out.first().copied().unwrap_or(0) & 0xFFFF) as u16)
    }

    fn write_byte_data(&self, addr: u8, reg: u8, val: u8) -> Result<()> {
        let mut inp = [0u64; 9];
        inp[0] = addr as u64;
        inp[1] = I2C_SMBUS_WRITE;
        inp[2] = reg as u64;
        inp[3] = I2C_SMBUS_BYTE_DATA;
        inp[4] = val as u64;
        let _ = self.execute("ioctl_smbus_xfer", &inp, 5)?;
        Ok(())
    }

    fn fury_write_reg(&self, addr: u8, reg: u8, val: u8) -> bool {
        for retry in 1..=3 {
            if self.write_byte_data(addr, reg, val).is_ok() {
                return true;
            }
            thread::sleep(Duration::from_millis(5 * retry));
        }
        false
    }

    fn rescan_slots(&mut self) {
        let mut found = Vec::new();
        let mut model_code: Option<u8> = None;

        for offset in 0..8u8 {
            let addr = FURY_BASE_ADDR_DDR5 + offset;
            if let Ok(word) = self.read_word_data(addr, FURY_REG_MODEL) {
                let m = ((word >> 8) & 0xFF) as u8;
                if matches!(m, 0x10 | 0x11 | 0x12 | 0x15) {
                    found.push(addr);
                    model_code = Some(m);
                }
            }
        }

        self.cached_slots = found;
        self.cached_model = match model_code {
            Some(0x10) | Some(0x11) | Some(0x12) | Some(0x15) => "Memoria RAM DDR5 RGB".into(),
            _ => "Memoria RAM DDR5".into(),
        };
    }
}

impl Drop for PawnIoSmbus {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.close_fn)(self.handle);
        }
    }
}

fn with_bus<T, F>(force_rescan: bool, f: F) -> Result<T>
where
    F: FnOnce(&mut PawnIoSmbus) -> Result<T>,
{
    let mut guard = smbus_mutex().lock().unwrap();
    if guard.is_none() {
        *guard = Some(PawnIoSmbus::open_piix4()?);
    } else if force_rescan {
        if let Some(bus) = guard.as_mut() {
            bus.rescan_slots();
        }
    }
    f(guard.as_mut().unwrap())
}

pub fn read_current_state() -> Option<RgbApplyParams> {
    with_bus(false, |bus| {
        if bus.cached_slots.is_empty() {
            bus.rescan_slots();
        }
        let &addr = bus.cached_slots.first().context("sin módulos")?;
        let mode = bus.read_byte_data(addr, FURY_REG_MODE).unwrap_or(0xFF);
        let brightness = bus.read_byte_data(addr, FURY_REG_BRIGHTNESS).unwrap_or(0xFF);
        let r = bus.read_byte_data(addr, FURY_REG_MODE_BASE_RED).unwrap_or(0xFF);
        let g = bus.read_byte_data(addr, FURY_REG_MODE_BASE_GREEN).unwrap_or(0xFF);
        let b = bus.read_byte_data(addr, FURY_REG_MODE_BASE_BLUE).unwrap_or(0xFF);
        let speed_raw = bus.read_byte_data(addr, FURY_REG_SPEED).unwrap_or(0xFF);

        // Si el controlador responde 0xFF (registros de solo escritura), no inventar #FFFFFF al 100%
        if brightness > 100 || (mode == 0xFF && r == 0xFF && g == 0xFF && b == 0xFF) {
            bail!("registros de solo escritura");
        }

        let effect = if brightness == 0 || (mode == 0x00 && r == 0 && g == 0 && b == 0) {
            RgbEffect::Off
        } else if mode == 0x01 {
            RgbEffect::Rainbow
        } else if mode == 0x03 {
            RgbEffect::Breathing
        } else {
            RgbEffect::Static
        };

        let speed = if speed_raw >= 0x40 {
            0
        } else if speed_raw >= 0x20 {
            1
        } else {
            2
        };

        Ok(RgbApplyParams {
            zone: None,
            effect,
            r,
            g,
            b,
            brightness: brightness.min(100),
            speed,
            ..Default::default()
        })
    })
    .ok()
}

pub struct FuryRamBackend;

impl RgbBackend for FuryRamBackend {
    fn probe(&self) -> Vec<RgbDeviceInfo> {
        let Ok(info) = with_bus(true, |bus| {
            if bus.cached_slots.is_empty() {
                bail!("sin módulos");
            }
            let mut zones = vec![format!("Todas ({} módulos)", bus.cached_slots.len())];
            for (i, addr) in bus.cached_slots.iter().enumerate() {
                zones.push(format!("RAM {} (0x{:02X})", i + 1, addr));
            }
            Ok(RgbDeviceInfo {
                id: "fury:smbus".into(),
                vendor: "RAM DDR5".into(),
                name: bus.cached_model.clone(),
                bus: "SMBus".into(),
                protocol: format!("{}× módulos", bus.cached_slots.len()),
                zones,
                default_selected: true,
            })
        }) else {
            return Vec::new();
        };
        vec![info]
    }

    fn handles(&self, device_id: &str) -> bool {
        device_id == "fury:smbus"
    }

    fn apply(&self, _device_id: &str, params: &RgbApplyParams) -> Result<String> {
        with_bus(false, |bus| {
            if bus.cached_slots.is_empty() {
                bus.rescan_slots();
            }
            if bus.cached_slots.is_empty() {
                bail!("No se detectaron módulos Kingston FURY DDR5");
            }

            // Extraer dirección 0x6X si el usuario eligió una RAM individual
            let target_slots: Vec<u8> = if let Some(ref z) = params.zone {
                if let Some(pos) = z.find("0x") {
                    let hex = &z[pos + 2..].chars().take(2).collect::<String>();
                    if let Ok(addr) = u8::from_str_radix(hex, 16) {
                        if bus.cached_slots.contains(&addr) {
                            vec![addr]
                        } else {
                            bus.cached_slots.clone()
                        }
                    } else {
                        bus.cached_slots.clone()
                    }
                } else {
                    bus.cached_slots.clone()
                }
            } else {
                bus.cached_slots.clone()
            };

            let is_off = matches!(params.effect, RgbEffect::Off);
            let mode_byte = match params.effect {
                RgbEffect::Static | RgbEffect::Off => 0x00,
                RgbEffect::Rainbow | RgbEffect::RainbowSpin => 0x01,
                RgbEffect::Breathing => 0x03,
                RgbEffect::Spin | RgbEffect::DoubleSpin => 0x06,
            };
            let direction = if params.reverse { 0x02 } else { 0x01 };
            let eff_brightness = if is_off { 0 } else { params.brightness.min(100) };
            let (er, eg, eb) = if is_off {
                (0, 0, 0)
            } else {
                (params.r, params.g, params.b)
            };
            let speed_byte = match params.effect {
                RgbEffect::Static | RgbEffect::Off => 0,
                _ => match params.speed {
                    0 => 0x50,
                    1 => 0x28,
                    _ => 0x10,
                },
            };

            let steps: &[(u8, u8)] = if is_off {
                &[
                    (FURY_REG_APPLY, FURY_BEGIN_TRANSFER),
                    (FURY_REG_INDEX, 0),
                    (FURY_REG_NUM_SLOTS, 1),
                    (FURY_REG_MODE, 0x00),
                    (FURY_REG_BRIGHTNESS, 0),
                    (FURY_REG_NUM_COLORS, 1),
                    (FURY_REG_MODE_BASE_RED, 0),
                    (FURY_REG_MODE_BASE_GREEN, 0),
                    (FURY_REG_MODE_BASE_BLUE, 0),
                    (FURY_REG_APPLY, FURY_END_TRANSFER),
                ]
            } else {
                &[
                    (FURY_REG_APPLY, FURY_BEGIN_TRANSFER),
                    (FURY_REG_INDEX, 0),
                    (FURY_REG_NUM_SLOTS, 1),
                    (FURY_REG_MODE, mode_byte),
                    (FURY_REG_DIRECTION, direction),
                    (FURY_REG_DELAY, 0),
                    (FURY_REG_LENGTH, 7),
                    (FURY_REG_SPEED, speed_byte),
                    (FURY_REG_BRIGHTNESS, eff_brightness),
                    (FURY_REG_NUM_COLORS, 1),
                    (FURY_REG_MODE_BASE_RED, er),
                    (FURY_REG_MODE_BASE_GREEN, eg),
                    (FURY_REG_MODE_BASE_BLUE, eb),
                    (FURY_REG_APPLY, FURY_END_TRANSFER),
                ]
            };

            let mut ok_counts = vec![0usize; target_slots.len()];
            for &(reg, val) in steps {
                for (i, &addr) in target_slots.iter().enumerate() {
                    if bus.fury_write_reg(addr, reg, val) {
                        ok_counts[i] += 1;
                    }
                }
                thread::sleep(FURY_STEP_DELAY);
            }

            let summary = target_slots
                .iter()
                .zip(ok_counts.iter())
                .map(|(a, c)| format!("0x{a:02X}:{c}/{}", steps.len()))
                .collect::<Vec<_>>()
                .join(", ");

            Ok(format!(
                "{}× {} [{summary}]",
                target_slots.len(),
                bus.cached_model
            ))
        })
    }
}
