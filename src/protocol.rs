use anyhow::{Context, Result, bail};
use image::{DynamicImage, ImageFormat, imageops::FilterType};
use rusb::{Context as UsbContext, DeviceHandle, Direction, TransferType, UsbContext as _};
use serde::{Deserialize, Serialize};
use std::io::Cursor;
use std::time::Duration;

pub const VID: u16 = 0x0416; // 1046 (Winbond / Thermalright USBDISPLAY)
pub const PID: u16 = 0x5302; // 21250
pub const MAGIC: [u8; 4] = [0xDA, 0xDB, 0xDC, 0xDD];
pub const PACKET_ALIGN: usize = 512;
/// La pantalla tarda unos 80 ms en recibir un cuadro: pedir más solo acumula retraso y ocupa el USB.
pub const MAX_FPS: u32 = 12;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FrameFormat {
    Jpeg,
    Rgb565,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FitMode {
    Cover,
    Contain,
    Fill,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct ImageTransform {
    pub fit: FitMode,
    /// Factor de zoom (1.0 .. 3.0)
    pub zoom: f32,
    /// Desplazamiento horizontal en rango -1.0 .. 1.0
    pub pan_x: f32,
    /// Desplazamiento vertical en rango -1.0 .. 1.0
    pub pan_y: f32,
    /// Rotación del panel (0, 90, 180, 270)
    pub rotate: u16,
}

impl Default for ImageTransform {
    fn default() -> Self {
        Self {
            fit: FitMode::Cover,
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
            rotate: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct DeviceInfo {
    pub interface_num: u8,
    pub ep_in: u8,
    pub ep_out: u8,
    pub pm: u8,
    pub sub: u8,
    pub serial_hex: String,
    pub width: u16,
    pub height: u16,
}

pub struct ThermalrightLcd {
    handle: DeviceHandle<UsbContext>,
    interface_num: u8,
    ep_in: u8,
    ep_out: u8,
    ep_in_type: TransferType,
    ep_out_type: TransferType,
}

impl ThermalrightLcd {
    pub fn open() -> Result<Self> {
        let context = UsbContext::new().context("No se pudo inicializar libusb")?;
        let devices = context.devices().context("Error al listar dispositivos USB")?;

        for device in devices.iter() {
            let desc = match device.device_descriptor() {
                Ok(d) => d,
                Err(_) => continue,
            };

            if desc.vendor_id() != VID || desc.product_id() != PID {
                continue;
            }

            let config = device
                .active_config_descriptor()
                .or_else(|_| device.config_descriptor(0))
                .context("No se pudo leer el descriptor de configuración USB")?;

            let mut found_iface = None;
            for iface in config.interfaces() {
                for iface_desc in iface.descriptors() {
                    let mut ep_in = None;
                    let mut ep_out = None;
                    for ep in iface_desc.endpoint_descriptors() {
                        if matches!(
                            ep.transfer_type(),
                            TransferType::Bulk | TransferType::Interrupt
                        ) {
                            match ep.direction() {
                                Direction::In => ep_in = Some((ep.address(), ep.transfer_type())),
                                Direction::Out => ep_out = Some((ep.address(), ep.transfer_type())),
                            }
                        }
                    }
                    if let (Some((i, it)), Some((o, ot))) = (ep_in, ep_out) {
                        if iface_desc.class_code() != 0x03 || found_iface.is_none() {
                            found_iface = Some((iface_desc.interface_number(), i, o, it, ot));
                        }
                    }
                }
            }

            let (interface_num, ep_in, ep_out, ep_in_type, ep_out_type) = found_iface.context(
                "Dispositivo 0416:5302 encontrado, pero no se halló una interfaz con endpoints IN/OUT",
            )?;

            let handle = device.open().context(
                "No se pudo abrir la pantalla 0416:5302. Cierra TRCC si está abierto en segundo plano.",
            )?;

            handle
                .claim_interface(interface_num)
                .with_context(|| format!("No se pudo reclamar la interfaz USB {interface_num}"))?;

            return Ok(Self {
                handle,
                interface_num,
                ep_in,
                ep_out,
                ep_in_type,
                ep_out_type,
            });
        }

        bail!("No se encontró ninguna pantalla Thermalright (0416:5302) conectada");
    }

    fn write_ep(&self, data: &[u8], timeout: Duration) -> Result<usize> {
        match self.ep_out_type {
            TransferType::Bulk => self
                .handle
                .write_bulk(self.ep_out, data, timeout)
                .context("Error en Bulk OUT"),
            TransferType::Interrupt => self
                .handle
                .write_interrupt(self.ep_out, data, timeout)
                .context("Error en Interrupt OUT"),
            other => bail!("Tipo de transferencia OUT no soportado: {other:?}"),
        }
    }

    fn read_ep(&self, buf: &mut [u8], timeout: Duration) -> Result<usize> {
        match self.ep_in_type {
            TransferType::Bulk => self
                .handle
                .read_bulk(self.ep_in, buf, timeout)
                .context("Error en Bulk IN"),
            TransferType::Interrupt => self
                .handle
                .read_interrupt(self.ep_in, buf, timeout)
                .context("Error en Interrupt IN"),
            other => bail!("Tipo de transferencia IN no soportado: {other:?}"),
        }
    }

    pub fn handshake(&self) -> Result<DeviceInfo> {
        let mut out_buf = [0u8; 512];
        out_buf[0..4].copy_from_slice(&MAGIC);
        out_buf[12] = 0x01; // SSCRM_CMD_TYPE_DEV_INFO

        let timeout = Duration::from_millis(1000);
        let written = self.write_ep(&out_buf, timeout)?;

        if written < 512 {
            bail!("Handshake incompleto: se enviaron {written} bytes");
        }

        let mut in_buf = [0u8; 512];
        let read = self.read_ep(&mut in_buf, timeout)?;

        if read < 36 || in_buf[0..4] != MAGIC {
            bail!("Respuesta de handshake inesperada ({read} bytes)");
        }

        let serial_hex = in_buf[20..36]
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<String>();

        let sub = in_buf[5];
        let (width, height) = match sub {
            36 | 37 => (240, 240),
            54 => (360, 360),
            64 => (640, 480),
            72 => (480, 480),
            100..=102 => (320, 320),
            _ => (240, 320),
        };

        Ok(DeviceInfo {
            interface_num: self.interface_num,
            ep_in: self.ep_in,
            ep_out: self.ep_out,
            pm: in_buf[4],
            sub,
            serial_hex,
            width,
            height,
        })
    }

    pub fn send_packet(&self, packet: &[u8]) -> Result<usize> {
        let timeout = Duration::from_millis(2000);
        let mut total_written = 0usize;
        match self.ep_out_type {
            TransferType::Interrupt => {
                for chunk in packet.chunks(PACKET_ALIGN) {
                    let n = self.write_ep(chunk, timeout)?;
                    total_written += n;
                }
            }
            TransferType::Bulk => {
                let mut offset = 0;
                while offset < packet.len() {
                    let n = self.write_ep(&packet[offset..], timeout)?;
                    if n == 0 {
                        bail!("Transferencia Bulk OUT devolvió 0 bytes");
                    }
                    offset += n;
                    total_written += n;
                }
            }
            other => bail!("Tipo de transferencia no soportado: {other:?}"),
        }
        Ok(total_written)
    }

    #[allow(dead_code)]
    pub fn send_frame(
        &self,
        img: &DynamicImage,
        width: u16,
        height: u16,
        format: FrameFormat,
        swap_rgb565: bool,
    ) -> Result<usize> {
        let packet = build_packet_from_image(
            img,
            width,
            height,
            format,
            swap_rgb565,
            FilterType::Lanczos3,
        )?;
        self.send_packet(&packet)
    }
}

impl Drop for ThermalrightLcd {
    fn drop(&mut self) {
        let _ = self.handle.release_interface(self.interface_num);
    }
}

pub fn apply_rotation(img: DynamicImage, rotate: u16) -> DynamicImage {
    match rotate {
        90 => img.rotate90(),
        180 => img.rotate180(),
        270 => img.rotate270(),
        _ => img,
    }
}

/// Compone la imagen exactamente igual que la vista previa (en tamaño lógico según rotación,
/// aplicando Recortar/Encajar/Estirar + Zoom + Pan X/Y) y luego la rota al framebuffer nativo.
pub fn prepare_image_for_panel(
    src: &DynamicImage,
    panel_w: u16,
    panel_h: u16,
    t: &ImageTransform,
    filter: FilterType,
) -> DynamicImage {
    let is_landscape = t.rotate == 90 || t.rotate == 270;
    let view_w = if is_landscape { panel_h as u32 } else { panel_w as u32 };
    let view_h = if is_landscape { panel_w as u32 } else { panel_h as u32 };

    let src_w = src.width().max(1) as f32;
    let src_h = src.height().max(1) as f32;
    let dst_w = view_w as f32;
    let dst_h = view_h as f32;

    let zoom = t.zoom.clamp(1.0, 3.0);
    let pan_x = t.pan_x.clamp(-1.0, 1.0);
    let pan_y = t.pan_y.clamp(-1.0, 1.0);

    let composed = match t.fit {
        FitMode::Fill => {
            if (zoom - 1.0).abs() < 0.01 && pan_x.abs() < 0.01 && pan_y.abs() < 0.01 {
                src.resize_exact(view_w, view_h, filter)
            } else {
                let scaled_w = (dst_w * zoom).round().max(1.0) as u32;
                let scaled_h = (dst_h * zoom).round().max(1.0) as u32;
                let resized = src.resize_exact(scaled_w, scaled_h, filter).to_rgba8();
                blit_centered(&resized, view_w, view_h, pan_x, pan_y)
            }
        }
        FitMode::Cover => {
            let scale = (dst_w / src_w).max(dst_h / src_h) * zoom;
            let scaled_w = (src_w * scale).round().max(1.0) as u32;
            let scaled_h = (src_h * scale).round().max(1.0) as u32;
            let resized = src.resize_exact(scaled_w, scaled_h, filter).to_rgba8();
            blit_centered(&resized, view_w, view_h, pan_x, pan_y)
        }
        FitMode::Contain => {
            let scale = (dst_w / src_w).min(dst_h / src_h) * zoom;
            let scaled_w = (src_w * scale).round().max(1.0) as u32;
            let scaled_h = (src_h * scale).round().max(1.0) as u32;
            let resized = src.resize_exact(scaled_w, scaled_h, filter).to_rgba8();
            blit_centered(&resized, view_w, view_h, pan_x, pan_y)
        }
    };

    apply_rotation(composed, t.rotate)
}

fn blit_centered(
    src: &image::RgbaImage,
    dst_w: u32,
    dst_h: u32,
    pan_x: f32,
    pan_y: f32,
) -> DynamicImage {
    let mut canvas = image::RgbaImage::from_pixel(dst_w, dst_h, image::Rgba([0, 0, 0, 255]));
    let sw = src.width() as i64;
    let sh = src.height() as i64;
    let dw = dst_w as i64;
    let dh = dst_h as i64;

    // Rango máximo de desplazamiento natural
    let max_shift_x = ((sw - dw).abs() as f32) / 2.0;
    let max_shift_y = ((sh - dh).abs() as f32) / 2.0;

    let offset_x = ((dw - sw) as f32 / 2.0 + pan_x * max_shift_x).round() as i64;
    let offset_y = ((dh - sh) as f32 / 2.0 + pan_y * max_shift_y).round() as i64;

    image::imageops::overlay(&mut canvas, src, offset_x, offset_y);
    DynamicImage::ImageRgba8(canvas)
}

pub fn build_packet_from_image(
    img: &DynamicImage,
    width: u16,
    height: u16,
    format: FrameFormat,
    swap_rgb565: bool,
    filter: FilterType,
) -> Result<Vec<u8>> {
    let resized = img.resize_exact(width as u32, height as u32, filter);
    match format {
        FrameFormat::Jpeg => {
            let mut jpeg_bytes = Vec::new();
            resized
                .to_rgb8()
                .write_to(&mut Cursor::new(&mut jpeg_bytes), ImageFormat::Jpeg)
                .context("Error codificando imagen a JPEG")?;
            Ok(pack_header_and_payload(0, width, height, &jpeg_bytes))
        }
        FrameFormat::Rgb565 => {
            let rgb = resized.to_rgb8();
            let mut packet = Vec::new();
            build_rgb565_packet_from_rgb24(rgb.as_raw(), width, height, swap_rgb565, &mut packet);
            Ok(packet)
        }
    }
}

pub fn build_rgb565_packet_from_rgb24(
    rgb24: &[u8],
    width: u16,
    height: u16,
    swap_rgb565: bool,
    out: &mut Vec<u8>,
) {
    let payload_len = (width as usize) * (height as usize) * 2;
    let total_unpadded = 20 + payload_len;
    let total_padded = (total_unpadded + PACKET_ALIGN - 1) / PACKET_ALIGN * PACKET_ALIGN;

    if out.len() != total_padded {
        out.resize(total_padded, 0);
    }

    write_header(&mut out[0..20], 1, width, height, payload_len as u32);

    let dst = &mut out[20..20 + payload_len];
    for (px, dst_chunk) in rgb24.chunks_exact(3).zip(dst.chunks_exact_mut(2)) {
        let r = px[0];
        let g = px[1];
        let b = px[2];
        let lo = ((g << 3) & 0xE0) | (b >> 3);
        let hi = (r & 0xF8) | (g >> 5);
        if swap_rgb565 {
            dst_chunk[0] = hi;
            dst_chunk[1] = lo;
        } else {
            dst_chunk[0] = lo;
            dst_chunk[1] = hi;
        }
    }
}

pub fn build_rgb565_packet_from_rgba32(
    rgba: &[u8],
    width: u16,
    height: u16,
    swap_rgb565: bool,
    out: &mut Vec<u8>,
) {
    let payload_len = (width as usize) * (height as usize) * 2;
    let total_unpadded = 20 + payload_len;
    let total_padded = (total_unpadded + PACKET_ALIGN - 1) / PACKET_ALIGN * PACKET_ALIGN;

    if out.len() != total_padded {
        out.resize(total_padded, 0);
    }

    write_header(&mut out[0..20], 1, width, height, payload_len as u32);

    let dst = &mut out[20..20 + payload_len];
    for (px, dst_chunk) in rgba.chunks_exact(4).zip(dst.chunks_exact_mut(2)) {
        let r = px[0];
        let g = px[1];
        let b = px[2];
        let lo = ((g << 3) & 0xE0) | (b >> 3);
        let hi = (r & 0xF8) | (g >> 5);
        if swap_rgb565 {
            dst_chunk[0] = hi;
            dst_chunk[1] = lo;
        } else {
            dst_chunk[0] = lo;
            dst_chunk[1] = hi;
        }
    }
}

fn write_header(hdr: &mut [u8], format_code: u16, width: u16, height: u16, payload_len: u32) {
    hdr[0..4].copy_from_slice(&MAGIC);
    hdr[4..6].copy_from_slice(&2u16.to_le_bytes());
    hdr[6..8].copy_from_slice(&format_code.to_le_bytes());
    hdr[8..10].copy_from_slice(&width.to_le_bytes());
    hdr[10..12].copy_from_slice(&height.to_le_bytes());
    hdr[12..14].copy_from_slice(&2u16.to_le_bytes());
    hdr[14..16].copy_from_slice(&0u16.to_le_bytes());
    hdr[16..20].copy_from_slice(&payload_len.to_le_bytes());
}

fn pack_header_and_payload(format_code: u16, width: u16, height: u16, payload: &[u8]) -> Vec<u8> {
    let payload_len = payload.len();
    let total_unpadded = 20 + payload_len;
    let total_padded = (total_unpadded + PACKET_ALIGN - 1) / PACKET_ALIGN * PACKET_ALIGN;
    let mut packet = vec![0u8; total_padded];
    write_header(&mut packet[0..20], format_code, width, height, payload_len as u32);
    packet[20..20 + payload_len].copy_from_slice(payload);
    packet
}

pub fn generate_test_pattern(width: u32, height: u32) -> DynamicImage {
    let mut img = image::RgbImage::new(width, height);
    for (x, y, pixel) in img.enumerate_pixels_mut() {
        let is_border = x < 6 || y < 6 || x >= width - 6 || y >= height - 6;
        if is_border {
            *pixel = image::Rgb([183, 243, 77]);
        } else {
            let r = ((x as f32 / width as f32) * 200.0) as u8;
            let g = ((y as f32 / height as f32) * 220.0) as u8;
            let b = 90u8;
            *pixel = image::Rgb([r, g, b]);
        }
    }
    DynamicImage::ImageRgb8(img)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn frame(shade: u8) -> Vec<u8> {
        let rgb: Vec<u8> = (0..240 * 320).flat_map(|i| [shade, (i % 240) as u8, 90]).collect();
        let mut out = Vec::new();
        build_rgb565_packet_from_rgb24(&rgb, 240, 320, false, &mut out);
        out
    }

    /// Diagnóstico con la pantalla real. La aplicación tiene que estar cerrada:
    /// `cargo test --lib diagnostico_lcd -- --ignored --nocapture`.
    #[test]
    #[ignore = "usa la pantalla real"]
    fn diagnostico_lcd() {
        let t0 = Instant::now();
        let log = |s: String| eprintln!("[{:6.2}s] {s}", t0.elapsed().as_secs_f32());
        let open = || {
            let t = Instant::now();
            loop {
                match ThermalrightLcd::open() {
                    Ok(l) => return Some((l, t.elapsed())),
                    Err(e) if t.elapsed().as_secs() > 10 => {
                        eprintln!("no abre: {e:#}");
                        return None;
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(100)),
                }
            }
        };
        // Envía `secs` segundos a 15 cuadros/s; devuelve si aguantó.
        let stream = |lcd: &ThermalrightLcd, name: &str, secs: u64| {
            let (t, mut n, mut max, mut sum) = (Instant::now(), 0u32, 0f64, 0f64);
            while t.elapsed().as_secs() < secs {
                let f = frame((n * 8) as u8);
                let t1 = Instant::now();
                let res = lcd.send_packet(&f);
                let ms = t1.elapsed().as_secs_f64() * 1000.0;
                if let Err(e) = res {
                    log(format!("{name}: FALLA en el cuadro {n} tras {ms:.0} ms: {e:#}"));
                    return false;
                }
                (n, max, sum) = (n + 1, max.max(ms), sum + ms);
                std::thread::sleep(Duration::from_millis(66).saturating_sub(t1.elapsed()));
            }
            log(format!("{name}: bien, {n} cuadros, media {:.1} ms, peor {max:.1} ms", sum / n as f64));
            true
        };
        let (mut lcd, _) = open().expect("cierra la aplicación");
        log(format!("abierta: iface {} out {:#x} {:?} in {:#x} {:?}", lcd.interface_num, lcd.ep_out, lcd.ep_out_type, lcd.ep_in, lcd.ep_in_type));
        stream(&lcd, "sin saludo, trozos de 512", 8);
        for gap in [1000u64, 2000, 3500, 6000] {
            std::thread::sleep(Duration::from_millis(gap));
            if !stream(&lcd, &format!("tras {gap} ms de silencio"), 2) {
                drop(lcd);
                let Some((l, t)) = open() else { return };
                log(format!("reabierta en {t:?}"));
                lcd = l;
                stream(&lcd, "reabierta sin saludo", 3);
                break;
            }
        }
        for i in 1..=2 {
            let r = lcd.handshake();
            log(format!("saludo {i}: {:?}", r.map(|d| (d.pm, d.sub, d.width, d.height)).map_err(|e| format!("{e:#}"))));
            if !stream(&lcd, "despues del saludo", 7) {
                drop(lcd);
                let Some((l, t)) = open() else { return };
                log(format!("reabierta en {t:?}"));
                lcd = l;
                stream(&lcd, "reabierta sin saludo", 4);
            }
        }
        drop(lcd);
        let (lcd, _) = open().unwrap();
        stream(&lcd, "cerrar y abrir sin saludo", 4);
    }

    #[test]
    #[ignore = "usa la pantalla real"]
    fn descriptores_lcd() {
        for d in UsbContext::new().unwrap().devices().unwrap().iter() {
            let desc = d.device_descriptor().unwrap();
            if desc.vendor_id() != VID || desc.product_id() != PID {
                continue;
            }
            let c = d.active_config_descriptor().unwrap();
            eprintln!("velocidad {:?}, usb {:?}, version {:?}, consumo declarado {} mA", d.speed(), desc.usb_version(), desc.device_version(), c.max_power());
            for i in c.interfaces().flat_map(|i| i.descriptors().collect::<Vec<_>>()) {
                eprintln!("interfaz {} clase {:#x}", i.interface_number(), i.class_code());
                for e in i.endpoint_descriptors() {
                    eprintln!("  {:#x} {:?} max {} intervalo {}", e.address(), e.transfer_type(), e.max_packet_size(), e.interval());
                }
            }
        }
    }
}
