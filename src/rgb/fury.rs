use super::{Motion, RgbApplyParams, RgbBackend, RgbDeviceInfo, RgbEffect};
use anyhow::{Context, Result, bail};
use libloading::{Library, Symbol};
use std::ffi::{CString, c_char, c_void};
use std::path::Path;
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
/// Modo en el que la RAM espera un color por LED.
const FURY_MODE_DIRECT: u8 = 0x10;
/// Respiro entre dos registros del mismo módulo. Escribiéndole sin pausa, el controlador deja de
/// identificarse bien: no bajarlo sin medirlo antes.
const FURY_STEP_DELAY: Duration = Duration::from_millis(16);
/// Diferencia de color que no se nota y no merece una escritura.
const SAME: u8 = 3;
/// Tiempo sin tocar la RAM antes de cerrar PawnIO, que ocupa 6 MB.
const KEEP_BUS: Duration = Duration::from_secs(10);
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
    /// Lo último que se envió LED a LED a cada módulo; vacío si la RAM va con sus propios efectos.
    drawn: Vec<Drawn>,
}

struct Drawn {
    addr: u8,
    leds: [u8; MODULE_LEDS * 3],
    brightness: u8,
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
                drawn: Vec::new(),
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
        for retry in 1..=3 {
            if self.write_byte_data(addr, reg, val).is_ok() {
                return true;
            }
            thread::sleep(FURY_STEP_DELAY * retry);
        }
        false
    }

    /// Lee un registro. El dato viene en el byte alto; el bajo es siempre el mismo.
    fn fury_read_reg(&self, addr: u8, reg: u8) -> Option<u8> {
        (1..=3).find_map(|retry| {
            let word = self.read_word_data(addr, reg).ok();
            thread::sleep(FURY_STEP_DELAY * retry);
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

    /// Escribe un registro en varios módulos y espera lo que necesitan.
    fn write_all(&self, writes: impl Iterator<Item = (u8, u8, u8)>) -> Result<()> {
        let mut any = false;
        for (addr, reg, val) in writes {
            if !self.fury_write_reg(addr, reg, val) {
                bail!("La RAM dejó de responder");
            }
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
        let fresh = !self.drawn.iter().map(|d| d.addr).eq(slots.iter().copied());
        let mut drawn = std::mem::take(&mut self.drawn);
        if fresh {
            drawn = slots.iter().map(|&addr| Drawn { addr, leds: [0; MODULE_LEDS * 3], brightness }).collect();
        }
        let wanted: Vec<&[u8]> = slots
            .iter()
            .map(|a| {
                let module = self.cached_slots.iter().position(|s| s == a).unwrap_or(0) * MODULE_LEDS;
                leds.get(module..module + MODULE_LEDS).map_or(&[][..], |l| l.as_flattened())
            })
            .collect();
        let changes = |old: u8, new: u8| fresh || old.abs_diff(new) >= SAME || (new == 0 && old != 0);
        let every = |reg: u8, val: u8| slots.iter().map(move |&a| (a, reg, val));
        self.write_all(every(FURY_REG_APPLY, FURY_BEGIN_TRANSFER))?;
        if fresh {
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
        }
        for i in 0..MODULE_LEDS * 3 {
            let writes = drawn.iter_mut().zip(&wanted).filter_map(|(d, w)| {
                let new = *w.get(i)?;
                changes(d.leds[i], new).then(|| {
                    d.leds[i] = new;
                    (d.addr, FURY_REG_LED + i as u8, new)
                })
            });
            self.write_all(writes)?;
        }
        if fresh || drawn[0].brightness != brightness {
            self.write_all(every(FURY_REG_BRIGHTNESS, brightness))?;
            drawn.iter_mut().for_each(|d| d.brightness = brightness);
        }
        self.write_all(every(FURY_REG_APPLY, FURY_END_TRANSFER))?;
        self.drawn = drawn;
        Ok(())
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
        self.drawn.clear();
        for (reg, val) in ram_steps(params) {
            self.write_all(slots.iter().map(|&a| (a, reg, val)))?;
        }
        Ok(format!("{}× {}", slots.len(), self.cached_model))
    }

    fn rescan_slots(&mut self) {
        let mut found = Vec::new();
        let mut model_code: Option<u8> = None;

        for offset in 0..8u8 {
            let addr = FURY_BASE_ADDR_DDR5 + offset;
            // Recién usado, el controlador puede no contestar a la primera.
            let read = || self.read_word_data(addr, FURY_REG_MODEL);
            let word = read().or_else(|_| {
                thread::sleep(FURY_STEP_DELAY);
                read()
            });
            if let Ok(word) = word {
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
    let _timer = FineTimer::new();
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

/// Trabajo para el hilo de la RAM.
enum Job {
    Effect(RgbApplyParams),
    /// Solo cambia el color, con la RAM ya en un color fijo: cinco registros en vez de trece.
    Color(Option<String>, [u8; 3]),
    /// Un color por LED, con los módulos seguidos, y el brillo.
    Leds(Option<String>, Vec<[u8; 3]>, u8),
}

#[derive(Default)]
struct Desk {
    job: Option<Job>,
    busy: bool,
    failed: bool,
    running: bool,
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

    pub fn color(&self, zone: Option<String>, color: [u8; 3]) {
        self.post(Some(Job::Color(zone, color)));
    }

    pub fn leds(&self, zone: Option<String>, leds: Vec<[u8; 3]>, brightness: u8) {
        self.post(Some(Job::Leds(zone, leds, brightness)));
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
        let result = with_bus(false, |bus| match desk.lock().unwrap().job.take() {
            Some(Job::Effect(p)) => bus.effect(&p).map(drop),
            Some(Job::Leds(zone, leds, brightness)) => bus.draw(zone.as_deref(), &leds, brightness),
            Some(Job::Color(zone, c)) => {
                let slots = bus.slots(zone.as_deref());
                let colors = (0..3).map(|k| (FURY_REG_MODE_BASE_RED + k as u8, c[k]));
                let begin = (FURY_REG_APPLY, FURY_BEGIN_TRANSFER);
                for (reg, val) in [begin].into_iter().chain(colors).chain([(FURY_REG_APPLY, FURY_END_TRANSFER)]) {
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
    use crate::rgb::effects::{SECTORS, ram_frame};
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
        let mut run = |bus: &mut PawnIoSmbus| -> Result<bool> {
            out += &format!("módulos: {:x?}\n", bus.cached_slots);
            // Sin identificar no se escribe nada: podría estar en mal estado.
            if bus.cached_slots.is_empty() {
                bail!("ningún módulo se identifica");
            }
            let read = |bus: &PawnIoSmbus, a: u8, reg: u8| {
                (0..4).find_map(|_| {
                    thread::sleep(Duration::from_millis(20));
                    bus.read_word_data(a, reg).ok().map(|w| (w >> 8) as u8)
                })
            };
            // Fuera de una escritura, los registros 1 a 6 dicen «FURY» y el modelo.
            let ids = |bus: &PawnIoSmbus| -> Vec<Option<u8>> {
                bus.cached_slots.iter().flat_map(|&a| (1..7).map(move |r| (a, r))).map(|(a, r)| read(bus, a, r)).collect()
            };
            let healthy = |bus: &PawnIoSmbus, before: &[Option<u8>], when: &str| {
                let now = ids(bus);
                if now != before { Err(anyhow!("{when} la identidad cambió: {before:x?} → {now:x?}")) } else { Ok(()) }
            };
            let before = ids(bus);
            out += &format!("identidad {before:x?}\n");
            bus.effect(&RgbApplyParams { effect: RgbEffect::Off, ..Default::default() })?;
            healthy(bus, &before, "tras apagar")?;
            let p = RgbApplyParams { effect: RgbEffect::Fill, r: 255, g: 40, b: 0, brightness: 60, ..Default::default() };
            let (start, mut n, mut worst) = (Instant::now(), 0, Duration::ZERO);
            // Doce tandas de un segundo; entre una y otra se comprueba que todo sigue bien.
            for second in 0..12 {
                let round = Instant::now();
                while round.elapsed() < Duration::from_secs(1) {
                    let t = Instant::now();
                    let (leds, level) = ram_frame(&p, &[[0.0; 3]; SECTORS], start.elapsed().as_secs_f64());
                    bus.draw(None, &leds, level)?;
                    n += 1;
                    if second > 0 {
                        worst = worst.max(t.elapsed());
                    }
                    thread::sleep(Duration::from_millis(50).saturating_sub(t.elapsed()));
                }
                healthy(bus, &before, &format!("en el segundo {second}"))?;
            }
            out += &format!("{:.1} cuadros/s, el peor tarda {worst:?}\n", n as f32 / 12.0);
            let leds: Vec<[u8; 3]> = (0..24).map(|i| [i * 9 + 5, 250 - i * 8, i * 3 + 90]).collect();
            bus.draw(None, &leds, 60)?;
            bus.write_all(bus.cached_slots.iter().map(|&a| (a, FURY_REG_APPLY, FURY_BEGIN_TRANSFER)))?;
            let mut same = 0;
            for (m, &a) in bus.cached_slots.iter().enumerate() {
                let got: Vec<_> = (0..36u8).map(|i| read(bus, a, FURY_REG_LED + i)).collect();
                same += got.iter().zip(leds[m * 12..].as_flattened()).filter(|(g, w)| **g == Some(**w)).count();
                out += &format!("{a:x}: {got:?}\n");
            }
            bus.write_all(bus.cached_slots.iter().map(|&a| (a, FURY_REG_APPLY, FURY_END_TRANSFER)))?;
            out += &format!("LEDs iguales: {same}/{}\n", bus.cached_slots.len() * 36);
            bus.effect(&RgbApplyParams { effect: RgbEffect::Off, ..Default::default() })?;
            healthy(bus, &before, "al acabar")?;
            Ok(same == bus.cached_slots.len() * 36)
        };
        let ok = with_bus(false, &mut run);
        out += &format!("{ok:?}\n");
        std::fs::write(std::env::var("SALIDA").unwrap(), &out).unwrap();
        assert!(ok.unwrap(), "{out}");
    }
}
