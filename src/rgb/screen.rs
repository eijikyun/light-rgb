//! Colores de la pantalla principal para las luces. La tarjeta gráfica reduce la imagen y aquí solo
//! se leen unos cientos de puntos; si en la pantalla no cambia nada, no se hace nada.

use super::effects::{DARK, RAM_COLS, Rgb, SECTORS, Sectors};
use super::fury::MODULE_LEDS;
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
            Ok(Self { ctx, output, scaled, view, level, small, size: (w as usize, h as usize), pending: false })
        }
    }

    /// Recoge la imagen pedida la vez anterior y, si `ask`, pide otra; así nunca se espera a la tarjeta gráfica.
    /// `None` si no hay nada nuevo. Un error obliga a volver a abrir (cambio de resolución, bloqueo…).
    pub fn read(&mut self, ask: bool) -> Result<Option<(Sectors, Seen)>> {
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
                        out = Some((sectors(pixels, pitch, self.size), Seen::new(pixels, pitch, self.size)));
                        self.ctx.Unmap(&self.small, 0);
                        self.pending = false;
                    }
                    Err(e) if e.code() == DXGI_ERROR_WAS_STILL_DRAWING => return Ok(None),
                    Err(e) => return Err(e.into()),
                }
            }
            if !ask {
                return Ok(out);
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

/// Lo que hace falta para reconocer escenas: qué parte de la pantalla es de un rojo y de un azul vivos, y la luz
/// media.
#[derive(Debug)]
pub struct Seen {
    red: f32,
    blue: f32,
    light: f32,
    /// Cuánto color hay: en un día gris, casi nada.
    color: f32,
}

impl Seen {
    fn new(bgra: &[u8], pitch: usize, (w, h): (usize, usize)) -> Self {
        let mut seen = Self { red: 0.0, blue: 0.0, light: 0.0, color: 0.0 };
        for p in (0..h).flat_map(|y| bgra[y * pitch..][..w * 4].as_chunks::<4>().0) {
            let ([r, g, b], hi, lo) = point(p);
            seen.light += hi;
            seen.color += hi - lo;
            if hi > 0.2 {
                seen.red += (r == hi && g < 0.12 * r && b < 0.25 * r) as u8 as f32;
                seen.blue += (b == hi && r < 0.35 * b && g < 0.6 * b) as u8 as f32;
            }
        }
        let points = (w * h) as f32;
        Self { red: seen.red / points, blue: seen.blue / points, light: seen.light / points, color: seen.color / points }
    }
}

/// Reconoce sirenas de policía y rayos por cómo cambia la pantalla.
#[derive(Default)]
pub struct Scenes {
    /// Último color que mandaba, si era el rojo, y cuándo se han ido turnando.
    red: Option<bool>,
    /// Lo mismo, pero contando también cuando no manda ninguno.
    before: Option<bool>,
    turns: Vec<f32>,
    /// Cuánto rojo y azul ha habido en los últimos segundos. El mínimo es el fondo, que no cuenta.
    lately: Vec<(f32, f32, f32)>,
    siren_until: f32,
    /// Luz media de los últimos segundos.
    usual: Option<f32>,
    calm_at: f32,
    /// Parte del último rato en la que la escena ha sido gris y sin mucha luz.
    gloom: f32,
}

impl Scenes {
    /// `t` va en segundos. Devuelve si acaba de caer un rayo.
    pub fn see(&mut self, s: &Seen, t: f32) -> bool {
        const LEAST: f32 = 0.004;
        self.lately.retain(|l| t - l.0 < 2.5);
        self.lately.push((t, s.red, s.blue));
        let red = s.red - self.lately.iter().map(|l| l.1).fold(1.0, f32::min);
        let blue = s.blue - self.lately.iter().map(|l| l.2).fold(1.0, f32::min);
        let now = if red > LEAST && red > 2.0 * blue {
            Some(true)
        } else if blue > LEAST && blue > 2.0 * red {
            Some(false)
        } else {
            None
        };
        if now.is_some() && now != self.red {
            if self.red.is_some() {
                self.turns.push(t);
            }
            self.red = now;
        }
        // Rojo y azul turnándose varias veces en poco tiempo: nada más en un juego lo hace así.
        self.turns.retain(|at| t - at < 3.0);
        // Una vez en marcha basta con que siga parpadeando algo: entre destello y destello la cámara se mueve.
        let blinks = now.is_some() && now != self.before;
        self.before = now;
        if blinks && (self.turns.len() >= 4 || self.siren(t)) {
            self.siren_until = t + 4.0;
        }
        let usual = self.usual.get_or_insert(s.light);
        let bolt = *usual < 0.12 && s.light > *usual + 0.2 && t > self.calm_at;
        if bolt {
            self.calm_at = t + 0.5;
        }
        *usual += (s.light - *usual) * 0.08;
        let gray = s.color < 0.06 && (0.008..0.35).contains(&s.light);
        self.gloom += (gray as u8 as f32 - self.gloom) * 0.05;
        bolt
    }

    /// Un paisaje de lluvia, si además suena como ella.
    pub fn gloomy(&self) -> bool {
        self.gloom > 0.7
    }

    pub fn siren(&self, t: f32) -> bool {
        t < self.siren_until
    }
}

/// Media vuelta en rojo y media en azul que se turnan, y un módulo de RAM de cada color.
pub fn siren(t: f32) -> Sectors {
    let color = |red: bool| if red { [1.0, 0.0, 0.0] } else { [0.0, 0.0, 1.0] };
    std::array::from_fn(|i| {
        if i < SECTORS {
            color((i < SECTORS / 2) == (t.rem_euclid(0.7) < 0.35))
        } else {
            // Más despacio: es lo que le da tiempo a cambiar.
            color((i < SECTORS + MODULE_LEDS) == (t.rem_euclid(2.4) < 1.2))
        }
    })
}

/// Colores, pesos, luz y número de puntos que caen en una zona.
#[derive(Clone, Copy, Default)]
struct Area {
    color: Rgb,
    weight: f32,
    light: f32,
    points: f32,
}

impl Area {
    /// Los colores vivos pesan más: si no, casi cualquier escena acaba en gris.
    fn add(&mut self, (c, hi, lo): (Rgb, f32, f32)) {
        let weight = 0.1 + 0.5 * (hi - lo) + 0.2 * hi;
        self.color.iter_mut().zip(c).for_each(|(a, v)| *a += v * weight);
        self.weight += weight;
        self.light += hi;
        self.points += 1.0;
    }

    fn mean(&self) -> (Rgb, f32) {
        (self.color.map(|v| v / self.weight.max(0.001)), self.light / self.points.max(1.0))
    }
}

/// Media de cada porción de la pantalla vista desde el centro y de cada franja de la RAM.
fn sectors(bgra: &[u8], pitch: usize, (w, h): (usize, usize)) -> Sectors {
    let mut areas = DARK.map(|_| Area::default());
    for y in 0..h {
        let dy = (y as f32 + 0.5) / h as f32 - 0.5;
        // El primer LED de cada módulo es el de abajo.
        let led = MODULE_LEDS - 1 - y * MODULE_LEDS / h;
        for x in 0..w {
            let dx = (x as f32 + 0.5) / w as f32 - 0.5;
            let p = point(&bgra[y * pitch + x * 4..]);
            let turn = (dy.atan2(dx) / std::f32::consts::TAU).rem_euclid(1.0);
            areas[(turn * SECTORS as f32).round() as usize % SECTORS].add(p);
            areas[SECTORS + x * RAM_COLS / w * MODULE_LEDS + led].add(p);
        }
    }
    std::array::from_fn(|i| {
        let (color, light) = areas[i].mean();
        if i < SECTORS { lit(color, light) } else { strip(color, light) }
    })
}

/// El color para las luces, sin que alumbre más de lo que toca: `light` es la luz media de la escena.
fn lit(c: Rgb, light: f32) -> Rgb {
    let c = vivid(c);
    let scale = (light.sqrt() / c[0].max(c[1]).max(c[2]).max(0.001)).min(1.0);
    c.map(|v| v * scale)
}

/// Para una franja de la RAM: lo casi negro se queda apagado y el resto gana contraste, para que se vea también con
/// el brillo bajo.
fn strip(c: Rgb, light: f32) -> Rgb {
    let c = vivid(c);
    let scale = (light - 0.02).max(0.0).powf(0.7) / c[0].max(c[1]).max(c[2]).max(0.001);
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
    fn la_ram_se_enciende_por_trozos() {
        let (w, h) = (48, 27);
        let ram = |f: &dyn Fn(usize, usize) -> [u8; 3]| {
            let image: Vec<u8> = (0..w * h).flat_map(|i| f(i % w, i / w).into_iter().rev().chain([255])).collect();
            let s = sectors(&image, w * 4, (w, h));
            move |module: usize, led: usize| s[SECTORS + module * MODULE_LEDS + led]
        };
        // Fondo oscuro, como el de un editor, con una franja blanca arriba y un botón naranja abajo a la derecha.
        let at = ram(&|x, y| match (x, y) {
            (_, 0..3) => [250; 3],
            (30..48, 24..) => [255, 130, 0],
            _ => [38, 38, 36],
        });
        assert!(at(0, 11)[0] > 0.7 && at(1, 11)[2] > 0.7, "arriba, blanco: {:?}", at(0, 11));
        assert!((2..10).all(|l| at(0, l)[0] < 0.1 && at(1, l)[0] < 0.1), "por el medio, oscura");
        let [r, _, b] = at(1, 0);
        assert!(r > 0.6 && b < 0.2 && at(0, 0)[0] < 0.1, "abajo, naranja solo a la derecha: {r} {b}");
        // Una escena normal se ve, también con el brillo bajo.
        let day = ram(&|_, _| [120, 125, 130]);
        assert!((0..MODULE_LEDS).all(|l| day(0, l)[1] > 0.3));
        assert_eq!(ram(&|_, _| [0; 3])(0, 5), [0.0; 3]);
    }

    #[test]
    fn reconoce_sirenas_y_rayos() {
        let seen = |red, blue, light| Seen { red, blue, light, color: 0.1 };
        let run = |f: &dyn Fn(f32) -> Seen| {
            let (mut s, mut siren, mut bolts) = (Scenes::default(), 0, 0);
            for i in 0..80 {
                let t = i as f32 * 0.1;
                bolts += s.see(&f(t), t) as u32;
                siren += s.siren(t) as u32;
            }
            (siren, bolts)
        };
        let (on, bolts) = run(&|t| if t % 0.6 < 0.3 { seen(0.02, 0.001, 0.05) } else { seen(0.001, 0.02, 0.05) });
        assert!(on > 50 && bolts == 0, "{on} {bolts}");
        // Con pausas de casi tres segundos sigue encendida, y se apaga cuando deja de parpadear.
        let (on, _) = run(&|t| if t > 2.5 && t % 2.9 > 0.2 { seen(0.0, 0.0, 0.05) } else if t % 0.6 < 0.3 { seen(0.02, 0.0, 0.05) } else { seen(0.0, 0.02, 0.05) });
        assert!(on > 60, "{on}");
        let (on, _) = run(&|t| if t > 2.0 { seen(0.02, 0.0, 0.05) } else if t % 0.6 < 0.3 { seen(0.02, 0.0, 0.05) } else { seen(0.0, 0.02, 0.05) });
        assert!((30..55).contains(&on), "{on}");
        // Con un cielo azul detrás también se ve.
        let (on, _) = run(&|t| if t % 0.8 < 0.4 { seen(0.03, 0.27, 0.2) } else { seen(0.002, 0.3, 0.2) });
        assert!(on > 45, "{on}");
        // Rojo y azul quietos, o uno que cambia una sola vez, no son una sirena.
        assert_eq!(run(&|_| seen(0.05, 0.05, 0.1)), (0, 0));
        assert_eq!(run(&|t| if t < 4.0 { seen(0.2, 0.0, 0.1) } else { seen(0.0, 0.2, 0.1) }), (0, 0));
        // Una explosión naranja que parpadea tampoco.
        assert_eq!(run(&|t| if t % 0.6 < 0.3 { seen(0.02, 0.0, 0.1) } else { seen(0.0, 0.0, 0.1) }).0, 0);
        // Un rayo de noche sí; el mismo destello de día, no.
        assert_eq!(run(&|t| if (4.0..4.15).contains(&t) { seen(0.0, 0.0, 0.6) } else { seen(0.0, 0.0, 0.03) }), (0, 1));
        assert_eq!(run(&|t| if (4.0..4.15).contains(&t) { seen(0.0, 0.0, 0.8) } else { seen(0.0, 0.0, 0.3) }), (0, 0));
        let mut s = Scenes::default();
        (0..60).for_each(|i| { s.see(&Seen { red: 0.0, blue: 0.0, light: 0.1, color: 0.02 }, i as f32 * 0.1); });
        assert!(s.gloomy());
        (0..60).for_each(|i| { s.see(&Seen { red: 0.0, blue: 0.0, light: 0.3, color: 0.2 }, 6.0 + i as f32 * 0.1); });
        assert!(!s.gloomy(), "un día de sol no es de lluvia");
        let image: Vec<u8> = (0..100).flat_map(|i| if i < 10 { [0, 0, 255, 255] } else if i < 30 { [255, 40, 0, 255] } else { [0, 130, 255, 255] }).collect();
        let s = Seen::new(&image, 40, (10, 10));
        assert!((s.red - 0.1).abs() < 0.001 && (s.blue - 0.2).abs() < 0.001, "el naranja no cuenta: {} {}", s.red, s.blue);
    }

    #[test]
    #[ignore = "lee el escritorio"]
    fn se_lee_la_pantalla() {
        let mut s = Screen::open().unwrap();
        let (mut got, start) = (0, std::time::Instant::now());
        let mut spent = std::time::Duration::ZERO;
        for _ in 0..60 {
            let t = std::time::Instant::now();
            if let Some(c) = s.read(true).unwrap() {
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
