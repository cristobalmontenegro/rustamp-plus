//! Informe de duplicados para la revisión interactiva de la GUI.
//!
//! `rustamp tools dedupe --report informe.json` analiza la biblioteca sin mover
//! ni borrar nada y escribe un JSON con los grupos de duplicados, los archivos
//! únicos y los dañados. La interfaz gráfica lee ese informe para escuchar las
//! copias y decidir manualmente cuáles mover o eliminar.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const DUPLICATES_DIR: &str = "duplicados";

/// Datos de un MP3 que la interfaz necesita para mostrarlo y reproducirlo.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReportFile {
    /// Ruta relativa a la carpeta raíz analizada.
    pub path: String,
    pub name: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub duration_secs: f64,
    #[serde(default)]
    pub bitrate_kbps: Option<u32>,
    #[serde(default)]
    pub sample_rate: Option<u32>,
    #[serde(default)]
    pub channels: Option<u8>,
    #[serde(default)]
    pub artist: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub album: Option<String>,
    #[serde(default)]
    pub genre: Option<String>,
    #[serde(default)]
    pub year: Option<u32>,
    #[serde(default)]
    pub bpm: Option<f64>,
    /// Volumen integrado medido con EBU R128 (crate ebur128) (solo grupos duplicados).
    #[serde(default)]
    pub loudness_lufs: Option<f64>,
    #[serde(default)]
    pub has_art: bool,
    /// Aviso asociado al análisis (por ejemplo, AcoustID no disponible).
    #[serde(default)]
    pub note: Option<String>,
}

impl ReportFile {
    /// «Artista — Título» o, si faltan etiquetas, el nombre del archivo.
    pub fn label(&self) -> String {
        match (&self.artist, &self.title) {
            (Some(artist), Some(title)) => format!("{artist} — {title}"),
            (None, Some(title)) => title.clone(),
            (Some(artist), None) => artist.clone(),
            (None, None) => self.name.clone(),
        }
    }

    pub fn absolute(&self, root: &Path) -> PathBuf {
        root.join(&self.path)
    }

    /// Texto compacto con los datos técnicos más útiles.
    pub fn details(&self) -> String {
        let mut parts = Vec::new();
        if self.duration_secs > 0.0 {
            let total = self.duration_secs.round() as u64;
            parts.push(format!("{:02}:{:02}", total / 60, total % 60));
        }
        if let Some(bitrate) = self.bitrate_kbps {
            parts.push(format!("{bitrate} kbps"));
        }
        if let Some(rate) = self.sample_rate {
            parts.push(format!("{rate} Hz"));
        }
        if let Some(channels) = self.channels {
            parts.push(match channels {
                1 => "mono".to_string(),
                2 => "estéreo".to_string(),
                other => format!("{other} canales"),
            });
        }
        if self.size > 0 {
            parts.push(crate::util::format_bytes(self.size));
        }
        if let Some(year) = self.year {
            parts.push(year.to_string());
        }
        if let Some(bpm) = self.bpm {
            parts.push(format!("{bpm:.0} BPM"));
        }
        if let Some(lufs) = self.loudness_lufs {
            parts.push(format!("{lufs:.1} LUFS"));
        }
        parts.join(" · ")
    }
}

/// Grupo de dos o más archivos que comparten la misma huella perceptual.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReportGroup {
    pub key: String,
    /// Etiqueta legible del grupo (artista y título del primer archivo).
    pub label: String,
    pub files: Vec<ReportFile>,
}

impl ReportGroup {
    /// `true` si el grupo procede de una grabación identificada por AcoustID.
    pub fn from_acoustid(&self) -> bool {
        self.key.starts_with("acoustid:")
    }

    pub fn source_label(&self) -> &'static str {
        if self.from_acoustid() {
            "AcoustID"
        } else {
            "Huella local"
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReportError {
    pub path: String,
    pub message: String,
}

/// Informe completo escrito por `dedupe --report`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DedupeReport {
    pub root: String,
    #[serde(default)]
    pub generated_unix: u64,
    #[serde(default)]
    pub scanned: usize,
    #[serde(default)]
    pub groups: Vec<ReportGroup>,
    #[serde(default)]
    pub singles: Vec<ReportFile>,
    #[serde(default)]
    pub damaged: Vec<ReportFile>,
    #[serde(default)]
    pub errors: Vec<ReportError>,
}

impl DedupeReport {
    /// Agrupa los archivos analizados. Los grupos con una sola copia pasan a
    /// la lista de únicos; el resto se conserva como grupo de duplicados.
    ///
    /// Cada archivo aporta una única clave. Para agrupar por varias señales a
    /// la vez (huella local + AcoustID) usa [`Self::from_entries_keys`].
    pub fn from_entries(
        root: &Path,
        scanned: usize,
        entries: Vec<(String, ReportFile)>,
        damaged: Vec<ReportFile>,
        errors: Vec<ReportError>,
    ) -> Self {
        Self::from_entries_keys(
            root,
            scanned,
            entries
                .into_iter()
                .map(|(key, file)| (vec![key], file))
                .collect(),
            damaged,
            errors,
        )
    }

    /// Agrupa por unión de claves: dos archivos son duplicados si comparten
    /// **cualquier** clave (huella local, grabación de AcoustID, etc.).
    ///
    /// Es importante usar ambas señales: la huella local detecta copias
    /// idénticas aunque AcoustID no responda, y AcoustID detecta la misma
    /// grabación codificada a distinto bitrate, donde las huellas locales
    /// difieren.
    pub fn from_entries_keys(
        root: &Path,
        scanned: usize,
        entries: Vec<(Vec<String>, ReportFile)>,
        damaged: Vec<ReportFile>,
        errors: Vec<ReportError>,
    ) -> Self {
        let (keys, files): (Vec<Vec<String>>, Vec<ReportFile>) =
            entries.into_iter().unzip();
        let mut files: Vec<Option<ReportFile>> = files.into_iter().map(Some).collect();

        // Union-find sobre los índices de archivo. Cada clave compartida une
        // los archivos que la declaran.
        let mut parent: Vec<usize> = (0..files.len()).collect();
        let mut rank = vec![0_u8; files.len()];
        let mut owner: HashMap<&str, usize> = HashMap::new();
        for (index, file_keys) in keys.iter().enumerate() {
            for key in file_keys {
                match owner.get(key.as_str()) {
                    Some(&other) => union(&mut parent, &mut rank, index, other),
                    None => {
                        owner.insert(key.as_str(), index);
                    }
                }
            }
        }

        let mut by_root: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for index in 0..keys.len() {
            let root_index = find(&mut parent, index);
            by_root.entry(root_index).or_default().push(index);
        }

        let mut groups = Vec::new();
        let mut singles = Vec::new();
        for indices in by_root.into_values() {
            // La clave visible del grupo prefiere AcoustID; si no hay, se usa
            // la primera clave local disponible.
            let group_key = indices
                .iter()
                .flat_map(|index| keys[*index].iter())
                .find(|key| key.starts_with("acoustid:"))
                .or_else(|| {
                    indices
                        .iter()
                        .flat_map(|index| keys[*index].iter())
                        .find(|key| key.starts_with("local:"))
                })
                .or_else(|| {
                    indices
                        .iter()
                        .flat_map(|index| keys[*index].iter())
                        .next()
                })
                .cloned()
                .unwrap_or_else(|| "sin-clave".to_string());

            let mut group_files: Vec<ReportFile> =
                indices.iter().filter_map(|index| files[*index].take()).collect();
            sort_files(&mut group_files);

            if group_files.len() > 1 {
                let label = group_files[0].label();
                groups.push(ReportGroup {
                    key: group_key,
                    label,
                    files: group_files,
                });
            } else if let Some(file) = group_files.pop() {
                singles.push(file);
            }
        }
        sort_groups(&mut groups);
        sort_files(&mut singles);

        let mut damaged = damaged;
        sort_files(&mut damaged);

        Self {
            root: root.display().to_string(),
            generated_unix: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_secs())
                .unwrap_or(0),
            scanned,
            groups,
            singles,
            damaged,
            errors,
        }
    }

    pub fn write(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .with_context(|| format!("no se pudo crear {}", parent.display()))?;
            }
        }
        let contents = serde_json::to_string_pretty(self)
            .context("no se pudo serializar el informe de duplicados")?;
        std::fs::write(path, contents)
            .with_context(|| format!("no se pudo escribir el informe {}", path.display()))?;
        Ok(())
    }

    pub fn read(path: &Path) -> Result<Self> {
        let contents = std::fs::read_to_string(path)
            .with_context(|| format!("no se pudo leer el informe {}", path.display()))?;
        serde_json::from_str(&contents)
            .with_context(|| format!("el informe {} no es un JSON válido", path.display()))
    }

    /// Número de archivos que forman parte de algún grupo de duplicados.
    pub fn duplicate_files(&self) -> usize {
        self.groups.iter().map(|group| group.files.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.groups.is_empty() && self.singles.is_empty() && self.damaged.is_empty()
    }

    /// Quita del informe los archivos ya movidos o borrados. Si un grupo se
    /// queda con una sola copia, esa copia pasa a la lista de únicos.
    pub fn remove_paths(&mut self, removed: &HashSet<String>) {
        if removed.is_empty() {
            return;
        }

        self.groups.retain_mut(|group| {
            group.files.retain(|file| !removed.contains(&file.path));
            !group.files.is_empty()
        });
        self.singles.retain(|file| !removed.contains(&file.path));
        self.damaged.retain(|file| !removed.contains(&file.path));

        let mut demoted = Vec::new();
        self.groups.retain_mut(|group| {
            if group.files.len() > 1 {
                return true;
            }
            demoted.append(&mut group.files);
            false
        });
        self.singles.append(&mut demoted);
        sort_groups(&mut self.groups);
        sort_files(&mut self.singles);
    }
}

fn find(parent: &mut [usize], index: usize) -> usize {
    let mut root = index;
    while parent[root] != root {
        root = parent[root];
    }
    // Compresión de caminos para que las consultas siguientes sean O(1).
    let mut current = index;
    while parent[current] != current {
        let next = parent[current];
        parent[current] = root;
        current = next;
    }
    root
}

fn union(parent: &mut [usize], rank: &mut [u8], left: usize, right: usize) {
    let left_root = find(parent, left);
    let right_root = find(parent, right);
    if left_root == right_root {
        return;
    }
    match rank[left_root].cmp(&rank[right_root]) {
        std::cmp::Ordering::Less => parent[left_root] = right_root,
        std::cmp::Ordering::Greater => parent[right_root] = left_root,
        std::cmp::Ordering::Equal => {
            parent[right_root] = left_root;
            rank[left_root] = rank[left_root].saturating_add(1);
        }
    }
}

fn sort_files(files: &mut [ReportFile]) {
    files.sort_by_cached_key(|file| (file.name.to_lowercase(), file.path.clone()));
}

fn sort_groups(groups: &mut [ReportGroup]) {
    groups.sort_by_cached_key(|group| group.label.to_lowercase());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, artist: &str, title: &str) -> ReportFile {
        ReportFile {
            path: path.into(),
            name: path.rsplit('/').next().unwrap_or(path).into(),
            artist: Some(artist.into()),
            title: Some(title.into()),
            ..ReportFile::default()
        }
    }

    #[test]
    fn groups_duplicates_and_keeps_singles_separate() {
        let report = DedupeReport::from_entries(
            Path::new("/musica"),
            3,
            vec![
                ("acoustid:a".into(), file("uno.mp3", "Artista", "Tema")),
                ("acoustid:a".into(), file("dos.mp3", "Artista", "Tema")),
                ("local:b".into(), file("tres.mp3", "Otro", "Único")),
            ],
            Vec::new(),
            Vec::new(),
        );

        assert_eq!(report.groups.len(), 1);
        assert_eq!(report.groups[0].files.len(), 2);
        assert_eq!(report.groups[0].label, "Artista — Tema");
        assert!(report.groups[0].from_acoustid());
        assert_eq!(report.singles.len(), 1);
        assert_eq!(report.duplicate_files(), 2);
    }

    #[test]
    fn union_of_local_and_acoustid_keys_groups_both_cases() {
        let report = DedupeReport::from_entries_keys(
            Path::new("/musica"),
            4,
            vec![
                // Misma huella local, pero solo una copia reconocida por
                // AcoustID: deben acabar en el mismo grupo.
                (
                    vec!["local:a".into(), "acoustid:r1".into()],
                    file("uno.mp3", "Artista", "Tema"),
                ),
                (vec!["local:a".into()], file("dos.mp3", "Artista", "Tema")),
                // Distinta huella local, misma grabación de AcoustID (otro
                // bitrate): también son duplicados.
                (
                    vec!["local:b".into(), "acoustid:r2".into()],
                    file("tres.mp3", "Otro", "Copia"),
                ),
                (
                    vec!["local:c".into(), "acoustid:r2".into()],
                    file("cuatro.mp3", "Otro", "Copia"),
                ),
            ],
            Vec::new(),
            Vec::new(),
        );

        assert_eq!(report.groups.len(), 2);
        assert!(report.groups.iter().any(|group| group.files.len() == 2
            && group.files.iter().any(|file| file.name == "dos.mp3")));
        assert!(report.groups.iter().all(|group| group.from_acoustid()));
    }

    #[test]
    fn removing_a_copy_demotes_the_last_one_to_single() {
        let mut report = DedupeReport::from_entries(
            Path::new("/musica"),
            2,
            vec![
                ("local:a".into(), file("uno.mp3", "Artista", "Tema")),
                ("local:a".into(), file("dos.mp3", "Artista", "Tema")),
            ],
            Vec::new(),
            Vec::new(),
        );
        assert_eq!(report.groups.len(), 1);

        let mut removed = HashSet::new();
        removed.insert("dos.mp3".to_string());
        report.remove_paths(&removed);

        assert!(report.groups.is_empty());
        assert_eq!(report.singles.len(), 1);
        assert_eq!(report.singles[0].path, "uno.mp3");
    }

    #[test]
    fn report_roundtrips_through_json() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("informe.json");
        let report = DedupeReport::from_entries(
            Path::new("/musica"),
            1,
            vec![("local:a".into(), file("uno.mp3", "Artista", "Tema"))],
            Vec::new(),
            Vec::new(),
        );
        report.write(&path).unwrap();

        let loaded = DedupeReport::read(&path).unwrap();
        assert_eq!(loaded.root, "/musica");
        assert_eq!(loaded.singles.len(), 1);
        assert_eq!(loaded.singles[0].artist.as_deref(), Some("Artista"));
    }

    #[test]
    fn labels_fall_back_to_the_file_name() {
        let file = ReportFile {
            path: "sub/cancion.mp3".into(),
            name: "cancion.mp3".into(),
            ..ReportFile::default()
        };
        assert_eq!(file.label(), "cancion.mp3");
        // Comparar como rutas (por componentes) para que pase también en
        // Windows, donde join usa la barra invertida como separador.
        assert_eq!(file.absolute(Path::new("/m")), Path::new("/m/sub/cancion.mp3"));
    }
}
