pub mod asrock;
pub mod asus;
pub mod fury;
pub mod gigabyte;
pub mod msi;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RgbEffect {
    Static,
    Breathing,
    Rainbow,
    Off,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RgbApplyParams {
    pub zone: Option<String>,
    pub effect: RgbEffect,
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub brightness: u8,
    pub speed: u8,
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

fn all_backends() -> Vec<Box<dyn RgbBackend>> {
    vec![
        Box::new(fury::FuryRamBackend),
        Box::new(msi::MsiHidBackend),
        Box::new(asus::AsusAuraBackend),
        Box::new(gigabyte::GigabyteIteBackend),
        Box::new(asrock::AsrockHidBackend),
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
