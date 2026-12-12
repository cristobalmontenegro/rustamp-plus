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
}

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
        }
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
        let spec = &mut self.options.tag_edit;
        let mut text = match focus {
            Focus::Filter => spec.filter.clone(),
            Focus::Field(f) => spec.value(f).to_string(),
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
            .map(|(_, a)| a.clone())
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
                p.caption(c, 0, y + sp(4), "Convertir a:", st.muted);
                let mut x = sp(110);
                for t in rustamp_tools::convert::ConvertTarget::ALL {
                    let bw = p.text_w(t.label()) + sp(18);
                    p.segment(c, x, y, bw, sp(24), t.label(), self.options.convert_to == t);
                    hits.push(((x, y, bw, sp(24)), PanelAction::SetConvert(t)));
                    x += bw + sp(2);
                }
                y += sp(30);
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
}
