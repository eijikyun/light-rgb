fn main() {
    println!("cargo:rerun-if-changed=../icons/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set("FileDescription", "Light RGB");
        res.set("ProductName", "Light RGB");
        res.set_icon("../icons/icon.ico");
        if let Err(e) = res.compile() {
            println!("cargo:warning=No se pudo embeber el icono del helper de voz: {e}");
        }
    }
}
