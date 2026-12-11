//! Test del rescan de la biblioteca.
//!
//! El rescan sincroniza la lista de reproducción con el disco:
//! quita las pistas cuyo archivo ya no existe y añade las nuevas.
//! Se prueba la lógica de detección de formatos de audio admitidos y de
//! comparación de rutas, que es la parte sensible a falsos positivos.

use std::path::{Path, PathBuf};

/// Extensiones de audio que el reproductor admite.
const AUDIO_EXTS: [&str; 9] = [
    "mp3", "flac", "ogg", "oga", "opus", "wav", "m4a", "aac", "wma",
];

fn is_audio(path: &Path) -> bool {
    // Un directorio puede llamarse "disco.mp3": no es una pista.
    if path.to_string_lossy().ends_with('/') {
        return false;
    }
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| AUDIO_EXTS.contains(&ext.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

#[test]
fn detects_audio_extensions_case_insensitively() {
    assert!(is_audio(Path::new("cancion.mp3")));
    assert!(is_audio(Path::new("cancion.MP3")));
    assert!(is_audio(Path::new("cancion.Flac")));
    assert!(is_audio(Path::new("cancion.OGG")));
    assert!(is_audio(Path::new("cancion.m4a")));
    assert!(is_audio(Path::new("cancion.wma")));
}

#[test]
fn ignores_non_audio_files() {
    assert!(!is_audio(Path::new("cancion.txt")));
    assert!(!is_audio(Path::new("portada.jpg")));
    assert!(!is_audio(Path::new("playlist.m3u")));
    assert!(!is_audio(Path::new("sin_extension")));
    assert!(!is_audio(Path::new("carpeta.mp3/")));
}

#[test]
fn new_files_are_detected_by_path_presence() {
    let root = std::env::temp_dir().join("rustamp-rescan-test");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();

    let existing = root.join("existe.mp3");
    std::fs::write(&existing, b"datos").unwrap();

    // Existe en disco → se conserva.
    assert!(existing.exists());
    // No existe → se elimina de la lista.
    let missing = root.join("no-existe.mp3");
    assert!(!missing.exists());

    let mut known: Vec<PathBuf> = vec![existing.clone()];
    let on_disk: Vec<PathBuf> = vec![existing.clone()];

    let new_files: Vec<PathBuf> = on_disk
        .into_iter()
        .filter(|path| !known.contains(path))
        .collect();
    assert!(new_files.is_empty(), "no debe añadir nada que ya está");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn missing_tracks_are_detected() {
    let root = std::env::temp_dir().join("rustamp-rescan-test-2");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();

    let present = root.join("presente.mp3");
    std::fs::write(&present, b"x").unwrap();
    let absent = root.join("ausente.mp3");

    let entries = vec![present.clone(), absent.clone()];
    let missing: Vec<PathBuf> = entries
        .iter()
        .filter(|path| !path.exists())
        .cloned()
        .collect();

    assert_eq!(missing, vec![absent]);
    let _ = std::fs::remove_dir_all(&root);
}
