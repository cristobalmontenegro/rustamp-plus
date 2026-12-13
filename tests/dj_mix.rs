//! Modo DJ con pistas reales (solo lectura): se renderiza cada mezcla sin
//! tarjeta de sonido, por separado la saliente y la entrante, y se mide el
//! desfase de sus pulsos por correlación cruzada de las envolventes de
//! ataques durante la mezcla.
//!
//! ```text
//! RUSTAMP_DJ_FILES=lista.txt cargo test --release -p rustamp-tests --test dj_mix -- --ignored --nocapture
//! ```
//! `lista.txt`: una ruta por línea; se mezcla cada pista con la siguiente.

use rustamp_audio::{render_dj_mix, DjSolo};
use rustamp_core::dj::{plan_mix, DjPlan, DjSettings, DjTrack};
use rustamp_core::sync::bpm_sync_match;
use rustamp_core::MediaLocation;
use rustamp_tools::analysis::{analyze_full, FullAnalysis};
use std::path::Path;

fn dj_track(a: &FullAnalysis) -> DjTrack {
    DjTrack {
        beats: a.beats_s(),
        downbeat: a.downbeat as usize,
        confidence: a.beat_confidence.unwrap_or(0.0),
        duration_s: a.duration_s,
        auto_in_s: a.mix_in_s,
        auto_out_s: a.mix_out_s,
        bpm: a.bpm,
        ..Default::default()
    }
}

/// Envolvente de ataques (flujo espectral del analizador, ~5 ms por
/// cuadro), suavizada. Devuelve (envolvente, ms por cuadro).
fn onset_env(x: &[f32], rate: u32) -> (Vec<f64>, f64) {
    let o = rustamp_tools::audio::onset_envelope(x, rate).unwrap();
    let k = [0.25, 0.5, 1.0, 0.5, 0.25];
    let n = o.env.len();
    let sm = (0..n)
        .map(|i| {
            (0..5)
                .filter_map(|j| (i + j).checked_sub(2).filter(|&t| t < n).map(|t| o.env[t] * k[j]))
                .sum::<f64>()
        })
        .collect();
    (sm, 1000.0 / o.fps)
}

/// Desfase (ms) de `b` respecto de `a`: el retardo con más correlación.
fn lag_frames(a: &[f64], b: &[f64], max_ms: i64) -> (f64, f64) {
    let n = a.len().min(b.len());
    let norm = |v: &[f64]| -> Vec<f64> {
        let m = v.iter().sum::<f64>() / v.len() as f64;
        let sd = (v.iter().map(|x| (x - m) * (x - m)).sum::<f64>() / v.len() as f64).sqrt().max(1e-12);
        v.iter().map(|x| (x - m) / sd).collect()
    };
    let (a, b) = (norm(&a[..n]), norm(&b[..n]));
    let corr = |lag: i64| -> f64 {
        let mut s = 0.0;
        let mut c = 0;
        for i in 0..n as i64 {
            let j = i + lag;
            if j >= 0 && (j as usize) < n {
                s += a[i as usize] * b[j as usize];
                c += 1;
            }
        }
        s / c.max(1) as f64
    };
    let lags: Vec<(i64, f64)> = (-max_ms..=max_ms).map(|l| (l, corr(l))).collect();
    let (best, peak) = lags.iter().copied().max_by(|x, y| x.1.total_cmp(&y.1)).unwrap();
    // Parábola alrededor del pico.
    let at = |l: i64| lags.iter().find(|x| x.0 == l).map(|x| x.1).unwrap_or(peak);
    let (y0, y1, y2) = (at(best - 1), peak, at(best + 1));
    let den = y0 - 2.0 * y1 + y2;
    let frac = if den.abs() > 1e-12 { 0.5 * (y0 - y2) / den } else { 0.0 };
    (best as f64 + frac.clamp(-0.5, 0.5), peak)
}

#[test]
#[ignore]
fn real_tracks_mix_on_the_beat() {
    let Ok(list) = std::env::var("RUSTAMP_DJ_FILES") else { return };
    let paths: Vec<String> = std::fs::read_to_string(list).unwrap().lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
    let analyses: Vec<FullAnalysis> = paths.iter().map(|p| analyze_full(Path::new(p)).unwrap()).collect();
    let target = 100.0;
    let mut results = Vec::new();
    for i in 0..paths.len() {
        let j = (i + 1) % paths.len();
        let (a, b) = (&analyses[i], &analyses[j]);
        let settings = DjSettings { bars: 8, bass_swap: true, bpm_sync: true };
        let mix = match plan_mix(&dj_track(a), &dj_track(b), &settings, 0.0) {
            Ok(m) => m,
            Err(e) => {
                eprintln!("{} → {}: mezcla normal ({e})", name(&paths[i]), name(&paths[j]));
                continue;
            }
        };
        // BPM Sync a 100 + pitch fijo, como en la playlist BPM100.
        let rate = bpm_sync_match(a.bpm.unwrap(), target).map(|m| m.rate).unwrap_or(1.0);
        let plan = DjPlan::new(MediaLocation::local(&paths[i]), MediaLocation::local(&paths[j]), &mix);
        let seek = ((mix.out_start_s - 4.0).max(0.0) * 1000.0) as u64;
        let secs = 4.0 / rate + mix.fade_track_s / rate + 1.0;
        let o = render_dj_mix(Path::new(&paths[i]), Path::new(&paths[j]), &plan, rate, true, seek, secs, DjSolo::Outgoing).unwrap();
        let n = render_dj_mix(Path::new(&paths[i]), Path::new(&paths[j]), &plan, rate, true, seek, secs, DjSolo::Incoming).unwrap();
        let start = n.mix_start.unwrap();
        let end = start + (mix.fade_track_s / rate * o.rate as f64) as usize;
        let (eo, ms) = onset_env(&o.samples[start..end.min(o.samples.len())], o.rate);
        let (ei, _) = onset_env(&n.samples[start..end.min(n.samples.len())], n.rate);
        // Mitades de la mezcla por separado: así se ve si deriva.
        let half = eo.len().min(ei.len()) / 2;
        let w = (150.0 / ms) as i64;
        let (l1, c1) = lag_frames(&eo[..half], &ei[..half], w);
        let (l2, c2) = lag_frames(&eo[half..], &ei[half..], w);
        let (l1, l2) = (l1 * ms, l2 * ms);
        eprintln!(
            "{:<40} → {:<40} {:>2} compases, {:.1}→{:.1} BPM, desfase {:+5.1} ms (corr {:.2}) / {:+5.1} ms (corr {:.2})",
            name(&paths[i]), name(&paths[j]), mix.bars, mix.out_bpm, mix.in_bpm, l1, c1, l2, c2
        );
        // Solo cuenta la medida si las dos envolventes se parecen (corr ≥
        // 0,25); con menos, el pico de correlación es ruido (intro suave,
        // otra figura rítmica) y el desfase no significa nada.
        for (l, c) in [(l1, c1), (l2, c2)] {
            if c >= 0.25 {
                results.push(l);
            }
        }
    }
    assert!(!results.is_empty());
    let ok = results.iter().filter(|l| l.abs() <= 10.0).count();
    let ok15 = results.iter().filter(|l| l.abs() <= 15.0).count();
    eprintln!("medidas fiables: {} · dentro de ±10 ms: {ok} · dentro de ±15 ms: {ok15}", results.len());
}

fn name(p: &str) -> String {
    Path::new(p).file_stem().unwrap().to_string_lossy().chars().take(40).collect()
}

/// Golpes de batería (ruido que decae) siguiendo `beat_times`.
fn drum_wav(path: &Path, rate: u32, beat_times: &[f64], seconds: f64) {
    let n = (seconds * rate as f64) as usize;
    let mut x = vec![0f32; n];
    let mut seed = 777u32;
    for (k, t0) in beat_times.iter().enumerate() {
        let i0 = (t0 * rate as f64).round() as usize;
        let kick = k % 4 == 0;
        for j in 0..(rate as usize / 10) {
            if i0 + j >= n {
                break;
            }
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let noise = ((seed >> 16) as f32 / 32768.0) - 1.0;
            let t = j as f32 / rate as f32;
            let mut v = 0.5 * noise * (-t * 50.0).exp();
            if kick {
                v += 0.6 * (-t * 20.0).exp() * (std::f32::consts::TAU * 60.0 * t).sin();
            }
            x[i0 + j] += v;
        }
    }
    let spec = hound::WavSpec { channels: 2, sample_rate: rate, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    for v in x {
        let s = (v.clamp(-1.0, 1.0) * 32767.0) as i16;
        w.write_sample(s).unwrap();
        w.write_sample(s).unwrap();
    }
    w.finalize().unwrap();
}

/// Inicio de cada golpe (s): primera muestra audible tras ≥20 ms de silencio.
fn click_onsets(x: &[f32], rate: f64) -> Vec<f64> {
    let need = (rate * 0.02) as usize;
    let confirm = (rate * 0.01) as usize;
    let mut out = Vec::new();
    let mut quiet = 0usize;
    for i in 0..x.len() {
        let a = x[i].abs();
        if a >= 3e-4 && quiet >= need && x[i..(i + confirm).min(x.len())].iter().any(|v| v.abs() > 3e-3) {
            out.push(i as f64 / rate);
        }
        if a < 3e-4 { quiet += 1 } else { quiet = 0 }
    }
    out
}

/// Regresión de la mezcla con BPM Sync + pitch fijo (la configuración de
/// la playlist BPM100), de punta a punta: análisis real → plan → motor.
/// La saliente acelera de 100 a 103 BPM durante la mezcla (batería en
/// vivo) y la entrante va a 96: los golpes deben caer juntos (±10 ms) en
/// toda la mezcla, no solo al principio.
#[test]
fn dj_mix_follows_a_drifting_drummer() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("out.wav");
    let b = dir.path().join("in.wav");
    // Saliente: 100 BPM hasta 30 s, luego acelera poco a poco hasta 103.
    let mut beats_a = Vec::new();
    let mut t: f64 = 0.3;
    while t < 60.0 {
        beats_a.push(t);
        let bpm: f64 = if t < 30.0 { 100.0 } else { (100.0 + (t - 30.0) * 0.15).min(103.0) };
        t += 60.0 / bpm;
    }
    let beats_b: Vec<f64> = (0..).map(|k| 0.5 + k as f64 * 0.625).take_while(|t| *t < 50.0).collect();
    drum_wav(&a, 44_100, &beats_a, 60.0);
    drum_wav(&b, 48_000, &beats_b, 50.0);
    let fa = analyze_full(&a).unwrap();
    let fb = analyze_full(&b).unwrap();
    assert!(fa.has_beat_grid() && fb.has_beat_grid());
    let settings = DjSettings { bars: 4, bass_swap: false, bpm_sync: true };
    let mix = plan_mix(&dj_track(&fa), &dj_track(&fb), &settings, 20.0).unwrap();
    assert!(mix.out_start_s > 30.0, "{mix:?}");
    let rate = bpm_sync_match(fa.bpm.unwrap(), 100.0).map(|m| m.rate).unwrap();
    let plan = DjPlan::new(MediaLocation::local(&a), MediaLocation::local(&b), &mix);
    let seek = ((mix.out_start_s - 3.0) * 1000.0) as u64;
    let secs = 3.0 / rate + mix.fade_track_s / rate + 0.5;
    let o = render_dj_mix(&a, &b, &plan, rate, true, seek, secs, DjSolo::Outgoing).unwrap();
    let n = render_dj_mix(&a, &b, &plan, rate, true, seek, secs, DjSolo::Incoming).unwrap();
    let to = click_onsets(&o.samples, o.rate as f64);
    let ti = click_onsets(&n.samples, n.rate as f64);
    let mut errs = Vec::new();
    for t in &ti {
        if let Some(near) = to.iter().copied().min_by(|x, y| (x - t).abs().total_cmp(&(y - t).abs())) {
            if (near - t).abs() < 0.2 {
                errs.push((t - near) * 1000.0);
            }
        }
    }
    eprintln!("errores ms: {:?}", errs.iter().map(|e| e.round() as i64).collect::<Vec<_>>());
    assert!(errs.len() >= 10, "{errs:?}");
    let mean = errs.iter().map(|e| e.abs()).sum::<f64>() / errs.len() as f64;
    let worst = errs.iter().fold(0.0f64, |m, e| m.max(e.abs()));
    assert!(mean < 5.0 && worst < 12.0, "medio {mean:.1} ms, peor {worst:.1} ms");

    // Las dos juntas, fuertes (+6 dB): sin recorte (limitador a −1 dBFS),
    // y con la velocidad cambiando solo en rampas suaves.
    let mut both = render_dj_mix(&a, &b, &plan, rate, true, seek, secs, DjSolo::Both).unwrap();
    let mut dsp = rustamp_audio::dsp::DspChain::new(both.rate);
    dsp.set_normalization_gain_db(6.0);
    dsp.process_interleaved(&mut both.stereo, 2);
    let peak = both.stereo.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(peak <= rustamp_audio::dsp::LIMIT_CEILING + 1e-3, "pico {peak}");
    let from = both.mix_start.unwrap() / 441 + 2;
    let jump = both.block_rate[from..].windows(2).map(|w| (w[1] / w[0] - 1.0).abs()).fold(0.0f64, f64::max);
    assert!(jump < 0.0005, "salto de velocidad {:.3} %", jump * 100.0);
}

/// Graba mezclas DJ reales a WAV para escucharlas y medirlas:
/// RUSTAMP_DJ_FILES=lista.txt RUSTAMP_DJ_WAV=carpeta cargo test ... dump_real_mixes -- --ignored
#[test]
#[ignore]
fn dump_real_mixes() {
    let (Ok(list), Ok(dir)) = (std::env::var("RUSTAMP_DJ_FILES"), std::env::var("RUSTAMP_DJ_WAV")) else { return };
    let paths: Vec<String> = std::fs::read_to_string(list).unwrap().lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
    let n = std::env::var("RUSTAMP_DJ_N").ok().and_then(|v| v.parse().ok()).unwrap_or(3usize);
    for i in 0..n.min(paths.len()) {
        let j = (i + 1) % paths.len();
        let a = analyze_full(Path::new(&paths[i])).unwrap();
        let b = analyze_full(Path::new(&paths[j])).unwrap();
        let settings = DjSettings { bars: 8, bass_swap: true, bpm_sync: true };
        let Ok(mix) = plan_mix(&dj_track(&a), &dj_track(&b), &settings, 0.0) else { continue };
        let rate = bpm_sync_match(a.bpm.unwrap(), 100.0).map(|m| m.rate).unwrap_or(1.0);
        let plan = DjPlan::new(MediaLocation::local(&paths[i]), MediaLocation::local(&paths[j]), &mix);
        let seek = ((mix.out_start_s - 6.0).max(0.0) * 1000.0) as u64;
        let secs = 6.0 / rate + mix.fade_track_s / rate + 6.0;
        let r = render_dj_mix(Path::new(&paths[i]), Path::new(&paths[j]), &plan, rate, true, seek, secs, DjSolo::Both).unwrap();
        // Como en la app: normalizar la saliente a −5 LUFS (sin pasar de 0 dB
        // de pico) y la cadena DSP con el limitador.
        let norm = (-5.0 - a.lufs.unwrap_or(-14.0)).min(-a.sample_peak_db.unwrap_or(0.0)) as f32;
        let mut dsp = rustamp_audio::dsp::DspChain::new(r.rate);
        dsp.set_normalization_gain_db(norm);
        let mut r = r;
        dsp.process_interleaved(&mut r.stereo, 2);
        let out = Path::new(&dir).join(format!("mix{i}.wav"));
        let spec = hound::WavSpec { channels: 2, sample_rate: r.rate, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
        let mut w = hound::WavWriter::create(&out, spec).unwrap();
        for v in &r.stereo {
            w.write_sample(*v).unwrap();
        }
        w.finalize().unwrap();
        // Desde el bloque siguiente al cambio de pista principal.
        let from = r.mix_start.unwrap_or(0) / 441 + 2;
        let jump = r.block_rate[from.min(r.block_rate.len())..].windows(2).map(|w| (w[1] / w[0] - 1.0).abs()).fold(0.0f64, f64::max);
        let rates: Vec<String> = r.block_rate.iter().step_by(5).map(|v| format!("{v:.4}")).collect();
        std::fs::write(Path::new(&dir).join(format!("mix{i}.rates")), rates.join(" ")).unwrap();
        let mut us = r.block_us.clone();
        us.sort();
        eprintln!(
            "{} mix@{:.2}s rate {rate:.4} ratio {:.4} · mayor cambio de velocidad entre bloques {:.4}% · bloque µs p50 {} p99 {} max {} (límite 9187)",
            out.display(),
            r.mix_start.unwrap_or(0) as f64 / r.rate as f64,
            mix.tempo_ratio,
            jump * 100.0,
            us[us.len() / 2],
            us[us.len() * 99 / 100],
            us[us.len() - 1]
        );
    }
}
