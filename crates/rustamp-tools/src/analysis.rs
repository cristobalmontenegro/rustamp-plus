//! Análisis completo de una pista en una sola pasada de decodificación
//! (Rust puro): tempo, volumen (EBU R128), picos, RMS, rango dinámico,
//! ganancia tipo ReplayGain, tonalidad, silencios, recortes y salud del
//! archivo, más los datos técnicos del flujo (códec, frecuencia, bits…).

use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, DecoderOptions};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

/// Versión del análisis completo (cambia si cambia el cálculo).
pub const FULL_ANALYSIS_VERSION: u32 = 1;

/// Resultado del análisis completo.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FullAnalysis {
    pub version: u32,
    // --- Flujo / archivo ---
    pub codec: String,
    pub container: String,
    pub sample_rate: u32,
    pub channels: u32,
    pub bits_per_sample: Option<u32>,
    pub duration_s: f64,
    pub file_size: u64,
    /// Bitrate medio (kbps) = tamaño / duración.
    pub bitrate_kbps: Option<u32>,
    // --- Tempo y tono ---
    pub bpm: Option<f64>,
    /// 0–1: claridad del pulso.
    pub bpm_confidence: Option<f64>,
    /// Tonalidad estimada, p. ej. "A minor".
    pub key: Option<String>,
    /// Notación Camelot (DJ), p. ej. "8A".
    pub camelot: Option<String>,
    /// 0–1: cuánto se parece el perfil de notas al de la tonalidad.
    pub key_confidence: Option<f64>,
    // --- Volumen ---
    pub lufs: Option<f64>,
    /// Rango de sonoridad (LU).
    pub lra: Option<f64>,
    /// Pico verdadero (dBTP).
    pub true_peak_db: Option<f64>,
    /// Pico de muestra (dBFS).
    pub sample_peak_db: Option<f64>,
    /// RMS de toda la pista (dBFS).
    pub rms_db: Option<f64>,
    /// Factor de cresta (pico − RMS, dB).
    pub crest_db: Option<f64>,
    /// Rango dinámico al estilo "DR" (pico − RMS del 20 % más fuerte, dB).
    pub dynamic_range_db: Option<f64>,
    /// Ganancia de pista tipo ReplayGain 2.0 (−18 LUFS de referencia).
    pub replaygain_db: Option<f64>,
    // --- Estado ---
    /// Silencio al principio y al final (s, por debajo de −60 dBFS).
    pub silence_start_s: f64,
    pub silence_end_s: f64,
    /// Tramos recortados (3+ muestras seguidas a fondo de escala).
    pub clipping_events: u32,
    /// Paquetes que no se pudieron decodificar.
    pub decode_errors: u32,
    /// El archivo terminó antes de lo que anunciaba su cabecera.
    pub truncated: bool,
    // --- Rejilla de beats (modo DJ) ---
    /// Versión de la rejilla (0 = no calculada; ver `beats::BEAT_VERSION`).
    pub beat_version: u32,
    /// Pulsos en ms desde el inicio de la pista.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub beats_ms: Vec<u32>,
    /// Índice (0–3) del primer pulso que es tiempo fuerte.
    pub downbeat: u8,
    /// 0–1: fiabilidad de la rejilla.
    pub beat_confidence: Option<f64>,
    /// Entrada de mezcla automática (s): primer tiempo fuerte con música.
    pub mix_in_s: Option<f64>,
    /// Salida automática (s): la mezcla debe haber terminado aquí.
    pub mix_out_s: Option<f64>,
    /// Forma de onda resumida para Track Info: pico 0–255 cada
    /// `1 / WAVE_PER_S` s.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub wave: Vec<u8>,
}

/// Puntos por segundo de `FullAnalysis::wave`.
pub const WAVE_PER_S: f64 = 8.0;

/// Picos de `mono` (a `rate` Hz) en tramos de 1/`WAVE_PER_S` s, 0–255
/// (lineal: se ven las partes suaves y los cortes).
fn wave_summary(mono: &[f32], rate: f64) -> Vec<u8> {
    let step = ((rate / WAVE_PER_S).round() as usize).max(1);
    let peaks: Vec<f32> = mono.chunks(step).map(|c| c.iter().fold(0.0f32, |m, v| m.max(v.abs()))).collect();
    let top = peaks.iter().copied().fold(1e-6f32, f32::max);
    peaks.iter().map(|p| ((p / top) * 255.0).round() as u8).collect()
}

impl FullAnalysis {
    pub fn apply_beat_grid(&mut self, grid: &crate::beats::BeatGrid) {
        self.beat_version = crate::beats::BEAT_VERSION;
        self.beats_ms = grid.beats.iter().map(|b| (b.max(0.0) * 1000.0).round() as u32).collect();
        self.downbeat = grid.downbeat as u8;
        self.beat_confidence = Some(round2(grid.confidence));
        self.mix_in_s = grid.mix_in_s.map(|v| (v * 1000.0).round() / 1000.0);
        self.mix_out_s = grid.mix_out_s.map(|v| (v * 1000.0).round() / 1000.0);
    }

    /// Resumen del estado del archivo en una palabra o frase corta.
    /// ¿Tiene rejilla de beats al día?
    pub fn has_beat_grid(&self) -> bool {
        self.beat_version == crate::beats::BEAT_VERSION && self.beats_ms.len() >= 8 && !self.wave.is_empty()
    }

    /// Pulsos en segundos.
    pub fn beats_s(&self) -> Vec<f64> {
        self.beats_ms.iter().map(|&ms| ms as f64 / 1000.0).collect()
    }

    pub fn status(&self) -> String {
        let mut issues = Vec::new();
        if self.decode_errors > 0 {
            issues.push(format!("{} decode errors", self.decode_errors));
        }
        if self.truncated {
            issues.push("truncated".into());
        }
        if self.clipping_events > 0 {
            issues.push(format!("clipping ({})", self.clipping_events));
        }
        if issues.is_empty() {
            "OK".into()
        } else {
            issues.join(", ")
        }
    }
}

const SILENCE_THRESHOLD: f32 = 0.001; // −60 dBFS
const CLIP_LEVEL: f32 = 0.999;
/// Frecuencia de trabajo de tempo y tonalidad.
const WORK_RATE: f64 = 11_025.0;

/// Analiza `path` completo. Tarda lo que una decodificación (≈0.5–1 s por
/// pista de 4 min en un núcleo).
pub fn analyze_full(path: &Path) -> Result<FullAnalysis> {
    use ebur128::{EbuR128, Mode};

    let file_size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let (source, hint) = rustamp_formats::open(path).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
    let mss = MediaSourceStream::new(source, Default::default());
    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
        .with_context(|| format!("formato no reconocido: {}", path.display()))?;
    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .context("el archivo no tiene pistas de audio")?;
    let track_id = track.id;
    let params = track.codec_params.clone();
    let codec = rustamp_formats::codecs()
        .get_codec(params.codec)
        .map(|d| d.short_name.to_ascii_uppercase())
        .unwrap_or_else(|| "?".into());
    let declared_frames = params.n_frames;
    let mut decoder = rustamp_formats::codecs()
        .make(&params, &DecoderOptions::default())
        .context("códec no soportado")?;

    let mut out = FullAnalysis {
        version: FULL_ANALYSIS_VERSION,
        codec,
        container: ext.to_ascii_uppercase(),
        sample_rate: params.sample_rate.unwrap_or(0),
        channels: params.channels.map(|c| c.count() as u32).unwrap_or(0),
        bits_per_sample: params.bits_per_sample,
        file_size,
        ..Default::default()
    };

    let mut meter: Option<EbuR128> = None;
    let mut sample_buf: Option<SampleBuffer<f32>> = None;
    let mut frames: u64 = 0;
    let mut first_sound: Option<u64> = None;
    let mut last_sound: u64 = 0;
    let mut peak: f32 = 0.0;
    let mut sum_sq: f64 = 0.0;
    let mut clip_run = 0u32;
    // Bloques de 3 s para el rango dinámico: (rms², pico).
    let mut blocks: Vec<(f64, f32)> = Vec::new();
    let mut block_sq = 0.0f64;
    let mut block_peak = 0.0f32;
    let mut block_frames = 0u64;
    // Mono a ~11 kHz para tempo y tonalidad.
    let mut mono: Vec<f32> = Vec::new();
    let mut acc = 0.0f32;
    let mut acc_n = 0usize;
    let mut factor = 1usize;
    let mut rate = 44_100u32;
    let mut channels = 2usize;
    let mut decoded_any = false;

    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SymError::ResetRequired) => break,
            Err(e) => {
                if decoded_any {
                    out.decode_errors += 1;
                    break;
                }
                bail!("error leyendo {}: {e}", path.display());
            }
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymError::DecodeError(_)) => {
                out.decode_errors += 1;
                continue;
            }
            Err(e) => bail!("error decodificando {}: {e}", path.display()),
        };
        let spec = *decoded.spec();
        if !decoded_any {
            rate = spec.rate;
            channels = spec.channels.count().max(1);
            factor = ((rate as f64 / WORK_RATE).round() as usize).max(1);
            out.sample_rate = rate;
            out.channels = channels as u32;
            let mode = Mode::I | Mode::LRA | Mode::TRUE_PEAK | Mode::SAMPLE_PEAK;
            meter = EbuR128::new(channels as u32, rate, mode).ok();
        }
        decoded_any = true;
        let buf = match sample_buf.as_mut() {
            Some(b) if b.capacity() >= decoded.capacity() => b,
            _ => sample_buf.insert(SampleBuffer::new(decoded.capacity() as u64, spec)),
        };
        buf.copy_interleaved_ref(decoded);
        let samples = buf.samples();
        if let Some(m) = meter.as_mut() {
            let _ = m.add_frames_f32(samples);
        }
        let block_len = rate as u64 * 3;
        for frame in samples.chunks(channels) {
            let mut mix = 0.0f32;
            let mut loud = false;
            for &v in frame {
                let a = v.abs();
                mix += v;
                sum_sq += (v as f64) * (v as f64);
                block_sq += (v as f64) * (v as f64);
                if a > peak {
                    peak = a;
                }
                if a > block_peak {
                    block_peak = a;
                }
                if a > SILENCE_THRESHOLD {
                    loud = true;
                }
                if a >= CLIP_LEVEL {
                    clip_run += 1;
                    if clip_run == 3 {
                        out.clipping_events += 1;
                    }
                } else {
                    clip_run = 0;
                }
            }
            if loud {
                first_sound.get_or_insert(frames);
                last_sound = frames;
            }
            acc += mix / channels as f32;
            acc_n += 1;
            if acc_n == factor {
                mono.push(acc / factor as f32);
                acc = 0.0;
                acc_n = 0;
            }
            frames += 1;
            block_frames += 1;
            if block_frames == block_len {
                blocks.push((block_sq / (block_frames * channels as u64) as f64, block_peak));
                block_sq = 0.0;
                block_peak = 0.0;
                block_frames = 0;
            }
        }
    }
    if !decoded_any {
        bail!("no se pudo decodificar audio de {}", path.display());
    }
    if block_frames > rate as u64 / 2 {
        blocks.push((block_sq / (block_frames * channels as u64) as f64, block_peak));
    }

    out.duration_s = frames as f64 / rate.max(1) as f64;
    if let Some(declared) = declared_frames {
        // Más de 1 s por debajo de lo anunciado → archivo cortado.
        out.truncated = declared > frames + rate as u64;
    }
    if out.duration_s > 0.0 && file_size > 0 {
        out.bitrate_kbps = Some((file_size as f64 * 8.0 / out.duration_s / 1000.0).round() as u32);
    }
    let first = first_sound.unwrap_or(frames);
    out.silence_start_s = round2(first as f64 / rate as f64);
    out.silence_end_s = round2(frames.saturating_sub(last_sound + 1) as f64 / rate as f64);
    let db = |lin: f64| 20.0 * lin.max(1e-9).log10();
    if peak > 0.0 {
        out.sample_peak_db = Some(round1(db(peak as f64)));
        let rms = (sum_sq / (frames.max(1) * channels as u64) as f64).sqrt();
        out.rms_db = Some(round1(db(rms)));
        out.crest_db = Some(round1(db(peak as f64) - db(rms)));
        out.dynamic_range_db = dynamic_range(&blocks).map(round1);
    }
    if let Some(m) = meter.as_ref() {
        if let Ok(v) = m.loudness_global() {
            if v.is_finite() {
                out.lufs = Some(round1(v));
                out.replaygain_db = Some(round1(-18.0 - v));
            }
        }
        out.lra = m.loudness_range().ok().filter(|v| v.is_finite()).map(round1);
        let tp = (0..channels as u32)
            .filter_map(|c| m.true_peak(c).ok())
            .fold(0.0f64, f64::max);
        if tp > 0.0 {
            out.true_peak_db = Some(round1(db(tp)));
        }
    }
    let work_rate = rate as f64 / factor as f64;
    if let Some(onset) = crate::audio::onset_envelope(&mono, work_rate.round() as u32) {
        if let Some((bpm, conf)) = crate::audio::detect_bpm_from_env(&onset.env, onset.fps) {
            out.bpm = Some(round1(bpm));
            out.bpm_confidence = Some(round2(conf));
            // Los tiempos de `mono` son los de la pista (mismo origen).
            if let Some(grid) = crate::beats::beat_grid_from_env(&onset, bpm, conf) {
                out.apply_beat_grid(&grid);
            }
        }
    }
    out.wave = wave_summary(&mono, work_rate);
    if let Some((key, camelot, conf)) = detect_key(&mono, work_rate) {
        out.key = Some(key);
        out.camelot = Some(camelot);
        out.key_confidence = Some(round2(conf));
    }
    Ok(out)
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}
fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// DR simplificado (al estilo del medidor "DR"): segundo pico más alto
/// frente al RMS del 20 % de bloques más fuertes.
fn dynamic_range(blocks: &[(f64, f32)]) -> Option<f64> {
    if blocks.is_empty() {
        return None;
    }
    let mut peaks: Vec<f32> = blocks.iter().map(|b| b.1).collect();
    peaks.sort_by(|a, b| b.total_cmp(a));
    let peak = if peaks.len() > 1 { peaks[1] } else { peaks[0] } as f64;
    let mut rms: Vec<f64> = blocks.iter().map(|b| b.0).collect();
    rms.sort_by(|a, b| b.total_cmp(a));
    let n = (rms.len() as f64 * 0.2).ceil().max(1.0) as usize;
    let top = (rms[..n].iter().sum::<f64>() / n as f64).sqrt();
    if top <= 0.0 || peak <= 0.0 {
        return None;
    }
    // Factor √2 del medidor DR (RMS de una senoidal = pico − 3 dB).
    Some(20.0 * (peak / (top * std::f64::consts::SQRT_2)).log10() + 3.0)
}

const NOTE_NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
// Perfiles de Krumhansl-Kessler (mayor y menor).
const MAJOR_PROFILE: [f64; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
const MINOR_PROFILE: [f64; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];
/// Camelot: posición de cada tónica (C=0…) en la rueda, mayores (B) y menores (A).
const CAMELOT_MAJOR: [u8; 12] = [8, 3, 10, 5, 12, 7, 2, 9, 4, 11, 6, 1];
const CAMELOT_MINOR: [u8; 12] = [5, 12, 7, 2, 9, 4, 11, 6, 1, 8, 3, 10];

/// Tonalidad por cromagrama (FFT 4096 sobre mono a ~11 kHz) correlado con
/// los perfiles de Krumhansl-Kessler. Devuelve (nombre, Camelot, confianza).
pub fn detect_key(mono: &[f32], rate: f64) -> Option<(String, String, f64)> {
    use rustfft::{FftPlanner, num_complex::Complex};
    const N: usize = 4096;
    const HOP: usize = 2048;
    if mono.len() < N * 4 || rate <= 0.0 {
        return None;
    }
    let fft = FftPlanner::<f32>::new().plan_fft_forward(N);
    let window: Vec<f32> = (0..N)
        .map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / N as f32).cos())
        .collect();
    // Bin → clase de nota (55 Hz – 2 kHz).
    let bin_pc: Vec<Option<usize>> = (0..N / 2)
        .map(|k| {
            let f = k as f64 * rate / N as f64;
            if !(55.0..=2000.0).contains(&f) {
                return None;
            }
            let midi = 69.0 + 12.0 * (f / 440.0).log2();
            Some(((midi.round() as i64).rem_euclid(12)) as usize)
        })
        .collect();
    let mut chroma = [0.0f64; 12];
    let mut buf = vec![Complex::new(0.0f32, 0.0); N];
    let mut start = 0;
    while start + N <= mono.len() {
        for i in 0..N {
            buf[i] = Complex::new(mono[start + i] * window[i], 0.0);
        }
        fft.process(&mut buf);
        let mut frame = [0.0f64; 12];
        for (k, pc) in bin_pc.iter().enumerate() {
            if let Some(pc) = pc {
                frame[*pc] += buf[k].norm() as f64;
            }
        }
        // Normalizar por trama para que las partes fuertes no dominen.
        let sum: f64 = frame.iter().sum();
        if sum > 1e-6 {
            for (c, f) in chroma.iter_mut().zip(frame.iter()) {
                *c += f / sum;
            }
        }
        start += HOP;
    }
    if chroma.iter().sum::<f64>() <= 0.0 {
        return None;
    }
    let corr = |profile: &[f64; 12], tonic: usize| -> f64 {
        let x: Vec<f64> = (0..12).map(|i| chroma[(i + tonic) % 12]).collect();
        pearson(&x, profile)
    };
    let mut best = (f64::MIN, 0usize, true);
    for tonic in 0..12 {
        let maj = corr(&MAJOR_PROFILE, tonic);
        if maj > best.0 {
            best = (maj, tonic, true);
        }
        let min = corr(&MINOR_PROFILE, tonic);
        if min > best.0 {
            best = (min, tonic, false);
        }
    }
    let (r, tonic, major) = best;
    let name = format!("{} {}", NOTE_NAMES[tonic], if major { "major" } else { "minor" });
    let camelot = if major {
        format!("{}B", CAMELOT_MAJOR[tonic])
    } else {
        format!("{}A", CAMELOT_MINOR[tonic])
    };
    Some((name, camelot, r.clamp(0.0, 1.0)))
}

fn pearson(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len() as f64;
    let ma = a.iter().sum::<f64>() / n;
    let mb = b.iter().sum::<f64>() / n;
    let mut num = 0.0;
    let mut da = 0.0;
    let mut db = 0.0;
    for (x, y) in a.iter().zip(b) {
        num += (x - ma) * (y - mb);
        da += (x - ma).powi(2);
        db += (y - mb).powi(2);
    }
    if da <= 0.0 || db <= 0.0 { 0.0 } else { num / (da.sqrt() * db.sqrt()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Acorde de La menor (A, C, E) repetido: la tonalidad debe ser A minor
    /// o su relativa C major (mismas notas).
    #[test]
    fn key_of_a_minor_chord() {
        let rate = 11_025.0;
        let n = (rate * 20.0) as usize;
        let freqs = [220.0, 261.63, 329.63, 110.0];
        let mono: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f64 / rate;
                freqs.iter().map(|f| (2.0 * std::f64::consts::PI * f * t).sin()).sum::<f64>() as f32 * 0.2
            })
            .collect();
        let (key, camelot, _) = detect_key(&mono, rate).unwrap();
        assert!(key == "A minor" || key == "C major", "{key}");
        assert!(camelot == "8A" || camelot == "8B", "{camelot}");
    }

    #[test]
    fn full_analysis_of_generated_wav() {
        // WAV estéreo 44.1 kHz, 16 bits: 1 s de silencio + 8 s de clics a
        // 120 BPM sobre un tono + 1 s de silencio.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.wav");
        let rate = 44_100u32;
        let mut pcm: Vec<i16> = Vec::new();
        let total = rate as usize * 10;
        for i in 0..total {
            let t = i as f64 / rate as f64;
            let v = if !(1.0..9.0).contains(&t) {
                0.0
            } else {
                let beat = ((t - 1.0) * 2.0).fract();
                let click = if beat < 0.02 { 0.8 } else { 0.0 };
                click + 0.1 * (2.0 * std::f64::consts::PI * 440.0 * t).sin()
            };
            let s = (v * 32767.0) as i16;
            pcm.push(s);
            pcm.push(s);
        }
        let data_len = (pcm.len() * 2) as u32;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&rate.to_le_bytes());
        bytes.extend_from_slice(&(rate * 4).to_le_bytes());
        bytes.extend_from_slice(&4u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        for s in pcm {
            bytes.extend_from_slice(&s.to_le_bytes());
        }
        std::fs::write(&path, bytes).unwrap();

        let a = analyze_full(&path).unwrap();
        assert_eq!(a.sample_rate, 44_100);
        assert_eq!(a.channels, 2);
        assert_eq!(a.bits_per_sample, Some(16));
        assert!((a.duration_s - 10.0).abs() < 0.01, "{}", a.duration_s);
        assert!((a.silence_start_s - 1.0).abs() < 0.05, "{}", a.silence_start_s);
        assert!((a.silence_end_s - 1.0).abs() < 0.05, "{}", a.silence_end_s);
        let bpm = a.bpm.unwrap();
        assert!((bpm - 120.0).abs() < 2.0 || (bpm - 60.0).abs() < 1.0, "{bpm}");
        assert!(a.lufs.is_some() && a.true_peak_db.is_some() && a.rms_db.is_some());
        assert!(a.sample_peak_db.unwrap() < 0.0);
        assert_eq!(a.clipping_events, 0);
        assert_eq!(a.decode_errors, 0);
        assert_eq!(a.status(), "OK");
    }
}
