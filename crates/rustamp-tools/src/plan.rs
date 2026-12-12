//! Herramientas de biblioteca en tres pasos: **planificar** (no toca nada),
//! **aplicar** lo que el usuario dejó marcado (con registro en el historial)
//! y **deshacer** desde ese registro.
//!
//! La interfaz y la CLI usan exactamente el mismo plan, así lo que se ve en
//! la vista previa es lo que luego se hace.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use walkdir::WalkDir;

use crate::commands::Progress;
use crate::tagfields::{self, CoverEdit, TagField};
use crate::tags::{TagEdits, Tags};
use crate::util;

/// Extensiones de audio que las herramientas procesan.
pub const AUDIO_EXTS: &[&str] = &["mp3", "flac", "ogg", "oga", "opus", "m4a", "mp4", "aac", "wav", "aiff", "aif", "wv", "ape", "wma"];

/// Carpetas que crea Dedupe dentro de la biblioteca.
pub const DUPLICATES_DIR: &str = "duplicados";
pub const DAMAGED_DIR: &str = "danados";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolKind {
    Rename,
    Organize,
    Consolidate,
    Complete,
    Dedupe,
    EditTags,
    Convert,
}

impl ToolKind {
    pub const ALL: [ToolKind; 7] = [
        ToolKind::Rename,
        ToolKind::Organize,
        ToolKind::Consolidate,
        ToolKind::Complete,
        ToolKind::Dedupe,
        ToolKind::EditTags,
        ToolKind::Convert,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ToolKind::Rename => "Renombrar archivos",
            ToolKind::Organize => "Organizar en carpetas",
            ToolKind::Consolidate => "Juntar en una carpeta",
            ToolKind::Complete => "Completar etiquetas",
            ToolKind::Dedupe => "Buscar duplicados",
            ToolKind::EditTags => "Editar etiquetas",
            ToolKind::Convert => "Convertir formato",
        }
    }

    /// Una línea: qué hace.
    pub fn summary(self) -> &'static str {
        match self {
            ToolKind::Rename => "Cambia el nombre de cada archivo a \"Artista - Título\" según sus etiquetas.",
            ToolKind::Organize => "Mueve los archivos a subcarpetas según sus etiquetas (p. ej. Artista/Álbum/).",
            ToolKind::Consolidate => "Saca los archivos de las subcarpetas y los deja todos en la carpeta elegida.",
            ToolKind::Complete => "Rellena año, álbum, pista, género, BPM y carátula que falten (MusicBrainz).",
            ToolKind::Dedupe => "Encuentra canciones repetidas y aparta las copias que sobran a una carpeta.",
            ToolKind::EditTags => "Cambia a mano artista, álbum, género, año… de uno o varios archivos a la vez.",
            ToolKind::Convert => "Crea copias en FLAC, WAV, MP3, OGG u Opus en la subcarpeta  convertido/ . Los originales no se tocan.",
        }
    }

    /// Qué hace y qué NO hace, en detalle.
    pub fn details(self) -> &'static [&'static str] {
        match self {
            ToolKind::Rename => &[
                "Hace: renombra a  Artista - Título.ext  usando las etiquetas Artista y Título.",
                "Hace: si dos archivos quedarían con el mismo nombre, el segundo se omite y se avisa.",
                "NO hace: no mueve archivos de carpeta ni cambia etiquetas ni el audio.",
                "NO hace: no toca archivos sin Artista o sin Título (aparecen como omitidos).",
            ],
            ToolKind::Organize => &[
                "Hace: mueve cada archivo a una subcarpeta según el modo elegido (patrón abajo).",
                "Hace: crea las carpetas que falten. Nunca sobrescribe: si el destino existe, se omite.",
                "NO hace: no cambia el nombre del archivo ni sus etiquetas.",
                "NO hace: no borra nada. Los archivos sin la etiqueta necesaria se quedan donde están.",
            ],
            ToolKind::Consolidate => &[
                "Hace: mueve todos los archivos de las subcarpetas a la carpeta elegida.",
                "Hace: si ya hay uno con el mismo nombre, añade _2, _3… al nuevo (no sobrescribe).",
                "Opcional: borrar las carpetas que queden vacías (solo vacías).",
                "NO hace: no cambia nombres ni etiquetas ni borra archivos de audio.",
            ],
            ToolKind::Complete => &[
                "Hace: consulta MusicBrainz y CoverArt Archive (necesita internet, 1 consulta/s).",
                "Hace: solo rellena campos VACÍOS: año, álbum, pista, disco, género, BPM y carátula.",
                "NO hace: nunca reemplaza datos que ya tienes ni renombra o mueve archivos.",
                "La simulación hace las consultas y te muestra cada dato antes de guardar.",
            ],
            ToolKind::Dedupe => &[
                "Hace: compara el audio (copias exactas y huella acústica) para encontrar repetidas.",
                "Hace: en cada grupo propone quedarse con la de mejor calidad; tú eliges cuál.",
                "Hace: las demás se MUEVEN a la subcarpeta  duplicados/  (no se borran).",
                "NO hace: nunca borra archivos. Los ilegibles se apartan a  danados/  si lo marcas.",
            ],
            ToolKind::EditTags => &[
                "Hace: escribe en TODOS los archivos elegidos los valores que pongas abajo.",
                "Para un solo archivo, escribe parte de su nombre en \"Solo archivos que contengan\".",
                "Campo vacío = no se toca. \"Vaciar\" = borra ese campo. Avisa si reemplaza datos.",
                "Después de aplicar, \"Deshacer\" devuelve los valores anteriores (también desde Historial).",
                "NO hace: no renombra ni mueve archivos ni cambia el audio.",
            ],
            ToolKind::Convert => &[
                "Hace: lee cualquier formato que el reproductor abre y escribe una COPIA en el formato elegido (todo incluido, sin instalar nada).",
                "Hace: copia etiquetas y carátula. Las copias van a  convertido/  con las mismas subcarpetas.",
                "Avisa si el original ya tiene pérdida (MP3/OGG/AAC…): a FLAC/WAV no suena mejor; a otro formato con pérdida pierde algo más.",
                "NO hace: nunca borra ni sobrescribe.",
            ],
        }
    }

    pub fn needs_internet(self) -> bool {
        matches!(self, ToolKind::Complete)
    }
}

/// Cómo organizar en carpetas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OrganizeMode {
    ArtistAlbum,
    Artist,
    Genre,
    Decade,
}

impl OrganizeMode {
    pub const ALL: [OrganizeMode; 4] = [
        OrganizeMode::ArtistAlbum,
        OrganizeMode::Artist,
        OrganizeMode::Genre,
        OrganizeMode::Decade,
    ];
    pub fn label(self) -> &'static str {
        match self {
            OrganizeMode::ArtistAlbum => "Artista/Álbum",
            OrganizeMode::Artist => "Artista",
            OrganizeMode::Genre => "Género",
            OrganizeMode::Decade => "Década",
        }
    }
    pub fn pattern(self) -> &'static str {
        match self {
            OrganizeMode::ArtistAlbum => "<carpeta>/Artista/Álbum/archivo",
            OrganizeMode::Artist => "<carpeta>/Artista/archivo",
            OrganizeMode::Genre => "<carpeta>/Género/archivo",
            OrganizeMode::Decade => "<carpeta>/1990s/archivo",
        }
    }
}

/// Opciones de las herramientas.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolOptions {
    /// Incluir subcarpetas.
    pub recursive: bool,
    pub organize: OrganizeMode,
    /// Consolidar: borrar carpetas vacías al terminar.
    pub remove_empty_dirs: bool,
    /// Dedupe: consultar AcoustID (internet) además de la huella local.
    pub dedupe_online: bool,
    /// Dedupe: apartar archivos ilegibles a `danados/`.
    pub dedupe_damaged: bool,
    /// Convertir: formato de destino.
    #[serde(default)]
    pub convert_to: crate::convert::ConvertTarget,
    /// Editar etiquetas: lo que el usuario escribió (no se guarda entre sesiones).
    #[serde(skip)]
    pub tag_edit: TagEditSpec,
}

/// Campos que ofrece el editor de etiquetas.
pub const EDITABLE_FIELDS: [TagField; 9] = [
    TagField::Title,
    TagField::Artist,
    TagField::Album,
    TagField::AlbumArtist,
    TagField::Genre,
    TagField::Year,
    TagField::Track,
    TagField::Composer,
    TagField::Comment,
];

/// Qué hacer con la carátula al editar etiquetas.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum CoverChoice {
    #[default]
    Keep,
    Remove,
    File(PathBuf),
}

/// Lo que se quiere cambiar con "Editar etiquetas".
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TagEditSpec {
    /// Solo archivos cuyo nombre contenga este texto (sin distinguir mayúsculas).
    pub filter: String,
    /// Valor nuevo por campo (vacío = no tocar).
    pub values: Vec<(TagField, String)>,
    /// Campos a vaciar.
    pub clear: Vec<TagField>,
    pub cover: CoverChoice,
}

impl TagEditSpec {
    pub fn value(&self, f: TagField) -> &str {
        self.values.iter().find(|(k, _)| *k == f).map(|(_, v)| v.as_str()).unwrap_or("")
    }
    pub fn set_value(&mut self, f: TagField, v: String) {
        self.values.retain(|(k, _)| *k != f);
        if !v.is_empty() {
            self.values.push((f, v));
        }
    }
    pub fn clears(&self, f: TagField) -> bool {
        self.clear.contains(&f)
    }
    pub fn toggle_clear(&mut self, f: TagField) {
        if self.clears(f) {
            self.clear.retain(|k| *k != f);
        } else {
            self.clear.push(f);
        }
    }
    /// Lo pedido para cada campo: `Some(Some(v))` poner, `Some(None)` vaciar.
    pub fn target(&self, f: TagField) -> Option<Option<String>> {
        if self.clears(f) {
            return Some(None);
        }
        let v = self.value(f).trim();
        (!v.is_empty()).then(|| Some(v.to_string()))
    }
    pub fn is_empty(&self) -> bool {
        EDITABLE_FIELDS.iter().all(|f| self.target(*f).is_none()) && self.cover == CoverChoice::Keep
    }
}

impl Default for ToolOptions {
    fn default() -> Self {
        Self {
            recursive: true,
            organize: OrganizeMode::ArtistAlbum,
            remove_empty_dirs: false,
            dedupe_online: false,
            dedupe_damaged: false,
            tag_edit: TagEditSpec::default(),
            convert_to: crate::convert::ConvertTarget::default(),
        }
    }
}

/// Una operación concreta sobre un archivo.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Cambiar de nombre (misma carpeta) o mover a otra carpeta.
    Move { from: PathBuf, to: PathBuf },
    /// Mover a cuarentena (duplicado o dañado).
    Quarantine { from: PathBuf, to: PathBuf },
    /// Escribir etiquetas.
    Retag { path: PathBuf, fields: Vec<(TagField, Option<String>)>, cover: CoverEdit },
    /// Borrar una carpeta vacía (Consolidar).
    RemoveEmptyDir { path: PathBuf },
    /// Crear una copia en otro formato (Convertir).
    Convert { from: PathBuf, to: PathBuf, target: crate::convert::ConvertTarget },
}

impl Action {
    pub fn path(&self) -> &Path {
        match self {
            Action::Move { from, .. } | Action::Quarantine { from, .. } | Action::Convert { from, .. } => from,
            Action::Retag { path, .. } | Action::RemoveEmptyDir { path } => path,
        }
    }
    pub fn verb(&self) -> &'static str {
        match self {
            Action::Move { from, to } if from.parent() == to.parent() => "Renombrar",
            Action::Move { .. } => "Mover",
            Action::Quarantine { .. } => "Apartar",
            Action::Retag { .. } => "Etiquetas",
            Action::RemoveEmptyDir { .. } => "Borrar carpeta vacía",
            Action::Convert { .. } => "Convertir",
        }
    }
}

/// Una fila de la vista previa.
#[derive(Debug, Clone)]
pub struct Change {
    pub action: Action,
    /// Texto "antes" (relativo a la carpeta).
    pub before: String,
    /// Texto "después".
    pub after: String,
    pub warning: Option<String>,
    /// El usuario puede desmarcar filas.
    pub selected: bool,
    /// Dedupe: índice del grupo.
    pub group: Option<usize>,
}

/// Candidato de un grupo de duplicados.
#[derive(Debug, Clone)]
pub struct Candidate {
    pub path: PathBuf,
    pub size: u64,
    pub bitrate_kbps: Option<u32>,
    pub format: String,
    pub duration_secs: f64,
    pub lufs: Option<f64>,
}

impl Candidate {
    /// Puntuación de calidad: sin pérdida > mayor bitrate > mayor tamaño.
    pub fn quality(&self) -> (u8, u32, u64) {
        let lossless = matches!(self.format.as_str(), "FLAC" | "WAV" | "AIFF" | "WV" | "APE");
        (u8::from(lossless), self.bitrate_kbps.unwrap_or(0), self.size)
    }
}

#[derive(Debug, Clone)]
pub struct DupGroup {
    pub members: Vec<Candidate>,
    /// Índice del que se conserva.
    pub keep: usize,
}

/// Lo que haría una herramienta.
#[derive(Debug, Clone)]
pub struct Plan {
    pub tool: ToolKind,
    pub root: PathBuf,
    pub options: ToolOptions,
    pub changes: Vec<Change>,
    /// Archivos que no se tocarán y por qué.
    pub skipped: Vec<(String, String)>,
    /// Archivos revisados.
    pub scanned: usize,
    pub groups: Vec<DupGroup>,
}

impl Plan {
    pub fn selected(&self) -> usize {
        self.changes.iter().filter(|c| c.selected).count()
    }
    pub fn warnings(&self) -> usize {
        self.changes.iter().filter(|c| c.warning.is_some()).count()
    }

    /// Dedupe: cambia cuál se conserva en un grupo y rehace sus filas.
    pub fn set_keeper(&mut self, group: usize, keep: usize) {
        let Some(g) = self.groups.get_mut(group) else { return };
        if keep >= g.members.len() {
            return;
        }
        g.keep = keep;
        let root = self.root.clone();
        let mut taken: HashSet<PathBuf> = self
            .changes
            .iter()
            .filter(|c| c.group != Some(group))
            .filter_map(|c| match &c.action {
                Action::Quarantine { to, .. } => Some(to.clone()),
                _ => None,
            })
            .collect();
        let rows = dedupe_rows(&root, group, &self.groups[group], &mut taken);
        let first = self.changes.iter().position(|c| c.group == Some(group));
        self.changes.retain(|c| c.group != Some(group));
        let at = first.unwrap_or(self.changes.len()).min(self.changes.len());
        for (i, row) in rows.into_iter().enumerate() {
            self.changes.insert(at + i, row);
        }
    }
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root).unwrap_or(p).display().to_string()
}

fn is_audio(path: &Path) -> bool {
    path.extension()
        .and_then(OsStr::to_str)
        .map(|e| AUDIO_EXTS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

/// ¿Es una carpeta demasiado amplia para trabajar (la personal o la raíz)?
pub fn folder_problem(root: &Path) -> Option<String> {
    if !root.is_dir() {
        return Some(format!("La carpeta no existe: {}", root.display()));
    }
    let canon = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    if canon.parent().is_none() {
        return Some("Es la raíz del disco: elige tu carpeta de música.".into());
    }
    if let Some(home) = dirs::home_dir() {
        let home = home.canonicalize().unwrap_or(home);
        if canon == home || home.starts_with(&canon) {
            return Some("Es tu carpeta personal entera: elige la carpeta donde está tu música.".into());
        }
    }
    None
}

/// Archivos de audio de la carpeta (sin carpetas ocultas ni las de cuarentena;
/// no sigue enlaces simbólicos).
pub fn audio_files(root: &Path, recursive: bool) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let walker = WalkDir::new(root)
        .min_depth(1)
        .max_depth(if recursive { usize::MAX } else { 1 })
        .follow_links(false);
    for entry in walker.into_iter().filter_entry(|e| {
        let name = e.file_name().to_string_lossy();
        if e.depth() == 0 {
            return true;
        }
        if name.starts_with('.') {
            return false;
        }
        !(e.depth() == 1 && e.file_type().is_dir() && (name == DUPLICATES_DIR || name == DAMAGED_DIR))
    }) {
        let Ok(entry) = entry else { continue };
        if entry.file_type().is_file() && is_audio(entry.path()) {
            files.push(entry.into_path());
        }
    }
    files.sort();
    files
}

/// Planifica una herramienta. **No modifica nada.** Las herramientas que
/// usan internet o analizan audio informan el avance por `progress`.
pub fn plan(tool: ToolKind, root: &Path, options: &ToolOptions, progress: &Progress) -> Result<Plan> {
    if let Some(problem) = folder_problem(root) {
        bail!(problem);
    }
    let files = audio_files(root, options.recursive || tool == ToolKind::Consolidate);
    let mut plan = Plan {
        tool,
        root: root.to_path_buf(),
        options: options.clone(),
        changes: Vec::new(),
        skipped: Vec::new(),
        scanned: files.len(),
        groups: Vec::new(),
    };
    match tool {
        ToolKind::Rename => plan_rename(&mut plan, &files, progress)?,
        ToolKind::Organize => plan_organize(&mut plan, &files, progress)?,
        ToolKind::Consolidate => plan_consolidate(&mut plan, &files)?,
        ToolKind::Complete => plan_complete(&mut plan, &files, progress)?,
        ToolKind::Dedupe => plan_dedupe(&mut plan, &files, progress)?,
        ToolKind::EditTags => plan_edit_tags(&mut plan, &files, progress)?,
        ToolKind::Convert => plan_convert(&mut plan, &files)?,
    }
    Ok(plan)
}

fn ext_of(path: &Path) -> String {
    path.extension().and_then(OsStr::to_str).unwrap_or("mp3").to_string()
}

fn plan_rename(plan: &mut Plan, files: &[PathBuf], progress: &Progress) -> Result<()> {
    progress.stage("Leyendo etiquetas", files.len());
    let mut taken: HashSet<PathBuf> = HashSet::new();
    for path in files {
        progress.check()?;
        progress.inc();
        let r = rel(&plan.root, path);
        let tags = match Tags::read(path) {
            Ok(t) => t,
            Err(_) => {
                plan.skipped.push((r, "no se pueden leer sus etiquetas".into()));
                continue;
            }
        };
        let (Some(artist), Some(title)) = (tags.artist.as_deref(), tags.title.as_deref()) else {
            plan.skipped.push((r, "le falta Artista o Título".into()));
            continue;
        };
        let stem = format!("{} - {}", util::sanitize_component(artist), util::sanitize_component(title));
        let stem = util::truncate_bytes(&stem, 230);
        let name = format!("{stem}.{}", ext_of(path));
        let to = path.with_file_name(&name);
        let current = path.file_name().and_then(OsStr::to_str).unwrap_or_default();
        if current == name {
            continue;
        }
        let case_only = current.eq_ignore_ascii_case(&name);
        let key = PathBuf::from(to.to_string_lossy().to_lowercase());
        if (to.exists() && !case_only) || taken.contains(&key) {
            plan.skipped.push((r, format!("ya existe otro archivo llamado \"{name}\"")));
            continue;
        }
        taken.insert(key);
        plan.changes.push(Change {
            before: r,
            after: rel(&plan.root, &to),
            action: Action::Move { from: path.clone(), to },
            warning: None,
            selected: true,
            group: None,
        });
    }
    Ok(())
}

fn organize_folder(tags: &Tags, mode: OrganizeMode) -> Result<PathBuf, &'static str> {
    let clean = |s: &str| util::sanitize_component(s.trim());
    match mode {
        OrganizeMode::ArtistAlbum => {
            let artist = tags.album_artist.as_deref().or(tags.artist.as_deref()).ok_or("le falta Artista")?;
            let album = tags.album.as_deref().ok_or("le falta Álbum")?;
            Ok(PathBuf::from(clean(artist)).join(clean(album)))
        }
        OrganizeMode::Artist => {
            let artist = tags.album_artist.as_deref().or(tags.artist.as_deref()).ok_or("le falta Artista")?;
            Ok(PathBuf::from(clean(artist)))
        }
        OrganizeMode::Genre => {
            let g = tags.genre.as_deref().ok_or("le falta Género")?;
            Ok(PathBuf::from(clean(&util::title_case(g))))
        }
        OrganizeMode::Decade => {
            let y = tags.year.filter(|y| (1000..=9999).contains(y)).ok_or("le falta Año")?;
            Ok(PathBuf::from(format!("{}s", y / 10 * 10)))
        }
    }
}

fn plan_organize(plan: &mut Plan, files: &[PathBuf], progress: &Progress) -> Result<()> {
    progress.stage("Leyendo etiquetas", files.len());
    let mut taken: HashSet<PathBuf> = HashSet::new();
    for path in files {
        progress.check()?;
        progress.inc();
        let r = rel(&plan.root, path);
        let tags = match Tags::read(path) {
            Ok(t) => t,
            Err(_) => {
                plan.skipped.push((r, "no se pueden leer sus etiquetas".into()));
                continue;
            }
        };
        let folder = match organize_folder(&tags, plan.options.organize) {
            Ok(f) => plan.root.join(f),
            Err(why) => {
                plan.skipped.push((r, why.into()));
                continue;
            }
        };
        if path.parent() == Some(folder.as_path()) {
            continue;
        }
        let Some(name) = path.file_name() else { continue };
        let to = folder.join(name);
        if to.exists() || taken.contains(&to) {
            plan.skipped.push((r, format!("ya existe {}", rel(&plan.root, &to))));
            continue;
        }
        taken.insert(to.clone());
        plan.changes.push(Change {
            before: r,
            after: rel(&plan.root, &to),
            action: Action::Move { from: path.clone(), to },
            warning: None,
            selected: true,
            group: None,
        });
    }
    Ok(())
}

/// Ruta libre en `dir` para `name` teniendo en cuenta lo ya planificado.
fn free_name(dir: &Path, name: &OsStr, taken: &mut HashSet<PathBuf>) -> (PathBuf, bool) {
    let first = dir.join(name);
    if !first.exists() && !taken.contains(&first) {
        taken.insert(first.clone());
        return (first, false);
    }
    let p = Path::new(name);
    let stem = p.file_stem().and_then(OsStr::to_str).unwrap_or("archivo");
    let ext = p.extension().and_then(OsStr::to_str).unwrap_or("");
    for n in 2.. {
        let candidate = if ext.is_empty() { dir.join(format!("{stem}_{n}")) } else { dir.join(format!("{stem}_{n}.{ext}")) };
        if !candidate.exists() && !taken.contains(&candidate) {
            taken.insert(candidate.clone());
            return (candidate, true);
        }
    }
    unreachable!()
}

fn plan_consolidate(plan: &mut Plan, files: &[PathBuf]) -> Result<()> {
    let mut taken = HashSet::new();
    let mut dirs: HashSet<PathBuf> = HashSet::new();
    for path in files {
        if path.parent() == Some(plan.root.as_path()) {
            continue;
        }
        let Some(name) = path.file_name() else { continue };
        let (to, renamed) = free_name(&plan.root, name, &mut taken);
        let mut d = path.parent();
        while let Some(dir) = d {
            if dir == plan.root {
                break;
            }
            dirs.insert(dir.to_path_buf());
            d = dir.parent();
        }
        plan.changes.push(Change {
            before: rel(&plan.root, path),
            after: rel(&plan.root, &to),
            warning: renamed.then(|| "ya hay uno con ese nombre: se guarda con _2, _3…".to_string()),
            action: Action::Move { from: path.clone(), to },
            selected: true,
            group: None,
        });
    }
    if plan.options.remove_empty_dirs {
        // Solo carpetas que quedarían vacías: sin otros archivos que no se muevan.
        let moving: HashSet<PathBuf> = plan.changes.iter().map(|c| c.action.path().to_path_buf()).collect();
        let mut list: Vec<PathBuf> = dirs.into_iter().collect();
        list.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
        for dir in list {
            let leftover = WalkDir::new(&dir)
                .min_depth(1)
                .into_iter()
                .filter_map(|e| e.ok())
                .any(|e| e.file_type().is_file() && !moving.contains(e.path()));
            if leftover {
                plan.skipped.push((rel(&plan.root, &dir), "la carpeta tiene otros archivos: no se borra".into()));
                continue;
            }
            plan.changes.push(Change {
                before: rel(&plan.root, &dir) + "/",
                after: "(se borra, quedará vacía)".into(),
                action: Action::RemoveEmptyDir { path: dir },
                warning: None,
                selected: true,
                group: None,
            });
        }
    }
    Ok(())
}

/// Convierte las propuestas del completador en campos a escribir.
pub fn edits_to_fields(e: &TagEdits) -> (Vec<(TagField, Option<String>)>, CoverEdit) {
    let mut f = Vec::new();
    if let Some(v) = &e.album {
        f.push((TagField::Album, Some(v.clone())));
    }
    if let Some(v) = &e.genre {
        f.push((TagField::Genre, Some(v.clone())));
    }
    if let Some(v) = e.year {
        f.push((TagField::Year, Some(v.to_string())));
    }
    if let Some((n, t)) = e.track {
        f.push((TagField::Track, Some(n.to_string())));
        if let Some(t) = t {
            f.push((TagField::TrackTotal, Some(t.to_string())));
        }
    }
    if let Some((n, t)) = e.disk {
        f.push((TagField::Disk, Some(n.to_string())));
        if let Some(t) = t {
            f.push((TagField::DiskTotal, Some(t.to_string())));
        }
    }
    if let Some(v) = e.bpm {
        f.push((TagField::Bpm, Some(v.to_string())));
    }
    let cover = e.cover.clone().map(CoverEdit::Set).unwrap_or(CoverEdit::Keep);
    (f, cover)
}

/// Texto "después" de un cambio de etiquetas.
pub fn describe_fields(fields: &[(TagField, Option<String>)], cover: &CoverEdit) -> String {
    let mut parts: Vec<String> = fields
        .iter()
        .map(|(f, v)| format!("{}: {}", f.label(), v.as_deref().unwrap_or("(vacío)")))
        .collect();
    match cover {
        CoverEdit::Set(_) => parts.push("Carátula: nueva".into()),
        CoverEdit::Remove => parts.push("Carátula: quitar".into()),
        CoverEdit::Keep => {}
    }
    parts.join(" · ")
}

fn plan_complete(plan: &mut Plan, files: &[PathBuf], progress: &Progress) -> Result<()> {
    let client = crate::commands::complete::client()?;
    progress.stage("Consultando MusicBrainz (1 por segundo)", files.len());
    for path in files {
        progress.check()?;
        progress.inc();
        let r = rel(&plan.root, path);
        match crate::commands::complete::propose(&client, path) {
            Ok(edits) if edits.is_empty() => {}
            Ok(edits) => {
                let (fields, cover) = edits_to_fields(&edits);
                plan.changes.push(Change {
                    before: r,
                    after: describe_fields(&fields, &cover),
                    action: Action::Retag { path: path.clone(), fields, cover },
                    warning: None,
                    selected: true,
                    group: None,
                });
            }
            Err(e) => plan.skipped.push((r, format!("{e:#}"))),
        }
    }
    Ok(())
}

fn plan_edit_tags(plan: &mut Plan, files: &[PathBuf], progress: &Progress) -> Result<()> {
    let spec = plan.options.tag_edit.clone();
    if spec.is_empty() {
        bail!("No indicaste ningún cambio: escribe un valor, marca \"Vaciar\" o elige qué hacer con la carátula.");
    }
    for f in EDITABLE_FIELDS {
        if let Some(Some(v)) = spec.target(f) {
            f.validate(&v).map_err(|e| anyhow::anyhow!("{}: {e}", f.label()))?;
        }
    }
    let cover_bytes = match &spec.cover {
        CoverChoice::File(p) => {
            let bytes = fs::read(p).with_context(|| format!("no se pudo leer la imagen {}", p.display()))?;
            let fmt = image::guess_format(&bytes).ok();
            if !matches!(fmt, Some(image::ImageFormat::Jpeg) | Some(image::ImageFormat::Png)) {
                bail!("La carátula debe ser una imagen JPG o PNG: {}", p.display());
            }
            Some(bytes)
        }
        _ => None,
    };
    let filter = spec.filter.trim().to_lowercase();
    let chosen: Vec<&PathBuf> = files
        .iter()
        .filter(|p| {
            filter.is_empty()
                || p.file_name().map(|n| n.to_string_lossy().to_lowercase().contains(&filter)).unwrap_or(false)
        })
        .collect();
    plan.scanned = chosen.len();
    if chosen.is_empty() {
        bail!("Ningún archivo de audio de la carpeta coincide con el filtro \"{}\".", spec.filter.trim());
    }
    progress.stage("Leyendo etiquetas (no se modifica nada)", chosen.len());
    for path in chosen {
        progress.check()?;
        progress.inc();
        let r = rel(&plan.root, path);
        let current = match tagfields::read_all(path) {
            Ok(c) => c,
            Err(e) => {
                plan.skipped.push((r, format!("{e:#}")));
                continue;
            }
        };
        let cur = |f: TagField| current.iter().find(|(k, _)| *k == f).and_then(|(_, v)| v.clone());
        let mut fields = Vec::new();
        let mut parts = Vec::new();
        let mut warns = Vec::new();
        for f in EDITABLE_FIELDS {
            let Some(target) = spec.target(f) else { continue };
            let now = cur(f);
            if now == target {
                continue;
            }
            parts.push(format!(
                "{}: {} → {}",
                f.label(),
                now.as_deref().unwrap_or("(vacío)"),
                target.as_deref().unwrap_or("(vacío)")
            ));
            match (&now, &target) {
                (Some(_), Some(_)) => warns.push(format!("reemplaza {}", f.label())),
                (Some(_), None) => warns.push(format!("borra {}", f.label())),
                _ => {}
            }
            fields.push((f, target));
        }
        let has_cover = tagfields::read_cover(path).is_some();
        let cover = match (&spec.cover, &cover_bytes) {
            (CoverChoice::Remove, _) if has_cover => {
                parts.push("Carátula: quitar".into());
                warns.push("quita la carátula".into());
                CoverEdit::Remove
            }
            (CoverChoice::File(_), Some(b)) => {
                parts.push(if has_cover { "Carátula: reemplazar".into() } else { "Carátula: nueva".to_string() });
                if has_cover {
                    warns.push("reemplaza la carátula".into());
                }
                CoverEdit::Set(b.clone())
            }
            _ => CoverEdit::Keep,
        };
        if fields.is_empty() && cover == CoverEdit::Keep {
            plan.skipped.push((r, "ya tiene esos valores".into()));
            continue;
        }
        plan.changes.push(Change {
            before: r,
            after: parts.join(" · "),
            action: Action::Retag { path: path.clone(), fields, cover },
            warning: (!warns.is_empty()).then(|| warns.join(", ")),
            selected: true,
            group: None,
        });
    }
    // Poner el mismo título a varios archivos casi nunca es lo que se quiere.
    let titled = plan
        .changes
        .iter()
        .filter(|c| matches!(&c.action, Action::Retag { fields, .. } if fields.iter().any(|(f, v)| *f == TagField::Title && v.is_some())))
        .count();
    if titled > 1 {
        for c in &mut plan.changes {
            let w = format!("el mismo Título en {titled} archivos");
            c.warning = Some(match c.warning.take() {
                Some(old) => format!("{w}; {old}"),
                None => w,
            });
        }
    }
    Ok(())
}

/// Carpeta de las copias convertidas.
pub const CONVERT_DIR: &str = "convertido";

fn plan_convert(plan: &mut Plan, files: &[PathBuf]) -> Result<()> {
    let target = plan.options.convert_to;
    let out_root = plan.root.join(CONVERT_DIR);
    for path in files {
        if path.starts_with(&out_root) {
            continue; // no convertir las copias ya hechas
        }
        let r = rel(&plan.root, path);
        let ext = path.extension().and_then(OsStr::to_str).unwrap_or("").to_ascii_lowercase();
        if ext == target.ext() {
            plan.skipped.push((r, format!("ya está en {}", target.ext().to_uppercase())));
            continue;
        }
        let rel_path = path.strip_prefix(&plan.root).unwrap_or(path);
        let to = out_root.join(rel_path).with_extension(target.ext());
        if to.exists() {
            plan.skipped.push((r, "la copia ya existe en convertido/".into()));
            continue;
        }
        let warning = match (crate::convert::is_lossy(path), target.lossy()) {
            (true, false) => Some(format!(
                "el original es {} (con pérdida): la copia ocupará más pero no sonará mejor",
                ext.to_uppercase()
            )),
            (true, true) => Some(format!(
                "de {} a {}: pasar de un formato con pérdida a otro pierde algo más de calidad",
                ext.to_uppercase(),
                target.ext().to_uppercase()
            )),
            _ => None,
        };
        plan.changes.push(Change {
            before: r,
            after: rel(&plan.root, &to),
            action: Action::Convert { from: path.clone(), to, target },
            warning,
            selected: true,
            group: None,
        });
    }
    Ok(())
}

fn format_name(path: &Path) -> String {
    path.extension().and_then(OsStr::to_str).unwrap_or("?").to_ascii_uppercase()
}

fn candidate(path: &Path) -> Candidate {
    let info = crate::tags::audio_info(path).ok();
    let lufs = None;
    Candidate {
        path: path.to_path_buf(),
        size: fs::metadata(path).map(|m| m.len()).unwrap_or(0),
        bitrate_kbps: info.as_ref().and_then(|i| i.bitrate_kbps),
        format: format_name(path),
        duration_secs: info.map(|i| i.duration_secs).unwrap_or(0.0),
        lufs,
    }
}

fn dedupe_rows(root: &Path, gi: usize, group: &DupGroup, taken: &mut HashSet<PathBuf>) -> Vec<Change> {
    let keep = &group.members[group.keep];
    let dir = root.join(DUPLICATES_DIR);
    group
        .members
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != group.keep)
        .map(|(_, m)| {
            let name = m.path.file_name().unwrap_or_default();
            let (to, _) = free_name(&dir, name, taken);
            let worse = m.quality() > keep.quality();
            Change {
                before: rel(root, &m.path),
                after: rel(root, &to),
                warning: worse.then(|| "esta copia parece de MEJOR calidad que la que conservas".to_string()),
                action: Action::Quarantine { from: m.path.clone(), to },
                selected: true,
                group: Some(gi),
            }
        })
        .collect()
}

fn plan_dedupe(plan: &mut Plan, files: &[PathBuf], progress: &Progress) -> Result<()> {
    let scan = crate::commands::dedupe::scan(files, progress, plan.options.dedupe_online)?;
    let mut taken = HashSet::new();
    if plan.options.dedupe_damaged {
        let dir = plan.root.join(DAMAGED_DIR);
        for p in &scan.damaged {
            let (to, _) = free_name(&dir, p.file_name().unwrap_or_default(), &mut taken);
            plan.changes.push(Change {
                before: rel(&plan.root, p),
                after: rel(&plan.root, &to),
                warning: Some("archivo ilegible (ni etiquetas ni audio)".into()),
                action: Action::Quarantine { from: p.clone(), to },
                selected: true,
                group: None,
            });
        }
    } else {
        for p in &scan.damaged {
            plan.skipped.push((rel(&plan.root, p), "ilegible (marca \"apartar dañados\" para moverlo)".into()));
        }
    }
    let lufs = crate::cache::AnalysisCache::load();
    for members in scan.groups {
        let mut cands: Vec<Candidate> = members.iter().map(|p| candidate(p)).collect();
        for c in &mut cands {
            c.lufs = lufs.get(&c.path).and_then(|e| e.loudness_lufs);
        }
        // Mejor calidad; a igualdad, la que está menos anidada y con nombre más corto.
        let keep = (0..cands.len())
            .max_by_key(|i| {
                let c = &cands[*i];
                (c.quality(), std::cmp::Reverse(c.path.components().count()), std::cmp::Reverse(c.path.as_os_str().len()))
            })
            .unwrap_or(0);
        let group = DupGroup { members: cands, keep };
        let gi = plan.groups.len();
        let rows = dedupe_rows(&plan.root, gi, &group, &mut taken);
        plan.groups.push(group);
        plan.changes.extend(rows);
    }
    Ok(())
}

// ── Aplicar y registrar ──────────────────────────────────────────────────

/// Una operación hecha, tal como se guarda en el historial.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum Entry {
    Moved { from: PathBuf, to: PathBuf, size: u64 },
    Retagged {
        path: PathBuf,
        /// Valores anteriores de los campos cambiados.
        previous: Vec<(TagField, Option<String>)>,
        /// Si se cambió la carátula: archivo con la anterior (en el historial)
        /// o `None` si no había.
        cover_changed: bool,
        cover_backup: Option<String>,
    },
    DirCreated { path: PathBuf },
    DirRemoved { path: PathBuf },
    /// Archivo nuevo creado por la herramienta (copia convertida).
    #[serde(rename = "created")]
    FileCreated { path: PathBuf, size: u64 },
}

/// Registro de una ejecución (un archivo JSON en el historial).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Journal {
    pub id: String,
    pub tool: ToolKind,
    pub root: PathBuf,
    /// Segundos desde 1970 (UTC).
    pub started: u64,
    pub finished: bool,
    pub undone: bool,
    pub entries: Vec<Entry>,
    /// Archivos cambiados en esa ejecución (no cambia al deshacer).
    #[serde(default)]
    pub applied: usize,
}

impl Journal {
    pub fn path_in(&self, dir: &Path) -> PathBuf {
        dir.join(format!("{}.json", self.id))
    }
    fn save(&self, dir: &Path) -> Result<()> {
        fs::create_dir_all(dir)?;
        let tmp = dir.join(format!("{}.json.tmp", self.id));
        fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(&tmp, self.path_in(dir))?;
        Ok(())
    }
    /// Texto para el historial: "2026-12-12 03:10 · Renombrar archivos · 12 cambios".
    pub fn title(&self) -> String {
        format!(
            "{} · {} · {} cambio(s){}",
            format_utc(self.started),
            self.tool.label(),
            self.applied,
            if self.undone { " · deshecho" } else { "" }
        )
    }
}

/// Carpeta del historial de Tools.
pub fn history_dir() -> Result<PathBuf> {
    Ok(crate::config::config_dir()?.join("historial"))
}

/// Historial (más reciente primero).
pub fn load_history(dir: &Path) -> Vec<Journal> {
    let mut out: Vec<Journal> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| serde_json::from_slice(&fs::read(e.path()).ok()?).ok())
        .collect();
    out.sort_by(|a: &Journal, b: &Journal| b.id.cmp(&a.id));
    out
}

/// Fecha UTC legible.
pub fn format_utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Algoritmo de Howard Hinnant (días → fecha civil).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02} UTC", rem / 3600, rem % 3600 / 60)
}

/// Resultado de aplicar o deshacer.
#[derive(Debug, Clone, Default)]
pub struct RunSummary {
    pub done: usize,
    pub skipped: usize,
    pub errors: usize,
    pub cancelled: bool,
    pub journal_id: Option<String>,
    /// Problemas, uno por línea.
    pub problems: Vec<String>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn ensure_parent(path: &Path, created: &mut Vec<PathBuf>) -> Result<()> {
    let Some(parent) = path.parent() else { return Ok(()) };
    let mut missing = Vec::new();
    let mut d = Some(parent);
    while let Some(dir) = d {
        if dir.exists() {
            break;
        }
        missing.push(dir.to_path_buf());
        d = dir.parent();
    }
    for dir in missing.into_iter().rev() {
        fs::create_dir(&dir).with_context(|| format!("no se pudo crear {}", dir.display()))?;
        created.push(dir);
    }
    Ok(())
}

/// Mueve un archivo sin sobrescribir nunca (copia + borrado si cambia de disco).
fn move_file(from: &Path, to: &Path) -> Result<()> {
    if to.exists() && !from.to_string_lossy().eq_ignore_ascii_case(&to.to_string_lossy()) {
        bail!("ya existe {}", to.display());
    }
    let case_only = from != to && from.to_string_lossy().eq_ignore_ascii_case(&to.to_string_lossy());
    if case_only {
        let tmp = from.with_file_name(format!(".rustamp-tmp-{}", std::process::id()));
        fs::rename(from, &tmp)?;
        fs::rename(&tmp, to)?;
        return Ok(());
    }
    match fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(_) => {
            fs::copy(from, to).with_context(|| format!("no se pudo copiar a {}", to.display()))?;
            let same = fs::metadata(from).map(|m| m.len()).ok() == fs::metadata(to).map(|m| m.len()).ok();
            if !same {
                let _ = fs::remove_file(to);
                bail!("la copia no coincide en tamaño");
            }
            fs::remove_file(from)?;
            Ok(())
        }
    }
}

/// Aplica las filas marcadas del plan. Guarda el historial después de cada
/// archivo (si se corta, lo hecho queda registrado y se puede deshacer).
/// `log` recibe una línea por paso. Se puede cancelar entre archivos.
pub fn apply(plan: &Plan, history: &Path, progress: &Progress, log: &mut dyn FnMut(String)) -> Result<RunSummary> {
    let started = now();
    let mut journal = Journal {
        id: format!("{started}-{:?}", plan.tool).to_lowercase(),
        tool: plan.tool,
        root: plan.root.clone(),
        started,
        finished: false,
        undone: false,
        entries: Vec::new(),
        applied: 0,
    };
    // Si en el mismo segundo ya hubo otra ejecución, que no la pise.
    let mut n = 2;
    while journal.path_in(history).exists() {
        journal.id = format!("{started}-{:?}-{n}", plan.tool).to_lowercase();
        n += 1;
    }
    journal.save(history)?;
    let mut sum = RunSummary { journal_id: Some(journal.id.clone()), ..RunSummary::default() };
    let rows: Vec<&Change> = plan.changes.iter().filter(|c| c.selected).collect();
    progress.stage("Aplicando cambios", rows.len());
    for (i, change) in rows.iter().enumerate() {
        if progress.is_cancelled() {
            sum.cancelled = true;
            log(format!("Cancelado: quedan {} sin hacer.", rows.len() - i));
            break;
        }
        progress.inc();
        let step = format!("[{}/{}]", i + 1, rows.len());
        let result: Result<Vec<Entry>> = (|| {
            match &change.action {
                Action::Move { from, to } | Action::Quarantine { from, to } => {
                    if !from.exists() {
                        bail!("el archivo ya no está");
                    }
                    let mut created = Vec::new();
                    ensure_parent(to, &mut created)?;
                    let size = fs::metadata(from).map(|m| m.len()).unwrap_or(0);
                    if let Err(e) = move_file(from, to) {
                        for d in created.iter().rev() {
                            let _ = fs::remove_dir(d);
                        }
                        return Err(e);
                    }
                    let mut entries: Vec<Entry> = created.into_iter().map(|path| Entry::DirCreated { path }).collect();
                    entries.push(Entry::Moved { from: from.clone(), to: to.clone(), size });
                    Ok(entries)
                }
                Action::Retag { path, fields, cover } => {
                    if !path.exists() {
                        bail!("el archivo ya no está");
                    }
                    let current = tagfields::read_all(path)?;
                    let previous: Vec<(TagField, Option<String>)> = fields
                        .iter()
                        .map(|(f, _)| (*f, current.iter().find(|(c, _)| c == f).and_then(|(_, v)| v.clone())))
                        .collect();
                    let cover_changed = *cover != CoverEdit::Keep;
                    let mut cover_backup = None;
                    if cover_changed {
                        if let Some(bytes) = tagfields::read_cover(path) {
                            let name = format!("{}-{}.cover", journal.id, journal.entries.len());
                            fs::write(history.join(&name), bytes)?;
                            cover_backup = Some(name);
                        }
                    }
                    tagfields::write(path, fields, cover)?;
                    Ok(vec![Entry::Retagged { path: path.clone(), previous, cover_changed, cover_backup }])
                }
                Action::RemoveEmptyDir { path } => {
                    fs::remove_dir(path).with_context(|| "la carpeta no está vacía")?;
                    Ok(vec![Entry::DirRemoved { path: path.clone() }])
                }
                Action::Convert { from, to, target } => {
                    if !from.exists() {
                        bail!("el archivo ya no está");
                    }
                    let mut created = Vec::new();
                    ensure_parent(to, &mut created)?;
                    if let Err(e) = crate::convert::convert_file(from, to, *target, progress) {
                        for d in created.iter().rev() {
                            let _ = fs::remove_dir(d);
                        }
                        return Err(e);
                    }
                    let size = fs::metadata(to).map(|m| m.len()).unwrap_or(0);
                    let mut entries: Vec<Entry> = created.into_iter().map(|path| Entry::DirCreated { path }).collect();
                    entries.push(Entry::FileCreated { path: to.clone(), size });
                    Ok(entries)
                }
            }
        })();
        match result {
            Ok(entries) => {
                sum.done += 1;
                journal.applied += 1;
                log(format!("{step} {} {} → {}", change.action.verb(), change.before, change.after));
                journal.entries.extend(entries);
                journal.save(history)?;
            }
            Err(e) => {
                sum.errors += 1;
                let msg = format!("{step} ✗ {}: {e:#}", change.before);
                log(msg.clone());
                sum.problems.push(msg);
            }
        }
    }
    sum.skipped = plan.changes.len() - rows.len();
    journal.finished = true;
    journal.save(history)?;
    Ok(sum)
}

/// Deshace una ejecución del historial, en orden inverso. Comprueba cada
/// archivo antes de tocarlo y explica lo que no pudo restaurar.
pub fn undo(history: &Path, id: &str, progress: &Progress, log: &mut dyn FnMut(String)) -> Result<RunSummary> {
    let file = history.join(format!("{id}.json"));
    let mut journal: Journal = serde_json::from_slice(&fs::read(&file).context("no se encuentra ese registro")?)?;
    if journal.undone {
        bail!("esa ejecución ya se deshizo");
    }
    let mut sum = RunSummary { journal_id: Some(id.to_string()), ..RunSummary::default() };
    let total = journal.entries.len();
    progress.stage("Deshaciendo", total);
    let mut remaining: Vec<Entry> = Vec::new();
    for entry in journal.entries.iter().rev() {
        progress.inc();
        let r: Result<String> = (|| match entry {
            Entry::Moved { from, to, size } => {
                if !to.exists() {
                    bail!("{} ya no está donde se dejó", to.display());
                }
                if from.exists() {
                    bail!("ya hay otro archivo en {}", from.display());
                }
                let now_size = fs::metadata(to).map(|m| m.len()).unwrap_or(0);
                if now_size != *size {
                    bail!("{} cambió desde entonces (tamaño distinto): no lo toco", to.display());
                }
                let mut created = Vec::new();
                ensure_parent(from, &mut created)?;
                move_file(to, from)?;
                Ok(format!("Devuelto {} → {}", rel(&journal.root, to), rel(&journal.root, from)))
            }
            Entry::Retagged { path, previous, cover_changed, cover_backup } => {
                if !path.exists() {
                    bail!("{} ya no existe", path.display());
                }
                let cover = if *cover_changed {
                    match cover_backup {
                        Some(name) => CoverEdit::Set(fs::read(history.join(name))?),
                        None => CoverEdit::Remove,
                    }
                } else {
                    CoverEdit::Keep
                };
                tagfields::write(path, previous, &cover)?;
                Ok(format!("Etiquetas restauradas: {}", rel(&journal.root, path)))
            }
            Entry::DirCreated { path } => {
                if path.exists() {
                    fs::remove_dir(path).with_context(|| format!("{} no está vacía: se deja", path.display()))?;
                }
                Ok(format!("Carpeta creada quitada: {}", rel(&journal.root, path)))
            }
            Entry::DirRemoved { path } => {
                fs::create_dir_all(path)?;
                Ok(format!("Carpeta recreada: {}", rel(&journal.root, path)))
            }
            Entry::FileCreated { path, size } => {
                // Solo se quita la copia que creó la herramienta, y solo si
                // nadie la cambió después.
                if !path.exists() {
                    return Ok(format!("Copia ya no estaba: {}", rel(&journal.root, path)));
                }
                let now_size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                if now_size != *size {
                    bail!("{} cambió desde entonces (tamaño distinto): no la toco", path.display());
                }
                fs::remove_file(path)?;
                Ok(format!("Copia convertida quitada: {}", rel(&journal.root, path)))
            }
        })();
        match r {
            Ok(msg) => {
                sum.done += 1;
                log(msg);
            }
            Err(e) => {
                sum.errors += 1;
                let msg = format!("✗ {e:#}");
                log(msg.clone());
                sum.problems.push(msg);
                remaining.push(entry.clone());
            }
        }
    }
    remaining.reverse();
    // Lo que no se pudo deshacer queda en el registro para reintentar.
    journal.undone = remaining.is_empty();
    journal.entries = remaining;
    journal.save(history)?;
    Ok(sum)
}

/// Cuenta por tipo de acción para el resumen de la confirmación.
pub fn totals(plan: &Plan) -> Vec<(String, usize)> {
    let mut map: HashMap<&'static str, usize> = HashMap::new();
    for c in plan.changes.iter().filter(|c| c.selected) {
        *map.entry(c.action.verb()).or_default() += 1;
    }
    let mut v: Vec<(String, usize)> = map.into_iter().map(|(k, n)| (k.to_string(), n)).collect();
    v.sort();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(path: &Path, artist: &str, title: &str, album: Option<&str>) {
        // WAV mínimo válido (lofty lo lee) con etiquetas ID3 escritas por tagfields.
        let spec_rate = 8000u32;
        let samples = 800u32;
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + samples * 2).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&spec_rate.to_le_bytes());
        wav.extend_from_slice(&(spec_rate * 2).to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&(samples * 2).to_le_bytes());
        for i in 0..samples {
            let v = ((i as f32 * 0.3).sin() * 8000.0) as i16;
            wav.extend_from_slice(&v.to_le_bytes());
        }
        fs::write(path, wav).unwrap();
        let mut fields = vec![
            (TagField::Artist, Some(artist.to_string())),
            (TagField::Title, Some(title.to_string())),
        ];
        if let Some(a) = album {
            fields.push((TagField::Album, Some(a.to_string())));
        }
        tagfields::write(path, &fields, &CoverEdit::Keep).unwrap();
    }

    fn snapshot(root: &Path) -> Vec<String> {
        let mut v: Vec<String> = WalkDir::new(root)
            .min_depth(1)
            .into_iter()
            .filter_map(|e| e.ok())
            .map(|e| rel(root, e.path()))
            .collect();
        v.sort();
        v
    }

    #[test]
    fn convert_makes_copies_never_touches_originals_and_undo_removes_copies() {
        let dir = tempfile::tempdir().unwrap();
        let lib = dir.path().join("lib");
        let hist = dir.path().join("hist");
        fs::create_dir_all(lib.join("sub")).unwrap();
        tone(&lib.join("a.wav"), "Adele", "Hello", None);
        tone(&lib.join("sub/b.wav"), "Queen", "One Vision", None);
        let before = snapshot(&lib);
        let a_bytes = fs::read(lib.join("a.wav")).unwrap();
        let progress = Progress::default();
        let p = plan(ToolKind::Convert, &lib, &ToolOptions::default(), &progress).unwrap();
        assert_eq!(snapshot(&lib), before, "simular no toca nada");
        assert_eq!(p.changes.len(), 2);
        assert!(p.changes.iter().all(|c| c.warning.is_none()), "WAV no es con pérdida");
        let s = apply(&p, &hist, &progress, &mut |_| {}).unwrap();
        assert_eq!(s.done, 2, "{:?}", s.problems);
        assert!(lib.join("convertido/a.flac").exists());
        assert!(lib.join("convertido/sub/b.flac").exists());
        assert_eq!(fs::read(lib.join("a.wav")).unwrap(), a_bytes, "el original no cambia");
        let t = tagfields::read_all(&lib.join("convertido/sub/b.flac")).unwrap();
        assert!(t.contains(&(TagField::Artist, Some("Queen".into()))));
        // Otra simulación: las copias ya existen → omitidas, no se duplican.
        let again = plan(ToolKind::Convert, &lib, &ToolOptions::default(), &progress).unwrap();
        assert!(again.changes.is_empty());
        undo(&hist, &s.journal_id.unwrap(), &progress, &mut |_| {}).unwrap();
        assert_eq!(snapshot(&lib), before, "deshacer quita solo las copias y sus carpetas");
    }

    #[test]
    fn edit_tags_filter_warnings_apply_and_undo() {
        let dir = tempfile::tempdir().unwrap();
        let lib = dir.path().join("lib");
        let hist = dir.path().join("hist");
        fs::create_dir_all(&lib).unwrap();
        tone(&lib.join("Adele - Hello.wav"), "Adele", "Hello", Some("25"));
        tone(&lib.join("Queen - One Vision.wav"), "Queen", "One Vision", None);
        let progress = Progress::default();
        let mut opts = ToolOptions::default();
        // Sin cambios pedidos: error claro, nada se planifica.
        assert!(plan(ToolKind::EditTags, &lib, &opts, &progress).is_err());
        // Año inválido: se rechaza antes de tocar nada.
        opts.tag_edit.set_value(TagField::Year, "85".into());
        assert!(plan(ToolKind::EditTags, &lib, &opts, &progress).is_err());
        opts.tag_edit.set_value(TagField::Year, "1985".into());
        opts.tag_edit.set_value(TagField::Album, "Greatest".into());
        opts.tag_edit.filter = "adele".into();
        let p = plan(ToolKind::EditTags, &lib, &opts, &progress).unwrap();
        assert_eq!(p.changes.len(), 1, "el filtro deja solo a Adele");
        assert!(p.changes[0].warning.as_deref().unwrap().contains("Álbum"), "avisa que reemplaza el álbum");
        assert!(p.changes[0].after.contains("Álbum: 25 → Greatest"));
        let s = apply(&p, &hist, &progress, &mut |_| {}).unwrap();
        assert_eq!(s.done, 1);
        let now = tagfields::read_all(&lib.join("Adele - Hello.wav")).unwrap();
        assert!(now.contains(&(TagField::Album, Some("Greatest".into()))));
        assert!(now.contains(&(TagField::Year, Some("1985".into()))));
        // Queen no se tocó.
        let q = tagfields::read_all(&lib.join("Queen - One Vision.wav")).unwrap();
        assert!(q.contains(&(TagField::Album, None)));
        // Repetir: ya tiene esos valores → omitido, sin cambios.
        let again = plan(ToolKind::EditTags, &lib, &opts, &progress).unwrap();
        assert!(again.changes.is_empty());
        // Deshacer devuelve el álbum original.
        undo(&hist, &s.journal_id.unwrap(), &progress, &mut |_| {}).unwrap();
        let back = tagfields::read_all(&lib.join("Adele - Hello.wav")).unwrap();
        assert!(back.contains(&(TagField::Album, Some("25".into()))));
        assert!(back.contains(&(TagField::Year, None)));
        // El mismo título a varios archivos se avisa.
        let mut t = ToolOptions::default();
        t.tag_edit.set_value(TagField::Title, "X".into());
        let p = plan(ToolKind::EditTags, &lib, &t, &progress).unwrap();
        assert!(p.changes.iter().all(|c| c.warning.as_deref().unwrap().contains("mismo Título")));
    }

    #[test]
    fn rename_preview_equals_applied_and_undo_restores() {
        let dir = tempfile::tempdir().unwrap();
        let lib = dir.path().join("lib");
        let hist = dir.path().join("hist");
        fs::create_dir_all(lib.join("sub")).unwrap();
        tone(&lib.join("a.wav"), "Adele", "Hello", None);
        tone(&lib.join("sub/b.wav"), "Queen", "Bohemian Rhapsody", None);
        tone(&lib.join("c.wav"), "Sin", "", None); // sin título → omitido
        let before = snapshot(&lib);
        let progress = Progress::default();
        let p = plan(ToolKind::Rename, &lib, &ToolOptions::default(), &progress).unwrap();
        // Planificar no toca nada.
        assert_eq!(snapshot(&lib), before);
        assert_eq!(p.changes.len(), 2);
        assert_eq!(p.skipped.len(), 1);
        let expected: Vec<PathBuf> = p
            .changes
            .iter()
            .map(|c| match &c.action {
                Action::Move { to, .. } => to.clone(),
                _ => unreachable!(),
            })
            .collect();
        let s = apply(&p, &hist, &progress, &mut |_| {}).unwrap();
        assert_eq!(s.done, 2);
        for to in &expected {
            assert!(to.exists(), "{} debería existir", to.display());
        }
        assert!(lib.join("Adele - Hello.wav").exists());
        let id = s.journal_id.unwrap();
        let u = undo(&hist, &id, &progress, &mut |_| {}).unwrap();
        assert_eq!(u.errors, 0);
        assert_eq!(snapshot(&lib), before);
        assert!(load_history(&hist)[0].undone);
    }

    #[test]
    fn organize_creates_folders_and_undo_removes_them() {
        let dir = tempfile::tempdir().unwrap();
        let lib = dir.path().join("lib");
        let hist = dir.path().join("hist");
        fs::create_dir_all(&lib).unwrap();
        tone(&lib.join("x.wav"), "Muse", "Uprising", Some("The Resistance"));
        tone(&lib.join("y.wav"), "Muse", "Starlight", None); // sin álbum → omitido
        let before = snapshot(&lib);
        let progress = Progress::default();
        let p = plan(ToolKind::Organize, &lib, &ToolOptions::default(), &progress).unwrap();
        assert_eq!(p.changes.len(), 1);
        assert_eq!(p.changes[0].after, Path::new("Muse").join("The Resistance").join("x.wav").display().to_string());
        let s = apply(&p, &hist, &progress, &mut |_| {}).unwrap();
        assert!(lib.join("Muse/The Resistance/x.wav").exists());
        undo(&hist, &s.journal_id.unwrap(), &progress, &mut |_| {}).unwrap();
        assert_eq!(snapshot(&lib), before);
    }

    #[test]
    fn unchecked_rows_are_not_applied() {
        let dir = tempfile::tempdir().unwrap();
        let lib = dir.path().join("lib");
        fs::create_dir_all(&lib).unwrap();
        tone(&lib.join("a.wav"), "A", "Uno", None);
        tone(&lib.join("b.wav"), "B", "Dos", None);
        let progress = Progress::default();
        let mut p = plan(ToolKind::Rename, &lib, &ToolOptions::default(), &progress).unwrap();
        p.changes[0].selected = false;
        let s = apply(&p, &dir.path().join("h"), &progress, &mut |_| {}).unwrap();
        assert_eq!((s.done, s.skipped), (1, 1));
        assert!(lib.join("a.wav").exists());
        assert!(lib.join("B - Dos.wav").exists());
    }

    #[test]
    fn cancel_stops_between_files_and_journal_has_what_was_done() {
        let dir = tempfile::tempdir().unwrap();
        let lib = dir.path().join("lib");
        let hist = dir.path().join("h");
        fs::create_dir_all(&lib).unwrap();
        for i in 0..4 {
            tone(&lib.join(format!("{i}.wav")), "Art", &format!("T{i}"), None);
        }
        let progress = Progress::default();
        let p = plan(ToolKind::Rename, &lib, &ToolOptions::default(), &progress).unwrap();
        let mut count = 0;
        let pr = progress.clone();
        let s = apply(&p, &hist, &progress, &mut |_| {
            count += 1;
            if count == 2 {
                pr.cancel();
            }
        })
        .unwrap();
        assert!(s.cancelled);
        assert_eq!(s.done, 2);
        let j = &load_history(&hist)[0];
        assert_eq!(j.entries.len(), 2);
        let u = undo(&hist, &j.id, &Progress::default(), &mut |_| {}).unwrap();
        assert_eq!(u.done, 2);
        assert!(lib.join("0.wav").exists() && lib.join("1.wav").exists());
    }

    #[test]
    fn undo_skips_files_changed_since() {
        let dir = tempfile::tempdir().unwrap();
        let lib = dir.path().join("lib");
        let hist = dir.path().join("h");
        fs::create_dir_all(&lib).unwrap();
        tone(&lib.join("a.wav"), "A", "Uno", None);
        let progress = Progress::default();
        let p = plan(ToolKind::Rename, &lib, &ToolOptions::default(), &progress).unwrap();
        let s = apply(&p, &hist, &progress, &mut |_| {}).unwrap();
        // El usuario modifica el archivo después.
        fs::write(lib.join("A - Uno.wav"), b"otro contenido").unwrap();
        let u = undo(&hist, &s.journal_id.unwrap(), &progress, &mut |_| {}).unwrap();
        assert_eq!(u.errors, 1);
        assert!(u.problems[0].contains("cambió"));
        assert!(lib.join("A - Uno.wav").exists());
    }

    #[test]
    fn retag_undo_restores_previous_values() {
        let dir = tempfile::tempdir().unwrap();
        let lib = dir.path().join("lib");
        let hist = dir.path().join("h");
        fs::create_dir_all(&lib).unwrap();
        let f = lib.join("a.wav");
        tone(&f, "A", "Uno", Some("Viejo"));
        let p = Plan {
            tool: ToolKind::Complete,
            root: lib.clone(),
            options: ToolOptions::default(),
            changes: vec![Change {
                action: Action::Retag {
                    path: f.clone(),
                    fields: vec![(TagField::Album, Some("Nuevo".into())), (TagField::Year, Some("1999".into()))],
                    cover: CoverEdit::Keep,
                },
                before: "a.wav".into(),
                after: String::new(),
                warning: None,
                selected: true,
                group: None,
            }],
            skipped: vec![],
            scanned: 1,
            groups: vec![],
        };
        let progress = Progress::default();
        let s = apply(&p, &hist, &progress, &mut |_| {}).unwrap();
        let t = Tags::read(&f).unwrap();
        assert_eq!(t.album.as_deref(), Some("Nuevo"));
        assert_eq!(t.year, Some(1999));
        undo(&hist, &s.journal_id.unwrap(), &progress, &mut |_| {}).unwrap();
        let t = Tags::read(&f).unwrap();
        assert_eq!(t.album.as_deref(), Some("Viejo"));
        assert_eq!(t.year, None);
    }

    #[test]
    fn home_and_root_are_refused() {
        if let Some(home) = dirs::home_dir() {
            assert!(folder_problem(&home).is_some());
        }
        assert!(folder_problem(Path::new("/")).is_some());
        let dir = tempfile::tempdir().unwrap();
        assert!(folder_problem(dir.path()).is_none());
    }

    #[test]
    fn consolidate_numbers_name_clashes() {
        let dir = tempfile::tempdir().unwrap();
        let lib = dir.path().join("lib");
        fs::create_dir_all(lib.join("x")).unwrap();
        tone(&lib.join("a.wav"), "A", "Uno", None);
        tone(&lib.join("x/a.wav"), "A", "Uno", None);
        let mut o = ToolOptions::default();
        o.remove_empty_dirs = true;
        let progress = Progress::default();
        let p = plan(ToolKind::Consolidate, &lib, &o, &progress).unwrap();
        assert_eq!(p.changes.len(), 2);
        assert_eq!(p.changes[0].after, "a_2.wav");
        assert!(p.changes[0].warning.is_some());
        assert!(matches!(p.changes[1].action, Action::RemoveEmptyDir { .. }));
        let s = apply(&p, &dir.path().join("h"), &progress, &mut |_| {}).unwrap();
        assert_eq!(s.errors, 0);
        assert!(!lib.join("x").exists());
        undo(&dir.path().join("h"), &s.journal_id.unwrap(), &progress, &mut |_| {}).unwrap();
        assert!(lib.join("x/a.wav").exists());
    }

    #[test]
    fn utc_format() {
        assert_eq!(format_utc(0), "1970-01-01 00:00 UTC");
        assert_eq!(format_utc(1_765_500_000), "2025-12-12 00:40 UTC");
    }
}
