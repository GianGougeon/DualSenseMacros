fn main() {
    let config = slint_build::CompilerConfiguration::new().with_style("fluent-dark".into());
    slint_build::compile_with_config("ui/app.slint", config)
        .expect("error compilando la interfaz Slint");

    // Icono y datos del .exe (solo al compilar para Windows).
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico")
            .set("FileDescription", "DualSense Macros")
            .set("ProductName", "DualSense Macros");
        res.compile().expect("no se pudo agregar el icono al .exe");
    }
    println!("cargo:rerun-if-changed=assets/icon.ico");
}
