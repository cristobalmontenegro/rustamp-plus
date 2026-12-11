//! Utilidades compartidas: recorrido de archivos, nombres seguros y movimiento
//! de archivos entre directorios.

use anyhow::{Context, Result};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

/// Devuelve los `.mp3` de `root`. Si `recursive` es `true`, baja por todo el
/// árbol; si no, solo mira el primer nivel.
pub fn collect_mp3s(root: &Path, recursive: bool) -> Vec<PathBuf> {
    let mut files = Vec::new();

    if recursive {
        for entry in WalkDir::new(root)
            .min_depth(1)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            if entry.file_type().is_file() && is_mp3(entry.path()) {
                files.push(entry.into_path());
            }
        }
    } else if let Ok(entries) = fs::read_dir(root) {
        for entry in entries.filter_map(|e| e.ok()) {
            let path = entry.path();
            if path.is_file() && is_mp3(&path) {
                files.push(path);
            }
        }
    }

    files.sort();
    files
}

pub fn is_mp3(path: &Path) -> bool {
    path.extension()
        .and_then(OsStr::to_str)
        .is_some_and(|ext| ext.eq_ignore_ascii_case("mp3"))
}

/// Limpia un nombre para que sea válido en Linux, macOS y Windows.
///
/// - Reemplaza los caracteres prohibidos por `_`.
/// - Recorta puntos/espacios finales (Windows no los admite).
/// - Evita nombres reservados de Windows (`CON`, `NUL`, `COM1`...).
/// - Limita la longitud para no superar los 255 bytes de la mayoría de FS.
pub fn sanitize_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());

    for ch in input.chars() {
        let mapped = match ch {
            '/' | '\\' | '?' | '%' | '*' | ':' | '|' | '"' | '<' | '>' => '_',
            c if c.is_control() => '_',
            c => c,
        };
        out.push(mapped);
    }

    let trimmed = out
        .trim()
        .trim_end_matches(|c| c == '.' || c == ' ')
        .to_string();

    let mut result = if trimmed.is_empty() {
        "Sin nombre".to_string()
    } else {
        trimmed
    };

    if is_windows_reserved(&result) {
        result.push('_');
    }

    // Límite por caracteres para que sea legible y límite por bytes para no
    // superar los 255 bytes típicos de un nombre de archivo (por ejemplo, con
    // emoji o caracteres de 4 bytes).
    let result = truncate(&result, 180);
    truncate_bytes(&result, 200)
}

fn is_windows_reserved(name: &str) -> bool {
    let base = name
        .split('.')
        .next()
        .unwrap_or(name)
        .trim()
        .to_ascii_uppercase();

    matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (base.len() == 4
            && (base.starts_with("COM") || base.starts_with("LPT"))
            && base.as_bytes()[3].is_ascii_digit()
            && base.as_bytes()[3] != b'0')
}

/// Recorta un texto por número de caracteres (no bytes), sin romper UTF-8.
pub fn truncate(value: &str, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        return value.to_string();
    }
    value.chars().take(max_chars).collect::<String>()
}

/// Recorta un texto por número de bytes sin partir un carácter UTF-8.
pub fn truncate_bytes(value: &str, max_bytes: usize) -> String {
    if value.len() <= max_bytes {
        return value.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !value.is_char_boundary(end) {
        end -= 1;
    }
    value[..end].to_string()
}

/// Pone en mayúscula la primera letra de cada palabra, sin tocar el resto.
pub fn title_case(value: &str) -> String {
    value
        .split_whitespace()
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => {
                    let mut out = first.to_uppercase().collect::<String>();
                    out.push_str(chars.as_str());
                    out
                }
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Devuelve una ruta libre dentro de `dir` para `file_name`, añadiendo `_2`,
/// `_3`, etc. si ya existe. Nunca sobrescribe.
pub fn unique_destination(dir: &Path, file_name: &str) -> PathBuf {
    let candidate = dir.join(file_name);
    if !candidate.exists() {
        return candidate;
    }

    let path = Path::new(file_name);
    let stem = path
        .file_stem()
        .and_then(OsStr::to_str)
        .unwrap_or("archivo");
    let extension = path.extension().and_then(OsStr::to_str).unwrap_or("");

    let mut counter = 2_u32;
    loop {
        let name = if extension.is_empty() {
            format!("{stem}_{counter}")
        } else {
            format!("{stem}_{counter}.{extension}")
        };
        let candidate = dir.join(name);
        if !candidate.exists() {
            return candidate;
        }
        counter += 1;
    }
}

/// Mueve `src` a `dir` sin sobrescribir. Si `rename` falla (por ejemplo, entre
/// sistemas de archivos distintos) intenta copiar y borrar.
pub fn move_to_dir(src: &Path, dir: &Path) -> Result<PathBuf> {
    fs::create_dir_all(dir)
        .with_context(|| format!("no se pudo crear el directorio {}", dir.display()))?;

    let file_name = src
        .file_name()
        .and_then(OsStr::to_str)
        .context("el archivo de origen no tiene nombre válido")?;
    let destination = unique_destination(dir, file_name);

    if let Err(rename_error) = fs::rename(src, &destination) {
        fs::copy(src, &destination).with_context(|| {
            format!(
                "no se pudo mover {} a {}: {rename_error}",
                src.display(),
                destination.display()
            )
        })?;
        fs::remove_file(src)
            .with_context(|| format!("no se pudo borrar el origen {}", src.display()))?;
    }

    Ok(destination)
}

/// Pregunta sí/no. Con `--yes` no pregunta. Sin TTY falla para evitar
/// operaciones destructivas accidentales en scripts/CI.
pub fn confirm(yes: bool, prompt: &str) -> Result<bool> {
    if yes {
        return Ok(true);
    }
    if !console::user_attended() {
        anyhow::bail!("se necesita una terminal interactiva; usa --yes para confirmar");
    }
    Ok(dialoguer::Confirm::new()
        .with_prompt(prompt)
        .default(true)
        .interact()?)
}

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.2} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_forbidden_characters() {
        assert_eq!(sanitize_component("AC/DC: Live?"), "AC_DC_ Live_");
    }

    #[test]
    fn avoids_windows_reserved_names() {
        assert_eq!(sanitize_component("CON"), "CON_");
        assert_eq!(sanitize_component("com1"), "com1_");
        assert_eq!(sanitize_component("COM0"), "COM0");
    }

    #[test]
    fn trims_trailing_dots_and_spaces() {
        assert_eq!(sanitize_component("Album... "), "Album");
    }

    #[test]
    fn title_cases_each_word() {
        assert_eq!(title_case("rock alternativo"), "Rock Alternativo");
    }

    #[test]
    fn formats_bytes() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1024 * 1024), "1.00 MB");
    }

    #[test]
    fn truncates_by_bytes_without_breaking_utf8() {
        let value = "🎵".repeat(100);
        let truncated = truncate_bytes(&value, 10);
        assert!(truncated.len() <= 10);
        assert!(truncated.chars().all(|ch| ch == '🎵'));
    }

    #[test]
    fn keeps_emoji_filenames_below_the_byte_limit() {
        let value = "🎵".repeat(200);
        assert!(sanitize_component(&value).len() <= 200);
    }
}
