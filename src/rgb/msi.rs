use super::{RgbApplyParams, RgbBackend, RgbDeviceInfo, RgbEffect};
use anyhow::{Context, Result, bail};
use hidapi::HidApi;
use std::thread;
use std::time::Duration;

const MSI_VID_COMMON: u16 = 0x0DB0;
const MSI_VID_ALT: u16 = 0x1462;

pub struct MsiHidBackend;

impl MsiHidBackend {
    fn effect_code(eff: RgbEffect) -> u8 {
        match eff {
            RgbEffect::Off => 0x00,
            RgbEffect::Static => 0x01,
            RgbEffect::Breathing => 0x02,
            RgbEffect::Rainbow => 0x1A, // MSI_MODE_RAINBOW_WAVE
        }
    }

    fn open_matching(api: &HidApi, device_id: &str) -> Result<hidapi::HidDevice> {
        for info in api.device_list() {
            let vid = info.vendor_id();
            let pid = info.product_id();
            if vid != MSI_VID_COMMON && vid != MSI_VID_ALT {
                continue;
            }
            let id = format!("msi:{vid:04x}:{pid:04x}");
            if id == device_id {
                return api
                    .open_path(info.path())
                    .context("No se pudo abrir el dispositivo HID de MSI");
            }
        }
        bail!("No se encontró el dispositivo MSI '{device_id}'")
    }
}

impl RgbBackend for MsiHidBackend {
    fn probe(&self) -> Vec<RgbDeviceInfo> {
        let Ok(api) = HidApi::new() else {
            return Vec::new();
        };
        let mut found = Vec::new();
        let mut seen = Vec::new();

        for info in api.device_list() {
            let vid = info.vendor_id();
            let pid = info.product_id();
            if vid != MSI_VID_COMMON && vid != MSI_VID_ALT {
                continue;
            }
            let id = format!("msi:{vid:04x}:{pid:04x}");
            if seen.contains(&id) {
                continue;
            }
            seen.push(id.clone());

            let name = format!("Controlador ARGB Placa ({vid:04X}:{pid:04X})");

            let read_len = api
                .open_path(info.path())
                .ok()
                .and_then(|dev| {
                    let mut buf = [0u8; 200];
                    buf[0] = 0x52;
                    dev.get_feature_report(&mut buf).ok()
                })
                .unwrap_or(0);

            let (protocol, zones) = if read_len == 185 || read_len == 186 {
                (
                    "HID 185B".to_string(),
                    vec![
                        "Todos (Ventiladores + Placa)".into(),
                        "JARGB 1 (Ventiladores)".into(),
                        "JARGB 2 (Ventiladores)".into(),
                        "JRGB 1 (12V)".into(),
                        "JRGB 2 (12V)".into(),
                    ],
                )
            } else {
                (
                    "HID 761B".to_string(),
                    vec![
                        "Todos (Ventiladores + Placa)".into(),
                        "JARGB 1 (Ventiladores)".into(),
                        "JARGB 2 (Ventiladores)".into(),
                        "JARGB 3 (Ventiladores)".into(),
                    ],
                )
            };

            found.push(RgbDeviceInfo {
                id,
                vendor: "Placa ARGB".into(),
                name,
                bus: "USB HID".into(),
                protocol,
                zones,
                default_selected: false,
            });
        }

        found
    }

    fn handles(&self, device_id: &str) -> bool {
        device_id.starts_with("msi:")
    }

    fn apply(&self, device_id: &str, params: &RgbApplyParams) -> Result<String> {
        let api = HidApi::new().context("No se pudo inicializar hidapi")?;
        let dev = Self::open_matching(&api, device_id)?;

        let mut old_pkt = [0u8; 185];
        old_pkt[0] = 0x52;
        let read_len = dev.get_feature_report(&mut old_pkt).unwrap_or(0);

        let zone = params.zone.as_deref().unwrap_or("Todos").to_lowercase();

        if read_len == 185 || read_len == 186 {
            let mut pkt185 = old_pkt;
            let br_step = if matches!(params.effect, RgbEffect::Off) {
                0
            } else {
                ((params.brightness.min(100) as f32 / 10.0).round() as u8).min(10)
            };
            let flags = (params.speed.min(2) & 0x03) | ((br_step & 0x1F) << 2);
            let eff_code = Self::effect_code(params.effect);
            let color_flags = if matches!(params.effect, RgbEffect::Rainbow) {
                0x00u8
            } else {
                0x80u8
            };

            let write_zone = |buf: &mut [u8; 185], offset: usize, is_rainbow: bool| {
                buf[offset] = eff_code;
                buf[offset + 1] = params.r;
                buf[offset + 2] = params.g;
                buf[offset + 3] = params.b;
                buf[offset + 4] = flags;
                buf[offset + 5] = params.r;
                buf[offset + 6] = params.g;
                buf[offset + 7] = params.b;
                buf[offset + 8] = color_flags;
                buf[offset + 9] = 0;
                if is_rainbow && buf[offset + 10] == 0 {
                    buf[offset + 10] = 0x64;
                }
            };

            if zone.contains("jargb 1") {
                write_zone(&mut pkt185, 31, true);
            } else if zone.contains("jargb 2") {
                write_zone(&mut pkt185, 42, true);
            } else if zone.contains("jrgb 1") {
                write_zone(&mut pkt185, 1, false);
            } else if zone.contains("jrgb 2") {
                write_zone(&mut pkt185, 174, false);
            } else {
                write_zone(&mut pkt185, 1, false);
                write_zone(&mut pkt185, 31, true);
                write_zone(&mut pkt185, 42, true);
                write_zone(&mut pkt185, 174, false);
            }

            old_pkt[184] = 0;
            pkt185[184] = 0;
            let _ = dev.send_feature_report(&old_pkt);
            thread::sleep(Duration::from_millis(15));
            dev.send_feature_report(&pkt185)
                .context("Error enviando Report 0x52 (185B) a MSI")?;

            return Ok("MSI HID 185B actualizado".into());
        }

        // Fallback MSI 761B (series 800: B850/X870/Z890)
        let scale = if matches!(params.effect, RgbEffect::Off) {
            0.0
        } else {
            (params.brightness.min(100) as f32) / 100.0
        };
        let sr = (params.r as f32 * scale).round() as u8;
        let sg = (params.g as f32 * scale).round() as u8;
        let sb = (params.b as f32 * scale).round() as u8;

        let mut init_buf = [0u8; 290];
        init_buf[0] = 0x50;
        let _ = dev.get_feature_report(&mut init_buf);

        let channels: Vec<u8> = if zone.contains("jargb 1") {
            vec![0]
        } else if zone.contains("jargb 2") {
            vec![1]
        } else if zone.contains("jargb 3") {
            vec![2]
        } else {
            vec![0, 1, 2]
        };

        for ch in channels {
            let mut pkt761 = [0u8; 761];
            pkt761[0] = 0x51;
            pkt761[1] = 0x09;
            pkt761[2] = 0x04;
            pkt761[3] = ch;
            pkt761[6] = 120;
            for i in 0..120 {
                let base = 7 + i * 3;
                pkt761[base] = sr;
                pkt761[base + 1] = sg;
                pkt761[base + 2] = sb;
            }
            dev.send_feature_report(&pkt761)
                .with_context(|| format!("Error enviando MSI 761B canal {ch}"))?;
        }

        Ok("MSI HID 761B actualizado".into())
    }
}
