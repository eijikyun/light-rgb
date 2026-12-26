//! Colores de la pantalla principal para las luces. La tarjeta gráfica reduce la imagen y aquí solo
//! se leen unos cientos de puntos; si en la pantalla no cambia nada, no se hace nada.

use super::effects::{Rgb, SECTORS, Sectors};
use anyhow::{Context, Result};
use libloading::Library;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::{GUID, HRESULT, Interface};

/// Ancho máximo de la imagen que se lee.
const WIDTH: u32 = 48;

pub struct Screen {
    ctx: ID3D11DeviceContext,
    output: IDXGIOutputDuplication,
    /// Copia de la pantalla con sus reducciones a la mitad, a la cuarta parte…
    scaled: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    level: u32,
    small: ID3D11Texture2D,
    size: (usize, usize),
    /// Hay una imagen pedida que aún no se ha leído.
    pending: bool,
    /// Tono que destacaba la última vez.
    hue: usize,
}

type CreateFactory = unsafe extern "system" fn(*const GUID, *mut *mut c_void) -> HRESULT;
type CreateDevice = unsafe extern "system" fn(
    *mut c_void,
    D3D_DRIVER_TYPE,
    *mut c_void,
    D3D11_CREATE_DEVICE_FLAG,
    *const D3D_FEATURE_LEVEL,
    u32,
    u32,
    *mut Option<ID3D11Device>,
    *mut D3D_FEATURE_LEVEL,
    *mut Option<ID3D11DeviceContext>,
) -> HRESULT;

/// Función de una biblioteca gráfica. Se busca al usarla y no al arrancar el programa: solo con tener
/// Direct3D cargado, el controlador gráfico ocupa unos 50 MB. No se descarga, porque puede tener hilos.
unsafe fn system_fn<T: Copy>(dll: &str, name: &[u8]) -> Result<T> {
    let dir = std::env::var_os("SystemRoot").context("sin carpeta de Windows")?;
    let path = std::path::Path::new(&dir).join("System32").join(dll);
    let lib = ManuallyDrop::new(unsafe { Library::new(path) }?);
    Ok(*unsafe { lib.get::<T>(name) }?)
}

fn primary() -> Result<(IDXGIAdapter1, IDXGIOutput1)> {
    unsafe {
        let create: CreateFactory = system_fn("dxgi.dll", b"CreateDXGIFactory1\0")?;
        let mut raw = std::ptr::null_mut();
        create(&IDXGIFactory1::IID, &mut raw).ok()?;
        let factory = IDXGIFactory1::from_raw(raw);
        for a in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(a) else { break };
            for o in 0.. {
                let Ok(output) = adapter.EnumOutputs(o) else { break };
                let r = output.GetDesc()?.DesktopCoordinates;
                if (r.left, r.top) == (0, 0) && r.right > 0 {
                    return Ok((adapter, output.cast()?));
                }
            }
        }
    }
    anyhow::bail!("No se encontró la pantalla principal")
}

impl Screen {
    pub fn open() -> Result<Self> {
        let (adapter, output) = primary()?;
        unsafe {
            let (mut device, mut ctx) = (None, None);
            let create: CreateDevice = system_fn("d3d11.dll", b"D3D11CreateDevice\0")?;
            create(
                adapter.as_raw(),
                D3D_DRIVER_TYPE_UNKNOWN,
                std::ptr::null_mut(),
                D3D11_CREATE_DEVICE_SINGLETHREADED | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS,
                std::ptr::null(),
                0,
                D3D11_SDK_VERSION,
                &mut device,
                std::ptr::null_mut(),
                &mut ctx,
            )
            .ok()?;
            let (device, ctx) = (device.context("sin dispositivo gráfico")?, ctx.context("sin contexto gráfico")?);
            let output = output.DuplicateOutput(&device).context("Windows no deja leer la pantalla ahora")?;
            let mode = output.GetDesc().ModeDesc;
            let level = (0..).find(|l| mode.Width >> l <= WIDTH).unwrap_or(0);
            let (w, h) = ((mode.Width >> level).max(1), (mode.Height >> level).max(1));
            let texture = |desc: D3D11_TEXTURE2D_DESC| -> Result<ID3D11Texture2D> {
                let mut out = None;
                device.CreateTexture2D(&desc, None, Some(&mut out))?;
                out.context("sin textura")
            };
            let base = D3D11_TEXTURE2D_DESC {
                Width: mode.Width,
                Height: mode.Height,
                MipLevels: level + 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                CPUAccessFlags: 0,
                MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
            };
            let scaled = texture(base)?;
            let small = texture(D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 1,
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
                ..base
            })?;
            let mut view = None;
            device.CreateShaderResourceView(&scaled, None, Some(&mut view))?;
            let view = view.context("sin vista")?;
            Ok(Self { ctx, output, scaled, view, level, small, size: (w as usize, h as usize), pending: false, hue: HUES })
        }
    }

    /// Recoge la imagen pedida la vez anterior y pide otra; así nunca se espera a la tarjeta gráfica.
    /// `None` si no hay nada nuevo. Un error obliga a volver a abrir (cambio de resolución, bloqueo…).
    pub fn read(&mut self) -> Result<Option<(Sectors, Rgb)>> {
        let mut out = None;
        unsafe {
            if self.pending {
                let mut map = D3D11_MAPPED_SUBRESOURCE::default();
                let wait = D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32;
                match self.ctx.Map(&self.small, 0, D3D11_MAP_READ, wait, Some(&mut map)) {
                    Ok(()) => {
                        let len = map.RowPitch as usize * self.size.1;
                        let pixels = std::slice::from_raw_parts(map.pData.cast::<u8>(), len);
                        let pitch = map.RowPitch as usize;
                        out = Some((sectors(pixels, pitch, self.size), main_color(pixels, pitch, self.size, &mut self.hue)));
                        self.ctx.Unmap(&self.small, 0);
                        self.pending = false;
                    }
                    Err(e) if e.code() == DXGI_ERROR_WAS_STILL_DRAWING => return Ok(None),
                    Err(e) => return Err(e.into()),
                }
            }
            let (mut info, mut frame) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
            match self.output.AcquireNextFrame(0, &mut info, &mut frame) {
                Ok(()) => {}
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(out),
                Err(e) => return Err(e.into()),
            }
            // Con `LastPresentTime` a cero solo se movió el ratón.
            if info.LastPresentTime != 0
                && let Some(image) = frame.and_then(|f| f.cast::<ID3D11Texture2D>().ok())
            {
                self.ctx.CopySubresourceRegion(&self.scaled, 0, 0, 0, 0, &image, 0, None);
                self.ctx.GenerateMips(&self.view);
                self.ctx.CopySubresourceRegion(&self.small, 0, 0, 0, 0, &self.scaled, self.level, None);
                self.ctx.Flush();
                self.pending = true;
            }
            self.output.ReleaseFrame()?;
        }
        Ok(out)
    }
}

/// Color de un punto, de 0 a 1 y en luz real, con su máximo y su mínimo.
fn point(p: &[u8]) -> (Rgb, f32, f32) {
    let c = [p[2], p[1], p[0]].map(|v| (v as f32 / 255.0).powi(2));
    (c, c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]))
}

const HUES: usize = 12;

/// El color que más destaca, para las luces que solo enseñan uno. No es la media: un rojo en un lado y un
/// azul en el otro darían un rosa que no está en la pantalla. Si ocupa poco, sí se mezcla con el resto de la
/// escena, para que un detalle no se lleve toda la luz. `last` es el tono anterior: solo se cambia por otro que
/// gane con claridad.
fn main_color(bgra: &[u8], pitch: usize, (w, h): (usize, usize), last: &mut usize) -> Rgb {
    // Un grupo por tono y, al final, el de los grises.
    let mut groups = [([0.0f32; 3], 0.0f32); HUES + 1];
    let mut count = [0.0f32; HUES + 1];
    let (mut mean, mut light) = ([0.0f32; 3], 0.0);
    let points = (w * h) as f32;
    for p in (0..h).flat_map(|y| bgra[y * pitch..][..w * 4].as_chunks::<4>().0) {
        let (c, hi, lo) = point(p);
        let chroma = hi - lo;
        let group = if chroma < 0.3 * hi || hi < 0.01 {
            HUES
        } else {
            let sector = if hi == c[0] {
                (c[1] - c[2]) / chroma
            } else if hi == c[1] {
                2.0 + (c[2] - c[0]) / chroma
            } else {
                4.0 + (c[0] - c[1]) / chroma
            };
            (sector.rem_euclid(6.0) / 6.0 * HUES as f32).round() as usize % HUES
        };
        let weight = 0.08 + 0.5 * chroma + 0.2 * hi;
        count[group] += 1.0 / points;
        light += hi / points;
        mean.iter_mut().zip(c).for_each(|(m, v)| *m += v / points);
        let (acc, total) = &mut groups[group];
        for (a, v) in acc.iter_mut().zip(c) {
            *a += v * weight;
        }
        *total += weight;
    }
    // Un color entre dos tonos cae repartido en ambos: cada uno cuenta con sus vecinos.
    let near = |i: usize| if i == HUES { vec![i] } else { vec![(i + HUES - 1) % HUES, i, (i + 1) % HUES] };
    let score = |i: usize| near(i).iter().map(|&n| groups[n].1).sum::<f32>() * if i == *last { 1.25 } else { 1.0 };
    let best = (0..=HUES).max_by(|a, b| score(*a).total_cmp(&score(*b))).unwrap_or(HUES);
    *last = best;
    let total = near(best).iter().map(|&n| groups[n].1).sum::<f32>().max(0.001);
    let share = (2.0 * near(best).iter().map(|&n| count[n]).sum::<f32>()).min(1.0);
    let color = |k: usize| near(best).iter().map(|&n| groups[n].0[k]).sum::<f32>() / total;
    glow(std::array::from_fn(|k| color(k) * share + mean[k] * (1.0 - share)), light)
}

/// Media de cada porción de la pantalla vista desde el centro. Los colores vivos pesan más: si no,
/// casi cualquier escena acaba en gris.
fn sectors(bgra: &[u8], pitch: usize, (w, h): (usize, usize)) -> Sectors {
    // Suma de colores, de pesos, de luz y número de puntos.
    let mut sum = [([0.0f32; 3], 0.0f32, 0.0f32, 0.0f32); SECTORS];
    for y in 0..h {
        let dy = (y as f32 + 0.5) / h as f32 - 0.5;
        for x in 0..w {
            let dx = (x as f32 + 0.5) / w as f32 - 0.5;
            let (c, hi, lo) = point(&bgra[y * pitch + x * 4..]);
            let weight = 0.1 + 0.5 * (hi - lo) + 0.2 * hi;
            let turn = (dy.atan2(dx) / std::f32::consts::TAU).rem_euclid(1.0);
            let (acc, total, light, points) = &mut sum[(turn * SECTORS as f32).round() as usize % SECTORS];
            for (a, v) in acc.iter_mut().zip(c) {
                *a += v * weight;
            }
            *total += weight;
            *light += hi;
            *points += 1.0;
        }
    }
    sum.map(|(acc, total, light, points)| lit(acc.map(|v| v / total.max(0.001)), light / points.max(1.0)))
}

/// El color para las luces, sin que alumbre más de lo que toca: `light` es la luz media de la escena.
fn lit(c: Rgb, light: f32) -> Rgb {
    let c = vivid(c);
    let scale = (light.sqrt() / c[0].max(c[1]).max(c[2]).max(0.001)).min(1.0);
    c.map(|v| v * scale)
}

/// Para una luz de un solo color. Cuánto alumbra lo decide el brillo que elige el usuario: la escena solo lo mueve
/// un poco. Si no, con el brillo bajo se quedaría apagada casi siempre.
fn glow(c: Rgb, light: f32) -> Rgb {
    let c = vivid(c);
    let scale = 0.75 * light.sqrt().sqrt() / c[0].max(c[1]).max(c[2]).max(0.001);
    c.map(|v| (v * scale).min(1.0))
}

/// Quita parte del blanco y levanta un poco las escenas oscuras. Un gris se queda gris: si no, el menor
/// tinte de un fondo oscuro acabaría en un color que nadie ve en la pantalla.
fn vivid(c: Rgb) -> Rgb {
    let (hi, lo) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    let color = (((hi - lo) / hi.max(0.001) - 0.3) / 0.3).clamp(0.0, 1.0);
    let gray = 0.4 * (c[0] + c[1] + c[2]) / 3.0;
    c.map(|v| (gray + (v - 0.4 * lo - gray) * color).max(0.0).powf(0.75))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cada_lado_de_la_pantalla_va_a_su_lado() {
        let (w, h) = (40, 22);
        let red_left: Vec<u8> =
            (0..w * h).flat_map(|i| if i % w < w / 2 { [0, 0, 255, 255] } else { [255, 0, 0, 255] }).collect();
        let s = sectors(&red_left, w * 4, (w, h));
        assert!(s[0][2] > 0.9 && s[0][0] < 0.1, "a la derecha, azul: {:?}", s[0]);
        assert!(s[SECTORS / 2][0] > 0.9 && s[SECTORS / 2][2] < 0.1, "a la izquierda, rojo");
        let black = sectors(&vec![0; w * h * 4], w * 4, (w, h));
        assert!(black.iter().flatten().all(|v| *v == 0.0));
    }

    #[test]
    fn el_color_principal_esta_en_la_pantalla() {
        let (w, h) = (40, 22);
        let main = |f: &dyn Fn(usize) -> [u8; 3]| {
            let image: Vec<u8> = (0..w * h).flat_map(|i| f(i).into_iter().rev().chain([255])).collect();
            main_color(&image, w * 4, (w, h), &mut HUES.clone())
        };
        let [r, _, b] = main(&|i| if i % w < 22 { [255, 0, 0] } else { [0, 0, 255] });
        assert!(r > 0.7 && b < 0.1, "rojo y azul no dan rosa");
        let [r, g, b] = main(&|_| [44, 40, 45]);
        assert!(r == g && g == b && r > 0.0, "un gris algo rosado se queda gris: {:?}", [r, g, b]);
        let [r, g, _] = main(&|i| if i % w < 6 { [255, 130, 0] } else { [30, 30, 32] });
        assert!(r > 0.3 && g < 0.7 * r, "un color vivo gana a un fondo oscuro: {r} {g}");
        assert!(r < 0.5, "pero alumbra según lo que ocupa: {r}");
        // Un detalle de color no tiñe un paisaje gris.
        let [r, _, b] = main(&|i| if i % w < 4 { [255, 0, 0] } else { [120, 125, 130] });
        assert!(r < 1.6 * b, "{r} {b}");
        // Dos colores casi iguales de grandes: se queda con el que ya tenía.
        let split = |left: usize, last: &mut usize| {
            let image: Vec<u8> = (0..w * h).flat_map(|i| if i % w < left { [0, 0, 255, 255] } else { [255, 0, 0, 255] }).collect();
            main_color(&image, w * 4, (w, h), last)
        };
        let mut hue = HUES;
        assert!(split(22, &mut hue)[0] > 0.7 && split(19, &mut hue)[0] > 0.7 && split(10, &mut hue)[2] > 0.7);
        // Con el brillo bajo se tiene que seguir viendo: una escena normal y una de noche.
        assert!(main(&|_| [120, 125, 130])[0] > 0.45 && main(&|_| [40, 40, 44])[0] > 0.25);
        let white = main(&|i| if i % w < 2 { [0, 80, 255] } else { [250, 250, 250] });
        assert!(white[0] == white[2], "y una pantalla blanca es blanca: {white:?}");
        assert_eq!(main(&|_| [0; 3]), [0.0; 3]);
    }

    #[test]
    #[ignore = "lee el escritorio"]
    fn se_lee_la_pantalla() {
        let mut s = Screen::open().unwrap();
        let (mut got, start) = (0, std::time::Instant::now());
        let mut spent = std::time::Duration::ZERO;
        for _ in 0..60 {
            let t = std::time::Instant::now();
            if let Some(c) = s.read().unwrap() {
                got += 1;
                if got == 1 {
                    eprintln!("{:?} puntos: {c:.2?}", s.size);
                }
            }
            spent += t.elapsed();
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        eprintln!("{got} imágenes en {:?}, {:?} por lectura", start.elapsed(), spent / 60);
        assert!(got > 0, "la pantalla no cambió");
    }
}
