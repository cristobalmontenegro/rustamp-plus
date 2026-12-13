//! Rejilla de beats para el modo DJ: posición de cada pulso, cuál es el
//! primer tiempo fuerte del compás y puntos de mezcla automáticos.
//!
//! 1. Envolvente de ataques (la misma del detector de BPM).
//! 2. Seguimiento de pulsos por programación dinámica (Ellis, 2007): cada
//!    pulso cae en un ataque y la distancia entre pulsos se parece al
//!    periodo del tempo detectado. Sigue a músicos de carne y hueso (el
//!    tempo puede variar un poco), no supone una rejilla rígida.
//! 3. Suavizado local (recta por mínimos cuadrados en ±4 pulsos) para quitar
//!    el ruido de cuadro (~6 ms).
//! 4. Tiempo fuerte: de las 4 fases posibles, la que tiene más graves
//!    (bombo/bajo) en sus pulsos.

use crate::audio::{OnsetEnvelope, detect_bpm_from_env, onset_envelope};

/// Versión del cálculo de la rejilla (las entradas guardadas con otra se
/// recalculan cuando hacen falta).
pub const BEAT_VERSION: u32 = 2;

#[derive(Debug, Clone, PartialEq)]
pub struct BeatGrid {
    /// Pulsos (s desde el inicio de la pista).
    pub beats: Vec<f64>,
    /// Índice (0–3) del primer pulso que es tiempo fuerte.
    pub downbeat: usize,
    /// 0–1: claridad del pulso y regularidad de la rejilla.
    pub confidence: f64,
    /// Primer tiempo fuerte con la música ya en marcha (entrada de mezcla).
    pub mix_in_s: Option<f64>,
    /// Último tiempo fuerte con la música todavía llena (la mezcla debe
    /// haber terminado aquí).
    pub mix_out_s: Option<f64>,
}

/// Rejilla de una señal mono.
pub fn beat_grid(samples: &[f32], sample_rate: u32) -> Option<BeatGrid> {
    let onset = onset_envelope(samples, sample_rate)?;
    let (bpm, conf) = detect_bpm_from_env(&onset.env, onset.fps)?;
    beat_grid_from_env(&onset, bpm, conf)
}

pub fn beat_grid_from_env(onset: &OnsetEnvelope, bpm: f64, bpm_confidence: f64) -> Option<BeatGrid> {
    let env = &onset.env;
    let n = env.len();
    let fps = onset.fps;
    let period = fps * 60.0 / bpm;
    if n < (period * 8.0) as usize || period < 2.0 {
        return None;
    }
    // Normalizar por la desviación típica.
    let mean = env.iter().sum::<f64>() / n as f64;
    let sd = (env.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / n as f64).sqrt();
    if sd <= 1e-12 {
        return None;
    }
    let e: Vec<f64> = env.iter().map(|v| v / sd).collect();

    // 2) Programación dinámica.
    const TIGHTNESS: f64 = 100.0;
    let lo = (period / 2.0).round() as usize;
    let hi = (period * 2.0).round() as usize;
    let mut score = vec![0f64; n];
    let mut back = vec![usize::MAX; n];
    for t in 0..n {
        let mut best = 0.0f64;
        let mut best_p = usize::MAX;
        if t >= lo {
            let from = t.saturating_sub(hi);
            for p in from..=t - lo {
                let d = (t - p) as f64 / period;
                let s = score[p] - TIGHTNESS * d.ln() * d.ln();
                if s > best || best_p == usize::MAX {
                    best = s;
                    best_p = p;
                }
            }
        }
        if best_p != usize::MAX && best > 0.0 {
            score[t] = e[t] + best;
            back[t] = best_p;
        } else {
            score[t] = e[t];
        }
    }
    // Último pulso: el mejor punto del último periodo, en un ataque.
    let tail_from = n.saturating_sub(period.ceil() as usize + 1);
    let mut last = (tail_from..n).max_by(|a, b| score[*a].total_cmp(&score[*b]))?;
    let mut frames = vec![last];
    while back[last] != usize::MAX {
        last = back[last];
        frames.push(last);
    }
    frames.reverse();
    if frames.len() < 8 {
        return None;
    }
    // Afinar dentro del cuadro (parábola sobre la envolvente).
    let refine = |i: usize| -> f64 {
        if i == 0 || i + 1 >= n {
            return i as f64;
        }
        let (a, b, c) = (e[i - 1], e[i], e[i + 1]);
        let den = a - 2.0 * b + c;
        if b >= a && b >= c && den.abs() > 1e-12 {
            i as f64 + (0.5 * (a - c) / den).clamp(-0.5, 0.5)
        } else {
            i as f64
        }
    };
    let raw: Vec<f64> = frames.iter().map(|&f| refine(f) / fps + onset.offset_s).collect();

    // 3) Suavizado local.
    let beats = smooth_beats(&raw, 8);

    // Fuerza de cada pulso (ataques) y graves.
    let strength: Vec<f64> = frames.iter().map(|&f| peak_near(&e, f, 2)).collect();
    let low_sd = {
        let m = onset.low.iter().sum::<f64>() / onset.low.len().max(1) as f64;
        (onset.low.iter().map(|v| (v - m) * (v - m)).sum::<f64>() / onset.low.len().max(1) as f64)
            .sqrt()
            .max(1e-12)
    };
    let low: Vec<f64> = frames.iter().map(|&f| peak_near(&onset.low, f, 2) / low_sd).collect();

    // 4) Tiempo fuerte.
    let mut phase_score = [0f64; 4];
    let mut phase_n = [0usize; 4];
    for (k, (l, s)) in low.iter().zip(&strength).enumerate() {
        phase_score[k % 4] += l + 0.25 * s;
        phase_n[k % 4] += 1;
    }
    let downbeat = (0..4)
        .max_by(|a, b| {
            (phase_score[*a] / phase_n[*a].max(1) as f64).total_cmp(&(phase_score[*b] / phase_n[*b].max(1) as f64))
        })
        .unwrap_or(0);

    // Regularidad: intervalos dentro de ±8 % del periodo.
    let p_s = 60.0 / bpm;
    let regular = beats
        .windows(2)
        .filter(|w| ((w[1] - w[0]) / p_s - 1.0).abs() < 0.08)
        .count() as f64
        / (beats.len() - 1) as f64;
    let confidence = (bpm_confidence.clamp(0.0, 1.0).sqrt() * regular).clamp(0.0, 1.0);

    // Puntos de mezcla: primer/último tiempo fuerte con la música llena.
    let mut sorted = strength.clone();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let median = sorted[sorted.len() / 2];
    let full = |k: usize| -> bool {
        let a = k;
        let b = (k + 8).min(strength.len());
        let m = strength[a..b].iter().sum::<f64>() / (b - a).max(1) as f64;
        m >= 0.5 * median
    };
    let mix_in_s = (downbeat..beats.len()).step_by(4).find(|&k| full(k)).map(|k| beats[k]);
    let mix_out_s = (downbeat..beats.len())
        .step_by(4)
        .rev()
        .find(|&k| k >= 8 && full(k - 8))
        .map(|k| beats[k]);
    Some(BeatGrid {
        beats,
        downbeat,
        confidence,
        mix_in_s,
        mix_out_s,
    })
}

fn peak_near(v: &[f64], i: usize, r: usize) -> f64 {
    let a = i.saturating_sub(r);
    let b = (i + r + 1).min(v.len());
    v[a..b].iter().copied().fold(0.0, f64::max)
}

/// Recta por mínimos cuadrados con los `r` pulsos a cada lado.
fn smooth_beats(raw: &[f64], r: usize) -> Vec<f64> {
    let n = raw.len();
    (0..n)
        .map(|k| {
            let a = k.saturating_sub(r);
            let b = (k + r + 1).min(n);
            let m = (b - a) as f64;
            if m < 3.0 {
                return raw[k];
            }
            let xs = (a..b).map(|i| i as f64);
            let mx = xs.clone().sum::<f64>() / m;
            let my = raw[a..b].iter().sum::<f64>() / m;
            let mut sxy = 0.0;
            let mut sxx = 0.0;
            for i in a..b {
                let dx = i as f64 - mx;
                sxy += dx * (raw[i] - my);
                sxx += dx * dx;
            }
            let slope = if sxx > 0.0 { sxy / sxx } else { 0.0 };
            let fit = my + slope * (k as f64 - mx);
            // Si el pulso se aleja mucho de la recta (cambio de tempo, un
            // hueco), se respeta el detectado.
            if (fit - raw[k]).abs() > 0.03 { raw[k] } else { fit }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bombo (grave) en el 1 y el 3, caja/charles en todos los pulsos.
    pub(crate) fn drum_loop(bpm: f64, seconds: f64, offset_s: f64, rate: u32) -> Vec<f32> {
        let n = (seconds * rate as f64) as usize;
        let beat = 60.0 / bpm;
        let mut out = vec![0f32; n];
        let mut k = 0usize;
        loop {
            let t0 = offset_s + k as f64 * beat;
            if t0 >= seconds {
                break;
            }
            let i0 = (t0 * rate as f64) as usize;
            let kick = k % 4 == 0;
            for j in 0..(rate as usize / 8) {
                if i0 + j >= n {
                    break;
                }
                let t = j as f64 / rate as f64;
                let mut v = 0.3 * (-t * 60.0).exp() * ((t * 7919.0).sin() * (t * 104_729.0).cos());
                if kick {
                    v += 0.8 * (-t * 18.0).exp() * (std::f64::consts::TAU * 55.0 * t).sin();
                }
                out[i0 + j] += v as f32;
            }
            k += 1;
        }
        out
    }

    #[test]
    fn grid_follows_a_drum_loop() {
        grid_check(11_025);
        grid_check(12_000);
        grid_check(48_000);
    }

    fn grid_check(rate: u32) {
        let offset = 0.37;
        let bpm = 100.0;
        let x = drum_loop(bpm, 40.0, offset, rate);
        let g = beat_grid(&x, rate).unwrap();
        let p = 60.0 / bpm;
        // Cada pulso cae a < 10 ms de uno verdadero.
        for b in &g.beats {
            let k = ((b - offset) / p).round();
            let err = b - (offset + k * p);
            assert!(err.abs() < 0.010, "pulso {b:.4} a {:.1} ms", err * 1000.0);
        }
        assert!(g.beats.len() >= 60, "{}", g.beats.len());
        // El tiempo fuerte es el bombo (pulsos 0, 4, 8…).
        let first_down = g.beats[g.downbeat];
        let k = ((first_down - offset) / p).round() as i64;
        assert_eq!(k % 4, 0, "tiempo fuerte en el pulso {k}");
        assert!(g.confidence > 0.5, "{}", g.confidence);
        let mi = g.mix_in_s.unwrap();
        assert!((mi - offset).abs() < 0.02, "{mi}");
        assert!(g.mix_out_s.unwrap() > 30.0);
    }
}

/// Informe de pistas reales (solo lectura): `RUSTAMP_BEAT_FILES` con una
/// ruta por línea en un archivo.
#[cfg(test)]
mod real_tracks {
    #[test]
    #[ignore]
    fn report_real_tracks() {
        let Ok(list) = std::env::var("RUSTAMP_BEAT_FILES") else { return };
        for line in std::fs::read_to_string(list).unwrap().lines() {
            let path = std::path::Path::new(line.trim());
            let t = std::time::Instant::now();
            let a = crate::analysis::analyze_full(path).unwrap();
            let b = a.beats_s();
            let iv: Vec<f64> = b.windows(2).map(|w| w[1] - w[0]).collect();
            let mut s = iv.clone();
            s.sort_by(|x, y| x.total_cmp(y));
            eprintln!(
                "{:>5.1} bpm conf {:.2} grid {:.2} beats {} down {} in {:?} out {:?} dur {:.1} iv p10 {:.3} p50 {:.3} p90 {:.3} ({:.1}s) {}",
                a.bpm.unwrap_or(0.0),
                a.bpm_confidence.unwrap_or(0.0),
                a.beat_confidence.unwrap_or(0.0),
                b.len(),
                a.downbeat,
                a.mix_in_s,
                a.mix_out_s,
                a.duration_s,
                s[s.len() / 10],
                s[s.len() / 2],
                s[s.len() * 9 / 10],
                t.elapsed().as_secs_f64(),
                path.file_name().unwrap().to_string_lossy()
            );
        }
    }
}
