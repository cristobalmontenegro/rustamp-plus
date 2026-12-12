//! Rangos y cálculos de Normalize y BPM Sync, compartidos por la UI y los temas.

/// Volumen objetivo de Normalize (LUFS integrados).
pub const NORMALIZE_MIN_LUFS: f64 = -30.0;
pub const NORMALIZE_MAX_LUFS: f64 = -5.0;
/// Ganancia máxima que aplica Normalize en cualquier sentido (dB).
pub const NORMALIZE_MAX_GAIN_DB: f64 = 20.0;

/// Tempo objetivo de BPM Sync.
pub const BPM_SYNC_MIN: f64 = 40.0;
pub const BPM_SYNC_MAX: f64 = 240.0;
/// Velocidad mínima y máxima que puede usar BPM Sync.
pub const BPM_SYNC_MIN_RATE: f64 = 0.5;
pub const BPM_SYNC_MAX_RATE: f64 = 2.0;

/// Posición 0..1 de la barra → LUFS en pasos de 0.5.
pub fn normalize_lufs_from_ratio(ratio: f64) -> f64 {
    let v = NORMALIZE_MIN_LUFS + ratio.clamp(0.0, 1.0) * (NORMALIZE_MAX_LUFS - NORMALIZE_MIN_LUFS);
    clamp_normalize_lufs((v * 2.0).round() / 2.0)
}

pub fn normalize_ratio(lufs: f64) -> f64 {
    ((lufs - NORMALIZE_MIN_LUFS) / (NORMALIZE_MAX_LUFS - NORMALIZE_MIN_LUFS)).clamp(0.0, 1.0)
}

pub fn clamp_normalize_lufs(lufs: f64) -> f64 {
    if lufs.is_finite() {
        lufs.clamp(NORMALIZE_MIN_LUFS, NORMALIZE_MAX_LUFS)
    } else {
        -14.0
    }
}

/// Ganancia (dB) que lleva una pista medida a `target`.
pub fn normalize_gain_db(measured_lufs: f64, target_lufs: f64) -> f64 {
    (target_lufs - measured_lufs).clamp(-NORMALIZE_MAX_GAIN_DB, NORMALIZE_MAX_GAIN_DB)
}

/// Posición 0..1 de la barra → BPM entero.
pub fn bpm_from_ratio(ratio: f64) -> f64 {
    (BPM_SYNC_MIN + ratio.clamp(0.0, 1.0) * (BPM_SYNC_MAX - BPM_SYNC_MIN)).round()
}

pub fn bpm_ratio(bpm: f64) -> f64 {
    ((bpm - BPM_SYNC_MIN) / (BPM_SYNC_MAX - BPM_SYNC_MIN)).clamp(0.0, 1.0)
}

pub fn clamp_bpm(bpm: f64) -> f64 {
    if bpm.is_finite() && bpm > 0.0 {
        bpm.round().clamp(BPM_SYNC_MIN, BPM_SYNC_MAX)
    } else {
        120.0
    }
}

/// Cómo se iguala el tempo: a la par, a medio tiempo o a doble tiempo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BpmMatch {
    /// Velocidad a aplicar (ya limitada a 0.5–2.0×).
    pub rate: f64,
    /// 0.5 = la pista se cuenta a medio tiempo, 2.0 = a doble tiempo, 1.0 = igual.
    pub factor: f64,
}

/// Velocidad para llevar `track_bpm` a `target_bpm`. Prueba el tempo tal cual,
/// la mitad y el doble, y se queda con el que menos cambia la velocidad
/// (70 BPM con objetivo 140 → 1.00× contando a doble tiempo).
pub fn bpm_sync_match(track_bpm: f64, target_bpm: f64) -> Option<BpmMatch> {
    if !(track_bpm.is_finite() && track_bpm > 0.0 && target_bpm.is_finite() && target_bpm > 0.0) {
        return None;
    }
    let best = [1.0, 2.0, 0.5]
        .into_iter()
        .map(|factor| (factor, target_bpm / (track_bpm * factor)))
        .min_by(|a, b| a.1.ln().abs().total_cmp(&b.1.ln().abs()))?;
    Some(BpmMatch {
        rate: best.1.clamp(BPM_SYNC_MIN_RATE, BPM_SYNC_MAX_RATE),
        factor: best.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_and_double_time() {
        let m = bpm_sync_match(70.0, 140.0).unwrap();
        assert_eq!(m.factor, 2.0);
        assert!((m.rate - 1.0).abs() < 1e-9);
        let m = bpm_sync_match(174.0, 87.0).unwrap();
        assert_eq!(m.factor, 0.5);
        let m = bpm_sync_match(120.0, 128.0).unwrap();
        assert_eq!(m.factor, 1.0);
        assert!((m.rate - 128.0 / 120.0).abs() < 1e-9);
        // Nunca pasa de 0.5–2.0×.
        let m = bpm_sync_match(100.0, 240.0).unwrap();
        assert!(m.rate <= 2.0 && m.rate >= 0.5);
    }

    #[test]
    fn slider_steps() {
        assert_eq!(normalize_lufs_from_ratio(0.0), -30.0);
        assert_eq!(normalize_lufs_from_ratio(1.0), -5.0);
        assert_eq!(normalize_lufs_from_ratio(0.5), -17.5);
        assert_eq!(bpm_from_ratio(0.0), 40.0);
        assert_eq!(bpm_from_ratio(1.0), 240.0);
        assert_eq!(bpm_from_ratio(0.4), 120.0);
        assert_eq!(normalize_gain_db(-6.0, -14.0), -8.0);
    }
}
