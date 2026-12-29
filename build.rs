//! Incrusta el ícono y el manifiesto de la aplicación en el ejecutable de Windows.

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=assets/app.manifest");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set_manifest_file("assets/app.manifest");
        res.set("ProductName", "CleanBoot");
        res.set(
            "FileDescription",
            "CleanBoot - Gestor reversible de inicio, tareas y servicios",
        );
        res.compile()
            .expect("No se pudieron compilar los recursos de Windows");
    }
}
