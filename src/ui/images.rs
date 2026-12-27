//! Imágenes de la ventana. Todo se abre y se reduce en un hilo aparte para no congelarla.

use crate::protocol::MAX_FPS;
use crate::pet::{self, PanelFrame, PetController, PetEmotion, PetRenderer};
use eframe::egui::{ColorImage, Context, TextureFilter, TextureHandle, TextureId, TextureOptions, Vec2, vec2};
use image::RgbaImage;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

const THUMB: u32 = 96;
const MEDIA_MAX: u32 = 720;
const GIF_MAX: u32 = 400;

#[derive(Clone, PartialEq, Eq, Hash)]
pub enum Key {
    /// Miniatura cuadrada de un archivo
    Thumb(String),
    /// Miniatura del gatito con una expresión
    Cat(&'static str),
    /// Archivo elegido para la pantalla, con todos sus cuadros
    Media(String),
    /// Lo mismo para la pantalla del teclado, con los puntos que ella enseña por su lado más largo
    Small(String, u16),
}

enum Frame {
    Still(ColorImage),
    /// Los cuadros de un GIF se guardan en pequeño: entero, uno largo ocupaba más de 50 MB.
    Packed(PanelFrame),
}

impl Frame {
    fn color(&self) -> ColorImage {
        match self {
            Self::Still(img) => img.clone(),
            Self::Packed(f) => to_color_image(&f.image()),
        }
    }
}

type Frames = Vec<(Frame, Duration)>;

struct Loaded {
    tex: TextureHandle,
    frames: Frames,
    shown: usize,
    size: Vec2,
}

pub enum Picture {
    Loading,
    Failed,
    Ready(TextureId, Vec2),
}

pub struct Images {
    tx: Sender<Key>,
    rx: Receiver<(Key, Option<Frames>)>,
    /// `None` mientras carga; `Some(None)` si no se pudo abrir.
    map: HashMap<Key, Option<Option<Loaded>>>,
    start: Instant,
}

pub fn texture_options() -> TextureOptions {
    TextureOptions { mipmap_mode: Some(TextureFilter::Linear), ..TextureOptions::LINEAR }
}

pub fn to_color_image(img: &RgbaImage) -> ColorImage {
    ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw())
}

fn load(key: &Key) -> Option<Frames> {
    let still = |img: RgbaImage| vec![(Frame::Still(to_color_image(&img)), Duration::ZERO)];
    match key {
        Key::Thumb(path) => {
            let img = image::open(path).ok()?;
            Some(still(img.resize_to_fill(THUMB, THUMB, image::imageops::FilterType::Triangle).to_rgba8()))
        }
        Key::Cat(name) => Some(still(pet::cat_thumbnail(PetEmotion::from_str_loose(name), THUMB))),
        Key::Media(path) | Key::Small(path, _) => {
            let gif = Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("gif"));
            let max = match key {
                Key::Small(_, max) => *max as u32,
                _ if gif => GIF_MAX,
                _ => MEDIA_MAX,
            };
            let sprite = pet::load_sprite_asset(Path::new(path), |img| {
                let (w, h) = img.dimensions();
                let k = (max as f32 / w.max(h) as f32).min(1.0);
                let img = pet::resize_to(img, ((w as f32 * k).round() as u32, (h as f32 * k).round() as u32));
                if gif { Frame::Packed(PanelFrame::new(img)) } else { Frame::Still(to_color_image(&img)) }
            })?;
            Some(sprite.frames)
        }
    }
}

impl Images {
    pub fn new(ctx: &Context) -> Self {
        let (tx, job_rx) = channel::<Key>();
        let (done_tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            for key in job_rx {
                let frames = load(&key);
                if done_tx.send((key, frames)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Self { tx, rx, map: HashMap::new(), start: Instant::now() }
    }

    /// Sin ventana: no ocupa memoria ni tiene hilo.
    pub fn idle() -> Self {
        Self { tx: channel().0, rx: channel().1, map: HashMap::new(), start: Instant::now() }
    }

    pub fn poll(&mut self, ctx: &Context) {
        while let Ok((key, frames)) = self.rx.try_recv() {
            let loaded = frames.filter(|f| !f.is_empty()).map(|mut frames| {
                let first = frames[0].0.color();
                let size = vec2(first.width() as f32, first.height() as f32);
                let tex = ctx.load_texture("imagen", first, texture_options());
                // Una imagen fija ya está en la tarjeta gráfica: no hace falta otra copia.
                if frames.len() == 1 {
                    frames.clear();
                }
                Loaded { tex, frames, shown: 0, size }
            });
            // Si mientras tanto se eligió otro archivo, este ya no hace falta.
            if let Some(slot) = self.map.get_mut(&key) {
                *slot = Some(loaded);
            }
        }
    }

    /// Imagen lista para dibujar; la pide si hace falta. `speed` solo afecta a los GIF.
    pub fn get(&mut self, ctx: &Context, key: &Key, speed: f32) -> Picture {
        if !self.map.contains_key(key) {
            // Un GIF entero ocupa mucho: solo se tiene el que se ve.
            let big = |k: &Key| matches!(k, Key::Media(_) | Key::Small(..));
            if big(key) {
                self.map.retain(|k, _| !big(k));
            }
            self.map.insert(key.clone(), None);
            let _ = self.tx.send(key.clone());
        }
        let l = match self.map.get_mut(key) {
            Some(Some(Some(l))) => l,
            Some(Some(None)) => return Picture::Failed,
            _ => return Picture::Loading,
        };
        if l.frames.len() > 1 {
            let total = l.frames[l.frames.len() - 1].1.as_secs_f32();
            let pos = (self.start.elapsed().as_secs_f32() * speed) % total;
            let idx = l.frames.partition_point(|(_, end)| end.as_secs_f32() <= pos).min(l.frames.len() - 1);
            if idx != l.shown {
                l.shown = idx;
                l.tex.set(l.frames[idx].0.color(), texture_options());
            }
            let wait = (l.frames[idx].1.as_secs_f32() - pos).max(0.0) / speed;
            super::animate(ctx, Duration::from_secs_f32(wait.clamp(0.016, 1.0)));
        }
        Picture::Ready(l.tex.id(), l.size)
    }

    /// Miniatura fija, si ya está lista.
    pub fn thumb(&mut self, ctx: &Context, key: Key) -> Option<TextureId> {
        match self.get(ctx, &key, 1.0) {
            Picture::Ready(id, _) => Some(id),
            _ => None,
        }
    }
}

/// Vista previa de la mascota: el mismo dibujo que sale en la pantalla LCD.
pub struct PetPreview {
    ask: Sender<(u32, u32, Duration)>,
    frames: Receiver<ColorImage>,
    tex: Option<TextureHandle>,
    waiting: bool,
}

impl PetPreview {
    pub fn new(ctx: &Context, pet: Arc<PetController>) -> Self {
        let (ask, asked) = channel::<(u32, u32, Duration)>();
        let (tx, frames) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            const IDLE: Duration = Duration::from_secs(1);
            let mut renderer = PetRenderer::new(&pet);
            for (w, h, pace) in asked {
                // El ritmo se lleva aquí: la ventana solo se redibuja si el cuadro cambió.
                let asked_at = Instant::now();
                loop {
                    std::thread::sleep(pace);
                    if renderer.frame(&pet, w, h) || asked_at.elapsed() >= IDLE {
                        break;
                    }
                }
                if tx.send(to_color_image(renderer.image())).is_err() {
                    break;
                }
                // Con espera mínima egui dibuja una vez; con `request_repaint` dibuja dos.
                ctx.request_repaint_after(Duration::from_millis(1));
            }
        });
        Self { ask, frames, tex: None, waiting: false }
    }

    pub fn idle() -> Self {
        Self { ask: channel().0, frames: channel().1, tex: None, waiting: false }
    }

    pub fn texture(&mut self, ctx: &Context, w: u32, h: u32) -> Option<TextureId> {
        const FRAME: Duration = Duration::from_millis(1000 / MAX_FPS as u64);
        while let Ok(img) = self.frames.try_recv() {
            self.waiting = false;
            match &mut self.tex {
                Some(t) => t.set(img, TextureOptions::LINEAR),
                None => self.tex = Some(ctx.load_texture("mascota", img, TextureOptions::LINEAR)),
            }
        }
        if !self.waiting {
            self.waiting = self.ask.send((w, h, super::pace(ctx, FRAME))).is_ok();
        }
        self.tex.as_ref().map(TextureHandle::id)
    }
}
