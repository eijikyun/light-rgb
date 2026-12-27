//! Controles propios: iconos, botones, degradados e interruptores.

use super::theme::*;
use eframe::egui::{
    self, Align2, Color32, FontId, Mesh, Painter, Pos2, Rect, Response, RichText, Sense, Shape, Stroke, StrokeKind,
    TextEdit, Ui, Vec2, WidgetInfo, accesskit::Role, pos2, vec2,
};
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Lcd,
    Rgb,
    Gear,
    ChevronLeft,
    ChevronRight,
    Image,
    Gif,
    Video,
    Monitor,
    Cat,
    Plus,
    Minus,
    Close,
    Refresh,
    Mic,
    RotateLeft,
    RotateRight,
    Pencil,
    Bolt,
    Expand,
}

/// Dibuja un icono pensado en una rejilla de 16×16.
pub fn paint_icon(p: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let k = rect.width() / 16.0;
    let at = |x: f32, y: f32| rect.min + vec2(x, y) * k;
    let st = Stroke::new(1.4 * k, color);
    let line = |pts: &[(f32, f32)]| {
        p.line(pts.iter().map(|&(x, y)| at(x, y)).collect(), st);
    };
    let closed = |pts: &[(f32, f32)]| {
        p.add(Shape::closed_line(pts.iter().map(|&(x, y)| at(x, y)).collect(), st));
    };
    let solid = |pts: &[(f32, f32)]| {
        p.add(Shape::convex_polygon(pts.iter().map(|&(x, y)| at(x, y)).collect(), color, Stroke::NONE));
    };
    let boxed = |x: f32, y: f32, w: f32, h: f32| {
        p.rect_stroke(Rect::from_min_size(at(x, y), vec2(w, h) * k), 1.5 * k, st, StrokeKind::Middle);
    };
    let dot = |x: f32, y: f32, r: f32| {
        p.circle_filled(at(x, y), r * k, color);
    };
    let arc = |cx: f32, cy: f32, r: f32, from: f32, to: f32| {
        let pts = (0..=20).map(|i| {
            let a = from + (to - from) * i as f32 / 20.0;
            at(cx + r * a.cos(), cy + r * a.sin())
        });
        p.line(pts.collect(), st);
    };
    match icon {
        Icon::Lcd | Icon::Monitor => {
            boxed(2.0, 2.5, 12.0, 8.5);
            line(&[(5.5, 13.5), (10.5, 13.5)]);
            if icon == Icon::Monitor {
                line(&[(8.0, 11.0), (8.0, 13.5)]);
            }
        }
        Icon::Rgb => {
            p.circle_stroke(at(8.0, 8.0), 5.5 * k, st);
            dot(8.0, 8.0, 2.0);
        }
        Icon::Gear => {
            p.circle_stroke(at(8.0, 8.0), 3.0 * k, st);
            for i in 0..8 {
                let (s, c) = (i as f32 * PI / 4.0).sin_cos();
                line(&[(8.0 + 4.6 * c, 8.0 + 4.6 * s), (8.0 + 6.4 * c, 8.0 + 6.4 * s)]);
            }
        }
        Icon::ChevronLeft => line(&[(10.0, 3.5), (5.5, 8.0), (10.0, 12.5)]),
        Icon::ChevronRight => line(&[(6.0, 3.5), (10.5, 8.0), (6.0, 12.5)]),
        Icon::Image => {
            boxed(2.0, 2.5, 12.0, 11.0);
            dot(5.5, 6.0, 1.2);
            line(&[(2.5, 11.5), (6.2, 8.2), (9.0, 10.6), (11.0, 8.8), (13.5, 11.5)]);
        }
        Icon::Gif => {
            boxed(2.0, 3.0, 12.0, 10.0);
            solid(&[(6.3, 5.6), (10.6, 8.0), (6.3, 10.4)]);
        }
        Icon::Video => {
            boxed(1.8, 3.5, 8.8, 9.0);
            line(&[(10.6, 6.4), (14.2, 4.5), (14.2, 11.5), (10.6, 9.6)]);
        }
        Icon::Cat => {
            closed(&[
                (3.0, 6.5), (2.6, 2.6), (6.0, 4.6), (8.0, 4.3), (10.0, 4.6), (13.4, 2.6), (13.0, 6.5), (14.0, 9.6),
                (12.6, 12.4), (8.0, 13.8), (3.4, 12.4), (2.0, 9.6),
            ]);
            dot(6.0, 9.2, 0.9);
            dot(10.0, 9.2, 0.9);
        }
        Icon::Plus => {
            line(&[(8.0, 3.0), (8.0, 13.0)]);
            line(&[(3.0, 8.0), (13.0, 8.0)]);
        }
        Icon::Minus => line(&[(3.5, 8.0), (12.5, 8.0)]),
        Icon::Close => {
            line(&[(4.0, 4.0), (12.0, 12.0)]);
            line(&[(12.0, 4.0), (4.0, 12.0)]);
        }
        Icon::Refresh => {
            arc(8.0, 8.0, 5.5, 0.0, TAU - 0.8);
            line(&[(12.6, 1.6), (12.2, 4.6), (9.2, 4.3)]);
        }
        Icon::RotateLeft => {
            arc(8.2, 8.6, 4.9, -2.3, 2.6);
            line(&[(5.2, 1.8), (4.9, 5.0), (8.0, 5.4)]);
        }
        Icon::RotateRight => {
            arc(7.8, 8.6, 4.9, PI + 2.3, PI - 2.6);
            line(&[(10.8, 1.8), (11.1, 5.0), (8.0, 5.4)]);
        }
        Icon::Mic => {
            p.rect_stroke(Rect::from_min_max(at(6.0, 1.5), at(10.0, 9.0)), 2.0 * k, st, StrokeKind::Middle);
            arc(8.0, 7.6, 4.5, 0.0, PI);
            line(&[(8.0, 12.1), (8.0, 14.5)]);
        }
        Icon::Pencil => closed(&[(11.6, 2.2), (13.8, 4.4), (5.2, 13.0), (3.0, 13.0), (3.0, 10.8)]),
        Icon::Bolt => {
            solid(&[(9.2, 1.8), (3.4, 9.1), (8.6, 9.1)]);
            solid(&[(7.4, 6.9), (12.6, 6.9), (6.8, 14.2)]);
        }
        Icon::Expand => {
            line(&[(3.0, 5.5), (3.0, 3.0), (5.5, 3.0)]);
            line(&[(10.5, 3.0), (13.0, 3.0), (13.0, 5.5)]);
            line(&[(13.0, 10.5), (13.0, 13.0), (10.5, 13.0)]);
            line(&[(5.5, 13.0), (3.0, 13.0), (3.0, 10.5)]);
        }
    }
}

/// Rectángulo redondeado con degradado horizontal.
pub fn gradient_rect(p: &Painter, rect: Rect, radius: f32, color: impl Fn(f32) -> Color32) {
    const COLS: usize = 48;
    let r = radius.min(rect.height() / 2.0).min(rect.width() / 2.0);
    let mut mesh = Mesh::default();
    // Más columnas en las esquinas para que la curva se vea limpia.
    let xs = (0..=8)
        .map(|i| r * i as f32 / 8.0)
        .chain((1..COLS).map(|i| r + (rect.width() - 2.0 * r) * i as f32 / COLS as f32))
        .chain((0..=8).map(|i| rect.width() - r + r * i as f32 / 8.0));
    for (i, x) in xs.enumerate() {
        let edge = (r - x.min(rect.width() - x)).max(0.0);
        let inset = r - (r * r - edge * edge).max(0.0).sqrt();
        let c = color(x / rect.width());
        mesh.colored_vertex(pos2(rect.left() + x, rect.top() + inset), c);
        mesh.colored_vertex(pos2(rect.left() + x, rect.bottom() - inset), c);
        if i > 0 {
            let n = i as u32 * 2;
            mesh.add_triangle(n - 2, n - 1, n);
            mesh.add_triangle(n - 1, n + 1, n);
        }
    }
    p.add(mesh);
}

/// Elipse con el color en el centro y transparente en el borde.
pub fn radial_glow(p: &Painter, center: Pos2, radius: Vec2, color: Color32) {
    const SEGS: u32 = 40;
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, color);
    for (ring, fade) in [(0.45, 0.4), (1.0, 0.0)] {
        for i in 0..SEGS {
            let (s, c) = (i as f32 / SEGS as f32 * TAU).sin_cos();
            mesh.colored_vertex(center + vec2(c * radius.x, s * radius.y) * ring, color.gamma_multiply(fade));
        }
    }
    for i in 0..SEGS {
        let (a, b) = (1 + i, 1 + (i + 1) % SEGS);
        mesh.add_triangle(0, a, b);
        mesh.add_triangle(a, a + SEGS, b);
        mesh.add_triangle(b, a + SEGS, b + SEGS);
    }
    p.add(mesh);
}

fn with_label(resp: Response, ui: &Ui, label: &str, selected: Option<bool>) -> Response {
    let enabled = ui.is_enabled();
    resp.widget_info(|| match selected {
        Some(s) => WidgetInfo::selected(Role::Button, enabled, s, label),
        None => WidgetInfo::labeled(Role::Button, enabled, label),
    });
    resp
}

/// Fondo común de botones y tarjetas; devuelve el color del contenido.
pub fn tile_background(p: &Painter, rect: Rect, resp: &Response, active: bool) -> Color32 {
    let hot = resp.hovered() || resp.has_focus();
    p.rect_filled(rect, RADIUS, if hot { SURFACE_HOVER } else { SURFACE });
    if active {
        gradient_rect(p, rect, RADIUS as f32, |t| alpha(brand(t), 0.17));
    }
    let border = match (active, hot) {
        (true, _) => mix(BORDER, CYAN, 0.5),
        (_, true) => mix(BORDER_STRONG, VIOLET, 0.4),
        _ => BORDER,
    };
    p.rect_stroke(rect, RADIUS, Stroke::new(1.0, border), StrokeKind::Inside);
    if active || hot { TEXT } else { MUTED }
}

/// Botón con icono opcional y texto centrados.
pub fn tile_button(ui: &mut Ui, size: Vec2, icon: Option<Icon>, label: &str, active: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let p = ui.painter();
    let color = tile_background(p, rect, &resp, active);
    icon_and_text(ui, rect, icon, label, FontId::proportional(13.0), color);
    with_label(resp, ui, label, Some(active))
}

fn icon_and_text(ui: &Ui, rect: Rect, icon: Option<Icon>, label: &str, font: FontId, color: Color32) {
    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let galley = p.layout_no_wrap(label.into(), font, color);
    let icon_w = if icon.is_some() { 16.0 + 7.0 } else { 0.0 };
    let left = (rect.center().x - (galley.size().x + icon_w) / 2.0).max(rect.left() + 8.0);
    if let Some(icon) = icon {
        let r = Rect::from_center_size(pos2(left + 8.0, rect.center().y), Vec2::splat(16.0));
        paint_icon(&p, r, icon, color);
    }
    p.galley(pos2(left + icon_w, rect.center().y - galley.size().y / 2.0), galley, color);
}

pub fn icon_button(ui: &mut Ui, icon: Icon, tip: &str) -> Response {
    icon_button_tinted(ui, icon, tip, 32.0, None)
}

pub fn icon_button_tinted(ui: &mut Ui, icon: Icon, tip: &str, size: f32, tint: Option<Color32>) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let color = tile_background(ui.painter(), rect, &resp, false);
    let r = Rect::from_center_size(rect.center(), Vec2::splat((size * 0.48).round()));
    paint_icon(ui.painter(), r, icon, tint.unwrap_or(color));
    with_label(resp, ui, tip, None).on_hover_text(tip)
}

/// Botón principal con el degradado de la marca.
pub fn primary_button(ui: &mut Ui, width: f32, icon: Option<Icon>, label: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 38.0), Sense::click());
    let p = ui.painter();
    let lift = if resp.hovered() || resp.has_focus() { 0.14 } else { 0.0 };
    let fade = if ui.is_enabled() { 1.0 } else { 0.45 };
    for (grow, a) in [(5.0, 0.05), (2.5, 0.09)] {
        gradient_rect(p, rect.expand(grow), RADIUS as f32 + grow, |t| alpha(brand(t), a * fade));
    }
    // Un poco más oscuro que la marca pura para que el texto blanco se lea bien.
    let base = |t| mix(mix(brand(t), Color32::BLACK, 0.24), Color32::WHITE, lift);
    gradient_rect(p, rect, RADIUS as f32, |t| base(t).gamma_multiply(fade));
    p.rect_stroke(rect, RADIUS, Stroke::new(1.0, alpha(Color32::WHITE, 0.2)), StrokeKind::Inside);
    icon_and_text(ui, rect, icon, label, semibold(14.0), Color32::WHITE);
    with_label(resp, ui, label, None)
}

pub fn wide_button(ui: &mut Ui, label: &str) -> Response {
    let w = ui.available_width();
    ui.add_sized([w, 34.0], egui::Button::new(label))
}

pub fn link(ui: &mut Ui, label: &str) -> Response {
    let resp = ui.add(egui::Button::new(RichText::new(label).size(12.0).color(CYAN)).frame(false));
    if resp.hovered() {
        let r = resp.rect.shrink2(ui.spacing().button_padding);
        ui.painter().hline(r.x_range(), r.bottom() + 1.0, Stroke::new(1.0, CYAN));
    }
    resp
}

pub fn field_label(ui: &mut Ui, text: &str) -> Response {
    ui.label(RichText::new(text).font(semibold(12.0)).color(MUTED))
}

pub fn note(ui: &mut Ui, text: &str) -> Response {
    ui.label(RichText::new(text).size(12.0).color(MUTED))
}

/// Etiqueta a la izquierda y valor a la derecha.
pub fn label_value(ui: &mut Ui, label: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.set_min_height(18.0);
        ui.spacing_mut().interact_size.y = 18.0;
        field_label(ui, label);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add(egui::Label::new(RichText::new(value).size(12.0).color(TEXT)).truncate());
        });
    });
}

/// Deslizador a todo el ancho con su etiqueta. `true` en `.1` al soltar.
pub fn slider<N: egui::emath::Numeric>(
    ui: &mut Ui,
    label: &str,
    value: &mut N,
    range: std::ops::RangeInclusive<N>,
    step: f64,
    show: impl Fn(N) -> String,
) -> (bool, bool) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        label_value(ui, label, &show(*value));
        ui.spacing_mut().slider_width = ui.available_width();
        ui.spacing_mut().interact_size.y = 22.0;
        let resp = ui.add(egui::Slider::new(value, range).step_by(step).show_value(false));
        let name = label.to_owned();
        let val = value.to_f64();
        resp.widget_info(|| WidgetInfo::slider(true, val, &name));
        (resp.changed(), resp.drag_stopped() || (resp.changed() && !resp.dragged()))
    })
    .inner
}

pub fn text_field(ui: &mut Ui, value: &mut String, hint: &str, width: f32) -> Response {
    let resp = ui.add(
        TextEdit::singleline(value)
            .hint_text(RichText::new(hint).color(mix(MUTED, SURFACE, 0.35)))
            .margin(egui::Margin::symmetric(10, 7))
            .desired_width(width)
            .min_size(vec2(0.0, 32.0)),
    );
    name_field(ui, &resp, hint);
    resp
}

/// Da nombre a un campo que no tiene una etiqueta al lado.
pub fn name_field(ui: &Ui, resp: &Response, name: &str) {
    ui.ctx().accesskit_node_builder(resp.id, |node| node.set_label(name));
}

/// Lista desplegable. `name` la identifica y es lo que leen los lectores de pantalla.
pub fn combo(ui: &mut Ui, name: &str, width: f32, selected: &str, menu: impl FnOnce(&mut Ui)) {
    let shown = egui::ComboBox::from_id_salt(name)
        .width(width)
        .height(260.0)
        .truncate()
        .selected_text(selected)
        .show_ui(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
            menu(ui);
        });
    let label = format!("{name}: {selected}");
    shown.response.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, &label));
}

/// Interruptor de encendido y apagado.
pub fn switch(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(44.0, 24.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let (enabled, value) = (ui.is_enabled(), *on);
    resp.widget_info(|| WidgetInfo::selected(Role::Switch, enabled, value, label));
    let t = ui.ctx().animate_bool(resp.id, *on);
    let p = ui.painter();
    p.rect_filled(rect, 12, SURFACE);
    gradient_rect(p, rect, 12.0, |x| alpha(brand(x), t * 0.85));
    let border = if resp.has_focus() { CYAN } else { BORDER_STRONG };
    p.rect_stroke(rect, 12, Stroke::new(1.0, border), StrokeKind::Inside);
    let x = egui::lerp(rect.left() + 12.0..=rect.right() - 12.0, t);
    p.circle_filled(pos2(x, rect.center().y), 8.0, mix(MUTED, Color32::WHITE, t));
    resp
}

/// Interruptor pequeño en un sitio fijo, para dentro de otro control.
pub fn mini_switch(ui: &mut Ui, id: egui::Id, on: &mut bool, label: &str, center: Pos2) -> bool {
    let rect = Rect::from_center_size(center, vec2(28.0, 15.0));
    let resp = ui.interact(rect.expand(3.0), id, Sense::click());
    if resp.clicked() {
        *on = !*on;
    }
    resp.widget_info(|| WidgetInfo::selected(Role::Switch, true, *on, label));
    paint_switch(ui, id, rect, *on, resp.hovered() || resp.has_focus());
    let clicked = resp.clicked();
    resp.on_hover_text(if *on { "Encendida: sale sola" } else { "Apagada: no sale sola" });
    clicked
}

fn paint_switch(ui: &Ui, id: egui::Id, rect: Rect, on: bool, hot: bool) {
    let t = ui.ctx().animate_bool(id, on);
    let (p, half) = (ui.painter(), rect.height() / 2.0);
    p.rect_filled(rect, half, WELL);
    gradient_rect(p, rect, half, |x| alpha(brand(x), t * 0.85));
    p.rect_stroke(rect, half, Stroke::new(1.0, if hot { CYAN } else { BORDER_STRONG }), StrokeKind::Inside);
    let x = egui::lerp(rect.left() + half..=rect.right() - half, t);
    p.circle_filled(pos2(x, rect.center().y), half * 0.6, mix(MUTED, Color32::WHITE, t));
}

/// Fila entera que se enciende y se apaga: icono, nombre, detalle y el interruptor a la derecha. Con `big` es la
/// tarjeta de un modo. El detalle ocupa las líneas que necesite.
pub fn switch_row(ui: &mut Ui, on: &mut bool, icon: &str, name: &str, detail: &str, big: bool) -> bool {
    let width = ui.available_width();
    let (pad, side, title) = if big { (14.0, 34.0, 15.0) } else { (8.0, 18.0, 13.0) };
    let left = if big { pad + side + 14.0 } else { pad + side + 10.0 };
    let pill = if big { vec2(44.0, 24.0) } else { vec2(28.0, 15.0) };
    let room = width - left - pill.x - pad * 2.0;
    let name_text = elided(ui.painter(), name, semibold(title), TEXT, room);
    let detail_text = ui.painter().layout(detail.into(), FontId::proportional(11.5), MUTED, room);
    let below = if detail.is_empty() { 0.0 } else { detail_text.size().y + 3.0 };
    let text = name_text.size().y + below;
    let (rect, mut resp) = ui.allocate_exact_size(vec2(width, (text + pad * 2.0).max(side + pad * 2.0)), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    resp.widget_info(|| WidgetInfo::selected(Role::Switch, true, *on, name));
    let hot = resp.hovered() || resp.has_focus();
    let p = ui.painter();
    if big {
        tile_background(p, rect, &resp, *on);
    } else if hot {
        p.rect_filled(rect, RADIUS, SURFACE_HOVER);
    }
    let at = Rect::from_center_size(pos2(rect.left() + pad + side / 2.0, rect.center().y), Vec2::splat(side));
    super::svg::paint(p, at, icon, if *on { CYAN } else { MUTED });
    let top = pos2(rect.left() + left, rect.center().y - text / 2.0);
    let step = name_text.size().y + 3.0;
    p.galley(top, name_text, TEXT);
    p.galley(top + vec2(0.0, step), detail_text, MUTED);
    let center = pos2(rect.right() - pad - pill.x / 2.0, rect.center().y);
    paint_switch(ui, resp.id, Rect::from_center_size(center, pill), *on, hot);
    resp.changed()
}

/// Reparte el ancho disponible en dos columnas iguales.
pub fn half_width(ui: &Ui) -> f32 {
    ((ui.available_width() - ui.spacing().item_spacing.x) / 2.0).floor()
}

/// Texto con el degradado de la marca, letra a letra.
pub fn brand_text(p: &Painter, pos: Pos2, align: Align2, text: &str, size: f32) {
    let mut job = egui::text::LayoutJob::default();
    let n = text.chars().count().max(2) as f32 - 1.0;
    for (i, c) in text.chars().enumerate() {
        let color = mix(Color32::WHITE, Color32::from_rgb(206, 190, 255), i as f32 / n);
        job.append(&c.to_string(), 0.0, egui::TextFormat { font_id: display(size), color, ..Default::default() });
    }
    let galley = p.layout_job(job);
    let rect = align.anchor_size(pos, galley.size());
    p.galley(rect.min, galley, Color32::WHITE);
}

/// Logotipo de Light RGB.
pub fn brand_mark(p: &Painter, rect: Rect) {
    let k = rect.width() / 128.0;
    let c = Color32::from_rgb;
    // Vértices con el color que toma el degradado del logotipo en cada punto.
    let tri = |v: [(f32, f32, Color32); 3]| {
        let mut m = Mesh::default();
        for (x, y, col) in v {
            m.colored_vertex(rect.min + vec2(x, y) * k, col);
        }
        m.add_triangle(0, 1, 2);
        p.add(m);
    };
    let (cyan, blue, violet, pink) = (c(0, 245, 255), c(123, 140, 255), c(168, 85, 247), c(255, 42, 122));
    tri([(84.0, 8.0, cyan), (50.0, 64.0, c(70, 170, 255)), (26.0, 76.0, blue)]);
    tri([(84.0, 8.0, c(0, 212, 255)), (68.0, 54.0, c(80, 100, 232)), (50.0, 64.0, c(91, 92, 230))]);
    tri([(68.0, 54.0, c(139, 110, 246)), (106.0, 54.0, violet), (50.0, 64.0, c(143, 150, 255))]);
    tri([(106.0, 54.0, violet), (84.0, 64.0, c(150, 90, 246)), (50.0, 64.0, c(143, 150, 255))]);
    tri([(50.0, 64.0, c(109, 93, 251)), (84.0, 64.0, c(109, 93, 251)), (26.0, 76.0, c(109, 93, 251))]);
    tri([(84.0, 64.0, c(109, 93, 251)), (64.0, 76.0, c(109, 93, 251)), (26.0, 76.0, c(109, 93, 251))]);
    tri([(64.0, 76.0, c(150, 65, 225)), (84.0, 64.0, c(124, 77, 255)), (48.0, 120.0, pink)]);
    tri([(106.0, 54.0, c(192, 132, 252)), (48.0, 120.0, c(255, 42, 133)), (84.0, 64.0, c(210, 90, 245))]);
}

/// Texto de una sola línea que termina en «…» si no cabe.
pub fn elided(p: &Painter, text: &str, font: FontId, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(1.0));
    p.layout_job(job)
}

/// Tarjeta con un nombre y un detalle debajo.
/// Tarjeta con icono, nombre y detalle.
pub fn two_line_card(ui: &mut Ui, size: Vec2, icon: &str, name: &str, detail: &str, active: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let p = ui.painter();
    tile_background(p, rect, &resp, active);
    let at = Rect::from_center_size(pos2(rect.left() + 24.0, rect.center().y), Vec2::splat(22.0));
    super::svg::paint(p, at, icon, if active { CYAN } else { MUTED });
    let w = rect.width() - 56.0;
    p.galley(rect.min + vec2(45.0, 9.0), elided(p, name, semibold(13.0), TEXT, w), TEXT);
    p.galley(rect.min + vec2(45.0, 28.0), elided(p, detail, FontId::proportional(11.5), MUTED, w), MUTED);
    with_label(resp, ui, name, Some(active))
}

/// Dibuja una textura en `img`, recortada a `clip` y con las esquinas redondeadas.
pub fn image_clipped(p: &Painter, tex: egui::TextureId, img: Rect, clip: Rect, radius: f32) {
    let r = img.intersect(clip);
    if !r.is_positive() {
        return;
    }
    let uv = Rect::from_min_max(
        ((r.min - img.min) / img.size()).to_pos2(),
        ((r.max - img.min) / img.size()).to_pos2(),
    );
    p.add(egui::epaint::RectShape::filled(r, radius, Color32::WHITE).with_texture(tex, uv));
}

/// Pasos de rueda sobre un área: positivo hacia arriba.
pub fn wheel_steps(ui: &Ui, resp: &Response) -> f32 {
    if !resp.contains_pointer() {
        return 0.0;
    }
    ui.input(|i| {
        i.events
            .iter()
            .filter_map(|e| match e {
                egui::Event::MouseWheel { delta, .. } if delta.y != 0.0 => Some(delta.y.signum()),
                _ => None,
            })
            .sum()
    })
}
