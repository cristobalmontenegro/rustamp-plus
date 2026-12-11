//! Embed the Windows application icon into the rustamp.exe PE resource.

fn main() {
    // Rebuild when the icon changes.
    println!("cargo:rerun-if-changed=assets/app-icon.ico");

    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "windows" {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/app-icon.ico");
        // Datos que muestra Windows en Propiedades → Detalles.
        res.set("ProductName", "RustAMP+");
        res.set("FileDescription", "RustAMP+ music player");
        res.set("CompanyName", "RustAMP+");
        res.set("LegalCopyright", "MIT OR Apache-2.0");
        if let Err(err) = res.compile() {
            // Don't fail non-MSVC/cross builds hard — window/tray icons still work.
            println!("cargo:warning=failed to embed Windows app icon: {err}");
        }
    }
}
