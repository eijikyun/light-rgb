//! Pruebas de la ventana sin hardware, disco ni red. Las imágenes quedan en `target/ui-preview`.

use super::lcd::{Mode, placed_image};
use super::rgb::{parse_hex, to_hex};
use super::*;
use crate::media::MonitorInfo;
use crate::protocol::{DeviceInfo, FitMode, ImageTransform, prepare_image_for_panel};
use crate::rgb::{RgbApplyParams, RgbDeviceInfo, RgbEffect};
use crate::vdd::VddStatus;
use eframe::egui::accesskit::Role;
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
        let backend = Backend::new(EventSink::new(tx, None), profile.clone(), false);
        let mut app = App::new(backend, rx, profile);
        app.enter_window(&cc.egui_ctx);
        app
    });
    let info = DeviceInfo {
        pm: 0,
        sub: 58,
        serial_hex: String::new(),
        width: 240,
        height: 320,
    };
    let color = |effect| RgbApplyParams { effect, ..Default::default() };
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
            device("aula:0c45:800a", "Teclado AULA S75 Pro", "80 teclas", "USB HID", &[]),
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
    let (mut h, tx) = open([1180.0, 1240.0], true);
    h.state_mut().lcd.set_mode(Mode::Pet);
    for (text, user) in [("¿Qué tal?", true), ("¡Miau! Muy bien, con ganas de jugar un rato contigo.", false)] {
        tx.send(UiEvent::Chat { text: text.into(), user }).unwrap();
    }
    shot(&mut h, "mascota");
    click(&mut h, "Desactivar la IA");
    assert!(h.state().backend.profile().pet.no_ai, "se guarda");
    assert!(h.query_by_label("Enviar").is_none(), "se esconde el chat");
    click(&mut h, "Activar Feliz");
    let on = |h: &Harness<'_, App>| h.state().backend.profile().pet.active_pet().actions.iter().find(|a| a.id == "happy").unwrap().enabled;
    assert!(!on(&h), "se apaga y se guarda");
    let game = |id: &str, name: &str| crate::config::PetAction {
        id: id.into(), name: name.into(), emotion: "gaming".into(), sprite_path: None, app_only: true, app_match: "arc raiders".into(), enabled: true,
    };
    h.state_mut().active_pet_mut().actions.extend([game("a", "Escaneo"), game("b", "Sigilo")]);
    h.run_steps(3);
    assert!(h.query_by_label("Sigilo").is_none(), "plegado");
    click(&mut h, "Arc Raiders (2 de 2)");
    h.run_steps(20);
    click(&mut h, "Activar Sigilo");
    assert!(h.query_by_label("Arc Raiders (1 de 2)").is_some());
    click(&mut h, "Luces de la mascota");
    h.run_steps(3);
    click(&mut h, "Memoria RAM");
    let pet = h.state().backend.profile().pet;
    assert!(pet.rgb_control && pet.rgb_excluded == ["fury:smbus"]);
    shot(&mut h, "mascota-sin-ia");
    click(&mut h, "Desactivar la IA");
    assert!(!h.state().backend.profile().pet.no_ai && h.query_by_label("Enviar").is_some());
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
    click(&mut h, "Giro doble");
    assert!(h.query_by_label("Girar al revés").is_some());
    shot(&mut h, "rgb-giro");
    click(&mut h, "Fuego");
    shot(&mut h, "rgb-fuego");
    click(&mut h, "Global");
    assert_eq!(h.state().rgb.target, "all");
    shot(&mut h, "rgb-global");
    click(&mut h, "Modo pantalla");
    assert!(h.state().rgb.edit.effect == crate::rgb::RgbEffect::Screen);
    let first = h.state().rgb.devices[0].clone();
    h.get_by_role_and_label(Role::Switch, &first.name).click();
    h.run_steps(3);
    assert!(h.state().rgb.out.contains(&first.id));
    click(&mut h, "Sirenas");
    assert!(!h.state().backend.profile().rgb_detect.sirens);
    shot(&mut h, "rgb-pantalla");
    click(&mut h, "Modo pantalla");
    assert!(h.state().rgb.edit.effect != crate::rgb::RgbEffect::Screen);
}

#[test]
fn captura_sugerir() {
    let _gpu = gpu();
    let (mut h, tx) = open([1180.0, 740.0], true);
    click(&mut h, "Sugerir un componente");
    let device = |name: &str, ids: &str| crate::hid::UsbDevice { name: name.into(), ids: ids.into(), parts: vec!["interfaz 1, uso ff13:0001".into()] };
    tx.send(UiEvent::Usb(vec![device("Ratón de prueba", "1111:2222"), device("Teclado de prueba", "3333:4444")])).unwrap();
    h.run_steps(3);
    click(&mut h, "Teclado de prueba  ·  3333:4444");
    assert_eq!(h.state().suggestion.as_ref().unwrap().chosen, Some(1));
    shot(&mut h, "sugerir");
    click(&mut h, "Cancelar");
    assert!(h.state().suggestion.is_none());
}

/// Espera a que acabe el acercamiento.
fn settle(h: &mut Harness<'static, App>) {
    for _ in 0..30 {
        h.step();
    }
}

#[test]
fn captura_pantalla_del_teclado() {
    use crate::rgb::keyboard::{Strips, pretend};
    let _gpu = gpu();
    let (mut h, _tx) = open([1180.0, 1100.0], true);
    h.state_mut().open_view(View::Rgb);
    h.state_mut().rgb.select("msi:0db0:0076");
    h.run_steps(2);
    assert!(h.query_by_label("Pantalla en el teclado").is_none());
    h.state_mut().rgb.select("aula:0c45:800a");
    h.state_mut().rgb.picture.file = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/hw/hw-fan-120-argb.png").into();
    h.run_steps(3);
    std::thread::sleep(std::time::Duration::from_millis(500));
    click(&mut h, "Cambiante");
    assert_eq!(h.state().rgb.strips, Some(Strips::Cycle));
    click(&mut h, "Rojo");
    assert_eq!((h.state().rgb.strips, h.state().rgb.strip_color), (Some(Strips::Fixed), Some(6)));
    assert!(h.query_by_label_contains("Buscando el color").is_some());
    shot(&mut h, "rgb-teclado-tiras");
    click(&mut h, "Pantalla en el teclado");
    settle(&mut h);
    assert!(h.state().rgb.closeup && h.query_by_label("Color principal").is_none());
    assert!(h.query_by_label("Movimiento del GIF").is_none(), "solo sale con un GIF");
    h.state_mut().rgb.picture.file = concat!(env!("CARGO_MANIFEST_DIR"), "/ui/assets/sprites/gato/ojo/reposo.gif").into();
    h.run_steps(3);
    std::thread::sleep(std::time::Duration::from_millis(500));
    click(&mut h, "Encajar");
    click(&mut h, "Medio");
    assert!(h.query_by_label_contains("unos 2 minutos").is_some());
    shot(&mut h, "rgb-teclado-pantalla");
    click(&mut h, "Enviar a la pantalla");
    assert_eq!(h.state().rgb.picture.sent, Some(0.0));
    assert!(h.query_by_label("Enviando… 0 %").is_some());
    click(&mut h, "Volver al teclado");
    assert!(!h.state().rgb.closeup);
    // Otro modelo: sin tiras, con más teclas y con su pantalla en otro sitio.
    pretend("aula:0c45:800a:l99");
    h.state_mut().rgb.picture.file.clear();
    settle(&mut h);
    assert!(h.query_by_label("Tiras de los costados").is_none());
    shot(&mut h, "rgb-teclado-l99");
    click(&mut h, "Pantalla del teclado");
    assert!(h.query_by_label("Enviar a la pantalla").is_none());
}

#[test]
fn capturas_efecto_personalizado() {
    let _gpu = gpu();
    let (mut h, _tx) = open([1180.0, 1860.0], true);
    h.state_mut().open_view(View::Rgb);
    h.state_mut().rgb.select("msi:0db0:0076");
    h.run_steps(3);
    click(&mut h, "Crear efecto");
    click(&mut h, "Guardar efecto");
    assert_eq!(h.state().feedback.0, "Escribe un nombre para el efecto.");
    click(&mut h, "Con paleta");
    click(&mut h, "Añadir color");
    h.state_mut().rgb.name_custom("Neón");
    click(&mut h, "Guardar efecto");
    let saved = h.state().backend.profile().rgb_effects;
    assert_eq!((saved.len(), saved[0].name.as_str(), saved[0].colors.len()), (1, "Neón", 3));
    shot(&mut h, "rgb-personalizado");
    click(&mut h, "Eliminar efecto");
    assert!(h.state().backend.profile().rgb_effects.is_empty());
}

/// Arrastra el ratón entre dos puntos.
fn drag(h: &mut Harness<'_, App>, from: egui::Pos2, to: egui::Pos2) {
    h.hover_at(from);
    h.run_steps(1);
    h.drag_at(from);
    h.run_steps(2);
    h.hover_at(to);
    h.run_steps(2);
    h.drop_at(to);
    h.run_steps(2);
}

#[test]
fn capturas_lienzo() {
    let _gpu = gpu();
    let (mut h, _tx) = open([1180.0, 1860.0], true);
    h.state_mut().open_view(View::Rgb);
    click(&mut h, "Global");
    click(&mut h, "Crear efecto");
    h.run_steps(3);
    let painted = |h: &Harness<'_, App>| h.state().rgb.edit.custom.clone().unwrap().paint.unwrap();
    let lit = |rows: &[Vec<[u8; 3]>]| rows.iter().flatten().filter(|c| **c != [0; 3]).count();
    assert_eq!(lit(&painted(&h).ram), 0);
    let area = h.get_by_label("Lienzo de LEDs").rect();
    // Un trazo rápido de lado a lado pinta el módulo entero, sin huecos.
    let ram = |y: f32| (egui::pos2(area.left() + 5.0, y), egui::pos2(area.right() - 5.0, y));
    let first = (0..area.height() as usize / 6).map(|i| area.top() + 6.0 * i as f32).find(|y| {
        let (a, b) = ram(*y);
        drag(&mut h, a, b);
        lit(&painted(&h).ram) > 0
    });
    assert_eq!(lit(&painted(&h).ram[..1]), 12, "sin huecos");
    let row = h.state().rgb.edit.color();
    assert!(painted(&h).ram[0].iter().all(|c| *c == row));
    assert_eq!(lit(&painted(&h).ram[1..]), 0, "el otro módulo no se toca");
    click(&mut h, "Borrar");
    let (a, b) = ram(first.unwrap());
    drag(&mut h, a, b);
    assert_eq!(lit(&painted(&h).ram), 0, "el borrador limpia");
    click(&mut h, "Pintar todo");
    assert_eq!(lit(&painted(&h).ram), 24);
    click(&mut h, "Limpiar todo");
    click(&mut h, "Degradado");
    // De arriba abajo por el centro y luego de lado a lado: alcanza todos los ventiladores.
    for y in [0.3, 0.4, 0.45, 0.5, 0.55, 0.6, 0.7, 0.9].map(|k| area.top() + area.height() * k) {
        let (a, b) = ram(y);
        drag(&mut h, a, b);
    }
    let leds = h.state().rgb.edit.leds as usize;
    assert!(painted(&h).fans.iter().any(|f| f.len() == leds && f[0] != f[leds / 2]), "degradado");
    let (a, b) = ram(first.unwrap() + 8.0);
    drag(&mut h, a, b);
    click(&mut h, "Girar");
    h.state_mut().rgb.name_custom("Mi dibujo");
    click(&mut h, "Guardar efecto");
    assert_eq!(h.state().backend.profile().rgb_effects[0].paint, Some(painted(&h)), "se guarda el dibujo");
    shot(&mut h, "rgb-lienzo");
    h.set_size(egui::vec2(1180.0, 740.0));
    shot(&mut h, "rgb-lienzo-normal");
}

#[test]
fn cambiar_de_aparato_no_cierra_el_dibujo() {
    let _gpu = gpu();
    let (mut h, tx) = open([1180.0, 1900.0], true);
    h.state_mut().open_view(View::Rgb);
    h.state_mut().rgb.fans = [2, 3];
    h.state_mut().rgb.select("fury:smbus");
    h.run_steps(3);
    click(&mut h, "Crear efecto");
    click(&mut h, "Pintar todo");
    let drawing = |h: &Harness<'_, App>| h.state().rgb.edit.custom.clone().and_then(|c| c.paint).expect("sigue el editor");
    let on = |h: &Harness<'_, App>| h.state().rgb.included();
    assert_eq!(on(&h), ["fury:smbus"]);
    h.state_mut().rgb.select("aula:0c45:800a");
    h.run_steps(2);
    h.state_mut().rgb.select("msi:0db0:0076");
    h.run_steps(2);
    assert_eq!(on(&h).len(), 3, "se suman");
    let paint = drawing(&h);
    assert_eq!((paint.fans.len(), paint.keys.len()), (5, 80));
    assert!(paint.ram.iter().flatten().all(|c| *c != [0; 3]), "lo pintado sigue");
    // Actualizar los aparatos tampoco lo cierra.
    tx.send(UiEvent::RgbStates(HashMap::new())).unwrap();
    h.run_steps(2);
    drawing(&h);
    click(&mut h, "Degradado");
    let area = h.get_by_label("Lienzo de LEDs").rect();
    for y in (1..20).map(|k| area.top() + area.height() * k as f32 / 20.0) {
        drag(&mut h, egui::pos2(area.left() + 4.0, y), egui::pos2(area.right() - 4.0, y));
    }
    let paint = drawing(&h);
    assert!(paint.fans.iter().all(|f| f[0] != [0; 3]) && paint.keys[0] != paint.keys[79], "alcanza todo");
    h.set_size(egui::vec2(1180.0, 800.0));
    shot(&mut h, "lienzo-caja");
    h.state_mut().rgb.view = (1.0, egui::Vec2::ZERO);
    h.state_mut().rgb.set_zoom(1.8);
    shot(&mut h, "lienzo-cerca");
    h.state_mut().rgb.toggle("fury:smbus");
    assert_eq!(on(&h).len(), 2);
}

#[test]
fn capturas_teclado() {
    let _gpu = gpu();
    let (mut h, _tx) = open([1180.0, 740.0], true);
    h.state_mut().open_view(View::Rgb);
    h.state_mut().rgb.select("aula:0c45:800a");
    h.run_steps(2);
    click(&mut h, "Arcoíris");
    shot(&mut h, "rgb-teclado");
    h.state_mut().rgb.select("msi:0db0:0076");
    h.set_size(egui::vec2(1180.0, 1500.0));
    h.run_steps(3);
    click(&mut h, "Ajustar el blanco");
    shot(&mut h, "rgb-blanco");
    click(&mut h, "Listo, guardar el blanco");
    assert_eq!(h.state().backend.profile().rgb_white["msi:0db0:0076"], crate::rgb::default_white("msi:0db0:0076"));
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

/// Lo que recibe la copia del programa que sustituye a la que tuvo la ventana abierta.
#[test]
fn la_sesion_pasa_entera_a_la_siguiente_copia() {
    let (mut a, _tx) = open([1180.0, 740.0], true);
    let app = a.state_mut();
    app.push_log("una caída".into(), true);
    app.pet_ui.push_chat("hola".into(), true);
    app.backend.pet.push_history("hola", "miau");
    app.lcd.file = "C:/a.gif".into();
    app.lcd.set_mode(Mode::Gif);
    app.placement = Some(Rect::from_min_size(egui::pos2(-900.0, 40.0), vec2(1000.0, 700.0)));
    let state = serde_json::to_string(&app.session()).unwrap();
    let (mut b, _tx) = open([1180.0, 740.0], true);
    b.state_mut().restore(serde_json::from_str(&state).unwrap());
    assert_eq!(serde_json::to_string(&b.state().session()).unwrap(), state);
    assert!(b.state().lcd.mode == Mode::Gif && b.state().log[0].error);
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

/// Memoria privada (MB) y procesador usado (ms) por este proceso.
#[cfg(windows)]
pub(crate) fn usage() -> (f32, u64) {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetProcessTimes(p: isize, a: *mut u64, b: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(p: isize, out: *mut [usize; 10], size: u32) -> i32;
    }
    let (mut a, mut b, mut k, mut u) = (0, 0, 0, 0);
    // El último campo de PROCESS_MEMORY_COUNTERS_EX es la memoria privada.
    let mut mem = [0usize; 10];
    unsafe {
        GetProcessTimes(GetCurrentProcess(), &mut a, &mut b, &mut k, &mut u);
        K32GetProcessMemoryInfo(GetCurrentProcess(), &mut mem, size_of_val(&mem) as u32);
    }
    (mem[9] as f32 / 1048576.0, (k + u) / 10_000)
}

/// Lo que cuesta preparar cada cuadro de la ventana, sin contar la tarjeta gráfica.
#[cfg(windows)]
#[test]
#[ignore = "mide, no comprueba"]
fn coste_de_la_ventana() {
    let _gpu = gpu();
    let time = |name: &str, h: &mut Harness<'_, App>| {
        h.run_steps(20);
        let t = Instant::now();
        (0..150).for_each(|_| h.step());
        eprintln!("{name}: {:.2} ms por cuadro, {:.0} MB", t.elapsed().as_secs_f64() * 1000.0 / 150.0, usage().0);
    };
    let (mut h, _tx) = open([1180.0, 740.0], true);
    h.state_mut().lcd.set_mode(Mode::Pet);
    time("mascota", &mut h);
    h.state_mut().view = View::Settings;
    time("ajustes", &mut h);
    h.state_mut().view = View::Rgb;
    for id in ["fury:smbus", "msi:0db0:0076", "aula:0c45:800a", crate::ui::rgb::ALL] {
        h.state_mut().rgb.select(id);
        for effect in [RgbEffect::Static, RgbEffect::Rainbow, RgbEffect::Screen] {
            h.state_mut().rgb.edit.effect = effect;
            time(&format!("rgb {id} {effect:?}"), &mut h);
        }
    }
}

/// Abre la ventana de verdad unos segundos: arranque en la bandeja, abrir, cerrar con la X y
/// volver a abrir. Se ejecuta aparte: `cargo test --lib ventana_real -- --ignored --nocapture`.
#[cfg(windows)]
#[test]
#[ignore = "abre una ventana en el escritorio"]
fn ventana_real() {
    use winit::platform::windows::EventLoopBuilderExtWindows;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn IsWindowVisible(hwnd: isize) -> i32;
        fn PostMessageW(hwnd: isize, msg: u32, w: usize, l: isize) -> i32;
    }
    let event_loop = EventLoop::with_user_event().with_any_thread(true).build().unwrap();
    let events = EventSink::new(channel().0, Some(event_loop.create_proxy()));
    std::thread::spawn(move || {
        let wait = |ms| std::thread::sleep(Duration::from_millis(ms));
        let window = tray::window;
        let mut ok = true;
        let mut check = |name: &str, pass: bool| {
            let (mb, _) = usage();
            eprintln!("{} {name} ({mb:.0} MB)", if pass { "bien " } else { "FALLO" });
            ok &= pass;
        };
        wait(2000);
        check("arranca sin ventana", window() == 0);
        let before = usage().1;
        wait(3000);
        let spent = usage().1 - before;
        check(&format!("en la bandeja casi no gasta: {spent} ms de CPU en 3 s"), spent < 50);
        for _ in 0..3 {
            tray::request_open(&events);
            let t = Instant::now();
            while t.elapsed() < Duration::from_secs(5) && unsafe { IsWindowVisible(window()) } == 0 {
                wait(10);
            }
            eprintln!("      tarda {} ms", t.elapsed().as_millis());
            wait(1500);
            let hwnd = window();
            check("se abre", hwnd != 0 && unsafe { IsWindowVisible(hwnd) } != 0);
            eprintln!("      tapada: {}", system::covered(hwnd));
            unsafe { PostMessageW(hwnd, 0x0010, 0, 0) }; // WM_CLOSE
            wait(1500);
            check("la X la cierra y queda en la bandeja", window() == 0);
        }
        std::process::exit(if ok { 0 } else { 1 });
    });
    let mut profile = SavedProfile::default();
    profile.pet.ensure_valid();
    run_app(profile, Session::default(), true, false, event_loop).unwrap();
}
