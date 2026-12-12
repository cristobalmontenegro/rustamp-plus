//! Campos de etiqueta editables uno a uno (para el editor de etiquetas, el
//! completador y el deshacer del historial de Tools).
//!
//! Cada campo se lee y se escribe como texto; `None` o texto vacío significa
//! "sin valor" y al escribir borra el campo.

use anyhow::{Context, Result};
use lofty::config::WriteOptions;
use lofty::file::TaggedFileExt;
use lofty::picture::{Picture, PictureType};
use lofty::prelude::*;
use lofty::tag::items::Timestamp;
use lofty::tag::{ItemKey, Tag};
use serde::{Deserialize, Serialize};
use std::io::Cursor;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TagField {
    Title,
    Artist,
    Album,
    AlbumArtist,
    Genre,
    Year,
    Track,
    TrackTotal,
    Disk,
    DiskTotal,
    Bpm,
    Composer,
    Comment,
}

impl TagField {
    pub const ALL: [TagField; 13] = [
        TagField::Title,
        TagField::Artist,
        TagField::Album,
        TagField::AlbumArtist,
        TagField::Genre,
        TagField::Year,
        TagField::Track,
        TagField::TrackTotal,
        TagField::Disk,
        TagField::DiskTotal,
        TagField::Bpm,
        TagField::Composer,
        TagField::Comment,
    ];

    /// Nombre en pantalla (español).
    pub fn label(self) -> &'static str {
        match self {
            TagField::Title => "Título",
            TagField::Artist => "Artista",
            TagField::Album => "Álbum",
            TagField::AlbumArtist => "Artista del álbum",
            TagField::Genre => "Género",
            TagField::Year => "Año",
            TagField::Track => "Pista",
            TagField::TrackTotal => "Total pistas",
            TagField::Disk => "Disco",
            TagField::DiskTotal => "Total discos",
            TagField::Bpm => "BPM",
            TagField::Composer => "Compositor",
            TagField::Comment => "Comentario",
        }
    }

    /// ¿Solo admite números?
    pub fn numeric(self) -> bool {
        matches!(
            self,
            TagField::Year
                | TagField::Track
                | TagField::TrackTotal
                | TagField::Disk
                | TagField::DiskTotal
                | TagField::Bpm
        )
    }

    /// Comprueba un valor antes de escribirlo. Devuelve el texto de error.
    pub fn validate(self, value: &str) -> Result<(), String> {
        let v = value.trim();
        if v.is_empty() || !self.numeric() {
            return Ok(());
        }
        match v.parse::<u32>() {
            Ok(n) if self == TagField::Year && !(1000..=9999).contains(&n) => {
                Err("el año debe tener 4 cifras".into())
            }
            Ok(n) if self == TagField::Bpm && !(20..=400).contains(&n) => {
                Err("BPM fuera de rango (20-400)".into())
            }
            Ok(_) => Ok(()),
            Err(_) => Err(format!("{} debe ser un número", self.label())),
        }
    }

    fn item_key(self) -> Option<ItemKey> {
        Some(match self {
            TagField::AlbumArtist => ItemKey::AlbumArtist,
            TagField::Composer => ItemKey::Composer,
            TagField::Comment => ItemKey::Comment,
            TagField::Bpm => ItemKey::IntegerBpm,
            _ => return None,
        })
    }
}

/// Valor de un campo en una etiqueta.
pub fn get(tag: &Tag, field: TagField) -> Option<String> {
    let v = match field {
        TagField::Title => tag.title().map(|v| v.into_owned()),
        TagField::Artist => tag.artist().map(|v| v.into_owned()),
        TagField::Album => tag.album().map(|v| v.into_owned()),
        TagField::Genre => tag.genre().map(|v| v.into_owned()),
        TagField::Year => tag.date().map(|d| d.year.to_string()),
        TagField::Track => tag.track().map(|n| n.to_string()),
        TagField::TrackTotal => tag.track_total().map(|n| n.to_string()),
        TagField::Disk => tag.disk().map(|n| n.to_string()),
        TagField::DiskTotal => tag.disk_total().map(|n| n.to_string()),
        TagField::Bpm => tag
            .get_string(ItemKey::IntegerBpm)
            .or_else(|| tag.get_string(ItemKey::Bpm))
            .map(|s| s.trim().split('.').next().unwrap_or("").to_string()),
        TagField::Comment => tag.comment().map(|v| v.into_owned()),
        other => other.item_key().and_then(|k| tag.get_string(k).map(str::to_string)),
    };
    v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn set(tag: &mut Tag, field: TagField, value: Option<&str>) {
    let value = value.map(str::trim).filter(|v| !v.is_empty());
    let num = value.and_then(|v| v.parse::<u32>().ok());
    match field {
        TagField::Title => match value {
            Some(v) => tag.set_title(v.to_string()),
            None => tag.remove_title(),
        },
        TagField::Artist => match value {
            Some(v) => tag.set_artist(v.to_string()),
            None => tag.remove_artist(),
        },
        TagField::Album => match value {
            Some(v) => tag.set_album(v.to_string()),
            None => tag.remove_album(),
        },
        TagField::Genre => match value {
            Some(v) => tag.set_genre(v.to_string()),
            None => tag.remove_genre(),
        },
        TagField::Comment => match value {
            Some(v) => tag.set_comment(v.to_string()),
            None => tag.remove_comment(),
        },
        TagField::Year => match num {
            Some(y) => tag.set_date(Timestamp { year: y.min(u16::MAX as u32) as u16, ..Timestamp::default() }),
            None => {
                tag.remove_date();
                tag.remove_key(ItemKey::Year);
            }
        },
        TagField::Track => match num {
            Some(n) => tag.set_track(n),
            None => tag.remove_track(),
        },
        TagField::TrackTotal => match num {
            Some(n) => tag.set_track_total(n),
            None => tag.remove_track_total(),
        },
        TagField::Disk => match num {
            Some(n) => tag.set_disk(n),
            None => tag.remove_disk(),
        },
        TagField::DiskTotal => match num {
            Some(n) => tag.set_disk_total(n),
            None => tag.remove_disk_total(),
        },
        TagField::Bpm => {
            tag.remove_key(ItemKey::Bpm);
            match num {
                Some(n) => {
                    tag.insert_text(ItemKey::IntegerBpm, n.to_string());
                }
                None => tag.remove_key(ItemKey::IntegerBpm),
            }
        }
        other => {
            if let Some(key) = other.item_key() {
                match value {
                    Some(v) => {
                        tag.insert_text(key, v.to_string());
                    }
                    None => tag.remove_key(key),
                }
            }
        }
    }
}

/// Valores actuales de todos los campos del archivo.
pub fn read_all(path: &Path) -> Result<Vec<(TagField, Option<String>)>> {
    let tagged = lofty::read_from_path(path)
        .with_context(|| format!("no se pudo leer {}", path.display()))?;
    let tag = tagged.primary_tag().or_else(|| tagged.first_tag());
    Ok(TagField::ALL
        .iter()
        .map(|f| (*f, tag.and_then(|t| get(t, *f))))
        .collect())
}

/// Carátula delantera actual (bytes), si hay.
pub fn read_cover(path: &Path) -> Option<Vec<u8>> {
    crate::tags::album_art(path).map(|a| a.data)
}

/// Qué hacer con la carátula.
#[derive(Debug, Clone, PartialEq)]
pub enum CoverEdit {
    Keep,
    Set(Vec<u8>),
    Remove,
}

/// Escribe los campos indicados (y la carátula) guardando una sola vez.
pub fn write(path: &Path, fields: &[(TagField, Option<String>)], cover: &CoverEdit) -> Result<()> {
    if fields.is_empty() && *cover == CoverEdit::Keep {
        return Ok(());
    }
    for (field, value) in fields {
        if let Some(v) = value {
            field.validate(v).map_err(|e| anyhow::anyhow!(e))?;
        }
    }
    let mut tagged = lofty::read_from_path(path)
        .with_context(|| format!("no se pudo abrir {}", path.display()))?;
    if tagged.primary_tag().is_none() {
        let tag_type = tagged.primary_tag_type();
        tagged.insert_tag(Tag::new(tag_type));
    }
    let tag = tagged
        .primary_tag_mut()
        .context("el formato no admite etiquetas editables")?;
    for (field, value) in fields {
        set(tag, *field, value.as_deref());
    }
    match cover {
        CoverEdit::Keep => {}
        CoverEdit::Remove => {
            tag.remove_picture_type(PictureType::CoverFront);
            while !tag.pictures().is_empty() {
                tag.remove_picture(0);
            }
        }
        CoverEdit::Set(bytes) => {
            let mut reader = Cursor::new(bytes.clone());
            let mut picture = Picture::from_reader(&mut reader)
                .map_err(|e| anyhow::anyhow!("la imagen no es válida: {e}"))?;
            picture.set_pic_type(PictureType::CoverFront);
            tag.remove_picture_type(PictureType::CoverFront);
            tag.push_picture(picture);
        }
    }
    tagged
        .save_to_path(path, WriteOptions::default())
        .with_context(|| format!("no se pudieron guardar las etiquetas de {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation() {
        assert!(TagField::Year.validate("1999").is_ok());
        assert!(TagField::Year.validate("99").is_err());
        assert!(TagField::Track.validate("x").is_err());
        assert!(TagField::Title.validate("lo que sea").is_ok());
        assert!(TagField::Bpm.validate("").is_ok());
    }
}
