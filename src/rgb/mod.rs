pub mod asrock;
pub mod asus;
pub mod effects;
pub mod engine;
pub mod fury;
pub mod gigabyte;
pub mod keyboard;
pub mod msi;
mod screen;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RgbEffect {
    #[default]
    Static,
    Breathing,
    Rainbow,
    Off,
    /// Una luz con cola da vueltas alrededor del ventilador.
    Spin,
    /// Dos luces enfrentadas, cada una con su color.
    DoubleSpin,
    RainbowSpin,
    Heartbeat,
    /// Todas las luces recorren juntas el arcoíris.
    Cycle,
    Wave,
    /// Una luz va y viene.
    Bounce,
    /// El ventilador se llena de luz y se apaga.
    Fill,
    /// Mitades de dos colores que se cambian el sitio.
    Alternate,
    Twinkle,
    Fire,
    Aurora,
    Storm,
    /// Los colores de la pantalla, cada lado en su lado del ventilador.
    Screen,
    /// Reacciona a la música. No se elige: lo ponen el modo pantalla y la mascota cuando suena.
    Music,
    /// Creado por el usuario; va en `RgbApplyParams::custom`.
    Custom,
}

impl RgbEffect {
    #[cfg(test)]
    pub const ALL: [Self; 18] = [
        Self::Static, Self::Breathing, Self::Rainbow, Self::Off, Self::Spin, Self::DoubleSpin, Self::RainbowSpin,
        Self::Heartbeat, Self::Cycle, Self::Wave, Self::Bounce, Self::Fill, Self::Alternate, Self::Twinkle, Self::Fire,
        Self::Aurora, Self::Storm, Self::Screen,
    ];

    /// Lo calcula el programa cuadro a cuadro; los demás los hace el propio aparato.
    pub fn animated(self) -> bool {
        self.basic() != self
    }

    /// El efecto más parecido de los que entienden todos los aparatos.
    pub fn basic(self) -> Self {
        match self {
            Self::Static | Self::Breathing | Self::Rainbow | Self::Off => self,
            Self::RainbowSpin | Self::Cycle | Self::Aurora => Self::Rainbow,
            Self::Screen | Self::Music => Self::Static,
            _ => Self::Breathing,
        }
    }

    pub fn uses_color(self) -> bool {
        !matches!(self, Self::Rainbow | Self::RainbowSpin | Self::Cycle | Self::Fire | Self::Aurora | Self::Custom | Self::Screen | Self::Music | Self::Off)
    }

    pub fn uses_second_color(self) -> bool {
        matches!(self, Self::DoubleSpin | Self::Wave | Self::Alternate | Self::Twinkle)
    }

    pub fn has_direction(self) -> bool {
        matches!(self, Self::Spin | Self::DoubleSpin | Self::RainbowSpin | Self::Wave | Self::Fill | Self::Aurora | Self::Custom)
    }
}

/// Lo que reconoce el modo pantalla, además de los colores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Detect {
    pub sirens: bool,
    pub lightning: bool,
    pub rain: bool,
    /// Con un reproductor sonando, las luces siguen la música en vez de la pantalla.
    pub music: bool,
}

impl Default for Detect {
    fn default() -> Self {
        Self { sirens: true, lightning: true, rain: true, music: true }
    }
}

/// Cómo se mueven los colores de un efecto personalizado.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Motion {
    #[default]
    Spin,
    /// Los colores pasan de un ventilador al siguiente.
    Wave,
    Bounce,
    /// Todas las luces cambian juntas de un color a otro.
    Fade,
    /// Un color en cada pulso.
    Pulse,
    Twinkle,
    Still,
}

impl Motion {
    /// La luz ocupa solo una parte del ventilador.
    pub fn has_width(self) -> bool {
        matches!(self, Self::Spin | Self::Bounce)
    }
}

pub const MAX_COLORS: usize = 8;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CustomEffect {
    pub id: String,
    pub name: String,
    /// Entre 1 y `MAX_COLORS`.
    pub colors: Vec<[u8; 3]>,
    pub motion: Motion,
    /// Mezcla un color con el siguiente en vez de cortar.
    pub smooth: bool,
    /// Parte del ventilador que ocupa la luz, en %.
    pub width: u8,
    /// Dibujado LED a LED; entonces `colors` y `width` no cuentan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paint: Option<Paint>,
}

/// Un color por LED. Si hay más ventiladores o módulos que dibujados, se repiten.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Paint {
    pub ram: Vec<Vec<[u8; 3]>>,
    pub fans: Vec<Vec<[u8; 3]>>,
    /// Un color por tecla, en el orden de `keyboard::Model::keys`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<[u8; 3]>,
}

/// Parte de cada color, en %, con la que un aparato enseña un blanco de verdad.
pub type White = [u8; 3];

/// A partes iguales, estos LEDs dan un blanco con mucho azul, que según el difusor se ve azulado o rosado. El
/// valor sale de llevar a luz de día (6000 K) los tonos y la potencia típicos de los WS2812B y parecidos, y se
/// parece al `TypicalPixelString` de FastLED.
pub const DEFAULT_WHITE: White = [100, 90, 50];
/// Con el valor general, el blanco de los ventiladores tira a verde. Con [100, 72, 70] tiraba a azul.
const FAN_WHITE: White = [100, 76, 50];
/// En la RAM Kingston FURY sobra rojo, no azul. Elegido a ojo entre seis blancos.
const RAM_WHITE: White = [85, 100, 92];

pub fn default_white(id: &str) -> White {
    match id {
        "fury:smbus" => RAM_WHITE,
        _ if keyboard::is(id) => DEFAULT_WHITE,
        _ => FAN_WHITE,
    }
}

/// Corrige la mezcla y conserva la fuerza: un azul puro sigue igual de azul.
pub fn balance(c: [u8; 3], white: White) -> [u8; 3] {
    let mixed: [u32; 3] = std::array::from_fn(|k| c[k] as u32 * white[k].min(100) as u32);
    let (from, to) = (*c.iter().max().unwrap() as u32, *mixed.iter().max().unwrap());
    if to == 0 { [0; 3] } else { mixed.map(|v| ((v * from + to / 2) / to) as u8) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_blanco_se_corrige_sin_apagar_los_colores() {
        assert_eq!(balance([255; 3], DEFAULT_WHITE), [255, 230, 128]);
        for pure in [[255, 0, 0], [0, 255, 0], [0, 0, 255], [0; 3], [0, 0, 7]] {
            assert_eq!(balance(pure, DEFAULT_WHITE), pure);
        }
        assert_eq!(balance([13, 200, 77], [100; 3]), [13, 200, 77]);
    }
}

fn default_color2() -> [u8; 3] {
    [0x8B, 0x5C, 0xF6]
}

fn default_leds() -> u8 {
    8
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RgbApplyParams {
    pub zone: Option<String>,
    pub effect: RgbEffect,
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub brightness: u8,
    pub speed: u8,
    #[serde(default = "default_color2")]
    pub color2: [u8; 3],
    /// LEDs de cada ventilador, para que la vuelta dure justo un ventilador.
    #[serde(default = "default_leds")]
    pub leds: u8,
    #[serde(default)]
    pub reverse: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom: Option<CustomEffect>,
}

impl Default for RgbApplyParams {
    fn default() -> Self {
        Self {
            zone: None,
            effect: RgbEffect::Static,
            r: 0,
            g: 229,
            b: 255,
            brightness: 80,
            speed: 1,
            color2: default_color2(),
            leds: default_leds(),
            reverse: false,
            custom: None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct RgbDeviceInfo {
    /// Identificador único estable (ej: "fury:smbus", "msi:0db0:0076", "asus:0b05:19af")
    pub id: String,
    pub vendor: String,
    pub name: String,
    pub bus: String,
    pub protocol: String,
    pub zones: Vec<String>,
    /// Si es true, se selecciona por defecto en la UI (ej. RAM DDR5)
    pub default_selected: bool,
}

pub trait RgbBackend: Send + Sync {
    fn probe(&self) -> Vec<RgbDeviceInfo>;
    fn handles(&self, device_id: &str) -> bool;
    fn apply(&self, device_id: &str, params: &RgbApplyParams) -> Result<String>;
}

impl RgbApplyParams {
    /// Siempre se ve igual: basta con mandarlo una vez.
    pub fn still(&self) -> bool {
        match self.effect {
            RgbEffect::Static | RgbEffect::Off => true,
            RgbEffect::Custom => self.custom.as_ref().is_some_and(|c| c.motion == Motion::Still),
            _ => false,
        }
    }

    pub fn color(&self) -> [u8; 3] {
        [self.r, self.g, self.b]
    }

    /// Los mismos colores, corregidos para que ese aparato los enseñe bien.
    pub fn balanced(&self, white: White) -> Self {
        let mut p = self.clone();
        p.set_color(balance(p.color(), white));
        p.color2 = balance(p.color2, white);
        if let Some(c) = &mut p.custom {
            c.colors.iter_mut().for_each(|c| *c = balance(*c, white));
        }
        p
    }

    /// La RAM no lo sabe hacer bien sola y se le dibuja LED a LED. El resto lo hace ella, más fluido.
    pub fn drawn_on_ram(&self) -> bool {
        matches!(self.effect, RgbEffect::Fill | RgbEffect::Heartbeat | RgbEffect::Screen | RgbEffect::Music) || self.bounces() || self.painted().is_some()
    }

    /// Una luz que va y viene, sin ser un dibujo. La RAM por su cuenta solo la mueve hacia un lado.
    pub fn bounces(&self) -> bool {
        let custom = self.custom.as_ref().is_some_and(|c| c.paint.is_none() && c.motion == Motion::Bounce);
        self.effect == RgbEffect::Bounce || (self.effect == RgbEffect::Custom && custom)
    }

    /// Movimiento del efecto pintado LED a LED, si lo es.
    pub fn painted(&self) -> Option<Motion> {
        let custom = self.custom.as_ref().filter(|c| self.effect == RgbEffect::Custom && c.paint.is_some());
        custom.map(|c| c.motion)
    }

    pub fn set_color(&mut self, c: [u8; 3]) {
        [self.r, self.g, self.b] = c;
    }
}

/// Aparato al que se le puede mandar un color distinto para cada LED.
pub trait Direct: Send {
    /// Toma el control de la zona (todas, si no se dice cuál).
    fn enter(&mut self, zone: Option<&str>) -> Result<()>;
    /// Devuelve el aparato a como estaba antes de `enter`. En falso, hay que volver a aplicar su efecto.
    fn leave(&mut self) -> Result<bool>;
    fn send(&mut self, leds: &[[u8; 3]]) -> Result<()>;
    /// En falso, el aparato se ha desconectado.
    fn alive(&self) -> bool {
        true
    }
}

/// `None` si el aparato solo admite sus propios efectos.
pub fn open_direct(device_id: &str) -> Result<Option<Box<dyn Direct>>> {
    if device_id.starts_with("msi:") {
        return Ok(Some(Box::new(msi::MsiDirect::open(device_id)?)));
    }
    if keyboard::is(device_id) {
        return Ok(Some(Box::new(keyboard::KeyboardDirect::open()?)));
    }
    Ok(None)
}

fn all_backends() -> Vec<Box<dyn RgbBackend>> {
    vec![
        Box::new(fury::FuryRamBackend),
        Box::new(msi::MsiHidBackend),
        Box::new(asus::AsusAuraBackend),
        Box::new(gigabyte::GigabyteIteBackend),
        Box::new(asrock::AsrockHidBackend),
        Box::new(keyboard::KeyboardBackend),
    ]
}

/// Descubre automáticamente todos los controladores RGB conectados en este PC
pub fn discover_all() -> Vec<RgbDeviceInfo> {
    let mut devices = Vec::new();
    for backend in all_backends() {
        devices.extend(backend.probe());
    }
    devices
}

/// Aplica parámetros RGB a un dispositivo específico por su ID
pub fn apply_to_device(device_id: &str, params: &RgbApplyParams) -> Result<String> {
    for backend in all_backends() {
        if backend.handles(device_id) {
            return backend.apply(device_id, params);
        }
    }
    bail!("No existe ningún driver RGB para el dispositivo '{device_id}'")
}
