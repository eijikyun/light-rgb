//! Teclado AULA S75 Pro por cable. Se le manda el color de cada tecla en vivo, con la misma orden que usa
//! el programa oficial en su modo música: no se guarda nada en el teclado.
//!
//! Protocolo descrito por los proyectos AulaToolkit (livvaa) y aula-s75-controller (onlyKaizz).

use super::effects::{SECTORS, keyboard_frame};
use super::{Direct, RgbApplyParams, RgbBackend, RgbDeviceInfo};
use anyhow::{Context, Result, bail};
use hidapi::{HidApi, HidDevice};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

/// Tecla: número de LED, izquierda, arriba y ancho. Todas miden `KEY_HEIGHT` de alto.
#[rustfmt::skip]
pub const KEYS: [(u8, u16, u16, u16); 80] = [
    (1, 0, 0, 30), (2, 46, 0, 30), (3, 83, 0, 30), (4, 120, 0, 30), (5, 157, 0, 30), (6, 205, 0, 30),
    (7, 242, 0, 30), (8, 279, 0, 30), (9, 316, 0, 30), (10, 364, 0, 30), (11, 401, 0, 30), (12, 438, 0, 30),
    (13, 475, 0, 30), (119, 521, 0, 30), (19, 0, 51, 30), (20, 37, 51, 30), (21, 74, 51, 30), (22, 111, 51, 30),
    (23, 148, 51, 30), (24, 185, 51, 30), (25, 222, 51, 30), (26, 259, 51, 30), (27, 296, 51, 30), (28, 334, 51, 30),
    (29, 372, 51, 30), (30, 409, 51, 30), (31, 446, 51, 30), (103, 484, 51, 67), (117, 575, 51, 30), (37, 0, 89, 48),
    (38, 56, 89, 30), (39, 93, 89, 30), (40, 130, 89, 30), (41, 167, 89, 30), (42, 204, 89, 30), (43, 241, 89, 30),
    (44, 279, 89, 30), (45, 316, 89, 30), (46, 353, 89, 30), (47, 390, 89, 30), (48, 427, 89, 30), (49, 465, 89, 30),
    (67, 503, 89, 48), (120, 575, 89, 30), (55, 0, 125, 58), (56, 65, 125, 30), (57, 102, 125, 30), (58, 140, 125, 30),
    (59, 177, 125, 30), (60, 214, 125, 30), (61, 251, 125, 30), (62, 288, 125, 30), (63, 325, 125, 30), (64, 363, 125, 30),
    (65, 400, 125, 30), (66, 437, 125, 30), (85, 474, 125, 77), (73, 0, 163, 77), (74, 84, 163, 30), (75, 122, 163, 30),
    (76, 159, 163, 30), (77, 196, 163, 30), (78, 233, 163, 30), (79, 270, 163, 30), (80, 307, 163, 30), (81, 345, 163, 30),
    (82, 382, 163, 30), (83, 419, 163, 30), (84, 457, 163, 58), (101, 529, 170, 30), (91, 0, 201, 40), (92, 47, 201, 40),
    (93, 94, 201, 40), (94, 140, 201, 224), (95, 374, 201, 30), (96, 411, 201, 30), (98, 448, 201, 30), (99, 491, 206, 30),
    (100, 529, 206, 30), (102, 567, 206, 30),
];
pub const KEY_HEIGHT: u16 = 30;
/// Tamaño del plano en el que se colocan las teclas.
pub const SIZE: (u16, u16) = (605, 236);

/// Centro de una tecla, de 0 a 1 a lo ancho y a lo alto.
pub fn place(key: usize) -> (f32, f32) {
    let (_, x, y, w) = KEYS[key];
    ((x as f32 + w as f32 / 2.0) / SIZE.0 as f32, (y + KEY_HEIGHT / 2) as f32 / SIZE.1 as f32)
}

const ID: &str = "aula:0c45:800a";

pub fn is(device_id: &str) -> bool {
    device_id == ID
}

const VID: u16 = 0x0C45;
const PID: u16 = 0x800A;
/// Otros teclados comparten los números de arriba, pero no el nombre.
const PRODUCT: &str = "AULA-S75Pro";
const USAGE_PAGE: u16 = 0xFF13;

const LIVE: u8 = 0x20;
const LIVE_PACKETS: usize = 8;
const END: u8 = 0x02;
/// Lo que necesita para preparar cada respuesta.
const PAUSE: Duration = Duration::from_millis(5);
/// Sin este respiro entre paquetes rechaza uno de cada tres cuadros.
const PACKET_PAUSE: Duration = Duration::from_millis(1);

/// El teclado suelta el color en vivo entre 4 y 5 s después del último cuadro y vuelve a su propio efecto.
/// Un color quieto se repasa antes: si se llega tarde, parpadea.
const HOLD: Duration = Duration::from_secs(2);

struct Keyboard {
    dev: HidDevice,
}

impl Keyboard {
    fn open() -> Result<Self> {
        let api = HidApi::new()?;
        let info = api
            .device_list()
            .find(|d| {
                (d.vendor_id(), d.product_id(), d.usage_page()) == (VID, PID, USAGE_PAGE) && d.product_string() == Some(PRODUCT)
            })
            .context("El teclado no está conectado por cable")?;
        Ok(Self { dev: info.open_device(&api).context("No se pudo abrir el teclado")? })
    }

    fn send(&self, data: &[u8]) -> Result<()> {
        let mut report = [0u8; 65];
        report[1..1 + data.len()].copy_from_slice(data);
        self.dev.send_feature_report(&report).context("El teclado dejó de responder")
    }

    fn read(&self) -> Result<[u8; 64]> {
        let mut report = [0u8; 65];
        self.dev.get_feature_report(&mut report).context("El teclado dejó de responder")?;
        Ok(std::array::from_fn(|i| report[i + 1]))
    }

    /// Manda una orden y devuelve si la acepta. En falso, está ocupado.
    fn command(&self, op: u8, packets: usize) -> Result<bool> {
        let mut data = [0u8; 10];
        (data[0], data[1], data[8]) = (0x04, op, packets as u8);
        self.send(&data)?;
        thread::sleep(PAUSE);
        let ack = self.read()?;
        match (ack[1] == op, ack[3]) {
            (true, 0x01) => Ok(true),
            (_, 0xFF) => Ok(false),
            _ => bail!("El teclado no reconoce la orden {op:02x}: {:02x?}", &ack[..8]),
        }
    }

    /// Un cuadro: un color por tecla, en el orden de `KEYS`. En falso, estaba ocupado y se ha saltado.
    fn show(&self, colors: &[[u8; 3]]) -> Result<bool> {
        for retry in 0..3 {
            if retry > 0 {
                thread::sleep(PAUSE * 4);
            }
            if !self.command(LIVE, LIVE_PACKETS)? {
                continue;
            }
            let mut data = [0u8; LIVE_PACKETS * 64];
            for ((slot, key), c) in data.as_chunks_mut::<4>().0.iter_mut().zip(&KEYS).zip(colors) {
                *slot = [key.0, c[0], c[1], c[2]];
            }
            for packet in data.as_chunks::<64>().0 {
                self.send(packet)?;
                thread::sleep(PACKET_PAUSE);
            }
            thread::sleep(PAUSE);
            // Al terminar a veces contesta que está ocupado; el cuadro ya está puesto.
            let _ = self.command(END, 0);
            return Ok(true);
        }
        Ok(false)
    }
}

#[derive(Default)]
struct Desk {
    frame: Option<Vec<[u8; 3]>>,
    closed: bool,
    lost: bool,
}

/// Cada cuadro ocupa al teclado la mitad del tiempo, así que se le habla desde su propio hilo. Solo se
/// guarda el último.
pub struct KeyboardDirect {
    desk: Arc<(Mutex<Desk>, Condvar)>,
}

impl KeyboardDirect {
    pub fn open() -> Result<Self> {
        let keyboard = Keyboard::open()?;
        let desk = Arc::new((Mutex::new(Desk::default()), Condvar::new()));
        let shared = Arc::clone(&desk);
        thread::spawn(move || {
            if serve(&keyboard, &shared).is_err() {
                shared.0.lock().unwrap().lost = true;
            }
        });
        Ok(Self { desk })
    }
}

fn serve(keyboard: &Keyboard, (desk, bell): &(Mutex<Desk>, Condvar)) -> Result<()> {
    let mut last: Option<Vec<[u8; 3]>> = None;
    loop {
        let (mut d, _) = bell.wait_timeout_while(desk.lock().unwrap(), HOLD, |d| d.frame.is_none() && !d.closed).unwrap();
        // Al cerrar, antes se manda lo que quede.
        if d.closed && d.frame.is_none() {
            return Ok(());
        }
        let frame = d.frame.take().or(last.take());
        drop(d);
        if let Some(frame) = frame {
            if !keyboard.show(&frame)? {
                desk.lock().unwrap().frame.get_or_insert_with(|| frame.clone());
            }
            last = Some(frame);
        }
    }
}

impl Direct for KeyboardDirect {
    fn enter(&mut self, _zone: Option<&str>) -> Result<()> {
        Ok(())
    }

    /// No hay nada que devolver: al dejar de mandarle colores, vuelve solo a su efecto.
    fn leave(&mut self) -> Result<bool> {
        Ok(false)
    }

    fn send(&mut self, leds: &[[u8; 3]]) -> Result<()> {
        if !self.alive() {
            bail!("El teclado dejó de responder");
        }
        self.desk.0.lock().unwrap().frame = Some(leds.to_vec());
        self.desk.1.notify_one();
        Ok(())
    }

    fn alive(&self) -> bool {
        !self.desk.0.lock().unwrap().lost
    }
}

impl Drop for KeyboardDirect {
    fn drop(&mut self) {
        self.desk.0.lock().unwrap().closed = true;
        self.desk.1.notify_one();
    }
}

pub struct KeyboardBackend;

impl RgbBackend for KeyboardBackend {
    fn probe(&self) -> Vec<RgbDeviceInfo> {
        if Keyboard::open().is_err() {
            return Vec::new();
        }
        vec![RgbDeviceInfo {
            id: ID.into(),
            vendor: "Teclado".into(),
            name: "Teclado AULA S75 Pro".into(),
            bus: "USB HID".into(),
            protocol: format!("{} teclas", KEYS.len()),
            zones: Vec::new(),
            default_selected: false,
        }]
    }

    fn handles(&self, device_id: &str) -> bool {
        is(device_id)
    }

    /// Deja puesto un cuadro del efecto, quieto. Moverlo es cosa del motor.
    fn apply(&self, _device_id: &str, params: &RgbApplyParams) -> Result<String> {
        let mut leds = Vec::new();
        keyboard_frame(params, &[[0.0; 3]; SECTORS], 0.0, &mut leds);
        if !Keyboard::open()?.show(&leds)? {
            bail!("El teclado está ocupado");
        }
        Ok("Teclado al día".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rgb::RgbEffect;
    use std::time::Instant;

    const READ: u8 = 0xF5;

    impl Keyboard {
        /// Color que muestra ahora cada tecla.
        fn shown(&self) -> Option<Vec<[u8; 3]>> {
            (0..6).find_map(|_| {
                thread::sleep(Duration::from_millis(20));
                self.command(READ, 9).ok().filter(|ok| *ok)?;
                let mut all = Vec::new();
                for _ in 0..9 {
                    thread::sleep(Duration::from_millis(1));
                    all.extend(self.read().ok()?);
                }
                self.command(END, 0).ok()?;
                let at = |led: u8| all.as_chunks::<4>().0.iter().find(|c| c[0] == led).map(|c| [c[1], c[2], c[3]]);
                KEYS.iter().map(|k| at(k.0)).collect()
            })
        }
    }

    /// Mueve un arcoíris, comprueba que llega y que un color fijo se mantiene.
    #[test]
    #[ignore = "cambia las luces del teclado de este PC"]
    fn el_teclado_sigue_los_colores() {
        let mut direct = KeyboardDirect::open().unwrap();
        let mut leds = Vec::new();
        let p = RgbApplyParams { effect: RgbEffect::Rainbow, brightness: 80, ..Default::default() };
        let start = Instant::now();
        let mut taken = 0;
        for i in 1..=100u32 {
            keyboard_frame(&p, &[[0.0; 3]; SECTORS], start.elapsed().as_secs_f64(), &mut leds);
            taken += direct.desk.0.lock().unwrap().frame.is_none() as u32;
            direct.send(&leds).unwrap();
            thread::sleep((Duration::from_millis(50) * i).saturating_sub(start.elapsed()));
        }
        eprintln!("{taken} de 100 cuadros a tiempo");
        // Va justo de tiempo: alguno se salta y sale el siguiente.
        assert!(taken > 75 && direct.alive());
        let last: Vec<[u8; 3]> = (0..80).map(|i| [i * 3, 90, 200 - i * 2]).collect();
        direct.send(&last).unwrap();
        // Aguanta quieto más de lo que dura un cuadro suelto.
        thread::sleep(HOLD * 5 + Duration::from_secs(1));
        assert!(direct.alive());
        drop(direct);
        thread::sleep(Duration::from_millis(400));
        assert_eq!(Keyboard::open().unwrap().shown().unwrap(), last, "cada tecla enseña su color");
        KeyboardBackend.apply(ID, &RgbApplyParams { r: 255, g: 255, b: 255, brightness: 50, ..Default::default() }).unwrap();
        assert_eq!(Keyboard::open().unwrap().shown().unwrap(), vec![[128; 3]; 80]);
        // Sin repaso, lo suelta.
        thread::sleep(Duration::from_secs(6));
        assert_ne!(Keyboard::open().unwrap().shown().unwrap(), vec![[128; 3]; 80]);
    }
}
