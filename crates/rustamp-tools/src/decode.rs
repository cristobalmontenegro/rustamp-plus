//! Decodificación de audio en Rust puro (symphonia) para los análisis.
//!
//! Sustituye a `ffmpeg` como paso previo de BPM, LUFS y huellas: entrega el
//! audio en trozos de muestras `f32` entrelazadas.

use std::path::Path;

use anyhow::{Context, Result, bail};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, DecoderOptions};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

/// Formato del audio decodificado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamInfo {
    pub sample_rate: u32,
    pub channels: usize,
}

/// Decodifica `path` y llama a `on_chunk` con cada trozo (entrelazado).
/// `max_seconds` corta la lectura (las huellas solo usan los primeros 120 s).
/// `on_chunk` puede devolver `false` para parar antes.
pub fn decode_file(
    path: &Path,
    max_seconds: Option<f64>,
    mut on_chunk: impl FnMut(StreamInfo, &[f32]) -> bool,
) -> Result<StreamInfo> {
    let (source, hint) = rustamp_formats::open(path).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
    let mss = MediaSourceStream::new(source, Default::default());
    let probed = symphonia::default::get_probe()
        // Sin gapless, el retardo del codificador MP3/AAC (~1100 muestras de
        // silencio) pasaría a las copias convertidas.
        .format(&hint, mss, &FormatOptions { enable_gapless: true, ..Default::default() }, &MetadataOptions::default())
        .with_context(|| format!("formato no reconocido: {}", path.display()))?;
    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .context("el archivo no tiene pistas de audio")?;
    let track_id = track.id;
    let mut decoder = rustamp_formats::codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .context("códec no soportado")?;
    let mut info = StreamInfo {
        sample_rate: track.codec_params.sample_rate.unwrap_or(44_100),
        channels: track.codec_params.channels.map(|c| c.count()).unwrap_or(2).max(1),
    };
    let limit = max_seconds.map(|s| (s * info.sample_rate as f64) as u64);
    let mut frames_done = 0u64;
    let mut sample_buf: Option<SampleBuffer<f32>> = None;
    let mut decoded_any = false;
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SymError::ResetRequired) => break,
            Err(e) => {
                if decoded_any {
                    break; // final de archivo raro: lo leído vale
                }
                bail!("error leyendo {}: {e}", path.display());
            }
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymError::DecodeError(_)) => continue, // paquete dañado: seguir
            Err(e) => bail!("error decodificando {}: {e}", path.display()),
        };
        let spec = *decoded.spec();
        info = StreamInfo { sample_rate: spec.rate, channels: spec.channels.count().max(1) };
        let capacity = decoded.capacity() as u64;
        let buf = match sample_buf.as_mut() {
            Some(b) if b.capacity() >= decoded.capacity() => b,
            _ => sample_buf.insert(SampleBuffer::new(capacity, spec)),
        };
        buf.copy_interleaved_ref(decoded);
        let mut samples = buf.samples();
        if let Some(limit) = limit {
            let left = limit.saturating_sub(frames_done) as usize * info.channels;
            samples = &samples[..samples.len().min(left)];
        }
        if samples.is_empty() {
            // El primer paquete de Vorbis/Opus no da muestras: seguir.
            if limit.is_some_and(|l| frames_done >= l) {
                break;
            }
            continue;
        }
        decoded_any = true;
        frames_done += (samples.len() / info.channels) as u64;
        if !on_chunk(info, samples) {
            break;
        }
        if limit.is_some_and(|l| frames_done >= l) {
            break;
        }
    }
    if !decoded_any {
        bail!("no se pudo decodificar audio de {}", path.display());
    }
    Ok(info)
}

/// Decodifica a mono a la frecuencia original (para BPM).
pub fn decode_mono(path: &Path, max_seconds: Option<f64>) -> Result<(Vec<f32>, u32)> {
    let mut out = Vec::new();
    let info = decode_file(path, max_seconds, |info, chunk| {
        let ch = info.channels;
        out.extend(chunk.chunks(ch).map(|f| f.iter().sum::<f32>() / ch as f32));
        true
    })?;
    Ok((out, info.sample_rate))
}
