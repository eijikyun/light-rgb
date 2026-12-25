//! Icono junto al reloj: abre la ventana o cierra la aplicación.

use crate::backend::Backend;
use crate::system;
use std::cell::RefCell;
use std::sync::Arc;
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

thread_local! {
    /// El icono solo puede usarse desde el hilo que lo creó, el de la ventana.
    static TRAY: RefCell<Option<TrayIcon>> = const { RefCell::new(None) };
}

pub fn app_icon() -> (Vec<u8>, u32, u32) {
    let img = image::load_from_memory(include_bytes!("../../icons/icon.png"))
        .expect("icono incluido en el ejecutable")
        .thumbnail(64, 64)
        .to_rgba8();
    let (w, h) = img.dimensions();
    (img.into_raw(), w, h)
}

pub fn install(ctx: &eframe::egui::Context, backend: Arc<Backend>, hwnd: isize) -> Result<(), String> {
    let open = MenuItem::with_id("open", "Abrir Light RGB", true, None);
    let quit = MenuItem::with_id("quit", "Salir", true, None);
    let menu = Menu::new();
    menu.append_items(&[&open, &quit]).map_err(|e| e.to_string())?;
    let (rgba, w, h) = app_icon();
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip("Light RGB — Pantalla y RGB")
        .with_icon(Icon::from_rgba(rgba, w, h).map_err(|e| e.to_string())?)
        .build()
        .map_err(|e| e.to_string())?;
    TRAY.with(|t| *t.borrow_mut() = Some(tray));

    let ctx_click = ctx.clone();
    TrayIconEvent::set_event_handler(Some(move |event| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
            system::show_window(hwnd);
            ctx_click.request_repaint();
        }
    }));
    let ctx = ctx.clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| match event.id.as_ref() {
        "open" => {
            system::show_window(hwnd);
            ctx.request_repaint();
        }
        "quit" => {
            TRAY.with(|t| {
                if let Some(tray) = t.borrow().as_ref() {
                    let _ = tray.set_visible(false);
                }
            });
            backend.stop_current();
            std::process::exit(0);
        }
        _ => {}
    })));
    Ok(())
}
