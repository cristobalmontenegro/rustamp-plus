//! Análisis de audio que delega en binarios externos.
//!
//! Se mantienen fuera del binario para conservar la compilación cruzada
//! sencilla (sin cmake, sin C, sin OpenSSL). `ffmpeg`/`bpm`/`fpcalc` son
//! dependencias de ejecución, no de compilación.

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::process::{Command, Stdio};

use crate::deps::command_exists;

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

/// Calcula el BPM usando `ffmpeg | bpm`, igual que el script original.
/// Devuelve `None` si faltan herramientas o el audio no se puede analizar.
///
/// `bpm` viene con un rango por defecto de 84–146 BPM: las baladas lentas
/// (p. ej. 66 BPM) salían duplicadas (132) y las rápidas, cortadas a la
/// mitad. Se amplía el rango a 40–240 BPM para que el tempo real sea el
/// detectado, como recomienda el estándar de detección de onset+autocorrelación.
pub fn analyze_bpm(path: &Path) -> Option<u32> {
    if !command_exists("ffmpeg") || !command_exists("bpm") {
        return None;
    }

    let mut ffmpeg = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-ar", "44100", "-ac", "1", "-f", "f32le", "-"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;

    let stdout = ffmpeg.stdout.take()?;
    let output = Command::new("bpm")
        .stdin(Stdio::from(stdout))
        .args(["-m", "40", "-x", "240"])
        .output()
        .ok()?;
    let _ = ffmpeg.wait();

    if !output.status.success() {
        return None;
    }

    let text = String::from_utf8_lossy(&output.stdout);
    let value: f64 = text.trim().parse().ok()?;
    if value > 0.0 {
        Some(value.round() as u32)
    } else {
        None
    }
}

/// Volumen integrado (LUFS) usando el filtro `ebur128` de ffmpeg.
pub fn analyze_loudness(path: &Path) -> Option<f64> {
    if !command_exists("ffmpeg") {
        return None;
    }

    let output = Command::new("ffmpeg")
        .args(["-hide_banner", "-nostats", "-i"])
        .arg(path)
        .args(["-af", "ebur128", "-f", "null", "-"])
        .output()
        .ok()?;

    let stderr = String::from_utf8_lossy(&output.stderr);
    for line in stderr.lines() {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("I:") {
            if let Some(token) = rest.split_whitespace().next() {
                if let Ok(value) = token.parse::<f64>() {
                    return Some(value);
                }
            }
        }
    }
    None
}

/// Obtiene duración y huella Chromaprint con `fpcalc -json`.
pub fn fingerprint(path: &Path) -> Result<Fingerprint> {
    if !command_exists("fpcalc") {
        bail!("falta 'fpcalc' (paquete libchromaprint-tools) para detectar duplicados");
    }

    let output = Command::new("fpcalc")
        .args(["-json", "-length", "120"])
        .arg(path)
        .output()
        .with_context(|| format!("no se pudo ejecutar fpcalc sobre {}", path.display()))?;

    if !output.status.success() {
        bail!(
            "fpcalc falló para {}: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }

    serde_json::from_slice(&output.stdout)
        .with_context(|| format!("fpcalc devolvió JSON inválido para {}", path.display()))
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

    /// El rango del analizador no debe doblar baladas (66 → 132) ni cortar
    /// tempos rápidos (176 → 88). Regresión del rango por defecto 84–146.
    #[test]
    fn analyze_bpm_detects_slow_and_fast_tempi() {
        if !command_exists("ffmpeg") || !command_exists("bpm") {
            eprintln!("se omite: hacen falta ffmpeg y bpm");
            return;
        }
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
