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
    fn new(name: &str, preamp_db: f32, bands_db: [f32; EQ_BAND_COUNT]) -> Self {
        Self { name: name.into(), preamp_db, bands_db }
    }

    /// Presets incluidos (curvas propias, en el espíritu de los de Winamp).
    /// Bandas: 70, 180, 320, 600 Hz, 1, 3, 6, 12, 14, 16 kHz.
    pub fn builtin_presets() -> Vec<Self> {
        vec![
            Self::new("Flat", 0.0, [0.0; EQ_BAND_COUNT]),
            Self::new("Rock", -2.0, [4.5, 3.0, -1.5, -3.0, -1.0, 1.5, 4.0, 5.0, 5.0, 5.0]),
            Self::new("Pop", -1.0, [-1.0, 2.0, 3.5, 4.0, 2.5, 0.0, -1.0, -1.5, -1.5, -1.5]),
            Self::new("Classical", 0.0, [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -4.0, -4.0, -4.0, -6.0]),
            Self::new("Dance", -2.0, [6.0, 5.0, 2.0, 0.0, 0.0, -3.0, -4.0, -4.0, 0.0, 0.0]),
            Self::new("Club", -1.0, [0.0, 0.0, 4.0, 3.0, 3.0, 3.0, 2.0, 0.0, 0.0, 0.0]),
            Self::new("Party", -2.0, [4.5, 4.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 4.5, 4.5]),
            Self::new("Reggae", 0.0, [0.0, 0.0, -0.5, -3.5, 0.0, 3.5, 3.5, 0.0, 0.0, 0.0]),
            Self::new("Ska", -2.0, [-1.5, -3.0, -2.5, 0.0, 2.5, 3.5, 5.0, 5.5, 6.0, 5.5]),
            Self::new("Soft", -3.0, [3.0, 1.0, -1.0, -2.0, -1.0, 2.5, 5.0, 6.0, 6.5, 7.0]),
            Self::new("Soft Rock", -1.0, [2.5, 2.5, 1.5, -0.5, -2.5, -3.0, -2.0, -0.5, 1.5, 5.0]),
            Self::new("Techno", -2.0, [5.0, 3.5, 0.0, -3.0, -2.5, 0.0, 5.0, 5.5, 5.5, 5.0]),
            Self::new("Full Bass", -4.0, [6.0, 6.0, 6.0, 3.5, 1.0, -3.0, -6.0, -7.0, -7.5, -7.5]),
            Self::new("Full Treble", -5.0, [-6.0, -6.0, -6.0, -2.5, 1.5, 6.0, 9.0, 9.0, 9.0, 9.5]),
            Self::new("Bass & Treble", -3.0, [4.5, 3.5, 0.0, -4.5, -3.0, 1.0, 5.0, 7.0, 7.5, 7.5]),
            Self::new("Headphones", -4.0, [3.0, 7.0, 3.5, -2.0, -1.5, 1.0, 3.0, 6.0, 8.0, 9.0]),
            Self::new("Large Hall", -2.0, [6.0, 6.0, 3.5, 3.5, 0.0, -3.0, -3.0, -3.0, 0.0, 0.0]),
            Self::new("Live", -1.0, [-3.0, 0.0, 2.5, 3.0, 3.0, 3.0, 2.5, 1.5, 1.5, 1.5]),
        ]
    }

    /// Busca un preset por nombre (primero los del usuario).
    pub fn find(name: &str, user: &[Self]) -> Option<Self> {
        user.iter()
            .find(|p| p.name == name)
            .cloned()
            .or_else(|| Self::builtin_presets().into_iter().find(|p| p.name == name))
    }

    pub fn from_equalizer(name: &str, eq: &Equalizer) -> Self {
        Self::new(name, eq.preamp_db, eq.bands_db)
    }

    pub fn apply_to(&self, eq: &mut Equalizer) {
        eq.preamp_db = self.preamp_db.clamp(-12.0, 12.0);
        for (dst, src) in eq.bands_db.iter_mut().zip(self.bands_db) {
            *dst = src.clamp(-12.0, 12.0);
        }
    }
}

/// Presets guardados por el usuario (`eq_presets.json`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UserEqPresets {
    pub presets: Vec<EqualizerPreset>,
}

impl PartialEq for EqualizerPreset {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.preamp_db == other.preamp_db && self.bands_db == other.bands_db
    }
}

impl UserEqPresets {
    pub fn path() -> std::path::PathBuf {
        crate::config::AppConfig::config_dir().join("eq_presets.json")
    }

    pub fn load() -> Self {
        Self::load_from(&Self::path())
    }

    pub fn load_from(path: &std::path::Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        self.save_to(&Self::path())
    }

    pub fn save_to(&self, path: &std::path::Path) -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        crate::session::write_atomic(path, text.as_bytes())
    }

    /// Guarda (o reemplaza, si ya existe con ese nombre) un preset del
    /// usuario. Un nombre igual al de un preset incluido se distingue con
    /// " (mío)". Devuelve el nombre final.
    pub fn upsert(&mut self, name: &str, eq: &Equalizer) -> String {
        let mut name = name.trim().to_string();
        if name.is_empty() {
            name = format!("Preset {}", self.presets.len() + 1);
        }
        if EqualizerPreset::builtin_presets().iter().any(|p| p.name == name) {
            name = format!("{name} (mío)");
        }
        let preset = EqualizerPreset::from_equalizer(&name, eq);
        match self.presets.iter_mut().find(|p| p.name == name) {
            Some(existing) => *existing = preset,
            None => self.presets.push(preset),
        }
        name
    }

    pub fn remove(&mut self, name: &str) -> bool {
        let before = self.presets.len();
        self.presets.retain(|p| p.name != name);
        self.presets.len() != before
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

    #[test]
    fn builtin_presets_are_unique_and_in_range() {
        let all = EqualizerPreset::builtin_presets();
        assert_eq!(all.len(), 18);
        let mut names: Vec<_> = all.iter().map(|p| p.name.clone()).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), all.len());
        for p in &all {
            assert!(p.bands_db.iter().chain([&p.preamp_db]).all(|g| g.abs() <= 12.0), "{}", p.name);
        }
    }

    #[test]
    fn user_presets_save_replace_delete_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("eq_presets.json");
        let mut user = UserEqPresets::default();
        let mut eq = Equalizer::default();
        eq.bands_db[0] = 5.0;
        assert_eq!(user.upsert("Mi bajo", &eq), "Mi bajo");
        eq.bands_db[0] = 7.0;
        assert_eq!(user.upsert("Mi bajo", &eq), "Mi bajo");
        assert_eq!(user.presets.len(), 1);
        assert_eq!(user.presets[0].bands_db[0], 7.0);
        assert_eq!(user.upsert("Rock", &eq), "Rock (mío)");
        user.save_to(&path).unwrap();
        let loaded = UserEqPresets::load_from(&path);
        assert_eq!(loaded, user);
        assert_eq!(EqualizerPreset::find("Mi bajo", &loaded.presets).unwrap().bands_db[0], 7.0);
        assert!(EqualizerPreset::find("Techno", &loaded.presets).is_some());
        let mut loaded = loaded;
        assert!(loaded.remove("Mi bajo"));
        assert!(!loaded.remove("Mi bajo"));
        assert_eq!(loaded.presets.len(), 1);
    }
}
