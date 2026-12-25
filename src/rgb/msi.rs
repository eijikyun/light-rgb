use super::{Direct, RgbApplyParams, RgbBackend, RgbDeviceInfo, RgbEffect};
use anyhow::{Context, Result, bail};
use hidapi::HidApi;
use std::thread;
use std::time::Duration;

const MSI_VID_COMMON: u16 = 0x0DB0;
const MSI_VID_ALT: u16 = 0x1462;

pub struct MsiHidBackend;

impl MsiHidBackend {
    fn effect_code(eff: RgbEffect) -> u8 {
        match eff.basic() {
            RgbEffect::Off => 0x00,
            RgbEffect::Static => 0x01,
            RgbEffect::Breathing => 0x02,
            RgbEffect::Rainbow => 0x1A, // MSI_MODE_RAINBOW_WAVE
            _ => unreachable!("basic() solo da los de arriba"),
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

/// Posición de cada cabecera en la configuración de 185 bytes.
const JARGB: [usize; 2] = [31, 42];
const ONBOARD: usize = 74;
/// Efecto con el que la placa espera un color por LED.
const PER_LED: u8 = 0x25;

/// Control LED a LED. Nada de esto se guarda en la memoria de la placa.
pub struct MsiDirect {
    dev: hidapi::HidDevice,
    /// Configuración que había al tomar el control; `None` en las placas de 761 bytes.
    before: Option<[u8; 185]>,
    entered: bool,
    /// Cabeceras de ventiladores que se manejan.
    fans: Vec<usize>,
    /// Tiras de 12 V: todos sus LEDs llevan el mismo color.
    strips: bool,
    last_strip: Option<[u8; 3]>,
}

impl MsiDirect {
    pub fn open(device_id: &str) -> Result<Self> {
        let api = HidApi::new().context("No se pudo inicializar hidapi")?;
        let dev = MsiHidBackend::open_matching(&api, device_id)?;
        Ok(Self { dev, before: None, entered: false, fans: Vec::new(), strips: false, last_strip: None })
    }

    pub fn raw_config(&self) -> Option<[u8; 185]> {
        let mut cfg = [0u8; 185];
        cfg[0] = 0x52;
        let n = self.dev.get_feature_report(&mut cfg).ok()?;
        (n == 185 || n == 186).then_some(cfg)
    }

    #[cfg(test)]
    pub fn restore(&self, cfg: &[u8; 185]) {
        self.dev.send_feature_report(cfg).unwrap();
    }

    pub fn config(&self) -> Option<[u8; 185]> {
        let mut cfg = self.raw_config()?;
        calm(&mut cfg);
        Some(cfg)
    }
}

/// Si el programa se cerró a medias, la placa sigue esperando un color por LED: se pasa a color fijo.
fn calm(cfg: &mut [u8; 185]) {
    for zone in [JARGB[0], JARGB[1], ONBOARD] {
        if cfg[zone] == PER_LED {
            cfg[zone] = 0x01;
        }
    }
    cfg[184] = 0;
}

/// Configuración para pasar a color por LED solo las zonas elegidas; las demás quedan como estaban.
fn per_led_config(before: &[u8; 185], fans: &[usize], strips: bool) -> [u8; 185] {
    let mut cfg = *before;
    for &i in fans {
        let z = JARGB[i];
        cfg[z] = PER_LED;
        cfg[z + 4] = 0x29;
        cfg[z + 8] = 0x80;
        cfg[z + 10] = [200, 240][i];
    }
    cfg[ONBOARD] = PER_LED;
    // El último bit hace que las tiras de 12 V sigan a la placa.
    cfg[ONBOARD + 4] = 0x29 | if strips { 0x80 } else { 0 };
    cfg[ONBOARD + 8] = 0xB1;
    cfg[184] = 0;
    cfg
}

impl Direct for MsiDirect {
    fn enter(&mut self, zone: Option<&str>) -> Result<()> {
        if !self.entered {
            self.before = self.config();
        }
        let zone = zone.unwrap_or_default().to_lowercase();
        let headers = if self.before.is_some() { 2 } else { 3 };
        let all = !zone.contains("argb ") && !zone.contains("jrgb ");
        self.fans = (0..headers).filter(|i| all || zone.contains(&format!("jargb {}", i + 1))).collect();
        self.strips = self.before.is_some() && (all || zone.contains("jrgb "));
        self.last_strip = None;
        if let Some(before) = &self.before {
            self.dev
                .send_feature_report(&per_led_config(before, &self.fans, self.strips))
                .context("La placa no aceptó el control por LED")?;
        } else {
            let mut init = [0u8; 290];
            init[0] = 0x50;
            let _ = self.dev.get_feature_report(&mut init);
        }
        self.entered = true;
        Ok(())
    }

    fn leave(&mut self) -> Result<bool> {
        let was = std::mem::take(&mut self.entered);
        if let (true, Some(before)) = (was, &self.before) {
            self.dev.send_feature_report(before).context("No se pudo devolver la placa a su efecto")?;
        }
        Ok(self.before.is_some())
    }

    fn send(&mut self, leds: &[[u8; 3]]) -> Result<()> {
        if self.before.is_none() {
            for &i in &self.fans {
                let mut pkt = [0u8; 761];
                pkt[..7].copy_from_slice(&[0x51, 0x09, 0x04, i as u8, 0, 0, leds.len() as u8]);
                pkt[7..7 + leds.len() * 3].copy_from_slice(leds.as_flattened());
                self.dev.send_feature_report(&pkt).context("La placa dejó de responder")?;
            }
            return Ok(());
        }
        let mut pkt = [0u8; 725];
        for (n, &i) in self.fans.iter().enumerate() {
            if n > 0 {
                // La placa necesita un respiro entre dos envíos seguidos.
                thread::sleep(Duration::from_millis(13));
            }
            pkt[..5].copy_from_slice(&[0x53, PER_LED, 0x04, i as u8, 0]);
            pkt[5..5 + leds.len() * 3].copy_from_slice(leds.as_flattened());
            self.dev.send_feature_report(&pkt).context("La placa dejó de responder")?;
        }
        if self.strips && self.last_strip != Some(leds[0]) {
            thread::sleep(Duration::from_millis(13));
            pkt[..5].copy_from_slice(&[0x53, PER_LED, 0x06, 0, 0]);
            pkt[5..].as_chunks_mut::<3>().0.fill(leds[0]);
            self.dev.send_feature_report(&pkt).context("La placa dejó de responder")?;
            self.last_strip = Some(leds[0]);
        }
        Ok(())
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
            calm(&mut old_pkt);
            let mut pkt185 = old_pkt;
            let br_step = if matches!(params.effect, RgbEffect::Off) {
                0
            } else {
                ((params.brightness.min(100) as f32 / 10.0).round() as u8).min(10)
            };
            let flags = (params.speed.min(2) & 0x03) | ((br_step & 0x1F) << 2);
            let eff_code = Self::effect_code(params.effect);
            let color_flags = if params.effect.basic() == RgbEffect::Rainbow {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_cambian_las_zonas_elegidas() {
        let mut before = [7u8; 185];
        before[184] = 0;
        let cfg = per_led_config(&before, &[0], false);
        assert_eq!((cfg[31], cfg[41], cfg[ONBOARD]), (PER_LED, 200, PER_LED));
        assert_eq!(cfg[42..53], before[42..53], "la otra cabecera sigue igual");
        assert_eq!((cfg[1], cfg[174], cfg[ONBOARD + 4] & 0x80), (7, 7, 0));
        assert_eq!(cfg[184], 0, "no se guarda en la placa");
    }
}
