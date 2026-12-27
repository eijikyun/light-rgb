use crate::hid::{self, CHUNK, HidPipe};
use anyhow::{Context, Result, bail};
use image::{DynamicImage, ImageFormat, RgbaImage, imageops::FilterType};
use serde::{Deserialize, Serialize};
use std::io::Cursor;
use std::time::Duration;

pub const VID: u16 = 0x0416; // 1046 (Winbond / Thermalright USBDISPLAY)
pub const PID: u16 = 0x5302; // 21250
pub const MAGIC: [u8; 4] = [0xDA, 0xDB, 0xDC, 0xDD];
/// Trozos en marcha a la vez al enviar un cuadro.
const QUEUE: usize = 32;
/// La pantalla tarda unos 43 ms en recibir un cuadro. Se deja margen para no ocupar el USB sin parar.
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
    pub pm: u8,
    pub sub: u8,
    pub serial_hex: String,
    pub width: u16,
    pub height: u16,
}

pub struct ThermalrightLcd {
    pipe: HidPipe,
}

impl ThermalrightLcd {
    pub fn open() -> Result<Self> {
        let path = hid::find(VID, PID).context("No se encontró ninguna pantalla Thermalright (0416:5302) conectada")?;
        let pipe = HidPipe::open(&path)
            .context("No se pudo abrir la pantalla 0416:5302. Cierra TRCC si está abierto en segundo plano.")?;
        Ok(Self { pipe })
    }

    pub fn handshake(&self) -> Result<DeviceInfo> {
        let mut out_buf = [0u8; CHUNK];
        out_buf[0..4].copy_from_slice(&MAGIC);
        out_buf[12] = 0x01; // SSCRM_CMD_TYPE_DEV_INFO

        let timeout = Duration::from_millis(1000);
        self.pipe.write(&out_buf, 1, timeout)?;

        let mut in_buf = [0u8; CHUNK];
        let read = self.pipe.read(&mut in_buf, timeout)?;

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
            pm: in_buf[4],
            sub,
            serial_hex,
            width,
            height,
        })
    }

    pub fn send_packet(&self, packet: &[u8]) -> Result<()> {
        self.pipe.write(packet, QUEUE, Duration::from_secs(2))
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
    let total_padded = (total_unpadded + CHUNK - 1) / CHUNK * CHUNK;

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

/// Gira la imagen y la empaqueta en `out`, todo en una pasada. Devuelve si cambió algún píxel
/// respecto a lo que ya había en `out`.
pub fn pack_rgba(img: &RgbaImage, rotate: u16, out: &mut Vec<u8>) -> bool {
    let (w, h) = (img.width() as isize, img.height() as isize);
    // Píxel de origen del primer punto, y cuánto avanza por columna y por fila de la pantalla.
    let (panel_w, panel_h, first, step_x, step_y) = match rotate {
        90 => (h, w, (h - 1) * w, -w, 1),
        180 => (w, h, w * h - 1, -1, -w),
        270 => (h, w, w - 1, w, -1),
        _ => (w, h, 0, 1, w),
    };
    let payload_len = (panel_w * panel_h * 2) as usize;
    let len = (20 + payload_len).next_multiple_of(CHUNK);
    let mut changed = out.len() != len;
    out.resize(len, 0);
    write_header(&mut out[..20], 1, panel_w as u16, panel_h as u16, payload_len as u32);

    let (src, _) = img.as_raw().as_chunks::<4>();
    let (dst, _) = out[20..20 + payload_len].as_chunks_mut::<2>();
    for (y, row) in dst.chunks_exact_mut(panel_w as usize).enumerate() {
        let start = first + y as isize * step_y;
        let mut diff = 0;
        for (x, px) in row.iter_mut().enumerate() {
            let new = rgb565(src[(start + x as isize * step_x) as usize]).to_le_bytes();
            diff |= (px[0] ^ new[0]) | (px[1] ^ new[1]);
            *px = new;
        }
        changed |= diff != 0;
    }
    changed
}

/// Color de 16 bits, el que usa la pantalla.
pub fn rgb565([r, g, b, _]: [u8; 4]) -> u16 {
    (r as u16 >> 3) << 11 | (g as u16 >> 2) << 5 | b as u16 >> 3
}

/// El color que enseña la pantalla. Volver a pasarlo por `rgb565` da el mismo valor.
pub fn from_rgb565(c: u16) -> [u8; 4] {
    let (r, g, b) = ((c >> 11) as u8, (c >> 5) as u8 & 63, c as u8 & 31);
    [r << 3 | r >> 2, g << 2 | g >> 4, b << 3 | b >> 2, 255]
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
    let total_padded = (total_unpadded + CHUNK - 1) / CHUNK * CHUNK;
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
pub mod tests {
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

    /// Ciclos de procesador gastados por este programa. El tiempo que da Windows va a saltos de 15 ms y con
    /// tareas tan cortas sale cualquier cosa.
    pub fn cycles() -> u64 {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentProcess() -> isize;
            fn QueryProcessCycleTime(process: isize, cycles: *mut u64) -> i32;
        }
        let mut n = 0;
        unsafe { QueryProcessCycleTime(GetCurrentProcess(), &mut n) };
        n
    }

    /// Lo que cuesta enviar cuadros según los trozos que hay en marcha a la vez.
    #[test]
    #[ignore = "usa la pantalla real"]
    fn coste_del_envio() {
        let lcd = ThermalrightLcd::open().expect("cierra la aplicación");
        let frames: Vec<_> = (0..8).map(|i| frame(i * 30)).collect();
        for queue in [1, 8, 32, 128, 301, 1, 32] {
            let (cpu, tsc, mut busy) = (cycles(), unsafe { std::arch::x86_64::_rdtsc() }, Duration::ZERO);
            const N: usize = 60;
            for i in 0..N {
                let t = Instant::now();
                lcd.pipe.write(&frames[i % 8], queue, Duration::from_secs(2)).unwrap();
                busy += t.elapsed();
                std::thread::sleep(Duration::from_millis(83).saturating_sub(t.elapsed()));
            }
            let pct = (cycles() - cpu) as f64 / (unsafe { std::arch::x86_64::_rdtsc() } - tsc) as f64 * 100.0;
            eprintln!("{queue:3} a la vez: {:.1} ms por cuadro, {pct:.2}% de un núcleo", busy.as_secs_f64() * 1000.0 / N as f64);
        }
        eprintln!("saludo final: {:?}", lcd.handshake().map(|d| (d.sub, d.width, d.height)).map_err(|e| format!("{e:#}")));
    }

    #[test]
    fn girar_y_empaquetar_da_lo_mismo_que_por_separado() {
        let img = RgbaImage::from_fn(320, 240, |x, y| image::Rgba([x as u8, y as u8, (x ^ y) as u8, 255]));
        for rotate in [0, 90, 180, 270] {
            let turned = apply_rotation(DynamicImage::ImageRgba8(img.clone()), rotate).to_rgb8();
            let mut want = Vec::new();
            build_rgb565_packet_from_rgb24(turned.as_raw(), turned.width() as u16, turned.height() as u16, false, &mut want);
            let mut got = Vec::new();
            assert!(pack_rgba(&img, rotate, &mut got), "la primera vez siempre cambia");
            assert!(got == want, "{rotate}");
            assert!(!pack_rgba(&img, rotate, &mut got), "la misma imagen no cambia");
            let mut other = img.clone();
            other.put_pixel(319, 239, image::Rgba([0, 255, 0, 255]));
            assert!(pack_rgba(&other, rotate, &mut got), "un píxel basta");
        }
        assert!((0..=u16::MAX).all(|c| rgb565(from_rgb565(c)) == c));
    }
}
