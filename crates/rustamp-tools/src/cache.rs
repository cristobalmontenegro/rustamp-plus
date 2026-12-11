//! Caché del análisis forense (BPM y LUFS).
//!
//! Medir BPM y volumen es caro: decodificar la pista entera (~0.5 s por pista).
//! Para no repetirlo en cada arranque, los resultados se guardan en
//! `analysis.json` dentro del directorio de configuración. La clave es la ruta
//! absoluta del archivo y se invalida si cambian su tamaño o su fecha de
//! modificación, de modo que una pista retocada se vuelve a analizar.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::config;

/// Datos forenses de una pista, con la firma del archivo que los validó.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalysisEntry {
    pub size_bytes: u64,
    /// Fecha de modificación en segundos desde la época UNIX.
    pub modified_secs: u64,
    #[serde(default)]
    pub bpm: Option<u32>,
    #[serde(default)]
    pub loudness_lufs: Option<f64>,
    /// Versión del analizador que produjo estos datos. La 1 usaba el rango
    /// por defecto de `bpm` (84–146 BPM), que doblaba baladas y cortaba
    /// tempos rápidos; desde la 2 se analiza con `-m 40 -x 240`.
    #[serde(default = "default_analyzer_version")]
    pub analyzer_version: u32,
    /// Huella Chromaprint en bruto (fpcalc -json), si se calculó.
    #[serde(default)]
    pub fingerprint: Option<String>,
    /// Duración en segundos según fpcalc, para reusar el bucket de duración.
    #[serde(default)]
    pub fp_duration: Option<f64>,
    /// Id de grabación de AcoustID (lo que identifica la misma canción
    /// re-codificada), si se consultó y hubo resultado.
    #[serde(default)]
    pub recording_id: Option<String>,
    /// Análisis completo (tempo, tono, volumen, picos, estado…).
    #[serde(default)]
    pub full: Option<crate::analysis::FullAnalysis>,
}

/// Versión actual del analizador de BPM.
pub const ANALYZER_VERSION: u32 = 2;

fn default_analyzer_version() -> u32 {
    // Las entradas antiguas, sin el campo, fueron medidas con el rango
    // roto de `bpm`: se tratan como versión 1 y se invalida su BPM.
    1
}

impl AnalysisEntry {
    /// ¿Siguen coincidiendo tamaño y fecha con el archivo actual?
    pub fn matches(&self, path: &Path) -> bool {
        let Ok(metadata) = fs::metadata(path) else {
            return false;
        };
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        self.size_bytes == metadata.len() && self.modified_secs == modified
    }
}

/// Conjunto de análisis guardados, indexado por ruta absoluta.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AnalysisCache {
    #[serde(default)]
    pub entries: BTreeMap<String, AnalysisEntry>,
}

impl AnalysisCache {
    /// Carga `analysis.json`; si no existe o está dañado, devuelve una caché vacía.
    pub fn load() -> Self {
        let Ok(path) = cache_path() else {
            return Self::default();
        };
        Self::load_from(&path).unwrap_or_else(|error| {
            eprintln!("⚠️  No se pudo leer {}: {error}", path.display());
            Self::default()
        })
    }

    pub fn load_from(path: &Path) -> Result<Self> {
        match fs::read_to_string(path) {
            Ok(contents) => {
                let mut cache: AnalysisCache = serde_json::from_str(&contents)
                    .with_context(|| format!("{} no contiene JSON válido", path.display()))?;
                // BPM medidos con el rango roto (versión 1): se descartan
                // para que la próxima analice la pista con el rango ampliado.
                for entry in cache.entries.values_mut() {
                    if entry.analyzer_version < ANALYZER_VERSION {
                        entry.bpm = None;
                        entry.analyzer_version = ANALYZER_VERSION;
                    }
                }
                Ok(cache)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error).with_context(|| format!("no se pudo leer {}", path.display())),
        }
    }

    /// Guarda la caché en el directorio de configuración.
    pub fn save(&self) -> Result<PathBuf> {
        let path = cache_path()?;
        self.save_to(&path)?;
        Ok(path)
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("no se pudo crear {}", parent.display()))?;
        }
        let contents = serde_json::to_string_pretty(self)?;
        fs::write(path, contents)
            .with_context(|| format!("no se pudo escribir {}", path.display()))?;
        Ok(())
    }

    /// Devuelve el análisis guardado solo si la firma del archivo coincide.
    pub fn get(&self, path: &Path) -> Option<&AnalysisEntry> {
        self.entries
            .get(&key_for(path))
            .filter(|entry| entry.matches(path))
    }

    /// Guarda o actualiza el análisis de una pista. Devuelve `true` si había
    /// algo que escribir.
    pub fn insert(
        &mut self,
        path: &Path,
        bpm: Option<u32>,
        loudness_lufs: Option<f64>,
    ) -> bool {
        if bpm.is_none() && loudness_lufs.is_none() {
            return false;
        }
        let Some(entry) = self.entry_mut(path) else {
            return false;
        };
        if bpm.is_some() {
            entry.bpm = bpm;
        }
        if loudness_lufs.is_some() {
            entry.loudness_lufs = loudness_lufs;
        }
        true
    }

    /// Guarda el análisis completo (y de paso BPM y LUFS sueltos, que usan
    /// otras partes). Devuelve `false` si el archivo no existe.
    pub fn insert_full(&mut self, path: &Path, full: crate::analysis::FullAnalysis) -> bool {
        let Some(entry) = self.entry_mut(path) else {
            return false;
        };
        if let Some(bpm) = full.bpm {
            entry.bpm = Some(bpm.round() as u32);
        }
        if full.lufs.is_some() {
            entry.loudness_lufs = full.lufs;
        }
        entry.full = Some(full);
        true
    }

    /// Análisis completo vigente (firma del archivo y versión al día).
    pub fn get_full(&self, path: &Path) -> Option<&crate::analysis::FullAnalysis> {
        self.get(path)?
            .full
            .as_ref()
            .filter(|f| f.version == crate::analysis::FULL_ANALYSIS_VERSION)
    }

    /// Guarda la huella Chromaprint y/o el id de grabación AcoustID de una
    /// pista. Devuelve `true` si había algo que escribir.
    pub fn insert_fingerprint(
        &mut self,
        path: &Path,
        fingerprint: Option<&str>,
        fp_duration: Option<f64>,
        recording_id: Option<&str>,
    ) -> bool {
        if fingerprint.is_none() && fp_duration.is_none() && recording_id.is_none() {
            return false;
        }
        let Some(entry) = self.entry_mut(path) else {
            return false;
        };
        if fingerprint.is_some() {
            entry.fingerprint = fingerprint.map(str::to_string);
        }
        if fp_duration.is_some() {
            entry.fp_duration = fp_duration;
        }
        if recording_id.is_some() {
            entry.recording_id = recording_id.map(str::to_string);
        }
        true
    }

    /// Obtiene (o crea) la entrada viva de una pista, refrescando su firma
    /// de tamaño/fecha.
    fn entry_mut(&mut self, path: &Path) -> Option<&mut AnalysisEntry> {
        let Ok(metadata) = fs::metadata(path) else {
            return None;
        };
        let modified_secs = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        let key = key_for(path);
        let entry = self.entries.entry(key).or_insert(AnalysisEntry {
            size_bytes: metadata.len(),
            modified_secs,
            bpm: None,
            loudness_lufs: None,
            analyzer_version: ANALYZER_VERSION,
            fingerprint: None,
            fp_duration: None,
            recording_id: None,
            full: None,
        });
        entry.size_bytes = metadata.len();
        entry.modified_secs = modified_secs;
        entry.analyzer_version = ANALYZER_VERSION;
        Some(entry)
    }

    /// Elimina entradas de archivos que ya no existen o que cambiaron.
    pub fn prune(&mut self) {
        self.entries
            .retain(|key, entry| entry.matches(Path::new(key)));
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

fn cache_path() -> Result<PathBuf> {
    Ok(config::config_dir()?.join("analysis.json"))
}

/// Clave estable para la caché: ruta absoluta cuando se puede resolver.
fn key_for(path: &Path) -> String {
    fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .display()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn cache_roundtrips_through_json() {
        let dir = tempfile::tempdir().expect("carpeta temporal");
        let audio = dir.path().join("pista.mp3");
        fs::write(&audio, b"datos").expect("archivo de prueba");

        let mut cache = AnalysisCache::default();
        assert!(cache.insert(&audio, Some(128), Some(-12.5)));
        assert_eq!(cache.len(), 1);

        let stored = cache.get(&audio).expect("análisis guardado");
        assert_eq!(stored.bpm, Some(128));
        assert_eq!(stored.loudness_lufs, Some(-12.5));

        let path = dir.path().join("analysis.json");
        cache.save_to(&path).expect("guardar caché");
        let loaded = AnalysisCache::load_from(&path).expect("leer caché");
        assert_eq!(loaded.len(), 1);
        assert!(loaded.get(&audio).is_some());
    }

    #[test]
    fn changing_the_file_invalidates_the_entry() {
        let dir = tempfile::tempdir().expect("carpeta temporal");
        let audio = dir.path().join("pista.mp3");
        fs::write(&audio, b"datos").expect("archivo de prueba");

        let mut cache = AnalysisCache::default();
        cache.insert(&audio, Some(96), None);

        // Al cambiar el contenido (y por tanto el tamaño) la firma deja de
        // coincidir: la pista se volverá a analizar.
        let mut file = fs::OpenOptions::new()
            .append(true)
            .open(&audio)
            .expect("abrir archivo");
        file.write_all(b"mas datos").expect("ampliar archivo");
        drop(file);

        assert!(cache.get(&audio).is_none());
        cache.prune();
        assert!(cache.is_empty());
    }

    #[test]
    fn empty_results_are_not_stored() {
        let dir = tempfile::tempdir().expect("carpeta temporal");
        let audio = dir.path().join("pista.mp3");
        fs::write(&audio, b"datos").expect("archivo de prueba");
        let mut cache = AnalysisCache::default();
        assert!(!cache.insert(&audio, None, None));
        assert!(cache.is_empty());
    }

    #[test]
    fn missing_file_yields_empty_cache() {
        let dir = tempfile::tempdir().expect("carpeta temporal");
        let path = dir.path().join("no-existe.json");
        let cache = AnalysisCache::load_from(&path).expect("sin archivo no es error");
        assert!(cache.is_empty());
    }
}
