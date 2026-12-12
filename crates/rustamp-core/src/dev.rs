use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Default localhost port for the dev command API.
pub const DEV_API_PORT: u16 = 17362;

/// Verbose dev logging / tooling.
///
/// On in debug builds, or when `RUSTAMP_DEV=1`, or when launched with `--dev-api`.
pub fn is_dev_mode() -> bool {
    cfg!(debug_assertions)
        || env_dev_flag()
        || std::env::args().any(|a| a == "--dev-api" || a == "--dev")
}

/// Localhost command API — opt-in for normal use.
///
/// Enabled when:
/// - launched with `--dev-api` / `--dev`, or
/// - `RUSTAMP_DEV=1`, or
/// - debug build (`cargo run` without `--release`)
///
/// Release double-click of `rustamp.exe` does **not** start the API.
pub fn is_dev_api_enabled() -> bool {
    cfg!(debug_assertions)
        || env_dev_flag()
        || std::env::args().any(|a| a == "--dev-api" || a == "--dev")
}

fn env_dev_flag() -> bool {
    std::env::var("RUSTAMP_DEV").is_ok_and(|v| v != "0")
}

/// Verbose trace logging (dev only).
#[macro_export]
macro_rules! dev_trace {
    ($($arg:tt)*) => {
        if $crate::dev::is_dev_mode() {
            tracing::trace!($($arg)*);
        }
    };
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum DevCommand {
    Ping,
    Status,
    /// Escribe texto como si se tecleara (pruebas de casillas de texto).
    TypeText { text: String },
    /// Pulsa una tecla con nombre: tab, enter, escape, backspace.
    PressKey { name: String },
    LoadFile { path: PathBuf },
    LoadFiles { paths: Vec<PathBuf> },
    LoadFolder { path: PathBuf },
    /// Load a Google Drive shared file or folder URL into the playlist.
    LoadUrl { url: String },
    Play,
    Pause,
    Stop,
    Next,
    Previous,
    PlayIndex { index: usize },
    SetVolume { volume: u8 },
    SetBalance { balance: u8 },
    Seek { ms: u64 },
    SeekRelative { delta_ms: i64 },
    SetEqBand { index: usize, db: f32 },
    SetEqPreamp { db: f32 },
    SetEqEnabled { enabled: bool },
    ToggleShuffle,
    CycleRepeat,
    SetPlaylistScroll { offset: usize },
    /// Dev/testing: toggle a window by name ("main" | "playlist" | "eq" | "settings").
    ToggleWindow { kind: String },
    /// Dev/testing: toggle the main window's windowshade (collapsed title bar).
    ToggleWindowshade,
    /// Dev/testing: report current windows (kind, size, shaded state).
    Windows,
    /// Dev/testing: append paths to the playlist without autoplay (mirrors drag & drop).
    AddPaths { paths: Vec<PathBuf> },
    /// Dev/testing: select the theme by index (mirrors clicking a theme row in settings).
    SelectTheme { index: usize },
    /// Dev/testing: toggle selection of playlist rows by absolute index (mirrors Ctrl+click).
    SelectTracks { indices: Vec<usize> },
    /// Dev/testing: run the "remove selected tracks" action (mirrors Delete key).
    RemoveSelectedTracks,
    /// Dev/testing: click at physical x,y inside a window (mirrors a mouse click).
    ClickWindow { kind: String, x: i32, y: i32 },
    /// Dev/testing: set the playback rate (tape style).
    SetPlaybackRate { rate: f64 },
    /// Dev/testing: toggle reverse playback.
    SetReverse { enabled: bool },
    /// Dev/testing: set the normalization gain in dB.
    SetNormalizationGainDb { db: f32 },
    /// Dev/testing: set the crossfade duration in ms.
    SetCrossfadeMs { ms: u32 },
    /// Dev/testing: run the forensic analysis of the current track.
    RunAnalysis,
    /// Dev/testing: rescan the library folder (drop missing, add new).
    RescanLibrary,
    /// Dev/testing: enable/disable pitch lock (constant pitch).
    SetPitchLock { enabled: bool },
    /// Dev/testing: salir como al cerrar la ventana (guarda la sesión).
    Quit,
    /// Dev/testing: acción de biblioteca de Tools (rename, organize, consolidate, complete, dedupe).
    RunLibraryAction { action: String },
    /// Dev/testing: analizar todas las pistas de la playlist.
    RunPlaylistAnalysis,
    /// Dev/testing: pulsar "Cancel" en las barras de progreso.
    CancelProgress,
    /// Dev/testing: desplazar la ventana Track Info (px, como la rueda).
    ScrollTrackInfo { px: i32 },
    /// Dev/testing: abrir el diálogo URL, escribir `url` y pulsar Add.
    SubmitUrlDialog { url: String },
    /// Dev/testing: clic en el menú de presets del EQ (coordenadas del menú).
    PresetClick { x: i32, y: i32 },
    /// Dev/testing: escribir en el menú de presets (`key`: enter/escape/backspace).
    PresetKey {
        #[serde(default)]
        text: String,
        #[serde(default)]
        key: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DevResponse {
    pub ok: bool,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
}

impl DevResponse {
    pub fn ok(message: impl Into<String>) -> Self {
        Self {
            ok: true,
            message: message.into(),
            data: None,
        }
    }

    pub fn ok_data(message: impl Into<String>, data: serde_json::Value) -> Self {
        Self {
            ok: true,
            message: message.into(),
            data: Some(data),
        }
    }

    pub fn err(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            message: message.into(),
            data: None,
        }
    }
}

/// Request from dev API server to UI thread (includes reply channel).
pub struct DevRequest {
    pub cmd: DevCommand,
    pub response_tx: std::sync::mpsc::Sender<DevResponse>,
}
