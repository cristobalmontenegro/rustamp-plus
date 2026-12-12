use std::path::{Path, PathBuf};

const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "flac", "ogg", "oga", "opus", "wav", "wave", "m4a", "aac", "wma", "aiff", "aif", "mpc",
    "ape", "wv", "mka",
];

pub fn is_audio_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| AUDIO_EXTENSIONS.iter().any(|ext| ext.eq_ignore_ascii_case(e)))
        .unwrap_or(false)
}

/// Recursively collect audio files under `dir`, sorted by path. Las hojas
/// .cue se incluyen y el audio que cubren se omite (no aparece dos veces).
pub fn scan_audio_dir(dir: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    collect_audio(dir, &mut paths);
    let sheets: Vec<PathBuf> = paths.iter().filter(|p| crate::cue::is_cue(p)).cloned().collect();
    if !sheets.is_empty() {
        let covered = crate::cue::covered_files(&sheets);
        let used: Vec<PathBuf> = sheets
            .iter()
            .filter(|s| crate::cue::parse(s).is_ok_and(|t| !t.is_empty()))
            .cloned()
            .collect();
        paths.retain(|p| if crate::cue::is_cue(p) { used.contains(p) } else { !covered.contains(p) });
    }
    paths.sort();
    paths
}

fn collect_audio(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_audio(&path, out);
        } else if is_audio_file(&path) || crate::cue::is_cue(&path) {
            out.push(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_common_extensions() {
        assert!(is_audio_file(Path::new("song.mp3")));
        assert!(is_audio_file(Path::new("song.FLAC")));
        assert!(!is_audio_file(Path::new("readme.txt")));
    }
}
