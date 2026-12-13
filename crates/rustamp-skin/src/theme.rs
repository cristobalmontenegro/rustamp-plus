//! Theme trait + factory.
//!
//! **Text:** all modern theme / overlay painting must use [`crate::ui_font`]
//! with the active theme's [`crate::ui_font::UiTypeface`].

use rustamp_core::eq::Equalizer;
use rustamp_core::events::{PlaybackState, RepeatMode};

use crate::hit_test::{SkinButton, WindowKind};
use crate::icons::IconAtlas;
use crate::modal::{ModalStyle, ThemeTypography};
use crate::render::RgbaImage;
use crate::themes::dark_studio::DarkStudioTheme;
use crate::themes::rustamp_classic::RustampClassicTheme;
use crate::ui_font::UiTypeface;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeId {
    DarkStudio,
    DarkStudioPixel,
    RustampClassic,
}

impl ThemeId {
    pub fn all() -> &'static [ThemeId] {
        &[
            ThemeId::DarkStudio,
            ThemeId::DarkStudioPixel,
            ThemeId::RustampClassic,
        ]
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "dark_studio_pixel" | "dark-studio-pixel" | "darkstudiopixel" | "pixel" => {
                ThemeId::DarkStudioPixel
            }
            "rustamp_classic" | "rustamp-classic" | "rustampclassic" | "classic" => {
                ThemeId::RustampClassic
            }
            "dark_studio" | "dark-studio" | "darkstudio" => ThemeId::DarkStudio,
            _ => ThemeId::DarkStudio,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ThemeId::DarkStudio => "dark_studio",
            ThemeId::DarkStudioPixel => "dark_studio_pixel",
            ThemeId::RustampClassic => "rustamp_classic",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            ThemeId::DarkStudio => "Dark Studio",
            ThemeId::DarkStudioPixel => "Dark Studio Pixel",
            ThemeId::RustampClassic => "RUSTAMP Classic",
        }
    }

    pub fn typeface(self) -> UiTypeface {
        match self {
            ThemeId::DarkStudio => UiTypeface::Clean,
            ThemeId::DarkStudioPixel => UiTypeface::Pixel,
            ThemeId::RustampClassic => UiTypeface::Pixel,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PlaylistRowView {
    pub index: usize,
    pub title: String,
    /// UI selection (single-click / multi-select), not the playing track.
    pub selected: bool,
    /// Currently playing / current playlist index.
    pub playing: bool,
    pub favorite: bool,
    /// Dato corto a la derecha de la fila (BPM y tonalidad Camelot, si se analizó).
    pub extra: Option<String>,
}

/// Snapshot of UI state for theme painting.
pub struct ThemeContext<'a> {
    pub scale: u32,
    /// Actual window inner size (for resizable windows / settings).
    pub surface_w: u32,
    pub surface_h: u32,
    pub track_title: &'a str,
    pub status_message: &'a str,
    pub time_text: &'a str,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub volume: u8,
    pub balance: u8,
    pub playback: PlaybackState,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    pub spectrum: &'a [f32],
    pub playlist_rows: &'a [PlaylistRowView],
    pub playlist_scroll: usize,
    pub playlist_len: usize,
    pub playlist_visible_rows: usize,
    pub equalizer: &'a Equalizer,
    /// When true, playlist is filtered to favorites only.
    pub favorites_filter: bool,
    /// Name of the active named playlist (toolbar).
    pub active_playlist_name: &'a str,
    /// Config UI scale percent (50..=300), not including doublesize.
    pub ui_scale_setting: u32,
    pub active_theme: ThemeId,
    /// Settings tab index (0 = Appearance).
    pub settings_tab: usize,
    /// Whether companion windows are currently visible (for dock button state).
    pub playlist_open: bool,
    pub eq_open: bool,
    /// Whether the tools window is currently visible.
    pub tools_open: bool,
    /// Whether the settings window is currently visible.
    pub settings_open: bool,
    /// Whether the speed window is currently visible.
    pub speed_open: bool,
    /// Whether the analysis window is currently visible.
    pub analysis_open: bool,
    /// Whether the reverse window is currently visible.
    pub reverse_open: bool,
    /// Ventana de letras visible.
    pub lyrics_open: bool,
    /// Settings → Lyrics.
    pub lyrics_online: bool,
    pub lyrics_autosave: bool,
    pub lyrics_analyze: bool,
    /// Settings → Scrobble.
    pub scrobble: &'a ScrobbleView,
    // ── Tool state (rendered inside the tool windows) ──────────────────
    /// Current playback rate (1.0 = normal).
    pub playback_rate: f64,
    /// Reverse playback enabled.
    pub reverse_enabled: bool,
    /// Normalization enabled and its target LUFS.
    pub normalize_enabled: bool,
    pub normalize_target_lufs: f64,
    /// BPM sync enabled and its target BPM.
    pub bpm_sync_enabled: bool,
    pub bpm_sync_target_bpm: f64,
    /// Measured BPM of the current track (if analyzed).
    pub current_bpm: Option<f64>,
    /// Measured LUFS of the current track (if analyzed).
    pub current_lufs: Option<f64>,
    /// True while a forensic analysis is running.
    pub analysis_running: bool,
    /// Crossfade duration in ms (mix window).
    pub crossfade_ms: u32,
    /// Folder the Tools window actions operate on.
    pub tools_root: &'a str,
    /// Last output of a library action.
    pub tools_output: &'a str,
    /// A library action is running.
    pub tools_running: bool,
    /// Pitch lock enabled (tempo changes, pitch constant).
    pub pitch_lock: bool,
    /// Mix / crossfade enabled.
    pub mix_enabled: bool,
    /// Normalize: false = por pista, true = por álbum.
    pub normalize_album: bool,
    /// Sin mezcla: cambio de pista sin silencio.
    pub gapless: bool,
    /// Línea con la ganancia aplicada y su origen (la calcula la app).
    pub normalize_status: &'a str,
    /// Transposición en semitonos (−12…+12).
    pub transpose_semitones: f64,
    /// Calidad del pitch fijo: 0 rápida, 1 normal, 2 alta.
    pub stretch_quality: u8,
    /// Tonalidad Camelot de la pista actual (si se analizó).
    pub current_camelot: Option<&'a str>,
    /// Modo DJ.
    pub dj_enabled: bool,
    pub dj_bars: u32,
    pub dj_bass_swap: bool,
    /// Estado de la próxima mezcla DJ (texto corto).
    pub dj_status: &'a str,
}

/// Fila ON/OFF de las pestañas de Settings: (sección, texto, encendido).
pub fn settings_toggle(ctx: &ThemeContext<'_>) -> Option<(&'static str, &'static str, bool)> {
    match ctx.settings_tab {
        1 => Some(("Crossfade", "Enabled", ctx.mix_enabled)),
        2 => Some(("Normalize", "Enabled", ctx.normalize_enabled)),
        3 => Some(("BPM Sync", "Enabled", ctx.bpm_sync_enabled)),
        4 => Some(("Pitch", "Keep pitch when changing speed", ctx.pitch_lock)),
        5 => Some(("Lyrics", "Search online (LRCLIB)", ctx.lyrics_online)),
        7 => Some(("DJ mode", "Mix with the beats lined up", ctx.dj_enabled)),
        _ => None,
    }
}

/// Pestañas de Settings (las mismas en todos los temas).
pub const SETTINGS_TABS: [&str; 8] = ["Appearance", "Mix", "Normalize", "BPM Sync", "Pitch", "Lyrics", "Scrobble", "DJ"];
/// Paso y ancho (lógicos) de las pestañas de Settings.
pub const SETTINGS_TAB_STEP: i32 = 53;
pub const SETTINGS_TAB_W: i32 = 51;

/// Lo que muestra la pestaña Scrobble (lo prepara la app).
#[derive(Debug, Clone, Default)]
pub struct ScrobbleView {
    pub lb_enabled: bool,
    pub lb_label: String,
    /// Texto del botón ("" = sin botón).
    pub lb_button: &'static str,
    pub lf_available: bool,
    pub lf_enabled: bool,
    pub lf_label: String,
    pub lf_button: &'static str,
    pub hints: Vec<String>,
}

/// Fila de una pestaña hecha de filas (Scrobble).
pub enum SettingsRowKind {
    Toggle(bool),
    /// Botón a la derecha ("" = sin botón).
    Button(&'static str),
}

pub struct SettingsRow {
    pub label: String,
    pub kind: SettingsRowKind,
}

/// Geometría lógica de las filas (igual en los dos temas).
pub const SETTINGS_ROWS_Y: i32 = 62;
pub const SETTINGS_ROW_STEP: i32 = 30;
pub const SETTINGS_ROW_H: i32 = 24;
pub const SETTINGS_ROW_BTN_W: i32 = 92;

pub fn settings_rows(ctx: &ThemeContext<'_>) -> Vec<SettingsRow> {
    if ctx.settings_tab != 6 {
        return Vec::new();
    }
    let v = ctx.scrobble;
    vec![
        SettingsRow { label: "ListenBrainz".into(), kind: SettingsRowKind::Toggle(v.lb_enabled) },
        SettingsRow { label: v.lb_label.clone(), kind: SettingsRowKind::Button(v.lb_button) },
        SettingsRow {
            label: if v.lf_available { "Last.fm".into() } else { "Last.fm (not available in this build)".into() },
            kind: SettingsRowKind::Toggle(v.lf_enabled),
        },
        SettingsRow { label: v.lf_label.clone(), kind: SettingsRowKind::Button(v.lf_button) },
    ]
}

pub fn settings_rows_hints(ctx: &ThemeContext<'_>) -> Vec<String> {
    if ctx.settings_tab != 6 {
        return Vec::new();
    }
    ctx.scrobble.hints.clone()
}

/// Interruptores extra debajo del principal (pestaña Lyrics).
pub fn settings_extra_toggles(ctx: &ThemeContext<'_>) -> Vec<(&'static str, bool)> {
    match ctx.settings_tab {
        5 => vec![
            ("Save .lrc next to the song when found", ctx.lyrics_autosave),
            ("Playlist Analyze also fetches lyrics", ctx.lyrics_analyze),
        ],
        _ => Vec::new(),
    }
}

/// Texto de ayuda bajo los interruptores extra.
pub fn settings_extra_hints(ctx: &ThemeContext<'_>) -> Vec<&'static str> {
    match ctx.settings_tab {
        5 if !ctx.lyrics_online => vec![
            "Both need \"Search online\" ON.",
            "An existing .lrc is never overwritten.",
        ],
        5 => vec![
            "An existing .lrc is never overwritten;",
            "read-only folders are skipped with a notice.",
        ],
        _ => Vec::new(),
    }
}

/// Título de la barra de cada pestaña.
pub fn settings_slider_title(tab: usize) -> &'static str {
    match tab {
        1 => "Duration",
        2 => "Target loudness",
        3 => "Target tempo",
        5 => "Automatic .lrc files",
        7 => "Mix length",
        _ => "Transpose",
    }
}

/// Zona (lógica) que se puede pulsar de la fila `i`: la fila entera si es
/// interruptor, solo el botón si es botón.
pub fn settings_row_hit(i: usize, toggle: bool, pad: i32) -> (i32, i32, i32, i32) {
    let y = SETTINGS_ROWS_Y + i as i32 * SETTINGS_ROW_STEP;
    if toggle {
        (pad, y, SETTINGS_W_LOGICAL - 2 * pad, SETTINGS_ROW_H)
    } else {
        (SETTINGS_W_LOGICAL - pad - SETTINGS_ROW_BTN_W, y, SETTINGS_ROW_BTN_W, SETTINGS_ROW_H)
    }
}

/// Fila "Acerca de / licencias" al pie de Appearance (lógico).
pub const ABOUT_Y: i32 = 216;
pub const ABOUT_H: i32 = 24;
pub const ABOUT_BTN_W: i32 = 150;
pub const ABOUT_LABEL: &str = concat!("RustAMP+ ", env!("CARGO_PKG_VERSION"), " · MIT OR Apache-2.0");

pub fn about_hit(pad: i32) -> (i32, i32, i32, i32) {
    (SETTINGS_W_LOGICAL - pad - ABOUT_BTN_W, ABOUT_Y, ABOUT_BTN_W, ABOUT_H)
}

/// Ancho lógico de Settings (igual en los dos temas).
pub const SETTINGS_W_LOGICAL: i32 = 440;

/// Control segmentado (2–4 opciones) de una pestaña de Settings.
pub struct SettingsSegmented {
    pub label: &'static str,
    pub options: &'static [&'static str],
    pub selected: usize,
}

pub fn settings_segmented(ctx: &ThemeContext<'_>) -> Option<SettingsSegmented> {
    match ctx.settings_tab {
        1 => Some(SettingsSegmented {
            label: "Mix OFF",
            options: &["Gapless", "Short gap"],
            selected: usize::from(!ctx.gapless),
        }),
        2 => Some(SettingsSegmented {
            label: "Mode",
            options: &["Track", "Album"],
            selected: usize::from(ctx.normalize_album),
        }),
        7 => Some(SettingsSegmented {
            label: "Bass",
            options: &["Swap halfway", "Fade together"],
            selected: usize::from(!ctx.dj_bass_swap),
        }),
        4 => Some(SettingsSegmented {
            label: "Quality",
            options: &["Fast", "Normal", "High"],
            selected: ctx.stretch_quality.min(2) as usize,
        }),
        _ => None,
    }
}

/// Texto de semitonos: "0 st", "+2 st", "−1.5 st".
pub fn semitones_label(st: f64) -> String {
    if st.abs() < 0.01 {
        "0 st".into()
    } else if (st.fract()).abs() < 0.01 {
        format!("{:+.0} st", st)
    } else {
        format!("{:+.1} st", st)
    }
}

/// Camelot tras transponer: cada semitono son 7 pasos en la rueda.
/// Con medio semitono no hay tonalidad exacta (None).
pub fn camelot_shift(camelot: &str, semitones: f64) -> Option<String> {
    if (semitones * 2.0).round() % 2.0 != 0.0 {
        return None;
    }
    let st = semitones.round() as i32;
    let c = camelot.trim();
    let (num, letter) = c.split_at(c.len().checked_sub(1)?);
    let n: i32 = num.parse().ok()?;
    if !(1..=12).contains(&n) || !matches!(letter, "A" | "B") {
        return None;
    }
    let shifted = ((n - 1 + 7 * st).rem_euclid(12)) + 1;
    Some(format!("{shifted}{letter}"))
}

/// Ratio 0..1 de la barra de transposición → semitonos en pasos de 0.5.
pub fn semitones_from_ratio(ratio: f64) -> f64 {
    ((ratio.clamp(0.0, 1.0) * 24.0 - 12.0) * 2.0).round() / 2.0
}

pub trait Theme: Send {
    fn id(&self) -> ThemeId;
    fn typeface(&self) -> UiTypeface {
        self.id().typeface()
    }
    /// Typeface + glyph scale used across this theme (windows and overlays).
    fn typography(&self) -> ThemeTypography {
        self.modal_style().typography
    }
    /// Full popup theme (chrome + typography). Themes should override this.
    fn modal_style(&self) -> ModalStyle {
        match self.id() {
            ThemeId::DarkStudio => ModalStyle::dark_studio(UiTypeface::Clean),
            ThemeId::DarkStudioPixel => ModalStyle::dark_studio(UiTypeface::Pixel),
            ThemeId::RustampClassic => ModalStyle::rustamp_classic(),
        }
    }
    fn window_size(&self, kind: WindowKind, scale: u32) -> (u32, u32);
    fn playlist_visible_rows(&self) -> usize;
    /// Visible playlist rows for a given pixel height and scale.
    fn playlist_visible_rows_for_height(&self, height_px: u32, scale: u32) -> usize {
        let _ = (height_px, scale);
        self.playlist_visible_rows()
    }
    fn paint_main(&mut self, ctx: &ThemeContext<'_>) -> RgbaImage;
    fn paint_playlist(&mut self, ctx: &ThemeContext<'_>) -> RgbaImage;
    fn paint_eq(&mut self, ctx: &ThemeContext<'_>) -> RgbaImage;
    fn paint_settings(&mut self, ctx: &ThemeContext<'_>) -> RgbaImage;
    /// Default tools window: same panel chrome as settings with tool actions.
    fn paint_tools(&mut self, ctx: &ThemeContext<'_>) -> RgbaImage {
        self.paint_settings(ctx)
    }
    /// Paint a tool window (speed/analysis/normalize/bpm sync/reverse/mix).
    /// Defaults to the generic tools chrome; themes may override for richer content.
    fn paint_tool_window(&mut self, ctx: &ThemeContext<'_>, kind: crate::hit_test::WindowKind) -> RgbaImage {
        let _ = kind;
        self.paint_tools(ctx)
    }
    fn hit_test(
        &self,
        kind: WindowKind,
        x: i32,
        y: i32,
        scale: u32,
        playlist_scroll: usize,
        surface_w: u32,
        surface_h: u32,
    ) -> SkinButton;

    /// Hit-test con contexto extra de la ventana de Settings (pestaña activa).
    fn hit_test_with_tab(
        &self,
        kind: WindowKind,
        x: i32,
        y: i32,
        scale: u32,
        playlist_scroll: usize,
        surface_w: u32,
        surface_h: u32,
        settings_tab: usize,
    ) -> SkinButton {
        let _ = settings_tab;
        self.hit_test(kind, x, y, scale, playlist_scroll, surface_w, surface_h)
    }

    /// Dibuja un tooltip flotante (etiqueta de ayuda) sobre la imagen.
    /// `x`,`y` es la posición del cursor en píxeles físicos de la ventana.
    fn paint_tooltip(&mut self, img: &mut RgbaImage, text: &str, x: u32, y: u32, scale: u32) {
        let _ = (img, text, x, y, scale);
    }

    /// Map click on volume slider → 0..=255
    fn volume_from_x(&self, x: i32, scale: u32) -> u8;
    fn balance_from_x(&self, x: i32, scale: u32) -> u8;
    fn seek_ratio_from_x(&self, x: i32, scale: u32) -> f64;
    fn eq_db_from_y(&self, y: i32, scale: u32) -> f32;
    fn playlist_scroll_from_y(
        &self,
        y: i32,
        scale: u32,
        max_scroll: usize,
        surface_h: u32,
    ) -> usize;
    fn ui_scale_from_x(&self, x: i32, scale: u32) -> u32;
    /// Settings → Mix: x en la barra de crossfade → ms (0–30 000, pasos de 0.5 s).
    fn crossfade_ms_from_x(&self, x: i32, scale: u32) -> u32;
    /// Posición 0..1 en la barra de Settings (Mix, Normalize, BPM Sync).
    fn settings_slider_ratio(&self, x: i32, scale: u32) -> f64;
}

/// Contenido de la barra de Settings para las pestañas Mix (1), Normalize (2)
/// y BPM Sync (3). Los temas solo la dibujan.
pub struct SettingsSlider {
    pub value: String,
    pub ratio: f64,
    pub ticks: Vec<(f64, String)>,
    pub hints: [String; 2],
}

pub fn settings_slider(ctx: &ThemeContext<'_>) -> Option<SettingsSlider> {
    use rustamp_core::sync;
    match ctx.settings_tab {
        1 => Some(SettingsSlider {
            value: crossfade_label(ctx.crossfade_ms),
            ratio: ctx.crossfade_ms.min(30_000) as f64 / 30_000.0,
            ticks: (0..=6).map(|i| (i as f64 / 6.0, format!("{}s", i * 5))).collect(),
            hints: [
                "Next track starts under the current one".into(),
                "Drag, click or scroll · 0 = off".into(),
            ],
        }),
        2 => {
            let target = ctx.normalize_target_lufs;
            let measured = if !ctx.normalize_status.is_empty() {
                ctx.normalize_status.to_string()
            } else {
                match ctx.current_lufs {
                    Some(l) => format!(
                        "This track: {l:.1} LUFS → {:+.1} dB",
                        sync::normalize_gain_db(l, target)
                    ),
                    None => "This track: not analyzed yet".into(),
                }
            };
            Some(SettingsSlider {
                value: format!("{target:.1} LUFS"),
                ratio: sync::normalize_ratio(target),
                ticks: [-30, -25, -20, -15, -10, -5]
                    .iter()
                    .map(|&v| (sync::normalize_ratio(v as f64), v.to_string()))
                    .collect(),
                hints: [measured, "Louder to the right · -14 streaming, -23 broadcast".into()],
            })
        }
        3 => {
            let target = ctx.bpm_sync_target_bpm;
            let current = match ctx.current_bpm.and_then(|b| sync::bpm_sync_match(b, target).map(|m| (b, m))) {
                Some((b, m)) => {
                    let how = if m.factor > 1.0 {
                        " (double time)"
                    } else if m.factor < 1.0 {
                        " (half time)"
                    } else {
                        ""
                    };
                    format!("This track: {b:.0} BPM → {:.2}×{how}", m.rate)
                }
                None => "This track: tempo not analyzed yet".into(),
            };
            Some(SettingsSlider {
                value: format!("{target:.0} BPM"),
                ratio: sync::bpm_ratio(target),
                ticks: [40, 80, 120, 160, 200, 240]
                    .iter()
                    .map(|&v| (sync::bpm_ratio(v as f64), v.to_string()))
                    .collect(),
                hints: [current, "Half/double time is matched · speed 0.5–2×".into()],
            })
        }
        4 => {
            let st = ctx.transpose_semitones;
            let key = match ctx.current_camelot {
                Some(k) if st.abs() < 0.01 => format!("This track: {k}"),
                Some(k) => match camelot_shift(k, st) {
                    Some(to) => format!("This track: {k} → {to}"),
                    None => format!("This track: {k} → between keys"),
                },
                None => "This track: key not analyzed yet".into(),
            };
            let quality = match ctx.stretch_quality {
                0 => "Fast: least CPU, a bit grainier",
                2 => "High: cleanest on sustained music, more CPU",
                _ => "Normal: good balance (recommended)",
            };
            Some(SettingsSlider {
                value: semitones_label(st),
                ratio: (st + 12.0) / 24.0,
                ticks: [-12, -6, 0, 6, 12]
                    .iter()
                    .map(|&v| ((v as f64 + 12.0) / 24.0, if v > 0 { format!("+{v}") } else { v.to_string() }))
                    .collect(),
                hints: [key, quality.into()],
            })
        }
        7 => {
            let bars = ctx.dj_bars;
            let idx = rustamp_core::dj::DJ_BARS.iter().position(|b| *b == bars).unwrap_or(1);
            let n = rustamp_core::dj::DJ_BARS.len() - 1;
            let secs = match ctx.current_bpm.filter(|b| *b > 0.0) {
                Some(bpm) => format!(" (~{:.0} s)", bars as f64 * 4.0 * 60.0 / (bpm * ctx.playback_rate.max(0.1))),
                None => String::new(),
            };
            Some(SettingsSlider {
                value: format!("{bars} bars{secs}"),
                ratio: idx as f64 / n as f64,
                ticks: rustamp_core::dj::DJ_BARS
                    .iter()
                    .enumerate()
                    .map(|(i, b)| (i as f64 / n as f64, b.to_string()))
                    .collect(),
                hints: [
                    if ctx.dj_status.is_empty() {
                        "Needs Mix ON · cue points: Track Info".into()
                    } else {
                        ctx.dj_status.to_string()
                    },
                    "Starts on a downbeat, tempo and phase matched".into(),
                ],
            })
        }
        _ => None,
    }
}

/// Ratio 0..1 de la barra de crossfade → ms en pasos de 500 (0–30 s).
pub fn crossfade_ms_from_ratio(ratio: f64) -> u32 {
    let ms = ratio.clamp(0.0, 1.0) * 30_000.0;
    (((ms / 500.0).round() as u32) * 500).min(30_000)
}

/// Texto de la duración del crossfade: "Off", "4 s", "4.5 s".
pub fn crossfade_label(ms: u32) -> String {
    if ms == 0 {
        "Off".into()
    } else if ms % 1000 == 0 {
        format!("{} s", ms / 1000)
    } else {
        format!("{:.1} s", ms as f64 / 1000.0)
    }
}

pub fn create_theme(id: ThemeId) -> Box<dyn Theme> {
    match id {
        ThemeId::DarkStudio => Box::new(DarkStudioTheme::clean()),
        ThemeId::DarkStudioPixel => Box::new(DarkStudioTheme::pixel()),
        ThemeId::RustampClassic => Box::new(RustampClassicTheme::new()),
    }
}

pub fn create_theme_from_config(theme: &str) -> Box<dyn Theme> {
    create_theme(ThemeId::parse(theme))
}

/// Shared icon atlas helper for themes that need it.
pub struct ThemeResources {
    pub icons: IconAtlas,
}

impl ThemeResources {
    pub fn new() -> Self {
        Self {
            icons: IconAtlas::new(),
        }
    }
}

impl Default for ThemeResources {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod pitch_label_tests {
    use super::*;

    #[test]
    fn camelot_shift_by_semitones() {
        assert_eq!(camelot_shift("8B", 2.0).as_deref(), Some("10B"));
        assert_eq!(camelot_shift("8A", 12.0).as_deref(), Some("8A"));
        assert_eq!(camelot_shift("1A", -1.0).as_deref(), Some("6A"));
        assert_eq!(camelot_shift("8B", 0.5), None);
        assert_eq!(semitones_from_ratio(0.5), 0.0);
        assert_eq!(semitones_from_ratio(1.0), 12.0);
        assert_eq!(semitones_label(-1.5), "-1.5 st");
    }
}
