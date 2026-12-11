//! Secure Google Drive remote media resolution (Phase 1 whitelist).
//!
//! Supports:
//! - Shared file links: `https://drive.google.com/file/d/<id>/view...`
//! - Shared folder links: `https://drive.google.com/drive/folders/<id>?...`
//! - Open IDs: `https://drive.google.com/open?id=<id>`
//!
//! Security gates:
//! 1. HTTPS only
//! 2. Host whitelist (`drive.google.com`, `docs.google.com`)
//! 3. Magic-number validation before decode (caller / decoder)
//! 4. Per-file safety ceiling (not a library-size limit — see `remote_cache`)
//! 5. Filename extension filter for folder listings

use std::time::Duration;

use thiserror::Error;
use url::Url;

use crate::remote_cache::MAX_SINGLE_FILE_BYTES;

/// Per-file safety ceiling (zip-bomb / abuse). Multi-track libraries use the
/// sliding-window cache budget instead of this as a total limit.
pub const MAX_DOWNLOAD_BYTES: u64 = MAX_SINGLE_FILE_BYTES;

/// Connect / read timeout for Drive requests.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(45);

const ALLOWED_HOSTS: &[&str] = &["drive.google.com", "docs.google.com"];

const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "flac", "ogg", "wav", "m4a", "aac", "opus", "wma", "aiff", "aif",
];

#[derive(Debug, Error)]
pub enum DriveError {
    #[error("invalid url: {0}")]
    InvalidUrl(String),
    #[error("only Google Drive https links are allowed")]
    NotWhitelisted,
    #[error("network error: {0}")]
    Network(String),
    #[error("folder is empty or contains no audio files")]
    EmptyFolder,
    #[error("download too large (max {MAX_DOWNLOAD_BYTES} bytes)")]
    TooLarge,
    #[error("file content is not a recognized audio format")]
    NotAudio,
    #[error("google drive returned an error page or blocked download")]
    BlockedOrHtml,
    #[error("http {0}")]
    HttpStatus(u16),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriveTarget {
    File { id: String },
    Folder { id: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveAudioEntry {
    pub id: String,
    pub title: String,
    /// Stable remote location string stored in the playlist.
    pub location_url: String,
}

/// Parse a user-facing Google Drive link into a file or folder target.
pub fn parse_drive_url(raw: &str) -> Result<DriveTarget, DriveError> {
    let raw = raw.trim();
    let url = Url::parse(raw).map_err(|e| DriveError::InvalidUrl(e.to_string()))?;

    if url.scheme() != "https" {
        return Err(DriveError::NotWhitelisted);
    }
    let host = url.host_str().unwrap_or("");
    if !ALLOWED_HOSTS.iter().any(|h| *h == host) {
        return Err(DriveError::NotWhitelisted);
    }

    // /file/d/<id>/...
    let segments: Vec<&str> = url.path_segments().map(|s| s.collect()).unwrap_or_default();
    if let Some(i) = segments.iter().position(|s| *s == "file") {
        if segments.get(i + 1) == Some(&"d") {
            if let Some(id) = segments.get(i + 2).filter(|s| !s.is_empty()) {
                return Ok(DriveTarget::File {
                    id: (*id).to_string(),
                });
            }
        }
    }

    // /drive/folders/<id> or /folders/<id>
    if let Some(i) = segments.iter().position(|s| *s == "folders") {
        if let Some(id) = segments.get(i + 1).filter(|s| !s.is_empty() && **s != "u") {
            return Ok(DriveTarget::Folder {
                id: (*id).to_string(),
            });
        }
    }

    // open?id= / uc?id=
    if let Some(id) = url
        .query_pairs()
        .find(|(k, _)| k == "id")
        .map(|(_, v)| v.into_owned())
        .filter(|s| !s.is_empty())
    {
        // Ambiguous: treat as file (most common for open?id=)
        return Ok(DriveTarget::File { id });
    }

    Err(DriveError::InvalidUrl(
        "could not extract Google Drive file or folder id".into(),
    ))
}

pub fn file_download_url(file_id: &str) -> String {
    format!("https://drive.google.com/uc?export=download&id={file_id}&confirm=t")
}

pub fn file_view_url(file_id: &str) -> String {
    format!("https://drive.google.com/file/d/{file_id}/view")
}

fn client() -> Result<reqwest::blocking::Client, DriveError> {
    reqwest::blocking::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .redirect(reqwest::redirect::Policy::limited(10))
        .cookie_store(true)
        .user_agent("RustAMP/0.1 (secure Google Drive media loader)")
        .build()
        .map_err(|e| DriveError::Network(e.to_string()))
}

fn is_audio_filename(name: &str) -> bool {
    path_ext::extension_lower(name)
        .map(|ext| AUDIO_EXTENSIONS.iter().any(|a| *a == ext.as_str()))
        .unwrap_or(false)
}

/// List audio entries from a public/shared Google Drive folder.
pub fn list_folder_audio(folder_id: &str) -> Result<Vec<DriveAudioEntry>, DriveError> {
    let client = client()?;
    // embeddedfolderview is a stable public listing surface without OAuth.
    let list_url = format!(
        "https://drive.google.com/embeddedfolderview?id={folder_id}#list"
    );
    let response = client
        .get(&list_url)
        .send()
        .map_err(|e| DriveError::Network(e.to_string()))?;
    if !response.status().is_success() {
        return Err(DriveError::HttpStatus(response.status().as_u16()));
    }
    let html = response
        .text()
        .map_err(|e| DriveError::Network(e.to_string()))?;

    let mut entries = parse_embedded_folder_html(&html);
    // Prefer audio extensions only — never surface random binaries.
    entries.retain(|e| is_audio_filename(&e.title));
    if entries.is_empty() {
        return Err(DriveError::EmptyFolder);
    }
    Ok(entries)
}

/// Parse flip-entry blocks from embeddedfolderview HTML.
fn parse_embedded_folder_html(html: &str) -> Vec<DriveAudioEntry> {
    let mut out = Vec::new();
    let mut search_from = 0;
    while let Some(rel) = html[search_from..].find("id=\"entry-") {
        let start = search_from + rel + "id=\"entry-".len();
        let Some(end_rel) = html[start..].find('"') else {
            break;
        };
        let id = html[start..start + end_rel].to_string();
        search_from = start + end_rel;

        // Title lives in flip-entry-title within the same entry block.
        let window_end = (search_from + 4000).min(html.len());
        let window = &html[search_from..window_end];
        let title = if let Some(t0) = window.find("flip-entry-title\">") {
            let t_start = t0 + "flip-entry-title\">".len();
            window[t_start..]
                .find('<')
                .map(|n| html_unescape(&window[t_start..t_start + n]))
        } else {
            None
        };

        let Some(title) = title.filter(|t| !t.is_empty()) else {
            continue;
        };
        if out.iter().any(|e: &DriveAudioEntry| e.id == id) {
            continue;
        }
        out.push(DriveAudioEntry {
            location_url: file_view_url(&id),
            id,
            title,
        });
    }
    out
}

fn html_unescape(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
}

/// Download a Drive file to a destination path (validated audio only).
pub fn download_drive_file_to_path(
    file_id: &str,
    dest_path: &std::path::Path,
) -> Result<(), DriveError> {
    let bytes = download_drive_file(file_id)?;
    std::fs::write(dest_path, &bytes).map_err(|e| DriveError::Network(e.to_string()))?;
    Ok(())
}

/// Download a Drive file into memory with size + content guards.
/// Returns validated audio bytes (magic-number checked).
pub fn download_drive_file(file_id: &str) -> Result<Vec<u8>, DriveError> {
    let client = client()?;
    let url = file_download_url(file_id);
    let response = client
        .get(&url)
        .send()
        .map_err(|e| DriveError::Network(e.to_string()))?;

    if !response.status().is_success() {
        return Err(DriveError::HttpStatus(response.status().as_u16()));
    }

    if let Some(len) = response.content_length() {
        if len > MAX_DOWNLOAD_BYTES {
            return Err(DriveError::TooLarge);
        }
    }

    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();

    // Google sometimes returns HTML virus-scan interstitial for large files.
    let bytes = response
        .bytes()
        .map_err(|e| DriveError::Network(e.to_string()))?;

    if bytes.len() as u64 > MAX_DOWNLOAD_BYTES {
        return Err(DriveError::TooLarge);
    }

    if content_type.contains("text/html") || looks_like_html(&bytes) {
        // Attempt confirm cookie flow: look for confirm token in HTML.
        if let Some(token) = extract_confirm_token(std::str::from_utf8(&bytes).unwrap_or("")) {
            return download_with_confirm(&client, file_id, &token);
        }
        return Err(DriveError::BlockedOrHtml);
    }

    validate_audio_magic(&bytes)?;
    Ok(bytes.to_vec())
}

fn download_with_confirm(
    client: &reqwest::blocking::Client,
    file_id: &str,
    confirm: &str,
) -> Result<Vec<u8>, DriveError> {
    let url = format!(
        "https://drive.google.com/uc?export=download&id={file_id}&confirm={confirm}"
    );
    let response = client
        .get(&url)
        .send()
        .map_err(|e| DriveError::Network(e.to_string()))?;
    if !response.status().is_success() {
        return Err(DriveError::HttpStatus(response.status().as_u16()));
    }
    let bytes = response
        .bytes()
        .map_err(|e| DriveError::Network(e.to_string()))?;
    if bytes.len() as u64 > MAX_DOWNLOAD_BYTES {
        return Err(DriveError::TooLarge);
    }
    if looks_like_html(&bytes) {
        return Err(DriveError::BlockedOrHtml);
    }
    validate_audio_magic(&bytes)?;
    Ok(bytes.to_vec())
}

fn extract_confirm_token(html: &str) -> Option<String> {
    // confirm=XXXX patterns used by Drive large-file interstitial
    for marker in ["confirm=", "confirm&#61;"] {
        if let Some(i) = html.find(marker) {
            let rest = &html[i + marker.len()..];
            let token: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .collect();
            if !token.is_empty() && token != "t" {
                return Some(token);
            }
        }
    }
    // Fallback: some pages only need confirm=t with cookie jar.
    Some("t".into())
}

fn looks_like_html(bytes: &[u8]) -> bool {
    let sample = &bytes[..bytes.len().min(256)];
    let lower: Vec<u8> = sample.iter().map(|b| b.to_ascii_lowercase()).collect();
    lower.windows(5).any(|w| w == b"<html" || w == b"<!doc")
        || lower.windows(6).any(|w| w == b"<head>")
}

/// Reject anything that is not a recognized audio container (magic numbers).
pub fn validate_audio_magic(bytes: &[u8]) -> Result<(), DriveError> {
    if bytes.len() < 12 {
        return Err(DriveError::NotAudio);
    }
    // Prefer infer crate; fall back to a few well-known headers.
    if let Some(kind) = infer::get(bytes) {
        if kind.mime_type().starts_with("audio/")
            || matches!(
                kind.mime_type(),
                // Some containers are video/* but carry audio-only (m4a often audio/mp4)
                "video/mp4" | "application/ogg"
            )
            || matches!(kind.extension(), "mp3" | "flac" | "ogg" | "wav" | "m4a" | "aac" | "opus" | "aiff")
        {
            return Ok(());
        }
        return Err(DriveError::NotAudio);
    }

    // Manual fallbacks when infer is inconclusive (e.g. raw MPEG frames).
    if bytes.starts_with(b"ID3")
        || (bytes[0] == 0xFF && (bytes[1] & 0xE0) == 0xE0) // MPEG frame sync
        || bytes.starts_with(b"fLaC")
        || bytes.starts_with(b"OggS")
        || bytes.starts_with(b"RIFF")
        || (bytes.len() > 8 && &bytes[4..8] == b"ftyp")
    {
        return Ok(());
    }
    Err(DriveError::NotAudio)
}

/// Resolve a user URL into playlist-ready remote track entries.
pub fn resolve_drive_url(raw: &str) -> Result<Vec<DriveAudioEntry>, DriveError> {
    match parse_drive_url(raw)? {
        DriveTarget::File { id } => {
            // Title unknown until download; use id as placeholder (UI may refresh).
            Ok(vec![DriveAudioEntry {
                location_url: file_view_url(&id),
                title: format!("Drive file {id}"),
                id,
            }])
        }
        DriveTarget::Folder { id } => list_folder_audio(&id),
    }
}

/// If `url` is a Drive file view/download link, return its file id.
pub fn file_id_from_location_url(url: &str) -> Option<String> {
    match parse_drive_url(url).ok()? {
        DriveTarget::File { id } => Some(id),
        DriveTarget::Folder { .. } => None,
    }
}

mod path_ext {
    pub fn extension_lower(name: &str) -> Option<String> {
        let name = name.rsplit('/').next().unwrap_or(name);
        let name = name.rsplit('\\').next().unwrap_or(name);
        let ext = name.rsplit_once('.')?.1;
        if ext.is_empty() {
            None
        } else {
            Some(ext.to_ascii_lowercase())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_folder_link() {
        let t = parse_drive_url(
            "https://drive.google.com/drive/folders/1UmcGZtBCxvbDOE436VlZWlznQzujTJV5?usp=drive_link",
        )
        .unwrap();
        assert_eq!(
            t,
            DriveTarget::Folder {
                id: "1UmcGZtBCxvbDOE436VlZWlznQzujTJV5".into()
            }
        );
    }

    #[test]
    fn parse_file_link() {
        let t = parse_drive_url(
            "https://drive.google.com/file/d/1Fl1XwONOLAv85NbpayjRs02iLP9ik1D3/view?usp=drive_web",
        )
        .unwrap();
        assert_eq!(
            t,
            DriveTarget::File {
                id: "1Fl1XwONOLAv85NbpayjRs02iLP9ik1D3".into()
            }
        );
    }

    #[test]
    fn reject_http_and_foreign_hosts() {
        assert!(parse_drive_url("http://drive.google.com/file/d/abc/view").is_err());
        assert!(parse_drive_url("https://evil.example/file/d/abc/view").is_err());
    }

    #[test]
    fn magic_rejects_text() {
        assert!(validate_audio_magic(b"#!/bin/bash\necho pwned\n").is_err());
        assert!(validate_audio_magic(b"MZ\x90\x00this is pe").is_err());
    }

    #[test]
    fn magic_accepts_id3() {
        let mut buf = b"ID3\x03\x00\x00\x00\x00\x00\x00".to_vec();
        buf.extend_from_slice(&[0u8; 32]);
        assert!(validate_audio_magic(&buf).is_ok());
    }

    #[test]
    fn parse_embedded_html_sample() {
        let html = r#"
            <div class="flip-entry" id="entry-1Fl1XwONOLAv85NbpayjRs02iLP9ik1D3">
            <div class="flip-entry-title">Song One.mp3</div></div>
            <div class="flip-entry" id="entry-abc">
            <div class="flip-entry-title">notes.txt</div></div>
        "#;
        let entries = parse_embedded_folder_html(html);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].title, "Song One.mp3");
    }
}
