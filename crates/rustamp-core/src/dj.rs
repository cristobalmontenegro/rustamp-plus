//! Modo DJ: dónde empieza y cuánto dura una mezcla con los beats alineados.
//!
//! La saliente empieza a bajar en un tiempo fuerte (su punto de salida) y la
//! entrante arranca en otro tiempo fuerte (su punto de entrada) a la misma
//! velocidad de pulso: los compases de las dos caen juntos durante toda la
//! mezcla. El motor de audio ejecuta el plan con precisión de muestra.

use crate::media_location::MediaLocation;

/// Compases de mezcla permitidos.
pub const DJ_BARS: [u32; 4] = [4, 8, 16, 32];
/// Pulsos por compás (4/4).
pub const BEATS_PER_BAR: usize = 4;
/// Confianza mínima de la rejilla para mezclar con beats.
pub const MIN_CONFIDENCE: f64 = 0.4;
/// Sin BPM Sync, diferencia de tempo máxima que se corrige (±8 %).
pub const MAX_TEMPO_GAP: f64 = 0.08;

/// Lo que el modo DJ necesita saber de una pista.
#[derive(Debug, Clone, Default)]
pub struct DjTrack {
    /// Pulsos (s).
    pub beats: Vec<f64>,
    /// Índice (0–3) del primer tiempo fuerte.
    pub downbeat: usize,
    pub confidence: f64,
    pub duration_s: f64,
    /// Tempo de toda la pista (análisis).
    pub bpm: Option<f64>,
    /// Entrada/salida automáticas (análisis).
    pub auto_in_s: Option<f64>,
    pub auto_out_s: Option<f64>,
    /// Entrada/salida elegidas a mano (Track Info).
    pub cue_in_s: Option<f64>,
    pub cue_out_s: Option<f64>,
}

impl DjTrack {
    fn is_downbeat(&self, k: usize) -> bool {
        k % BEATS_PER_BAR == self.downbeat % BEATS_PER_BAR
    }

    /// Tiempo fuerte más cercano a `t` (índice de pulso).
    pub fn nearest_downbeat(&self, t: f64) -> Option<usize> {
        (0..self.beats.len())
            .filter(|&k| self.is_downbeat(k))
            .min_by(|a, b| (self.beats[*a] - t).abs().total_cmp(&(self.beats[*b] - t).abs()))
    }

    /// Último tiempo fuerte en o antes de `t`.
    fn downbeat_at_or_before(&self, t: f64) -> Option<usize> {
        (0..self.beats.len())
            .filter(|&k| self.is_downbeat(k) && self.beats[k] <= t + 0.02)
            .next_back()
    }

    /// Periodo mediano de los pulsos `from..from+count` (s).
    fn local_period(&self, from: usize, count: usize) -> Option<f64> {
        let to = (from + count).min(self.beats.len().saturating_sub(1));
        let from = from.min(to.saturating_sub(8));
        let mut iv: Vec<f64> = self.beats[from..=to].windows(2).map(|w| w[1] - w[0]).collect();
        if iv.is_empty() {
            return None;
        }
        iv.sort_by(|a, b| a.total_cmp(b));
        Some(iv[iv.len() / 2])
    }

    /// Entrada (índice del tiempo fuerte): la manual o la automática.
    pub fn mix_in_index(&self) -> Option<usize> {
        let t = self.cue_in_s.or(self.auto_in_s).unwrap_or(0.0);
        self.nearest_downbeat(t)
    }

    /// Inicio de la salida para `bars` compases: la manual (es el inicio) o
    /// la automática (es el final, se resta la mezcla).
    pub fn mix_out_index(&self, bars: u32) -> Option<usize> {
        let beats = bars as usize * BEATS_PER_BAR;
        if let Some(t) = self.cue_out_s {
            return self.nearest_downbeat(t);
        }
        let end_t = self.auto_out_s.unwrap_or(self.duration_s);
        let end = self.downbeat_at_or_before(end_t)?;
        end.checked_sub(beats)
    }
}

/// Ajustes del modo DJ.
#[derive(Debug, Clone, Copy)]
pub struct DjSettings {
    pub bars: u32,
    pub bass_swap: bool,
    /// Con BPM Sync las dos pistas ya van al tempo objetivo: se admite
    /// cualquier diferencia de tempo original.
    pub bpm_sync: bool,
}

/// Mezcla calculada (tiempos de pista, no de reloj).
#[derive(Debug, Clone, PartialEq)]
pub struct DjMix {
    pub out_start_s: f64,
    pub in_start_s: f64,
    /// Velocidad de la entrante = velocidad de la saliente × esto.
    pub tempo_ratio: f64,
    /// Duración de la mezcla en tiempo de la saliente (s).
    pub fade_track_s: f64,
    pub bars: u32,
    pub out_bpm: f64,
    pub in_bpm: f64,
    pub bass_swap: bool,
    /// Pulsos de la saliente durante la mezcla (s) y, en la misma posición,
    /// dónde debe sonar cada uno en la entrante: el motor los mantiene
    /// juntos toda la mezcla aunque el tempo varíe (batería en vivo).
    pub out_beats: Vec<f64>,
    pub in_beats: Vec<f64>,
}

/// Valor de la rejilla en el índice fraccionario `u` (interpola y, fuera
/// de los extremos, sigue el último periodo).
pub fn grid_at(beats: &[f64], u: f64) -> f64 {
    let n = beats.len();
    if n == 0 {
        return 0.0;
    }
    if n == 1 {
        return beats[0];
    }
    let i = (u.floor() as i64).clamp(0, n as i64 - 2) as usize;
    let f = u - i as f64;
    beats[i] + f * (beats[i + 1] - beats[i])
}

/// Índice fraccionario de `t` en la rejilla (inverso de `grid_at`).
pub fn grid_index(beats: &[f64], t: f64) -> f64 {
    let n = beats.len();
    if n < 2 {
        return 0.0;
    }
    let i = match beats.iter().position(|b| *b > t) {
        Some(0) => 0,
        Some(k) => k - 1,
        None => n - 2,
    }
    .min(n - 2);
    let d = (beats[i + 1] - beats[i]).max(1e-9);
    i as f64 + (t - beats[i]) / d
}

/// Calcula la mezcla de `out` (sonando, en `position_s`) a `inc`.
pub fn plan_mix(out: &DjTrack, inc: &DjTrack, s: &DjSettings, position_s: f64) -> Result<DjMix, String> {
    if out.beats.len() < 16 || inc.beats.len() < 16 {
        return Err("sin rejilla de beats".into());
    }
    if out.confidence < MIN_CONFIDENCE || inc.confidence < MIN_CONFIDENCE {
        return Err("ritmo poco claro".into());
    }
    let in_k = inc.mix_in_index().ok_or("sin punto de entrada")?;
    // Compases: los pedidos, o menos si no caben.
    let mut bars = s.bars.clamp(1, 64);
    let (out_k, bars) = loop {
        let n = bars as usize * BEATS_PER_BAR;
        let fits = out
            .mix_out_index(bars)
            .filter(|&k| out.beats[k] > position_s + 2.0)
            .filter(|_| inc.beats.len() > in_k + n);
        if let Some(k) = fits {
            break (k, bars);
        }
        if bars <= 4 {
            return Err("no queda tiempo para mezclar".into());
        }
        bars /= 2;
    };
    let n = bars as usize * BEATS_PER_BAR;
    let p_out = out.local_period(out_k, n).ok_or("sin rejilla")?;
    let p_in = inc.local_period(in_k, n).ok_or("sin rejilla")?;
    // Medio o doble tiempo: el pulso de la entrante cuenta doble o la mitad.
    let raw = p_in / p_out;
    let factor = [1.0, 2.0, 0.5]
        .into_iter()
        .min_by(|a, b| ((raw / a).ln().abs()).total_cmp(&(raw / b).ln().abs()))
        .unwrap();
    let ratio = raw / factor;
    let max_gap = if s.bpm_sync { 0.5 } else { MAX_TEMPO_GAP };
    if (ratio - 1.0).abs() > max_gap {
        return Err(format!("tempos muy distintos ({:.0} y {:.0} BPM)", 60.0 / p_out, 60.0 / p_in));
    }
    let fade_track_s = match out.beats.get(out_k + n) {
        Some(end) => end - out.beats[out_k],
        None => n as f64 * p_out,
    };
    // Rejillas de la mezcla: un pulso más a cada lado para el control.
    let out_beats: Vec<f64> = (0..=n + 2).map(|i| grid_at(&out.beats, out_k as f64 + i as f64 - 1.0)).collect();
    let in_beats: Vec<f64> = (0..=n + 2)
        .map(|i| grid_at(&inc.beats, in_k as f64 + (i as f64 - 1.0) * factor_step(factor)))
        .collect();
    // Velocidad relativa: recta por el inicio (que queda exacto) que mejor
    // empareja los pulsos de toda la mezcla. El motor solo la corrige en
    // rampa lenta; cambiarla pulso a pulso sonaba a cinta estirada.
    let (x0, y0) = (out_beats[1], in_beats[1]);
    let (mut sxy, mut sxx) = (0.0, 0.0);
    for (x, y) in out_beats.iter().zip(&in_beats).skip(1).take(n + 1) {
        sxy += (x - x0) * (y - y0);
        sxx += (x - x0) * (x - x0);
    }
    let fitted = if sxx > 0.0 { sxy / sxx } else { ratio };
    let ratio = if (fitted / ratio - 1.0).abs() < 0.03 { fitted } else { ratio };
    Ok(DjMix {
        out_start_s: out.beats[out_k],
        in_start_s: inc.beats[in_k],
        tempo_ratio: ratio,
        fade_track_s,
        bars,
        out_bpm: 60.0 / p_out,
        in_bpm: 60.0 / p_in,
        bass_swap: s.bass_swap,
        out_beats,
        in_beats,
    })
}

/// Pulsos de la entrante por pulso de la saliente (1, ½ si su rejilla va a
/// medio tiempo, 2 si va a doble).
fn factor_step(factor: f64) -> f64 {
    1.0 / factor
}

/// Lo que el motor de audio ejecuta.
#[derive(Debug, Clone, PartialEq)]
pub struct DjPlan {
    pub out_location: MediaLocation,
    pub in_location: MediaLocation,
    pub out_start_ms: f64,
    pub in_start_ms: f64,
    pub tempo_ratio: f64,
    pub fade_track_ms: f64,
    pub bass_swap: bool,
    /// Rejillas de la mezcla (s), emparejadas pulso a pulso.
    pub out_beats: Vec<f64>,
    pub in_beats: Vec<f64>,
}

impl DjPlan {
    pub fn new(out_location: MediaLocation, in_location: MediaLocation, mix: &DjMix) -> Self {
        Self {
            out_location,
            in_location,
            out_start_ms: mix.out_start_s * 1000.0,
            in_start_ms: mix.in_start_s * 1000.0,
            tempo_ratio: mix.tempo_ratio,
            fade_track_ms: mix.fade_track_s * 1000.0,
            bass_swap: mix.bass_swap,
            out_beats: mix.out_beats.clone(),
            in_beats: mix.in_beats.clone(),
        }
    }
}

/// Punto de mezcla elegido a mano para una pista (ms; `None` = automático).
#[derive(Debug, Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct DjCue {
    pub in_ms: Option<u64>,
    pub out_ms: Option<u64>,
}

impl DjCue {
    pub fn is_empty(&self) -> bool {
        self.in_ms.is_none() && self.out_ms.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(bpm: f64, offset: f64, dur: f64, downbeat: usize) -> DjTrack {
        let p = 60.0 / bpm;
        let beats: Vec<f64> = (0..).map(|k| offset + k as f64 * p).take_while(|t| *t < dur).collect();
        DjTrack {
            beats,
            downbeat,
            confidence: 0.8,
            duration_s: dur,
            auto_in_s: Some(offset + downbeat as f64 * p),
            auto_out_s: Some(dur - 10.0),
            ..Default::default()
        }
    }

    fn settings(bars: u32) -> DjSettings {
        DjSettings { bars, bass_swap: true, bpm_sync: false }
    }

    #[test]
    fn mix_starts_and_ends_on_downbeats() {
        let out = grid(100.0, 0.2, 240.0, 1);
        let inc = grid(98.0, 0.5, 200.0, 2);
        let m = plan_mix(&out, &inc, &settings(8), 100.0).unwrap();
        let k_out = out.beats.iter().position(|b| *b == m.out_start_s).unwrap();
        let k_in = inc.beats.iter().position(|b| *b == m.in_start_s).unwrap();
        assert_eq!(k_out % 4, 1);
        assert_eq!(k_in % 4, 2);
        assert_eq!(m.bars, 8);
        // Termina en el último tiempo fuerte antes de la salida automática.
        assert!(m.out_start_s + m.fade_track_s <= 230.0 + 1e-9);
        assert!(m.out_start_s + m.fade_track_s > 230.0 - 2.4);
        assert!((m.tempo_ratio - 100.0 / 98.0).abs() < 1e-6);
        assert!((m.fade_track_s - 32.0 * 0.6).abs() < 1e-6);
    }

    #[test]
    fn half_time_and_gaps() {
        let out = grid(100.0, 0.0, 240.0, 0);
        // Rejilla a medio tiempo: se cuenta doble.
        let inc = grid(50.5, 0.0, 240.0, 0);
        let m = plan_mix(&out, &inc, &settings(8), 0.0).unwrap();
        assert!((m.tempo_ratio - 100.0 / 101.0).abs() < 1e-6, "{}", m.tempo_ratio);
        // 100 → 120 BPM: demasiado sin BPM Sync, válido con él.
        let fast = grid(120.0, 0.0, 240.0, 0);
        assert!(plan_mix(&out, &fast, &settings(8), 0.0).is_err());
        let s = DjSettings { bpm_sync: true, ..settings(8) };
        assert!(plan_mix(&out, &fast, &s, 0.0).is_ok());
    }

    #[test]
    fn fewer_bars_when_late_and_manual_cues() {
        let out = grid(100.0, 0.0, 240.0, 0);
        let inc = grid(100.0, 0.0, 240.0, 0);
        // 32 compases (76.8 s) ya no caben a 170 s: baja a 16 o menos.
        let m = plan_mix(&out, &inc, &settings(32), 170.0).unwrap();
        assert!(m.bars < 32 && m.out_start_s > 172.0, "{m:?}");
        let mut out2 = out.clone();
        out2.cue_out_s = Some(120.1);
        let mut inc2 = inc.clone();
        inc2.cue_in_s = Some(30.0);
        let m = plan_mix(&out2, &inc2, &settings(8), 0.0).unwrap();
        assert!((m.out_start_s - 120.0).abs() < 1e-9, "{}", m.out_start_s);
        assert!((m.in_start_s - 28.8).abs() < 1e-9 || (m.in_start_s - 31.2).abs() < 1e-9, "{}", m.in_start_s);
        // Rejilla poco fiable: mezcla normal.
        let mut bad = inc.clone();
        bad.confidence = 0.1;
        assert!(plan_mix(&out, &bad, &settings(8), 0.0).is_err());
        // Demasiado tarde para cualquier mezcla.
        assert!(plan_mix(&out, &inc, &settings(4), 228.0).is_err());
    }
}
