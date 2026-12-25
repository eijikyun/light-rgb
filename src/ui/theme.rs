//! Colores, tipografías y estilo general.

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke, TextStyle, vec2,
};
use std::sync::Arc;

pub const BG: Color32 = Color32::from_rgb(7, 9, 15);
pub const PANEL: Color32 = Color32::from_rgb(12, 15, 24);
pub const SURFACE: Color32 = Color32::from_rgb(20, 25, 37);
pub const SURFACE_HOVER: Color32 = Color32::from_rgb(30, 37, 54);
pub const WELL: Color32 = Color32::from_rgb(7, 9, 15);
pub const BORDER: Color32 = Color32::from_rgb(32, 38, 51);
pub const BORDER_STRONG: Color32 = Color32::from_rgb(50, 58, 74);
pub const TEXT: Color32 = Color32::from_rgb(238, 242, 248);
pub const MUTED: Color32 = Color32::from_rgb(147, 160, 184);
pub const CYAN: Color32 = Color32::from_rgb(0, 229, 255);
pub const VIOLET: Color32 = Color32::from_rgb(139, 92, 246);
pub const MAGENTA: Color32 = Color32::from_rgb(255, 42, 133);
pub const MINT: Color32 = Color32::from_rgb(0, 255, 163);
pub const DANGER: Color32 = Color32::from_rgb(251, 113, 133);
pub const RADIUS: u8 = 7;

pub fn alpha(c: Color32, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (a.clamp(0.0, 1.0) * 255.0).round() as u8)
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t.clamp(0.0, 1.0)).round() as u8;
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}

/// Degradado de la marca: cian, violeta y magenta.
pub fn brand(t: f32) -> Color32 {
    if t < 0.52 {
        mix(CYAN, VIOLET, t / 0.52)
    } else {
        mix(VIOLET, MAGENTA, (t - 0.52) / 0.48)
    }
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("display".into()))
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let base = fonts.families[&FontFamily::Proportional].clone();

    // Segoe UI viene con Windows; si falta, se usa la tipografía incluida en egui.
    let mut system = |key: &str, file: &str| -> Option<String> {
        let dir = std::env::var_os("WINDIR")?;
        let bytes = std::fs::read(std::path::Path::new(&dir).join("Fonts").join(file)).ok()?;
        fonts.font_data.insert(key.into(), Arc::new(FontData::from_owned(bytes)));
        Some(key.into())
    };
    let regular = system("segoe", "segoeui.ttf");
    let semi = system("segoe-semibold", "seguisb.ttf");
    let symbols = system("segoe-symbol", "seguisym.ttf");
    let mono = system("consolas", "consola.ttf");
    fonts.font_data.insert(
        "audiowide".into(),
        Arc::new(FontData::from_static(include_bytes!("../../branding/fonts/Audiowide-Regular.ttf"))),
    );

    let chain = |first: Vec<Option<String>>| -> Vec<String> {
        first.into_iter().flatten().chain(base.clone()).collect()
    };
    let families = [
        (FontFamily::Proportional, vec![regular.clone(), symbols.clone()]),
        (FontFamily::Name("semibold".into()), vec![semi, regular.clone(), symbols]),
        (FontFamily::Name("display".into()), vec![Some("audiowide".into()), regular]),
    ];
    for (family, first) in families {
        fonts.families.insert(family, chain(first));
    }
    if let Some(mono) = mono {
        fonts.families.entry(FontFamily::Monospace).or_default().insert(0, mono);
    }
    ctx.set_fonts(fonts);
}

pub fn install(ctx: &egui::Context) {
    install_fonts(ctx);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Small, 12.0),
            (TextStyle::Body, 13.5),
            (TextStyle::Button, 13.0),
            (TextStyle::Heading, 16.0),
        ]
        .into_iter()
        .map(|(k, v)| (k, FontId::proportional(v)))
        .chain([(TextStyle::Monospace, FontId::monospace(12.0))])
        .collect();

        let sp = &mut s.spacing;
        sp.item_spacing = vec2(8.0, 8.0);
        sp.button_padding = vec2(12.0, 7.0);
        sp.interact_size = vec2(32.0, 32.0);
        sp.icon_width = 16.0;
        sp.icon_width_inner = 9.0;
        sp.menu_margin = Margin::same(6);
        sp.scroll = egui::style::ScrollStyle::thin();

        let v = &mut s.visuals;
        v.dark_mode = true;
        v.panel_fill = Color32::TRANSPARENT;
        v.window_fill = SURFACE;
        v.window_stroke = Stroke::new(1.0, BORDER_STRONG);
        v.menu_corner_radius = CornerRadius::same(RADIUS);
        v.window_corner_radius = CornerRadius::same(11);
        v.extreme_bg_color = SURFACE;
        v.text_edit_bg_color = Some(SURFACE);
        v.selection.bg_fill = alpha(VIOLET, 0.55);
        v.selection.stroke = Stroke::new(1.0, CYAN);
        v.hyperlink_color = CYAN;
        v.error_fg_color = DANGER;
        v.weak_text_color = Some(MUTED);
        v.slider_trailing_fill = true;
        v.interact_cursor = Some(egui::CursorIcon::PointingHand);

        let w = &mut v.widgets;
        for (state, fill, border, text) in [
            (&mut w.noninteractive, SURFACE, BORDER, TEXT),
            (&mut w.inactive, SURFACE, BORDER, TEXT),
            (&mut w.hovered, SURFACE_HOVER, mix(BORDER_STRONG, VIOLET, 0.5), TEXT),
            (&mut w.active, SURFACE_HOVER, CYAN, Color32::WHITE),
            (&mut w.open, SURFACE_HOVER, mix(BORDER, CYAN, 0.45), TEXT),
        ] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::new(1.0, border);
            state.fg_stroke = Stroke::new(1.0, text);
            state.corner_radius = CornerRadius::same(RADIUS);
            state.expansion = 0.0;
        }
        // El carril de los deslizadores usa este color y debe verse sobre el panel.
        w.inactive.bg_fill = BORDER_STRONG;
    });
}
