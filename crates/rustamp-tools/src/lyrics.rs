//! Letras de canciones: sincronizadas (con tiempos) o de texto plano.
//!
//! Orden de búsqueda (lo primero que haya):
//! 1. Archivo `.lrc` junto a la canción (mismo nombre).
//! 2. Etiqueta SYLT (ID3, sincronizada).
//! 3. Etiqueta de letra (USLT / LYRICS); si trae tiempos `[mm:ss.xx]` se
//!    usa como sincronizada.
//! 4. LRCLIB (internet), solo si el usuario lo activó. Las respuestas se
//!    guardan en una caché local para no repetir la consulta.
//!
//! Nunca se escribe nada junto a la música sin que el usuario lo pida
//! (`save_lrc`, que además no sobrescribe un `.lrc` existente).

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LyricLine {
    /// Momento en que empieza la línea (ms); None en letras sin tiempos.
    pub time_ms: Option<u64>,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LyricsSource {
    LrcFile,
    SyltTag,
    TextTag,
    Lrclib,
}

impl LyricsSource {
    pub fn label(self) -> &'static str {
        match self {
            LyricsSource::LrcFile => ".lrc file",
            LyricsSource::SyltTag => "synced tag (SYLT)",
            LyricsSource::TextTag => "lyrics tag",
            LyricsSource::Lrclib => "LRCLIB (online)",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lyrics {
    pub lines: Vec<LyricLine>,
    pub source: LyricsSource,
}

impl Lyrics {
    pub fn synced(&self) -> bool {
        self.lines.iter().any(|l| l.time_ms.is_some())
    }

    /// Línea que suena en `pos_ms` (con el desfase ya aplicado por quien
    /// llama). None antes de la primera línea o si no hay tiempos.
    pub fn current_line(&self, pos_ms: i64) -> Option<usize> {
        let mut found = None;
        for (i, l) in self.lines.iter().enumerate() {
            match l.time_ms {
                Some(t) if (t as i64) <= pos_ms => found = Some(i),
                Some(_) => break,
                None => {}
            }
        }
        found
    }

    /// Texto LRC (para guardar como `.lrc`).
    pub fn to_lrc(&self) -> String {
        let mut out = String::new();
        for l in &self.lines {
            if let Some(t) = l.time_ms {
                out.push_str(&format!("[{:02}:{:02}.{:02}]", t / 60_000, (t / 1000) % 60, (t % 1000) / 10));
            }
            out.push_str(&l.text);
            out.push('\n');
        }
        out
    }
}

/// Lee texto LRC: `[mm:ss.xx]texto`, varias marcas por línea, `[offset:±ms]`.
/// Devuelve None si no hay ninguna marca de tiempo.
pub fn parse_lrc(text: &str) -> Option<Vec<LyricLine>> {
    let mut offset: i64 = 0;
    let mut lines: Vec<LyricLine> = Vec::new();
    for raw in text.lines() {
        let mut rest = raw.trim();
        let mut times = Vec::new();
        while let Some(stripped) = rest.strip_prefix('[') {
            let Some(end) = stripped.find(']') else { break };
            let tag = &stripped[..end];
            if let Some(ms) = parse_time(tag) {
                times.push(ms);
            } else if let Some(v) = tag.strip_prefix("offset:") {
                offset = v.trim().parse().unwrap_or(0);
            }
            rest = stripped[end + 1..].trim_start();
        }
        for t in times {
            // En LRC un offset positivo adelanta la letra.
            let t = (t as i64 - offset).max(0) as u64;
            lines.push(LyricLine { time_ms: Some(t), text: rest.trim().to_string() });
        }
    }
    if lines.is_empty() {
        return None;
    }
    lines.sort_by_key(|l| l.time_ms);
    Some(lines)
}

/// "mm:ss.xx", "mm:ss.xxx" o "mm:ss" → ms.
fn parse_time(tag: &str) -> Option<u64> {
    let (m, s) = tag.split_once(':')?;
    let m: u64 = m.trim().parse().ok()?;
    let s = s.trim().replace(',', ".");
    if s.is_empty() || !s.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return None;
    }
    let secs: f64 = s.parse().ok()?;
    Some(m * 60_000 + (secs * 1000.0).round() as u64)
}

fn plain_lines(text: &str) -> Vec<LyricLine> {
    text.lines().map(|l| LyricLine { time_ms: None, text: l.trim().to_string() }).collect()
}

/// `.lrc` con el mismo nombre que la canción.
pub fn lrc_path(track: &Path) -> PathBuf {
    track.with_extension("lrc")
}

/// Letras guardadas junto a la canción o en sus etiquetas (sin internet).
pub fn load_local(track: &Path) -> Option<Lyrics> {
    let lrc = lrc_path(track);
    if let Ok(bytes) = std::fs::read(&lrc) {
        let text = String::from_utf8_lossy(&bytes);
        let lines = parse_lrc(&text).unwrap_or_else(|| plain_lines(&text));
        if lines.iter().any(|l| !l.text.is_empty()) {
            return Some(Lyrics { lines, source: LyricsSource::LrcFile });
        }
    }
    if let Some(lines) = read_sylt(track) {
        return Some(Lyrics { lines, source: LyricsSource::SyltTag });
    }
    read_text_tag(track).map(|text| {
        let lines = parse_lrc(&text).unwrap_or_else(|| plain_lines(&text));
        Lyrics { lines, source: LyricsSource::TextTag }
    })
}

fn read_text_tag(track: &Path) -> Option<String> {
    use lofty::file::TaggedFileExt;
    use lofty::tag::ItemKey;
    let tagged = lofty::read_from_path(track).ok()?;
    tagged
        .tags()
        .iter()
        .find_map(|t| t.get_string(ItemKey::Lyrics).map(str::to_string))
        .filter(|t| !t.trim().is_empty())
}

/// SYLT (solo ID3v2, MP3): letra sincronizada en milisegundos.
fn read_sylt(track: &Path) -> Option<Vec<LyricLine>> {
    use lofty::config::ParseOptions;
    use lofty::file::AudioFile;
    use lofty::id3::v2::{Frame, SyncTextContentType, SynchronizedTextFrame, TimestampFormat};
    let ext = track.extension()?.to_str()?.to_ascii_lowercase();
    if ext != "mp3" {
        return None;
    }
    let mut file = std::fs::File::open(track).ok()?;
    let mp3 = lofty::mpeg::MpegFile::read_from(&mut file, ParseOptions::new()).ok()?;
    let tag = mp3.id3v2()?;
    for frame in tag {
        if frame.id_str() != "SYLT" {
            continue;
        }
        if let Frame::Binary(bin) = frame {
            let Ok(sylt) = SynchronizedTextFrame::parse(&bin.data, frame.flags()) else { continue };
            if sylt.timestamp_format != TimestampFormat::MS
                || !matches!(sylt.content_type, SyncTextContentType::Lyrics | SyncTextContentType::Other)
            {
                continue;
            }
            let mut lines: Vec<LyricLine> = sylt
                .content
                .iter()
                .map(|(t, s)| LyricLine { time_ms: Some(u64::from(*t)), text: s.trim().to_string() })
                .collect();
            lines.sort_by_key(|l| l.time_ms);
            if !lines.is_empty() {
                return Some(lines);
            }
        }
    }
    None
}

/// Respuesta de LRCLIB (solo los campos que se usan).
#[derive(Debug, Deserialize)]
struct LrclibResponse {
    #[serde(rename = "syncedLyrics")]
    synced: Option<String>,
    #[serde(rename = "plainLyrics")]
    plain: Option<String>,
    #[serde(default)]
    instrumental: bool,
}

/// Lo que se guarda en caché (también "no encontrada", para no repetir).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct CacheEntry {
    lyrics: Option<Lyrics>,
}

fn cache_dir() -> Result<PathBuf> {
    Ok(crate::config::config_dir()?.join("lyrics"))
}

fn cache_file(artist: &str, title: &str) -> Result<PathBuf> {
    let key = format!("{}\u{1f}{}", artist.trim().to_lowercase(), title.trim().to_lowercase());
    let hash = format!("{:x}", md5::compute(key.as_bytes()));
    Ok(cache_dir()?.join(format!("{hash}.json")))
}

/// Busca en LRCLIB (con caché). `Ok(None)` = no hay letra para esa canción.
pub fn fetch_lrclib(artist: &str, title: &str, album: Option<&str>, duration_s: Option<f64>) -> Result<Option<Lyrics>> {
    if artist.trim().is_empty() || title.trim().is_empty() {
        bail!("faltan artista y título");
    }
    let cache = cache_file(artist, title)?;
    if let Ok(text) = std::fs::read_to_string(&cache) {
        if let Ok(entry) = serde_json::from_str::<CacheEntry>(&text) {
            return Ok(entry.lyrics);
        }
    }
    let client = reqwest::blocking::Client::builder()
        .user_agent(concat!("RustAMP+/", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(12))
        .build()?;
    let mut query: Vec<(&str, String)> = vec![("artist_name", artist.to_string()), ("track_name", title.to_string())];
    if let Some(a) = album.filter(|a| !a.trim().is_empty()) {
        query.push(("album_name", a.to_string()));
    }
    if let Some(d) = duration_s.filter(|d| *d > 0.0) {
        query.push(("duration", format!("{:.0}", d)));
    }
    let mut resp = client.get("https://lrclib.net/api/get").query(&query).send()?;
    if resp.status().as_u16() == 404 && query.len() > 2 {
        // Sin álbum ni duración encuentra más (versiones de recopilatorios).
        resp = client.get("https://lrclib.net/api/get").query(&query[..2]).send()?;
    }
    let lyrics = if resp.status().as_u16() == 404 {
        None
    } else {
        let resp = resp.error_for_status().context("LRCLIB respondió con error")?;
        let body: LrclibResponse = resp.json().context("respuesta de LRCLIB no válida")?;
        if body.instrumental {
            Some(Lyrics {
                lines: vec![LyricLine { time_ms: None, text: "(instrumental)".into() }],
                source: LyricsSource::Lrclib,
            })
        } else if let Some(lines) = body.synced.as_deref().and_then(parse_lrc) {
            Some(Lyrics { lines, source: LyricsSource::Lrclib })
        } else {
            body.plain
                .filter(|p| !p.trim().is_empty())
                .map(|p| Lyrics { lines: plain_lines(&p), source: LyricsSource::Lrclib })
        }
    };
    if let Some(parent) = cache.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&cache, serde_json::to_string(&CacheEntry { lyrics: lyrics.clone() })?);
    Ok(lyrics)
}

/// Guarda la letra como `.lrc` junto a la canción. Nunca sobrescribe.
pub fn save_lrc(track: &Path, lyrics: &Lyrics) -> Result<PathBuf> {
    let path = lrc_path(track);
    if path.exists() {
        bail!("ya existe {}", path.display());
    }
    std::fs::write(&path, lyrics.to_lrc()).with_context(|| format!("no se pudo escribir {}", path.display()))?;
    Ok(path)
}

/// Busca la letra de un archivo en LRCLIB usando sus etiquetas o, si no
/// tiene, el nombre "Artista - Título".
pub fn fetch_for_track(track: &Path, duration_s: Option<f64>) -> Result<Option<Lyrics>> {
    let tags = crate::tags::Tags::read(track).ok();
    let stem = track.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let (fa, ft) = match stem.split_once(" - ") {
        Some((a, t)) => (a.trim().to_string(), t.trim().to_string()),
        None => (String::new(), stem.clone()),
    };
    let artist = tags.as_ref().and_then(|t| t.artist.clone()).filter(|a| !a.trim().is_empty()).unwrap_or(fa);
    let title = tags.as_ref().and_then(|t| t.title.clone()).filter(|t| !t.trim().is_empty()).unwrap_or(ft);
    let album = tags.as_ref().and_then(|t| t.album.clone());
    fetch_lrclib(&artist, &title, album.as_deref(), duration_s)
}

/// Resultado del guardado automático.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutoSave {
    Saved(PathBuf),
    /// Ya había un .lrc: no se toca.
    Exists,
    /// Carpeta de solo lectura o sin permiso.
    ReadOnly,
    /// Otro error al escribir.
    Failed(String),
}

/// Guarda la letra junto a la canción sin sobrescribir nunca, distinguiendo
/// "ya existe" y "carpeta de solo lectura".
pub fn autosave(track: &Path, lyrics: &Lyrics) -> AutoSave {
    let path = lrc_path(track);
    if path.exists() {
        return AutoSave::Exists;
    }
    let file = std::fs::OpenOptions::new().write(true).create_new(true).open(&path);
    match file {
        Ok(mut f) => {
            use std::io::Write;
            match f.write_all(lyrics.to_lrc().as_bytes()) {
                Ok(()) => AutoSave::Saved(path),
                Err(e) => {
                    drop(f);
                    let _ = std::fs::remove_file(&path);
                    AutoSave::Failed(e.to_string())
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => AutoSave::Exists,
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied || e.raw_os_error() == Some(30) => AutoSave::ReadOnly,
        Err(e) => AutoSave::Failed(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autosave_never_overwrites_and_reports_read_only() {
        let dir = tempfile::tempdir().unwrap();
        let track = dir.path().join("A - B.mp3");
        let l = Lyrics { lines: parse_lrc("[00:01.00]hola").unwrap(), source: LyricsSource::Lrclib };
        assert_eq!(autosave(&track, &l), AutoSave::Saved(dir.path().join("A - B.lrc")));
        std::fs::write(dir.path().join("A - B.lrc"), "mine").unwrap();
        assert_eq!(autosave(&track, &l), AutoSave::Exists);
        assert_eq!(std::fs::read_to_string(dir.path().join("A - B.lrc")).unwrap(), "mine");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let ro = dir.path().join("ro");
            std::fs::create_dir(&ro).unwrap();
            std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o555)).unwrap();
            let r = autosave(&ro.join("C - D.mp3"), &l);
            std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert_eq!(r, AutoSave::ReadOnly);
        }
    }

    #[test]
    fn parses_lrc_with_offset_and_multi_stamps() {
        let text = "[ar:Someone]\n[offset:500]\n[00:01.00][00:10.50]Chorus\n[00:05.20]Verse\n\n";
        let lines = parse_lrc(text).unwrap();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], LyricLine { time_ms: Some(500), text: "Chorus".into() });
        assert_eq!(lines[1].time_ms, Some(4700));
        assert_eq!(lines[2].time_ms, Some(10_000));
        assert!(parse_lrc("just text\nmore").is_none());
    }

    #[test]
    fn current_line_follows_position() {
        let l = Lyrics {
            lines: parse_lrc("[00:01.00]a\n[00:03.00]b\n[00:05.00]c").unwrap(),
            source: LyricsSource::LrcFile,
        };
        assert_eq!(l.current_line(500), None);
        assert_eq!(l.current_line(1000), Some(0));
        assert_eq!(l.current_line(4999), Some(1));
        assert_eq!(l.current_line(99_000), Some(2));
        assert!(l.to_lrc().starts_with("[00:01.00]a\n"));
    }

    #[test]
    fn local_lrc_wins_and_save_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let track = dir.path().join("Artist - Song.mp3");
        std::fs::write(&track, b"not really audio").unwrap();
        assert!(load_local(&track).is_none());
        let lyrics = Lyrics { lines: parse_lrc("[00:02.00]hello").unwrap(), source: LyricsSource::Lrclib };
        let saved = save_lrc(&track, &lyrics).unwrap();
        assert_eq!(saved, dir.path().join("Artist - Song.lrc"));
        assert!(save_lrc(&track, &lyrics).is_err());
        let back = load_local(&track).unwrap();
        assert_eq!(back.source, LyricsSource::LrcFile);
        assert_eq!(back.lines[0].text, "hello");
    }
}
