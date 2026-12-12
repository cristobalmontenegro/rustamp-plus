//! Conversión de formato sin instalar nada: cualquier audio que se pueda leer →
//! FLAC (`flacenc`), WAV (`hound`), MP3 (LAME, vía `mp3lame-encoder`, que lo
//! compila dentro del programa), Ogg Vorbis (`vorbis_rs`, aoTuV) u Opus
//! (`opus-rs`, en Rust puro, empaquetado en Ogg aquí).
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
    Mp3V0,
    Mp3V2,
    Mp3Cbr320,
    Mp3Cbr192,
    OggQ6,
    OggQ8,
    Opus128,
    Opus192,
}

/// Familia de formato (primera fila del selector).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConvertFormat {
    Flac,
    Wav,
    Mp3,
    Ogg,
    Opus,
}

impl ConvertFormat {
    /// Formatos que ofrece esta compilación (MP3 solo con la feature "mp3").
    pub const ALL: &'static [ConvertFormat] = if cfg!(feature = "mp3") {
        &[ConvertFormat::Flac, ConvertFormat::Wav, ConvertFormat::Mp3, ConvertFormat::Ogg, ConvertFormat::Opus]
    } else {
        &[ConvertFormat::Flac, ConvertFormat::Wav, ConvertFormat::Ogg, ConvertFormat::Opus]
    };
    pub fn label(self) -> &'static str {
        match self {
            ConvertFormat::Flac => "FLAC",
            ConvertFormat::Wav => "WAV",
            ConvertFormat::Mp3 => "MP3",
            ConvertFormat::Ogg => "OGG",
            ConvertFormat::Opus => "Opus",
        }
    }
    /// Calidades disponibles (la primera es la recomendada).
    pub fn presets(self) -> &'static [ConvertTarget] {
        match self {
            ConvertFormat::Flac => &[ConvertTarget::Flac],
            ConvertFormat::Wav => &[ConvertTarget::Wav],
            ConvertFormat::Mp3 => &[ConvertTarget::Mp3V0, ConvertTarget::Mp3V2, ConvertTarget::Mp3Cbr320, ConvertTarget::Mp3Cbr192],
            ConvertFormat::Ogg => &[ConvertTarget::OggQ6, ConvertTarget::OggQ8],
            ConvertFormat::Opus => &[ConvertTarget::Opus128, ConvertTarget::Opus192],
        }
    }
}

impl ConvertTarget {
    pub const ALL: [ConvertTarget; 10] = [
        ConvertTarget::Flac,
        ConvertTarget::Wav,
        ConvertTarget::Mp3V0,
        ConvertTarget::Mp3V2,
        ConvertTarget::Mp3Cbr320,
        ConvertTarget::Mp3Cbr192,
        ConvertTarget::OggQ6,
        ConvertTarget::OggQ8,
        ConvertTarget::Opus128,
        ConvertTarget::Opus192,
    ];
    pub fn format(self) -> ConvertFormat {
        match self {
            ConvertTarget::Flac => ConvertFormat::Flac,
            ConvertTarget::Wav => ConvertFormat::Wav,
            ConvertTarget::Mp3V0 | ConvertTarget::Mp3V2 | ConvertTarget::Mp3Cbr320 | ConvertTarget::Mp3Cbr192 => {
                ConvertFormat::Mp3
            }
            ConvertTarget::OggQ6 | ConvertTarget::OggQ8 => ConvertFormat::Ogg,
            ConvertTarget::Opus128 | ConvertTarget::Opus192 => ConvertFormat::Opus,
        }
    }
    pub fn ext(self) -> &'static str {
        match self.format() {
            ConvertFormat::Flac => "flac",
            ConvertFormat::Wav => "wav",
            ConvertFormat::Mp3 => "mp3",
            ConvertFormat::Ogg => "ogg",
            ConvertFormat::Opus => "opus",
        }
    }
    /// Nombre corto de la calidad.
    pub fn preset_label(self) -> &'static str {
        match self {
            ConvertTarget::Flac => "Sin pérdida",
            ConvertTarget::Wav => "Sin comprimir",
            ConvertTarget::Mp3V0 => "V0 (~245 kbps)",
            ConvertTarget::Mp3V2 => "V2 (~190 kbps)",
            ConvertTarget::Mp3Cbr320 => "CBR 320",
            ConvertTarget::Mp3Cbr192 => "CBR 192",
            ConvertTarget::OggQ6 => "q6 (~192 kbps)",
            ConvertTarget::OggQ8 => "q8 (~256 kbps)",
            ConvertTarget::Opus128 => "128 kbps",
            ConvertTarget::Opus192 => "192 kbps",
        }
    }
    pub fn label(self) -> String {
        format!("{} {}", self.format().label(), self.preset_label())
    }
    pub fn lossy(self) -> bool {
        !matches!(self, ConvertTarget::Flac | ConvertTarget::Wav)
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
    if target.lossy() {
        return convert_lossy(from, to, target, progress);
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
        _ => write_flac(&part, &samples, info.channels, info.sample_rate, bits),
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
    copy_tags(from, to);
    Ok(())
}

/// Etiquetas y carátula (si el formato las admite).
fn copy_tags(from: &Path, to: &Path) {
    let fields: Vec<_> = tagfields::read_all(from)
        .unwrap_or_default()
        .into_iter()
        .filter(|(_, v)| v.is_some())
        .collect();
    let cover = tagfields::read_cover(from).map(CoverEdit::Set).unwrap_or(CoverEdit::Keep);
    if let Err(e) = tagfields::write(to, &fields, &cover) {
        tracing_warn(&format!("etiquetas no copiadas a {}: {e:#}", to.display()));
    }
}

/// Audio decodificado en f32 intercalado.
struct Pcm {
    samples: Vec<f32>,
    channels: usize,
    rate: u32,
}

impl Pcm {
    /// Más de 2 canales → estéreo (los codificadores con pérdida usan 1–2).
    fn to_stereo_max(mut self) -> Pcm {
        if self.channels <= 2 {
            return self;
        }
        let ch = self.channels;
        self.samples = self
            .samples
            .chunks(ch)
            .flat_map(|f| {
                let l: f32 = f.iter().step_by(2).sum::<f32>() / f.len().div_ceil(2) as f32;
                let r: f32 = f.iter().skip(1).step_by(2).sum::<f32>() / (f.len() / 2).max(1) as f32;
                [l, r]
            })
            .collect();
        self.channels = 2;
        self
    }
}

fn decode_f32(from: &Path, progress: &Progress) -> Result<Pcm> {
    let mut samples: Vec<f32> = Vec::new();
    let mut cancelled = false;
    let info = crate::decode::decode_file(from, None, |_, chunk| {
        samples.extend_from_slice(chunk);
        if progress.is_cancelled() {
            cancelled = true;
            return false;
        }
        true
    })?;
    if cancelled {
        bail!("cancelado");
    }
    Ok(Pcm { samples, channels: info.channels.max(1), rate: info.sample_rate })
}

fn convert_lossy(from: &Path, to: &Path, target: ConvertTarget, progress: &Progress) -> Result<()> {
    let pcm = decode_f32(from, progress)?.to_stereo_max();
    let part = part_path(to);
    let _ = fs::remove_file(&part);
    let bytes = match target.format() {
        ConvertFormat::Mp3 => encode_mp3(&pcm, target),
        ConvertFormat::Ogg => encode_vorbis(&pcm, target),
        ConvertFormat::Opus => encode_opus(&pcm, target),
        _ => unreachable!("sin pérdida va por otro camino"),
    }?;
    fs::write(&part, bytes).with_context(|| format!("no se pudo escribir {}", part.display()))?;
    if to.exists() {
        let _ = fs::remove_file(&part);
        bail!("{} apareció mientras se convertía: no se sobrescribe", to.display());
    }
    fs::rename(&part, to).with_context(|| format!("no se pudo crear {}", to.display()))?;
    copy_tags(from, to);
    Ok(())
}

#[cfg(not(feature = "mp3"))]
fn encode_mp3(_pcm: &Pcm, _target: ConvertTarget) -> Result<Vec<u8>> {
    bail!("esta compilación de RustAMP+ no incluye el codificador MP3 (LAME)")
}

#[cfg(feature = "mp3")]
fn encode_mp3(pcm: &Pcm, target: ConvertTarget) -> Result<Vec<u8>> {
    use mp3lame_encoder::{Bitrate, Builder, FlushNoGap, InterleavedPcm, MonoPcm, Quality, VbrMode};
    let err = |what: &str| anyhow::anyhow!("MP3: no se pudo configurar {what}");
    let mut b = Builder::new().ok_or_else(|| err("LAME"))?;
    b.set_num_channels(pcm.channels as u8).map_err(|_| err("los canales"))?;
    b.set_sample_rate(pcm.rate).map_err(|_| err("la frecuencia"))?;
    if pcm.rate > 48_000 {
        b.set_output_sample_rate(std::num::NonZeroU32::new(48_000)).map_err(|_| err("la frecuencia de salida"))?;
    }
    b.set_quality(Quality::Best).map_err(|_| err("la calidad"))?;
    match target {
        ConvertTarget::Mp3V0 | ConvertTarget::Mp3V2 => {
            b.set_vbr_mode(VbrMode::Mtrh).map_err(|_| err("VBR"))?;
            let q = if target == ConvertTarget::Mp3V0 { Quality::Best } else { Quality::NearBest };
            b.set_vbr_quality(q).map_err(|_| err("la calidad VBR"))?;
            b.set_to_write_vbr_tag(true).map_err(|_| err("la cabecera VBR"))?;
        }
        _ => {
            b.set_vbr_mode(VbrMode::Off).map_err(|_| err("CBR"))?;
            let br = if target == ConvertTarget::Mp3Cbr320 { Bitrate::Kbps320 } else { Bitrate::Kbps192 };
            b.set_brate(br).map_err(|_| err("el bitrate"))?;
            b.set_to_write_vbr_tag(false).map_err(|_| err("la cabecera"))?;
        }
    }
    let mut enc = b.build().map_err(|e| anyhow::anyhow!("MP3: {e:?}"))?;
    let mut out: Vec<u8> = Vec::new();
    let block = 1152 * 16;
    for chunk in pcm.samples.chunks(block * pcm.channels) {
        out.reserve(mp3lame_encoder::max_required_buffer_size(chunk.len() / pcm.channels));
        if pcm.channels == 1 {
            enc.encode_to_vec(MonoPcm(chunk), &mut out)
        } else {
            enc.encode_to_vec(InterleavedPcm(chunk), &mut out)
        }
        .map_err(|e| anyhow::anyhow!("MP3: {e:?}"))?;
    }
    out.reserve(7200);
    enc.flush_to_vec::<FlushNoGap>(&mut out).map_err(|e| anyhow::anyhow!("MP3: {e:?}"))?;
    // Cabecera Xing/LAME real sobre la provisional del primer frame (duración y seek exactos).
    let mut tag = Vec::new();
    if enc.lame_tag_size() > 0 && enc.lame_tag_encode_to_vec(&mut tag).is_some() {
        let start = enc.id3v2_tag_size();
        if start + tag.len() <= out.len() {
            out[start..start + tag.len()].copy_from_slice(&tag);
        }
    }
    Ok(out)
}

fn encode_vorbis(pcm: &Pcm, target: ConvertTarget) -> Result<Vec<u8>> {
    use std::num::{NonZeroU32, NonZeroU8};
    use vorbis_rs::{VorbisBitrateManagementStrategy, VorbisEncoderBuilder};
    let q = if target == ConvertTarget::OggQ8 { 0.8 } else { 0.6 };
    let rate = NonZeroU32::new(pcm.rate).context("frecuencia 0")?;
    let ch = NonZeroU8::new(pcm.channels as u8).context("sin canales")?;
    let serial = (pcm.samples.len() as u32 ^ 0x5275_5374) as i32;
    let mut builder = VorbisEncoderBuilder::new_with_serial(rate, ch, Vec::new(), serial);
    builder.bitrate_management_strategy(VorbisBitrateManagementStrategy::QualityVbr { target_quality: q });
    let mut enc = builder.build().map_err(|e| anyhow::anyhow!("Vorbis: {e}"))?;
    let n = pcm.channels;
    for chunk in pcm.samples.chunks(4096 * n) {
        let planar: Vec<Vec<f32>> = (0..n).map(|c| chunk.iter().skip(c).step_by(n).copied().collect()).collect();
        enc.encode_audio_block(&planar).map_err(|e| anyhow::anyhow!("Vorbis: {e}"))?;
    }
    enc.finish().map_err(|e| anyhow::anyhow!("Vorbis: {e}"))
}

/// Opus siempre va a 48 kHz.
fn resample_48k(pcm: &Pcm) -> Result<Vec<f32>> {
    use rubato::{FftFixedIn, Resampler};
    if pcm.rate == 48_000 {
        return Ok(pcm.samples.clone());
    }
    let n = pcm.channels;
    let chunk = 1024;
    let mut rs = FftFixedIn::<f32>::new(pcm.rate as usize, 48_000, chunk, 2, n)
        .map_err(|e| anyhow::anyhow!("remuestreo: {e}"))?;
    let planar: Vec<Vec<f32>> = (0..n).map(|c| pcm.samples.iter().skip(c).step_by(n).copied().collect()).collect();
    let frames = planar[0].len();
    let mut out: Vec<Vec<f32>> = vec![Vec::new(); n];
    let mut pos = 0;
    while pos + rs.input_frames_next() <= frames {
        let need = rs.input_frames_next();
        let block: Vec<&[f32]> = planar.iter().map(|c| &c[pos..pos + need]).collect();
        let r = rs.process(&block, None).map_err(|e| anyhow::anyhow!("remuestreo: {e}"))?;
        for (o, c) in out.iter_mut().zip(r) {
            o.extend(c);
        }
        pos += need;
    }
    let rest: Vec<&[f32]> = planar.iter().map(|c| &c[pos..]).collect();
    let r = rs.process_partial(Some(&rest), None).map_err(|e| anyhow::anyhow!("remuestreo: {e}"))?;
    for (o, c) in out.iter_mut().zip(r) {
        o.extend(c);
    }
    // Vaciar lo que queda dentro del remuestreador y quitar su retardo.
    let r = rs.process_partial::<&[f32]>(None, None).map_err(|e| anyhow::anyhow!("remuestreo: {e}"))?;
    for (o, c) in out.iter_mut().zip(r) {
        o.extend(c);
    }
    let delay = rs.output_delay();
    let want = (frames as u64 * 48_000 / pcm.rate as u64) as usize;
    let mut inter = Vec::with_capacity(want * n);
    for i in delay..(delay + want).min(out[0].len()) {
        for c in &out {
            inter.push(c[i]);
        }
    }
    Ok(inter)
}

fn encode_opus(pcm: &Pcm, target: ConvertTarget) -> Result<Vec<u8>> {
    use ogg::writing::{PacketWriteEndInfo, PacketWriter};
    let n = pcm.channels;
    let samples = resample_48k(pcm)?;
    let mut enc = opus_rs::OpusEncoder::new(48_000, n, opus_rs::Application::Audio)
        .map_err(|e| anyhow::anyhow!("Opus: {e}"))?;
    enc.bitrate_bps = if target == ConvertTarget::Opus192 { 192_000 } else { 128_000 };
    enc.set_signal(opus_rs::Signal::Music);
    let pre_skip = enc.lookahead() as u16;
    let serial = 0x5241_4d50u32 ^ samples.len() as u32;
    let mut w = PacketWriter::new(Vec::new());
    let mut head = Vec::with_capacity(19);
    head.extend_from_slice(b"OpusHead");
    head.push(1);
    head.push(n as u8);
    head.extend_from_slice(&pre_skip.to_le_bytes());
    head.extend_from_slice(&pcm.rate.to_le_bytes());
    head.extend_from_slice(&0i16.to_le_bytes());
    head.push(0);
    w.write_packet(head, serial, PacketWriteEndInfo::EndPage, 0)?;
    let vendor = concat!("RustAMP+ ", env!("CARGO_PKG_VERSION"), " (opus-rs)");
    let mut tags = Vec::new();
    tags.extend_from_slice(b"OpusTags");
    tags.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
    tags.extend_from_slice(vendor.as_bytes());
    tags.extend_from_slice(&0u32.to_le_bytes());
    w.write_packet(tags, serial, PacketWriteEndInfo::EndPage, 0)?;
    const FRAME: usize = 960; // 20 ms
    let total = samples.len() / n;
    let frames = total.div_ceil(FRAME).max(1);
    let mut buf = vec![0u8; 4000];
    let mut frame = vec![0f32; FRAME * n];
    for i in 0..frames {
        let start = i * FRAME * n;
        let end = ((i + 1) * FRAME * n).min(samples.len());
        frame.fill(0.0);
        frame[..end - start].copy_from_slice(&samples[start..end]);
        let len = enc.encode(&frame, FRAME, &mut buf).map_err(|e| anyhow::anyhow!("Opus: {e}"))?;
        let last = i + 1 == frames;
        let granule = if last { pre_skip as u64 + total as u64 } else { pre_skip as u64 + ((i + 1) * FRAME) as u64 };
        let info = if last {
            PacketWriteEndInfo::EndStream
        } else if (i + 1) % 50 == 0 {
            PacketWriteEndInfo::EndPage
        } else {
            PacketWriteEndInfo::NormalPacket
        };
        w.write_packet(buf[..len].to_vec(), serial, info, granule)?;
    }
    Ok(w.into_inner())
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

    fn tone_wav(path: &Path, rate: u32, secs: u32) {
        let spec = hound::WavSpec { channels: 2, sample_rate: rate, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut w = hound::WavWriter::create(path, spec).unwrap();
        for i in 0..rate * secs {
            let v = ((i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 12000.0) as i16;
            w.write_sample(v).unwrap();
            w.write_sample(v).unwrap();
        }
        w.finalize().unwrap();
    }

    #[test]
    fn lossy_round_trips_keep_length_pitch_and_tags() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("t.wav");
        tone_wav(&src, 44_100, 2);
        tagfields::write(&src, &[(tagfields::TagField::Title, Some("Tono".into()))], &CoverEdit::Keep).unwrap();
        for target in [
            ConvertTarget::Mp3V0,
            ConvertTarget::Mp3V2,
            ConvertTarget::Mp3Cbr320,
            ConvertTarget::Mp3Cbr192,
            ConvertTarget::OggQ6,
            ConvertTarget::OggQ8,
            ConvertTarget::Opus128,
            ConvertTarget::Opus192,
        ]
        .into_iter()
        .filter(|t| cfg!(feature = "mp3") || t.format() != ConvertFormat::Mp3)
        {
            let out = dir.path().join(format!("t-{target:?}.{}", target.ext()));
            convert_file(&src, &out, target, &Progress::default()).unwrap_or_else(|e| panic!("{target:?}: {e:#}"));
            if let Ok(d) = std::env::var("KEEP_CONVERTED") {
                let _ = fs::copy(&out, Path::new(&d).join(out.file_name().unwrap()));
            }
            let mut mono = Vec::new();
            let info = crate::decode::decode_file(&out, None, |i, c| {
                mono.extend(c.chunks(i.channels).map(|f| f[0]));
                true
            })
            .unwrap_or_else(|e| panic!("{target:?} no se lee: {e:#}"));
            let secs = mono.len() as f64 / info.sample_rate as f64;
            assert!((secs - 2.0).abs() < 0.08, "{target:?}: {secs} s");
            let mid = &mono[mono.len() / 4..mono.len() * 3 / 4];
            let rms = (mid.iter().map(|x| x * x).sum::<f32>() / mid.len() as f32).sqrt();
            assert!((0.2..0.32).contains(&rms), "{target:?}: rms {rms}");
            let ups = mid.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count() as f64;
            let hz = ups / (mid.len() as f64 / info.sample_rate as f64);
            assert!((435.0..445.0).contains(&hz), "{target:?}: {hz} Hz");
            let tags = tagfields::read_all(&out).unwrap();
            assert!(tags.contains(&(tagfields::TagField::Title, Some("Tono".into()))), "{target:?}: etiquetas");
            // Nunca sobrescribe.
            assert!(convert_file(&src, &out, target, &Progress::default()).is_err());
        }
    }
}
