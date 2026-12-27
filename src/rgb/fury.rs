use super::{Motion, RgbApplyParams, RgbBackend, RgbDeviceInfo, RgbEffect};
use anyhow::{Context, Result, bail};
use libloading::{Library, Symbol};
use std::ffi::{CString, c_char, c_void};
use std::path::Path;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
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
const FURY_REG_LED: u8 = 0x50;
/// Cuatro registros seguidos que dicen «FURY».
const FURY_REG_SIGNATURE: u8 = 0x01;
/// Modo en el que la RAM espera un color por LED.
const FURY_MODE_DIRECT: u8 = 0x10;
/// Respiro entre dos registros del mismo módulo. Escribiéndole sin pausa, el controlador deja de
/// identificarse bien: no bajarlo sin medirlo antes.
const FURY_STEP_DELAY: Duration = Duration::from_millis(16);
/// Diferencia de color que no se nota y no merece una escritura.
const SAME: u8 = 3;
/// LEDs de cada módulo que se cambian de una vez al seguir la pantalla.
const BATCH: usize = 3;
/// Tiempo sin tocar la RAM antes de cerrar PawnIO, que ocupa 6 MB.
const KEEP_BUS: Duration = Duration::from_secs(20);
/// LEDs de cada módulo.
pub const MODULE_LEDS: usize = 12;
pub const MAX_MODULES: usize = 8;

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
    /// Último valor escrito en cada registro de cada módulo, para no repetirlo.
    known: HashMap<(u8, u8), u8>,
}

/// Mientras exista, las esperas de Windows son de 1 ms y no de 16: PawnIO duerme una por cada dato.
struct FineTimer;

#[link(name = "winmm")]
unsafe extern "system" {
    fn timeBeginPeriod(ms: u32) -> u32;
    fn timeEndPeriod(ms: u32) -> u32;
}

impl FineTimer {
    fn new() -> Self {
        unsafe { timeBeginPeriod(1) };
        Self
    }
}

impl Drop for FineTimer {
    fn drop(&mut self) {
        unsafe { timeEndPeriod(1) };
    }
}

/// Turno para usar el bus de la RAM. Es el que piden también OpenRGB, HWiNFO y otros: dos programas
/// escribiendo a la vez irían demasiado rápido para el controlador.
struct BusTurn(Handle);

unsafe extern "system" {
    fn CreateMutexW(attrs: *const c_void, initial_owner: i32, name: *const u16) -> Handle;
    fn WaitForSingleObject(handle: Handle, ms: u32) -> u32;
    fn ReleaseMutex(handle: Handle) -> i32;
    fn CloseHandle(handle: Handle) -> i32;
}

impl BusTurn {
    fn take() -> Result<Self> {
        let name: Vec<u16> = "Global\\Access_SMBUS.HTP.Method\0".encode_utf16().collect();
        unsafe {
            let handle = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
            // 0: libre. 0x80: quien lo tenía se cerró sin soltarlo.
            if handle.is_null() || !matches!(WaitForSingleObject(handle, 3000), 0 | 0x80) {
                if !handle.is_null() {
                    CloseHandle(handle);
                }
                bail!("Otro programa está usando las luces de la RAM");
            }
            Ok(Self(handle))
        }
    }
}

impl Drop for BusTurn {
    fn drop(&mut self) {
        unsafe {
            ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
    }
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
                known: HashMap::new(),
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
        // Tras cambiar de efecto está un momento ocupado y rechaza los datos: se espera cada vez más.
        for retry in 1..=5 {
            if self.write_byte_data(addr, reg, val).is_ok() {
                return true;
            }
            thread::sleep(2 * retry * FURY_STEP_DELAY);
        }
        false
    }

    /// Lee un registro. El dato viene en el byte alto; el bajo es siempre el mismo.
    fn fury_read_reg(&self, addr: u8, reg: u8) -> Option<u8> {
        (1..=5).find_map(|retry| {
            // Ocupado, contesta todo unos.
            let word = self.read_word_data(addr, reg).ok().filter(|w| *w != 0xFFFF);
            thread::sleep(if word.is_some() { FURY_STEP_DELAY } else { 2 * retry * FURY_STEP_DELAY });
            word.map(|w| (w >> 8) as u8)
        })
    }

    /// Módulos de una zona: el que lleve su dirección en el nombre («RAM 1 (0x61)») o todos.
    fn slots(&self, zone: Option<&str>) -> Vec<u8> {
        let addr = zone
            .and_then(|z| z.split("0x").nth(1))
            .and_then(|hex| u8::from_str_radix(hex.get(..2)?, 16).ok())
            .filter(|a| self.cached_slots.contains(a));
        addr.map_or_else(|| self.cached_slots.clone(), |a| vec![a])
    }

    /// Escribe un registro en varios módulos y espera lo que necesitan. Lo que ya está puesto se salta.
    fn write_all(&mut self, writes: impl Iterator<Item = (u8, u8, u8)>) -> Result<()> {
        let mut any = false;
        for (addr, reg, val) in writes {
            if reg != FURY_REG_APPLY && self.known.get(&(addr, reg)) == Some(&val) {
                continue;
            }
            if !self.fury_write_reg(addr, reg, val) {
                self.known.clear();
                bail!("La RAM dejó de responder ({addr:x}, registro {reg:x})");
            }
            self.known.insert((addr, reg), val);
            any = true;
        }
        if any {
            thread::sleep(FURY_STEP_DELAY);
        }
        Ok(())
    }

    /// Pone un color por LED escribiendo solo lo que cambia. `leds` lleva los módulos seguidos.
    fn draw(&mut self, zone: Option<&str>, leds: &[[u8; 3]], brightness: u8) -> Result<()> {
        let slots = self.slots(zone);
        if slots.is_empty() {
            bail!("No hay módulos de RAM");
        }
        let every = |reg: u8, val: u8| slots.iter().map(move |&a| (a, reg, val));
        self.write_all(every(FURY_REG_APPLY, FURY_BEGIN_TRANSFER))?;
        for (reg, val) in [
            (FURY_REG_INDEX, 0),
            (FURY_REG_NUM_SLOTS, 1),
            (FURY_REG_MODE, FURY_MODE_DIRECT),
            (FURY_REG_DIRECTION, 1),
            (FURY_REG_DELAY, 0),
            (FURY_REG_SPEED, 0),
        ] {
            self.write_all(every(reg, val))?;
        }
        for i in 0..MODULE_LEDS * 3 {
            let reg = FURY_REG_LED + i as u8;
            let writes: Vec<_> = slots
                .iter()
                .filter_map(|&addr| {
                    let module = self.cached_slots.iter().position(|s| *s == addr)?;
                    let new = leds.get(module * MODULE_LEDS + i / 3)?[i % 3];
                    let old = self.known.get(&(addr, reg));
                    old.is_none_or(|old| old.abs_diff(new) >= if new < 64 { 1 } else { SAME }).then_some((addr, reg, new))
                })
                .collect();
            self.write_all(writes.into_iter())?;
        }
        self.write_all(every(FURY_REG_BRIGHTNESS, brightness))?;
        self.write_all(every(FURY_REG_APPLY, FURY_END_TRANSFER))?;
        Ok(())
    }

    /// Como `draw`, pero en tandas cortas: primero los LED que más han cambiado. Devuelve si queda algo.
    fn follow(&mut self, zone: Option<&str>, leds: &[[u8; 3]], brightness: u8) -> Result<bool> {
        let slots = self.slots(zone);
        // Al entrar en este modo se dibuja todo, para no enseñar restos de otro dibujo.
        if slots.iter().any(|&a| self.known.get(&(a, FURY_REG_MODE)) != Some(&FURY_MODE_DIRECT)) {
            self.draw(zone, leds, brightness)?;
            return Ok(false);
        }
        let mut more = false;
        let mut queues = Vec::new();
        for &addr in &slots {
            let Some(module) = self.cached_slots.iter().position(|s| *s == addr) else { continue };
            let want = leds.get(module * MODULE_LEDS..).unwrap_or_default();
            let (writes, rest) = biggest_changes(want, |i| self.known.get(&(addr, FURY_REG_LED + i)).copied());
            more |= rest;
            queues.push((addr, writes));
        }
        let longest = queues.iter().map(|q| q.1.len()).max().unwrap_or(0);
        if longest == 0 && slots.iter().all(|&a| self.known.get(&(a, FURY_REG_BRIGHTNESS)) == Some(&brightness)) {
            return Ok(false);
        }
        let every = |reg: u8, val: u8| slots.iter().map(move |&a| (a, reg, val));
        self.write_all(every(FURY_REG_APPLY, FURY_BEGIN_TRANSFER))?;
        // Cada módulo lleva su propia cola: la pausa es de cada uno, así que no tienen que tocar el mismo LED.
        for k in 0..longest {
            self.write_all(queues.iter().filter_map(|(a, q)| q.get(k).map(|&(reg, val)| (*a, reg, val))))?;
        }
        self.write_all(every(FURY_REG_BRIGHTNESS, brightness))?;
        self.write_all(every(FURY_REG_APPLY, FURY_END_TRANSFER))?;
        Ok(more)
    }

    /// Pasa la RAM a uno de sus efectos.
    fn effect(&mut self, params: &RgbApplyParams) -> Result<String> {
        if self.cached_slots.is_empty() {
            self.rescan_slots();
        }
        let slots = self.slots(params.zone.as_deref());
        if slots.is_empty() {
            bail!("No se detectaron módulos Kingston FURY DDR5");
        }
        for (reg, val) in ram_steps(params) {
            self.write_all(slots.iter().map(|&a| (a, reg, val)))?;
        }
        Ok(format!("{}× {}", slots.len(), self.cached_model))
    }

    /// Modelo del módulo de esa dirección, si es uno de los conocidos.
    fn identify(&self, addr: u8) -> Option<u8> {
        // Nada se escribe si no contesta con la primera letra de «FURY». A media animación puede decir que
        // está ocupado; si ahí no hay módulo, no contesta nunca.
        let mut answered = false;
        let first = (1..=5).find_map(|retry| {
            if retry > 2 && !answered {
                return None;
            }
            let word = self.read_word_data(addr, FURY_REG_SIGNATURE).ok();
            answered |= word.is_some();
            thread::sleep(retry * FURY_STEP_DELAY);
            word.filter(|w| *w != 0xFFFF)
        });
        if first? >> 8 != b'F' as u16 {
            return None;
        }
        // Con una animación en marcha no lee bien lo demás hasta que se le abre una escritura.
        if !self.fury_write_reg(addr, FURY_REG_APPLY, FURY_BEGIN_TRANSFER) {
            return None;
        }
        thread::sleep(FURY_STEP_DELAY);
        let fury = (0..4).all(|i| self.fury_read_reg(addr, FURY_REG_SIGNATURE + i) == Some(b"FURY"[i as usize]));
        let model = self.fury_read_reg(addr, FURY_REG_MODEL);
        self.fury_write_reg(addr, FURY_REG_APPLY, FURY_END_TRANSFER);
        thread::sleep(FURY_STEP_DELAY);
        model.filter(|m| fury && matches!(m, 0x10 | 0x11 | 0x12 | 0x15))
    }

    fn rescan_slots(&mut self) {
        // Los módulos no se quitan con el PC encendido: uno ya visto que no conteste solo está ocupado.
        static SEEN: Mutex<BTreeMap<u8, u8>> = Mutex::new(BTreeMap::new());
        let mut seen = SEEN.lock().unwrap();
        let mut found = Vec::new();
        let mut model_code: Option<u8> = None;

        for offset in 0..8u8 {
            let addr = FURY_BASE_ADDR_DDR5 + offset;
            if let Some(m) = self.identify(addr).or_else(|| seen.get(&addr).copied()) {
                seen.insert(addr, m);
                found.push(addr);
                model_code = Some(m);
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
    let _turn = BusTurn::take()?;
    let _timer = FineTimer::new();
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
        bus.write_all([(addr, FURY_REG_APPLY, FURY_BEGIN_TRANSFER)].into_iter())?;
        let regs = [
            FURY_REG_MODE,
            FURY_REG_BRIGHTNESS,
            FURY_REG_MODE_BASE_RED,
            FURY_REG_MODE_BASE_GREEN,
            FURY_REG_MODE_BASE_BLUE,
            FURY_REG_SPEED,
        ];
        let [mode, brightness, r, g, b, speed_raw] = regs.map(|reg| bus.fury_read_reg(addr, reg).unwrap_or(0xFF));
        bus.write_all([(addr, FURY_REG_APPLY, FURY_END_TRANSFER)].into_iter())?;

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
/// Son los que mejor se ven en la RAM; solo se dibuja a mano lo que ella no sabe hacer.
fn ram_steps(p: &RgbApplyParams) -> Vec<(u8, u8)> {
    use RgbEffect::*;
    let (c1, c2, black) = (p.color(), p.color2, [0; 3]);
    let speed = |low, mid, high| [low, mid, high][p.speed.min(2) as usize];
    // Modo, retardo, largo, velocidad (al revés: menos es más rápido), colores y fondo.
    let (mode, delay, length, pace, colors, back): (u8, u8, u8, u8, Vec<[u8; 3]>, Option<[u8; 3]>) = match p.effect {
        Off => (0x00, 0, 0, 0, vec![black], None),
        Static | Screen | Music => (0x00, 0, 0, 0, vec![c1], None),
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

/// Trabajo para el hilo de la RAM.
/// Registros que hay que escribir en un módulo para acercarlo a `want`, con los `BATCH` LED que más cambian, y si
/// quedan otros. `known` da lo que tiene cada registro de color.
fn biggest_changes(want: &[[u8; 3]], known: impl Fn(u8) -> Option<u8>) -> (Vec<(u8, u8)>, bool) {
    let gap = |i: usize, new: [u8; 3]| {
        let old: [Option<u8>; 3] = std::array::from_fn(|k| known((i * 3 + k) as u8));
        let [Some(r), Some(g), Some(b)] = old else { return u32::MAX };
        let old = [r, g, b];
        // Entre dos encendidos, un escalón o una décima parte no se nota y no merece hacer esperar a los demás.
        let slight = (0..3).all(|k| old[k].abs_diff(new[k]) <= (old[k].max(new[k]) / 10).max(1));
        if slight && old != [0; 3] && new != [0; 3] { 0 } else { (0..3).map(|k| old[k].abs_diff(new[k]) as u32).sum() }
    };
    let mut order: Vec<_> = want.iter().take(MODULE_LEDS).enumerate().map(|(i, c)| (gap(i, *c), i)).collect();
    order.retain(|o| o.0 > 0);
    order.sort_unstable_by(|a, b| b.cmp(a));
    let more = order.len() > BATCH;
    let writes = order.iter().take(BATCH).flat_map(|&(_, i)| (0..3).map(move |k| ((i * 3 + k) as u8, want[i][k])));
    let writes = writes.filter(|&(reg, val)| known(reg) != Some(val)).map(|(reg, val)| (FURY_REG_LED + reg, val));
    (writes.collect(), more)
}

enum Job {
    Effect(RgbApplyParams),
    /// Solo cambia el color y el brillo, con la RAM ya en un color fijo: seis registros en vez de trece.
    Color(Option<String>, [u8; 3], u8),
    /// Un color por LED, con los módulos seguidos, y el brillo.
    Leds(Option<String>, Vec<[u8; 3]>, u8),
    /// Lo mismo, empezando por lo que más cambia.
    Follow(Option<String>, Vec<[u8; 3]>, u8),
}

#[derive(Default)]
struct Desk {
    job: Option<Job>,
    busy: bool,
    failed: bool,
    running: bool,
    /// Llegó un encargo, o se olvidó el que había, mientras se escribía.
    changed: bool,
}

/// La RAM tarda, así que se le habla desde su propio hilo: los ventiladores no esperan por ella. Solo se
/// guarda el último encargo; si llega otro antes de empezarlo, lo sustituye.
#[derive(Default)]
pub struct Ram {
    desk: Arc<(Mutex<Desk>, Condvar)>,
}

impl Ram {
    pub fn effect(&self, params: RgbApplyParams) {
        self.post(Some(Job::Effect(params)));
    }

    pub fn color(&self, zone: Option<String>, color: [u8; 3], brightness: u8) {
        self.post(Some(Job::Color(zone, color, brightness)));
    }

    pub fn leds(&self, zone: Option<String>, leds: Vec<[u8; 3]>, brightness: u8) {
        self.post(Some(Job::Leds(zone, leds, brightness)));
    }

    pub fn follow(&self, zone: Option<String>, leds: Vec<[u8; 3]>, brightness: u8) {
        self.post(Some(Job::Follow(zone, leds, brightness)));
    }

    /// Olvida lo pendiente y, si nadie más usa la RAM, cierra PawnIO al cabo de un rato.
    pub fn clear(&self) {
        self.post(None);
    }

    pub fn busy(&self) -> bool {
        let desk = self.desk.0.lock().unwrap();
        desk.busy || desk.job.is_some()
    }

    /// Si falló el último encargo. Preguntarlo lo olvida.
    pub fn failed(&self) -> bool {
        std::mem::take(&mut self.desk.0.lock().unwrap().failed)
    }

    fn post(&self, job: Option<Job>) {
        let mut desk = self.desk.0.lock().unwrap();
        desk.job = job;
        desk.changed = true;
        if !std::mem::replace(&mut desk.running, true) {
            let shared = Arc::clone(&self.desk);
            thread::spawn(move || serve(&shared));
        }
        self.desk.1.notify_one();
    }
}

fn serve((desk, bell): &(Mutex<Desk>, Condvar)) {
    loop {
        let (mut d, wait) = bell.wait_timeout_while(desk.lock().unwrap(), KEEP_BUS, |d| d.job.is_none()).unwrap();
        if wait.timed_out() && d.job.is_none() {
            // Sin encargos no hace falta ni el hilo.
            d.running = false;
            drop(d);
            return release();
        }
        d.busy = true;
        drop(d);
        // El encargo se recoge ya con la RAM reservada: así uno viejo nunca pisa a otro posterior.
        let take = || {
            let mut d = desk.lock().unwrap();
            d.changed = false;
            d.job.take()
        };
        let result = with_bus(false, |bus| match take() {
            Some(Job::Follow(zone, leds, brightness)) => {
                if bus.follow(zone.as_deref(), &leds, brightness)? {
                    let mut d = desk.lock().unwrap();
                    if !d.changed {
                        d.job = Some(Job::Follow(zone, leds, brightness));
                    }
                }
                Ok(())
            }
            Some(Job::Effect(p)) => bus.effect(&p).map(drop),
            Some(Job::Leds(zone, leds, brightness)) => bus.draw(zone.as_deref(), &leds, brightness),
            Some(Job::Color(zone, c, brightness)) => {
                let slots = bus.slots(zone.as_deref());
                let colors = (0..3).map(|k| (FURY_REG_MODE_BASE_RED + k as u8, c[k]));
                let begin = (FURY_REG_APPLY, FURY_BEGIN_TRANSFER);
                let end = [(FURY_REG_BRIGHTNESS, brightness), (FURY_REG_APPLY, FURY_END_TRANSFER)];
                for (reg, val) in [begin].into_iter().chain(colors).chain(end) {
                    bus.write_all(slots.iter().map(|&a| (a, reg, val)))?;
                }
                Ok(())
            }
            None => Ok(()),
        });
        let mut d = desk.lock().unwrap();
        d.busy = false;
        if result.is_err() {
            d.job = None;
            d.failed = true;
        }
    }
}

/// Hay módulos que se pueden manejar.
pub fn present() -> bool {
    with_bus(false, |bus| Ok(!bus.cached_slots.is_empty())).unwrap_or(false)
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
        with_bus(false, |bus| bus.effect(params))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::anyhow;
    use crate::rgb::effects::{DARK, ram_frame};
    use std::time::Instant;

    /// Solo lee: dice si cada módulo se identifica. Un módulo sano da 10, 11, 12 o 15 en el registro 6.
    #[test]
    #[ignore = "lee el bus de la RAM de este PC"]
    fn estado_de_la_ram() {
        let out = with_bus(false, |bus| {
            let mut out = format!("detectados {:x?}\n", bus.cached_slots);
            for a in FURY_BASE_ADDR_DDR5..FURY_BASE_ADDR_DDR5 + 8 {
                for reg in 1..=7 {
                    thread::sleep(Duration::from_millis(30));
                    out += &bus.read_word_data(a, reg).map_or("---- ".into(), |w| format!("{w:04x} "));
                }
                out += &format!("< {a:x}\n");
            }
            Ok(out)
        });
        std::fs::write(std::env::var("SALIDA").unwrap(), out.unwrap()).unwrap();
    }

    /// Dibuja la carga unos segundos, relee los LEDs y comprueba que no se ha tocado nada más.
    /// Necesita permisos de administrador; el resultado va al archivo de la variable `SALIDA`.
    #[test]
    #[ignore = "cambia las luces de la RAM de este PC"]
    fn la_ram_guarda_lo_que_se_le_dibuja() {
        let mut out = String::new();
        let run = |out: &mut String, bus: &mut PawnIoSmbus| -> Result<bool> {
            *out += &format!("módulos: {:x?}\n", bus.cached_slots);
            // Sin identificar no se escribe nada: podría estar en mal estado.
            if bus.cached_slots.is_empty() {
                bail!("ningún módulo se identifica");
            }
            let read = |bus: &PawnIoSmbus, a: u8, reg: u8| bus.fury_read_reg(a, reg);
            let ids = |bus: &PawnIoSmbus| -> Vec<Option<u8>> { bus.cached_slots.iter().map(|&a| bus.identify(a)).collect() };
            let healthy = |bus: &PawnIoSmbus, before: &[Option<u8>], when: &str| {
                let now = ids(bus);
                if now != before { Err(anyhow!("{when} dejó de identificarse: {before:x?} → {now:x?}")) } else { Ok(()) }
            };
            let before = ids(bus);
            *out += &format!("identidad {before:x?}\n");
            bus.effect(&RgbApplyParams { effect: RgbEffect::Off, ..Default::default() })?;
            healthy(bus, &before, "tras apagar")?;
            let p = RgbApplyParams { effect: RgbEffect::Fill, r: 255, g: 40, b: 0, brightness: 60, ..Default::default() };
            let (start, mut n, mut worst) = (Instant::now(), 0, Duration::ZERO);
            // Cinco tandas de un segundo; entre una y otra se comprueba que todo sigue bien.
            for second in 0..5 {
                let round = Instant::now();
                while round.elapsed() < Duration::from_secs(1) {
                    let t = Instant::now();
                    let (leds, level) = ram_frame(&p, &DARK, start.elapsed().as_secs_f64());
                    bus.draw(None, &leds, level)?;
                    n += 1;
                    if second > 0 {
                        worst = worst.max(t.elapsed());
                    }
                    thread::sleep(Duration::from_millis(50).saturating_sub(t.elapsed()));
                }
                healthy(bus, &before, &format!("en el segundo {second}"))?;
            }
            *out += &format!("{:.1} cuadros/s, el peor tarda {worst:?}\n", n as f32 / start.elapsed().as_secs_f32());
            let leds: Vec<[u8; 3]> = (0..24).map(|i| [i * 9 + 5, 250 - i * 8, i * 3 + 90]).collect();
            bus.draw(None, &leds, 60)?;
            bus.write_all(bus.cached_slots.clone().into_iter().map(|a| (a, FURY_REG_APPLY, FURY_BEGIN_TRANSFER)))?;
            let mut same = 0;
            for (m, &a) in bus.cached_slots.iter().enumerate() {
                let got: Vec<_> = (0..36u8).map(|i| read(bus, a, FURY_REG_LED + i)).collect();
                same += got.iter().zip(leds[m * 12..].as_flattened()).filter(|(g, w)| **g == Some(**w)).count();
                *out += &format!("{a:x}: {got:?}\n");
            }
            bus.write_all(bus.cached_slots.clone().into_iter().map(|a| (a, FURY_REG_APPLY, FURY_END_TRANSFER)))?;
            *out += &format!("LEDs iguales: {same}/{}\n", bus.cached_slots.len() * 36);
            for effect in [RgbEffect::Static, RgbEffect::Rainbow, RgbEffect::Breathing, RgbEffect::Off] {
                let t = Instant::now();
                bus.effect(&RgbApplyParams { effect, ..Default::default() })?;
                *out += &format!("{effect:?} se pone en {:?}\n", t.elapsed());
                healthy(bus, &before, "al cambiar de efecto")?;
            }
            // Los colores de cada LED tienen que seguir ahí, porque no se vuelven a enviar.
            bus.write_all(bus.cached_slots.clone().into_iter().map(|a| (a, FURY_REG_APPLY, FURY_BEGIN_TRANSFER)))?;
            let kept = (0..36u8).filter(|i| {
                let old = leds.as_flattened()[*i as usize];
                read(bus, bus.cached_slots[0], FURY_REG_LED + i) == Some(old)
            });
            let kept = kept.count();
            bus.write_all(bus.cached_slots.clone().into_iter().map(|a| (a, FURY_REG_APPLY, FURY_END_TRANSFER)))?;
            *out += &format!("tras otros efectos quedan {kept}/36 colores\n");
            same -= 36 - kept;
            Ok(same == bus.cached_slots.len() * 36)
        };
        let ok = with_bus(false, |bus| run(&mut out, bus));
        out += &format!("{ok:?}\n");
        std::fs::write(std::env::var("SALIDA").unwrap(), &out).unwrap();
        assert!(ok.is_ok_and(|same| same), "{out}");
    }

    #[test]
    fn se_cambia_antes_lo_que_mas_se_nota() {
        let want: Vec<[u8; 3]> = (0..12).map(|i| [i * 2 + 3; 3]).collect();
        let mut regs = [Some(0); 36];
        let mut rounds = 0;
        loop {
            let (writes, more) = biggest_changes(&want, |i| regs[i as usize]);
            assert!(writes.len() <= BATCH * 3);
            for (reg, val) in writes {
                regs[(reg - FURY_REG_LED) as usize] = Some(val);
            }
            assert!(rounds > 0 || (regs[33] == Some(25) && regs[0] == Some(0)));
            rounds += 1;
            if !more {
                break;
            }
        }
        assert_eq!(rounds, 12 / BATCH);
        assert!((0..36).all(|i| regs[i] == Some(want[i / 3][i % 3])));
        // Un escalón de diferencia no se manda; apagarse, sí.
        let mut next: Vec<_> = want.iter().map(|c| c.map(|v| v + 1)).collect();
        next[5] = [0; 3];
        assert_eq!(biggest_changes(&next, |i| regs[i as usize]), ((15..18).map(|r| (FURY_REG_LED + r, 0)).collect(), false));
        // De lo que no se sabe cómo está se escribe todo.
        assert_eq!(biggest_changes(&[[0; 3]], |_| None).0.len(), 3);
    }
}
