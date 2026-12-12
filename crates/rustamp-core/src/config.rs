use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub dock_pixels: u32,
    pub doublesize: bool,
    pub windowshade: bool,
    pub always_on_top: bool,
    pub crossfade_ms: u32,
    pub eq_enabled: bool,
    pub volume: u8,
    pub balance: u8,
    pub skin_path: Option<String>,
    /// UI scale percent (50..=300, steps of 10). 100% = current comfortable default.
    #[serde(default = "default_ui_scale_percent")]
    pub ui_scale_percent: u32,
    /// Active UI theme id (`dark_studio` default).
    #[serde(default = "default_theme")]
    pub theme: String,
    /// Legacy 1..=4 scale from older builds (ignored on load).
    #[serde(default, alias = "ui_scale")]
    pub legacy_ui_scale: Option<u32>,
    /// Bumps when the meaning of 100% changes so saved percents can be remapped.
    #[serde(default)]
    pub ui_scale_calib: u32,
    /// Normalization gain in dB applied on top of the user's volume (0.0 = off).
    #[serde(default)]
    pub normalization_gain_db: f32,
    /// Sin mezcla: la pista siguiente se abre antes y empieza sin silencio.
    #[serde(default = "default_true")]
    pub gapless: bool,
}

fn default_true() -> bool {
    true
}

fn default_ui_scale_percent() -> u32 {
    100
}

fn default_theme() -> String {
    "dark_studio".into()
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            dock_pixels: 16,
            doublesize: false,
            windowshade: false,
            always_on_top: false,
            crossfade_ms: 2000,
            eq_enabled: true,
            volume: 200,
            balance: 128,
            skin_path: None,
            ui_scale_percent: 100,
            theme: default_theme(),
            legacy_ui_scale: None,
            ui_scale_calib: Self::UI_SCALE_CALIB,
            normalization_gain_db: 0.0,
            gapless: true,
        }
    }
}

impl AppConfig {
    pub const UI_SCALE_MIN: u32 = 50;
    pub const UI_SCALE_MAX: u32 = 300;
    pub const UI_SCALE_STEP: u32 = 10;
    /// Current calibration id. 100% == 1.5× theme layout (former 60% at calib 1).
    pub const UI_SCALE_CALIB: u32 = 2;
    /// Design reference: 100% appearance == this × the theme's 1× layout.
    pub const UI_SCALE_REFERENCE: f32 = 1.5;
    /// Previous reference (calib 1): 100% == 2.5×.
    const UI_SCALE_REFERENCE_CALIB1: f32 = 2.5;

    pub fn config_dir() -> std::path::PathBuf {
        dirs::config_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join("RustAMP")
    }

    pub fn skins_dir() -> std::path::PathBuf {
        Self::config_dir().join("Skins")
    }

    pub fn load() -> Self {
        let path = Self::config_dir().join("config.toml");
        let mut cfg = if path.exists() {
            std::fs::read_to_string(&path)
                .ok()
                .and_then(|s| toml::from_str(&s).ok())
                .unwrap_or_default()
        } else {
            Self::default()
        };

        let _ = cfg.legacy_ui_scale.take();

        // Remap percents when 100% was redefined (2.5× → 1.5×).
        if cfg.ui_scale_calib < Self::UI_SCALE_CALIB {
            let old_ref = Self::UI_SCALE_REFERENCE_CALIB1;
            let new_ref = Self::UI_SCALE_REFERENCE;
            let mapped =
                ((cfg.ui_scale_percent as f32) * old_ref / new_ref).round() as u32;
            cfg.ui_scale_percent = mapped;
            cfg.ui_scale_calib = Self::UI_SCALE_CALIB;
        }

        cfg.ui_scale_percent = Self::clamp_ui_scale_percent(cfg.ui_scale_percent);
        cfg
    }

    pub fn clamp_ui_scale_percent(percent: u32) -> u32 {
        let clamped = percent.clamp(Self::UI_SCALE_MIN, Self::UI_SCALE_MAX);
        let step = Self::UI_SCALE_STEP;
        let snapped = ((clamped + step / 2) / step) * step;
        snapped.clamp(Self::UI_SCALE_MIN, Self::UI_SCALE_MAX)
    }

    /// Scale factor relative to 1× theme layout (100% → 1.5).
    pub fn render_scale_factor(percent: u32) -> f32 {
        let p = Self::clamp_ui_scale_percent(percent) as f32;
        (p / 100.0) * Self::UI_SCALE_REFERENCE
    }

    /// Fixed-point hundredths of layout units (100% → 150).
    pub fn render_scale_x100(percent: u32) -> u32 {
        let p = Self::clamp_ui_scale_percent(percent);
        // percent/100 * 1.5 * 100 = percent * 1.5
        (p * 15) / 10
    }

    pub fn save(&self) -> std::io::Result<()> {
        let dir = Self::config_dir();
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("config.toml");
        let mut out = self.clone();
        out.legacy_ui_scale = None;
        out.ui_scale_calib = Self::UI_SCALE_CALIB;
        crate::session::write_atomic(&path, toml::to_string_pretty(&out).unwrap().as_bytes())
    }
}
