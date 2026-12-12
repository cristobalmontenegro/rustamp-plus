//! Contador de reproducciones local (para las playlists inteligentes).
//!
//! Solo se guarda en este equipo (`play_stats.json`); no se envía a ningún
//! sitio. Una reproducción cuenta cuando se escuchó la mitad de la pista o
//! 4 minutos (la regla habitual de los scrobblers).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayStat {
    pub count: u32,
    /// Segundos desde 1970 de la última vez.
    pub last: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PlayStats {
    #[serde(default)]
    tracks: BTreeMap<String, PlayStat>,
}

/// ¿Ya se escuchó lo suficiente para contar?
pub fn counts_as_play(position_ms: u64, duration_ms: u64) -> bool {
    duration_ms >= 30_000 && position_ms >= (duration_ms / 2).min(240_000)
}

impl PlayStats {
    pub fn path() -> PathBuf {
        crate::config::AppConfig::config_dir().join("play_stats.json")
    }

    pub fn load_from(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec(self).unwrap_or_default())?;
        std::fs::rename(tmp, path)
    }

    pub fn record(&mut self, track: &Path, now: u64) {
        let s = self.tracks.entry(track.to_string_lossy().into_owned()).or_default();
        s.count += 1;
        s.last = now;
    }

    pub fn get(&self, track: &Path) -> PlayStat {
        self.tracks.get(track.to_string_lossy().as_ref()).copied().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_or_four_minutes_and_roundtrip() {
        assert!(!counts_as_play(10_000, 20_000), "pistas de menos de 30 s no cuentan");
        assert!(!counts_as_play(59_000, 120_000));
        assert!(counts_as_play(60_000, 120_000));
        assert!(counts_as_play(240_000, 1_200_000), "4 minutos bastan en pistas largas");
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("s/play_stats.json");
        let mut s = PlayStats::default();
        s.record(Path::new("/m/a.mp3"), 5);
        s.record(Path::new("/m/a.mp3"), 9);
        s.save_to(&file).unwrap();
        let back = PlayStats::load_from(&file);
        assert_eq!(back.get(Path::new("/m/a.mp3")), PlayStat { count: 2, last: 9 });
        assert_eq!(back.get(Path::new("/m/b.mp3")).count, 0);
    }
}
