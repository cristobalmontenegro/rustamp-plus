//! Abrir el administrador de archivos con un archivo seleccionado, y abrir
//! enlaces en el navegador. No bloquea: lanza el programa y vuelve.

use std::path::Path;
use std::process::{Command, Stdio};

fn spawn(cmd: &mut Command) -> std::io::Result<()> {
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(|_| ())
}

/// Muestra `path` seleccionado en el administrador de archivos del sistema.
pub fn show_in_folder(path: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let mut arg = std::ffi::OsString::from("/select,\"");
        arg.push(path.as_os_str());
        arg.push("\"");
        return spawn(Command::new("explorer").raw_arg(arg));
    }
    #[cfg(target_os = "macos")]
    {
        return spawn(Command::new("open").arg("-R").arg(path));
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        // Estándar freedesktop (Nautilus, Dolphin, Nemo, Thunar…): abre la
        // carpeta con el archivo seleccionado.
        let uri = file_uri(path);
        let ok = Command::new("gdbus")
            .args([
                "call",
                "--session",
                "--dest",
                "org.freedesktop.FileManager1",
                "--object-path",
                "/org/freedesktop/FileManager1",
                "--method",
                "org.freedesktop.FileManager1.ShowItems",
                &format!("['{}']", uri.replace('\'', "%27")),
                "",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            return Ok(());
        }
        // Sin ese servicio: abrir al menos la carpeta.
        let dir = path.parent().unwrap_or(path);
        spawn(Command::new("xdg-open").arg(dir))
    }
}

/// Abre un enlace http(s) en el navegador predeterminado.
pub fn open_url(url: &str) -> std::io::Result<()> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a web link"));
    }
    #[cfg(target_os = "windows")]
    {
        return spawn(Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]));
    }
    #[cfg(target_os = "macos")]
    {
        return spawn(Command::new("open").arg(url));
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        spawn(Command::new("xdg-open").arg(url))
    }
}

/// `file://` con los caracteres especiales escapados (espacios, acentos…).
#[cfg_attr(any(target_os = "windows", target_os = "macos"), allow(dead_code))]
pub fn file_uri(path: &Path) -> String {
    let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut out = String::from("file://");
    for b in abs.to_string_lossy().as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => out.push(*b as char),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn uri_escapes_spaces_and_accents() {
        let u = super::file_uri(std::path::Path::new("/no/existe/Canción 1.mp3"));
        assert_eq!(u, "file:///no/existe/Canci%C3%B3n%201.mp3");
    }
}

/// Abre un archivo con la aplicación predeterminada (aquí, un .txt).
pub fn open_file(path: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        return spawn(Command::new("notepad").arg(path));
    }
    #[cfg(target_os = "macos")]
    {
        return spawn(Command::new("open").arg("-t").arg(path));
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        spawn(Command::new("xdg-open").arg(path))
    }
}
