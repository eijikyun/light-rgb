use super::{RgbApplyParams, RgbBackend, RgbDeviceInfo, RgbEffect};
use anyhow::{Context, Result, bail};
use hidapi::HidApi;

const ASUS_VID: u16 = 0x0B05;
const AURA_MB_PIDS: &[u16] = &[
    0x1867, 0x1872, 0x1889, 0x18A3, 0x18A5, 0x18F3, 0x1939, 0x19AF, 0x19AC, 0x1AA6,
];

pub struct AsusAuraBackend;

impl AsusAuraBackend {
    fn mode_code(eff: RgbEffect) -> u8 {
        match eff.basic() {
            RgbEffect::Off => 0x00,
            RgbEffect::Static => 0x01,
            RgbEffect::Breathing => 0x02,
            RgbEffect::Rainbow => 0x06,
            _ => unreachable!("basic() solo da los de arriba"),
        }
    }
}

impl RgbBackend for AsusAuraBackend {
    fn probe(&self) -> Vec<RgbDeviceInfo> {
        let Ok(api) = HidApi::new() else {
            return Vec::new();
        };
        let mut found = Vec::new();
        let mut seen = Vec::new();

        for info in api.device_list() {
            if info.vendor_id() != ASUS_VID || !AURA_MB_PIDS.contains(&info.product_id()) {
                continue;
            }
            let pid = info.product_id();
            let id = format!("asus:{ASUS_VID:04x}:{pid:04x}");
            if seen.contains(&id) {
                continue;
            }
            seen.push(id.clone());

            let name = format!("Controlador ARGB Placa ({pid:04X})");

            found.push(RgbDeviceInfo {
                id,
                vendor: "Placa ARGB".into(),
                name,
                bus: "USB HID".into(),
                protocol: "HID 0xEC".into(),
                zones: vec![
                    "Todos (Placa + ARGB)".into(),
                    "Canal Principal".into(),
                    "ARGB Gen2".into(),
                ],
                default_selected: false,
            });
        }
        found
    }

    fn handles(&self, device_id: &str) -> bool {
        device_id.starts_with("asus:")
    }

    fn apply(&self, device_id: &str, params: &RgbApplyParams) -> Result<String> {
        let api = HidApi::new().context("No se pudo inicializar hidapi")?;
        let mut target_dev = None;
        for info in api.device_list() {
            if info.vendor_id() == ASUS_VID {
                let id = format!("asus:{ASUS_VID:04x}:{:04x}", info.product_id());
                if id == device_id {
                    target_dev = Some(api.open_path(info.path())?);
                    break;
                }
            }
        }
        let Some(dev) = target_dev else {
            bail!("No se encontró el controlador ASUS Aura '{device_id}'");
        };

        let scale = if matches!(params.effect, RgbEffect::Off) {
            0.0
        } else {
            (params.brightness.min(100) as f32) / 100.0
        };
        let r = (params.r as f32 * scale).round() as u8;
        let g = (params.g as f32 * scale).round() as u8;
        let b = (params.b as f32 * scale).round() as u8;
        let mode = Self::mode_code(params.effect);

        // Protocolo ASUS Aura USB (65 bytes: Report ID 0xEC)
        // 1. Establecer modo en canal 0 (placa) y canal 1 (ARGB)
        for channel in [0x00u8, 0x01u8] {
            let mut mode_pkt = [0u8; 65];
            mode_pkt[0] = 0xEC;
            mode_pkt[1] = 0x35; // AURA_CONTROL_MODE_EFFECT
            mode_pkt[2] = channel;
            mode_pkt[5] = mode;
            let _ = dev.write(&mode_pkt);

            // 2. Establecer color
            let mut color_pkt = [0u8; 65];
            color_pkt[0] = 0xEC;
            color_pkt[1] = 0x36; // AURA_CONTROL_MODE_EFFECT_COLOR
            color_pkt[2] = channel;
            color_pkt[5] = r;
            color_pkt[6] = g;
            color_pkt[7] = b;
            let _ = dev.write(&color_pkt);
        }

        // 3. Commit
        let mut commit_pkt = [0u8; 65];
        commit_pkt[0] = 0xEC;
        commit_pkt[1] = 0x3F;
        commit_pkt[2] = 0x55;
        let _ = dev.write(&commit_pkt);

        Ok("ASUS Aura USB actualizado".into())
    }
}
