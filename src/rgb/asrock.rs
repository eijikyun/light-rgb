use super::{RgbApplyParams, RgbBackend, RgbDeviceInfo, RgbEffect};
use anyhow::{Context, Result};
use hidapi::HidApi;

const ASROCK_VID: u16 = 0x26CE;
const ASROCK_PID: u16 = 0x01A2;

pub struct AsrockHidBackend;

impl RgbBackend for AsrockHidBackend {
    fn probe(&self) -> Vec<RgbDeviceInfo> {
        let Ok(api) = HidApi::new() else {
            return Vec::new();
        };
        for info in api.device_list() {
            if info.vendor_id() == ASROCK_VID && info.product_id() == ASROCK_PID {
                return vec![RgbDeviceInfo {
                    id: format!("asrock:{ASROCK_VID:04x}:{ASROCK_PID:04x}"),
                    vendor: "Placa ARGB".into(),
                    name: format!("Controlador ARGB Placa ({ASROCK_PID:04X})"),
                    bus: "USB HID".into(),
                    protocol: "HID 0x10".into(),
                    zones: vec!["Todos (Placa + ARGB)".into()],
                    default_selected: false,
                }];
            }
        }
        Vec::new()
    }

    fn handles(&self, device_id: &str) -> bool {
        device_id.starts_with("asrock:")
    }

    fn apply(&self, _device_id: &str, params: &RgbApplyParams) -> Result<String> {
        let api = HidApi::new().context("No se pudo inicializar hidapi")?;
        let dev = api
            .open(ASROCK_VID, ASROCK_PID)
            .context("No se pudo abrir ASRock Polychrome USB")?;

        let scale = if matches!(params.effect, RgbEffect::Off) {
            0.0
        } else {
            (params.brightness.min(100) as f32) / 100.0
        };
        let r = (params.r as f32 * scale).round() as u8;
        let g = (params.g as f32 * scale).round() as u8;
        let b = (params.b as f32 * scale).round() as u8;
        let mode = match params.effect.basic() {
            RgbEffect::Off => 0x00,
            RgbEffect::Static => 0x01,
            RgbEffect::Breathing => 0x02,
            RgbEffect::Rainbow => 0x07,
            _ => unreachable!("basic() solo da los de arriba"),
        };

        let mut pkt = [0u8; 65];
        pkt[0] = 0x00;
        pkt[1] = 0x10;
        pkt[3] = 0x00; // All zones
        pkt[4] = mode;
        pkt[5] = r;
        pkt[6] = g;
        pkt[7] = b;
        pkt[8] = match params.speed {
            0 => 0xE0,
            1 => 0xA0,
            _ => 0x60,
        };
        pkt[9] = 0xFF; // All zones flag
        dev.write(&pkt)
            .context("Error escribiendo en ASRock Polychrome USB")?;

        Ok("ASRock Polychrome actualizado".into())
    }
}
