//! Estado de la sesión: todo lo que debe seguir igual al cerrar y volver a
//! abrir (velocidad, modos, EQ, ventanas, pista y posición…).
//!
//! Se guarda en `session.json` dentro de la carpeta de configuración, con
//! escritura atómica (archivo temporal + renombrar). Un archivo que falta o
//! está dañado no rompe el arranque: se usan los valores por defecto y el
//! archivo dañado se conserva como `session.json.bad`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::eq::Equalizer;
use crate::events::{RepeatMode, TimeDisplayMode};

/// Escribe `bytes` en `path` sin dejar nunca un archivo a medias: primero en
/// un temporal en la misma carpeta y luego se renombra encima.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(dir)?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    let tmp = dir.join(format!(".{name}.tmp-{}", std::process::id()));
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(err) => {
            let _ = std::fs::remove_file(&tmp);
            Err(err)
        }
    }
}

/// Posición, tamaño y visibilidad de una ventana.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowState {
    pub x: i32,
    pub y: i32,
    pub visible: bool,
    /// Tamaño elegido por el usuario (solo ventanas redimensionables).
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
}

/// Crossfade máximo (30 s).
pub const MAX_CROSSFADE_MS: u32 = 30_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionState {
    pub playback_rate: f64,
    pub pitch_lock: bool,
    pub repeat: RepeatMode,
    pub time_display: TimeDisplayMode,
    pub mix_enabled: bool,
    /// Duración elegida del crossfade (0–30 s), aunque la mezcla esté apagada.
    pub crossfade_ms: u32,
    pub normalize_enabled: bool,
    pub normalize_target_lufs: f64,
    /// Normalizar por álbum (false = por pista).
    pub normalize_album: bool,
    /// Sin mezcla: cambio de pista sin silencio (gapless).
    pub gapless: bool,
    /// Transposición en semitonos (−12…+12).
    pub transpose_semitones: f64,
    /// Calidad del pitch fijo: 0 rápida, 1 normal, 2 alta.
    pub stretch_quality: u8,
    pub bpm_sync_enabled: bool,
    pub bpm_sync_target_bpm: f64,
    pub favorites_filter: bool,
    pub equalizer: Equalizer,
    /// Preset de EQ elegido por última vez (si lo hay).
    pub eq_preset: Option<String>,
    pub settings_tab: usize,
    /// Ventanas por nombre (`main`, `playlist`, `eq`, …).
    pub windows: BTreeMap<String, WindowState>,
    /// Pista que sonaba (ruta o URL) y posición, para retomarla en pausa.
    pub track: Option<String>,
    pub position_ms: u64,
    /// Buscar créditos y biografía en internet (Track Info).
    pub online_info: bool,
    /// Buscar letras en LRCLIB (internet). Apagado por defecto.
    pub lyrics_online: bool,
    /// Guardar como .lrc la letra encontrada en internet (nunca sobrescribe).
    pub lyrics_autosave: bool,
    /// Analyze de la playlist también busca letras.
    pub lyrics_analyze: bool,
    /// Desfase de la letra por pista (ruta → ms).
    pub lyrics_offsets: BTreeMap<String, i64>,
    /// Modo DJ: mezclas con los beats alineados.
    pub dj_enabled: bool,
    /// Compases de la mezcla DJ (4, 8, 16 o 32).
    pub dj_bars: u32,
    /// Intercambio de graves a mitad de la mezcla DJ.
    pub dj_bass_swap: bool,
    /// Puntos de entrada/salida elegidos a mano (ruta → cue).
    pub dj_cues: BTreeMap<String, crate::dj::DjCue>,
}

impl Default for SessionState {
    fn default() -> Self {
        Self {
            playback_rate: 1.0,
            pitch_lock: false,
            repeat: RepeatMode::Off,
            time_display: TimeDisplayMode::Elapsed,
            mix_enabled: false,
            crossfade_ms: 4000,
            normalize_enabled: false,
            normalize_target_lufs: -14.0,
            normalize_album: false,
            gapless: true,
            transpose_semitones: 0.0,
            stretch_quality: 1,
            bpm_sync_enabled: false,
            bpm_sync_target_bpm: 120.0,
            favorites_filter: false,
            equalizer: Equalizer::default(),
            eq_preset: None,
            settings_tab: 0,
            online_info: true,
            lyrics_online: false,
            lyrics_autosave: false,
            lyrics_analyze: false,
            lyrics_offsets: BTreeMap::new(),
            dj_enabled: false,
            dj_bars: 8,
            dj_bass_swap: true,
            dj_cues: BTreeMap::new(),
            windows: BTreeMap::new(),
            track: None,
            position_ms: 0,
        }
    }
}

impl SessionState {
    pub fn path() -> PathBuf {
        crate::config::AppConfig::config_dir().join("session.json")
    }

    pub fn load() -> Self {
        Self::load_from(&Self::path())
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        match serde_json::from_str::<Self>(&text) {
            Ok(s) => s.sanitized(),
            Err(err) => {
                tracing_warn(&format!("session.json dañado ({err}); se usan valores por defecto"));
                let _ = std::fs::copy(path, path.with_extension("json.bad"));
                Self::default()
            }
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        self.save_to(&Self::path())
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        write_atomic(path, text.as_bytes())
    }

    /// Valores fuera de rango (archivo editado a mano o de otra versión)
    /// se llevan a algo válido.
    pub fn sanitized(mut self) -> Self {
        if !self.playback_rate.is_finite() {
            self.playback_rate = 1.0;
        }
        self.playback_rate = ((self.playback_rate.clamp(0.10, 4.0)) * 100.0).round() / 100.0;
        self.normalize_target_lufs = crate::sync::clamp_normalize_lufs(self.normalize_target_lufs);
        self.bpm_sync_target_bpm = crate::sync::clamp_bpm(self.bpm_sync_target_bpm);
        self.crossfade_ms = self.crossfade_ms.min(MAX_CROSSFADE_MS);
        self.transpose_semitones = if self.transpose_semitones.is_finite() {
            (self.transpose_semitones.clamp(-12.0, 12.0) * 2.0).round() / 2.0
        } else {
            0.0
        };
        self.stretch_quality = self.stretch_quality.min(2);
        if !crate::dj::DJ_BARS.contains(&self.dj_bars) {
            self.dj_bars = 8;
        }
        self.dj_cues.retain(|_, c| !c.is_empty());
        let eq = &mut self.equalizer;
        eq.preamp_db = if eq.preamp_db.is_finite() { eq.preamp_db.clamp(-12.0, 12.0) } else { 0.0 };
        for b in eq.bands_db.iter_mut() {
            *b = if b.is_finite() { b.clamp(-12.0, 12.0) } else { 0.0 };
        }
        self
    }
}

fn tracing_warn(msg: &str) {
    eprintln!("rustamp: {msg}");
}

/// Ajusta la posición de una ventana para que quede visible en algún
/// monitor (`monitors` = rectángulos x, y, ancho, alto). Si no toca
/// ninguno (pantalla desconectada) se lleva al primero.
pub fn clamp_to_monitors(
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    monitors: &[(i32, i32, u32, u32)],
) -> (i32, i32) {
    if monitors.is_empty() {
        return (x, y);
    }
    // Basta con que se vea un trozo razonable (la barra de título).
    let grab = 32i32;
    let visible_on = |m: &(i32, i32, u32, u32)| {
        let (mx, my, mw, mh) = (m.0, m.1, m.2 as i32, m.3 as i32);
        x + w as i32 > mx + grab && x < mx + mw - grab && y >= my - 4 && y < my + mh - grab
    };
    if monitors.iter().any(visible_on) {
        return (x, y);
    }
    // El monitor más cercano al punto guardado.
    let m = monitors
        .iter()
        .min_by_key(|m| {
            let cx = x.clamp(m.0, m.0 + m.2 as i32);
            let cy = y.clamp(m.1, m.1 + m.3 as i32);
            (cx - x).unsigned_abs() as u64 + (cy - y).unsigned_abs() as u64
        })
        .unwrap();
    let max_x = m.0 + (m.2 as i32 - w as i32).max(0);
    let max_y = m.1 + (m.3 as i32 - h as i32).max(0);
    (x.clamp(m.0, max_x), y.clamp(m.1, max_y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_keeps_everything() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.json");
        let mut s = SessionState::default();
        s.playback_rate = 1.37;
        s.pitch_lock = true;
        s.repeat = RepeatMode::All;
        s.mix_enabled = true;
        s.normalize_enabled = true;
        s.normalize_target_lufs = -16.0;
        s.bpm_sync_enabled = true;
        s.bpm_sync_target_bpm = 128.0;
        s.equalizer.preamp_db = 3.5;
        s.equalizer.bands_db[2] = -6.0;
        s.equalizer.enabled = false;
        s.eq_preset = Some("Rock".into());
        s.settings_tab = 2;
        s.windows.insert(
            "eq".into(),
            WindowState { x: 10, y: 300, visible: true, width: None, height: None },
        );
        s.windows.insert(
            "playlist".into(),
            WindowState { x: 10, y: 500, visible: false, width: Some(400), height: Some(600) },
        );
        s.track = Some("/music/a.mp3".into());
        s.position_ms = 61_500;
        s.save_to(&path).unwrap();
        assert_eq!(SessionState::load_from(&path), s);
    }

    #[test]
    fn missing_or_corrupt_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.json");
        assert_eq!(SessionState::load_from(&path), SessionState::default());
        std::fs::write(&path, "{ esto no es json").unwrap();
        assert_eq!(SessionState::load_from(&path), SessionState::default());
        assert!(dir.path().join("session.json.bad").exists());
        // Campos que faltan: el resto se lee igual.
        std::fs::write(&path, r#"{"playback_rate": 1.5}"#).unwrap();
        let s = SessionState::load_from(&path);
        assert_eq!(s.playback_rate, 1.5);
        assert!(!s.pitch_lock);
    }

    #[test]
    fn out_of_range_values_are_fixed() {
        let mut s = SessionState::default();
        s.playback_rate = 99.0;
        s.equalizer.bands_db[0] = 80.0;
        let s = s.sanitized();
        assert_eq!(s.playback_rate, 4.0);
        assert_eq!(s.equalizer.bands_db[0], 12.0);
    }

    #[test]
    fn atomic_write_replaces_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.json");
        write_atomic(&path, b"uno").unwrap();
        write_atomic(&path, b"dos").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"dos");
        let leftovers = std::fs::read_dir(dir.path()).unwrap().count();
        assert_eq!(leftovers, 1, "no quedan temporales");
    }

    #[test]
    fn windows_on_a_missing_screen_come_back() {
        let monitors = [(0, 0, 1920, 1080)];
        // Visible: se queda.
        assert_eq!(clamp_to_monitors(100, 100, 400, 200, &monitors), (100, 100));
        // En un segundo monitor que ya no está (a la derecha).
        assert_eq!(clamp_to_monitors(2500, 300, 400, 200, &monitors), (1520, 300));
        // Arriba fuera de la pantalla.
        assert_eq!(clamp_to_monitors(100, -500, 400, 200, &monitors), (100, 0));
        // Dos monitores: en el segundo se queda.
        let two = [(0, 0, 1920, 1080), (1920, 0, 1280, 1024)];
        assert_eq!(clamp_to_monitors(2500, 300, 400, 200, &two), (2500, 300));
    }
}
