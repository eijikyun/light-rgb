//! Icono junto al reloj: abre la ventana o cierra la aplicación.

use crate::backend::{Backend, EventSink};
use crate::system;
use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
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

/// Ventana abierta, o 0 si solo está el icono.
static WINDOW: AtomicIsize = AtomicIsize::new(0);
static OPEN: AtomicBool = AtomicBool::new(false);

pub fn set_window(hwnd: Option<isize>) {
    WINDOW.store(hwnd.unwrap_or(0), Ordering::SeqCst);
}

/// Trae la ventana al frente o, si está cerrada, pide abrirla.
pub fn request_open(events: &EventSink) {
    match WINDOW.load(Ordering::SeqCst) {
        0 => {
            OPEN.store(true, Ordering::SeqCst);
            events.wake();
        }
        hwnd => system::show_window(hwnd),
    }
}

#[cfg(test)]
pub fn window() -> isize {
    WINDOW.load(Ordering::SeqCst)
}

pub fn open_requested() -> bool {
    OPEN.load(Ordering::SeqCst)
}

pub fn clear_request() {
    OPEN.store(false, Ordering::SeqCst);
}

pub fn set_visible(visible: bool) {
    TRAY.with(|t| {
        if let Some(tray) = t.borrow().as_ref() {
            let _ = tray.set_visible(visible);
        }
    });
}

pub fn install(backend: Arc<Backend>) -> Result<(), String> {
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

    let events = backend.events.clone();
    TrayIconEvent::set_event_handler(Some(move |event| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
            request_open(&events);
        }
    }));
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| match event.id.as_ref() {
        "open" => request_open(&backend.events),
        "quit" => {
            set_visible(false);
            backend.stop_current();
            std::process::exit(0);
        }
        _ => {}
    })));
    Ok(())
}
