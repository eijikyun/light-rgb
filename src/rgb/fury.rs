use super::{Motion, RgbApplyParams, RgbBackend, RgbDeviceInfo, RgbEffect};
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
const FURY_REG_BG_RED: u8 = 0x23;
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

    /// Módulos de una zona: el que lleve su dirección en el nombre («RAM 1 (0x61)») o todos.
    fn slots(&self, zone: Option<&str>) -> Vec<u8> {
        let addr = zone
            .and_then(|z| z.split("0x").nth(1))
            .and_then(|hex| u8::from_str_radix(hex.get(..2)?, 16).ok())
            .filter(|a| self.cached_slots.contains(a));
        addr.map_or_else(|| self.cached_slots.clone(), |a| vec![a])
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

/// Animación propia de la RAM más parecida a cada efecto, como lista de registros y valores.
/// Escribir en la RAM es lento, así que nunca se anima cuadro a cuadro.
fn ram_steps(p: &RgbApplyParams) -> Vec<(u8, u8)> {
    use RgbEffect::*;
    let (c1, c2, black) = (p.color(), p.color2, [0; 3]);
    let speed = |low, mid, high| [low, mid, high][p.speed.min(2) as usize];
    // Modo, retardo, largo, velocidad (al revés: menos es más rápido), colores y fondo.
    let (mode, delay, length, pace, colors, back): (u8, u8, u8, u8, Vec<[u8; 3]>, Option<[u8; 3]>) = match p.effect {
        Off => (0x00, 0, 0, 0, vec![black], None),
        Static | Screen => (0x00, 0, 0, 0, vec![c1], None),
        Breathing | Heartbeat => (0x03, 0, 0, speed(0x50, 0x28, 0x10), vec![c1], None),
        Rainbow | RainbowSpin => (0x01, 0, 0, speed(0x50, 0x28, 0x10), vec![c1], None),
        Cycle => (0x01, 4, 0, speed(50, 25, 10), vec![c1], None),
        Spin => (0x06, 0, 7, speed(45, 25, 10), vec![c1], None),
        DoubleSpin => (0x06, 0, 7, speed(45, 25, 10), vec![c1, c2], None),
        Wave => (0x05, 0, 12, speed(16, 8, 3), vec![c1], Some(c2)),
        Bounce => (0x05, 12, 12, speed(60, 40, 20), vec![c1], Some(black)),
        Fill => (0x08, 0, 0, speed(76, 48, 20), vec![c1], Some(black)),
        Alternate => (0x04, 0, 0, 0, vec![c1, c2], None),
        Twinkle => (0x06, 0, 3, speed(28, 20, 10), vec![c1], None),
        Fire => (0x09, 0, 0, speed(64, 52, 40), vec![c1], None),
        Aurora => (0x0A, 0, 0, speed(128, 64, 24), vec![c1], None),
        Custom => {
            let c = p.custom.as_ref();
            let colors = c.map_or(vec![c1], |c| c.colors.clone());
            match c.map_or(Motion::Still, |c| c.motion) {
                Motion::Still => (0x00, 0, 0, 0, colors[..1].to_vec(), None),
                Motion::Spin => (0x06, 0, 7, speed(45, 25, 10), colors, None),
                Motion::Wave => (0x05, 0, 12, speed(16, 8, 3), colors, Some(black)),
                Motion::Bounce => (0x05, 12, 12, speed(60, 40, 20), colors, Some(black)),
                Motion::Fade => (0x04, 0, 0, 0, colors, None),
                Motion::Pulse => (0x03, 0, 0, speed(0x50, 0x28, 0x10), colors, None),
                Motion::Twinkle => (0x06, 0, 3, speed(28, 20, 10), colors, None),
            }
        }
        Storm => (0x07, 0, 0, speed(18, 12, 6), vec![[255; 3]], Some(c1.map(|v| v / 8))),
    };
    let mut steps = vec![
        (FURY_REG_APPLY, FURY_BEGIN_TRANSFER),
        (FURY_REG_INDEX, 0),
        (FURY_REG_NUM_SLOTS, 1),
        (FURY_REG_MODE, mode),
        (FURY_REG_DIRECTION, if p.reverse && p.effect.has_direction() { 0x02 } else { 0x01 }),
        (FURY_REG_DELAY, delay),
        (FURY_REG_SPEED, pace),
        (FURY_REG_BRIGHTNESS, if p.effect == Off { 0 } else { p.brightness.min(100) }),
        (FURY_REG_NUM_COLORS, colors.len() as u8),
    ];
    for (i, c) in colors.iter().enumerate() {
        steps.extend((0..3).map(|k| (FURY_REG_MODE_BASE_RED + (i * 3 + k) as u8, c[k])));
    }
    if length > 0 {
        steps.push((FURY_REG_LENGTH, length));
    }
    if let Some(b) = back {
        steps.extend((0..3).map(|k| (FURY_REG_BG_RED + k as u8, b[k])));
    }
    if mode == 0x04 {
        // Tiempo quieto en cada color y tiempo de cambio.
        steps.extend([(0x12, speed(3, 2, 1)), (0x13, 1), (0x14, speed(6, 3, 1)), (0x15, 1)]);
    }
    steps.push((FURY_REG_APPLY, FURY_END_TRANSFER));
    steps
}

/// Cambia solo el color, con la RAM ya en un color fijo. Son cinco registros en vez de trece.
pub fn recolor(zone: Option<&str>, c: [u8; 3]) -> Result<()> {
    with_bus(false, |bus| {
        let steps = [
            (FURY_REG_APPLY, FURY_BEGIN_TRANSFER),
            (FURY_REG_MODE_BASE_RED, c[0]),
            (FURY_REG_MODE_BASE_GREEN, c[1]),
            (FURY_REG_MODE_BASE_BLUE, c[2]),
            (FURY_REG_APPLY, FURY_END_TRANSFER),
        ];
        let slots = bus.slots(zone);
        for (reg, val) in steps {
            if !slots.iter().all(|&addr| bus.fury_write_reg(addr, reg, val)) {
                bail!("La RAM dejó de responder");
            }
            thread::sleep(FURY_STEP_DELAY);
        }
        Ok(())
    })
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

            let target_slots = bus.slots(params.zone.as_deref());
            let steps = ram_steps(params);

            let mut ok_counts = vec![0usize; target_slots.len()];
            for &(reg, val) in &steps {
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
