//! Panel "Herramientas de biblioteca": elegir herramienta → simular (vista
//! previa, nada se toca) → confirmar → aplicar paso a paso → deshacer.
//!
//! Toda la lógica de archivos está en `rustamp_tools::plan`; aquí solo se
//! pinta y se gestiona el estado. Se pinta con el `ModalStyle` del tema
//! activo, así se ve igual de legible en los tres temas.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

use image::RgbaImage;
use rustamp_skin::modal::ModalStyle;
use rustamp_skin::ui_font::{self, TextSize};
use rustamp_tools::commands::Progress;
use rustamp_tools::plan::{self, CoverChoice, EDITABLE_FIELDS, Journal, OrganizeMode, Plan, RunSummary, ToolKind, ToolOptions};
use rustamp_tools::tagfields::TagField;
use serde::{Deserialize, Serialize};

use crate::track_info::{fit, fit_left, wrap};

pub type Rect = (u32, u32, u32, u32);

/// Qué hay seleccionado a la izquierda.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sel {
    Tool(ToolKind),
    /// Editor de playlists inteligentes (no toca archivos).
    Smart,
    History,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Choose,
    Planning,
    Preview,
    Confirm,
    Applying,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortMode {
    File,
    Action,
    Warnings,
}

impl SortMode {
    fn label(self) -> &'static str {
        match self {
            SortMode::File => "Orden: archivo",
            SortMode::Action => "Orden: acción",
            SortMode::Warnings => "Orden: avisos",
        }
    }
    fn next(self) -> Self {
        match self {
            SortMode::File => SortMode::Action,
            SortMode::Action => SortMode::Warnings,
            SortMode::Warnings => SortMode::File,
        }
    }
}

/// Casilla de texto con el foco (editor de etiquetas).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Filter,
    Field(TagField),
    SmartName,
    /// Regla, segundo valor (para "entre").
    SmartValue(usize, bool),
}

/// Tecla para la casilla con foco.
pub enum KeyIn<'a> {
    Text(&'a str),
    Backspace,
    Next,
    Escape,
}

/// Lo que se puede pulsar.
#[derive(Debug, Clone, PartialEq)]
pub enum PanelAction {
    Select(Sel),
    ChooseFolder,
    ToggleRecursive,
    SetOrganize(OrganizeMode),
    ToggleRemoveEmpty,
    ToggleDedupeOnline,
    ToggleDedupeDamaged,
    Simulate,
    Cancel,
    Back,
    SelectAll(bool),
    ToggleRow(usize),
    ToggleWarningsOnly,
    ToggleSkipped,
    CycleSort,
    AskApply,
    ConfirmApply,
    SetKeeper(usize, usize),
    Play(PathBuf),
    UndoLast,
    Undo(String),
    NewRun,
    RefreshHistory,
    Focus(Focus),
    ToggleClear(TagField),
    CoverKeep,
    CoverRemove,
    PickCover,
    SetConvert(rustamp_tools::convert::ConvertTarget),
    SmartNew,
    SmartEdit(usize),
    SmartDelete(usize),
    SmartMatchAll(bool),
    /// Abre/cierra la lista de opciones de una regla (campo, condición, tonalidad).
    SmartMenu(usize, SmartMenu),
    SmartSetField(usize, rustamp_core::smart::Field),
    SmartSetOp(usize, rustamp_core::smart::Op),
    /// Valor elegido de una lista (tonalidad, sugerencia de género/artista).
    SmartSetValue(usize, bool, String),
    /// Barra de una regla numérica: (regla, segundo valor, posición 0..=1000).
    SmartSlide(usize, bool, u16),
    SmartRemove(usize),
    SmartAdd,
    /// Analizar las pistas a las que les falta BPM/tono/volumen.
    SmartAnalyze,
    /// Guardar la regla y crear/rehacer su playlist (lo hace la app).
    SmartSave,
}

/// Qué lista de opciones está abierta bajo una regla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmartMenu {
    Field,
    Op,
    Key,
}

/// Una pista de la vista previa.
#[derive(Debug, Clone, Default)]
pub struct PreviewRow {
    pub path: Option<PathBuf>,
    pub title: String,
    pub bpm: Option<f64>,
    pub key: Option<String>,
    pub year: Option<i32>,
    pub duration_s: Option<f64>,
}

/// Vista previa de la regla en edición (la calcula la app).
#[derive(Debug, Clone, Default)]
pub struct SmartPreview {
    pub matches: usize,
    /// Pistas revisadas (toda la biblioteca).
    pub total: usize,
    /// Sin analizar (falta BPM, tono o volumen): se arregla con "Analizar ahora".
    pub no_data: usize,
    /// Les falta un dato de las etiquetas (año, género, artista).
    pub no_tag: usize,
    pub rows: Vec<PreviewRow>,
    pub loading: bool,
    /// (hechas, total) mientras corre "Analizar ahora".
    pub analyzing: Option<(usize, usize)>,
}

/// Filas de la vista previa que se pintan (el resto queda en "… y N más").
pub const PREVIEW_ROWS: usize = 200;

enum Msg {
    Planned(Result<Plan, String>),
    Log(String),
    Finished(Result<RunSummary, String>),
}

/// Preferencias que se recuerdan entre sesiones.
#[derive(Serialize, Deserialize, Default)]
struct Prefs {
    root: Option<PathBuf>,
    options: Option<ToolOptions>,
}

fn prefs_path() -> Option<PathBuf> {
    rustamp_tools::config::config_dir().ok().map(|d| d.join("tools-panel.json"))
}

pub struct ToolsPanel {
    pub sel: Sel,
    pub root: PathBuf,
    pub options: ToolOptions,
    pub stage: Stage,
    pub plan: Option<Plan>,
    pub progress: Progress,
    pub log: Vec<String>,
    pub summary: Option<RunSummary>,
    /// Título del resumen ("Cambios aplicados" / "Deshacer").
    summary_title: String,
    pub error: Option<String>,
    pub scroll: u32,
    content_h: u32,
    view_h: u32,
    only_warnings: bool,
    show_skipped: bool,
    sort: SortMode,
    rx: Option<Receiver<Msg>>,
    history: Vec<Journal>,
    history_dir: PathBuf,
    hits: Vec<(Rect, PanelAction)>,
    /// Guardar preferencias en disco (desactivado en tests).
    persist: bool,
    pub focus: Option<Focus>,
    pub smart_saved: Vec<rustamp_core::smart::SmartPlaylist>,
    pub smart_edit: rustamp_core::smart::SmartPlaylist,
    /// Índice de la guardada que se edita (None = nueva).
    pub smart_editing: Option<usize>,
    pub smart_preview: SmartPreview,
    /// La regla cambió: la app debe recalcular la vista previa.
    pub smart_changed: bool,
    pub smart_notice: Option<String>,
    pub smart_menu: Option<(usize, SmartMenu)>,
    /// Géneros y artistas de la biblioteca (más frecuentes primero), para sugerir.
    pub smart_genres: Vec<String>,
    pub smart_artists: Vec<String>,
    /// Barra que se está arrastrando: (zona, regla, segundo valor).
    smart_slide: Option<(Rect, usize, bool)>,
}

impl ToolsPanel {
    pub fn new(default_root: PathBuf) -> Self {
        let prefs: Prefs = prefs_path()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let mut root = prefs.root.unwrap_or(default_root);
        // Si la carpeta "Música" del sistema es la personal entera, proponer ~/Music.
        if plan::folder_problem(&root).is_some() {
            if let Some(m) = dirs::home_dir().map(|h| h.join("Music")).filter(|m| m.is_dir()) {
                root = m;
            }
        }
        let history_dir = plan::history_dir().unwrap_or_else(|_| std::env::temp_dir().join("rustamp-historial"));
        Self {
            sel: Sel::Tool(ToolKind::Rename),
            root,
            options: prefs.options.unwrap_or_default(),
            stage: Stage::Choose,
            plan: None,
            progress: Progress::default(),
            log: Vec::new(),
            summary: None,
            summary_title: String::new(),
            error: None,
            scroll: 0,
            content_h: 0,
            view_h: 0,
            only_warnings: false,
            show_skipped: false,
            sort: SortMode::File,
            rx: None,
            history: Vec::new(),
            history_dir,
            hits: Vec::new(),
            persist: true,
            focus: None,
            smart_saved: Vec::new(),
            smart_edit: Self::new_smart(&[]),
            smart_editing: None,
            smart_preview: SmartPreview::default(),
            smart_changed: true,
            smart_notice: None,
            smart_menu: None,
            smart_genres: Vec::new(),
            smart_artists: Vec::new(),
            smart_slide: None,
        }
    }

    fn new_smart(saved: &[rustamp_core::smart::SmartPlaylist]) -> rustamp_core::smart::SmartPlaylist {
        let mut n = saved.len() + 1;
        while saved.iter().any(|s| s.name == format!("Smart · Lista {n}")) {
            n += 1;
        }
        rustamp_core::smart::SmartPlaylist { name: format!("Smart · Lista {n}"), ..Default::default() }
    }

    fn save_prefs(&self) {
        if !self.persist {
            return;
        }
        if let Some(p) = prefs_path() {
            let prefs = Prefs { root: Some(self.root.clone()), options: Some(self.options.clone()) };
            if let Ok(b) = serde_json::to_vec_pretty(&prefs) {
                let _ = std::fs::write(p, b);
            }
        }
    }

    /// Imagen elegida para la carátula (editor de etiquetas).
    pub fn set_cover_file(&mut self, path: PathBuf) {
        self.options.tag_edit.cover = CoverChoice::File(path);
    }

    /// Escribe en la casilla con foco. `true` si la tecla se usó.
    pub fn key(&mut self, k: KeyIn) -> bool {
        let Some(focus) = self.focus else { return false };
        if self.busy() || self.stage != Stage::Choose {
            self.focus = None;
            return false;
        }
        if matches!(focus, Focus::SmartName | Focus::SmartValue(..)) {
            return self.smart_key(focus, k);
        }
        let spec = &mut self.options.tag_edit;
        let mut text = match focus {
            Focus::Filter => spec.filter.clone(),
            Focus::Field(f) => spec.value(f).to_string(),
            _ => return false,
        };
        match k {
            KeyIn::Text(t) => {
                for ch in t.chars().filter(|c| !c.is_control()) {
                    if text.chars().count() < 200 {
                        text.push(ch);
                    }
                }
            }
            KeyIn::Backspace => {
                text.pop();
            }
            KeyIn::Escape => {
                self.focus = None;
                return true;
            }
            KeyIn::Next => {
                let order: Vec<Focus> = std::iter::once(Focus::Filter)
                    .chain(EDITABLE_FIELDS.iter().map(|f| Focus::Field(*f)))
                    .collect();
                let i = order.iter().position(|f| *f == focus).unwrap_or(0);
                self.focus = order.get(i + 1).copied();
                return true;
            }
        }
        match focus {
            Focus::SmartName | Focus::SmartValue(..) => {}
            Focus::Filter => spec.filter = text,
            Focus::Field(f) => {
                // Escribir un valor anula "Vaciar".
                if spec.clears(f) && !text.is_empty() {
                    spec.toggle_clear(f);
                }
                spec.set_value(f, text);
            }
        }
        true
    }

    fn smart_key(&mut self, focus: Focus, k: KeyIn) -> bool {
        let edit = &mut self.smart_edit;
        let text: &mut String = match focus {
            Focus::SmartName => &mut edit.name,
            Focus::SmartValue(i, second) => match edit.rules.get_mut(i) {
                Some(r) if second => &mut r.value2,
                Some(r) => &mut r.value,
                None => return false,
            },
            _ => return false,
        };
        match k {
            KeyIn::Text(t) => {
                for ch in t.chars().filter(|c| !c.is_control()) {
                    if text.chars().count() < 80 {
                        text.push(ch);
                    }
                }
            }
            KeyIn::Backspace => {
                text.pop();
            }
            KeyIn::Escape => {
                self.focus = None;
                return true;
            }
            KeyIn::Next => {
                let mut order = vec![Focus::SmartName];
                for (i, r) in self.smart_edit.rules.iter().enumerate() {
                    if r.op.values() >= 1 {
                        order.push(Focus::SmartValue(i, false));
                    }
                    if r.op.values() >= 2 {
                        order.push(Focus::SmartValue(i, true));
                    }
                }
                let i = order.iter().position(|f| *f == focus).unwrap_or(0);
                self.focus = order.get(i + 1).copied();
                return true;
            }
        }
        if focus != Focus::SmartName {
            self.smart_changed = true;
        }
        true
    }

    /// Las reglas guardadas cambiaron en disco (o al abrir).
    pub fn set_smart_saved(&mut self, saved: Vec<rustamp_core::smart::SmartPlaylist>) {
        self.smart_saved = saved;
        if self.smart_editing.is_some_and(|i| i >= self.smart_saved.len()) {
            self.smart_editing = None;
        }
    }

    /// Tras guardar: queda en edición la guardada.
    pub fn smart_saved_ok(&mut self, index: usize, notice: String) {
        self.smart_editing = Some(index);
        self.smart_notice = Some(notice);
    }

    pub fn busy(&self) -> bool {
        self.rx.is_some()
    }

    pub fn set_root(&mut self, root: PathBuf) {
        self.root = root;
        self.back_to_choose();
        self.save_prefs();
    }

    pub fn scroll_by(&mut self, px: i32) {
        let max = self.content_h.saturating_sub(self.view_h);
        self.scroll = (self.scroll as i32 + px).clamp(0, max as i32) as u32;
    }

    fn back_to_choose(&mut self) {
        if self.busy() {
            return;
        }
        self.stage = Stage::Choose;
        self.plan = None;
        self.error = None;
        self.scroll = 0;
    }

    /// Recoge mensajes de los hilos. Devuelve `true` si hay que repintar.
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.rx else {
            return false;
        };
        let mut changed = false;
        let mut done = false;
        while let Ok(msg) = rx.try_recv() {
            changed = true;
            match msg {
                Msg::Planned(Ok(p)) => {
                    self.plan = Some(p);
                    self.stage = Stage::Preview;
                    self.scroll = 0;
                    done = true;
                }
                Msg::Planned(Err(e)) => {
                    self.error = Some(e);
                    self.stage = Stage::Choose;
                    done = true;
                }
                Msg::Log(line) => {
                    self.log.push(line);
                    if self.log.len() > 2000 {
                        self.log.drain(..500);
                    }
                }
                Msg::Finished(r) => {
                    match r {
                        Ok(s) => self.summary = Some(s),
                        Err(e) => self.error = Some(e),
                    }
                    self.stage = Stage::Done;
                    self.history = plan::load_history(&self.history_dir);
                    done = true;
                }
            }
        }
        if done {
            self.rx = None;
        }
        // Mientras trabaja, la barra de progreso cambia sola.
        changed || self.rx.is_some()
    }

    /// Ejecuta una acción interna. Devuelve la acción si la tiene que hacer
    /// la app (elegir carpeta, reproducir).
    pub fn handle(&mut self, action: PanelAction) -> Option<PanelAction> {
        if !matches!(action, PanelAction::Focus(_)) {
            self.focus = None;
        }
        match action {
            PanelAction::Focus(f) => self.focus = Some(f),
            PanelAction::ToggleClear(f) => self.options.tag_edit.toggle_clear(f),
            PanelAction::CoverKeep => self.options.tag_edit.cover = CoverChoice::Keep,
            PanelAction::CoverRemove => self.options.tag_edit.cover = CoverChoice::Remove,
            PanelAction::PickCover => return Some(action),
            PanelAction::SetConvert(t) => {
                self.options.convert_to = t;
                self.save_prefs();
            }
            PanelAction::SmartNew => {
                self.smart_edit = Self::new_smart(&self.smart_saved);
                self.smart_editing = None;
                self.smart_notice = None;
                self.smart_changed = true;
                self.smart_menu = None;
            }
            PanelAction::SmartEdit(i) => {
                if let Some(sp) = self.smart_saved.get(i) {
                    self.smart_edit = sp.clone();
                    self.smart_editing = Some(i);
                    self.smart_notice = None;
                    self.smart_menu = None;
                    self.smart_changed = true;
                }
            }
            PanelAction::SmartDelete(_) | PanelAction::SmartSave => return Some(action),
            PanelAction::SmartMatchAll(all) => {
                self.smart_edit.match_all = all;
                self.smart_changed = true;
            }
            PanelAction::SmartMenu(i, m) => {
                self.smart_menu = if self.smart_menu == Some((i, m)) { None } else { Some((i, m)) };
            }
            PanelAction::SmartSetField(i, f) => {
                if let Some(r) = self.smart_edit.rules.get_mut(i) {
                    r.set_field(f);
                    self.smart_changed = true;
                }
                self.smart_menu = None;
                // Texto libre: directo a escribir.
                if matches!(f, rustamp_core::smart::Field::Genre | rustamp_core::smart::Field::Artist) {
                    self.focus = Some(Focus::SmartValue(i, false));
                }
            }
            PanelAction::SmartSetOp(i, op) => {
                if let Some(r) = self.smart_edit.rules.get_mut(i) {
                    r.set_op(op);
                    self.smart_changed = true;
                }
                self.smart_menu = None;
            }
            PanelAction::SmartSetValue(i, second, v) => {
                if let Some(r) = self.smart_edit.rules.get_mut(i) {
                    if second {
                        r.value2 = v;
                    } else {
                        r.value = v;
                    }
                    self.smart_changed = true;
                }
                self.smart_menu = None;
                self.focus = None;
            }
            PanelAction::SmartSlide(i, second, frac) => {
                self.smart_slide = self
                    .hits
                    .iter()
                    .find(|(_, a)| matches!(a, PanelAction::SmartSlide(j, s2, _) if *j == i && *s2 == second))
                    .map(|(r, _)| (*r, i, second));
                self.focus = None;
                self.set_slide(i, second, frac);
            }
            PanelAction::SmartRemove(i) => {
                if i < self.smart_edit.rules.len() {
                    self.smart_edit.rules.remove(i);
                    self.smart_changed = true;
                }
                self.smart_menu = None;
            }
            PanelAction::SmartAnalyze => return Some(action),
            PanelAction::SmartAdd => {
                if self.smart_edit.rules.len() < 12 {
                    let next = rustamp_core::smart::Field::ALL
                        .iter()
                        .copied()
                        .find(|f| !self.smart_edit.rules.iter().any(|r| r.field == *f))
                        .unwrap_or(rustamp_core::smart::Field::Genre);
                    self.smart_edit.rules.push(rustamp_core::smart::Rule::new(next));
                    self.smart_changed = true;
                    // Elegir el campo es lo primero: se abre la lista.
                    self.smart_menu = Some((self.smart_edit.rules.len() - 1, SmartMenu::Field));
                }
            }
            PanelAction::Select(sel) => {
                if self.busy() {
                    return None;
                }
                self.sel = sel;
                self.back_to_choose();
                self.summary = None;
                if sel == Sel::History {
                    self.history = plan::load_history(&self.history_dir);
                }
            }
            PanelAction::ChooseFolder | PanelAction::Play(_) => return Some(action),
            PanelAction::ToggleRecursive => {
                self.options.recursive = !self.options.recursive;
                self.save_prefs();
            }
            PanelAction::SetOrganize(m) => {
                self.options.organize = m;
                self.save_prefs();
            }
            PanelAction::ToggleRemoveEmpty => {
                self.options.remove_empty_dirs = !self.options.remove_empty_dirs;
                self.save_prefs();
            }
            PanelAction::ToggleDedupeOnline => {
                self.options.dedupe_online = !self.options.dedupe_online;
                self.save_prefs();
            }
            PanelAction::ToggleDedupeDamaged => {
                self.options.dedupe_damaged = !self.options.dedupe_damaged;
                self.save_prefs();
            }
            PanelAction::Simulate => self.start_plan(),
            PanelAction::Cancel => {
                if self.busy() {
                    self.progress.cancel();
                } else if self.stage == Stage::Confirm {
                    self.stage = Stage::Preview;
                }
            }
            PanelAction::Back => self.back_to_choose(),
            PanelAction::SelectAll(v) => {
                if let Some(p) = &mut self.plan {
                    for c in &mut p.changes {
                        c.selected = v;
                    }
                }
            }
            PanelAction::ToggleRow(i) => {
                if let Some(c) = self.plan.as_mut().and_then(|p| p.changes.get_mut(i)) {
                    c.selected = !c.selected;
                }
            }
            PanelAction::ToggleWarningsOnly => self.only_warnings = !self.only_warnings,
            PanelAction::ToggleSkipped => self.show_skipped = !self.show_skipped,
            PanelAction::CycleSort => {
                self.sort = self.sort.next();
                if let Some(p) = &mut self.plan {
                    if p.tool != ToolKind::Dedupe {
                        match self.sort {
                            SortMode::File => p.changes.sort_by(|a, b| a.before.to_lowercase().cmp(&b.before.to_lowercase())),
                            SortMode::Action => p.changes.sort_by(|a, b| a.action.verb().cmp(b.action.verb()).then(a.before.cmp(&b.before))),
                            SortMode::Warnings => p.changes.sort_by_key(|c| c.warning.is_none()),
                        }
                    }
                }
            }
            PanelAction::AskApply => {
                if self.plan.as_ref().is_some_and(|p| p.selected() > 0) {
                    self.stage = Stage::Confirm;
                    self.scroll = 0;
                }
            }
            PanelAction::ConfirmApply => self.start_apply(),
            PanelAction::SetKeeper(g, k) => {
                if let Some(p) = &mut self.plan {
                    p.set_keeper(g, k);
                }
            }
            PanelAction::UndoLast => {
                if let Some(id) = self.summary.as_ref().and_then(|s| s.journal_id.clone()) {
                    self.start_undo(id);
                }
            }
            PanelAction::Undo(id) => self.start_undo(id),
            PanelAction::NewRun => {
                self.summary = None;
                self.log.clear();
                self.back_to_choose();
            }
            PanelAction::RefreshHistory => self.history = plan::load_history(&self.history_dir),
        }
        None
    }

    fn start_plan(&mut self) {
        let Sel::Tool(tool) = self.sel else { return };
        if self.busy() {
            return;
        }
        if let Some(problem) = plan::folder_problem(&self.root) {
            self.error = Some(problem);
            return;
        }
        self.error = None;
        self.progress = Progress::default();
        self.stage = Stage::Planning;
        let (tx, rx) = channel();
        self.rx = Some(rx);
        let root = self.root.clone();
        let options = self.options.clone();
        let progress = self.progress.clone();
        std::thread::spawn(move || {
            let r = plan::plan(tool, &root, &options, &progress).map_err(|e| format!("{e:#}"));
            let _ = tx.send(Msg::Planned(r));
        });
    }

    fn start_apply(&mut self) {
        let Some(p) = self.plan.clone() else { return };
        if self.busy() {
            return;
        }
        self.progress = Progress::default();
        self.stage = Stage::Applying;
        self.log.clear();
        self.summary_title = "Cambios aplicados".into();
        self.scroll = 0;
        let (tx, rx) = channel();
        self.rx = Some(rx);
        let progress = self.progress.clone();
        let dir = self.history_dir.clone();
        std::thread::spawn(move || {
            let log_tx = tx.clone();
            let r = plan::apply(&p, &dir, &progress, &mut |line| {
                let _ = log_tx.send(Msg::Log(line));
            })
            .map_err(|e| format!("{e:#}"));
            let _ = tx.send(Msg::Finished(r));
        });
    }

    fn start_undo(&mut self, id: String) {
        if self.busy() {
            return;
        }
        self.progress = Progress::default();
        self.stage = Stage::Applying;
        self.log.clear();
        self.summary_title = "Deshacer".into();
        self.scroll = 0;
        let (tx, rx) = channel();
        self.rx = Some(rx);
        let progress = self.progress.clone();
        let dir = self.history_dir.clone();
        std::thread::spawn(move || {
            let log_tx = tx.clone();
            let r = plan::undo(&dir, &id, &progress, &mut |line| {
                let _ = log_tx.send(Msg::Log(line));
            })
            .map_err(|e| format!("{e:#}"));
            let _ = tx.send(Msg::Finished(r));
        });
    }

    /// Acción bajo el punto (coordenadas de ventana).
    pub fn hit(&self, x: i32, y: i32) -> Option<PanelAction> {
        if x < 0 || y < 0 {
            return None;
        }
        let (x, y) = (x as u32, y as u32);
        self.hits
            .iter()
            .rev()
            .find(|((rx, ry, rw, rh), _)| x >= *rx && x < rx + rw && y >= *ry && y < ry + rh)
            .map(|((rx, _, rw, _), a)| match a {
                PanelAction::SmartSlide(i, second, _) => PanelAction::SmartSlide(*i, *second, slide_frac(x, *rx, *rw)),
                a => a.clone(),
            })
    }

    /// Arrastre de una barra de regla. `true` si había una en curso.
    pub fn drag_to(&mut self, x: i32) -> bool {
        let Some(((rx, _, rw, _), i, second)) = self.smart_slide else { return false };
        self.set_slide(i, second, slide_frac(x.max(0) as u32, rx, rw));
        true
    }

    pub fn end_drag(&mut self) {
        self.smart_slide = None;
    }

    fn set_slide(&mut self, i: usize, second: bool, frac: u16) {
        let Some(r) = self.smart_edit.rules.get_mut(i) else { return };
        let Some((min, max, step)) = r.field.range() else { return };
        let v = min + (max - min) * frac as f64 / 1000.0;
        let v = ((v / step).round() * step).clamp(min, max);
        let text = rustamp_core::smart::fmt_num(v, step);
        let slot = if second { &mut r.value2 } else { &mut r.value };
        if *slot != text {
            *slot = text;
            self.smart_changed = true;
        }
    }

    // ── Pintado ──────────────────────────────────────────────────────────

    pub fn paint(&mut self, img: &mut RgbaImage, style: &ModalStyle, scale: u32, top: u32) {
        let s = scale.max(1);
        let sp = |v: u32| v * s / 100;
        let (w, h) = (img.width(), img.height());
        self.hits.clear();
        ModalStyle::fill(img, 0, top, w, h.saturating_sub(top), style.panel);
        let p = Painter { style, s, face: style.typography.typeface };

        // Columna izquierda: herramientas + historial.
        let left_w = sp(176);
        ModalStyle::fill(img, 0, top, left_w, h.saturating_sub(top), style.panel_raised);
        let mut y = top + sp(10);
        p.caption(img, sp(12), y, "HERRAMIENTAS", style.muted);
        y += sp(20);
        let row_h = sp(28);
        let mut items: Vec<(Sel, &str)> = ToolKind::ALL.iter().map(|t| (Sel::Tool(*t), t.label())).collect();
        items.push((Sel::Smart, "Playlists inteligentes"));
        items.push((Sel::History, "Historial (deshacer)"));
        for (i, (sel, label)) in items.iter().enumerate() {
            if i == ToolKind::ALL.len() {
                y += sp(10);
                style.paint_divider(img, sp(10), y - sp(6), left_w - sp(20), sp(1).max(1));
            }
            let active = *sel == self.sel;
            if active {
                style.paint_selected_row(img, sp(6), y, left_w - sp(12), row_h - sp(4));
            }
            p.body(img, sp(14), y + sp(5), &p.fit_body(label, left_w - sp(24)), if active { style.accent } else { style.text });
            self.hits.push(((0, y, left_w, row_h), PanelAction::Select(*sel)));
            y += row_h;
        }

        // Área derecha: contenido desplazable + barra inferior fija.
        let x0 = left_w + sp(14);
        let cw = w.saturating_sub(x0 + sp(14));
        let bar_h = sp(44);
        let content_top = top + sp(8);
        let content_bottom = h.saturating_sub(bar_h);
        self.view_h = content_bottom.saturating_sub(content_top);
        let canvas_h = sp(6000).max(self.view_h + 1);
        let mut canvas = RgbaImage::from_pixel(cw, canvas_h, image::Rgba(style.panel));
        let mut hits: Vec<(Rect, PanelAction)> = Vec::new();
        let used = match self.sel {
            Sel::History => self.paint_history(&mut canvas, &p, &mut hits),
            Sel::Smart => self.paint_smart(&mut canvas, &p, &mut hits),
            Sel::Tool(tool) => match self.stage {
                Stage::Choose => self.paint_choose(&mut canvas, &p, tool, &mut hits),
                Stage::Planning => self.paint_working(&mut canvas, &p, "Simulando… (no se modifica nada)"),
                Stage::Preview => self.paint_preview(&mut canvas, &p, &mut hits),
                Stage::Confirm => self.paint_confirm(&mut canvas, &p),
                Stage::Applying => self.paint_working(&mut canvas, &p, "Aplicando cambios… (se puede cancelar entre archivos)"),
                Stage::Done => self.paint_done(&mut canvas, &p),
            },
        };
        let used = if self.sel == Sel::History && self.stage == Stage::Applying {
            self.paint_working(&mut canvas, &p, "Deshaciendo…")
        } else if self.sel == Sel::History && self.stage == Stage::Done {
            self.paint_done(&mut canvas, &p)
        } else {
            used
        };
        self.content_h = used;
        // Al aplicar, seguir el final del registro.
        if self.stage == Stage::Applying {
            self.scroll = used.saturating_sub(self.view_h);
        }
        self.scroll = self.scroll.min(used.saturating_sub(self.view_h));
        let crop = image::imageops::crop_imm(&canvas, 0, self.scroll, cw, self.view_h.min(canvas_h - self.scroll)).to_image();
        image::imageops::overlay(img, &crop, x0 as i64, content_top as i64);
        for ((hx, hy, hw, hh), a) in hits {
            let top_y = hy as i64 - self.scroll as i64;
            let bottom_y = top_y + hh as i64;
            if bottom_y <= 0 || top_y >= self.view_h as i64 {
                continue;
            }
            let ty = top_y.max(0) as u32;
            let th = (bottom_y.min(self.view_h as i64) - top_y.max(0)) as u32;
            self.hits.push(((x0 + hx, content_top + ty, hw, th), a));
        }
        // Barra de desplazamiento fina.
        if used > self.view_h && self.view_h > 0 {
            let track_x = w - sp(8);
            let thumb_h = (self.view_h * self.view_h / used).max(sp(20));
            let thumb_y = content_top + (self.view_h - thumb_h) * self.scroll / used.saturating_sub(self.view_h).max(1);
            ModalStyle::fill(img, track_x, content_top, sp(3).max(2), self.view_h, style.divider);
            ModalStyle::fill(img, track_x, thumb_y, sp(3).max(2), thumb_h, style.muted);
        }

        // Barra inferior.
        style.paint_divider(img, left_w, content_bottom, w - left_w, sp(1).max(1));
        self.paint_bar(img, &p, x0, content_bottom + sp(9), cw);
    }

    fn paint_bar(&mut self, img: &mut RgbaImage, p: &Painter, x0: u32, y: u32, cw: u32) {
        let s = p.s;
        let sp = |v: u32| v * s / 100;
        let bh = sp(26);
        let right = x0 + cw;
        let mut left_x = x0;
        let mut right_x = right;
        let mut add_left = |this: &mut Self, img: &mut RgbaImage, label: &str, a: PanelAction, on: bool| {
            let bw = p.text_w(label) + sp(20);
            p.segment(img, left_x, y, bw, bh, label, on);
            this.hits.push(((left_x, y, bw, bh), a));
            left_x += bw + sp(6);
        };
        let mut add_right = |this: &mut Self, img: &mut RgbaImage, label: &str, a: Option<PanelAction>, primary: bool| {
            let bw = p.text_w(label) + sp(24);
            right_x = right_x.saturating_sub(bw);
            if a.is_some() {
                p.primary(img, right_x, y, bw, bh, label, primary);
            } else {
                p.disabled(img, right_x, y, bw, bh, label);
            }
            if let Some(a) = a {
                this.hits.push(((right_x, y, bw, bh), a));
            }
            right_x = right_x.saturating_sub(sp(6));
        };
        match (self.sel, self.stage) {
            (Sel::History, Stage::Applying) | (Sel::Tool(_), Stage::Planning) | (Sel::Tool(_), Stage::Applying) => {
                add_right(self, img, "Cancelar", Some(PanelAction::Cancel), false);
            }
            (Sel::History, Stage::Done) => {
                add_right(self, img, "Volver al historial", Some(PanelAction::Select(Sel::History)), true);
            }
            (Sel::History, _) => {
                add_left(self, img, "Actualizar", PanelAction::RefreshHistory, false);
            }
            (Sel::Smart, _) => {
                add_left(self, img, "+ Nueva", PanelAction::SmartNew, false);
                let ok = !self.smart_edit.name.trim().is_empty() && self.smart_edit.active_rules().next().is_some();
                let label = if self.smart_editing.is_some() { "Guardar y rehacer la playlist" } else { "Guardar y crear la playlist" };
                add_right(self, img, label, ok.then_some(PanelAction::SmartSave), true);
            }
            (Sel::Tool(_), Stage::Choose) => {
                let ok = plan::folder_problem(&self.root).is_none();
                add_right(self, img, "Simular (no cambia nada)", ok.then_some(PanelAction::Simulate), true);
            }
            (Sel::Tool(_), Stage::Preview) => {
                add_left(self, img, "← Volver", PanelAction::Back, false);
                if self.plan.as_ref().is_some_and(|p| p.changes.is_empty()) {
                    return;
                }
                let n = self.plan.as_ref().map(|p| p.selected()).unwrap_or(0);
                let dedupe = self.plan.as_ref().is_some_and(|p| p.tool == ToolKind::Dedupe);
                add_left(self, img, "Marcar todo", PanelAction::SelectAll(true), false);
                add_left(self, img, "Ninguno", PanelAction::SelectAll(false), false);
                if !dedupe {
                    let wo = self.only_warnings;
                    add_left(self, img, if wo { "Solo avisos: SÍ" } else { "Solo avisos: NO" }, PanelAction::ToggleWarningsOnly, wo);
                    let label = self.sort.label();
                    add_left(self, img, label, PanelAction::CycleSort, false);
                }
                let label = format!("Aplicar {n} cambio(s)…");
                add_right(self, img, &label, (n > 0).then_some(PanelAction::AskApply), true);
            }
            (Sel::Tool(_), Stage::Confirm) => {
                let n = self.plan.as_ref().map(|p| p.selected()).unwrap_or(0);
                add_right(self, img, &format!("Sí, aplicar {n} cambio(s)"), Some(PanelAction::ConfirmApply), true);
                add_right(self, img, "No, volver", Some(PanelAction::Cancel), false);
            }
            (Sel::Tool(_), Stage::Done) => {
                let can_undo = self
                    .summary
                    .as_ref()
                    .is_some_and(|s| s.done > 0 && s.journal_id.is_some() && self.summary_title != "Deshacer");
                add_left(self, img, "Nueva simulación", PanelAction::NewRun, false);
                add_left(self, img, "Ver historial", PanelAction::Select(Sel::History), false);
                add_right(self, img, "Deshacer estos cambios", can_undo.then_some(PanelAction::UndoLast), true);
            }
        }
    }

    fn paint_choose(&self, c: &mut RgbaImage, p: &Painter, tool: ToolKind, hits: &mut Vec<(Rect, PanelAction)>) -> u32 {
        let s = p.s;
        let sp = |v: u32| v * s / 100;
        let w = c.width();
        let st = p.style;
        let line = p.line();
        let mut y = sp(6);
        p.body(c, 0, y, tool.label(), st.accent);
        y += line + sp(2);
        for l in wrap(p.face, tool.summary(), p.body_px(), w - sp(10)) {
            p.body(c, 0, y, &l, st.text);
            y += line;
        }
        y += sp(6);
        for d in tool.details() {
            for (i, l) in wrap(p.face, d, p.cap_px(), w - sp(24)).iter().enumerate() {
                let color = if d.starts_with("NO") { st.danger } else { st.muted };
                p.caption(c, if i == 0 { sp(4) } else { sp(16) }, y, &if i == 0 { format!("• {l}") } else { l.clone() }, color);
                y += line - sp(3);
            }
        }
        y += sp(10);
        st.paint_divider(c, 0, y, w - sp(10), sp(1).max(1));
        y += sp(10);

        // Carpeta: en su propia fila, con el botón debajo (nada se monta).
        p.caption(c, 0, y, "Carpeta donde se trabajará:", st.muted);
        y += line - sp(2);
        let shown = self.root.display().to_string();
        st.paint_input(c, 0, y, w - sp(10), sp(24));
        p.body(c, sp(8), y + sp(4), &fit_left(p.face, &shown, p.body_px(), w - sp(26)), st.text);
        y += sp(30);
        let bw = p.text_w("Elegir otra carpeta…") + sp(20);
        p.button(c, 0, y, bw, sp(24), "Elegir otra carpeta…", false);
        hits.push(((0, y, bw, sp(24)), PanelAction::ChooseFolder));
        y += sp(30);
        if let Some(problem) = plan::folder_problem(&self.root) {
            p.caption(c, 0, y, &format!("⚠ {problem}"), st.danger);
            y += line;
        }
        if let Some(e) = &self.error {
            for l in wrap(p.face, &format!("⚠ {e}"), p.cap_px(), w - sp(10)) {
                p.caption(c, 0, y, &l, st.danger);
                y += line - sp(2);
            }
        }
        y += sp(6);

        // Opciones.
        p.caption(c, 0, y, "Opciones", st.accent);
        y += line;
        if tool != ToolKind::Consolidate {
            y = p.toggle_row(c, y, "Incluir subcarpetas", self.options.recursive, PanelAction::ToggleRecursive, hits);
        }
        match tool {
            ToolKind::Organize => {
                p.caption(c, 0, y + sp(4), "Organizar por:", st.muted);
                let mut x = sp(110);
                for m in OrganizeMode::ALL {
                    let bw = p.text_w(m.label()) + sp(18);
                    p.segment(c, x, y, bw, sp(24), m.label(), self.options.organize == m);
                    hits.push(((x, y, bw, sp(24)), PanelAction::SetOrganize(m)));
                    x += bw + sp(2);
                }
                y += sp(30);
                p.caption(c, 0, y, &format!("Patrón: {}", self.options.organize.pattern()), st.text);
                y += line;
                if self.options.organize == OrganizeMode::ArtistAlbum {
                    p.caption(c, 0, y, "Usa \"Artista del álbum\" si existe; si no, \"Artista\".", st.muted);
                    y += line;
                }
            }
            ToolKind::Consolidate => {
                y = p.toggle_row(c, y, "Borrar las carpetas que queden vacías", self.options.remove_empty_dirs, PanelAction::ToggleRemoveEmpty, hits);
            }
            ToolKind::Rename => {
                p.caption(c, 0, y, "Patrón: Artista - Título.ext  (la extensión no cambia)", st.text);
                y += line;
            }
            ToolKind::Complete => {
                p.caption(c, 0, y, "Necesita internet. Con muchos archivos tarda (1 consulta por segundo).", st.muted);
                y += line;
            }
            ToolKind::Dedupe => {
                y = p.toggle_row(c, y, "Consultar AcoustID (internet, más preciso)", self.options.dedupe_online, PanelAction::ToggleDedupeOnline, hits);
                y = p.toggle_row(c, y, "Apartar archivos ilegibles a danados/", self.options.dedupe_damaged, PanelAction::ToggleDedupeDamaged, hits);
            }
            ToolKind::EditTags => {
                y = self.paint_tag_form(c, p, y, hits);
            }
            ToolKind::Convert => {
                use rustamp_tools::convert::ConvertFormat;
                let cur = self.options.convert_to;
                p.caption(c, 0, y + sp(4), "Convertir a:", st.muted);
                let mut x = sp(110);
                for &f in ConvertFormat::ALL {
                    let bw = p.text_w(f.label()) + sp(26);
                    p.segment(c, x, y, bw, sp(24), f.label(), cur.format() == f);
                    hits.push(((x, y, bw, sp(24)), PanelAction::SetConvert(f.presets()[0])));
                    x += bw + sp(2);
                }
                y += sp(30);
                p.caption(c, 0, y + sp(4), "Calidad:", st.muted);
                let mut x = sp(110);
                for t in cur.format().presets() {
                    let bw = p.text_w(t.preset_label()) + sp(18);
                    p.segment(c, x, y, bw, sp(24), t.preset_label(), cur == *t);
                    hits.push(((x, y, bw, sp(24)), PanelAction::SetConvert(*t)));
                    x += bw + sp(2);
                }
                y += sp(30);
                let note = match cur.format() {
                    ConvertFormat::Flac => "Sin pérdida: suena igual que el original.",
                    ConvertFormat::Wav => "Sin pérdida y sin comprimir: ocupa mucho.",
                    ConvertFormat::Mp3 => "MP3 con LAME (incluido). V0 recomendado: calidad alta y tamaño razonable.",
                    ConvertFormat::Ogg => "Ogg Vorbis (aoTuV, incluido). q6 es transparente para casi todos.",
                    ConvertFormat::Opus => "Opus (incluido): lo mejor por tamaño; 128 kbps ya es muy alto.",
                };
                p.caption(c, 0, y, note, st.muted);
                y += line;
                p.caption(c, 0, y, &format!("Las copias quedan en: {}", self.root.join(plan::CONVERT_DIR).display()), st.text);
                y += line;
                p.caption(c, 0, y, "Convertir tarda (hay que decodificar todo el audio); se puede cancelar entre archivos.", st.muted);
                y += line;
            }
        }
        y += sp(8);
        p.caption(c, 0, y, "Pulsa \"Simular\": verás la lista exacta de cambios antes de que se toque nada.", st.muted);
        y + line + sp(10)
    }

    /// Formulario del editor de etiquetas: filtro, campos, carátula.
    fn paint_smart(&self, c: &mut RgbaImage, p: &Painter, hits: &mut Vec<(Rect, PanelAction)>) -> u32 {
        use rustamp_core::smart::Op;
        let sp = |v: u32| p.sp(v);
        let w = c.width();
        let st = p.style;
        let line = p.line();
        let ih = sp(22);
        let mut y = sp(4);
        p.body(c, 0, y, "Playlists inteligentes", st.text);
        y += line;
        for t in wrap(
            p.face,
            "Elige reglas y se crea una playlist con las pistas que las cumplen. Se guarda y se rehace sola cuando cambian la biblioteca, el análisis o lo que escuchas. No se toca ningún archivo.",
            p.cap_px(),
            w,
        ) {
            p.caption(c, 0, y, &t, st.muted);
            y += p.line() - sp(4);
        }
        y += sp(4);
        for t in wrap(
            p.face,
            "Cómo funciona: 1) elige el campo, 2) la condición, 3) el valor (escribe el número o arrastra la barra). Abajo ves en vivo qué pistas entran. 4) Guardar crea la playlist y se actualiza sola.",
            p.cap_px(),
            w,
        ) {
            p.caption(c, 0, y, &t, st.text);
            y += p.line() - sp(4);
        }
        y += sp(8);

        // Guardadas.
        if !self.smart_saved.is_empty() {
            p.caption(c, 0, y, "GUARDADAS", st.muted);
            y += p.line();
            for (i, sp_) in self.smart_saved.iter().enumerate() {
                let active = self.smart_editing == Some(i);
                if active {
                    st.paint_selected_row(c, 0, y - sp(2), w, ih + sp(4));
                }
                let edit_w = p.text_w("Editar") + sp(18);
                let del_w = p.text_w("Borrar regla") + sp(18);
                let text_w = w.saturating_sub(edit_w + del_w + sp(20));
                p.caption(c, sp(6), y + sp(4), &fit(p.face, &format!("{} — {}", sp_.name, sp_.summary()), p.cap_px(), text_w), if active { st.accent } else { st.text });
                let bx = w - edit_w - del_w - sp(4);
                p.segment(c, bx, y, edit_w, ih, "Editar", active);
                hits.push(((bx, y, edit_w, ih), PanelAction::SmartEdit(i)));
                p.button(c, bx + edit_w + sp(4), y, del_w, ih, "Borrar regla", false);
                hits.push(((bx + edit_w + sp(4), y, del_w, ih), PanelAction::SmartDelete(i)));
                y += ih + sp(6);
            }
            y += sp(6);
            style_divider(c, st, y, w, p);
            y += sp(10);
        }

        let input = |c: &mut RgbaImage, x: u32, y: u32, w: u32, text: &str, placeholder: &str, focused: bool| {
            st.paint_input(c, x, y, w, ih);
            if focused {
                let b = sp(1).max(1);
                ModalStyle::fill(c, x, y + ih - b * 2, w, b * 2, st.accent);
            }
            let shown = if focused { format!("{text}|") } else { text.to_string() };
            if shown.is_empty() {
                p.caption(c, x + sp(6), y + sp(4), placeholder, st.muted);
            } else {
                p.caption(c, x + sp(6), y + sp(4), &fit_left(p.face, &shown, p.cap_px(), w.saturating_sub(sp(12))), st.text);
            }
        };
        let edit = &self.smart_edit;
        p.caption(c, 0, y, if self.smart_editing.is_some() { "EDITANDO" } else { "NUEVA" }, st.accent);
        y += p.line();
        let label_w = sp(110);
        p.caption(c, 0, y + sp(4), "Nombre:", st.text);
        let nw = w.saturating_sub(label_w);
        input(c, label_w, y, nw, &edit.name, "Smart · …", self.focus == Some(Focus::SmartName));
        hits.push(((label_w, y, nw, ih), PanelAction::Focus(Focus::SmartName)));
        y += ih + sp(8);
        p.caption(c, 0, y + sp(4), "Coincidir:", st.text);
        let mut x = label_w;
        for (label, all) in [("Todas las reglas (Y)", true), ("Alguna regla (O)", false)] {
            let bw = p.text_w(label) + sp(20);
            p.segment(c, x, y, bw, ih, label, edit.match_all == all);
            hits.push(((x, y, bw, ih), PanelAction::SmartMatchAll(all)));
            x += bw + sp(2);
        }
        y += ih + sp(10);

        // Reglas: [campo ▾] [condición ▾] [valor: casilla + barra, lista o texto] [✕]
        let field_w = sp(160);
        let op_w = sp(210);
        let del_w = sp(26);
        let chips = |c: &mut RgbaImage,
                     hits: &mut Vec<(Rect, PanelAction)>,
                     y: u32,
                     x0: u32,
                     items: Vec<(String, bool, PanelAction)>|
         -> u32 {
            // Opciones en fila; si no caben, siguen abajo.
            let ch = sp(22);
            let mut x = x0;
            let mut y = y;
            for (label, on, action) in items {
                let bw = p.text_w(&label) + sp(16);
                if x + bw > w && x > x0 {
                    x = x0;
                    y += ch + sp(4);
                }
                p.segment(c, x, y, bw, ch, &label, on);
                hits.push(((x, y, bw, ch), action));
                x += bw + sp(4);
            }
            y + ch + sp(8)
        };
        for (i, r) in edit.rules.iter().enumerate() {
            let mut x = 0;
            let menu = self.smart_menu.filter(|(mi, _)| *mi == i).map(|(_, m)| m);
            p.segment(c, x, y, field_w, ih, &format!("{} ▾", r.field.label()), menu == Some(SmartMenu::Field));
            hits.push(((x, y, field_w, ih), PanelAction::SmartMenu(i, SmartMenu::Field)));
            x += field_w + sp(4);
            p.segment(c, x, y, op_w, ih, &format!("{} ▾", r.op.label()), menu == Some(SmartMenu::Op));
            hits.push(((x, y, op_w, ih), PanelAction::SmartMenu(i, SmartMenu::Op)));
            let dx = w - del_w;
            p.button(c, dx, y, del_w, ih, "✕", false);
            hits.push(((dx, y, del_w, ih), PanelAction::SmartRemove(i)));
            // El valor va en su propia línea, con todo el ancho para la barra.
            y += ih + sp(6);
            // Lista de opciones abierta bajo la regla.
            match menu {
                Some(SmartMenu::Field) => {
                    let items = rustamp_core::smart::Field::ALL
                        .iter()
                        .map(|f| (f.label().to_string(), *f == r.field, PanelAction::SmartSetField(i, *f)))
                        .collect();
                    y = chips(c, hits, y, sp(10), items);
                }
                Some(SmartMenu::Op) => {
                    let items = r
                        .field
                        .ops()
                        .iter()
                        .map(|o| (o.label().to_string(), *o == r.op, PanelAction::SmartSetOp(i, *o)))
                        .collect();
                    y = chips(c, hits, y, field_w + sp(4), items);
                }
                _ => {}
            }
            x = sp(16);
            let avail = w.saturating_sub(x + sp(6));
            let focus_a = self.focus == Some(Focus::SmartValue(i, false));
            let focus_b = self.focus == Some(Focus::SmartValue(i, true));
            if r.op.values() == 0 {
                p.caption(c, x + sp(4), y + sp(4), "(no necesita valor)", st.muted);
            } else if r.field == rustamp_core::smart::Field::Key {
                let kw = sp(90);
                let label = if r.value.trim().is_empty() { "Elegir ▾".to_string() } else { format!("{} ▾", r.value.trim()) };
                p.segment(c, x, y, kw, ih, &label, menu == Some(SmartMenu::Key));
                hits.push(((x, y, kw, ih), PanelAction::SmartMenu(i, SmartMenu::Key)));
                if r.op == Op::MixesWith {
                    p.caption(c, x + kw + sp(8), y + sp(4), "y las que mezclan con ella (rueda Camelot)", st.muted);
                }
            } else if let Some((min, max, step)) = r.field.range() {
                // Casilla (se puede escribir) + barra (clic o arrastrar).
                let box_w = sp(62);
                let slider = |c: &mut RgbaImage, hits: &mut Vec<(Rect, PanelAction)>, x: u32, sw: u32, val: &str, second: bool| {
                    let v = val.trim().replace(',', ".").parse::<f64>().ok();
                    let pad = (sw / 30).max(4);
                    let inner = sw.saturating_sub(pad * 2).max(1);
                    let ty = y + ih / 2 - sp(2);
                    ModalStyle::fill(c, x + pad, ty, inner, sp(4).max(2), st.divider);
                    if let Some(v) = v {
                        let f = ((v.clamp(min, max) - min) / (max - min)).clamp(0.0, 1.0);
                        let fx = (inner as f64 * f) as u32;
                        ModalStyle::fill(c, x + pad, ty, fx, sp(4).max(2), st.accent);
                        let kw = sp(8).max(4);
                        ModalStyle::fill(c, (x + pad + fx).saturating_sub(kw / 2), y + sp(4), kw, ih - sp(8), st.accent);
                    }
                    hits.push(((x, y, sw, ih), PanelAction::SmartSlide(i, second, 0)));
                };
                let _ = step;
                if r.op.values() == 1 {
                    input(c, x, y, box_w, &r.value, r.field.hint(), focus_a);
                    hits.push(((x, y, box_w, ih), PanelAction::Focus(Focus::SmartValue(i, false))));
                    slider(c, hits, x + box_w + sp(6), avail.saturating_sub(box_w + sp(6)), &r.value, false);
                } else {
                    let and_w = p.text_w("y") + sp(12);
                    let half = avail.saturating_sub(and_w) / 2;
                    let sw = half.saturating_sub(box_w + sp(6));
                    input(c, x, y, box_w, &r.value, r.field.hint(), focus_a);
                    hits.push(((x, y, box_w, ih), PanelAction::Focus(Focus::SmartValue(i, false))));
                    slider(c, hits, x + box_w + sp(6), sw, &r.value, false);
                    p.caption(c, x + half + sp(4), y + sp(4), "y", st.muted);
                    let x2 = x + half + and_w;
                    input(c, x2, y, box_w, &r.value2, "", focus_b);
                    hits.push(((x2, y, box_w, ih), PanelAction::Focus(Focus::SmartValue(i, true))));
                    slider(c, hits, x2 + box_w + sp(6), sw, &r.value2, true);
                }
            } else {
                input(c, x, y, avail, &r.value, r.field.hint(), focus_a);
                hits.push(((x, y, avail, ih), PanelAction::Focus(Focus::SmartValue(i, false))));
            }
            y += ih + sp(10);
            match menu {
                Some(SmartMenu::Key) => {
                    let cur = r.value.trim().to_uppercase();
                    for half in rustamp_core::smart::CAMELOT_KEYS.chunks(12) {
                        let items = half
                            .iter()
                            .map(|k| (k.to_string(), cur == *k, PanelAction::SmartSetValue(i, false, k.to_string())))
                            .collect();
                        y = chips(c, hits, y, sp(16), items) - sp(4);
                    }
                    p.caption(c, sp(16), y, "A = menor, B = mayor (rueda Camelot, la de Track Info).", st.muted);
                    y += p.line();
                }
                _ => {}
            }
            // Sugerencias de la biblioteca mientras se escribe género o artista.
            if focus_a && matches!(r.field, rustamp_core::smart::Field::Genre | rustamp_core::smart::Field::Artist) {
                let pool = if r.field == rustamp_core::smart::Field::Genre { &self.smart_genres } else { &self.smart_artists };
                let typed = r.value.trim().to_lowercase();
                let items: Vec<(String, bool, PanelAction)> = pool
                    .iter()
                    .filter(|v| typed.is_empty() || v.to_lowercase().contains(&typed))
                    .take(12)
                    .map(|v| (v.clone(), false, PanelAction::SmartSetValue(i, false, v.clone())))
                    .collect();
                if items.is_empty() {
                    p.caption(c, sp(16), y, "Ninguno en tu biblioteca contiene eso.", st.muted);
                    y += p.line();
                } else {
                    p.caption(c, sp(16), y, "En tu biblioteca:", st.muted);
                    y += p.line();
                    y = chips(c, hits, y, sp(16), items);
                }
            }
        }
        let add_w = p.text_w("+ Añadir regla") + sp(20);
        p.button(c, 0, y, add_w, ih, "+ Añadir regla", false);
        hits.push(((0, y, add_w, ih), PanelAction::SmartAdd));
        y += ih + sp(14);

        // Vista previa en vivo: cuántas entran y cuáles.
        style_divider(c, st, y, w, p);
        y += sp(10);
        let pv = &self.smart_preview;
        if pv.loading {
            p.body(c, 0, y, "Leyendo tu biblioteca…", st.accent);
            y += line;
        } else {
            p.body(c, 0, y, &format!("Coinciden {} de {} pistas", pv.matches, pv.total), st.accent);
            y += line;
            for (n, r) in edit.rules.iter().enumerate() {
                if r.incomplete() {
                    p.caption(c, 0, y, &format!("La regla {} ({}) no tiene valor todavía: por ahora no filtra nada.", n + 1, r.field.label()), st.muted);
                    y += p.line() - sp(2);
                }
            }
            if let Some((done, total)) = pv.analyzing {
                p.caption(c, 0, y + sp(4), &format!("Analizando… {done} de {total} (la lista se actualiza al terminar)"), st.text);
                y += ih + sp(4);
            } else if pv.no_data > 0 {
                let label = format!("Analizar ahora ({})", pv.no_data);
                let bw = p.text_w(&label) + sp(20);
                let tw = w.saturating_sub(bw + sp(10));
                p.caption(c, 0, y + sp(4), &fit(p.face, &format!("{} pista(s) sin analizar no se pueden comprobar (falta BPM, tono o volumen).", pv.no_data), p.cap_px(), tw), st.muted);
                p.button(c, w - bw, y, bw, ih, &label, false);
                hits.push(((w - bw, y, bw, ih), PanelAction::SmartAnalyze));
                y += ih + sp(6);
            }
            if pv.no_tag > 0 {
                p.caption(c, 0, y, &format!("{} pista(s) no tienen ese dato en sus etiquetas (p. ej. sin año o sin género) y quedan fuera.", pv.no_tag), st.muted);
                y += p.line();
            }
            if !pv.rows.is_empty() {
                y += sp(4);
                // Columnas: título | BPM | Tono | Año | Duración.
                let cols = [("BPM", sp(48)), ("Tono", sp(48)), ("Año", sp(48)), ("Dur.", sp(52))];
                let cols_w: u32 = cols.iter().map(|(_, cw)| *cw).sum();
                let title_w = w.saturating_sub(cols_w + sp(16));
                let mut cx = title_w + sp(8);
                p.caption(c, sp(6), y, "Pista (clic: escuchar)", st.muted);
                for (h, cw) in cols {
                    p.caption(c, cx, y, h, st.muted);
                    cx += cw;
                }
                y += p.line();
                let row_h = p.line() + sp(2);
                for (n, row) in pv.rows.iter().enumerate() {
                    if n % 2 == 1 {
                        ModalStyle::fill(c, 0, y - sp(2), w, row_h, st.panel_raised);
                    }
                    p.caption(c, sp(6), y, &fit(p.face, &row.title, p.cap_px(), title_w), st.text);
                    let vals = [
                        row.bpm.map(|b| format!("{b:.0}")),
                        row.key.clone(),
                        row.year.map(|y| y.to_string()),
                        row.duration_s.map(|d| format!("{}:{:02}", d as u64 / 60, d as u64 % 60)),
                    ];
                    let mut cx = title_w + sp(8);
                    for ((_, cw), v) in cols.iter().zip(vals) {
                        p.caption(c, cx, y, v.as_deref().unwrap_or("—"), if v.is_some() { st.text } else { st.muted });
                        cx += cw;
                    }
                    if let Some(path) = &row.path {
                        hits.push(((0, y - sp(2), w, row_h), PanelAction::Play(path.clone())));
                    }
                    y += row_h;
                }
                if pv.matches > pv.rows.len() {
                    p.caption(c, sp(6), y, &format!("… y {} más (todas entran en la playlist al guardar)", pv.matches - pv.rows.len()), st.muted);
                    y += p.line();
                }
            } else if pv.matches == 0 && pv.total > 0 {
                p.caption(c, 0, y, "Ninguna pista cumple las reglas. Prueba con un rango más amplio.", st.muted);
                y += p.line();
            }
        }
        if let Some(n) = &self.smart_notice {
            y += sp(6);
            for t in wrap(p.face, n, p.cap_px(), w) {
                p.caption(c, 0, y, &t, st.accent);
                y += p.line() - sp(4);
            }
        }
        y + sp(10)
    }

    fn paint_tag_form(&self, c: &mut RgbaImage, p: &Painter, mut y: u32, hits: &mut Vec<(Rect, PanelAction)>) -> u32 {
        let sp = |v: u32| p.sp(v);
        let w = c.width();
        let st = p.style;
        let spec = &self.options.tag_edit;
        let label_w = sp(150);
        let clear_w = p.text_w("Vaciar") + sp(20);
        let input_w = w.saturating_sub(label_w + clear_w + sp(20));
        let ih = sp(22);
        let input = |c: &mut RgbaImage, x: u32, y: u32, w: u32, text: &str, placeholder: &str, focused: bool| {
            st.paint_input(c, x, y, w, ih);
            if focused {
                let b = sp(1).max(1);
                ModalStyle::fill(c, x, y + ih - b * 2, w, b * 2, st.accent);
            }
            let shown = if focused { format!("{text}|") } else { text.to_string() };
            if shown.is_empty() {
                p.caption(c, x + sp(8), y + sp(4), placeholder, st.muted);
            } else {
                p.caption(c, x + sp(8), y + sp(4), &fit_left(p.face, &shown, p.cap_px(), w.saturating_sub(sp(16))), st.text);
            }
        };
        p.caption(c, 0, y + sp(4), "Solo archivos que contengan:", st.muted);
        let fw = w.saturating_sub(label_w + sp(10));
        input(c, label_w, y, fw, &spec.filter, "(todos los de la carpeta)", self.focus == Some(Focus::Filter));
        hits.push(((label_w, y, fw, ih), PanelAction::Focus(Focus::Filter)));
        y += ih + sp(10);
        p.caption(c, 0, y, "Valores nuevos (vacío = no se toca):", st.accent);
        y += p.line();
        for f in EDITABLE_FIELDS {
            p.caption(c, 0, y + sp(4), f.label(), st.text);
            let clearing = spec.clears(f);
            let placeholder = if clearing { "se vaciará en todos" } else { "" };
            input(c, label_w, y, input_w, spec.value(f), placeholder, self.focus == Some(Focus::Field(f)));
            hits.push(((label_w, y, input_w, ih), PanelAction::Focus(Focus::Field(f))));
            let bx = label_w + input_w + sp(8);
            p.segment(c, bx, y, clear_w, ih, "Vaciar", clearing);
            hits.push(((bx, y, clear_w, ih), PanelAction::ToggleClear(f)));
            if let Some(v) = spec.target(f).flatten() {
                if let Err(e) = f.validate(&v) {
                    y += ih + sp(2);
                    p.caption(c, label_w, y, &format!("⚠ {e}"), st.danger);
                }
            }
            y += ih + sp(5);
        }
        y += sp(6);
        p.caption(c, 0, y + sp(4), "Carátula:", st.text);
        let mut x = label_w;
        let opts: [(&str, PanelAction, bool); 3] = [
            ("No cambiar", PanelAction::CoverKeep, spec.cover == CoverChoice::Keep),
            ("Quitar", PanelAction::CoverRemove, spec.cover == CoverChoice::Remove),
            ("Elegir imagen…", PanelAction::PickCover, matches!(spec.cover, CoverChoice::File(_))),
        ];
        for (label, a, on) in opts {
            let bw = p.text_w(label) + sp(18);
            p.segment(c, x, y, bw, ih, label, on);
            hits.push(((x, y, bw, ih), a));
            x += bw + sp(2);
        }
        y += ih + sp(4);
        if let CoverChoice::File(path) = &spec.cover {
            let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            p.caption(c, label_w, y, &fit(p.face, &format!("Imagen: {name}"), p.cap_px(), w - label_w - sp(10)), st.muted);
            y += p.line();
        }
        p.caption(c, 0, y, "Clic en una casilla para escribir · Tab pasa a la siguiente · Esc termina.", st.muted);
        y + p.line()
    }

    fn paint_working(&self, c: &mut RgbaImage, p: &Painter, title: &str) -> u32 {
        let s = p.s;
        let sp = |v: u32| v * s / 100;
        let w = c.width();
        let st = p.style;
        let line = p.line();
        let mut y = sp(6);
        p.body(c, 0, y, title, st.accent);
        y += line + sp(4);
        let (done, total, stage) = self.progress.snapshot();
        let bar_w = w - sp(10);
        st.paint_input(c, 0, y, bar_w, sp(14));
        if total > 0 {
            let fill = ((bar_w as u64 - 4) * done.min(total) as u64 / total as u64) as u32;
            ModalStyle::fill(c, 2, y + 2, fill, sp(14).saturating_sub(4), st.accent);
        }
        y += sp(20);
        let txt = if total > 0 { format!("{stage}: {done} de {total}") } else { stage };
        p.caption(c, 0, y, &txt, st.text);
        y += line + sp(6);
        if self.progress.is_cancelled() {
            p.caption(c, 0, y, "Cancelando… termina el archivo en curso.", st.danger);
            y += line;
        }
        for l in &self.log {
            p.caption(c, 0, y, &fit(p.face, l, p.cap_px(), w - sp(10)), if l.contains('✗') { st.danger } else { st.muted });
            y += line - sp(3);
        }
        y + sp(10)
    }

    fn paint_preview(&self, c: &mut RgbaImage, p: &Painter, hits: &mut Vec<(Rect, PanelAction)>) -> u32 {
        let s = p.s;
        let sp = |v: u32| v * s / 100;
        let w = c.width();
        let st = p.style;
        let line = p.line();
        let Some(plan) = &self.plan else { return 0 };
        let mut y = sp(4);
        p.body(c, 0, y, &format!("Vista previa — {}", plan.tool.label()), st.accent);
        y += line;
        let totals = plan::totals(plan);
        let tot = if totals.is_empty() {
            "ninguno marcado".to_string()
        } else {
            totals.iter().map(|(k, n)| format!("{k}: {n}")).collect::<Vec<_>>().join(" · ")
        };
        p.caption(
            c,
            0,
            y,
            &format!(
                "{} revisados · {} cambio(s) propuestos ({} marcados: {tot}) · {} aviso(s) · {} omitido(s)",
                plan.scanned,
                plan.changes.len(),
                plan.selected(),
                plan.warnings(),
                plan.skipped.len()
            ),
            st.text,
        );
        y += line;
        p.caption(c, 0, y, "Nada se ha modificado todavía. Desmarca lo que no quieras.", st.muted);
        y += line + sp(4);
        if plan.changes.is_empty() && plan.tool != ToolKind::Dedupe {
            p.body(c, 0, y, "No hay nada que cambiar: todo está ya como lo dejaría esta herramienta.", st.text);
            y += line;
        } else if plan.tool == ToolKind::Dedupe {
            y = self.paint_dedupe(c, p, plan, y, hits);
        } else {
            let col_verb = sp(22);
            let col_before = col_verb + sp(80);
            let avail = w.saturating_sub(col_before + sp(10));
            let before_w = avail * 45 / 100;
            let arrow_x = col_before + before_w + sp(4);
            let after_x = arrow_x + sp(16);
            let after_w = w.saturating_sub(after_x + sp(10));
            p.caption(c, col_verb, y, "Acción", st.muted);
            p.caption(c, col_before, y, "Antes", st.muted);
            if plan.tool != ToolKind::EditTags {
                p.caption(c, after_x, y, "Después", st.muted);
            }
            y += line;
            for (i, ch) in plan.changes.iter().enumerate() {
                if self.only_warnings && ch.warning.is_none() {
                    continue;
                }
                p.checkbox(c, 0, y + sp(2), ch.selected);
                hits.push(((0, y, w, line), PanelAction::ToggleRow(i)));
                let color = if ch.selected { st.text } else { st.muted };
                p.caption(c, col_verb, y + sp(1), ch.action.verb(), color);
                p.caption(c, col_before, y + sp(1), &fit_left(p.face, &ch.before, p.cap_px(), before_w), color);
                let after_color = if ch.selected { st.accent } else { st.muted };
                if plan.tool == ToolKind::EditTags {
                    // Un campo por línea: "Álbum: viejo → nuevo".
                    y += line;
                    for part in ch.after.split(" · ") {
                        p.caption(c, col_before + sp(12), y - sp(2), &fit(p.face, part, p.cap_px(), w - col_before - sp(22)), after_color);
                        y += line - sp(4);
                    }
                    y += sp(2);
                } else {
                    p.caption(c, arrow_x, y + sp(1), "→", st.muted);
                    p.caption(c, after_x, y + sp(1), &fit(p.face, &ch.after, p.cap_px(), after_w), after_color);
                    y += line;
                }
                if let Some(wn) = &ch.warning {
                    p.caption(c, col_before, y - sp(3), &fit(p.face, &format!("⚠ {wn}"), p.cap_px(), w - col_before - sp(10)), st.danger);
                    y += line - sp(2);
                }
            }
        }
        if !plan.skipped.is_empty() {
            y += sp(8);
            let label = if self.show_skipped { "▼ Omitidos (no se tocarán)" } else { "► Omitidos (no se tocarán) — ver" };
            p.caption(c, 0, y, &format!("{label}: {}", plan.skipped.len()), st.accent);
            hits.push(((0, y, w, line), PanelAction::ToggleSkipped));
            y += line;
            if self.show_skipped {
                for (f, why) in &plan.skipped {
                    p.caption(c, sp(10), y, &fit(p.face, &format!("{f} — {why}"), p.cap_px(), w - sp(20)), st.muted);
                    y += line - sp(3);
                }
            }
        }
        y + sp(10)
    }

    fn paint_dedupe(&self, c: &mut RgbaImage, p: &Painter, plan: &Plan, mut y: u32, hits: &mut Vec<(Rect, PanelAction)>) -> u32 {
        let s = p.s;
        let sp = |v: u32| v * s / 100;
        let w = c.width();
        let st = p.style;
        let line = p.line();
        // Dañados (sin grupo).
        for (i, ch) in plan.changes.iter().enumerate().filter(|(_, c)| c.group.is_none()) {
            p.checkbox(c, 0, y + sp(2), ch.selected);
            hits.push(((0, y, w, line), PanelAction::ToggleRow(i)));
            p.caption(c, sp(22), y + sp(1), &fit(p.face, &format!("Apartar (ilegible): {} → {}", ch.before, ch.after), p.cap_px(), w - sp(32)), st.text);
            y += line;
        }
        if plan.groups.is_empty() {
            p.body(c, 0, y, "No se encontraron duplicados.", st.text);
            return y + line;
        }
        p.caption(c, 0, y, "Elige en cada grupo cuál conservar (●). Las demás copias se apartan a duplicados/ si están marcadas.", st.muted);
        y += line + sp(4);
        for (gi, g) in plan.groups.iter().enumerate() {
            st.paint_divider(c, 0, y, w - sp(10), sp(1).max(1));
            y += sp(5);
            p.caption(c, 0, y, &format!("Grupo {} · {} copias", gi + 1, g.members.len()), st.accent);
            y += line;
            for (mi, m) in g.members.iter().enumerate() {
                let keep = mi == g.keep;
                // Radio "conservar".
                p.radio(c, 0, y + sp(2), keep);
                hits.push(((0, y, sp(20), line), PanelAction::SetKeeper(gi, mi)));
                // Reproducir.
                let pb = sp(22);
                p.button(c, sp(22), y, pb, line - sp(2), "▶", false);
                hits.push(((sp(22), y, pb, line - sp(2)), PanelAction::Play(m.path.clone())));
                let info = format!(
                    "{}{} · {:.1} MB · {}:{:02}{}",
                    m.format,
                    m.bitrate_kbps.map(|b| format!(" {b} kbps")).unwrap_or_default(),
                    m.size as f64 / 1_048_576.0,
                    (m.duration_secs as u64) / 60,
                    (m.duration_secs as u64) % 60,
                    m.lufs.map(|l| format!(" · {l:.1} LUFS")).unwrap_or_default()
                );
                let info_w = p.cap_w(&info) + sp(8);
                let name_x = sp(50);
                let name_w = w.saturating_sub(name_x + info_w + sp(110));
                let rel = m.path.strip_prefix(&plan.root).unwrap_or(&m.path).display().to_string();
                p.caption(c, name_x, y + sp(1), &fit_left(p.face, &rel, p.cap_px(), name_w), if keep { st.text } else { st.muted });
                p.caption(c, name_x + name_w + sp(6), y + sp(1), &info, st.muted);
                let status_x = w.saturating_sub(sp(104));
                if keep {
                    p.caption(c, status_x, y + sp(1), "se conserva", st.accent);
                } else if let Some(ci) = plan.changes.iter().position(|ch| ch.group == Some(gi) && ch.action.path() == m.path.as_path()) {
                    let ch = &plan.changes[ci];
                    p.checkbox(c, status_x, y + sp(2), ch.selected);
                    p.caption(c, status_x + sp(18), y + sp(1), if ch.selected { "apartar" } else { "dejar" }, if ch.selected { st.danger } else { st.muted });
                    hits.push(((status_x, y, sp(100), line), PanelAction::ToggleRow(ci)));
                    if let Some(wn) = &ch.warning {
                        y += line - sp(3);
                        p.caption(c, name_x, y, &format!("⚠ {wn}"), st.danger);
                    }
                }
                y += line;
            }
            y += sp(4);
        }
        y
    }

    fn paint_confirm(&self, c: &mut RgbaImage, p: &Painter) -> u32 {
        let s = p.s;
        let sp = |v: u32| v * s / 100;
        let w = c.width();
        let st = p.style;
        let line = p.line();
        let Some(plan) = &self.plan else { return 0 };
        let mut y = sp(10);
        st.paint_panel(c, 0, y, w - sp(10), sp(200), None);
        y += sp(12);
        p.body(c, sp(14), y, "¿Aplicar estos cambios?", st.accent);
        y += line + sp(4);
        for (k, n) in plan::totals(plan) {
            p.body(c, sp(24), y, &format!("{k}: {n} archivo(s)"), st.text);
            y += line;
        }
        let unchecked = plan.changes.len() - plan.selected();
        if unchecked > 0 {
            p.caption(c, sp(24), y, &format!("{unchecked} desmarcado(s): no se tocan."), st.muted);
            y += line;
        }
        y += sp(4);
        p.caption(c, sp(14), y, &format!("Carpeta: {}", fit_left(p.face, &plan.root.display().to_string(), p.cap_px(), w - sp(90))), st.muted);
        y += line;
        p.caption(c, sp(14), y, "Cada cambio se guarda en el Historial y se puede deshacer.", st.text);
        y += line;
        p.caption(c, sp(14), y, "Nunca se sobrescribe ni se borra un archivo de audio.", st.text);
        y + line + sp(30)
    }

    fn paint_done(&self, c: &mut RgbaImage, p: &Painter) -> u32 {
        let s = p.s;
        let sp = |v: u32| v * s / 100;
        let w = c.width();
        let st = p.style;
        let line = p.line();
        let mut y = sp(6);
        let title = if self.summary_title.is_empty() { "Resultado" } else { self.summary_title.as_str() };
        p.body(c, 0, y, title, st.accent);
        y += line + sp(2);
        if let Some(e) = &self.error {
            for l in wrap(p.face, &format!("✗ {e}"), p.cap_px(), w - sp(10)) {
                p.caption(c, 0, y, &l, st.danger);
                y += line - sp(2);
            }
        }
        if let Some(sm) = &self.summary {
            let undo = self.summary_title == "Deshacer";
            let text = if undo {
                format!("Restaurados: {} · No se pudieron restaurar: {}", sm.done, sm.errors)
            } else {
                format!(
                    "Hechos: {} · Sin marcar (no tocados): {} · Errores: {}{}",
                    sm.done,
                    sm.skipped,
                    sm.errors,
                    if sm.cancelled { " · cancelado a mitad" } else { "" }
                )
            };
            p.body(c, 0, y, &text, st.text);
            y += line;
            if !undo && sm.done > 0 {
                p.caption(c, 0, y, "Si algo no te gusta, pulsa \"Deshacer estos cambios\" (o desde el Historial más tarde).", st.muted);
                y += line;
            }
            if !sm.problems.is_empty() {
                y += sp(4);
                p.caption(c, 0, y, "Problemas:", st.danger);
                y += line;
                for l in &sm.problems {
                    p.caption(c, sp(8), y, &fit(p.face, l, p.cap_px(), w - sp(18)), st.danger);
                    y += line - sp(3);
                }
            }
        }
        y += sp(8);
        p.caption(c, 0, y, "Registro paso a paso:", st.muted);
        y += line;
        for l in &self.log {
            p.caption(c, 0, y, &fit(p.face, l, p.cap_px(), w - sp(10)), if l.contains('✗') { st.danger } else { st.muted });
            y += line - sp(3);
        }
        y + sp(10)
    }

    fn paint_history(&self, c: &mut RgbaImage, p: &Painter, hits: &mut Vec<(Rect, PanelAction)>) -> u32 {
        let s = p.s;
        let sp = |v: u32| v * s / 100;
        let w = c.width();
        let st = p.style;
        let line = p.line();
        let mut y = sp(6);
        p.body(c, 0, y, "Historial de cambios", st.accent);
        y += line;
        p.caption(c, 0, y, "Cada ejecución de una herramienta queda aquí. \"Deshacer\" devuelve los archivos a como estaban.", st.muted);
        y += line;
        p.caption(c, 0, y, "Si un archivo cambió después, no se toca y se avisa.", st.muted);
        y += line + sp(6);
        if self.history.is_empty() {
            p.body(c, 0, y, "Todavía no hay cambios registrados.", st.text);
            return y + line;
        }
        for j in &self.history {
            let bw = p.text_w("Deshacer") + sp(20);
            let bx = w.saturating_sub(bw + sp(10));
            p.caption(c, 0, y + sp(4), &fit(p.face, &j.title(), p.cap_px(), bx - sp(8)), if j.undone { st.muted } else { st.text });
            if j.undone || j.entries.is_empty() {
                p.disabled(c, bx, y, bw, sp(22), "Deshacer");
            } else {
                p.button(c, bx, y, bw, sp(22), "Deshacer", false);
                hits.push(((bx, y, bw, sp(22)), PanelAction::Undo(j.id.clone())));
            }
            y += sp(24);
            p.caption(c, sp(10), y, &fit_left(p.face, &j.root.display().to_string(), p.cap_px(), w - sp(20)), st.muted);
            y += line;
        }
        y + sp(10)
    }
}

/// Atajos de pintado con el estilo del tema.
/// Posición 0..=1000 de `x` dentro de una barra (con un margen para el botón).
fn slide_frac(x: u32, rx: u32, rw: u32) -> u16 {
    let pad = (rw / 30).max(4);
    let inner = rw.saturating_sub(pad * 2).max(1);
    let rel = x.saturating_sub(rx + pad).min(inner);
    (rel as u64 * 1000 / inner as u64) as u16
}

struct Painter<'a> {
    style: &'a ModalStyle,
    s: u32,
    face: ui_font::UiTypeface,
}

impl Painter<'_> {
    fn sp(&self, v: u32) -> u32 {
        v * self.s / 100
    }
    fn body_px(&self) -> f32 {
        ui_font::ui_px_sized(self.face, self.s, TextSize::Body)
    }
    fn cap_px(&self) -> f32 {
        ui_font::ui_px_sized(self.face, self.s, TextSize::Caption)
    }
    fn line(&self) -> u32 {
        self.sp(19).max(self.body_px() as u32 + self.sp(4))
    }
    fn text_w(&self, t: &str) -> u32 {
        ui_font::measure_text(self.face, t, self.cap_px()) as u32
    }
    fn cap_w(&self, t: &str) -> u32 {
        self.text_w(t)
    }
    fn fit_body(&self, t: &str, w: u32) -> String {
        fit(self.face, t, self.body_px(), w)
    }
    fn body(&self, img: &mut RgbaImage, x: u32, y: u32, t: &str, c: [u8; 4]) {
        self.style.draw_body(img, x, y, t, c, self.s);
    }
    fn caption(&self, img: &mut RgbaImage, x: u32, y: u32, t: &str, c: [u8; 4]) {
        self.style.draw_caption(img, x, y, t, c, self.s);
    }
    fn centered(&self, img: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, t: &str, c: [u8; 4]) {
        let tw = self.text_w(t);
        let th = self.cap_px() as u32;
        self.caption(img, x + w.saturating_sub(tw) / 2, y + h.saturating_sub(th) / 2, t, c);
    }
    fn button(&self, img: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, t: &str, on: bool) {
        self.style.paint_button(img, x, y, w, h, on);
        self.centered(img, x, y, w, h, t, if on { self.style.accent } else { self.style.text });
    }
    fn primary(&self, img: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, t: &str, primary: bool) {
        self.style.paint_button(img, x, y, w, h, false);
        if primary {
            // Borde de acento para la acción principal.
            let b = self.sp(1).max(1);
            ModalStyle::fill(img, x, y, w, b, self.style.accent);
            ModalStyle::fill(img, x, y + h - b, w, b, self.style.accent);
            ModalStyle::fill(img, x, y, b, h, self.style.accent);
            ModalStyle::fill(img, x + w - b, y, b, h, self.style.accent);
        }
        self.centered(img, x, y, w, h, t, if primary { self.style.accent } else { self.style.text });
    }
    /// Opción de un selector segmentado (la elegida, resaltada).
    fn segment(&self, img: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, t: &str, on: bool) {
        if on {
            ModalStyle::fill(img, x, y, w, h, self.style.selected);
            self.centered(img, x, y, w, h, t, self.style.accent);
        } else {
            self.button(img, x, y, w, h, t, false);
        }
    }
    fn disabled(&self, img: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, t: &str) {
        ModalStyle::fill(img, x, y, w, h, self.style.panel);
        let b = self.sp(1).max(1);
        ModalStyle::fill(img, x, y, w, b, self.style.divider);
        ModalStyle::fill(img, x, y + h - b, w, b, self.style.divider);
        ModalStyle::fill(img, x, y, b, h, self.style.divider);
        ModalStyle::fill(img, x + w - b, y, b, h, self.style.divider);
        self.centered(img, x, y, w, h, t, self.style.muted);
    }
    fn checkbox(&self, img: &mut RgbaImage, x: u32, y: u32, on: bool) {
        let sz = self.sp(13);
        self.style.paint_input(img, x, y, sz, sz);
        if on {
            let m = self.sp(3);
            ModalStyle::fill(img, x + m, y + m, sz - 2 * m, sz - 2 * m, self.style.accent);
        }
    }
    fn radio(&self, img: &mut RgbaImage, x: u32, y: u32, on: bool) {
        let sz = self.sp(13);
        // Círculo aproximado.
        let r = sz as f32 / 2.0;
        for dy in 0..sz {
            for dx in 0..sz {
                let d = ((dx as f32 + 0.5 - r).powi(2) + (dy as f32 + 0.5 - r).powi(2)).sqrt();
                let c = if d <= r * 0.45 && on {
                    Some(self.style.accent)
                } else if d <= r && d >= r - self.sp(2).max(1) as f32 {
                    Some(self.style.muted)
                } else {
                    None
                };
                if let Some(c) = c {
                    if x + dx < img.width() && y + dy < img.height() {
                        img.put_pixel(x + dx, y + dy, image::Rgba(c));
                    }
                }
            }
        }
    }
    /// Fila con interruptor ON/OFF (igual en todo el programa).
    fn toggle_row(&self, img: &mut RgbaImage, y: u32, label: &str, on: bool, a: PanelAction, hits: &mut Vec<(Rect, PanelAction)>) -> u32 {
        let bw = self.sp(52);
        let bh = self.sp(22);
        if on {
            ModalStyle::fill(img, 0, y, bw, bh, self.style.selected);
            self.centered(img, 0, y, bw, bh, "ON", self.style.accent);
        } else {
            self.button(img, 0, y, bw, bh, "OFF", false);
        }
        self.caption(img, bw + self.sp(10), y + self.sp(4), label, self.style.text);
        let lw = self.text_w(label);
        hits.push(((0, y, bw + self.sp(10) + lw, bh), a));
        y + bh + self.sp(6)
    }
}

/// ¿El archivo es audio? (para reproducir desde la vista de duplicados).
pub fn playable(path: &Path) -> bool {
    path.is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn select_resets_stage_and_toggles_options() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = ToolsPanel::new(dir.path().to_path_buf());
        p.persist = false;
        p.root = dir.path().to_path_buf();
        p.history_dir = dir.path().join("h");
        let before = p.options.recursive;
        p.handle(PanelAction::ToggleRecursive);
        assert_ne!(before, p.options.recursive);
        p.handle(PanelAction::Select(Sel::Tool(ToolKind::Organize)));
        assert_eq!(p.stage, Stage::Choose);
        assert_eq!(p.handle(PanelAction::ChooseFolder), Some(PanelAction::ChooseFolder));
    }

    #[test]
    fn tag_form_typing_tab_and_clear() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = ToolsPanel::new(dir.path().to_path_buf());
        p.persist = false;
        p.handle(PanelAction::Select(Sel::Tool(ToolKind::EditTags)));
        assert!(!p.key(KeyIn::Text("x")), "sin foco no escribe");
        p.handle(PanelAction::Focus(Focus::Field(TagField::Artist)));
        p.key(KeyIn::Text("Queeh"));
        p.key(KeyIn::Backspace);
        p.key(KeyIn::Text("n"));
        assert_eq!(p.options.tag_edit.value(TagField::Artist), "Queen");
        p.key(KeyIn::Next);
        assert_eq!(p.focus, Some(Focus::Field(TagField::Album)));
        p.handle(PanelAction::ToggleClear(TagField::Genre));
        assert_eq!(p.focus, None, "un clic fuera quita el foco");
        assert_eq!(p.options.tag_edit.target(TagField::Genre), Some(None));
        p.handle(PanelAction::Focus(Focus::Field(TagField::Genre)));
        p.key(KeyIn::Text("Rock"));
        assert_eq!(p.options.tag_edit.target(TagField::Genre), Some(Some("Rock".into())), "escribir anula Vaciar");
    }

    fn smart_panel() -> (tempfile::TempDir, ToolsPanel) {
        let dir = tempfile::tempdir().unwrap();
        let mut p = ToolsPanel::new(dir.path().to_path_buf());
        p.persist = false;
        p.handle(PanelAction::Select(Sel::Smart));
        (dir, p)
    }

    fn paint(p: &mut ToolsPanel) {
        let style = ModalStyle::dark_studio(ui_font::UiTypeface::Clean);
        let mut img = RgbaImage::new(1110, 2400);
        p.paint(&mut img, &style, 100, 34);
    }

    /// Centro de la zona de la primera acción que cumple `f`.
    fn spot(p: &ToolsPanel, f: impl Fn(&PanelAction) -> bool) -> (i32, i32, u32) {
        let ((x, y, w, h), _) = p.hits.iter().find(|(_, a)| f(a)).expect("acción en pantalla");
        ((x + w / 2) as i32, (y + h / 2) as i32, *w)
    }

    fn bpm(v: f64) -> rustamp_core::smart::Facts {
        rustamp_core::smart::Facts { bpm: Some(v), ..Default::default() }
    }

    #[test]
    fn smart_rule_starts_with_a_value_and_filters() {
        use rustamp_core::smart::Verdict;
        let (_d, p) = smart_panel();
        let r = &p.smart_edit.rules[0];
        assert!(!r.incomplete(), "la regla nueva ya trae un rango de ejemplo");
        assert_eq!(p.smart_edit.evaluate(&bpm(115.0), 0), Verdict::Yes);
        assert_eq!(p.smart_edit.evaluate(&bpm(150.0), 0), Verdict::No);
        assert_eq!(p.smart_edit.evaluate(&Default::default(), 0), Verdict::NoData);
    }

    /// El fallo de 0.5.1: lo escrito en la casilla tiene que llegar a la regla.
    #[test]
    fn smart_typed_value_reaches_rule_through_the_ui() {
        use rustamp_core::smart::{Op, Verdict};
        let (_d, mut p) = smart_panel();
        paint(&mut p);
        // Condición → "al menos" desde la lista que se abre.
        let (x, y, _) = spot(&p, |a| matches!(a, PanelAction::SmartMenu(0, SmartMenu::Op)));
        let a = p.hit(x, y).unwrap();
        p.handle(a);
        paint(&mut p);
        let (x, y, _) = spot(&p, |a| matches!(a, PanelAction::SmartSetOp(0, Op::AtLeast)));
        let a = p.hit(x, y).unwrap();
        p.handle(a);
        assert_eq!(p.smart_edit.rules[0].op, Op::AtLeast);
        // Clic en la casilla, borrar y escribir 120.
        paint(&mut p);
        let (x, y, _) = spot(&p, |a| matches!(a, PanelAction::Focus(Focus::SmartValue(0, false))));
        let a = p.hit(x, y).unwrap();
        p.handle(a);
        assert_eq!(p.focus, Some(Focus::SmartValue(0, false)));
        for _ in 0..5 {
            p.key(KeyIn::Backspace);
        }
        p.smart_changed = false;
        assert!(p.key(KeyIn::Text("120")));
        assert!(p.smart_changed, "la app recalcula la vista previa");
        assert_eq!(p.smart_edit.rules[0].value, "120");
        assert_eq!(p.smart_edit.evaluate(&bpm(128.0), 0), Verdict::Yes);
        assert_eq!(p.smart_edit.evaluate(&bpm(100.0), 0), Verdict::No);
    }

    #[test]
    fn smart_slider_sets_value_and_drags() {
        let (_d, mut p) = smart_panel();
        paint(&mut p);
        let (x, y, w) = spot(&p, |a| matches!(a, PanelAction::SmartSlide(0, false, _)));
        // Extremo derecho = máximo (200 BPM).
        let right = x + w as i32 / 2 - 1;
        let a = p.hit(right, y).unwrap();
        p.handle(a);
        assert_eq!(p.smart_edit.rules[0].value, "200");
        // Arrastrar al extremo izquierdo = mínimo (60).
        assert!(p.drag_to(x - w as i32 / 2));
        assert_eq!(p.smart_edit.rules[0].value, "60");
        p.end_drag();
        assert!(!p.drag_to(x));
    }

    #[test]
    fn smart_key_and_field_pickers() {
        use rustamp_core::smart::{Field, Op};
        let (_d, mut p) = smart_panel();
        p.handle(PanelAction::SmartMenu(0, SmartMenu::Field));
        paint(&mut p);
        let (x, y, _) = spot(&p, |a| matches!(a, PanelAction::SmartSetField(0, Field::Key)));
        let a = p.hit(x, y).unwrap();
        p.handle(a);
        assert_eq!(p.smart_edit.rules[0].field, Field::Key);
        assert_eq!(p.smart_edit.rules[0].op, Op::MixesWith);
        assert_eq!(p.smart_menu, None);
        p.handle(PanelAction::SmartMenu(0, SmartMenu::Key));
        paint(&mut p);
        let (x, y, _) = spot(&p, |a| matches!(a, PanelAction::SmartSetValue(0, false, k) if k == "8B"));
        let a = p.hit(x, y).unwrap();
        p.handle(a);
        assert_eq!(p.smart_edit.rules[0].value, "8B");
        let f = rustamp_core::smart::Facts { key: Some("9B".into()), ..Default::default() };
        assert_eq!(p.smart_edit.evaluate(&f, 0), rustamp_core::smart::Verdict::Yes);
    }
}

fn style_divider(c: &mut RgbaImage, st: &ModalStyle, y: u32, w: u32, p: &Painter) {
    st.paint_divider(c, 0, y, w, p.sp(1).max(1));
}
