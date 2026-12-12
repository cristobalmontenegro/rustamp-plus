//! Conversión de formato en Rust puro: cualquier audio que se pueda leer →
//! FLAC (sin pérdida, `flacenc`) o WAV (`hound`).
//!
//! Nunca sobrescribe: escribe primero un `.part` y solo lo renombra al final
//! si el destino sigue sin existir. Copia las etiquetas y la carátula.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use lofty::prelude::*;
use serde::{Deserialize, Serialize};

use crate::commands::Progress;
use crate::tagfields::{self, CoverEdit};

/// Formato de destino.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ConvertTarget {
    #[default]
    Flac,
    Wav,
}

impl ConvertTarget {
    pub const ALL: [ConvertTarget; 2] = [ConvertTarget::Flac, ConvertTarget::Wav];
    pub fn ext(self) -> &'static str {
        match self {
            ConvertTarget::Flac => "flac",
            ConvertTarget::Wav => "wav",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            ConvertTarget::Flac => "FLAC (sin pérdida, comprimido)",
            ConvertTarget::Wav => "WAV (sin comprimir)",
        }
    }
}

/// Formatos con pérdida: convertirlos a FLAC/WAV no mejora el sonido.
pub fn is_lossy(path: &Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    matches!(ext.as_str(), "mp3" | "ogg" | "oga" | "opus" | "m4a" | "mp4" | "aac" | "wma")
}

/// Convierte `from` en `to`. Falla (sin tocar nada) si `to` ya existe.
pub fn convert_file(from: &Path, to: &Path, target: ConvertTarget, progress: &Progress) -> Result<()> {
    if to.exists() {
        bail!("{} ya existe: no se sobrescribe", to.display());
    }
    let bits: u32 = lofty::read_from_path(from)
        .ok()
        .and_then(|f| f.properties().bit_depth())
        .map(|b| if b >= 24 { 24 } else { 16 })
        .unwrap_or(16);
    let mut samples: Vec<i32> = Vec::new();
    let max = ((1i64 << (bits - 1)) - 1) as f32;
    let mut cancelled = false;
    let info = crate::decode::decode_file(from, None, |_, chunk| {
        samples.extend(chunk.iter().map(|v| (v.clamp(-1.0, 1.0) * max).round() as i32));
        if progress.is_cancelled() {
            cancelled = true;
            return false;
        }
        true
    })?;
    if cancelled {
        bail!("cancelado");
    }
    if info.channels > 8 {
        bail!("{} canales: no soportado", info.channels);
    }
    let part = part_path(to);
    let _ = fs::remove_file(&part);
    let written = match target {
        ConvertTarget::Wav => write_wav(&part, &samples, info.channels, info.sample_rate, bits),
        ConvertTarget::Flac => write_flac(&part, &samples, info.channels, info.sample_rate, bits),
    };
    if let Err(e) = written {
        let _ = fs::remove_file(&part);
        return Err(e);
    }
    if to.exists() {
        let _ = fs::remove_file(&part);
        bail!("{} apareció mientras se convertía: no se sobrescribe", to.display());
    }
    fs::rename(&part, to).with_context(|| format!("no se pudo crear {}", to.display()))?;
    // Etiquetas y carátula (si el formato las admite).
    let fields: Vec<_> = tagfields::read_all(from)
        .unwrap_or_default()
        .into_iter()
        .filter(|(_, v)| v.is_some())
        .collect();
    let cover = tagfields::read_cover(from).map(CoverEdit::Set).unwrap_or(CoverEdit::Keep);
    if let Err(e) = tagfields::write(to, &fields, &cover) {
        tracing_warn(&format!("etiquetas no copiadas a {}: {e:#}", to.display()));
    }
    Ok(())
}

fn tracing_warn(msg: &str) {
    eprintln!("[convert] {msg}");
}

fn part_path(to: &Path) -> PathBuf {
    let mut name = to.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".part");
    to.with_file_name(name)
}

fn write_wav(path: &Path, samples: &[i32], channels: usize, rate: u32, bits: u32) -> Result<()> {
    let spec = hound::WavSpec {
        channels: channels as u16,
        sample_rate: rate,
        bits_per_sample: bits as u16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec).context("no se pudo crear el WAV")?;
    for s in samples {
        w.write_sample(*s)?;
    }
    w.finalize()?;
    Ok(())
}

fn write_flac(path: &Path, samples: &[i32], channels: usize, rate: u32, bits: u32) -> Result<()> {
    use flacenc::component::BitRepr;
    use flacenc::error::Verify;
    let config = flacenc::config::Encoder::default()
        .into_verified()
        .map_err(|e| anyhow::anyhow!("configuración FLAC: {e:?}"))?;
    let source = flacenc::source::MemSource::from_samples(samples, channels, bits as usize, rate as usize);
    let stream = flacenc::encode_with_fixed_block_size(&config, source, config.block_size)
        .map_err(|e| anyhow::anyhow!("error codificando FLAC: {e:?}"))?;
    let mut sink = flacenc::bitsink::ByteSink::new();
    stream.write(&mut sink).map_err(|e| anyhow::anyhow!("error escribiendo FLAC: {e:?}"))?;
    let mut bytes = sink.as_slice().to_vec();
    // STREAMINFO: el tamaño mínimo de bloque no cuenta el último (más
    // corto). flacenc lo incluye y algunos lectores (symphonia, `flac -t`)
    // se quejan; con bloque fijo, mínimo = máximo.
    if bytes.len() > 12 && &bytes[0..4] == b"fLaC" {
        let max = [bytes[10], bytes[11]];
        bytes[8..10].copy_from_slice(&max);
    }
    fs::write(path, bytes).context("no se pudo escribir el FLAC")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine_wav(path: &Path) {
        let spec = hound::WavSpec { channels: 2, sample_rate: 8000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut w = hound::WavWriter::create(path, spec).unwrap();
        for i in 0..8000 {
            let v = ((i as f32 * 0.05).sin() * 10000.0) as i16;
            w.write_sample(v).unwrap();
            w.write_sample(-v).unwrap();
        }
        w.finalize().unwrap();
    }

    #[test]
    fn wav_to_flac_is_lossless_and_keeps_tags_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("a.wav");
        sine_wav(&src);
        tagfields::write(
            &src,
            &[(tagfields::TagField::Artist, Some("Test".into())), (tagfields::TagField::Title, Some("Sine".into()))],
            &CoverEdit::Keep,
        )
        .unwrap();
        let out = dir.path().join("a.flac");
        convert_file(&src, &out, ConvertTarget::Flac, &Progress::default()).unwrap();
        // Mismo audio, muestra a muestra.
        let mut a = Vec::new();
        crate::decode::decode_file(&src, None, |_, c| {
            a.extend_from_slice(c);
            true
        })
        .unwrap();
        let mut b = Vec::new();
        crate::decode::decode_file(&out, None, |_, c| {
            b.extend_from_slice(c);
            true
        })
        .unwrap();
        assert_eq!(a.len(), b.len());
        assert!(a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-6));
        let tags = tagfields::read_all(&out).unwrap();
        assert!(tags.contains(&(tagfields::TagField::Artist, Some("Test".into()))));
        // Nunca sobrescribe.
        let before = fs::metadata(&out).unwrap().len();
        assert!(convert_file(&src, &out, ConvertTarget::Flac, &Progress::default()).is_err());
        assert_eq!(fs::metadata(&out).unwrap().len(), before);
        assert!(!part_path(&out).exists());
        // Y a WAV.
        let wav = dir.path().join("b.wav");
        convert_file(&out, &wav, ConvertTarget::Wav, &Progress::default()).unwrap();
        assert!(wav.exists());
    }
}
