//! Análisis de audio en Rust puro: BPM, volumen integrado (LUFS) y huellas
//! Chromaprint. Antes se delegaba en `ffmpeg`, `bpm` y `fpcalc`; ahora no hace
//! falta instalar nada (symphonia decodifica, `ebur128` mide el volumen y
//! `rusty-chromaprint` calcula huellas compatibles con AcoustID).

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;

use crate::decode::{decode_file, decode_mono};

#[derive(Debug, Clone, Deserialize)]
pub struct Fingerprint {
    #[serde(default)]
    pub duration: f64,
    pub fingerprint: String,
}

impl Fingerprint {
    /// Clave local estable para agrupar cuando AcoustID no reconoce la pista.
    /// Es un hash, no criptográfico: suficiente para agrupar dentro de una
    /// misma biblioteca.
    pub fn local_key(&self) -> String {
        let mut hasher = DefaultHasher::new();
        self.fingerprint.hash(&mut hasher);
        format!("local:{:016x}", hasher.finish())
    }
}

/// BPM de la pista (40–240). `None` si no se puede decodificar o no hay
/// pulso claro.
pub fn analyze_bpm(path: &Path) -> Option<u32> {
    // Con 4 minutos basta para estimar el tempo y se ahorra tiempo.
    let (mono, rate) = decode_mono(path, Some(240.0)).ok()?;
    detect_bpm(&mono, rate).map(|b| b.round() as u32)
}

/// Frecuencia de trabajo del detector de BPM.
const BPM_RATE: f64 = 11_025.0;
const BPM_WIN: usize = 512;
const BPM_HOP: usize = 64;

/// Detecta el tempo de una señal mono: envolvente de ataques (flujo
/// espectral) → autocorrelación en el rango 40–240 BPM → refinado.
pub fn detect_bpm(samples: &[f32], sample_rate: u32) -> Option<f64> {
    detect_bpm_confidence(samples, sample_rate).map(|(bpm, _)| bpm)
}

/// Como `detect_bpm`, y además la confianza (0–1): la autocorrelación
/// normalizada del pulso elegido. >0.5 pulso muy claro, <0.2 dudoso.
pub fn detect_bpm_confidence(samples: &[f32], sample_rate: u32) -> Option<(f64, f64)> {
    let onset = onset_envelope(samples, sample_rate)?;
    detect_bpm_from_env(&onset.env, onset.fps)
}

/// Envolvente de ataques de una señal mono (flujo espectral, sin la media
/// local) y la de graves (< ~150 Hz), a `fps` cuadros por segundo. El cuadro
/// `i` está centrado en `i / fps + offset_s`.
pub struct OnsetEnvelope {
    pub env: Vec<f64>,
    pub low: Vec<f64>,
    pub fps: f64,
    pub offset_s: f64,
}

pub fn onset_envelope(samples: &[f32], sample_rate: u32) -> Option<OnsetEnvelope> {
    use rustfft::{FftPlanner, num_complex::Complex};
    if sample_rate == 0 || samples.len() < sample_rate as usize * 4 {
        return None;
    }
    // 1) Bajar a ~11 kHz promediando (basta para los ataques).
    let factor = ((sample_rate as f64 / BPM_RATE).round() as usize).max(1);
    let rate = sample_rate as f64 / factor as f64;
    let x: Vec<f32> = samples
        .chunks(factor)
        .map(|c| c.iter().sum::<f32>() / c.len() as f32)
        .collect();
    // 2) Flujo espectral (log-magnitud, solo subidas).
    let fft = FftPlanner::<f32>::new().plan_fft_forward(BPM_WIN);
    let window: Vec<f32> = (0..BPM_WIN)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / BPM_WIN as f32).cos())
        .collect();
    let bins = BPM_WIN / 2;
    // Graves: bins por debajo de ~150 Hz (bombo, bajo).
    let low_bins = ((150.0 * BPM_WIN as f64 / rate).round() as usize).clamp(2, bins);
    let mut prev = vec![0f32; bins];
    let mut buf = vec![Complex::new(0f32, 0f32); BPM_WIN];
    let mut flux = Vec::with_capacity(x.len() / BPM_HOP + 1);
    let mut low_flux = Vec::with_capacity(x.len() / BPM_HOP + 1);
    let mut pos = 0;
    while pos + BPM_WIN <= x.len() {
        for i in 0..BPM_WIN {
            buf[i] = Complex::new(x[pos + i] * window[i], 0.0);
        }
        fft.process(&mut buf);
        let mut sum = 0f32;
        let mut low = 0f32;
        for b in 1..bins {
            let mag = (1.0 + 100.0 * buf[b].norm()).ln();
            let d = mag - prev[b];
            if d > 0.0 {
                sum += d;
                if b < low_bins {
                    low += d;
                }
            }
            prev[b] = mag;
        }
        flux.push(sum);
        low_flux.push(low);
        pos += BPM_HOP;
    }
    let fps = rate / BPM_HOP as f64;
    if flux.len() < (fps * 4.0) as usize {
        return None;
    }
    // 3) Quitar la media local (~0.5 s) y rectificar.
    let half = (fps * 0.25) as usize;
    let detrend = |flux: &[f32]| -> Vec<f64> {
        let mut prefix = vec![0f64; flux.len() + 1];
        for (i, v) in flux.iter().enumerate() {
            prefix[i + 1] = prefix[i] + *v as f64;
        }
        (0..flux.len())
            .map(|i| {
                let a = i.saturating_sub(half);
                let b = (i + half + 1).min(flux.len());
                let mean = (prefix[b] - prefix[a]) / (b - a) as f64;
                (flux[i] as f64 - mean).max(0.0)
            })
            .collect()
    };
    Some(OnsetEnvelope {
        env: detrend(&flux),
        low: detrend(&low_flux),
        fps,
        // Un ataque sube el flujo cuando entra en la parte ancha de la
        // ventana de Hann: medido con clics, el pico cae a ~0.83 ventanas.
        offset_s: 0.83 * BPM_WIN as f64 / rate,
    })
}

/// Tempo (y confianza) a partir de la envolvente de ataques.
pub fn detect_bpm_from_env(env: &[f64], fps: f64) -> Option<(f64, f64)> {
    // 4) Autocorrelación normalizada en el rango de lags útil.
    let n = env.len();
    let min_lag = (60.0 * fps / 240.0).floor() as usize;
    let max_lag = ((60.0 * fps / 40.0).ceil() as usize).min(n / 2);
    if max_lag <= min_lag + 2 {
        return None;
    }
    let energy: f64 = env.iter().map(|v| v * v).sum::<f64>() / n as f64;
    if energy <= 1e-12 {
        return None;
    }
    let acf_at = |lag: usize| -> f64 {
        if lag >= n {
            return 0.0;
        }
        let mut s = 0.0;
        for i in 0..n - lag {
            s += env[i] * env[i + lag];
        }
        s / (n - lag) as f64 / energy
    };
    let acf: Vec<f64> = (0..=max_lag * 2).map(|l| if l < min_lag / 2 { 0.0 } else { acf_at(l) }).collect();
    // Puntuación: el pulso y su doble (compás), para no elegir un eco suelto.
    let score = |lag: usize| -> f64 { acf[lag] + 0.5 * acf.get(lag * 2).copied().unwrap_or(0.0) };
    let mut best = min_lag;
    for lag in min_lag..=max_lag {
        if score(lag) > score(best) {
            best = lag;
        }
    }
    // 5) Octava: si el pulso a doble velocidad está casi igual de marcado
    //    (golpes reales en cada medio pulso) y sigue siendo un tempo
    //    razonable, se prefiere el rápido; al revés, si lo elegido es muy
    //    rápido y el pulso lento es igual de fuerte, el lento.
    let bpm_of = |lag: f64| 60.0 * fps / lag;
    loop {
        let half_lag = best / 2;
        if half_lag < min_lag {
            break;
        }
        let h = (half_lag.saturating_sub(1)..=half_lag + 1)
            .max_by(|a, b| acf[*a].total_cmp(&acf[*b]))
            .unwrap();
        if acf[h] >= 0.85 * acf[best] && bpm_of(h as f64) <= 200.0 {
            best = h;
        } else {
            break;
        }
    }
    // Tempos extremos: casi toda la música está entre 60 y 180 BPM. Si sale
    // más rápido y el pulso a la mitad también está marcado, es la mitad
    // (corcheas tomadas como pulso); si sale muy lento y el doble está
    // marcado, el doble.
    let peak_near = |lag: usize| -> usize {
        (lag.saturating_sub(1)..=(lag + 1).min(acf.len() - 1))
            .max_by(|a, b| acf[*a].total_cmp(&acf[*b]))
            .unwrap()
    };
    while bpm_of(best as f64) > 180.0 && best * 2 <= max_lag {
        let d = peak_near(best * 2);
        if acf[d] >= 0.6 * acf[best] {
            best = d;
        } else {
            break;
        }
    }
    while bpm_of(best as f64) < 60.0 && best / 2 >= min_lag {
        let h = peak_near(best / 2);
        if acf[h] >= 0.5 * acf[best] {
            best = h;
        } else {
            break;
        }
    }
    // 6) Refinar con interpolación parabólica sobre el pico en 4× el lag
    //    (más resolución) cuando cabe.
    let refine = |lag: usize| -> f64 {
        if lag == 0 || lag + 1 >= acf.len() {
            return lag as f64;
        }
        let (a, b, c) = (acf[lag - 1], acf[lag], acf[lag + 1]);
        let den = a - 2.0 * b + c;
        if den.abs() < 1e-12 { lag as f64 } else { lag as f64 + 0.5 * (a - c) / den }
    };
    let mut period = refine(best);
    for k in [4usize, 2] {
        let center = (period * k as f64).round() as usize;
        if center + 2 < acf.len() {
            let peak = (center - 2..=center + 2).max_by(|a, b| acf[*a].total_cmp(&acf[*b])).unwrap();
            if acf[peak] > 0.5 * acf[best] {
                period = refine(peak) / k as f64;
                break;
            }
        }
    }
    let bpm = bpm_of(period);
    let confidence = acf[best].clamp(0.0, 1.0);
    (40.0..=240.0).contains(&bpm).then_some((bpm, confidence))
}

/// Volumen integrado (LUFS, EBU R128).
pub fn analyze_loudness(path: &Path) -> Option<f64> {
    use ebur128::{EbuR128, Mode};
    let mut meter: Option<EbuR128> = None;
    decode_file(path, None, |info, chunk| {
        let m = match meter.as_mut() {
            Some(m) => m,
            None => match EbuR128::new(info.channels as u32, info.sample_rate, Mode::I) {
                Ok(m) => meter.insert(m),
                Err(_) => return false,
            },
        };
        m.add_frames_f32(chunk).is_ok()
    })
    .ok()?;
    let value = meter?.loudness_global().ok()?;
    value.is_finite().then_some((value * 10.0).round() / 10.0)
}

/// Huella Chromaprint (los primeros 120 s, como `fpcalc -length 120`) y
/// duración total, en el mismo formato que `fpcalc -json`.
pub fn fingerprint(path: &Path) -> Result<Fingerprint> {
    use rusty_chromaprint::{Configuration, FingerprintCompressor};
    let config = Configuration::preset_test2();
    let (raw, duration) = raw_fingerprint_with_duration(path, &config)?;
    let compressed = FingerprintCompressor::from(&config).compress(&raw);
    Ok(Fingerprint { duration, fingerprint: chromaprint_base64(&compressed) })
}

/// Huella sin comprimir (como `fpcalc -raw`).
pub fn raw_fingerprint(path: &Path) -> Result<Vec<u32>> {
    let config = rusty_chromaprint::Configuration::preset_test2();
    raw_fingerprint_with_duration(path, &config).map(|(raw, _)| raw)
}

fn raw_fingerprint_with_duration(
    path: &Path,
    config: &rusty_chromaprint::Configuration,
) -> Result<(Vec<u32>, f64)> {
    use rusty_chromaprint::Fingerprinter;
    let mut printer = Fingerprinter::new(config);
    let mut started = false;
    let mut frames = 0u64;
    let mut rate = 0u32;
    let mut pcm16: Vec<i16> = Vec::new();
    decode_file(path, None, |info, chunk| {
        if !started {
            if printer.start(info.sample_rate, info.channels as u32).is_err() {
                return false;
            }
            started = true;
            rate = info.sample_rate;
        }
        let ch = info.channels;
        let before = frames;
        frames += (chunk.len() / ch) as u64;
        // Solo los primeros 120 s entran en la huella; el resto cuenta para
        // la duración.
        let limit = 120 * info.sample_rate as u64;
        if before < limit {
            let take = ((limit - before) as usize * ch).min(chunk.len());
            pcm16.clear();
            pcm16.extend(chunk[..take].iter().map(|v| (v.clamp(-1.0, 1.0) * 32767.0) as i16));
            printer.consume(&pcm16);
        }
        true
    })
    .with_context(|| format!("no se pudo leer {}", path.display()))?;
    if !started {
        bail!("sin audio en {}", path.display());
    }
    printer.finish();
    let raw = printer.fingerprint().to_vec();
    if raw.is_empty() {
        bail!("pista demasiado corta para una huella: {}", path.display());
    }
    Ok((raw, frames as f64 / rate.max(1) as f64))
}

/// Base64 de Chromaprint/AcoustID: alfabeto URL (`-`, `_`) y sin relleno.
fn chromaprint_base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len() * 4 / 3 + 3);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        let chars = chunk.len() + 1;
        for i in 0..chars {
            out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_key_is_stable() {
        let fingerprint = Fingerprint {
            duration: 1.0,
            fingerprint: "AQADtEmi".to_string(),
        };
        assert_eq!(fingerprint.local_key(), fingerprint.local_key());
        assert!(fingerprint.local_key().starts_with("local:"));
    }

    /// Escribe un WAV PCM mono de 16 bits con un golpe de bombo por pulso.
    fn write_click_wav(path: &Path, bpm: u32, seconds: f64) {
        let sr = 44100usize;
        let n = (seconds * sr as f64) as usize;
        let beat = 60.0 / bpm as f64;
        let mut data = vec![0i16; n];
        let mut t = 0.0f64;
        while t < seconds - 0.1 {
            let start = (t * sr as f64) as usize;
            let len = (0.25 * sr as f64) as usize;
            for i in 0..len {
                if start + i >= n {
                    break;
                }
                let tt = i as f64 / sr as f64;
                let env = (-tt / 0.055).exp();
                let v = (f64::sin(2.0 * std::f64::consts::PI * 70.0 * tt)
                    + 0.35 * f64::sin(2.0 * std::f64::consts::PI * 141.4 * tt))
                    * env
                    * 0.9;
                data[start + i] = (v * 30000.0) as i16;
            }
            t += beat;
        }
        let byte_len = data.len() * 2;
        let mut out = Vec::with_capacity(44 + byte_len);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + byte_len as u32).to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&(sr as u32).to_le_bytes());
        out.extend_from_slice(&(sr as u32 * 2).to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(byte_len as u32).to_le_bytes());
        for sample in data {
            out.extend_from_slice(&sample.to_le_bytes());
        }
        std::fs::write(path, out).unwrap();
    }

    /// Volumen EBU R128 en Rust: un seno a la mitad de amplitud mide 6 dB
    /// menos, y la huella es estable y del formato de fpcalc.
    #[test]
    fn loudness_and_fingerprint_are_native() {
        let dir = tempfile::tempdir().unwrap();
        let loud = dir.path().join("loud.wav");
        let soft = dir.path().join("soft.wav");
        write_click_wav(&loud, 120, 20.0);
        // Misma señal a la mitad: reescalar las muestras del WAV.
        let mut bytes = std::fs::read(&loud).unwrap();
        for pair in bytes[44..].chunks_mut(2) {
            let v = i16::from_le_bytes([pair[0], pair[1]]) / 2;
            pair.copy_from_slice(&v.to_le_bytes());
        }
        std::fs::write(&soft, &bytes).unwrap();
        let a = analyze_loudness(&loud).expect("LUFS");
        let b = analyze_loudness(&soft).expect("LUFS");
        assert!((a - b - 6.0).abs() < 0.2, "{a} vs {b}");
        let f1 = fingerprint(&loud).unwrap();
        let f2 = fingerprint(&loud).unwrap();
        assert_eq!(f1.fingerprint, f2.fingerprint);
        // Primer byte = algoritmo 1 (test2, el de fpcalc) → "AQ".
        assert!(f1.fingerprint.starts_with("AQ"), "{}", f1.fingerprint);
        assert!((f1.duration - 20.0).abs() < 0.05);
    }

    #[test]
    fn chromaprint_base64_matches_known_values() {
        assert_eq!(chromaprint_base64(b""), "");
        assert_eq!(chromaprint_base64(&[0xfb]), "-w");
        assert_eq!(chromaprint_base64(b"Man"), "TWFu");
        assert_eq!(chromaprint_base64(&[1, 2]), "AQI");
    }

    /// El rango del analizador no debe doblar baladas (66 → 132) ni cortar
    /// tempos rápidos (176 → 88). Regresión del rango por defecto 84–146.
    #[test]
    fn analyze_bpm_detects_slow_and_fast_tempi() {
        let dir = std::env::temp_dir();
        let slow = dir.join("mm-test-bpm-66.wav");
        write_click_wav(&slow, 66, 12.0);
        let measured = analyze_bpm(&slow).expect("BPM de la balada");
        assert!(
            (60..=72).contains(&measured),
            "balada de 66 BPM medida como {measured}"
        );
        let fast = dir.join("mm-test-bpm-176.wav");
        write_click_wav(&fast, 176, 12.0);
        let measured_fast = analyze_bpm(&fast).expect("BPM rápido");
        assert!(
            (168..=186).contains(&measured_fast),
            "ritmo de 176 BPM medido como {measured_fast}"
        );
    }
}
