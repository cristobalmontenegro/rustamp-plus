//! Integración con el escritorio de Linux: entrada `.desktop` + iconos.
//!
//! Un ejecutable ELF no lleva icono propio (a diferencia de un `.exe`): el
//! panel/dock de GNOME o KDE busca un archivo `.desktop` cuyo
//! `StartupWMClass` coincida con la ventana. Sin él muestra una rueda
//! dentada. Esto instala para el usuario actual (sin root):
//!   ~/.local/share/applications/rustamp.desktop
//!   ~/.local/share/icons/hicolor/<n>x<n>/apps/rustamp.png

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

const ICON_PNG: &[u8] = include_bytes!("../assets/app-icon.png");
const SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

fn data_home() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| dirs::home_dir().map(|h| h.join(".local/share")))
}

/// Ruta del `.desktop` del usuario.
pub fn desktop_file() -> Option<PathBuf> {
    data_home().map(|d| d.join("applications/rustamp.desktop"))
}

/// Contenido del `.desktop` para lanzar `exe`.
pub fn desktop_entry(exe: &Path) -> String {
    let exe = exe.display().to_string();
    let quoted = if exe.contains(' ') { format!("\"{exe}\"") } else { exe };
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=RustAMP+\n\
         GenericName=Music Player\n\
         Comment=Nostalgic music player with library tools\n\
         Exec={quoted} %F\n\
         Icon=rustamp\n\
         Terminal=false\n\
         Categories=Audio;AudioVideo;Player;\n\
         MimeType=audio/mpeg;audio/flac;audio/ogg;audio/x-wav;audio/mp4;audio/aac;\n\
         StartupWMClass=rustamp\n\
         Keywords=music;player;mp3;audio;playlist;\n"
    )
}

/// Instala `.desktop` e iconos para el usuario. `force` reescribe aunque ya existan.
pub fn install(force: bool) -> Result<PathBuf> {
    let data = data_home().context("no se encontró la carpeta personal")?;
    let desktop = data.join("applications/rustamp.desktop");
    let exe = std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .unwrap_or(std::env::current_exe().context("no se pudo saber la ruta del ejecutable")?);
    if desktop.exists() && !force {
        // Ya hay acceso directo: solo se rehace si apunta a un ejecutable que
        // ya no existe (se movió o se borró la versión anterior).
        let old = std::fs::read_to_string(&desktop).unwrap_or_default();
        let target = old
            .lines()
            .find_map(|l| l.strip_prefix("Exec="))
            .map(|e| e.trim_end_matches(" %F").trim_matches('"').to_string());
        if target.is_some_and(|t| Path::new(&t).exists()) {
            return Ok(desktop);
        }
    }
    let icon = image::load_from_memory(ICON_PNG).context("icono inválido")?;
    for size in SIZES {
        let dir = data.join(format!("icons/hicolor/{size}x{size}/apps"));
        std::fs::create_dir_all(&dir)?;
        icon.resize_exact(size, size, image::imageops::FilterType::Lanczos3)
            .save(dir.join("rustamp.png"))
            .with_context(|| format!("no se pudo guardar el icono {size}px"))?;
    }
    let big = data.join("icons/hicolor/512x512/apps");
    std::fs::create_dir_all(&big)?;
    std::fs::write(big.join("rustamp.png"), ICON_PNG)?;
    std::fs::create_dir_all(desktop.parent().unwrap())?;
    std::fs::write(&desktop, desktop_entry(&exe))?;
    // Refrescar cachés si las herramientas están (no es obligatorio).
    let _ = std::process::Command::new("update-desktop-database")
        .arg(data.join("applications"))
        .output();
    let _ = std::process::Command::new("gtk-update-icon-cache")
        .args(["-f", "-t"])
        .arg(data.join("icons/hicolor"))
        .output();
    set_file_icon(&exe, &data.join("icons/hicolor/256x256/apps/rustamp.png"));
    Ok(desktop)
}

/// Icono propio para el archivo del programa en el gestor de archivos
/// (Nautilus/Nemo/Caja lo leen de los metadatos de GIO). Un ejecutable de
/// Linux no puede llevar el icono dentro, así que sin esto se ve una rueda.
fn set_file_icon(exe: &Path, icon: &Path) {
    let uri = format!("file://{}", icon.display());
    let _ = std::process::Command::new("gio")
        .args(["set", "-t", "string"])
        .arg(exe)
        .arg("metadata::custom-icon")
        .arg(uri)
        .output();
}

/// Quita lo que instaló `install`.
pub fn uninstall() -> Result<()> {
    let data = data_home().context("no se encontró la carpeta personal")?;
    let _ = std::fs::remove_file(data.join("applications/rustamp.desktop"));
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new("gio")
            .args(["set", "-t", "unset"])
            .arg(exe)
            .arg("metadata::custom-icon")
            .output();
    }
    for size in SIZES.iter().copied().chain([512]) {
        let _ = std::fs::remove_file(data.join(format!("icons/hicolor/{size}x{size}/apps/rustamp.png")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_has_icon_and_wm_class() {
        let e = desktop_entry(Path::new("/opt/My Apps/rustamp"));
        assert!(e.contains("Exec=\"/opt/My Apps/rustamp\" %F"));
        assert!(e.contains("Icon=rustamp"));
        assert!(e.contains("StartupWMClass=rustamp"));
    }
}
