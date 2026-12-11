use std::path::Path;

use lofty::file::TaggedFileExt;
use lofty::probe::Probe;
use lofty::tag::Accessor;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum MetadataError {
    #[error("failed to read metadata: {0}")]
    Read(String),
}

pub fn read_title(path: &Path) -> Result<String, MetadataError> {
    let tagged = Probe::open(path)
        .map_err(|e| MetadataError::Read(e.to_string()))?
        .guess_file_type()
        .map_err(|e| MetadataError::Read(e.to_string()))?
        .read()
        .map_err(|e| MetadataError::Read(e.to_string()))?;

    if let Some(tag) = tagged.primary_tag() {
        if let Some(title) = tag.title() {
            return Ok(title.to_string());
        }
        if let Some(artist) = tag.artist() {
            return Ok(artist.to_string());
        }
    }

    Ok(path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Unknown")
        .to_string())
}

pub fn format_display_title(path: &Path, title: &str) -> String {
    if title.is_empty() {
        path.file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("Unknown")
            .to_string()
    } else {
        title.to_string()
    }
}
