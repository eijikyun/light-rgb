#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if let Err(err) = light_rgb::run() {
        eprintln!("Error ejecutando Light RGB: {err}");
        std::process::exit(1);
    }
}
