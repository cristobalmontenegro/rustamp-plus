//! Hojas CUE: un archivo de audio grande ("imagen" de un disco) dividido en
//! pistas virtuales.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Una pista virtual dentro de una imagen. Los tiempos van en "frames" de
/// CD (1/75 s), como en la hoja, para cortar exacto en cualquier frecuencia.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CueTrack {
    /// Archivo de audio.
    pub file: PathBuf,
    /// Hoja .cue de la que sale.
    pub sheet: PathBuf,
    pub number: u32,
    /// Inicio (INDEX 01) en 1/75 s.
    pub start: u64,
    /// Fin (INDEX 01 de la siguiente en el mismo archivo); `None` = hasta el final.
    pub end: Option<u64>,
    pub title: Option<String>,
    pub performer: Option<String>,
    pub album: Option<String>,
    pub album_performer: Option<String>,
    pub date: Option<String>,
    pub genre: Option<String>,
}

impl CueTrack {
    pub fn start_ms(&self) -> u64 {
        self.start * 1000 / 75
    }

    pub fn end_ms(&self) -> Option<u64> {
        self.end.map(|e| e * 1000 / 75)
    }

    /// Frame de audio (a `rate` Hz) donde empieza / termina.
    pub fn start_frame(&self, rate: u32) -> u64 {
        self.start * rate as u64 / 75
    }

    pub fn end_frame(&self, rate: u32) -> Option<u64> {
        self.end.map(|e| e * rate as u64 / 75)
    }

    pub fn duration_ms(&self) -> Option<u64> {
        self.end_ms().map(|e| e.saturating_sub(self.start_ms()))
    }

    pub fn artist(&self) -> Option<&str> {
        self.performer.as_deref().or(self.album_performer.as_deref())
    }

    /// "Artista - Título" para la playlist.
    pub fn display(&self) -> String {
        let title = self.title.clone().unwrap_or_else(|| format!("Track {:02}", self.number));
        match self.artist() {
            Some(a) if !a.is_empty() => format!("{a} - {title}"),
            _ => title,
        }
    }
}

/// Texto de la hoja: UTF-8 (con o sin BOM) y si no, Windows-1252/Latin-1.
fn read_text(path: &Path) -> std::io::Result<String> {
    let bytes = std::fs::read(path)?;
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
    Ok(match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => bytes.iter().map(|&b| b as char).collect(),
    })
}

/// Valor de una línea: entre comillas o la palabra siguiente.
fn value(rest: &str) -> String {
    let rest = rest.trim();
    if let Some(r) = rest.strip_prefix('"') {
        match r.rfind('"') {
            Some(end) => r[..end].to_string(),
            None => r.to_string(),
        }
    } else {
        rest.to_string()
    }
}

/// Nombre del archivo en `FILE "x" WAVE` (sin el tipo final).
fn file_value(rest: &str) -> String {
    let rest = rest.trim();
    if rest.starts_with('"') {
        return value(rest);
    }
    match rest.rsplit_once(' ') {
        Some((name, _kind)) => name.trim().to_string(),
        None => rest.to_string(),
    }
}

/// "mm:ss:ff" → frames de 1/75 s.
fn parse_time(t: &str) -> Option<u64> {
    let mut it = t.trim().split(':');
    let m: u64 = it.next()?.parse().ok()?;
    let s: u64 = it.next()?.parse().ok()?;
    let f: u64 = it.next()?.parse().ok()?;
    Some((m * 60 + s) * 75 + f)
}

/// Busca el audio al que apunta la hoja. Muchas hojas dicen ".wav" aunque el
/// archivo real sea .flac/.ape/.wv: se prueba el mismo nombre con esas.
fn resolve_audio(dir: &Path, name: &str) -> Option<PathBuf> {
    let direct = dir.join(name.replace('\\', "/"));
    if direct.is_file() {
        return Some(direct);
    }
    let stem = Path::new(name).file_stem()?.to_string_lossy().to_string();
    for ext in ["flac", "ape", "wv", "wav", "mp3", "ogg", "opus", "m4a", "tta"] {
        let p = dir.join(format!("{stem}.{ext}"));
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// Lee una hoja CUE. Las pistas cuyo audio no existe se omiten.
pub fn parse(sheet: &Path) -> std::io::Result<Vec<CueTrack>> {
    let text = read_text(sheet)?;
    let dir = sheet.parent().unwrap_or(Path::new("."));
    Ok(parse_text(&text, sheet, |name| resolve_audio(dir, name)))
}

pub fn parse_text(text: &str, sheet: &Path, mut resolve: impl FnMut(&str) -> Option<PathBuf>) -> Vec<CueTrack> {
    let (mut album, mut album_performer, mut date, mut genre) = (None, None, None, None);
    let mut file: Option<PathBuf> = None;
    let mut tracks: Vec<CueTrack> = Vec::new();
    let mut current: Option<CueTrack> = None;
    let mut in_track = false;

    for raw in text.lines() {
        let line = raw.trim();
        let (cmd, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        match cmd.to_ascii_uppercase().as_str() {
            "FILE" => {
                if let Some(t) = current.take() {
                    tracks.push(t);
                }
                in_track = false;
                file = resolve(&file_value(rest));
            }
            "TRACK" => {
                if let Some(t) = current.take() {
                    tracks.push(t);
                }
                in_track = true;
                let mut parts = rest.split_whitespace();
                let number = parts.next().and_then(|n| n.parse().ok()).unwrap_or(tracks.len() as u32 + 1);
                let is_audio = parts.next().map_or(true, |k| k.eq_ignore_ascii_case("AUDIO"));
                current = match (&file, is_audio) {
                    (Some(f), true) => Some(CueTrack {
                        file: f.clone(),
                        sheet: sheet.to_path_buf(),
                        number,
                        start: u64::MAX,
                        end: None,
                        title: None,
                        performer: None,
                        album: None,
                        album_performer: None,
                        date: None,
                        genre: None,
                    }),
                    _ => None,
                };
            }
            "TITLE" if in_track => {
                if let Some(t) = current.as_mut() {
                    t.title = Some(value(rest));
                }
            }
            "TITLE" => album = Some(value(rest)),
            "PERFORMER" if in_track => {
                if let Some(t) = current.as_mut() {
                    t.performer = Some(value(rest));
                }
            }
            "PERFORMER" => album_performer = Some(value(rest)),
            "INDEX" => {
                let mut parts = rest.split_whitespace();
                let idx = parts.next().unwrap_or("");
                if let (Some(t), Some(time)) = (current.as_mut(), parts.next().and_then(parse_time)) {
                    // INDEX 01 marca el inicio; si solo hay 00 se usa ese.
                    if idx == "01" || (idx == "00" && t.start == u64::MAX) {
                        t.start = time;
                    }
                }
            }
            "REM" => {
                let (key, v) = rest.trim().split_once(char::is_whitespace).unwrap_or((rest.trim(), ""));
                match key.to_ascii_uppercase().as_str() {
                    "DATE" => date = Some(value(v)),
                    "GENRE" => genre = Some(value(v)),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    if let Some(t) = current.take() {
        tracks.push(t);
    }
    tracks.retain(|t| t.start != u64::MAX);
    // Fin de cada pista = inicio de la siguiente del mismo archivo.
    let n = tracks.len();
    for i in 0..n {
        if i + 1 < n && tracks[i + 1].file == tracks[i].file && tracks[i + 1].start > tracks[i].start {
            tracks[i].end = Some(tracks[i + 1].start);
        }
        let t = &mut tracks[i];
        t.album = album.clone();
        t.album_performer = album_performer.clone();
        t.date = date.clone();
        t.genre = genre.clone();
    }
    tracks
}

/// Audios que tapa una hoja CUE de la carpeta (para no listarlos dos veces).
pub fn covered_files(sheets: &[PathBuf]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for s in sheets {
        if let Ok(tracks) = parse(s) {
            for t in tracks {
                if !out.contains(&t.file) {
                    out.push(t.file);
                }
            }
        }
    }
    out
}

pub fn is_cue(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("cue"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHEET: &str = "REM GENRE Rock\nREM DATE 1980\nPERFORMER \"Band\"\nTITLE \"Album\"\nFILE \"disc.wav\" WAVE\n  TRACK 01 AUDIO\n    TITLE \"One\"\n    INDEX 01 00:00:00\n  TRACK 02 AUDIO\n    TITLE \"Two\"\n    PERFORMER \"Guest\"\n    INDEX 00 03:58:50\n    INDEX 01 04:00:00\n  TRACK 03 AUDIO\n    INDEX 01 07:30:37\n";

    #[test]
    fn parses_tracks_ranges_and_metadata() {
        let t = parse_text(SHEET, Path::new("/m/a.cue"), |n| Some(PathBuf::from("/m").join(n)));
        assert_eq!(t.len(), 3);
        assert_eq!(t[0].file, PathBuf::from("/m/disc.wav"));
        assert_eq!((t[0].start, t[0].end), (0, Some(240 * 75)));
        assert_eq!(t[1].start_ms(), 240_000);
        assert_eq!(t[1].end_ms(), Some(450_493));
        assert_eq!(t[2].end, None);
        assert_eq!(t[0].display(), "Band - One");
        assert_eq!(t[1].display(), "Guest - Two");
        assert_eq!(t[2].display(), "Band - Track 03");
        assert_eq!(t[2].genre.as_deref(), Some("Rock"));
        assert_eq!(t[0].album.as_deref(), Some("Album"));
        // Cortes exactos a 44,1 kHz: 4:00 = 10 584 000 frames.
        assert_eq!(t[1].start_frame(44_100), 10_584_000);
    }

    #[test]
    fn missing_audio_is_skipped_and_wav_name_finds_flac() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("disc.flac"), b"x").unwrap();
        std::fs::write(dir.path().join("a.cue"), SHEET.replace("disc.wav", "disc.wav")).unwrap();
        let t = parse(&dir.path().join("a.cue")).unwrap();
        assert_eq!(t.len(), 3);
        assert_eq!(t[0].file, dir.path().join("disc.flac"));
        std::fs::write(dir.path().join("b.cue"), SHEET.replace("disc.wav", "nope.wav")).unwrap();
        assert!(parse(&dir.path().join("b.cue")).unwrap().is_empty());
    }

    #[test]
    fn latin1_sheet_is_read() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("disc.wav"), b"x").unwrap();
        let mut bytes = b"FILE \"disc.wav\" WAVE\nTRACK 01 AUDIO\nTITLE \"Canci".to_vec();
        bytes.extend_from_slice(&[0xF3, b'n', b'"', b'\n']);
        bytes.extend_from_slice(b"INDEX 01 00:00:00\n");
        std::fs::write(dir.path().join("a.cue"), bytes).unwrap();
        let t = parse(&dir.path().join("a.cue")).unwrap();
        assert_eq!(t[0].title.as_deref(), Some("Canción"));
    }
}
