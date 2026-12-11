use serde::{Deserialize, Serialize};

pub const EQ_BAND_COUNT: usize = 10;

/// Classic 10-band EQ center frequencies (Hz).
pub const EQ_BAND_FREQUENCIES: [f32; EQ_BAND_COUNT] =
    [70.0, 180.0, 320.0, 600.0, 1000.0, 3000.0, 6000.0, 12000.0, 14000.0, 16000.0];

/// EQ band gain in dB (-12.0 .. +12.0).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Equalizer {
    pub enabled: bool,
    pub preamp_db: f32,
    pub bands_db: [f32; EQ_BAND_COUNT],
    pub crossfade_ms: u32,
}

impl Default for Equalizer {
    fn default() -> Self {
        Self {
            enabled: true,
            preamp_db: 0.0,
            bands_db: [0.0; EQ_BAND_COUNT],
            crossfade_ms: 2000,
        }
    }
}

impl Equalizer {
    pub fn band_frequency(index: usize) -> Option<f32> {
        EQ_BAND_FREQUENCIES.get(index).copied()
    }

    pub fn set_band_db(&mut self, index: usize, db: f32) {
        if let Some(band) = self.bands_db.get_mut(index) {
            *band = db.clamp(-12.0, 12.0);
        }
    }

    pub fn band_db(&self, index: usize) -> f32 {
        self.bands_db.get(index).copied().unwrap_or(0.0)
    }

    pub fn linear_preamp_gain(&self) -> f32 {
        10_f32.powf(self.preamp_db / 20.0)
    }

    pub fn linear_band_gain(index: usize, db: f32) -> f32 {
        let _ = index;
        10_f32.powf(db / 20.0)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EqualizerPreset {
    pub name: String,
    pub preamp_db: f32,
    pub bands_db: [f32; EQ_BAND_COUNT],
}

impl EqualizerPreset {
    pub fn builtin_presets() -> Vec<Self> {
        vec![
            Self {
                name: "Flat".into(),
                preamp_db: 0.0,
                bands_db: [0.0; EQ_BAND_COUNT],
            },
            Self {
                name: "Rock".into(),
                preamp_db: 0.0,
                bands_db: [4.0, 3.0, 2.0, 0.0, -1.0, 0.0, 2.0, 3.0, 4.0, 4.0],
            },
            Self {
                name: "Pop".into(),
                preamp_db: 0.0,
                bands_db: [-1.0, 2.0, 4.0, 4.0, 2.0, 0.0, -1.0, -1.0, -1.0, -1.0],
            },
            Self {
                name: "Classical".into(),
                preamp_db: 0.0,
                bands_db: [4.0, 3.0, 2.0, 0.0, 0.0, 0.0, 0.0, 2.0, 3.0, 4.0],
            },
            Self {
                name: "Dance".into(),
                preamp_db: 0.0,
                bands_db: [6.0, 4.0, 2.0, 0.0, 0.0, -2.0, -3.0, -3.0, 0.0, 0.0],
            },
        ]
    }

    pub fn apply_to(&self, eq: &mut Equalizer) {
        eq.preamp_db = self.preamp_db;
        eq.bands_db = self.bands_db;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eq_band_frequencies_count() {
        assert_eq!(EQ_BAND_FREQUENCIES.len(), EQ_BAND_COUNT);
        assert!((EQ_BAND_FREQUENCIES[0] - 70.0).abs() < f32::EPSILON);
    }

    #[test]
    fn preset_flat_is_zero() {
        let flat = EqualizerPreset::builtin_presets()
            .into_iter()
            .find(|p| p.name == "Flat")
            .unwrap();
        assert!(flat.bands_db.iter().all(|&g| g == 0.0));
    }
}
