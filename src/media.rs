use crate::protocol::{
    FrameFormat, ImageTransform, MAX_FPS, ThermalrightLcd, apply_rotation, build_packet_from_image,
    build_rgb565_packet_from_rgb24, build_rgb565_packet_from_rgba32, prepare_image_for_panel,
};
use anyhow::{Context, Result, bail};
use image::codecs::gif::GifDecoder;
use image::imageops::FilterType;
use image::{AnimationDecoder, DynamicImage, RgbaImage};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use xcap::Monitor;

#[derive(Debug, Clone, Serialize)]
pub struct MonitorInfo {
    pub index: usize,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub x: i32,
    pub y: i32,
    pub is_primary: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct CropRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

pub fn get_monitors() -> Result<Vec<MonitorInfo>> {
    let monitors = Monitor::all().context("No se pudieron enumerar los monitores")?;
    Ok(monitors
        .iter()
        .enumerate()
        .map(|(index, m)| MonitorInfo {
            index,
            name: m.name().unwrap_or_else(|_| format!("Monitor {index}")),
            width: m.width().unwrap_or(0),
            height: m.height().unwrap_or(0),
            x: m.x().unwrap_or(0),
            y: m.y().unwrap_or(0),
            is_primary: m.is_primary().unwrap_or(false),
        })
        .collect())
}

pub fn hold_static_image(
    lcd: &ThermalrightLcd,
    img: &DynamicImage,
    width: u16,
    height: u16,
    format: FrameFormat,
    running: Arc<AtomicBool>,
) -> Result<()> {
    let packet = build_packet_from_image(img, width, height, format, false, FilterType::Lanczos3)?;
    lcd.send_packet(&packet)?;
    // Keepalive cada 1.5s para evitar que el watchdog del firmware apague o limpie la pantalla
    let keepalive = Duration::from_millis(1500);
    let mut last_sent = Instant::now();
    while running.load(Ordering::Relaxed) {
        if last_sent.elapsed() >= keepalive {
            lcd.send_packet(&packet)?;
            last_sent = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

pub fn play_gif(
    lcd: &ThermalrightLcd,
    path: &Path,
    width: u16,
    height: u16,
    transform: ImageTransform,
    format: FrameFormat,
    speed: f32,
    running: Arc<AtomicBool>,
) -> Result<()> {
    let file = File::open(path).with_context(|| format!("No se pudo abrir {}", path.display()))?;
    let decoder = GifDecoder::new(BufReader::new(file))
        .with_context(|| format!("No se pudo decodificar GIF {}", path.display()))?;

    let mut packed_frames: Vec<(Vec<u8>, Duration)> = Vec::new();
    let mut cumulative = Duration::ZERO;
    let speed = speed.max(0.1);

    for frame in decoder.into_frames() {
        let frame = frame.context("Error leyendo fotogramas del GIF")?;
        if !running.load(Ordering::Relaxed) {
            return Ok(());
        }
        let (numer, denom) = frame.delay().numer_denom_ms();
        let delay_ms = if denom == 0 || numer == 0 {
            40.0
        } else {
            (numer as f32 / denom as f32).max(16.0)
        };
        let delay = Duration::from_secs_f32((delay_ms / 1000.0) / speed);
        cumulative += delay;

        let raw_img = DynamicImage::ImageRgba8(frame.into_buffer());
        let prepared = prepare_image_for_panel(&raw_img, width, height, &transform, FilterType::Triangle);
        let packet = build_packet_from_image(&prepared, width, height, format, false, FilterType::Triangle)?;
        packed_frames.push((packet, cumulative));
    }

    if packed_frames.is_empty() {
        bail!("El GIF no contiene fotogramas");
    }
    if packed_frames.len() == 1 {
        let packet = &packed_frames[0].0;
        lcd.send_packet(packet)?;
        let keepalive = Duration::from_millis(1500);
        let mut last_sent = Instant::now();
        while running.load(Ordering::Relaxed) {
            if last_sent.elapsed() >= keepalive {
                lcd.send_packet(packet)?;
                last_sent = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        return Ok(());
    }

    let total_nanos = cumulative.as_nanos().max(1);
    let start = Instant::now();
    let mut last_idx = usize::MAX;
    let mut last_sent = Instant::now();
    let mut avg_tx_nanos: u128 = 0;
    let keepalive = Duration::from_millis(1500);

    while running.load(Ordering::Relaxed) {
        // Compensa la mitad del tiempo de transmisión USB para que el fotograma llegue a tiempo
        let lead = avg_tx_nanos / 2;
        let elapsed_nanos = (start.elapsed().as_nanos() + lead) % total_nanos;
        let pos = Duration::from_nanos(elapsed_nanos as u64);

        let idx = match packed_frames.binary_search_by(|(_, end)| end.cmp(&pos)) {
            Ok(i) => (i + 1) % packed_frames.len(),
            Err(i) => i.min(packed_frames.len() - 1),
        };

        if idx != last_idx || last_sent.elapsed() >= keepalive {
            let t_tx = Instant::now();
            lcd.send_packet(&packed_frames[idx].0)?;
            let tx_ns = t_tx.elapsed().as_nanos();
            avg_tx_nanos = if avg_tx_nanos == 0 {
                tx_ns
            } else {
                (avg_tx_nanos * 3 + tx_ns) / 4
            };
            last_idx = idx;
            last_sent = Instant::now();
        } else {
            let end_time = packed_frames[idx].1;
            let wait = end_time.saturating_sub(pos).min(Duration::from_millis(50));
            std::thread::sleep(wait.max(Duration::from_millis(1)));
        }
    }

    Ok(())
}

pub fn play_video(
    lcd: &ThermalrightLcd,
    path: &Path,
    width: u16,
    height: u16,
    rotate: u16,
    fps: u32,
    loop_video: bool,
    running: Arc<AtomicBool>,
) -> Result<()> {
    let fps = fps.clamp(1, MAX_FPS);
    let mut vf_parts = Vec::new();
    match rotate {
        90 => vf_parts.push("transpose=1".to_string()),
        180 => vf_parts.push("transpose=1,transpose=1".to_string()),
        270 => vf_parts.push("transpose=2".to_string()),
        _ => {}
    }
    vf_parts.push(format!("fps={fps}"));
    vf_parts.push(format!("scale={width}:{height}:flags=bilinear"));
    let vf = vf_parts.join(",");

    let mut cmd = Command::new("ffmpeg");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    cmd.args(["-hide_banner", "-loglevel", "error"]);
    if loop_video {
        cmd.args(["-stream_loop", "-1"]);
    }
    cmd.arg("-i").arg(path);
    cmd.args([
        "-vf",
        &vf,
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgb24",
        "-an",
        "-sn",
        "pipe:1",
    ]);
    cmd.stdout(Stdio::piped()).stderr(Stdio::null());

    let mut child = cmd
        .spawn()
        .context("No se pudo lanzar ffmpeg. Verifica que esté disponible en el PATH.")?;

    let mut stdout = child
        .stdout
        .take()
        .context("No se pudo abrir stdout de ffmpeg")?;

    let frame_bytes = (width as usize) * (height as usize) * 3;
    let mut rgb_buf = vec![0u8; frame_bytes];
    let mut usb_packet = Vec::new();
    let frame_interval = Duration::from_secs_f64(1.0 / fps as f64);

    while running.load(Ordering::Relaxed) {
        let t0 = Instant::now();
        match stdout.read_exact(&mut rgb_buf) {
            Ok(()) => {
                build_rgb565_packet_from_rgb24(&rgb_buf, width, height, false, &mut usb_packet);
                lcd.send_packet(&usb_packet)?;
                if let Some(rem) = frame_interval.checked_sub(t0.elapsed()) {
                    std::thread::sleep(rem);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => {
                let _ = child.kill();
                return Err(e).context("Error leyendo fotograma de video");
            }
        }
    }

    let _ = child.kill();
    let _ = child.wait();
    Ok(())
}

#[cfg(windows)]
#[repr(C)]
struct WinPoint {
    x: i32,
    y: i32,
}

#[cfg(windows)]
#[link(name = "user32")]
unsafe extern "system" {
    fn GetCursorPos(lp_point: *mut WinPoint) -> i32;
}

#[cfg(windows)]
fn get_cursor_pos() -> Option<(i32, i32)> {
    let mut pt = WinPoint { x: 0, y: 0 };
    let ok = unsafe { GetCursorPos(&mut pt) };
    if ok != 0 { Some((pt.x, pt.y)) } else { None }
}

#[cfg(not(windows))]
fn get_cursor_pos() -> Option<(i32, i32)> {
    None
}

/// Dibuja un cursor nítido estilo flecha (blanco con borde negro) sobre la imagen a resolución del panel.
fn draw_cursor_overlay(img: &mut RgbaImage, cx: i32, cy: i32) {
    // 1 = borde negro, 2 = relleno blanco (11x16 px)
    const CURSOR_SPRITE: &[&[u8]] = &[
        b"1",
        b"11",
        b"121",
        b"1221",
        b"12221",
        b"122221",
        b"1222221",
        b"12222221",
        b"122222221",
        b"1222222221",
        b"12222211111",
        b"1221221",
        b"121 1221",
        b"11  1221",
        b"     1221",
        b"      11",
    ];

    let w = img.width() as i32;
    let h = img.height() as i32;
    for (dy, row) in CURSOR_SPRITE.iter().enumerate() {
        let py = cy + dy as i32;
        if py < 0 || py >= h {
            continue;
        }
        for (dx, &cell) in row.iter().enumerate() {
            let px = cx + dx as i32;
            if px < 0 || px >= w {
                continue;
            }
            match cell {
                b'1' => img.put_pixel(px as u32, py as u32, image::Rgba([10, 12, 16, 255])),
                b'2' => img.put_pixel(px as u32, py as u32, image::Rgba([255, 255, 255, 255])),
                _ => {}
            }
        }
    }
}

/// Copia una zona del escritorio ya reducida al tamaño de la pantalla LCD. La reducción la hace
/// Windows, así no pasa por aquí la imagen del monitor completo en cada cuadro.
#[cfg(windows)]
struct ScreenGrab {
    screen: windows::Win32::Graphics::Gdi::HDC,
    canvas: windows::Win32::Graphics::Gdi::HDC,
    bitmap: windows::Win32::Graphics::Gdi::HBITMAP,
    old: windows::Win32::Graphics::Gdi::HGDIOBJ,
    pixels: *mut u8,
    size: (u32, u32),
}

#[cfg(windows)]
impl ScreenGrab {
    fn new(w: u32, h: u32) -> Result<Self> {
        use windows::Win32::Graphics::Gdi::*;
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32), // de arriba abajo
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let screen = GetDC(None);
            let canvas = CreateCompatibleDC(Some(screen));
            let mut pixels = std::ptr::null_mut();
            let bitmap = match CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut pixels, None, 0) {
                Ok(b) => b,
                Err(e) => {
                    let _ = DeleteDC(canvas);
                    ReleaseDC(None, screen);
                    return Err(e).context("No se pudo preparar la captura");
                }
            };
            let old = SelectObject(canvas, bitmap.into());
            SetStretchBltMode(canvas, HALFTONE);
            let _ = SetBrushOrgEx(canvas, 0, 0, None);
            Ok(Self { screen, canvas, bitmap, old, pixels: pixels.cast(), size: (w, h) })
        }
    }

    fn capture(&mut self, x: i32, y: i32, w: u32, h: u32) -> Result<RgbaImage> {
        use windows::Win32::Graphics::Gdi::*;
        let (dw, dh) = self.size;
        let bgra = unsafe {
            StretchBlt(self.canvas, 0, 0, dw as i32, dh as i32, Some(self.screen), x, y, w as i32, h as i32, SRCCOPY)
                .ok()
                .context("Error capturando pantalla")?;
            let _ = GdiFlush();
            std::slice::from_raw_parts(self.pixels, (dw * dh * 4) as usize)
        };
        let rgba = bgra.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
        RgbaImage::from_raw(dw, dh, rgba).context("Error reconstruyendo la captura")
    }
}

#[cfg(windows)]
impl Drop for ScreenGrab {
    fn drop(&mut self) {
        use windows::Win32::Graphics::Gdi::*;
        unsafe {
            SelectObject(self.canvas, self.old);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.canvas);
            ReleaseDC(None, self.screen);
        }
    }
}

pub fn stream_monitor(
    lcd: &ThermalrightLcd,
    monitor_index: usize,
    width: u16,
    height: u16,
    rotate: u16,
    fps: u32,
    crop: Option<CropRect>,
    running: Arc<AtomicBool>,
) -> Result<()> {
    let monitors = Monitor::all().context("No se pudieron enumerar los monitores")?;
    let monitor = monitors.get(monitor_index).with_context(|| {
        format!("No existe el monitor con índice {monitor_index}")
    })?;

    let mon_x = monitor.x().unwrap_or(0);
    let mon_y = monitor.y().unwrap_or(0);
    let is_landscape = rotate == 90 || rotate == 270;
    let view_w = if is_landscape { height as u32 } else { width as u32 };
    let view_h = if is_landscape { width as u32 } else { height as u32 };

    let fps = fps.clamp(1, MAX_FPS);
    let frame_interval = Duration::from_secs_f64(1.0 / fps as f64);
    let keepalive = Duration::from_millis(1500);
    let mut usb_packet = Vec::new();
    let mut last_packet: Vec<u8> = Vec::new();
    let mut last_sent = Instant::now() - keepalive;

    // Zona que se copia, en píxeles del monitor
    let (mon_w, mon_h) = (monitor.width()?.max(1), monitor.height()?.max(1));
    let (x, y, w, h) = match crop.filter(|c| c.w > 0 && c.h > 0) {
        Some(c) => {
            let (x, y) = (c.x.min(mon_w - 1), c.y.min(mon_h - 1));
            (x, y, c.w.min(mon_w - x), c.h.min(mon_h - y))
        }
        None => (0, 0, mon_w, mon_h),
    };
    let (src_x, src_y) = (mon_x + x as i32, mon_y + y as i32);
    let mut grab = ScreenGrab::new(view_w, view_h)?;

    while running.load(Ordering::Relaxed) {
        let t0 = Instant::now();
        let mut logical_rgba = grab.capture(src_x, src_y, w, h)?;

        // El cursor se dibuja a tamaño real de la pantalla para que siga siendo nítido
        if let Some((gx, gy)) = get_cursor_pos() {
            let (rx, ry) = (gx - src_x, gy - src_y);
            if rx >= 0 && ry >= 0 && rx < w as i32 && ry < h as i32 {
                let px = (rx as f32 / w as f32 * view_w as f32).round() as i32;
                let py = (ry as f32 / h as f32 * view_h as f32).round() as i32;
                draw_cursor_overlay(&mut logical_rgba, px, py);
            }
        }

        let final_rgba = if rotate != 0 {
            apply_rotation(DynamicImage::ImageRgba8(logical_rgba), rotate).to_rgba8()
        } else {
            logical_rgba
        };

        build_rgb565_packet_from_rgba32(final_rgba.as_raw(), width, height, false, &mut usb_packet);

        // Solo transmite por USB HID cuando el cuadro cambió o toca keepalive (evita saturar el teclado HID)
        if usb_packet != last_packet || last_sent.elapsed() >= keepalive {
            lcd.send_packet(&usb_packet)?;
            last_packet.clear();
            last_packet.extend_from_slice(&usb_packet);
            last_sent = Instant::now();
        }

        if let Some(rem) = frame_interval.checked_sub(t0.elapsed()) {
            std::thread::sleep(rem);
        }
    }

    Ok(())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// La captura reducida por Windows debe verse como la del monitor completo reducida aquí.
    #[test]
    #[ignore = "captura el escritorio"]
    fn la_captura_reducida_es_fiel() {
        let m = &Monitor::all().unwrap()[0];
        let (x, y, w, h) = (m.x().unwrap(), m.y().unwrap(), m.width().unwrap(), m.height().unwrap());
        let mut grab = ScreenGrab::new(320, 240).unwrap();
        let t = Instant::now();
        let small = grab.capture(x, y, w, h).unwrap();
        let new = t.elapsed();
        let t = Instant::now();
        let full = DynamicImage::ImageRgba8(m.capture_image().unwrap()).resize_exact(320, 240, FilterType::Triangle).to_rgba8();
        let old = t.elapsed();
        let diff: u64 = small.iter().zip(full.iter()).map(|(a, b)| a.abs_diff(*b) as u64).sum();
        let diff = diff as f64 / small.len() as f64;
        eprintln!("antes {old:?}, ahora {new:?}, diferencia media {diff:.1} de 255");
        assert!(diff < 8.0);
    }
}
