//! Lectura y escritura de metadatos con `lofty`.
//!
//! Sustituye a `eyeD3` del proyecto original. `lofty` es Rust puro, por lo que
//! no añade dependencias externas y funciona igual en Linux, macOS y Windows.

use anyhow::{Context, Result};
use lofty::config::WriteOptions;
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::picture::{Picture, PictureType};
use lofty::prelude::*;
use lofty::tag::items::Timestamp;
use lofty::tag::{ItemKey, Tag};
use std::io::Cursor;
use std::path::Path;

#[derive(Debug, Clone, Default)]
pub struct Tags {
    pub artist: Option<String>,
    pub title: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub composer: Option<String>,
    pub genre: Option<String>,
    pub year: Option<u32>,
    pub track: Option<u32>,
    pub track_total: Option<u32>,
    pub disk: Option<u32>,
    pub disk_total: Option<u32>,
    pub bpm: Option<f64>,
    pub has_art: bool,
    /// Etiqueta ID3 `WOAS` (URL de la fuente), que spotdl usa para reparar.
    pub audio_source_url: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct AudioInfo {
    pub duration_secs: f64,
    pub bitrate_kbps: Option<u32>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u8>,
}

#[derive(Debug, Clone, Default)]
pub struct TagEdits {
    pub album: Option<String>,
    pub genre: Option<String>,
    pub year: Option<u32>,
    pub track: Option<(u32, Option<u32>)>,
    pub disk: Option<(u32, Option<u32>)>,
    pub bpm: Option<u32>,
    pub cover: Option<Vec<u8>>,
}

impl TagEdits {
    pub fn is_empty(&self) -> bool {
        self.album.is_none()
            && self.genre.is_none()
            && self.year.is_none()
            && self.track.is_none()
            && self.disk.is_none()
            && self.bpm.is_none()
            && self.cover.is_none()
    }
}

impl Tags {
    pub fn read(path: &Path) -> Result<Self> {
        let tagged = lofty::read_from_path(path)
            .with_context(|| format!("no se pudo leer el archivo {}", path.display()))?;
        let tag = tagged.primary_tag().or_else(|| tagged.first_tag());

        let mut tags = Tags::default();
        if let Some(tag) = tag {
            tags.artist = clean_opt(tag.artist().map(|v| v.into_owned()));
            tags.title = clean_opt(tag.title().map(|v| v.into_owned()));
            tags.album = clean_opt(tag.album().map(|v| v.into_owned()));
            tags.album_artist = clean_opt(tag.get_string(ItemKey::AlbumArtist).map(str::to_string));
            tags.composer = clean_opt(tag.get_string(ItemKey::Composer).map(str::to_string));
            tags.genre = clean_opt(tag.genre().map(|v| v.into_owned()));
            tags.year = tag.date().map(|date| u32::from(date.year));
            tags.track = tag.track();
            tags.track_total = tag.track_total();
            tags.disk = tag.disk();
            tags.disk_total = tag.disk_total();
            tags.bpm = tag
                .get_string(ItemKey::IntegerBpm)
                .and_then(|bpm| bpm.parse::<f64>().ok())
                .or_else(|| {
                    tag.get_string(ItemKey::Bpm)
                        .and_then(|bpm| bpm.parse::<f64>().ok())
                });
            tags.has_art = !tag.pictures().is_empty();
            tags.audio_source_url = tag
                .get_string(ItemKey::AudioSourceUrl)
                .map(str::to_string)
                .filter(|url| !url.trim().is_empty());
        }

        Ok(tags)
    }

}

pub fn audio_info(path: &Path) -> Result<AudioInfo> {
    let tagged = lofty::read_from_path(path)
        .with_context(|| format!("no se pudo analizar el audio de {}", path.display()))?;
    let properties = tagged.properties();

    Ok(AudioInfo {
        duration_secs: properties.duration().as_secs_f64(),
        bitrate_kbps: properties
            .audio_bitrate()
            .or_else(|| properties.overall_bitrate()),
        sample_rate: properties.sample_rate(),
        channels: properties.channels(),
    })
}

/// Carátula embebida del archivo: tipo MIME y bytes (normalmente JPEG/PNG).
#[derive(Debug, Clone)]
pub struct AlbumArt {
    pub mime: String,
    pub data: Vec<u8>,
}

/// Extrae la carátula embebida, prefiriendo la portada delantera.
/// Devuelve `None` si el archivo no tiene imágenes incrustadas.
pub fn album_art(path: &Path) -> Option<AlbumArt> {
    let tagged = lofty::read_from_path(path).ok()?;
    let tag = tagged.primary_tag().or_else(|| tagged.first_tag())?;
    let pictures = tag.pictures();
    let picture: &Picture = pictures
        .iter()
        .find(|picture| picture.pic_type() == PictureType::CoverFront)
        .or_else(|| pictures.first())?;
    let mime = picture
        .mime_type()
        .map(|mime| mime.as_str().to_string())
        .unwrap_or_else(|| "application/octet-stream".to_string());
    Some(AlbumArt {
        mime,
        data: picture.data().to_vec(),
    })
}

/// Aplica una serie de cambios y guarda el archivo una sola vez.
pub fn write_edits(path: &Path, edits: &TagEdits) -> Result<()> {
    if edits.is_empty() {
        return Ok(());
    }

    let mut tagged = lofty::read_from_path(path)
        .with_context(|| format!("no se pudo abrir {}", path.display()))?;

    if tagged.primary_tag().is_none() {
        let tag_type = tagged.primary_tag_type();
        tagged.insert_tag(Tag::new(tag_type));
    }

    let tag = tagged
        .primary_tag_mut()
        .context("el formato de audio no admite etiquetas editables")?;

    if let Some(album) = &edits.album {
        tag.set_album(album.clone());
    }
    if let Some(genre) = &edits.genre {
        tag.set_genre(genre.clone());
    }
    if let Some(year) = edits.year {
        tag.set_date(Timestamp {
            year: year.min(u32::from(u16::MAX)) as u16,
            ..Timestamp::default()
        });
    }
    if let Some((track, total)) = edits.track {
        tag.set_track(track);
        if let Some(total) = total {
            tag.set_track_total(total);
        }
    }
    if let Some((disk, total)) = edits.disk {
        tag.set_disk(disk);
        if let Some(total) = total {
            tag.set_disk_total(total);
        }
    }
    if let Some(bpm) = edits.bpm {
        tag.insert_text(ItemKey::IntegerBpm, bpm.to_string());
    }
    if let Some(cover) = &edits.cover {
        let mut reader = Cursor::new(cover.clone());
        match Picture::from_reader(&mut reader) {
            Ok(mut picture) => {
                picture.set_pic_type(PictureType::CoverFront);
                tag.remove_picture_type(PictureType::CoverFront);
                tag.push_picture(picture);
            }
            // Una carátula inválida no debe impedir guardar el resto de datos.
            Err(error) => eprintln!("⚠️  Carátula no válida, se omite: {error}"),
        }
    }

    tagged
        .save_to_path(path, WriteOptions::default())
        .with_context(|| format!("no se pudieron guardar las etiquetas de {}", path.display()))?;

    Ok(())
}

fn clean_opt(value: Option<String>) -> Option<String> {
    value.and_then(|value| {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deps::command_exists;

    /// Genera un MP3 con carátula embebida con ffmpeg y comprueba que
    /// `album_art` la extrae. Se omite si no están ffmpeg/ffprobe.
    #[test]
    #[ignore]
    fn album_art_is_extracted_from_embedded_picture() {
        if !command_exists("ffmpeg") {
            eprintln!("se omite: no está ffmpeg");
            return;
        }
        let dir = std::env::temp_dir().join("mm-art-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let tone = dir.join("tone.mp3");
        let cover = dir.join("cover.png");
        let with_art = dir.join("withart.mp3");
        let ok = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i", "sine=frequency=440:duration=1", "-q:a", "9", "-y"])
            .arg(&tone)
            .status()
            .is_ok_and(|status| status.success())
            && std::process::Command::new("ffmpeg")
                .args(["-v", "error", "-f", "lavfi", "-i", "color=c=red:s=96x96:d=1", "-frames:v", "1", "-y"])
                .arg(&cover)
                .status()
                .is_ok_and(|status| status.success())
            && std::process::Command::new("ffmpeg")
                .args(["-v", "error", "-i"])
                .arg(&tone)
                .args(["-i"])
                .arg(&cover)
                .args(["-map", "0:a", "-map", "1:v", "-c", "copy", "-id3v2_version", "3", "-y"])
                .arg(&with_art)
                .status()
                .is_ok_and(|status| status.success());
        if !ok {
            eprintln!("se omite: no se pudo generar el MP3 de prueba");
            return;
        }
        let art = album_art(&with_art).expect("carátula embebida");
        assert!(!art.data.is_empty());
        let decoded = image::load_from_memory(&art.data).expect("decodificar carátula");
        assert_eq!(decoded.width() as usize, 96);
        assert_eq!(decoded.height() as usize, 96);
        // Un WAV sin carátula devuelve None (o no existe el archivo).
        assert!(album_art(Path::new("/no/existe/este/archivo.mp3")).is_none());
    }

    #[test]
    fn empty_edits_are_detected() {
        assert!(TagEdits::default().is_empty());
        assert!(!TagEdits {
            year: Some(1999),
            ..TagEdits::default()
        }
        .is_empty());
    }

    #[test]
    fn clean_opt_discards_blank_strings() {
        assert_eq!(clean_opt(Some("   ".into())), None);
        assert_eq!(clean_opt(Some(" Rock ".into())), Some("Rock".into()));
    }
}

/// Todas las etiquetas de texto del archivo como pares (nombre, valor),
/// con nombres legibles para las habituales y el nombre interno para el
/// resto. Incluye las de todas las etiquetas presentes (ID3v2, APE…) sin
/// repetir. El primer par es el tipo de etiqueta ("Tag": "ID3v2").
pub fn all_text_tags(path: &Path) -> Vec<(String, String)> {
    use lofty::tag::ItemValue;
    let Ok(tagged) = lofty::read_from_path(path) else {
        return Vec::new();
    };
    let mut out: Vec<(String, String)> = Vec::new();
    let kinds: Vec<String> = tagged.tags().iter().map(|t| format!("{:?}", t.tag_type())).collect();
    if !kinds.is_empty() {
        out.push(("Tag".into(), kinds.join(" + ")));
    }
    for tag in tagged.tags() {
        for item in tag.items() {
            let value = match item.value() {
                ItemValue::Text(t) | ItemValue::Locator(t) => t.trim().to_string(),
                ItemValue::Binary(b) => format!("({} bytes)", b.len()),
            };
            if value.is_empty() {
                continue;
            }
            let name = item_key_name(&item.key());
            let (name, value) = if name == "Popularimeter" {
                match popm_text(&value) {
                    Some(v) => ("Rating".to_string(), v),
                    None => continue,
                }
            } else {
                (name, value)
            };
            if out.iter().any(|(n, v)| *n == name && *v == value) {
                continue;
            }
            out.push((name, value));
        }
        let pictures = tag.pictures();
        if !pictures.is_empty() {
            let desc: Vec<String> = pictures
                .iter()
                .map(|p| {
                    format!(
                        "{:?} {} ({} KB)",
                        p.pic_type(),
                        p.mime_type().map(|m| m.as_str()).unwrap_or("?"),
                        p.data().len() / 1024
                    )
                })
                .collect();
            out.push(("Pictures".into(), desc.join(", ")));
        }
    }
    out
}

fn item_key_name(key: &ItemKey) -> String {
    let name = match key {
        ItemKey::TrackTitle => "Title",
        ItemKey::TrackArtist => "Artist",
        ItemKey::AlbumTitle => "Album",
        ItemKey::AlbumArtist => "Album artist",
        ItemKey::RecordingDate | ItemKey::Year => "Year",
        ItemKey::OriginalReleaseDate => "Original date",
        ItemKey::Genre => "Genre",
        ItemKey::TrackNumber => "Track",
        ItemKey::TrackTotal => "Tracks",
        ItemKey::DiscNumber => "Disc",
        ItemKey::DiscTotal => "Discs",
        ItemKey::Composer => "Composer",
        ItemKey::Comment => "Comment",
        ItemKey::Lyrics => "Lyrics",
        ItemKey::Publisher | ItemKey::Label => "Label",
        ItemKey::ReleaseDate => "Release date",
        ItemKey::Lyricist => "Lyricist",
        ItemKey::Writer => "Writer",
        ItemKey::Conductor => "Conductor",
        ItemKey::Arranger => "Arranger",
        ItemKey::Producer => "Producer",
        ItemKey::Engineer => "Engineer",
        ItemKey::MixEngineer => "Mix engineer",
        ItemKey::Remixer => "Remixer",
        ItemKey::Director => "Director",
        ItemKey::OriginalArtist => "Original artist",
        ItemKey::OriginalLyricist => "Original lyricist",
        ItemKey::Performer => "Performer",
        ItemKey::CatalogNumber => "Catalog number",
        ItemKey::Barcode => "Barcode",
        ItemKey::Work => "Work",
        ItemKey::Movement => "Movement",
        ItemKey::Mood => "Mood",
        ItemKey::Language => "Language",
        ItemKey::CopyrightMessage => "Copyright",
        ItemKey::EncodedBy => "Encoded by",
        ItemKey::EncoderSoftware => "Encoder",
        ItemKey::Isrc => "ISRC",
        ItemKey::Bpm | ItemKey::IntegerBpm => "BPM (tag)",
        ItemKey::InitialKey => "Key (tag)",
        ItemKey::AudioSourceUrl => "Source URL",
        ItemKey::MusicBrainzRecordingId => "MusicBrainz recording",
        ItemKey::MusicBrainzTrackId => "MusicBrainz track",
        ItemKey::MusicBrainzReleaseId => "MusicBrainz release",
        ItemKey::MusicBrainzArtistId => "MusicBrainz artist",
        ItemKey::MusicBrainzReleaseGroupId => "MusicBrainz release group",
        ItemKey::ReplayGainTrackGain => "ReplayGain track",
        ItemKey::ReplayGainAlbumGain => "ReplayGain album",
        other => return humanize_key(&format!("{other:?}")),
    };
    name.to_string()
}

/// "EncoderSettings" → "Encoder settings"; "REPLAYGAIN_TRACK_PEAK" →
/// "Replaygain track peak".
fn humanize_key(raw: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = raw.chars().collect();
    for (i, c) in chars.iter().enumerate() {
        if *c == '_' || *c == ':' {
            out.push(' ');
            continue;
        }
        let prev_lower = i > 0 && chars[i - 1].is_lowercase();
        if c.is_uppercase() && prev_lower {
            out.push(' ');
        }
        out.extend(c.to_lowercase());
    }
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut cs = out.chars();
    match cs.next() {
        Some(f) => f.to_uppercase().collect::<String>() + cs.as_str(),
        None => raw.to_string(),
    }
}

/// POPM ("correo|valoración|reproducciones", valoración 0–255) en estrellas.
/// Escalas usadas por los programas: 1/64/128/196/255 (Windows) o 1–5.
pub fn popm_text(raw: &str) -> Option<String> {
    let mut parts = raw.split('|');
    let _email = parts.next()?;
    let rating: u32 = parts.next()?.trim().parse().ok()?;
    let count: u64 = parts.next().and_then(|c| c.trim().parse().ok()).unwrap_or(0);
    let stars = match rating {
        0 => 0,
        r @ 2..=5 => r,
        1..=31 => 1,
        32..=95 => 2,
        96..=159 => 3,
        160..=223 => 4,
        _ => 5,
    };
    if stars == 0 && count == 0 {
        return None;
    }
    let mut text = if stars > 0 {
        format!("{}{}", "★".repeat(stars as usize), "☆".repeat(5 - stars as usize))
    } else {
        "not rated".to_string()
    };
    if count > 0 {
        text.push_str(&format!(" · played {count} time{}", if count == 1 { "" } else { "s" }));
    }
    Some(text)
}

#[cfg(test)]
mod popm_tests {
    use super::*;

    #[test]
    fn popm_and_names_are_readable() {
        assert_eq!(popm_text("|3|0").as_deref(), Some("★★★☆☆"));
        assert_eq!(popm_text("Windows Media Player 9 Series|255|12").as_deref(), Some("★★★★★ · played 12 times"));
        assert_eq!(popm_text("x|196|1").as_deref(), Some("★★★★☆ · played 1 time"));
        assert_eq!(popm_text("|0|0"), None);
        assert_eq!(humanize_key("EncoderSettings"), "Encoder settings");
        assert_eq!(humanize_key("REPLAYGAIN_TRACK_PEAK"), "Replaygain track peak");
    }
}
