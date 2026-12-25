//! Pruebas de la ventana sin hardware, disco ni red. Las imágenes quedan en `target/ui-preview`.

use super::lcd::{Mode, placed_image};
use super::rgb::{parse_hex, to_hex};
use super::*;
use crate::config::SavedLcd;
use crate::media::MonitorInfo;
use crate::protocol::{DeviceInfo, FitMode, ImageTransform, prepare_image_for_panel};
use crate::rgb::{RgbApplyParams, RgbDeviceInfo, RgbEffect};
use crate::vdd::VddStatus;
use eframe::egui::{Pos2, Rect};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::sync::{Mutex, MutexGuard};

/// Algunos controladores gráficos fallan si varias pruebas dibujan a la vez.
static GPU: Mutex<()> = Mutex::new(());

fn gpu() -> MutexGuard<'static, ()> {
    GPU.lock().unwrap_or_else(|e| e.into_inner())
}

fn device(id: &str, name: &str, protocol: &str, bus: &str, zones: &[&str]) -> RgbDeviceInfo {
    RgbDeviceInfo {
        id: id.into(),
        vendor: String::new(),
        name: name.into(),
        bus: bus.into(),
        protocol: protocol.into(),
        zones: zones.iter().map(|z| z.to_string()).collect(),
        default_selected: id == "fury:smbus",
    }
}

fn sprite(name: &str) -> String {
    format!("{}/ui/assets/sprites/{name}", env!("CARGO_MANIFEST_DIR"))
}

fn open(size: [f32; 2], lcd: bool) -> (Harness<'static, App>, Sender<UiEvent>) {
    let (tx, rx) = channel();
    let sender = tx.clone();
    let mut h = Harness::builder().with_size(size).with_max_steps(4).build_eframe(move |cc| {
        let mut profile = SavedProfile::default();
        profile.pet.ensure_valid();
        let backend = Backend::new(EventSink::new(tx, cc.egui_ctx.clone()), profile.clone(), false);
        App::new(&cc.egui_ctx, backend, rx, profile)
    });
    let info = DeviceInfo {
        interface_num: 0,
        ep_in: 0x81,
        ep_out: 2,
        pm: 0,
        sub: 58,
        serial_hex: String::new(),
        width: 240,
        height: 320,
    };
    let color = |effect| RgbApplyParams { zone: None, effect, r: 0, g: 229, b: 255, brightness: 80, speed: 1 };
    for ev in [
        UiEvent::LcdConnected(lcd.then_some(info)),
        UiEvent::Vdd(VddStatus { installed: true, enabled: false, device_name: None, instance_id: None }),
        UiEvent::Monitors {
            list: vec![MonitorInfo {
                index: 0,
                name: "Monitor de prueba".into(),
                width: 2560,
                height: 1440,
                x: 0,
                y: 0,
                is_primary: true,
            }],
            select_secondary: false,
        },
        UiEvent::RgbDevices(vec![
            device("fury:smbus", "Kingston FURY DDR5", "PawnIO", "SMBus", &["Ambas RAM", "RAM 1", "RAM 2"]),
            device("msi:0db0:0076", "MSI Mystic Light", "HID", "USB", &["JARGB 1", "JARGB 2"]),
        ]),
        UiEvent::RgbStates(HashMap::from([("fury:smbus".to_string(), color(RgbEffect::Rainbow))])),
        UiEvent::RefreshDone,
    ] {
        sender.send(ev).unwrap();
    }
    h.run_steps(3);
    (h, sender)
}

/// Da tiempo a los hilos que cargan imágenes y guarda una captura.
fn shot(h: &mut Harness<'_, App>, name: &str) -> image::RgbaImage {
    for _ in 0..12 {
        std::thread::sleep(Duration::from_millis(60));
        h.step();
    }
    let img = h.render().expect("dibujo");
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/ui-preview");
    std::fs::create_dir_all(&dir).unwrap();
    img.save(dir.join(format!("{name}.png"))).unwrap();
    img
}

fn click(h: &mut Harness<'_, App>, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(3);
}

#[test]
fn capturas_pantalla() {
    let _gpu = gpu();
    let (mut h, _tx) = open([1180.0, 740.0], true);
    shot(&mut h, "lcd-vacia");
    let s = &mut h.state_mut().lcd;
    s.file = sprite("happy.jpg");
    s.live = Some("Imagen".into());
    s.editing = true;
    shot(&mut h, "lcd-imagen-editando");
    h.state_mut().lcd.set_mode(Mode::Monitor);
    h.state_mut().lcd.crop_on = true;
    h.state_mut().lcd.rotate = 90;
    shot(&mut h, "lcd-monitor-horizontal");
}

#[test]
fn capturas_mascota() {
    let _gpu = gpu();
    let (mut h, tx) = open([1180.0, 740.0], true);
    h.state_mut().lcd.set_mode(Mode::Pet);
    for (text, user) in [("¿Qué tal?", true), ("¡Miau! Muy bien, con ganas de jugar un rato contigo.", false)] {
        tx.send(UiEvent::Chat { text: text.into(), user }).unwrap();
    }
    shot(&mut h, "mascota");
    click(&mut h, "Editar acción Feliz");
    shot(&mut h, "mascota-editor");
}

#[test]
fn capturas_rgb() {
    let _gpu = gpu();
    let (mut h, _tx) = open([1180.0, 740.0], true);
    h.state_mut().open_view(View::Rgb);
    shot(&mut h, "rgb-ram");
    h.state_mut().rgb.select("msi:0db0:0076");
    shot(&mut h, "rgb-ventiladores");
}

#[test]
fn capturas_ajustes() {
    let _gpu = gpu();
    let (mut h, _tx) = open([1180.0, 1500.0], true);
    h.state_mut().open_view(View::Settings);
    h.state_mut().set_feedback("Error de ejemplo".into(), true);
    shot(&mut h, "ajustes");
}

#[test]
fn capturas_ventana_minima() {
    let _gpu = gpu();
    let (mut h, _tx) = open([960.0, 640.0], true);
    h.state_mut().sidebar_opened = Some(Instant::now());
    h.state_mut().lcd.editing = true;
    h.state_mut().preset_name = Some("Noche".into());
    shot(&mut h, "minima");
}

#[test]
fn sin_pantalla_se_abre_rgb() {
    let (h, _tx) = open([1180.0, 740.0], false);
    assert!(h.state().view == View::Rgb);
    assert!(h.query_by_label("Pantalla CPU").is_none());
}

/// Quieta no debe gastar: sin ratón ni animaciones, nadie pide otro redibujo.
/// `run_ok` comprueba además que todos los controles tengan nombre para lectores de pantalla.
#[test]
fn quieta_no_se_redibuja() {
    let (mut h, _tx) = open([1180.0, 740.0], true);
    h.state_mut().rgb.select("msi:0db0:0076");
    for view in [View::Lcd, View::Rgb, View::Settings] {
        h.state_mut().open_view(view);
        h.run_steps(20);
        assert!(h.run_ok().is_some(), "sigue pidiendo redibujos");
    }
    h.state_mut().open_view(View::Lcd);
    h.state_mut().preset_name = Some(String::new());
    h.state_mut().lcd.set_mode(Mode::Monitor);
    h.state_mut().lcd.crop_on = true;
    h.run_steps(20);
    assert!(h.run_ok().is_some(), "sigue pidiendo redibujos");
}

#[test]
fn los_modos_cambian_las_opciones() {
    let (mut h, _tx) = open([1180.0, 740.0], true);
    click(&mut h, "Video");
    assert!(h.state().lcd.mode == Mode::Video);
    assert!(h.query_by_label("Editar").is_none());
    click(&mut h, "GIF");
    click(&mut h, "Encajar");
    assert!(h.state().lcd.fit == FitMode::Contain);
    click(&mut h, "Rotar +90°");
    assert_eq!(h.state().lcd.rotate, 90);
    click(&mut h, "Aplicar en pantalla");
    assert_eq!(h.state().feedback.0, "Selecciona un GIF primero.");
}

#[test]
fn se_crea_una_accion_y_se_elimina() {
    let (mut h, _tx) = open([1180.0, 1400.0], true);
    h.state_mut().lcd.set_mode(Mode::Pet);
    h.run_steps(3);
    let before = h.state().active_pet().actions.len();
    click(&mut h, "Añadir nueva acción");
    click(&mut h, "Guardar");
    assert_eq!(h.state().feedback.0, "Escribe un nombre para la acción.");
    h.state_mut().pet_ui.set_edit_name("Bailar");
    click(&mut h, "Guardar");
    assert_eq!(h.state().active_pet().actions.len(), before + 1);
    assert_eq!(h.state().backend.profile().pet.active_pet().actions.len(), before + 1);
    click(&mut h, "Eliminar acciones");
    click(&mut h, "Bailar");
    assert_eq!(h.state().active_pet().actions.len(), before);
}

#[test]
fn cada_modo_vuelve_igual_tras_guardarse() {
    let (mut h, _tx) = open([1180.0, 740.0], true);
    let s = &mut h.state_mut().lcd;
    s.file = "C:/a.gif".into();
    s.rotate = 270;
    s.zoom = 1.6;
    s.pan = vec2(0.5, -0.25);
    s.crop_on = true;
    for mode in [Mode::Image, Mode::Gif, Mode::Video, Mode::Monitor, Mode::Pet] {
        s.set_mode(mode);
        let saved: SavedLcd = s.to_saved().unwrap();
        let mut other = lcd::LcdState::new(&UiPrefs::default());
        other.load_saved(&saved);
        let (a, b) = (serde_json::to_string(&saved).unwrap(), serde_json::to_string(&other.to_saved().unwrap()).unwrap());
        assert_eq!(a, b);
    }
}

#[test]
fn hex_de_ida_y_vuelta() {
    assert_eq!(parse_hex("#00E5FF"), Some([0, 229, 255]));
    assert_eq!(parse_hex("ff2a85").map(to_hex).as_deref(), Some("#FF2A85"));
    for bad in ["", "#12345", "#GGGGGG", "#ñññ", "+12345"] {
        assert_eq!(parse_hex(bad), None, "{bad}");
    }
}

/// La vista previa debe colocar la imagen igual que lo que se envía a la pantalla.
#[test]
fn la_vista_previa_coincide_con_la_pantalla() {
    let src = image::RgbaImage::from_pixel(400, 200, image::Rgba([255, 255, 255, 255]));
    let src = image::DynamicImage::ImageRgba8(src);
    for fit in [FitMode::Contain, FitMode::Cover, FitMode::Fill] {
        for (zoom, x, y) in [(1.0, 0.0, 0.0), (1.5, 0.5, -1.0), (1.2, -1.0, 1.0)] {
            let t = ImageTransform { fit, zoom, pan_x: x, pan_y: y, rotate: 0 };
            let out = prepare_image_for_panel(&src, 240, 320, &t, image::imageops::FilterType::Nearest).to_rgba8();
            let lit: Vec<_> = out.enumerate_pixels().filter(|(_, _, p)| p.0[0] > 0).map(|(x, y, _)| (x, y)).collect();
            let edge = |f: fn(&(u32, u32)) -> u32| (lit.iter().map(f).min().unwrap(), lit.iter().map(f).max().unwrap() + 1);
            let ((x0, x1), (y0, y1)) = (edge(|p| p.0), edge(|p| p.1));

            let screen = Rect::from_min_size(Pos2::ZERO, vec2(240.0, 320.0));
            let r = placed_image(screen, vec2(400.0, 200.0), fit, zoom, vec2(x, y)).intersect(screen);
            for (got, want) in [(r.left(), x0), (r.right(), x1), (r.top(), y0), (r.bottom(), y1)] {
                assert!((got - want as f32).abs() <= 1.5, "{fit:?} {zoom} {x} {y}: {got} != {want}");
            }
        }
    }
}

/// Abre la ventana de verdad unos segundos: arranque en la bandeja, abrir, cerrar con la X y
/// volver a abrir. Se ejecuta aparte: `cargo test --lib ventana_real -- --ignored`.
#[cfg(windows)]
#[test]
#[ignore = "abre una ventana en el escritorio"]
fn ventana_real() {
    use std::time::Duration;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn FindWindowW(class: *const u16, title: *const u16) -> isize;
        fn IsWindowVisible(hwnd: isize) -> i32;
        fn PostMessageW(hwnd: isize, msg: u32, w: usize, l: isize) -> i32;
        fn GetWindowRect(hwnd: isize, rect: *mut [i32; 4]) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetProcessTimes(p: isize, a: *mut u64, b: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
        fn GetCurrentProcess() -> isize;
    }
    let cpu_ms = || {
        let (mut a, mut b, mut k, mut u) = (0, 0, 0, 0);
        unsafe { GetProcessTimes(GetCurrentProcess(), &mut a, &mut b, &mut k, &mut u) };
        (k + u) / 10_000
    };
    std::thread::spawn(move || {
        let wait = |ms| std::thread::sleep(Duration::from_millis(ms));
        let title: Vec<u16> = system::WINDOW_TITLE.encode_utf16().chain([0]).collect();
        let mut ok = true;
        let mut check = |name: &str, pass: bool| {
            eprintln!("{} {name}", if pass { "bien " } else { "FALLO" });
            ok &= pass;
        };
        wait(4000);
        let hwnd = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
        let visible = || unsafe { IsWindowVisible(hwnd) != 0 };
        check("la ventana existe", hwnd != 0);
        check("arranca escondida", !visible());
        let mut r = [0; 4];
        unsafe { GetWindowRect(hwnd, &mut r) };
        check("queda dentro del escritorio", r[0] >= 0 && r[1] >= 0);
        let before = cpu_ms();
        wait(3000);
        let hidden = cpu_ms() - before;
        check(&format!("escondida casi no gasta ({hidden} ms de CPU en 3 s)"), hidden < 300);
        system::show_window(hwnd);
        wait(3000);
        check("se abre", visible());
        for _ in 0..2 {
            unsafe { PostMessageW(hwnd, 0x0010, 0, 0) }; // WM_CLOSE
            wait(1000);
            check("la X la esconde", !visible());
            system::show_window(hwnd);
            wait(1000);
            check("se vuelve a abrir", visible());
        }
        std::process::exit(if ok { 0 } else { 1 });
    });
    let options = eframe::NativeOptions {
        // El mismo motor gráfico que usa el ejecutable.
        renderer: eframe::Renderer::Glow,
        event_loop_builder: Some(Box::new(|b| {
            use winit::platform::windows::EventLoopBuilderExtWindows;
            b.with_any_thread(true);
        })),
        ..Default::default()
    };
    let mut profile = SavedProfile::default();
    profile.pet.ensure_valid();
    open_window(profile, true, false, options).unwrap();
}
