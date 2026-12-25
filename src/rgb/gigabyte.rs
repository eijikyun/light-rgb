use super::{RgbApplyParams, RgbBackend, RgbDeviceInfo, RgbEffect};
use anyhow::{Context, Result, bail};
use hidapi::HidApi;

const GIGABYTE_ITE_VID: u16 = 0x048D;
const GIGABYTE_PIDS: &[u16] = &[0x5702, 0x5711, 0x8297];

pub struct GigabyteIteBackend;

impl GigabyteIteBackend {
    fn effect_code(eff: RgbEffect) -> u8 {
        match eff.basic() {
            RgbEffect::Off => 0,
            RgbEffect::Static => 1,
            RgbEffect::Breathing => 2,
            RgbEffect::Rainbow => 4, // EFFECT_COLORCYCLE
            _ => unreachable!("basic() solo da los de arriba"),
        }
    }
}

impl RgbBackend for GigabyteIteBackend {
    fn probe(&self) -> Vec<RgbDeviceInfo> {
        let Ok(api) = HidApi::new() else {
            return Vec::new();
        };
        let mut found = Vec::new();
        let mut seen = Vec::new();

        for info in api.device_list() {
            if info.vendor_id() != GIGABYTE_ITE_VID || !GIGABYTE_PIDS.contains(&info.product_id()) {
                continue;
            }
            let pid = info.product_id();
            let id = format!("gigabyte:{GIGABYTE_ITE_VID:04x}:{pid:04x}");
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
                protocol: "HID 0xCC".into(),
                zones: vec![
                    "Todos (Placa + D_LED)".into(),
                    "D_LED 1".into(),
                    "D_LED 2".into(),
                ],
                default_selected: false,
            });
        }
        found
    }

    fn handles(&self, device_id: &str) -> bool {
        device_id.starts_with("gigabyte:")
    }

    fn apply(&self, device_id: &str, params: &RgbApplyParams) -> Result<String> {
        let api = HidApi::new().context("No se pudo inicializar hidapi")?;
        let mut found = None;
        for info in api.device_list() {
            if info.vendor_id() == GIGABYTE_ITE_VID {
                let id = format!("gigabyte:{GIGABYTE_ITE_VID:04x}:{:04x}", info.product_id());
                if id == device_id {
                    found = Some((info.product_id(), api.open_path(info.path())?));
                    break;
                }
            }
        }
        let Some((pid, dev)) = found else {
            bail!("No se encontró el controlador Gigabyte '{device_id}'");
        };

        let eff = Self::effect_code(params.effect);
        let br = if matches!(params.effect, RgbEffect::Off) {
            0
        } else {
            params.brightness.min(100)
        };

        // Gigabyte IT570x: Feature Report 0xCC (64 bytes) por zona 0x20..0x27 + Apply 0x28 0xFF
        for zone_cmd in 0x20u8..=0x27u8 {
            let mut pkt = [0u8; 64];
            pkt[0] = 0xCC;
            pkt[1] = zone_cmd;
            pkt[2] = 1u8 << (zone_cmd - 0x20);
            pkt[11] = eff;
            pkt[12] = br;
            pkt[14] = params.b; // Gigabyte usa orden BGR
            pkt[15] = params.g;
            pkt[16] = params.r;
            let _ = dev.send_feature_report(&pkt);
        }

        let mut apply_pkt = [0u8; 64];
        apply_pkt[0] = 0xCC;
        apply_pkt[1] = 0x28;
        apply_pkt[2] = 0xFF;
        apply_pkt[3] = if pid == 0x5711 { 0x07 } else { 0x00 };
        dev.send_feature_report(&apply_pkt)
            .context("Error aplicando efecto Gigabyte IT570x")?;

        Ok("Gigabyte RGB Fusion 2.0 actualizado".into())
    }
}
