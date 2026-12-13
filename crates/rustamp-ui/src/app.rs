use std::collections::HashMap;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustamp_audio::AudioEngineHandle;
use rustamp_core::dev::{DevCommand, DevRequest, DevResponse};
use rustamp_core::events::{PlaybackEvent, PlaybackState, PlayerCommand, TimeDisplayMode};
use rustamp_core::{dev_trace, is_dev_mode, AppConfig, MediaLocation, SessionState, WindowState};
use rustamp_core::player::PlayerStateMachine;
use rustamp_skin::hit_test::{SkinButton, WindowKind};
use rustamp_skin::icons::{IconAtlas, IconId};
use rustamp_skin::render::{crop_top, resize_to_exact, rgba_to_softbuffer_pixels};
use rustamp_skin::theme::{create_theme, PlaylistRowView, Theme, ThemeContext, ThemeId};
use rustamp_skin::themes::dark_studio::{MIN_PL_H, MIN_PL_W};
use rustamp_skin::{rgba_stats, softbuffer_bg_pixel, softbuffer_stats, RgbaImage};
use softbuffer::{Context, Surface};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Icon, ResizeDirection, Window, WindowId};
#[cfg(target_os = "linux")]
use winit::platform::x11::WindowAttributesExtX11;

use crate::dialog::DialogService;
use crate::dock::{dock_position, WindowRect};
use crate::media::{
    add_entry_to_named_playlist, apply_remote_entries, create_named_playlist, format_time_ms,
    load_paths, play_playlist_index, remove_playlist_index, spawn_download_entry,
    spawn_resolve_drive_url, spawn_scan_audio_dir, toggle_favorite,
};

/// Title-bar height (logical px at 100%) used for the windowshaded main window.
const TITLE_BAR_H: u32 = 22;
/// Height (logical px at 100%) of the transport-icon row shown under the
/// title bar while the main window is windowshaded ("minimized to icons").
const SHADED_TRANSPORT_H: u32 = 26;
/// Paso de la velocidad con los botones +/− y las teclas + / -.
const SPEED_STEP: f64 = 0.01;
/// Paso grande: Shift+clic en +/−, o Ctrl con las teclas + / -.
const SPEED_STEP_FAST: f64 = 0.10;
/// Rango de velocidad. 0× no se permite (eso es pausa).
const SPEED_MIN: f64 = 0.10;
const SPEED_MAX: f64 = 4.00;

/// Botón +/− mantenido pulsado: repite el paso cada vez más rápido.
#[derive(Debug, Clone, Copy)]
struct SpeedHold {
    dir: f64,
    fast: bool,
    since: Instant,
    next: Instant,
}
/// Acciones de la biblioteca disponibles en la ventana Tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum LibraryAction {
    Rename,
    Organize,
    Consolidate,
    Complete,
    Dedupe,
    Deps,
}

impl LibraryAction {
    fn label(&self) -> &'static str {
        match self {
            LibraryAction::Rename => "Renombrar",
            LibraryAction::Organize => "Organizar",
            LibraryAction::Consolidate => "Consolidar",
            LibraryAction::Complete => "Completar etiquetas",
            LibraryAction::Dedupe => "Buscar duplicados",
            LibraryAction::Deps => "Comprobar dependencias",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum WinKind {
    Main,
    Playlist,
    Eq,
    Settings,
    Tools,
    Speed,
    Analysis,
    Reverse,
    Lyrics,
    Dj,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum SliderDrag {
    LyricsOffset,
    Transpose,
    Volume,
    Balance,
    Seek,
    EqBand(usize),
    EqPreamp,
    UiScale,
    Crossfade,
    NormalizeTarget,
    BpmTarget,
    DjBars,
    DjWindowBars,
}

/// Ancho (unidades) de la zona "Rename" en el selector de playlists.
const RENAME_W: u32 = 52;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ContextAction {
    Favorite,
    AddToPlaylist,
    Download,
    Remove,
}

const CONTEXT_ACTIONS: [ContextAction; 4] = [
    ContextAction::Favorite,
    ContextAction::AddToPlaylist,
    ContextAction::Download,
    ContextAction::Remove,
];

impl ContextAction {
    fn label(self, is_favorite: bool) -> &'static str {
        match self {
            // Star is drawn as an SVG icon; labels stay ASCII for all theme fonts.
            ContextAction::Favorite => {
                if is_favorite {
                    "Unfavorite"
                } else {
                    "Favorite"
                }
            }
            ContextAction::AddToPlaylist => "Add to Playlist",
            ContextAction::Download => "Download...",
            ContextAction::Remove => "Remove",
        }
    }
}

/// Actions from the system tray / global hotkeys (via EventLoopProxy).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiAction {
    /// Open the playlist URL dialog (same as playlist "+ URL").
    OpenUrlDialog,
    OpenFiles,
    OpenFolder,
    Quit,
    HotkeyPlay,
    HotkeyPause,
    HotkeyStop,
    /// Tecla multimedia Play/Pausa.
    HotkeyPlayPause,
    HotkeyNext,
    HotkeyPrevious,
}

enum PendingDevWork {
    FolderScan {
        path: PathBuf,
        rx: Receiver<Vec<PathBuf>>,
        response_tx: Sender<DevResponse>,
    },
    UrlResolve {
        url: String,
        rx: Receiver<Result<Vec<(String, String)>, String>>,
        response_tx: Sender<DevResponse>,
    },
    /// Folder dropped onto the playlist: scan async, append without autoplay.
    DropScan {
        path: PathBuf,
        rx: Receiver<Vec<PathBuf>>,
        response_tx: Sender<DevResponse>,
    },
}

#[derive(Debug, Clone)]
enum PlaylistOverlay {
    None,
    ContextMenu {
        track_index: usize,
        x: i32,
        y: i32,
    },
    AddToPlaylist {
        track_index: usize,
    },
    /// Paste/type a Google Drive (or future stream) URL into the playlist.
    UrlInput {
        buffer: String,
        /// True while a background folder/file list is in flight.
        loading: bool,
    },
    /// Dropdown of named playlists.
    PlaylistPicker,
    /// Menu from the playlist "+" button.
    NewPlaylistMenu,
    /// Confirm delete of the active playlist.
    ConfirmDelete {
        index: usize,
        name: String,
    },
    /// Confirm removal of the current multi-selection (button "-" / Delete key).
    ConfirmRemoveSelected {
        count: usize,
    },
    /// Menú "Ordenar" de la playlist.
    SortMenu,
    /// Cambiar el nombre de una playlist.
    RenamePlaylist {
        index: usize,
        buffer: String,
    },
}

/// Which control was hit inside the URL modal (scale-independent logic uses metrics).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UrlModalHit {
    Outside,
    Panel,
    Paste,
    Add,
    Cancel,
}

struct WinState {
    kind: WinKind,
    visible: bool,
    windowshade: bool,
}

/// Entrada del menú de presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PresetItem {
    Builtin(usize),
    User(usize),
    DeleteUser(usize),
    Save,
}

/// Menú emergente de presets del EQ (ventana propia, sin bordes).
struct PresetPopup {
    window: Arc<Window>,
    surface: WindowSurface,
    /// Escribiendo el nombre para "Guardar actual como…".
    naming: Option<String>,
    /// Preset del usuario pendiente de confirmar borrado.
    confirm_delete: Option<usize>,
    hover: Option<PresetItem>,
    /// Ya recibió el foco (para cerrarlo al perderlo).
    focused: bool,
}

/// Ventana para ver la carátula en grande (doble clic en Track Info).
struct CoverViewer {
    window: Arc<Window>,
    surface: WindowSurface,
    image: RgbaImage,
}

struct WindowSurface {
    window: Arc<Window>,
    _context: Context<Arc<Window>>,
    surface: Surface<Arc<Window>, Arc<Window>>,
}

pub struct RustampApp {
    state: Arc<PlayerStateMachine>,
    audio: AudioEngineHandle,
    theme: Box<dyn Theme>,
    doublesize: bool,
    spectrum: Vec<f32>,
    modifiers: ModifiersState,
    windows: Vec<(Arc<Window>, WinState)>,
    main_pos: PhysicalPosition<i32>,
    surfaces: HashMap<WindowId, WindowSurface>,
    cursor: PhysicalPosition<f64>,
    render_frame_counts: HashMap<WindowId, u32>,
    track_title: String,
    status_message: String,
    playback_state: PlaybackState,
    dialog: DialogService,
    pending_files_rx: Option<Receiver<Option<Vec<PathBuf>>>>,
    pending_folder_rx: Option<Receiver<Option<PathBuf>>>,
    /// Folder dialog for download, then background download result.
    pending_download_rx: Option<(usize, Receiver<Option<PathBuf>>)>,
    pending_download_result_rx: Option<Receiver<Result<PathBuf, String>>>,
    /// Background folder scan after dialog / Dev LoadFolder.
    pending_folder_scan_rx: Option<Receiver<Vec<PathBuf>>>,
    /// Background Drive URL resolve (list only, not full audio download).
    pending_url_load_rx: Option<Receiver<Result<Vec<(String, String)>, String>>>,
    /// Clipboard read off UI thread (avoids OLE hang on Paste).
    pending_clipboard_rx: Option<Receiver<Option<String>>>,
    pending_dev: Option<PendingDevWork>,
    dev_rx: Option<Receiver<DevRequest>>,
    playlist_scroll: usize,
    slider_drag: Option<SliderDrag>,
    playlist_overlay: PlaylistOverlay,
    last_paint: Instant,
    /// Only repaint windows that need it (reduces lag while audio plays).
    dirty_main: bool,
    dirty_playlist: bool,
    dirty_eq: bool,
    dirty_settings: bool,
    dirty_tools: bool,
    dirty_speed: bool,
    dirty_analysis: bool,
    dirty_normalize: bool,
    dirty_lyrics: bool,
    dirty_dj: bool,
    dj_actions: Vec<(crate::dj_view::Rect, crate::dj_view::DjAction)>,
    dj_slider: crate::dj_view::Rect,
    dj_last_paint: std::time::Instant,
    /// Letras de la pista actual: (ruta, resultado). None = sin cargar.
    lyrics: Option<(PathBuf, Option<rustamp_tools::lyrics::Lyrics>)>,
    lyrics_rx: Option<std::sync::mpsc::Receiver<(PathBuf, Result<Option<rustamp_tools::lyrics::Lyrics>, String>)>>,
    lyrics_error: Option<String>,
    lyrics_online: bool,
    lyrics_autosave: bool,
    lyrics_analyze: bool,
    lyrics_offsets: std::collections::BTreeMap<String, i64>,
    /// Contador local de reproducciones y si la pista actual ya contó.
    play_stats: rustamp_core::stats::PlayStats,
    /// Datos de la biblioteca para las reglas inteligentes (se recalculan al cambiar).
    smart_facts: Option<std::sync::Arc<Vec<(rustamp_core::playlist::PlaylistEntry, rustamp_core::smart::Facts)>>>,
    smart_facts_rx: Option<std::sync::mpsc::Receiver<Vec<(rustamp_core::playlist::PlaylistEntry, rustamp_core::smart::Facts)>>>,
    /// Rehacer las playlists inteligentes guardadas cuando lleguen los datos.
    smart_refresh_pending: bool,
    play_counted: bool,
    /// Scrobbling (ListenBrainz / Last.fm) en su propio hilo.
    scrobbler: rustamp_tools::scrobble::Scrobbler,
    scrobble_view: rustamp_skin::theme::ScrobbleView,
    scrobble_gen: u64,
    /// Pista actual para el scrobble: (clave, inicio Unix, datos cuando se leyeron).
    scrobble_current: std::sync::Arc<std::sync::Mutex<Option<(String, u64, Option<rustamp_tools::scrobble::Track>)>>>,
    /// El menú de ordenar muestra el submenú "Smart playlist".
    smart_menu: bool,
    lyrics_scroll: u32,
    lyrics_content_h: u32,
    lyrics_view_h: u32,
    lyrics_confirm_save: bool,
    lyrics_actions: Vec<(crate::lyrics_view::Rect, crate::lyrics_view::LyricsAction)>,
    lyrics_slider: crate::lyrics_view::Rect,
    lyrics_line: Option<usize>,
    dirty_bpm_sync: bool,
    dirty_reverse: bool,
    dirty_mix: bool,
    settings_tab: usize,
    /// Paneles ocultados porque la ventana principal se minimizó (con su
    /// posición, para devolverlos al mismo sitio al restaurar).
    minimized_panels: Option<Vec<(WinKind, Option<PhysicalPosition<i32>>)>>,
    /// Repetición del botón de velocidad mientras se mantiene pulsado.
    speed_hold: Option<SpeedHold>,
    /// Tras un cambio de foco de la principal se vigila un rato si se
    /// minimizó/restauró (el estado del WM llega con algo de retraso).
    minimize_watch_until: Option<Instant>,
    /// Última sesión guardada en disco (para guardar solo si algo cambió).
    session_saved: Option<SessionState>,
    /// Próxima comprobación de cambios para el guardado automático.
    session_check_at: Instant,
    /// Ventanas visibles al cerrar la última vez (se abren al arrancar).
    restore_visible: Option<Vec<WinKind>>,
    /// Pista y posición a retomar (en pausa) al arrancar.
    resume_track: Option<(String, u64)>,
    /// Preset de EQ elegido por última vez.
    eq_preset: Option<String>,
    /// Progreso/cancelación de la acción de biblioteca en curso (Tools).
    tools_progress: Option<rustamp_tools::commands::Progress>,
    /// Progreso/cancelación del análisis de la playlist.
    batch_progress: Option<rustamp_tools::commands::Progress>,
    /// Presets de EQ guardados por el usuario.
    user_presets: rustamp_core::UserEqPresets,
    /// Menú desplegable de presets (ventana emergente).
    preset_popup: Option<PresetPopup>,
    cover_viewer: Option<CoverViewer>,
    pending_cover_open: bool,
    last_cover_click: Option<std::time::Instant>,
    /// Última copia guardada de config.toml / playlists.json (texto).
    config_saved_text: String,
    library_saved_text: String,
    /// User-resized playlist inner size (physical px), when set.
    playlist_custom_size: Option<PhysicalSize<u32>>,
    /// Overlay icons (context menu stars, etc.) — themed via tint, not unicode glyphs.
    icons: IconAtlas,
    /// Last playlist row click (for double-click to play).
    last_playlist_click: Option<(Instant, usize)>,
    /// Drag-reorder: absolute playlist index being dragged.
    playlist_drag_from: Option<usize>,
    /// Anchor for Shift+click range selection in the playlist.
    playlist_anchor: Option<usize>,
    /// Title-bar window drag with magnetic dock snap.
    window_drag: Option<WindowDrag>,
    /// Last known position per aux window kind (used to restore re-created windows;
    /// Wayland reports no outer position, so this is X11-only in practice).
    window_pos: HashMap<WinKind, PhysicalPosition<i32>>,
    /// Background scan after a folder is dropped onto the playlist.
    pending_drop_scan_rx: Option<Receiver<Vec<PathBuf>>>,
    // ── Estado de las ventanas de herramientas ───────────────────────────
    /// Velocidad de reproducción actual (1.0 = normal).
    playback_rate: f64,
    /// Reproducción hacia atrás activada.
    reverse_enabled: bool,
    /// Pitch bloqueado: la velocidad cambia el tempo pero no el tono.
    pitch_lock: bool,
    /// Mezcla (crossfade) activada.
    mix_enabled: bool,
    /// Duración elegida del crossfade (0–30 s), se conserva con la mezcla apagada.
    mix_ms: u32,
    /// Tooltip visible: (ventana, botón bajo el cursor).
    hover_tooltip: Option<(WinKind, SkinButton)>,
    /// Momento del último cambio de hover (para el retardo).
    hover_since: Instant,
    /// Normalización de volumen activada.
    normalize_enabled: bool,
    /// Objetivo de loudness para la normalización (LUFS).
    normalize_target_lufs: f64,
    normalize_album: bool,
    gapless: bool,
    /// Ganancia aplicada y su origen (Settings y Track Info).
    normalize_status: String,
    /// Etiquetas ReplayGain y álbum de la pista actual (hilo aparte).
    loudness_info: Option<(PathBuf, rustamp_tools::loudness::LoudnessInfo)>,
    loudness_rx: Option<std::sync::mpsc::Receiver<(PathBuf, rustamp_tools::loudness::LoudnessInfo)>>,
    transpose_semitones: f64,
    stretch_quality: u8,
    /// Último clic en una barra (doble clic = valor por defecto).
    last_slider_click: Option<(SliderDrag, std::time::Instant)>,
    /// Modo DJ (mezclas con beats alineados) y sus ajustes.
    dj_enabled: bool,
    dj_bars: u32,
    dj_bass_swap: bool,
    dj_cues: std::collections::BTreeMap<String, rustamp_core::dj::DjCue>,
    /// Estado de la próxima mezcla DJ (Settings → DJ, status).
    dj_status: String,
    /// Último plan enviado al motor.
    dj_last_plan: Option<rustamp_core::dj::DjPlan>,
    dj_last_check: std::time::Instant,
    /// La pista actual entró con una mezcla DJ: su velocidad la puso el
    /// motor (igualada a la saliente) y BPM Sync no la toca.
    dj_pending_hold: bool,
    dj_rate_hold: Option<PathBuf>,
    /// Sincronización por tempo activada.
    bpm_sync_enabled: bool,
    /// BPM objetivo de la sincronización.
    bpm_sync_target_bpm: f64,
    /// BPM medido de la pista actual (si se ha analizado).
    current_bpm: Option<f64>,
    /// LUFS medidos de la pista actual (si se ha analizado).
    current_lufs: Option<f64>,
    /// Análisis forense en curso.
    analysis_running: bool,
    /// Resultado del análisis en segundo plano (BPM, LUFS).
    analysis_result_rx: Option<Receiver<(PathBuf, Result<rustamp_tools::analysis::FullAnalysis, String>)>>,
    /// Pista que se está analizando y la que espera turno.
    analysis_path: Option<PathBuf>,
    analysis_queued: Option<PathBuf>,
    /// Caché de análisis en memoria (`analysis.json`).
    analysis_cache: rustamp_tools::cache::AnalysisCache,
    /// Análisis completo de la pista actual.
    current_full: Option<rustamp_tools::analysis::FullAnalysis>,
    /// Último error de análisis de la pista actual.
    analysis_error: Option<String>,
    /// Etiquetas y carátula de la pista actual (ventana Track Info).
    track_info: Option<crate::track_info::TrackInfo>,
    track_info_rx: Option<Receiver<crate::track_info::TrackInfo>>,
    /// Desplazamiento (px) de la ventana Track Info y su botón Analyze.
    info_scroll: u32,
    info_content_h: u32,
    info_actions: Vec<(crate::track_info::Rect, crate::track_info::InfoAction)>,
    /// Pistas de las franjas de la ventana DJ (0 = la que suena, 1 = la siguiente).
    dj_cue_paths: Vec<PathBuf>,
    /// Arrastre de un punto DJ: (franja, ¿entrada?, rectángulo).
    cue_drag: Option<(usize, bool, crate::track_info::Rect)>,
    /// Información online (MusicBrainz + Wikipedia) de la pista actual.
    online_enabled: bool,
    online_key: Option<String>,
    online_info: Option<rustamp_tools::online::OnlineInfo>,
    online_error: Option<String>,
    online_rx: Option<Receiver<(String, Result<rustamp_tools::online::OnlineInfo, String>)>>,
    /// Lectura de duraciones de la lista en segundo plano.
    duration_rx: Option<Receiver<Vec<(PathBuf, u64)>>>,
    duration_tried: std::collections::HashSet<PathBuf>,
    /// Cursor actual sobre la playlist (para no cambiarlo en cada movimiento).
    playlist_cursor: winit::window::CursorIcon,
    /// Análisis masivo de la playlist en curso.
    batch_analysis_running: bool,
    /// Progreso del análisis masivo (completadas, totales).
    batch_analysis_progress: (usize, usize),
    /// Resultado masivo de la playlist recibido del hilo de análisis.
    batch_analysis_rx: Option<Receiver<(usize, usize, Option<String>)>>,
    /// Carpeta sobre la que operan las acciones de la biblioteca (Tools).
    tools_root: PathBuf,
    /// Panel de herramientas (simular → confirmar → aplicar → deshacer).
    tools_panel: crate::tools_panel::ToolsPanel,
    /// Último orden aplicado a la playlist (clave, ascendente).
    playlist_sort: Option<(SortKey, bool)>,
    /// Orden anterior para "Undo last sort".
    sort_undo: Option<Vec<usize>>,
    /// Salida de la última acción de biblioteca ejecutada.
    tools_output: String,
    /// Acción de biblioteca en curso (hilo aparte).
    tools_running: bool,
    /// Resultado de la acción de biblioteca en curso.
    tools_result_rx: Option<Receiver<Result<String, String>>>,
    /// Descarga con spotdl en curso (archivos nuevos, fallidas).
    download_rx: Option<Receiver<Result<(Vec<PathBuf>, usize), String>>>,
    /// Carpeta elegida para las acciones de biblioteca.
    pending_tools_folder_rx: Option<Receiver<Option<PathBuf>>>,
    pending_cover_image_rx: Option<Receiver<Option<PathBuf>>>,
}

struct WindowDrag {
    kind: WinKind,
    /// Last snapped/applied outer position of the primary dragged window.
    last_pos: PhysicalPosition<i32>,
    /// Companions that should move with this window (Main drag of a docked cluster).
    group: Vec<(WinKind, i32, i32)>,
    /// Windows excluded from magnetic snap for the duration of this drag
    /// (the cluster that was docked at press — otherwise snap fights the drag).
    snap_exclude: Vec<WinKind>,
}

impl RustampApp {
    pub fn new(
        state: Arc<PlayerStateMachine>,
        audio: AudioEngineHandle,
        theme: Box<dyn Theme>,
        dev_rx: Option<Receiver<DevRequest>>,
    ) -> Self {
        let doublesize = state.config.read().doublesize;
        let mut app = Self {
            state,
            audio,
            theme,
            doublesize,
            spectrum: Vec::new(),
            modifiers: ModifiersState::default(),
            windows: Vec::new(),
            main_pos: PhysicalPosition::new(100, 100),
            surfaces: HashMap::new(),
            cursor: PhysicalPosition::new(0.0, 0.0),
            render_frame_counts: HashMap::new(),
            track_title: String::new(),
            status_message: "Add files or a folder to start".into(),
            playback_state: PlaybackState::Stopped,
            dialog: DialogService::spawn(),
            pending_files_rx: None,
            pending_folder_rx: None,
            pending_download_rx: None,
            pending_download_result_rx: None,
            pending_folder_scan_rx: None,
            pending_url_load_rx: None,
            pending_clipboard_rx: None,
            pending_dev: None,
            dev_rx,
            playlist_scroll: 0,
            slider_drag: None,
            playlist_overlay: PlaylistOverlay::None,
            last_paint: Instant::now() - Duration::from_secs(1),
            dirty_main: true,
            dirty_playlist: true,
            dirty_eq: true,
            dirty_settings: true,
            dirty_tools: true,
            dirty_speed: true,
            dirty_analysis: true,
            dirty_normalize: true,
            dirty_lyrics: true,
            dirty_dj: true,
            dj_actions: Vec::new(),
            dj_slider: (0, 0, 0, 0),
            dj_last_paint: std::time::Instant::now(),
            lyrics: None,
            lyrics_rx: None,
            lyrics_error: None,
            lyrics_online: false,
            lyrics_autosave: false,
            lyrics_analyze: false,
            lyrics_offsets: std::collections::BTreeMap::new(),
            play_stats: rustamp_core::stats::PlayStats::load_from(&rustamp_core::stats::PlayStats::path()),
            smart_facts: None,
            smart_facts_rx: None,
            smart_refresh_pending: true,
            play_counted: false,
            scrobbler: rustamp_tools::scrobble::Scrobbler::start(rustamp_core::config::AppConfig::config_dir()),
            scrobble_view: rustamp_skin::theme::ScrobbleView::default(),
            scrobble_gen: u64::MAX,
            scrobble_current: Default::default(),
            smart_menu: false,
            lyrics_scroll: 0,
            lyrics_content_h: 0,
            lyrics_view_h: 0,
            lyrics_confirm_save: false,
            lyrics_actions: Vec::new(),
            lyrics_slider: (0, 0, 0, 0),
            lyrics_line: None,
            dirty_bpm_sync: true,
            dirty_reverse: true,
            minimized_panels: None,
            speed_hold: None,
            minimize_watch_until: None,
            session_saved: None,
            session_check_at: Instant::now() + Duration::from_secs(5),
            restore_visible: None,
            resume_track: None,
            eq_preset: None,
            user_presets: rustamp_core::UserEqPresets::load(),
            tools_progress: None,
            batch_progress: None,
            preset_popup: None,
            cover_viewer: None,
            pending_cover_open: false,
            last_cover_click: None,
            config_saved_text: String::new(),
            library_saved_text: String::new(),
            dirty_mix: true,
            settings_tab: 0,
            playlist_custom_size: None,
            icons: IconAtlas::new(),
            last_playlist_click: None,
            playlist_drag_from: None,
            playlist_anchor: None,
            window_drag: None,
            window_pos: HashMap::new(),
            pending_drop_scan_rx: None,
            playback_rate: 1.0,
            reverse_enabled: false,
            pitch_lock: false,
            mix_enabled: false,
            mix_ms: 4000,
            hover_tooltip: None,
            hover_since: Instant::now(),
            normalize_enabled: false,
            normalize_target_lufs: -16.0,
            normalize_album: false,
            gapless: true,
            normalize_status: String::new(),
            loudness_info: None,
            loudness_rx: None,
            transpose_semitones: 0.0,
            stretch_quality: 1,
            last_slider_click: None,
            dj_enabled: false,
            dj_bars: 8,
            dj_bass_swap: true,
            dj_cues: std::collections::BTreeMap::new(),
            dj_status: String::new(),
            dj_last_plan: None,
            dj_last_check: std::time::Instant::now(),
            dj_pending_hold: false,
            dj_rate_hold: None,
            bpm_sync_enabled: false,
            bpm_sync_target_bpm: 128.0,
            current_bpm: None,
            current_lufs: None,
            analysis_running: false,
            analysis_result_rx: None,
            analysis_path: None,
            analysis_queued: None,
            analysis_cache: rustamp_tools::cache::AnalysisCache::load(),
            current_full: None,
            analysis_error: None,
            track_info: None,
            track_info_rx: None,
            info_scroll: 0,
            info_content_h: 0,
            info_actions: Vec::new(),
            dj_cue_paths: Vec::new(),
            cue_drag: None,
            online_enabled: true,
            online_key: None,
            online_info: None,
            online_error: None,
            online_rx: None,
            duration_rx: None,
            duration_tried: std::collections::HashSet::new(),
            playlist_cursor: winit::window::CursorIcon::Default,
            batch_analysis_running: false,
            batch_analysis_progress: (0, 0),
            batch_analysis_rx: None,
            tools_root: std::env::var("RUSTAMP_LIBRARY")
                .map(PathBuf::from)
                .unwrap_or_else(|_| {
                    dirs::audio_dir().unwrap_or_else(|| PathBuf::from("."))
                }),
            tools_panel: crate::tools_panel::ToolsPanel::new(
                std::env::var("RUSTAMP_LIBRARY")
                    .map(PathBuf::from)
                    .unwrap_or_else(|_| dirs::audio_dir().unwrap_or_else(|| PathBuf::from("."))),
            ),
            playlist_sort: None,
            sort_undo: None,
            tools_output: "Ready".into(),
            tools_running: false,
            tools_result_rx: None,
            download_rx: None,
            pending_tools_folder_rx: None,
            pending_cover_image_rx: None,
        };
        app.apply_session(SessionState::load());
        app.tools_panel.set_smart_saved(rustamp_core::smart::load_from(&rustamp_core::smart::store_path()));
        app
    }

    fn kind_key(kind: WinKind) -> &'static str {
        match kind {
            WinKind::Main => "main",
            WinKind::Playlist => "playlist",
            WinKind::Eq => "eq",
            WinKind::Settings => "settings",
            WinKind::Tools => "tools",
            WinKind::Speed => "speed",
            WinKind::Analysis => "analysis",
            WinKind::Reverse => "reverse",
            WinKind::Lyrics => "lyrics",
            WinKind::Dj => "dj",
        }
    }

    const ALL_KINDS: [WinKind; 10] = [
        WinKind::Main,
        WinKind::Playlist,
        WinKind::Eq,
        WinKind::Settings,
        WinKind::Tools,
        WinKind::Speed,
        WinKind::Analysis,
        WinKind::Reverse,
        WinKind::Lyrics,
        WinKind::Dj,
    ];

    fn location_key(location: &MediaLocation) -> String {
        match location {
            MediaLocation::Local(path) => path.to_string_lossy().into_owned(),
            MediaLocation::Remote(url) => url.clone(),
            MediaLocation::Cue(t) => format!("{}#{}", t.sheet.to_string_lossy(), t.number),
        }
    }

    /// Restaura la sesión anterior: modos, EQ, velocidad, ventanas y pista.
    /// La reversa no se restaura (arranca siempre hacia delante).
    fn apply_session(&mut self, session: SessionState) {
        self.playback_rate = session.playback_rate;
        self.pitch_lock = session.pitch_lock;
        self.mix_enabled = session.mix_enabled;
        self.mix_ms = session.crossfade_ms;
        self.online_enabled = session.online_info;
        self.lyrics_online = session.lyrics_online;
        self.lyrics_autosave = session.lyrics_autosave;
        self.lyrics_analyze = session.lyrics_analyze;
        self.lyrics_offsets = session.lyrics_offsets.clone();
        if self.mix_ms == 0 {
            self.mix_enabled = false;
        }
        self.normalize_enabled = session.normalize_enabled;
        self.normalize_target_lufs = session.normalize_target_lufs;
        self.normalize_album = session.normalize_album;
        self.gapless = session.gapless;
        self.state.config.write().gapless = session.gapless;
        self.transpose_semitones = session.transpose_semitones;
        self.stretch_quality = session.stretch_quality;
        self.bpm_sync_enabled = session.bpm_sync_enabled;
        self.bpm_sync_target_bpm = session.bpm_sync_target_bpm;
        self.dj_enabled = session.dj_enabled;
        self.dj_bars = session.dj_bars;
        self.dj_bass_swap = session.dj_bass_swap;
        self.dj_cues = session.dj_cues.clone();
        self.settings_tab = session.settings_tab;
        self.eq_preset = session.eq_preset.clone();
        *self.state.repeat.write() = session.repeat;
        *self.state.time_display.write() = session.time_display;
        *self.state.favorites_filter.write() = session.favorites_filter;
        let mut eq = session.equalizer;
        eq.crossfade_ms = self.state.config.read().crossfade_ms;
        *self.state.equalizer.write() = eq;

        // Motor: velocidad, pitch, mezcla y repetición.
        self.audio.send(PlayerCommand::SetPitchLock(self.pitch_lock));
        self.audio.send(PlayerCommand::SetStretchQuality(self.stretch_quality));
        self.audio.send(PlayerCommand::SetTranspose(self.transpose_semitones as f32));
        self.audio.send(PlayerCommand::SetPlaybackRate(self.playback_rate));
        self.audio.send(PlayerCommand::SetRepeat(session.repeat));
        let crossfade = if self.mix_enabled { self.mix_ms } else { 0 };
        self.audio.send(PlayerCommand::SetEqualizer(eq));
        self.audio.send(PlayerCommand::SetCrossfadeMs(crossfade));

        if !session.windows.is_empty() {
            let mut visible = Vec::new();
            for kind in Self::ALL_KINDS {
                let Some(w) = session.windows.get(Self::kind_key(kind)) else { continue };
                let pos = PhysicalPosition::new(w.x, w.y);
                if kind == WinKind::Main {
                    self.main_pos = pos;
                } else {
                    self.window_pos.insert(kind, pos);
                    if w.visible {
                        visible.push(kind);
                    }
                }
                if kind == WinKind::Playlist {
                    if let (Some(width), Some(height)) = (w.width, w.height) {
                        self.playlist_custom_size = Some(PhysicalSize::new(width, height));
                    }
                }
            }
            self.restore_visible = Some(visible);
        }
        self.resume_track = session.track.clone().map(|t| (t, session.position_ms));
        self.session_saved = Some(session);
        self.config_saved_text = toml::to_string(&*self.state.config.read()).unwrap_or_default();
        self.library_saved_text = serde_json::to_string(&*self.state.playlist.read()).unwrap_or_default();
    }

    /// Foto del estado actual para `session.json`.
    fn session_snapshot(&self) -> SessionState {
        let mut windows = std::collections::BTreeMap::new();
        for kind in Self::ALL_KINDS {
            let open = self.windows.iter().find(|(_, ws)| ws.kind == kind);
            let pos = match open {
                Some((window, _)) => window.outer_position().ok(),
                None => None,
            }
            .or_else(|| {
                if kind == WinKind::Main {
                    Some(self.main_pos)
                } else {
                    self.window_pos.get(&kind).copied()
                }
            });
            let Some(pos) = pos else { continue };
            // Solo si el usuario cambió el tamaño (distinto del del tema).
            let size = if kind == WinKind::Playlist {
                let (tw, th) =
                    self.theme.window_size(Self::to_window_kind(kind), self.scale());
                self.playlist_custom_size.filter(|s| (s.width, s.height) != (tw, th))
            } else {
                None
            };
            windows.insert(
                Self::kind_key(kind).to_string(),
                WindowState {
                    x: pos.x,
                    y: pos.y,
                    visible: open.is_some_and(|(_, ws)| ws.visible),
                    width: size.map(|s| s.width),
                    height: size.map(|s| s.height),
                },
            );
        }
        let track = self.state.current_location.read().as_ref().map(Self::location_key);
        let position_ms = if track.is_some() && self.playback_state != PlaybackState::Stopped {
            *self.state.position_ms.read()
        } else {
            0
        };
        SessionState {
            playback_rate: self.playback_rate,
            pitch_lock: self.pitch_lock,
            repeat: *self.state.repeat.read(),
            time_display: *self.state.time_display.read(),
            mix_enabled: self.mix_enabled,
            crossfade_ms: self.mix_ms,
            online_info: self.online_enabled,
            lyrics_online: self.lyrics_online,
            lyrics_autosave: self.lyrics_autosave,
            lyrics_analyze: self.lyrics_analyze,
            lyrics_offsets: self.lyrics_offsets.clone(),
            normalize_enabled: self.normalize_enabled,
            normalize_target_lufs: self.normalize_target_lufs,
            normalize_album: self.normalize_album,
            gapless: self.gapless,
            transpose_semitones: self.transpose_semitones,
            stretch_quality: self.stretch_quality,
            bpm_sync_enabled: self.bpm_sync_enabled,
            bpm_sync_target_bpm: self.bpm_sync_target_bpm,
            dj_enabled: self.dj_enabled,
            dj_bars: self.dj_bars,
            dj_bass_swap: self.dj_bass_swap,
            dj_cues: self.dj_cues.clone(),
            favorites_filter: *self.state.favorites_filter.read(),
            equalizer: *self.state.equalizer.read(),
            eq_preset: self.eq_preset.clone(),
            settings_tab: self.settings_tab,
            windows,
            track,
            position_ms,
        }
    }

    /// Guarda sesión, config y playlists si cambiaron (o siempre con `force`).
    fn save_session(&mut self, force: bool) {
        let snap = self.session_snapshot();
        if force || self.session_saved.as_ref() != Some(&snap) {
            if let Err(err) = snap.save() {
                tracing::warn!(target: "rustamp_ui", error = %err, "failed to save session");
            }
            self.session_saved = Some(snap);
        }
        let cfg_text = toml::to_string(&*self.state.config.read()).unwrap_or_default();
        if force || cfg_text != self.config_saved_text {
            self.persist_config();
            self.config_saved_text = cfg_text;
        }
        let lib_text = serde_json::to_string(&*self.state.playlist.read()).unwrap_or_default();
        if force || lib_text != self.library_saved_text {
            self.state.persist_library();
            self.library_saved_text = lib_text;
        }
    }

    /// Guardado automático cada pocos segundos (por si la app se cierra mal).
    fn autosave_session(&mut self) {
        if Instant::now() < self.session_check_at {
            return;
        }
        self.session_check_at = Instant::now() + Duration::from_secs(3);
        self.save_session(false);
    }

    /// Lleva las ventanas que quedaron fuera de las pantallas actuales
    /// (monitor desconectado) a un sitio visible.
    fn clamp_saved_positions(&mut self, event_loop: &ActiveEventLoop) {
        let monitors: Vec<(i32, i32, u32, u32)> = event_loop
            .available_monitors()
            .map(|m| {
                let p = m.position();
                let s = m.size();
                (p.x, p.y, s.width, s.height)
            })
            .collect();
        let size = self.window_size(WinKind::Main);
        let (x, y) = rustamp_core::clamp_to_monitors(
            self.main_pos.x,
            self.main_pos.y,
            size.width,
            size.height,
            &monitors,
        );
        let (dx, dy) = (x - self.main_pos.x, y - self.main_pos.y);
        self.main_pos = PhysicalPosition::new(x, y);
        let kinds: Vec<WinKind> = self.window_pos.keys().copied().collect();
        for kind in kinds {
            let size = self.window_size(kind);
            let pos = self.window_pos[&kind];
            let fixed =
                rustamp_core::clamp_to_monitors(pos.x, pos.y, size.width, size.height, &monitors);
            if fixed != (pos.x, pos.y) {
                // Fuera de pantalla: se mueve igual que la principal (así la
                // columna acoplada llega entera) y luego se ajusta.
                let (x, y) = rustamp_core::clamp_to_monitors(
                    pos.x + dx,
                    pos.y + dy,
                    size.width,
                    size.height,
                    &monitors,
                );
                self.window_pos.insert(kind, PhysicalPosition::new(x, y));
            }
        }
    }

    /// Retoma la pista de la sesión anterior en pausa, si sigue en la lista.
    fn resume_last_track(&mut self) {
        let Some((key, ms)) = self.resume_track.take() else { return };
        let location = {
            let mut pl = self.state.playlist.write();
            let found = pl
                .entries()
                .iter()
                .position(|e| Self::location_key(&e.location) == key);
            match found {
                Some(index) => {
                    pl.set_current(index);
                    // Aleatorio: seguir con todas las demás desde aquí.
                    pl.shuffle_from(index);
                    pl.entries().get(index).map(|e| e.location.clone())
                }
                None => None,
            }
        };
        if let Some(location) = location {
            self.audio.send(PlayerCommand::CueTrack(location, ms));
            self.status_message = "Sesión restaurada (en pausa)".into();
        }
    }

    fn mark_all_dirty(&mut self) {
        self.dirty_main = true;
        self.dirty_playlist = true;
        self.dirty_eq = true;
        self.dirty_settings = true;
        self.dirty_tools = true;
        self.dirty_speed = true;
        self.dirty_analysis = true;
        self.dirty_normalize = true;
        self.dirty_bpm_sync = true;
        self.dirty_reverse = true;
        self.dirty_mix = true;
        for (window, ws) in &self.windows {
            if ws.visible {
                window.request_redraw();
            }
        }
    }

    /// True when the UI must keep waking even without OS input.
    /// Without this, winit defaults to `ControlFlow::Wait` and freezes seek/spectrum
    /// plus makes playlist/EQ feel laggy until the mouse moves.
    fn needs_ui_tick(&self) -> bool {
        self.playback_state == PlaybackState::Playing
            || self.minimize_watch_until.is_some_and(|t| Instant::now() < t)
            || self.speed_hold.is_some()
            || !matches!(self.playlist_overlay, PlaylistOverlay::None)
            || self.slider_drag.is_some()
            || self.playlist_drag_from.is_some()
            || self.window_drag.is_some()
            || self.pending_files_rx.is_some()
            || self.pending_folder_rx.is_some()
            || self.pending_download_rx.is_some()
            || self.pending_download_result_rx.is_some()
            || self.download_rx.is_some()
            || self.pending_folder_scan_rx.is_some()
            || self.pending_drop_scan_rx.is_some()
            || self.pending_url_load_rx.is_some()
            || self.pending_clipboard_rx.is_some()
            || self.analysis_result_rx.is_some()
            || self.track_info_rx.is_some()
            || self.tools_result_rx.is_some()
            || self.tools_panel.busy()
            || self.batch_analysis_rx.is_some()
            || self.pending_tools_folder_rx.is_some()
            || self.pending_cover_image_rx.is_some()
            || self.pending_dev.is_some()
            || self.dev_rx.is_some()
    }

    fn request_quit(&mut self, event_loop: &ActiveEventLoop) {
        self.save_session(true);
        // Shutdown + join owned by AudioEngineHandle::Drop after the loop returns.
        event_loop.exit();
    }

    fn handle_ui_action(&mut self, event_loop: &ActiveEventLoop, action: UiAction) {
        match action {
            UiAction::OpenUrlDialog => {
                self.show_window(WinKind::Playlist, event_loop);
                self.open_url_dialog();
                self.dirty_playlist = true;
                self.dirty_main = true;
            }
            UiAction::OpenFiles => self.open_audio_files(),
            UiAction::OpenFolder => self.open_audio_folder(),
            UiAction::Quit => self.request_quit(event_loop),
            UiAction::HotkeyPlay => self.audio.send(PlayerCommand::Play),
            UiAction::HotkeyPause => self.audio.send(PlayerCommand::Pause),
            UiAction::HotkeyStop => self.audio.send(PlayerCommand::Stop),
            UiAction::HotkeyPlayPause => {
                if self.playback_state == PlaybackState::Playing {
                    self.audio.send(PlayerCommand::Pause);
                } else {
                    self.audio.send(PlayerCommand::Play);
                }
            }
            UiAction::HotkeyNext => self.audio.send(PlayerCommand::Next),
            UiAction::HotkeyPrevious => self.audio.send(PlayerCommand::Previous),
        }
    }

    /// Request redraw only for dirty, visible windows (single paint path: RedrawRequested).
    fn kind_dirty(&self, kind: WinKind) -> bool {
        match kind {
            WinKind::Main => self.dirty_main,
            WinKind::Playlist => self.dirty_playlist,
            WinKind::Eq => self.dirty_eq,
            WinKind::Settings => self.dirty_settings,
            WinKind::Tools => self.dirty_tools,
            WinKind::Speed => self.dirty_speed,
            WinKind::Analysis => self.dirty_analysis,
            WinKind::Reverse => self.dirty_reverse,
            WinKind::Lyrics => self.dirty_lyrics,
            WinKind::Dj => self.dirty_dj,
        }
    }

    fn request_dirty_redraws(&self) {
        for (window, ws) in &self.windows {
            if ws.visible && self.kind_dirty(ws.kind) {
                window.request_redraw();
            }
        }
    }

    /// Layout scale in hundredths (100% appearance → 150).
    fn ui_scale(&self) -> u32 {
        let cfg = self.state.config.read();
        let percent = AppConfig::clamp_ui_scale_percent(cfg.ui_scale_percent);
        let base = AppConfig::render_scale_x100(percent);
        if self.doublesize {
            base.saturating_mul(2)
        } else {
            base
        }
    }

    fn ui_scale_percent(&self) -> u32 {
        AppConfig::clamp_ui_scale_percent(self.state.config.read().ui_scale_percent)
    }

    fn win_kind_name(kind: WinKind) -> &'static str {
        match kind {
            WinKind::Main => "Main",
            WinKind::Playlist => "Playlist",
            WinKind::Eq => "Eq",
            WinKind::Settings => "Settings",
            WinKind::Tools => "Tools",
            WinKind::Speed => "Speed",
            WinKind::Analysis => "Analysis",
            WinKind::Reverse => "Reverse",
            WinKind::Lyrics => "Lyrics",
            WinKind::Dj => "DJ",
        }
    }

    fn scale(&self) -> u32 {
        self.ui_scale()
    }

    fn to_window_kind(kind: WinKind) -> WindowKind {
        match kind {
            WinKind::Main => WindowKind::Main,
            WinKind::Playlist => WindowKind::Playlist,
            WinKind::Eq => WindowKind::Eq,
            WinKind::Settings => WindowKind::Settings,
            WinKind::Tools => WindowKind::Tools,
            WinKind::Speed => WindowKind::Speed,
            WinKind::Analysis => WindowKind::Analysis,
            WinKind::Reverse => WindowKind::Reverse,
            WinKind::Lyrics => WindowKind::Lyrics,
            WinKind::Dj => WindowKind::Dj,
        }
    }

    fn window_size(&self, kind: WinKind) -> PhysicalSize<u32> {
        if kind == WinKind::Playlist {
            if let Some(size) = self.playlist_custom_size {
                return size;
            }
        }
        let (w, h) = self.theme.window_size(Self::to_window_kind(kind), self.scale());
        PhysicalSize::new(w, h)
    }

    fn persist_config(&self) {
        let cfg = self.state.config.read().clone();
        if let Err(err) = cfg.save() {
            tracing::warn!(target: "rustamp_ui", error = %err, "failed to save config");
        }
    }

    fn playlist_surface_size(&self) -> PhysicalSize<u32> {
        self.window_size(WinKind::Playlist)
    }

    fn playlist_visible_count(&self) -> usize {
        let size = self.playlist_surface_size();
        self.theme
            .playlist_visible_rows_for_height(size.height, self.scale())
    }

    fn resize_surface(
        surface: &mut Surface<Arc<Window>, Arc<Window>>,
        size: PhysicalSize<u32>,
        context: &str,
    ) -> bool {
        if size.width == 0 || size.height == 0 {
            tracing::warn!(
                target: "rustamp_ui",
                context,
                width = size.width,
                height = size.height,
                "softbuffer resize skipped: zero dimension"
            );
            return false;
        }
        let Some(width) = NonZeroU32::new(size.width) else {
            tracing::warn!(target: "rustamp_ui", context, width = size.width, "invalid width");
            return false;
        };
        let Some(height) = NonZeroU32::new(size.height) else {
            tracing::warn!(target: "rustamp_ui", context, height = size.height, "invalid height");
            return false;
        };
        match surface.resize(width, height) {
            Ok(()) => {
                tracing::trace!(
                    target: "rustamp_ui",
                    context,
                    width = size.width,
                    height = size.height,
                    "softbuffer surface resized"
                );
                true
            }
            Err(err) => {
                tracing::error!(
                    target: "rustamp_ui",
                    context,
                    width = size.width,
                    height = size.height,
                    error = %err,
                    "softbuffer surface resize failed"
                );
                false
            }
        }
    }

    fn window_icon() -> Option<Icon> {
        match rustamp_skin::app_icon_rgba() {
            Ok((rgba, w, h)) => Icon::from_rgba(rgba, w, h)
                .map_err(|e| {
                    tracing::warn!(target: "rustamp_ui", error = %e, "invalid app icon rgba")
                })
                .ok(),
            Err(e) => {
                tracing::warn!(target: "rustamp_ui", error = %e, "failed to load app icon");
                None
            }
        }
    }

    fn create_windows(&mut self, event_loop: &ActiveEventLoop) {
        // Aux windows are created here once; afterwards they are destroyed on
        // hide and re-created on show (see `toggle_window`/`destroy_window`).
        // Wayland cannot hide a window (`set_visible` is a no-op there), so
        // hiding must mean destroying the window.
        self.clamp_saved_positions(event_loop);
        let kinds = match self.restore_visible.take() {
            Some(visible) => std::iter::once(WinKind::Main).chain(visible).collect(),
            None => vec![WinKind::Main, WinKind::Playlist, WinKind::Eq],
        };
        for kind in kinds {
            self.create_window(kind, event_loop);
        }
    }

    /// Atributos para que una ventana secundaria no tenga entrada propia en la
    /// barra de tareas. En X11 se marca como ventana de utilidad
    /// (`_NET_WM_WINDOW_TYPE_UTILITY`): GNOME/KDE no la listan en el dock ni en
    /// Alt+Tab. En Windows, `WS_EX_TOOLWINDOW` vía `with_skip_taskbar`. En
    /// macOS el Dock ya muestra un solo icono por aplicación.
    fn main_window(&self) -> Option<Arc<Window>> {
        self.windows
            .iter()
            .find(|(_, ws)| ws.kind == WinKind::Main)
            .map(|(w, _)| Arc::clone(w))
    }

    fn secondary_window_attrs(
        attrs: winit::window::WindowAttributes,
    ) -> winit::window::WindowAttributes {
        #[cfg(target_os = "linux")]
        let attrs = {
            use winit::platform::x11::WindowType;
            attrs.with_x11_window_type(vec![WindowType::Utility])
        };
        #[cfg(target_os = "windows")]
        let attrs = {
            use winit::platform::windows::WindowAttributesExtWindows;
            attrs.with_skip_taskbar(true)
        };
        attrs
    }

    fn create_window(&mut self, kind: WinKind, event_loop: &ActiveEventLoop) {
        if self.windows.iter().any(|(_, ws)| ws.kind == kind) {
            return;
        }

        let app_icon = Self::window_icon();
        let size = self.window_size(kind);
        let scale = self.scale().max(1);
        let mut attrs = Window::default_attributes()
            .with_title("RustAMP")
            .with_decorations(false)
            .with_resizable(kind == WinKind::Playlist)
            .with_inner_size(LogicalSize::new(size.width, size.height))
            .with_position(self.main_pos)
            .with_window_icon(app_icon.clone());
        // All RustAMP windows share WM_CLASS / Wayland app_id so the
        // desktop groups them as a single app (one entry in Alt+Tab / dock).
        #[cfg(target_os = "linux")]
        {
            attrs = attrs.with_name("rustamp", "RustAMP");
        }
        // Como en los reproductores clásicos: solo la ventana principal aparece en la barra de
        // tareas / Alt+Tab; los paneles (EQ, playlist, ajustes…) no.
        if kind != WinKind::Main {
            attrs = Self::secondary_window_attrs(attrs);
        }
        if kind == WinKind::Playlist {
            attrs = attrs.with_min_inner_size(LogicalSize::new(
                MIN_PL_W.saturating_mul(scale) / 100,
                MIN_PL_H.saturating_mul(scale) / 100,
            ));
        }
        // Re-creating an aux window: restore its last known position (X11 only;
        // Wayland reports no outer position and ignores with_position).
        if let Some(pos) = self.window_pos.get(&kind).copied() {
            attrs = attrs.with_position(pos);
        }
        // Windows: los paneles son "propiedad" de la principal, así que suben
        // con ella al volver a la app (y se ocultan si se minimiza).
        #[cfg(target_os = "windows")]
        if kind != WinKind::Main {
            use winit::platform::windows::WindowAttributesExtWindows;
            use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            let raw = self
                .main_window()
                .and_then(|w| w.window_handle().ok().map(|h| h.as_raw()));
            if let Some(RawWindowHandle::Win32(h)) = raw {
                attrs = attrs.with_owner_window(h.hwnd.get());
            }
        }
        let window = Arc::new(event_loop.create_window(attrs).expect("create window"));
        #[cfg(target_os = "linux")]
        if kind != WinKind::Main {
            if let Some(main) = self.main_window() {
                crate::x11_group::set_transient_for(&window, &main);
            }
        }

        // Classic stack: Main on top, EQ under it, Playlist under EQ.
        if kind != WinKind::Main && !self.window_pos.contains_key(&kind) {
            let main = self.window_size(WinKind::Main);
            let eq = self.window_size(WinKind::Eq);
            let offset = match kind {
                WinKind::Eq => (0, main.height as i32),
                WinKind::Playlist => (0, main.height as i32 + eq.height as i32),
                WinKind::Settings => (main.width as i32 / 4, main.height as i32 + 16),
                WinKind::Tools => (main.width as i32 / 2, main.height as i32 + 16),
                WinKind::Speed => (main.width as i32 / 3, main.height as i32 + 32),
                WinKind::Analysis => (main.width as i32 / 2, main.height as i32 + 32),
                WinKind::Lyrics => (main.width as i32, 0),
                WinKind::Dj => (main.width as i32, main.height as i32),
                WinKind::Reverse => (main.width as i32 / 5, main.height as i32 + 64),
                WinKind::Main => (0, 0),
            };
            let _ = window.set_outer_position(PhysicalPosition::new(
                self.main_pos.x + offset.0,
                self.main_pos.y + offset.1,
            ));
        }

        let context = Context::new(window.clone()).expect("softbuffer context");
        let mut surface = Surface::new(&context, window.clone()).expect("softbuffer surface");
        let inner = window.inner_size();
        let scale = window.scale_factor();
        tracing::info!(
            target: "rustamp_ui",
            window = Self::win_kind_name(kind),
            window_id = ?window.id(),
            requested = ?size,
            inner = ?inner,
            scale_factor = scale,
            "created window"
        );
        if !Self::resize_surface(&mut surface, inner, "create_windows") {
            tracing::error!(
                target: "rustamp_ui",
                window = Self::win_kind_name(kind),
                "initial softbuffer resize failed"
            );
        }

        self.surfaces.insert(
            window.id(),
            WindowSurface {
                window: window.clone(),
                _context: context,
                surface,
            },
        );

        window.set_visible(true);
        self.windows.push((
            window,
            WinState {
                kind,
                visible: true,
                windowshade: false,
            },
        ));
        match kind {
            WinKind::Main => self.dirty_main = true,
            WinKind::Playlist => self.dirty_playlist = true,
            WinKind::Eq => self.dirty_eq = true,
            WinKind::Settings => self.dirty_settings = true,
            WinKind::Tools => self.dirty_tools = true,
            WinKind::Speed => self.dirty_speed = true,
            WinKind::Analysis => self.dirty_analysis = true,
            WinKind::Reverse => self.dirty_reverse = true,
            WinKind::Lyrics => self.dirty_lyrics = true,
            WinKind::Dj => self.dirty_dj = true,
        }
        // Honor persisted windowshade on the main window.
        if kind == WinKind::Main && self.state.config.read().windowshade {
            self.set_main_windowshade(true);
        }
    }

    /// Como en los reproductores clásicos: al minimizar la ventana principal se ocultan también los
    /// paneles abiertos (EQ, playlist…) y al restaurarla vuelven a su sitio.
    /// Los paneles no tienen icono propio en la barra de tareas, así que sin
    /// esto quedarían sueltos en pantalla.
    fn sync_panels_with_main_minimized(&mut self) {
        let main_minimized = self
            .windows
            .iter()
            .find(|(_, ws)| ws.kind == WinKind::Main)
            .and_then(|(window, ws)| ws.visible.then(|| window.is_minimized()).flatten())
            .unwrap_or(false);
        match (main_minimized, self.minimized_panels.is_some()) {
            (true, false) => {
                let mut hidden = Vec::new();
                for (window, ws) in &self.windows {
                    if ws.kind != WinKind::Main && ws.visible {
                        hidden.push((ws.kind, window.outer_position().ok()));
                        window.set_visible(false);
                    }
                }
                tracing::debug!(target: "rustamp_ui", panels = hidden.len(), "main minimized: hiding panels");
                self.minimized_panels = Some(hidden);
            }
            (false, true) => {
                let hidden = self.minimized_panels.take().unwrap_or_default();
                for (kind, pos) in hidden {
                    if let Some((window, ws)) =
                        self.windows.iter().find(|(_, ws)| ws.kind == kind)
                    {
                        if ws.visible {
                            window.set_visible(true);
                            if let Some(pos) = pos {
                                window.set_outer_position(pos);
                            }
                        }
                    }
                }
                tracing::debug!(target: "rustamp_ui", "main restored: showing panels");
                self.dirty_main = true;
                self.dirty_eq = true;
                self.dirty_playlist = true;
            }
            _ => {}
        }
    }

    /// Destroy an aux window entirely (Wayland cannot hide windows).
    /// The main window can never be destroyed this way.
    fn destroy_window(&mut self, kind: WinKind) {
        if kind == WinKind::Main {
            return;
        }
        let pos: Option<PhysicalPosition<i32>> = self
            .windows
            .iter()
            .find(|(_, ws)| ws.kind == kind)
            .and_then(|(window, _)| window.outer_position().ok());
        if let Some(pos) = pos {
            self.window_pos.insert(kind, pos);
        }
        let ids: Vec<WindowId> = self
            .windows
            .iter()
            .filter(|(_, ws)| ws.kind == kind)
            .map(|(window, _)| window.id())
            .collect();
        for id in ids {
            self.surfaces.remove(&id);
            self.windows.retain(|(window, _)| window.id() != id);
        }
        tracing::debug!(
            target: "rustamp_ui",
            window = Self::win_kind_name(kind),
            "window destroyed"
        );
        // El botón del dock cambia de estado (abierto/cerrado): hay que repintar.
        self.dirty_main = true;
    }

    fn show_window(&mut self, kind: WinKind, event_loop: &ActiveEventLoop) {
        self.create_window(kind, event_loop);
        match kind {
            WinKind::Playlist => self.dirty_playlist = true,
            WinKind::Eq => self.dirty_eq = true,
            WinKind::Settings => self.dirty_settings = true,
            WinKind::Tools => self.dirty_tools = true,
            WinKind::Speed => self.dirty_speed = true,
            WinKind::Analysis => self.dirty_analysis = true,
            WinKind::Reverse => self.dirty_reverse = true,
            WinKind::Lyrics => self.dirty_lyrics = true,
            WinKind::Dj => self.dirty_dj = true,
            _ => {}
        }
        if let Some((window, ws)) = self.windows.iter_mut().find(|(_, ws)| ws.kind == kind) {
            ws.visible = true;
            window.set_visible(true);
            window.focus_window();
        }
        // El botón del dock se marca como activo.
        self.dirty_main = true;
    }

    fn toggle_window(&mut self, kind: WinKind, event_loop: &ActiveEventLoop) {
        // El botón del dock refleja si la ventana está abierta: hay que
        // repintar la ventana principal en ambos sentidos.
        self.dirty_main = true;
        if kind == WinKind::Main {
            // Main can't be destroyed (owns audio + UI state): classic hide/show.
            for (window, ws) in &mut self.windows {
                if ws.kind == WinKind::Main {
                    ws.visible = !ws.visible;
                    window.set_visible(ws.visible);
                }
            }
            return;
        }
        if self.windows.iter().any(|(_, ws)| ws.kind == kind) {
            self.destroy_window(kind);
        } else {
            self.show_window(kind, event_loop);
        }
    }

    /// Resize the main window to only its title bar (classic windowshade) or back.
    fn set_main_windowshade(&mut self, shaded: bool) {
        let scale = self.scale().max(1);
        let (width, full_height) = {
            let size = self.window_size(WinKind::Main);
            (size.width, size.height)
        };
        let height = if shaded {
            ((TITLE_BAR_H + SHADED_TRANSPORT_H).saturating_mul(scale) / 100).max(1)
        } else {
            full_height
        };
        for (window, ws) in &mut self.windows {
            if ws.kind == WinKind::Main {
                ws.windowshade = shaded;
                // The main window is locked to its size (min == max), so a
                // resize would be clamped by the compositor. Clear the hints,
                // resize, then re-lock to exactly the target size.
                window.set_min_inner_size::<LogicalSize<u32>>(None);
                window.set_max_inner_size::<LogicalSize<u32>>(None);
                let _ = window.request_inner_size(LogicalSize::new(width, height));
                window.set_min_inner_size(Some(LogicalSize::new(width, height)));
                window.set_max_inner_size(Some(LogicalSize::new(width, height)));
            }
        }
        self.state.config.write().windowshade = shaded;
        self.persist_config();
        self.dirty_main = true;
    }

    fn toggle_windowshade(&mut self) {
        let shaded = self
            .windows
            .iter()
            .find(|(_, ws)| ws.kind == WinKind::Main)
            .map(|(_, ws)| ws.windowshade)
            .unwrap_or(false);
        self.set_main_windowshade(!shaded);
    }

    fn paint_window(&mut self, kind: WinKind, size: PhysicalSize<u32>, detailed: bool) -> rustamp_skin::RgbaImage {
        let scale = self.scale();
        let pos = *self.state.position_ms.read();
        let dur = *self.state.duration_ms.read();
        let time_mode = *self.state.time_display.read();
        let time_text = match time_mode {
            TimeDisplayMode::Elapsed => {
                if dur > 0 {
                    format!("{}/{}", format_time_ms(pos), format_time_ms(dur))
                } else {
                    format_time_ms(pos)
                }
            }
            TimeDisplayMode::Remaining => {
                if dur > pos {
                    format!("-{}", format_time_ms(dur - pos))
                } else {
                    "-0:00".into()
                }
            }
            TimeDisplayMode::Total => format_time_ms(dur),
        };

        let (volume, balance, ui_scale_setting, theme_name) = {
            let cfg = self.state.config.read();
            (
                cfg.volume,
                cfg.balance,
                AppConfig::clamp_ui_scale_percent(cfg.ui_scale_percent),
                cfg.theme.clone(),
            )
        };
        let shuffle = self.state.playlist.read().shuffle();
        let repeat = *self.state.repeat.read();
        let equalizer = self.state.equalizer.read().clone();
        let favorites_filter = *self.state.favorites_filter.read();
        let pl = self.state.playlist.read();
        let current = pl.current_index();
        let visible_indices = pl.visible_indices(favorites_filter);
        let playlist_len = visible_indices.len();
        let visible = if kind == WinKind::Playlist {
            self.theme
                .playlist_visible_rows_for_height(size.height, scale)
        } else {
            self.playlist_visible_count()
        };
        let max_scroll = playlist_len.saturating_sub(visible);
        let scroll = self.playlist_scroll.min(max_scroll);
        let mut rows = Vec::new();
        for vis in 0..visible {
            if let Some(&index) = visible_indices.get(scroll + vis) {
                if let Some(entry) = pl.entries().get(index) {
                    rows.push(PlaylistRowView {
                        index,
                        title: entry.display_title().to_string(),
                        selected: entry.selected,
                        playing: Some(index) == current,
                        favorite: entry.favorite,
                        extra: if kind == WinKind::Playlist {
                            // Una pista CUE es parte de un archivo grande: su
                            // análisis sería el del disco entero.
                            let path = entry.location.as_path().filter(|_| entry.location.as_cue().is_none());
                            let cached = path.and_then(|p| self.analysis_cache.get(p));
                            let tempo = cached.and_then(|e| {
                                let bpm = e.full.as_ref().and_then(|f| f.bpm).or(e.bpm.map(f64::from))?;
                                let key = e.full.as_ref().and_then(|f| f.camelot.clone());
                                Some(match key {
                                    Some(k) => format!("{bpm:.0} · {k}"),
                                    None => format!("{bpm:.0}"),
                                })
                            });
                            let ms = entry.duration_ms.or_else(|| {
                                cached.and_then(|e| e.full.as_ref()).map(|f| (f.duration_s * 1000.0) as u64)
                            });
                            let time = ms.filter(|&ms| ms > 0).map(format_track_len);
                            match (tempo, time) {
                                (Some(a), Some(b)) => Some(format!("{a}   {b}")),
                                (a, b) => a.or(b),
                            }
                        } else {
                            None
                        },
                    });
                }
            }
        }
        drop(pl);
        let active_playlist_name = self.state.library.read().active_name().to_string();
        // En la ventana principal, el título lleva BPM y tonalidad si se analizó.
        let display_title = match (&self.current_full, kind == WinKind::Main) {
            (Some(full), true) if !self.track_title.is_empty() => {
                let mut extra = Vec::new();
                if let Some(bpm) = full.bpm {
                    extra.push(format!("{bpm:.0} BPM"));
                }
                if let Some(cam) = &full.camelot {
                    extra.push(cam.clone());
                }
                if extra.is_empty() {
                    self.track_title.clone()
                } else {
                    format!("{}  [{}]", self.track_title, extra.join(" · "))
                }
            }
            _ => self.track_title.clone(),
        };
        let playlist_open = self
            .windows
            .iter()
            .any(|(_, ws)| ws.kind == WinKind::Playlist && ws.visible);
        let eq_open = self
            .windows
            .iter()
            .any(|(_, ws)| ws.kind == WinKind::Eq && ws.visible);
        let tools_open = self
            .windows
            .iter()
            .any(|(_, ws)| ws.kind == WinKind::Tools && ws.visible);
        let settings_open = self
            .windows
            .iter()
            .any(|(_, ws)| ws.kind == WinKind::Settings && ws.visible);

        let ctx = ThemeContext {
            scale,
            surface_w: size.width,
            surface_h: size.height,
            track_title: &display_title,
            status_message: &self.status_message,
            time_text: &time_text,
            position_ms: pos,
            duration_ms: dur,
            volume,
            balance,
            playback: self.playback_state,
            shuffle,
            repeat,
            spectrum: &self.spectrum,
            playlist_rows: &rows,
            playlist_scroll: scroll,
            playlist_len,
            playlist_visible_rows: visible,
            equalizer: &equalizer,
            favorites_filter,
            active_playlist_name: &active_playlist_name,
            ui_scale_setting,
            active_theme: ThemeId::parse(&theme_name),
            settings_tab: self.settings_tab,
            playlist_open,
            eq_open,
            tools_open,
            settings_open,
            speed_open: self
                .windows
                .iter()
                .any(|(_, ws)| ws.kind == WinKind::Speed && ws.visible),
            analysis_open: self
                .windows
                .iter()
                .any(|(_, ws)| ws.kind == WinKind::Analysis && ws.visible),
            reverse_open: self
                .windows
                .iter()
                .any(|(_, ws)| ws.kind == WinKind::Reverse && ws.visible),
            lyrics_open: self
                .windows
                .iter()
                .any(|(_, ws)| ws.kind == WinKind::Lyrics && ws.visible),
            lyrics_online: self.lyrics_online,
            lyrics_autosave: self.lyrics_autosave,
            lyrics_analyze: self.lyrics_analyze,
            scrobble: &self.scrobble_view,
            playback_rate: self.playback_rate,
            reverse_enabled: self.reverse_enabled,
            normalize_enabled: self.normalize_enabled,
            normalize_target_lufs: self.normalize_target_lufs,
            bpm_sync_enabled: self.bpm_sync_enabled,
            bpm_sync_target_bpm: self.bpm_sync_target_bpm,
            current_bpm: self.current_bpm,
            current_lufs: self.current_lufs,
            analysis_running: self.analysis_running,
            crossfade_ms: if self.mix_enabled { self.mix_ms } else { 0 },
            tools_root: &self.tools_root.display().to_string(),
            tools_output: &self.tools_output,
            tools_running: self.tools_running,
            pitch_lock: self.pitch_lock,
            mix_enabled: self.mix_enabled,
            normalize_album: self.normalize_album,
            gapless: self.gapless,
            normalize_status: &self.normalize_status,
            transpose_semitones: self.transpose_semitones,
            stretch_quality: self.stretch_quality,
            current_camelot: self.current_full.as_ref().and_then(|f| f.camelot.as_deref()),
            dj_enabled: self.dj_enabled,
            dj_bars: self.dj_bars,
            dj_bass_swap: self.dj_bass_swap,
            dj_status: &self.dj_status,
        };

        let mut img = match kind {
            WinKind::Main => self.theme.paint_main(&ctx),
            WinKind::Playlist => self.theme.paint_playlist(&ctx),
            WinKind::Eq => self.theme.paint_eq(&ctx),
            WinKind::Settings => self.theme.paint_settings(&ctx),
            WinKind::Tools => self.theme.paint_tools(&ctx),
            WinKind::Speed | WinKind::Analysis | WinKind::Reverse | WinKind::Lyrics | WinKind::Dj => {
                self.theme.paint_tool_window(&ctx, Self::to_window_kind(kind))
            }
        };

        if kind == WinKind::Playlist {
            self.paint_playlist_overlay(&mut img, scale);
        }

        // Windowshaded main: title-bar strip of the normal render plus a row of
        // transport icons (Prev | Play/Pause | Stop | Next) underneath — never a
        // rescale, which looks broken on a skin; the user asked for a minimal
        // classic "windowshade with controls" mode.
        let main_shaded = kind == WinKind::Main
            && self
                .windows
                .iter()
                .any(|(_, ws)| ws.kind == WinKind::Main && ws.windowshade);
        let size = if main_shaded {
            let title_h = (TITLE_BAR_H.saturating_mul(scale) / 100).max(1);
            let row_h = (SHADED_TRANSPORT_H.saturating_mul(scale) / 100).max(1);
            let title = crop_top(&img, title_h);
            img = Self::paint_shaded_transport(
                &title,
                row_h,
                scale,
                self.playback_state == PlaybackState::Playing,
                self.theme.modal_style(),
                &mut self.icons,
            );
            PhysicalSize::new(size.width, title_h + row_h)
        } else {
            size
        };

        let resized = resize_to_exact(&img, size.width, size.height);
        if detailed {
            tracing::debug!(
                target: "rustamp_ui",
                window = Self::win_kind_name(kind),
                theme = self.theme.id().as_str(),
                target_size = ?size,
                before = ?rgba_stats(&img),
                after = ?rgba_stats(&resized),
                "paint_window"
            );
        }
        resized
    }

    /// Hit boxes (physical px) for the four transport icons of the
    /// windowshaded main window. Shared by paint and hit-testing.
    fn shaded_transport_rects(scale: u32, width: u32) -> [(SkinButton, i32, i32, i32, i32); 4] {
        let s = scale.max(1) as i64;
        let box_w = (32 * s / 100) as i32;
        let gap = (8 * s / 100) as i32;
        let row_y = (TITLE_BAR_H as i64 * s / 100) as i32;
        let row_h = (SHADED_TRANSPORT_H as i64 * s / 100) as i32;
        let total = 4 * box_w + 3 * gap;
        let x0 = (width as i32 - total) / 2;
        [
            (SkinButton::Previous, x0, row_y, box_w, row_h),
            (SkinButton::Play, x0 + box_w + gap, row_y, box_w, row_h),
            (SkinButton::Stop, x0 + 2 * (box_w + gap), row_y, box_w, row_h),
            (SkinButton::Next, x0 + 3 * (box_w + gap), row_y, box_w, row_h),
        ]
    }

    /// Append the icon-only transport row (Prev | Play/Pause | Stop | Next) to the
    /// cropped title-bar strip of the windowshaded main window.
    fn paint_shaded_transport(
        title: &RgbaImage,
        row_h: u32,
        scale: u32,
        playing: bool,
        style: rustamp_skin::modal::ModalStyle,
        icons: &mut IconAtlas,
    ) -> RgbaImage {
        let width = title.width();
        let title_h = title.height();
        let mut out = RgbaImage::from_pixel(width, title_h + row_h, image::Rgba(style.panel));
        image::imageops::overlay(&mut out, title, 0, 0);
        // 1px divider line separating the title bar from the transport row.
        let dy = title_h;
        for x in 0..width {
            out.put_pixel(x, dy, image::Rgba(style.divider));
        }
        let s = scale.max(1) as i64;
        let icon = ((16 * s / 100).max(10)) as u32;
        let rgb = |c: [u8; 4]| [c[0], c[1], c[2]];
        for (button, x, _y, w, _h) in Self::shaded_transport_rects(scale, width) {
            let id = match button {
                SkinButton::Previous => IconId::Prev,
                SkinButton::Play => {
                    if playing {
                        IconId::Pause
                    } else {
                        IconId::Play
                    }
                }
                SkinButton::Stop => IconId::Stop,
                SkinButton::Next => IconId::Next,
                _ => continue,
            };
            let tint = rgb(if button == SkinButton::Play {
                style.accent
            } else {
                style.text
            });
            let ix = (x as i64 + (w as i64 - icon as i64) / 2).max(0) as u32;
            let iy = title_h + row_h.saturating_sub(icon) / 2;
            icons.blit_tinted(&mut out, id, ix, iy, icon, tint);
        }
        out
    }

    /// Convert 1× design units to surface pixels.
    /// `scale` is layout hundredths (100% UI → 150), matching dark_studio `su`/`sx`.
    #[inline]
    fn sp(v: u32, scale: u32) -> u32 {
        (u64::from(v) * u64::from(scale.max(1)) / 100) as u32
    }

    #[inline]
    fn spi(v: i32, scale: u32) -> i32 {
        (i64::from(v) * i64::from(scale.max(1)) / 100) as i32
    }

    fn context_menu_metrics(scale: u32) -> (u32, u32, u32) {
        (Self::sp(18, scale), Self::sp(128, scale), Self::sp(4, scale))
    }

    /// Force playlist window to repaint (overlays, menus).
    fn mark_playlist_dirty(&mut self) {
        self.dirty_playlist = true;
        for (window, ws) in &self.windows {
            if ws.visible && ws.kind == WinKind::Playlist {
                window.request_redraw();
            }
        }
    }

    /// All overlay text/chrome goes through [`Theme::modal_style`] (typeface + size + colors).
    fn paint_playlist_overlay(&mut self, img: &mut RgbaImage, scale: u32) {
        let style = self.theme.modal_style();
        match &self.playlist_overlay.clone() {
            PlaylistOverlay::None => {}
            PlaylistOverlay::ContextMenu {
                track_index,
                x,
                y,
            } => {
                let is_fav = self
                    .state
                    .playlist
                    .read()
                    .entries()
                    .get(*track_index)
                    .map(|e| e.favorite)
                    .unwrap_or(false);
                let (item_h, menu_w, pad) = Self::context_menu_metrics(scale);
                let menu_h = item_h * CONTEXT_ACTIONS.len() as u32 + pad * 2;
                let mut mx = (*x as u32).min(img.width().saturating_sub(menu_w));
                let mut my = (*y as u32).min(img.height().saturating_sub(menu_h));
                if *x < 0 {
                    mx = 0;
                }
                if *y < 0 {
                    my = 0;
                }
                style.paint_panel(img, mx, my, menu_w, menu_h, Some(style.accent));
                let icon_sz = Self::sp(12, scale);
                for (i, action) in CONTEXT_ACTIONS.iter().enumerate() {
                    let iy = my + pad + i as u32 * item_h;
                    let mut text_x = mx + Self::sp(8, scale);
                    if *action == ContextAction::Favorite {
                        let icon = if is_fav {
                            IconId::StarFill
                        } else {
                            IconId::Star
                        };
                        let tint = if is_fav {
                            [style.accent[0], style.accent[1], style.accent[2]]
                        } else {
                            [style.text[0], style.text[1], style.text[2]]
                        };
                        self.icons.blit_tinted(
                            img,
                            icon,
                            text_x,
                            iy + item_h.saturating_sub(icon_sz) / 2,
                            icon_sz,
                            tint,
                        );
                        text_x += icon_sz + Self::sp(4, scale);
                    }
                    style.draw_body(
                        img,
                        text_x,
                        iy + Self::sp(4, scale),
                        action.label(is_fav),
                        style.text,
                        scale,
                    );
                }
            }
            PlaylistOverlay::AddToPlaylist { track_index } => {
                let names = self.state.library.read().names();
                let row_h = Self::sp(18, scale);
                let panel_w = Self::sp(200, scale);
                let rows = names.len() as u32 + 2; // title + names + new
                let panel_h = row_h * rows + Self::sp(16, scale);
                let px = img.width().saturating_sub(panel_w) / 2;
                let py = img.height().saturating_sub(panel_h) / 2;
                style.paint_panel(img, px, py, panel_w, panel_h, Some(style.accent));
                style.draw_body(
                    img,
                    px + Self::sp(8, scale),
                    py + Self::sp(6, scale),
                    &format!("Add track {} to...", track_index + 1),
                    style.accent,
                    scale,
                );
                for (i, name) in names.iter().enumerate() {
                    let iy = py + Self::sp(8, scale) + row_h * (i as u32 + 1);
                    style.draw_body(
                        img,
                        px + Self::sp(10, scale),
                        iy + Self::sp(3, scale),
                        name,
                        style.text,
                        scale,
                    );
                }
                let new_y = py + Self::sp(8, scale) + row_h * (names.len() as u32 + 1);
                style.draw_body(
                    img,
                    px + Self::sp(10, scale),
                    new_y + Self::sp(3, scale),
                    "+ New playlist",
                    style.accent,
                    scale,
                );
            }
            PlaylistOverlay::SortMenu => {
                let row_h = Self::sp(18, scale);
                let labels = self.sort_menu_rows();
                let panel_w = (img.width().saturating_sub(Self::sp(20, scale))).min(Self::sp(240, scale));
                let panel_h = row_h * labels.len() as u32 + Self::sp(14, scale);
                let px = img.width().saturating_sub(panel_w + Self::sp(8, scale));
                let py = Self::sp(44, scale);
                style.paint_panel(img, px, py, panel_w, panel_h, Some(style.accent));
                for (i, (label, enabled)) in labels.iter().enumerate() {
                    let color = if !enabled {
                        style.muted
                    } else if i >= SORT_KEYS.len() {
                        style.accent
                    } else {
                        style.text
                    };
                    style.draw_body(
                        img,
                        px + Self::sp(10, scale),
                        py + Self::sp(6, scale) + i as u32 * row_h,
                        label,
                        color,
                        scale,
                    );
                }
            }
            PlaylistOverlay::NewPlaylistMenu => {
                let row_h = Self::sp(18, scale);
                let panel_w = (img.width().saturating_sub(Self::sp(20, scale))).min(Self::sp(220, scale));
                let panel_h = row_h * 2 + Self::sp(14, scale);
                let px = Self::sp(8, scale);
                let py = Self::sp(44, scale);
                style.paint_panel(img, px, py, panel_w, panel_h, Some(style.accent));
                style.draw_body(
                    img,
                    px + Self::sp(8, scale),
                    py + Self::sp(6, scale),
                    "Empty playlist",
                    style.text,
                    scale,
                );
                style.draw_body(
                    img,
                    px + Self::sp(8, scale),
                    py + Self::sp(6, scale) + row_h,
                    "Create from current",
                    style.accent,
                    scale,
                );
            }
            PlaylistOverlay::PlaylistPicker => {
                let names = self.state.library.read().names();
                let active = self.state.library.read().active_index();
                let row_h = Self::sp(16, scale);
                let panel_w = (img.width().saturating_sub(Self::sp(20, scale))).min(Self::sp(240, scale));
                let extra = 2u32;
                let panel_h =
                    row_h * (names.len().max(1) as u32 + extra) + Self::sp(18, scale);
                let px = Self::sp(8, scale);
                let py = Self::sp(44, scale);
                style.paint_panel(img, px, py, panel_w, panel_h, Some(style.accent));
                for (i, name) in names.iter().enumerate() {
                    let iy = py + Self::sp(6, scale) + i as u32 * row_h;
                    if i == active {
                        style.paint_selected_row(
                            img,
                            px + Self::sp(2, scale),
                            iy,
                            panel_w.saturating_sub(Self::sp(4, scale)),
                            row_h,
                        );
                    }
                    style.draw_body(
                        img,
                        px + Self::sp(8, scale),
                        iy + Self::sp(2, scale),
                        name,
                        if i == active { style.accent } else { style.text },
                        scale,
                    );
                    // "Rename" a la derecha de cada fila.
                    style.draw_caption(
                        img,
                        px + panel_w.saturating_sub(Self::sp(RENAME_W, scale)),
                        iy + Self::sp(3, scale),
                        "Rename",
                        style.muted,
                        scale,
                    );
                }
                let base = py + Self::sp(8, scale) + names.len().max(1) as u32 * row_h;
                style.paint_divider(
                    img,
                    px + Self::sp(6, scale),
                    base,
                    panel_w.saturating_sub(Self::sp(12, scale)),
                    Self::sp(1, scale),
                );
                style.draw_caption(
                    img,
                    px + Self::sp(8, scale),
                    base + Self::sp(4, scale),
                    "+ Empty playlist",
                    style.muted,
                    scale,
                );
                style.draw_body(
                    img,
                    px + Self::sp(8, scale),
                    base + Self::sp(4, scale) + row_h,
                    "+ Create playlist from current",
                    style.accent,
                    scale,
                );
            }
            PlaylistOverlay::ConfirmRemoveSelected { count } => {
                let panel_w = Self::sp(220, scale);
                let panel_h = Self::sp(70, scale);
                let px = img.width().saturating_sub(panel_w) / 2;
                let py = img.height().saturating_sub(panel_h) / 2;
                style.paint_panel(img, px, py, panel_w, panel_h, Some(style.danger));
                style.draw_body(
                    img,
                    px + Self::sp(8, scale),
                    py + Self::sp(10, scale),
                    &format!("Remove {count} tracks?"),
                    style.text,
                    scale,
                );
                style.draw_caption(
                    img,
                    px + Self::sp(8, scale),
                    py + Self::sp(28, scale),
                    "Files on disk are never deleted",
                    style.muted,
                    scale,
                );
                let bw = Self::sp(70, scale);
                let by = py + Self::sp(46, scale);
                let btn_h = Self::sp(16, scale);
                style.paint_button(img, px + Self::sp(20, scale), by, bw, btn_h, true);
                style.draw_caption(
                    img,
                    px + Self::sp(32, scale),
                    by + Self::sp(3, scale),
                    "Remove",
                    style.on_danger,
                    scale,
                );
                let can_x = px + panel_w.saturating_sub(bw + Self::sp(20, scale));
                style.paint_button(img, can_x, by, bw, btn_h, false);
                style.draw_caption(
                    img,
                    px + panel_w.saturating_sub(bw + Self::sp(8, scale)),
                    by + Self::sp(3, scale),
                    "Cancel",
                    style.text,
                    scale,
                );
            }
            PlaylistOverlay::ConfirmDelete { name, .. } => {
                let panel_w = Self::sp(220, scale);
                let panel_h = Self::sp(70, scale);
                let px = img.width().saturating_sub(panel_w) / 2;
                let py = img.height().saturating_sub(panel_h) / 2;
                style.paint_panel(img, px, py, panel_w, panel_h, Some(style.danger));
                style.draw_body(
                    img,
                    px + Self::sp(8, scale),
                    py + Self::sp(10, scale),
                    &format!("Delete \"{name}\"?"),
                    style.text,
                    scale,
                );
                style.draw_caption(
                    img,
                    px + Self::sp(8, scale),
                    py + Self::sp(28, scale),
                    "Tracks removed from library only",
                    style.muted,
                    scale,
                );
                let bw = Self::sp(70, scale);
                let by = py + Self::sp(46, scale);
                let btn_h = Self::sp(16, scale);
                style.paint_button(img, px + Self::sp(20, scale), by, bw, btn_h, true);
                style.draw_caption(
                    img,
                    px + Self::sp(32, scale),
                    by + Self::sp(3, scale),
                    "Delete",
                    style.on_danger,
                    scale,
                );
                let can_x = px + panel_w.saturating_sub(bw + Self::sp(20, scale));
                style.paint_button(img, can_x, by, bw, btn_h, false);
                style.draw_caption(
                    img,
                    px + panel_w.saturating_sub(bw + Self::sp(8, scale)),
                    by + Self::sp(3, scale),
                    "Cancel",
                    style.text,
                    scale,
                );
            }
            PlaylistOverlay::RenamePlaylist { buffer, .. } => {
                let (panel_w, panel_h, px, py, btn_y, btn_h, btn_w) =
                    Self::url_modal_layout(img.width(), img.height(), scale);
                style.paint_panel(img, px, py, panel_w, panel_h, Some(style.accent));
                style.draw_body(img, px + Self::sp(8, scale), py + Self::sp(8, scale), "Rename playlist", style.accent, scale);
                style.paint_input(
                    img,
                    px + Self::sp(8, scale),
                    py + Self::sp(26, scale),
                    panel_w.saturating_sub(Self::sp(16, scale)),
                    Self::sp(18, scale),
                );
                style.draw_body(img, px + Self::sp(12, scale), py + Self::sp(30, scale), &format!("{buffer}|"), style.text, scale);
                style.draw_caption(
                    img,
                    px + Self::sp(8, scale),
                    py + Self::sp(48, scale),
                    "Enter to save · Esc to cancel",
                    style.muted,
                    scale,
                );
                let gap = Self::sp(6, scale);
                for (i, label) in ["Save", "Clear", "Cancel"].iter().enumerate() {
                    let bx = px + Self::sp(8, scale) + i as u32 * (btn_w + gap);
                    style.paint_button(img, bx, btn_y, btn_w, btn_h, false);
                    style.draw_caption(img, bx + Self::sp(8, scale), btn_y + Self::sp(4, scale), label, if i == 0 { style.accent } else { style.text }, scale);
                }
            }
            PlaylistOverlay::UrlInput { buffer, loading } => {
                let (panel_w, panel_h, px, py, btn_y, btn_h, btn_w) =
                    Self::url_modal_layout(img.width(), img.height(), scale);
                style.paint_panel(img, px, py, panel_w, panel_h, Some(style.accent));
                style.draw_body(
                    img,
                    px + Self::sp(8, scale),
                    py + Self::sp(8, scale),
                    if *loading {
                        "Listing Drive folder..."
                    } else {
                        "Add URL (Drive, or Spotify/YouTube to download)"
                    },
                    style.accent,
                    scale,
                );
                style.paint_input(
                    img,
                    px + Self::sp(8, scale),
                    py + Self::sp(26, scale),
                    panel_w.saturating_sub(Self::sp(16, scale)),
                    Self::sp(18, scale),
                );
                let display = if buffer.is_empty() {
                    "Paste link (Ctrl+V or Paste)"
                } else {
                    buffer.as_str()
                };
                style.draw_body(
                    img,
                    px + Self::sp(12, scale),
                    py + Self::sp(30, scale),
                    display,
                    if buffer.is_empty() {
                        style.muted
                    } else {
                        style.text
                    },
                    scale,
                );
                style.draw_caption(
                    img,
                    px + Self::sp(8, scale),
                    py + Self::sp(48, scale),
                    "Lists tracks only - audio loads when you play",
                    style.muted,
                    scale,
                );
                let labels = if *loading {
                    ["...", "...", "Cancel"]
                } else {
                    ["Paste", "Add", "Cancel"]
                };
                let gap = Self::sp(6, scale);
                for (i, label) in labels.iter().enumerate() {
                    let bx = px + Self::sp(8, scale) + i as u32 * (btn_w + gap);
                    style.paint_button(img, bx, btn_y, btn_w, btn_h, false);
                    style.draw_caption(
                        img,
                        bx + Self::sp(8, scale),
                        btn_y + Self::sp(4, scale),
                        label,
                        style.text,
                        scale,
                    );
                }
            }
        }
    }

    /// panel_w, panel_h, px, py, btn_y, btn_h, btn_w
    fn url_modal_layout(img_w: u32, img_h: u32, scale: u32) -> (u32, u32, u32, u32, u32, u32, u32) {
        let panel_w = img_w
            .saturating_sub(Self::sp(24, scale))
            .min(Self::sp(340, scale));
        let panel_h = Self::sp(96, scale);
        let px = img_w.saturating_sub(panel_w) / 2;
        let py = img_h.saturating_sub(panel_h) / 2;
        let btn_h = Self::sp(18, scale);
        let btn_y = py + panel_h.saturating_sub(btn_h + Self::sp(8, scale));
        let gap = Self::sp(6, scale);
        let btn_w = (panel_w.saturating_sub(Self::sp(16, scale) + 2 * gap)) / 3;
        (panel_w, panel_h, px, py, btn_y, btn_h, btn_w)
    }

    fn hit_url_modal(&self, x: i32, y: i32, scale: u32) -> UrlModalHit {
        let (iw, ih) = self
            .windows
            .iter()
            .find(|(_, ws)| ws.kind == WinKind::Playlist)
            .map(|(w, _)| {
                let s = w.inner_size();
                (s.width, s.height)
            })
            .unwrap_or((400, 300));
        let (panel_w, panel_h, px, py, btn_y, btn_h, btn_w) =
            Self::url_modal_layout(iw, ih, scale);
        let gap = Self::sp(6, scale);
        if x < px as i32
            || y < py as i32
            || x >= (px + panel_w) as i32
            || y >= (py + panel_h) as i32
        {
            return UrlModalHit::Outside;
        }
        if y >= btn_y as i32 && y < (btn_y + btn_h) as i32 {
            for i in 0..3 {
                let bx = px + Self::sp(8, scale) + i as u32 * (btn_w + gap);
                if x >= bx as i32 && x < (bx + btn_w) as i32 {
                    return match i {
                        0 => UrlModalHit::Paste,
                        1 => UrlModalHit::Add,
                        _ => UrlModalHit::Cancel,
                    };
                }
            }
        }
        UrlModalHit::Panel
    }

    fn hit_context_menu(
        &self,
        x: i32,
        y: i32,
        menu_x: i32,
        menu_y: i32,
        scale: u32,
    ) -> Option<ContextAction> {
        let (item_h, menu_w, pad) = Self::context_menu_metrics(scale);
        let menu_h = item_h * CONTEXT_ACTIONS.len() as u32 + pad * 2;
        // Match paint: clamp menu origin into the playlist surface.
        let (iw, ih) = self
            .windows
            .iter()
            .find(|(_, ws)| ws.kind == WinKind::Playlist)
            .map(|(w, _)| {
                let s = w.inner_size();
                (s.width, s.height)
            })
            .unwrap_or((400, 300));
        let mx = (menu_x.max(0) as u32).min(iw.saturating_sub(menu_w)) as i32;
        let my = (menu_y.max(0) as u32).min(ih.saturating_sub(menu_h)) as i32;
        if x < mx || y < my || x >= mx + menu_w as i32 || y >= my + menu_h as i32 {
            return None;
        }
        let rel = (y - my - pad as i32) / item_h as i32;
        if rel < 0 || rel as usize >= CONTEXT_ACTIONS.len() {
            return None;
        }
        Some(CONTEXT_ACTIONS[rel as usize])
    }

    fn hit_add_modal(&self, x: i32, y: i32, scale: u32) -> Option<usize> {
        // Returns Some(playlist_index) or Some(usize::MAX) for "new"
        let PlaylistOverlay::AddToPlaylist { .. } = self.playlist_overlay else {
            return None;
        };
        let names = self.state.library.read().names();
        let row_h = Self::sp(18, scale);
        let panel_w = Self::sp(200, scale);
        let rows = names.len() as u32 + 2;
        let panel_h = row_h * rows + Self::sp(16, scale);
        let (iw, ih) = self
            .windows
            .iter()
            .find(|(_, ws)| ws.kind == WinKind::Playlist)
            .and_then(|(w, _)| {
                let sz = w.inner_size();
                Some((sz.width, sz.height))
            })
            .unwrap_or((Self::sp(292, scale), Self::sp(256, scale)));
        let px = iw.saturating_sub(panel_w) / 2;
        let py = ih.saturating_sub(panel_h) / 2;
        if x < px as i32
            || y < py as i32
            || x >= (px + panel_w) as i32
            || y >= (py + panel_h) as i32
        {
            return None;
        }
        let rel = (y as u32).saturating_sub(py + Self::sp(8, scale)) / row_h;
        if rel == 0 {
            return None; // title
        }
        let idx = (rel - 1) as usize;
        if idx < names.len() {
            Some(idx)
        } else if idx == names.len() {
            Some(usize::MAX)
        } else {
            None
        }
    }

    fn run_context_action(&mut self, track_index: usize, action: ContextAction) {
        match action {
            ContextAction::Favorite => {
                if let Some(fav) = toggle_favorite(&self.state, track_index) {
                    self.status_message = if fav {
                        "Added to favorites".into()
                    } else {
                        "Removed from favorites".into()
                    };
                }
                self.playlist_overlay = PlaylistOverlay::None;
                self.mark_playlist_dirty();
            }
            ContextAction::AddToPlaylist => {
                self.playlist_overlay = PlaylistOverlay::AddToPlaylist { track_index };
                self.mark_playlist_dirty();
            }
            ContextAction::Download => {
                if self.pending_download_rx.is_some() {
                    self.status_message = "Download already in progress".into();
                } else {
                    let rx = self.dialog.request_folder_channel();
                    self.pending_download_rx = Some((track_index, rx));
                    self.status_message = "Choose download folder…".into();
                }
                self.playlist_overlay = PlaylistOverlay::None;
                self.mark_playlist_dirty();
            }
            ContextAction::Remove => {
                if remove_playlist_index(&self.state, track_index) {
                    self.status_message = "Removed from playlist".into();
                }
                self.playlist_overlay = PlaylistOverlay::None;
                self.mark_playlist_dirty();
            }
        }
    }

    /// Returns true if the click was handled by a playlist overlay.
    fn handle_playlist_overlay_click(&mut self, x: i32, y: i32) -> bool {
        let scale = self.scale();
        match self.playlist_overlay.clone() {
            PlaylistOverlay::None => false,
            PlaylistOverlay::ContextMenu {
                track_index,
                x: mx,
                y: my,
            } => {
                if let Some(action) = self.hit_context_menu(x, y, mx, my, scale) {
                    self.run_context_action(track_index, action);
                } else {
                    self.playlist_overlay = PlaylistOverlay::None;
                    self.mark_playlist_dirty();
                }
                true
            }
            PlaylistOverlay::AddToPlaylist { track_index } => {
                if let Some(choice) = self.hit_add_modal(x, y, scale) {
                    if choice == usize::MAX {
                        let (idx, name) = create_named_playlist(&self.state);
                        if let Err(e) = add_entry_to_named_playlist(&self.state, track_index, idx) {
                            self.status_message = e;
                        } else {
                            self.status_message = format!("Added to {name}");
                        }
                    } else if let Err(e) =
                        add_entry_to_named_playlist(&self.state, track_index, choice)
                    {
                        self.status_message = e;
                    } else {
                        let name = self
                            .state
                            .library
                            .read()
                            .names()
                            .get(choice)
                            .cloned()
                            .unwrap_or_else(|| "playlist".into());
                        self.status_message = format!("Added to {name}");
                    }
                    self.playlist_overlay = PlaylistOverlay::None;
                } else {
                    self.playlist_overlay = PlaylistOverlay::None;
                }
                true
            }
            PlaylistOverlay::RenamePlaylist { .. } => {
                match self.hit_url_modal(x, y, scale) {
                    UrlModalHit::Paste => self.submit_rename(),
                    UrlModalHit::Add => {
                        if let PlaylistOverlay::RenamePlaylist { buffer, .. } = &mut self.playlist_overlay {
                            buffer.clear();
                        }
                    }
                    UrlModalHit::Cancel => self.playlist_overlay = PlaylistOverlay::None,
                    _ => {}
                }
                self.mark_playlist_dirty();
                true
            }
            PlaylistOverlay::UrlInput { loading, .. } => {
                let loading = loading;
                let hit = self.hit_url_modal(x, y, scale);
                match hit {
                    UrlModalHit::Cancel => {
                        self.pending_url_load_rx = None;
                        self.pending_clipboard_rx = None;
                        self.playlist_overlay = PlaylistOverlay::None;
                        self.status_message = "URL add cancelled".into();
                        self.dirty_playlist = true;
                        self.dirty_main = true;
                    }
                    // Do not close on outside click — users were losing the dialog.
                    UrlModalHit::Outside => {}
                    UrlModalHit::Paste if !loading => self.paste_into_url_input(),
                    UrlModalHit::Add if !loading => self.submit_url_input(),
                    UrlModalHit::Panel => {}
                    _ => {}
                }
                true
            }
            PlaylistOverlay::SortMenu => {
                let row_h = Self::spi(18, scale);
                let labels = self.sort_menu_rows();
                let win_w = self
                    .windows
                    .iter()
                    .find(|(_, ws)| ws.kind == WinKind::Playlist)
                    .map(|(w, _)| w.inner_size().width as i32)
                    .unwrap_or(0);
                let panel_w = (win_w - Self::spi(20, scale)).min(Self::spi(240, scale));
                let px = win_w - panel_w - Self::spi(8, scale);
                let py = Self::spi(44, scale);
                let panel_h = row_h * labels.len() as i32 + Self::spi(14, scale);
                self.playlist_overlay = PlaylistOverlay::None;
                if x >= px && y >= py && x < px + panel_w && y < py + panel_h {
                    let rel = ((y - py - Self::spi(6, scale)).max(0) / row_h) as usize;
                    self.sort_menu_pick(rel);
                }
                self.mark_playlist_dirty();
                true
            }
            PlaylistOverlay::NewPlaylistMenu => {
                let row_h = Self::spi(18, scale);
                let panel_w = Self::spi(220, scale);
                let px = Self::spi(8, scale);
                let py = Self::spi(44, scale);
                let panel_h = row_h * 2 + Self::spi(14, scale);
                if x < px || y < py || x >= px + panel_w || y >= py + panel_h {
                    self.playlist_overlay = PlaylistOverlay::None;
                    self.mark_playlist_dirty();
                    return true;
                }
                let rel = (y - py - Self::spi(6, scale)) / row_h;
                if rel == 0 {
                    let name = self.state.create_playlist();
                    self.playlist_scroll = 0;
                    self.status_message = format!("Created {name}");
                    self.dirty_playlist = true;
                    self.dirty_main = true;
                } else if rel == 1 {
                    let name = self.state.create_playlist_from_current();
                    self.playlist_scroll = 0;
                    self.status_message = format!("Saved queue as {name}");
                    self.dirty_playlist = true;
                    self.dirty_main = true;
                }
                self.playlist_overlay = PlaylistOverlay::None;
                self.mark_playlist_dirty();
                true
            }
            PlaylistOverlay::PlaylistPicker => {
                let names = self.state.library.read().names();
                let row_h = Self::spi(16, scale);
                let panel_w = Self::spi(240, scale);
                let px = Self::spi(8, scale);
                let py = Self::spi(44, scale);
                let extra = 2;
                let panel_h =
                    row_h * (names.len().max(1) as i32 + extra) + Self::spi(18, scale);
                if x < px || y < py || x >= px + panel_w || y >= py + panel_h {
                    self.playlist_overlay = PlaylistOverlay::None;
                    self.mark_playlist_dirty();
                    return true;
                }
                let rel = (y - py - Self::spi(6, scale)) / row_h;
                let on_rename = x >= px + panel_w - Self::spi(RENAME_W as i32 + 4, scale);
                if rel >= 0 && (rel as usize) < names.len() && on_rename {
                    let idx = rel as usize;
                    self.playlist_overlay = PlaylistOverlay::RenamePlaylist {
                        index: idx,
                        buffer: names[idx].clone(),
                    };
                    self.mark_playlist_dirty();
                    return true;
                } else if rel >= 0 && (rel as usize) < names.len() {
                    let idx = rel as usize;
                    if let Err(e) = self.state.switch_playlist(idx) {
                        self.status_message = e;
                    } else {
                        self.playlist_scroll = 0;
                        self.status_message =
                            format!("Playlist: {}", self.state.library.read().active_name());
                        self.dirty_playlist = true;
                        self.dirty_main = true;
                    }
                } else {
                    // Action rows sit after the name list (and a small separator gap).
                    let action0 = names.len().max(1) as i32;
                    let action_y0 = py + Self::spi(8, scale) + action0 * row_h + Self::spi(4, scale);
                    if y >= action_y0 && y < action_y0 + row_h {
                        let name = self.state.create_playlist();
                        self.playlist_scroll = 0;
                        self.status_message = format!("Created {name}");
                        self.dirty_playlist = true;
                        self.dirty_main = true;
                    } else if y >= action_y0 + row_h && y < action_y0 + row_h * 2 {
                        let name = self.state.create_playlist_from_current();
                        self.playlist_scroll = 0;
                        self.status_message = format!("Saved queue as {name}");
                        self.dirty_playlist = true;
                        self.dirty_main = true;
                    }
                }
                self.playlist_overlay = PlaylistOverlay::None;
                self.mark_playlist_dirty();
                true
            }
            PlaylistOverlay::ConfirmRemoveSelected { .. } => {
                // Same centered modal geometry as ConfirmDelete.
                let (iw, ih) = self
                    .windows
                    .iter()
                    .find(|(_, ws)| ws.kind == WinKind::Playlist)
                    .map(|(w, _)| {
                        let sz = w.inner_size();
                        (sz.width, sz.height)
                    })
                    .unwrap_or((400, 300));
                let panel_w = Self::sp(220, scale);
                let panel_h = Self::sp(70, scale);
                let px = iw.saturating_sub(panel_w) / 2;
                let py = ih.saturating_sub(panel_h) / 2;
                let bw = Self::sp(70, scale);
                let by = py + Self::sp(46, scale);
                let btn_h = Self::sp(16, scale);
                let del_x0 = px + Self::sp(20, scale);
                let can_x0 = px + panel_w.saturating_sub(bw + Self::sp(20, scale));
                if y >= by as i32
                    && y < (by + btn_h) as i32
                    && x >= del_x0 as i32
                    && x < (del_x0 + bw) as i32
                {
                    self.remove_selected_tracks();
                    self.playlist_overlay = PlaylistOverlay::None;
                    self.mark_playlist_dirty();
                } else if y >= by as i32
                    && y < (by + btn_h) as i32
                    && x >= can_x0 as i32
                    && x < (can_x0 + bw) as i32
                {
                    self.playlist_overlay = PlaylistOverlay::None;
                    self.mark_playlist_dirty();
                } else if x < px as i32
                    || y < py as i32
                    || x >= (px + panel_w) as i32
                    || y >= (py + panel_h) as i32
                {
                    self.playlist_overlay = PlaylistOverlay::None;
                    self.mark_playlist_dirty();
                }
                true
            }
            PlaylistOverlay::ConfirmDelete { index, .. } => {
                // Approximate button hit via modal center layout used in paint.
                let (iw, ih) = self
                    .windows
                    .iter()
                    .find(|(_, ws)| ws.kind == WinKind::Playlist)
                    .map(|(w, _)| {
                        let sz = w.inner_size();
                        (sz.width, sz.height)
                    })
                    .unwrap_or((400, 300));
                let panel_w = Self::sp(220, scale);
                let panel_h = Self::sp(70, scale);
                let px = iw.saturating_sub(panel_w) / 2;
                let py = ih.saturating_sub(panel_h) / 2;
                let bw = Self::sp(70, scale);
                let by = py + Self::sp(46, scale);
                let btn_h = Self::sp(16, scale);
                let del_x0 = px + Self::sp(20, scale);
                let can_x0 = px + panel_w.saturating_sub(bw + Self::sp(20, scale));
                if y >= by as i32
                    && y < (by + btn_h) as i32
                    && x >= del_x0 as i32
                    && x < (del_x0 + bw) as i32
                {
                    match self.state.delete_playlist(index) {
                        Ok(()) => {
                            self.playlist_scroll = 0;
                            self.status_message = "Playlist deleted".into();
                            self.dirty_playlist = true;
                            self.dirty_main = true;
                        }
                        Err(e) => self.status_message = e,
                    }
                    self.playlist_overlay = PlaylistOverlay::None;
                    self.mark_playlist_dirty();
                } else if y >= by as i32
                    && y < (by + btn_h) as i32
                    && x >= can_x0 as i32
                    && x < (can_x0 + bw) as i32
                {
                    self.playlist_overlay = PlaylistOverlay::None;
                    self.mark_playlist_dirty();
                } else if x < px as i32
                    || y < py as i32
                    || x >= (px + panel_w) as i32
                    || y >= (py + panel_h) as i32
                {
                    self.playlist_overlay = PlaylistOverlay::None;
                    self.mark_playlist_dirty();
                }
                true
            }
        }
    }

    fn open_url_dialog(&mut self) {
        self.playlist_overlay = PlaylistOverlay::UrlInput {
            buffer: String::new(),
            loading: false,
        };
        self.status_message = "URL dialog: Paste or type, then Add / Enter".into();
        self.mark_playlist_dirty();
        self.dirty_playlist = true;
        self.dirty_main = true;
        // Focus playlist so keyboard paste/type works.
        for (window, ws) in &self.windows {
            if ws.kind == WinKind::Playlist {
                window.set_visible(true);
                window.focus_window();
                window.request_redraw();
            }
        }
    }

    /// Enlace de Spotify/YouTube: se baja con spotdl a la carpeta de la
    /// biblioteca (Tools) y lo nuevo se añade a la lista. El avance y el
    /// botón Cancel salen en la franja de abajo de la Playlist.
    fn start_spotdl_download(&mut self, url: String) {
        if self.download_rx.is_some() || self.batch_progress.is_some() {
            self.status_message = "Ya hay una tarea en curso (espera o cancela)".into();
            self.dirty_main = true;
            return;
        }
        self.playlist_overlay = PlaylistOverlay::None;
        let dir = self.tools_root.clone();
        let progress = rustamp_tools::commands::Progress::default();
        self.batch_progress = Some(progress.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        self.download_rx = Some(rx);
        self.status_message = format!("Descargando en {}…", dir.display());
        self.dirty_main = true;
        self.mark_playlist_dirty();
        std::thread::spawn(move || {
            let ctx = rustamp_tools::commands::Ctx {
                root: dir.clone(),
                dry_run: false,
                yes: true,
                recursive: false,
                progress,
            };
            let result = rustamp_tools::commands::download::run_gui(&ctx, &url, &dir)
                .map(|d| (d.new_files, d.failed))
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(result);
        });
    }

    fn poll_spotdl_download(&mut self) {
        let Some(rx) = &self.download_rx else {
            return;
        };
        let Ok(result) = rx.try_recv() else {
            return;
        };
        self.download_rx = None;
        self.batch_progress = None;
        self.status_message = match result {
            Ok((files, failed)) => {
                let n = self.add_dropped_paths(files);
                if failed > 0 {
                    format!("Descarga: {n} pista(s) nuevas, {failed} fallaron")
                } else {
                    format!("Descarga completada: {n} pista(s) nuevas")
                }
            }
            Err(e) if e.contains("cancelado") => "Descarga cancelada".into(),
            Err(e) => format!("Descarga falló: {e}"),
        };
        self.dirty_main = true;
        self.mark_playlist_dirty();
    }

    fn paste_into_url_input(&mut self) {
        if !matches!(
            self.playlist_overlay,
            PlaylistOverlay::UrlInput {
                loading: false,
                ..
            }
        ) {
            return;
        }
        if self.pending_clipboard_rx.is_some() {
            self.status_message = "Reading clipboard…".into();
            self.dirty_main = true;
            return;
        }
        // NEVER call arboard on the UI thread — it can freeze the whole app on Windows.
        self.pending_clipboard_rx = Some(self.dialog.request_clipboard_channel());
        self.status_message = "Reading clipboard…".into();
        self.dirty_main = true;
        self.dirty_playlist = true;
    }

    fn submit_url_input(&mut self) {
        if self.pending_url_load_rx.is_some() {
            return;
        }
        let url = match &self.playlist_overlay {
            PlaylistOverlay::UrlInput {
                buffer,
                loading: false,
            } => buffer.trim().to_string(),
            PlaylistOverlay::UrlInput { loading: true, .. } => {
                self.status_message = "Still listing Drive…".into();
                self.dirty_main = true;
                return;
            }
            _ => return,
        };
        if url.is_empty() {
            self.status_message = "URL is empty — click Paste or type a link".into();
            self.dirty_main = true;
            self.dirty_playlist = true;
            return;
        }
        if rustamp_tools::commands::download::is_download_url(&url) {
            self.start_spotdl_download(url);
            return;
        }
        if let PlaylistOverlay::UrlInput { loading, .. } = &mut self.playlist_overlay {
            *loading = true;
        }
        self.status_message = "Listing Drive (not downloading audio)…".into();
        self.dirty_main = true;
        self.dirty_playlist = true;
        self.pending_url_load_rx = Some(spawn_resolve_drive_url(url));
    }

    fn submit_rename(&mut self) {
        let PlaylistOverlay::RenamePlaylist { index, buffer } = &self.playlist_overlay else { return };
        match self.state.rename_playlist(*index, buffer) {
            Ok(name) => {
                self.status_message = format!("Playlist renamed to {name}");
                self.playlist_overlay = PlaylistOverlay::None;
            }
            Err(e) => self.status_message = e,
        }
        self.dirty_main = true;
        self.mark_playlist_dirty();
    }

    fn handle_rename_key(&mut self, key: &Key, key_state: ElementState) -> bool {
        if !matches!(self.playlist_overlay, PlaylistOverlay::RenamePlaylist { .. }) {
            return false;
        }
        if key_state != ElementState::Pressed {
            return true;
        }
        match key {
            Key::Named(NamedKey::Escape) => self.playlist_overlay = PlaylistOverlay::None,
            Key::Named(NamedKey::Enter) => self.submit_rename(),
            _ => {
                let ctrl = self.modifiers.control_key() || self.modifiers.alt_key();
                if let PlaylistOverlay::RenamePlaylist { buffer, .. } = &mut self.playlist_overlay {
                    match key {
                        Key::Named(NamedKey::Backspace) => {
                            buffer.pop();
                        }
                        Key::Named(NamedKey::Space) => buffer.push(' '),
                        Key::Character(c) if !ctrl => {
                            for ch in c.chars().filter(|ch| !ch.is_control()) {
                                if buffer.chars().count() < 40 {
                                    buffer.push(ch);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        self.mark_playlist_dirty();
        true
    }

    fn handle_url_input_key(&mut self, key: &Key, key_state: ElementState) -> bool {
        if !matches!(self.playlist_overlay, PlaylistOverlay::UrlInput { .. }) {
            return false;
        }
        if key_state != ElementState::Pressed {
            return true;
        }
        let loading = matches!(
            self.playlist_overlay,
            PlaylistOverlay::UrlInput { loading: true, .. }
        );

        if self.modifiers.control_key() {
            if matches!(key, Key::Character(c) if c.as_str().eq_ignore_ascii_case("v")) {
                if !loading {
                    self.paste_into_url_input();
                }
                return true;
            }
        }

        if loading {
            if matches!(key, Key::Named(NamedKey::Escape)) {
                self.pending_url_load_rx = None;
                self.pending_clipboard_rx = None;
                self.playlist_overlay = PlaylistOverlay::None;
                self.status_message = "URL add cancelled".into();
                self.dirty_playlist = true;
                self.dirty_main = true;
            }
            return true;
        }

        let PlaylistOverlay::UrlInput { buffer, .. } = &mut self.playlist_overlay else {
            return false;
        };

        match key {
            Key::Named(NamedKey::Escape) => {
                self.pending_clipboard_rx = None;
                self.playlist_overlay = PlaylistOverlay::None;
                self.status_message = "URL add cancelled".into();
                self.dirty_playlist = true;
                self.dirty_main = true;
            }
            Key::Named(NamedKey::Enter) => {
                self.submit_url_input();
            }
            Key::Named(NamedKey::Backspace) => {
                buffer.pop();
                self.dirty_playlist = true;
            }
            Key::Character(c) => {
                if !self.modifiers.control_key() && !self.modifiers.alt_key() {
                    for ch in c.chars() {
                        if !ch.is_control() {
                            buffer.push(ch);
                        }
                    }
                    self.dirty_playlist = true;
                }
            }
            _ => {}
        }
        true
    }

    fn softbuffer_bg_pixel() -> u32 {
        softbuffer_bg_pixel()
    }

    fn render_window(&mut self, window_id: WindowId, kind: WinKind) {
        let frame_no = {
            let count = self.render_frame_counts.entry(window_id).or_insert(0);
            *count += 1;
            *count
        };
        let detailed = frame_no <= 3 || frame_no % 300 == 0;

        let size = self
            .surfaces
            .get(&window_id)
            .map(|ws| ws.window.inner_size())
            .unwrap_or(PhysicalSize::new(275, 116));

        if size.width == 0 || size.height == 0 {
            tracing::warn!(
                target: "rustamp_ui",
                window = Self::win_kind_name(kind),
                window_id = ?window_id,
                frame = frame_no,
                "render skipped: zero inner size"
            );
            return;
        }

        let mut img = self.paint_window(kind, size, detailed);
        if kind == WinKind::Lyrics {
            self.paint_lyrics_window(&mut img);
        }
        if kind == WinKind::Analysis {
            self.paint_track_info_window(&mut img);
        }
        if kind == WinKind::Dj {
            self.paint_dj_window(&mut img);
        }
        if kind == WinKind::Tools {
            let scale = self.scale().max(1);
            let top_units = if self.theme.id() == ThemeId::RustampClassic { 16 } else { 24 };
            let top = Self::sp(top_units, scale);
            let style = self.theme.modal_style();
            self.tools_panel.paint(&mut img, &style, scale, top);
        }
        self.paint_progress_strip(kind, &mut img);
        // Tooltip: si el cursor está sobre un control de ESTA ventana.
        if let Some((hover_kind, button)) = self.hover_tooltip {
            if hover_kind == kind {
                // Tooltips con datos en vivo.
                let dynamic = match button {
                    SkinButton::BpmSyncButton => Some(format!(
                        "BPM Sync{}: {:.0} BPM · right-click: Settings → BPM Sync",
                        if self.bpm_sync_enabled { " ON" } else { "" },
                        self.bpm_sync_target_bpm
                    )),
                    SkinButton::DjToggle if kind == WinKind::Main => Some(format!(
                        "DJ mode{}: crossfades with the beats lined up ({} bars){} · right-click: Settings → DJ",
                        if self.dj_enabled { " ON" } else { "" },
                        self.dj_bars,
                        if self.dj_status.is_empty() { String::new() } else { format!(" · {}", self.dj_status) }
                    )),
                    SkinButton::TogglePitchLock if kind == WinKind::Main => Some(format!(
                        "Pitch lock{}: change the speed without changing the key · right-click: Settings → Pitch",
                        if self.pitch_lock { " ON" } else { "" }
                    )),
                    _ => None,
                };
                let text = dynamic.as_deref().unwrap_or_else(|| rustamp_skin::tooltip_for(button));
                if !text.is_empty() {
                    let scale = self.scale();
                    // Posición del cursor dentro de la ventana (px físicos).
                    let pos = self.cursor;
                    let x = pos.x.max(0.0) as u32;
                    let y = pos.y.max(0.0) as u32;
                    self.theme.paint_tooltip(&mut img, text, x, y, scale);
                }
            }
        }
        let pixels = rgba_to_softbuffer_pixels(&img);
        let pixel_stats = softbuffer_stats(&pixels);

        let Some(ws) = self.surfaces.get_mut(&window_id) else {
            tracing::error!(
                target: "rustamp_ui",
                window = Self::win_kind_name(kind),
                window_id = ?window_id,
                "render failed: no surface entry for window"
            );
            return;
        };

        let scale = ws.window.scale_factor();
        if detailed {
            tracing::info!(
                target: "rustamp_ui",
                window = Self::win_kind_name(kind),
                window_id = ?window_id,
                frame = frame_no,
                inner = ?size,
                scale_factor = scale,
                img = ?rgba_stats(&img),
                pixels = ?pixel_stats,
                "render frame"
            );
        }

        if !Self::resize_surface(&mut ws.surface, size, "render_window") {
            return;
        }

        let mut frame = match ws.surface.buffer_mut() {
            Ok(f) => f,
            Err(err) => {
                tracing::error!(
                    target: "rustamp_ui",
                    window = Self::win_kind_name(kind),
                    window_id = ?window_id,
                    frame = frame_no,
                    error = %err,
                    "buffer_mut failed"
                );
                return;
            }
        };

        let frame_len = frame.len();
        if pixels.len() != frame_len {
            tracing::warn!(
                target: "rustamp_ui",
                window = Self::win_kind_name(kind),
                frame = frame_no,
                frame_len,
                pixel_len = pixels.len(),
                "pixel buffer length mismatch"
            );
        }

        let bg = Self::softbuffer_bg_pixel();
        for pixel in frame.iter_mut() {
            *pixel = bg;
        }
        let copy_len = frame_len.min(pixels.len());
        frame[..copy_len].copy_from_slice(&pixels[..copy_len]);

        if detailed {
            let post_stats = softbuffer_stats(&frame[..copy_len]);
            tracing::debug!(
                target: "rustamp_ui",
                window = Self::win_kind_name(kind),
                frame = frame_no,
                copied = copy_len,
                post_stats = ?post_stats,
                "frame buffer filled"
            );
        }

        if pixel_stats.near_white * 100 / pixel_stats.total.max(1) > 90 {
            tracing::warn!(
                target: "rustamp_ui",
                window = Self::win_kind_name(kind),
                frame = frame_no,
                white_pct = pixel_stats.near_white * 100 / pixel_stats.total.max(1),
                theme = self.theme.id().as_str(),
                "render output is mostly white — check theme paint path"
            );
        }

        match frame.present() {
            Ok(()) => {
                tracing::trace!(
                    target: "rustamp_ui",
                    window = Self::win_kind_name(kind),
                    frame = frame_no,
                    "present ok"
                );
            }
            Err(err) => {
                tracing::error!(
                    target: "rustamp_ui",
                    window = Self::win_kind_name(kind),
                    window_id = ?window_id,
                    frame = frame_no,
                    error = %err,
                    "present failed"
                );
            }
        }
    }

    fn max_playlist_scroll(&self) -> usize {
        let favorites = *self.state.favorites_filter.read();
        let len = self.state.playlist.read().visible_indices(favorites).len();
        len.saturating_sub(self.playlist_visible_count())
    }

    fn scroll_playlist(&mut self, delta: i32) {
        let max = self.max_playlist_scroll();
        let before = self.playlist_scroll;
        if delta < 0 {
            self.playlist_scroll = self.playlist_scroll.saturating_sub((-delta) as usize);
        } else {
            self.playlist_scroll = (self.playlist_scroll + delta as usize).min(max);
        }
        if self.playlist_scroll != before {
            self.dirty_playlist = true;
        }
    }

    fn ensure_playlist_visible(&mut self, index: usize) {
        let favorites = *self.state.favorites_filter.read();
        let indices = self.state.playlist.read().visible_indices(favorites);
        let Some(pos) = indices.iter().position(|&i| i == index) else {
            return;
        };
        let visible = self.playlist_visible_count();
        if pos < self.playlist_scroll {
            self.playlist_scroll = pos;
        } else if pos >= self.playlist_scroll + visible {
            self.playlist_scroll = pos + 1 - visible;
        }
    }

    /// Clic en una barra: arrastre, o con doble clic su valor por defecto
    /// (regla de la guía de UI). Volumen y posición no se reinician.
    fn begin_slider(&mut self, drag: SliderDrag, x: i32, y: i32) {
        let now = std::time::Instant::now();
        let double = self
            .last_slider_click
            .is_some_and(|(d, t)| d == drag && now.duration_since(t).as_millis() < 400);
        self.last_slider_click = Some((drag, now));
        if double && self.reset_slider(drag) {
            self.slider_drag = None;
            self.last_slider_click = None;
            return;
        }
        self.slider_drag = Some(drag);
        self.apply_slider_at(drag, x, y);
    }

    /// Valor por defecto de una barra. Devuelve false si no tiene.
    fn reset_slider(&mut self, drag: SliderDrag) -> bool {
        match drag {
            SliderDrag::Volume | SliderDrag::Seek | SliderDrag::UiScale => return false,
            SliderDrag::Balance => {
                self.state.config.write().balance = 128;
                self.audio.send(PlayerCommand::SetBalance(128));
                self.dirty_main = true;
            }
            SliderDrag::EqBand(index) => {
                self.state.equalizer.write().set_band_db(index, 0.0);
                self.eq_preset = None;
                self.dirty_eq = true;
            }
            SliderDrag::EqPreamp => {
                self.state.equalizer.write().preamp_db = 0.0;
                self.eq_preset = None;
                self.dirty_eq = true;
            }
            SliderDrag::Crossfade => self.set_crossfade_ms(4000),
            SliderDrag::NormalizeTarget => self.set_normalize_target(-14.0),
            SliderDrag::BpmTarget => self.set_bpm_target(120.0),
            SliderDrag::DjBars | SliderDrag::DjWindowBars => self.set_dj_bars(8),
            SliderDrag::Transpose => self.set_transpose(0.0),
            SliderDrag::LyricsOffset => self.set_lyrics_offset(0),
        }
        self.status_message = "Reset to default (double-click)".into();
        true
    }

    fn set_transpose(&mut self, st: f64) {
        let st = (st.clamp(-12.0, 12.0) * 2.0).round() / 2.0;
        if (st - self.transpose_semitones).abs() < 1e-9 {
            return;
        }
        self.transpose_semitones = st;
        self.audio.send(PlayerCommand::SetTranspose(st as f32));
        self.status_message = format!("Transpose: {}", rustamp_skin::theme::semitones_label(st));
        self.dirty_settings = true;
        self.dirty_analysis = true;
        self.dirty_main = true;
        self.dirty_playlist = true;
        self.save_session(true);
    }

    fn apply_slider_at(&mut self, drag: SliderDrag, x: i32, y: i32) {
        let scale = self.scale();
        match drag {
            SliderDrag::Transpose => {
                let st = rustamp_skin::theme::semitones_from_ratio(self.theme.settings_slider_ratio(x, scale));
                self.set_transpose(st);
            }
            SliderDrag::DjWindowBars => {
                let (bx, _, bw, _) = self.dj_slider;
                let ratio = (x - bx as i32) as f64 / bw.max(1) as f64;
                self.set_dj_bars(crate::dj_view::bars_from_ratio(ratio));
            }
            SliderDrag::LyricsOffset => {
                let (bx, _, bw, _) = self.lyrics_slider;
                let ratio = (x - bx as i32) as f64 / bw.max(1) as f64;
                self.set_lyrics_offset(crate::lyrics_view::offset_from_ratio(ratio));
            }
            SliderDrag::Volume => {
                let vol = self.theme.volume_from_x(x, scale);
                self.state.config.write().volume = vol;
                self.audio.send(PlayerCommand::SetVolume(vol));
                self.dirty_main = true;
            }
            SliderDrag::Balance => {
                let bal = self.theme.balance_from_x(x, scale);
                self.state.config.write().balance = bal;
                self.audio.send(PlayerCommand::SetBalance(bal));
                self.dirty_main = true;
            }
            SliderDrag::Seek => {
                let ratio = self.theme.seek_ratio_from_x(x, scale);
                let dur = *self.state.duration_ms.read();
                let ms = (dur as f64 * ratio) as i64;
                self.audio.send(PlayerCommand::SeekMs(ms));
                self.dirty_main = true;
            }
            SliderDrag::EqBand(index) => {
                let db = self.theme.eq_db_from_y(y, scale);
                self.state.equalizer.write().set_band_db(index, db);
                self.eq_preset = None;
                self.dirty_eq = true;
            }
            SliderDrag::EqPreamp => {
                let db = self.theme.eq_db_from_y(y, scale);
                self.state.equalizer.write().preamp_db = db.clamp(-12.0, 12.0);
                self.eq_preset = None;
                self.dirty_eq = true;
            }
            SliderDrag::Crossfade => {
                let ms = self.theme.crossfade_ms_from_x(x, scale);
                if ms != self.mix_ms || self.mix_enabled != (ms > 0) {
                    self.set_crossfade_ms(ms);
                }
            }
            SliderDrag::NormalizeTarget => {
                let lufs = rustamp_core::sync::normalize_lufs_from_ratio(
                    self.theme.settings_slider_ratio(x, scale),
                );
                self.set_normalize_target(lufs);
            }
            SliderDrag::BpmTarget => {
                let bpm = rustamp_core::sync::bpm_from_ratio(self.theme.settings_slider_ratio(x, scale));
                self.set_bpm_target(bpm);
            }
            SliderDrag::DjBars => {
                let r = self.theme.settings_slider_ratio(x, scale);
                let n = rustamp_core::dj::DJ_BARS.len() - 1;
                let i = (r * n as f64).round() as usize;
                self.set_dj_bars(rustamp_core::dj::DJ_BARS[i.min(n)]);
            }
            SliderDrag::UiScale => {
                let new_percent =
                    AppConfig::clamp_ui_scale_percent(self.theme.ui_scale_from_x(x, scale));
                let changed = {
                    let mut cfg = self.state.config.write();
                    if cfg.ui_scale_percent != new_percent {
                        cfg.ui_scale_percent = new_percent;
                        true
                    } else {
                        false
                    }
                };
                if changed {
                    // Clear custom playlist size so scale change applies cleanly.
                    self.playlist_custom_size = None;
                    self.persist_config();
                    self.resize_all_windows();
                    self.mark_all_dirty();
                }
            }
        }
    }

    fn open_audio_files(&mut self) {
        if self.pending_files_rx.is_some() {
            dev_trace!(target: "rustamp_ui", "file dialog already open");
            return;
        }
        self.pending_files_rx = Some(self.dialog.request_files_channel());
        dev_trace!(target: "rustamp_ui", "requested file picker on dialog thread");
    }

    fn open_audio_folder(&mut self) {
        if self.pending_folder_rx.is_some() {
            dev_trace!(target: "rustamp_ui", "folder dialog already open");
            return;
        }
        self.pending_folder_rx = Some(self.dialog.request_folder_channel());
        dev_trace!(target: "rustamp_ui", "requested folder picker on dialog thread");
    }

    /// Append dropped files (or a folder scan result) to the playlist.
    /// Unlike `load_paths`, never triggers autoplay or rewinds the current track.
    fn add_dropped_paths(&mut self, paths: Vec<PathBuf>) -> usize {
        if paths.is_empty() {
            return 0;
        }
        let n = paths.len();
        let locations: Vec<rustamp_core::media_location::MediaLocation> = paths
            .into_iter()
            .map(rustamp_core::media_location::MediaLocation::from)
            .collect();
        self.audio.send(PlayerCommand::LoadPlaylist(locations));
        self.state.persist_library();
        self.status_message = format!("Added {n} track(s)");
        self.dirty_playlist = true;
        self.dirty_main = true;
        tracing::info!(target: "rustamp_ui", tracks = n, "added dropped paths to playlist");
        n
    }

    fn poll_file_dialogs(&mut self) {
        if let Some(rx) = self.pending_files_rx.as_ref() {
            if let Ok(paths) = rx.try_recv() {
                self.pending_files_rx = None;
                if let Some(paths) = paths {
                    let n = load_paths(&self.state, &self.audio, paths, true);
                    self.state.persist_library();
                    self.status_message = format!("Loaded {n} track(s)");
                    self.playlist_scroll = 0;
                    self.dirty_playlist = true;
                    self.dirty_main = true;
                    tracing::info!(target: "rustamp_ui", tracks = n, "loaded files from dialog");
                }
            }
        }
        if let Some(rx) = self.pending_folder_rx.as_ref() {
            if let Ok(folder) = rx.try_recv() {
                self.pending_folder_rx = None;
                if let Some(folder) = folder {
                    self.status_message = "Scanning folder…".into();
                    self.pending_folder_scan_rx = Some(spawn_scan_audio_dir(folder));
                    self.dirty_main = true;
                }
            }
        }
        if let Some(rx) = self.pending_folder_scan_rx.as_ref() {
            if let Ok(paths) = rx.try_recv() {
                self.pending_folder_scan_rx = None;
                let n = load_paths(&self.state, &self.audio, paths, true);
                self.state.persist_library();
                self.status_message = if n > 0 {
                    format!("Loaded {n} track(s) from folder")
                } else {
                    "No audio files found in folder".into()
                };
                tracing::info!(target: "rustamp_ui", tracks = n, "loaded folder scan result");
                self.playlist_scroll = 0;
                self.dirty_playlist = true;
                self.dirty_main = true;
            }
        }
        if let Some(rx) = self.pending_drop_scan_rx.as_ref() {
            if let Ok(paths) = rx.try_recv() {
                self.pending_drop_scan_rx = None;
                let n = self.add_dropped_paths(paths);
                self.status_message = if n > 0 {
                    format!("Added {n} track(s) from dropped folder")
                } else {
                    "No audio files found in dropped folder".into()
                };
            }
        }
        if let Some((track_index, rx)) = self.pending_download_rx.as_ref() {
            if let Ok(folder) = rx.try_recv() {
                let track_index = *track_index;
                self.pending_download_rx = None;
                if let Some(folder) = folder {
                    let entry = self
                        .state
                        .playlist
                        .read()
                        .entries()
                        .get(track_index)
                        .cloned();
                    match entry {
                        Some(entry) => {
                            self.status_message = "Downloading…".into();
                            self.pending_download_result_rx =
                                Some(spawn_download_entry(entry, folder));
                            self.dirty_main = true;
                        }
                        None => {
                            self.status_message = "Track no longer in playlist".into();
                        }
                    }
                } else {
                    self.status_message = "Download cancelled".into();
                }
            }
        }
        if let Some(rx) = self.pending_download_result_rx.as_ref() {
            if let Ok(result) = rx.try_recv() {
                self.pending_download_result_rx = None;
                match result {
                    Ok(dest) => {
                        self.status_message = format!("Downloaded to {}", dest.display());
                        tracing::info!(
                            target: "rustamp_ui",
                            path = %dest.display(),
                            "downloaded track"
                        );
                    }
                    Err(e) => {
                        self.status_message = format!("Download failed: {e}");
                    }
                }
                self.dirty_main = true;
            }
        }
        if let Some(rx) = self.pending_clipboard_rx.as_ref() {
            if let Ok(text) = rx.try_recv() {
                self.pending_clipboard_rx = None;
                if let Some(text) = text {
                    if let PlaylistOverlay::UrlInput {
                        buffer,
                        loading: false,
                    } = &mut self.playlist_overlay
                    {
                        *buffer = text;
                        self.status_message = "URL pasted — click Add".into();
                    }
                } else {
                    self.status_message = "Clipboard empty or unreadable".into();
                }
                self.dirty_playlist = true;
                self.dirty_main = true;
            }
        }
        if let Some(rx) = self.pending_url_load_rx.as_ref() {
            if let Ok(result) = rx.try_recv() {
                self.pending_url_load_rx = None;
                match result {
                    Ok(entries) => {
                        // Append metadata only; first track plays async on audio thread.
                        let n = apply_remote_entries(
                            &self.state,
                            &self.audio,
                            entries,
                            true,
                            false,
                        );
                        self.state.persist_library();
                        self.playlist_overlay = PlaylistOverlay::None;
                        self.playlist_scroll = 0;
                        self.dirty_playlist = true;
                        self.dirty_main = true;
                        self.status_message =
                            format!("Added {n} track(s). Audio downloads when playing.");
                        tracing::info!(
                            target: "rustamp_ui",
                            tracks = n,
                            "drive list applied from background resolve"
                        );
                    }
                    Err(e) => {
                        if let PlaylistOverlay::UrlInput { loading, .. } =
                            &mut self.playlist_overlay
                        {
                            *loading = false;
                        }
                        self.status_message = format!("URL load failed: {e}");
                        self.dirty_playlist = true;
                        self.dirty_main = true;
                    }
                }
            }
        }
    }

    /// Columna acoplada bajo la principal: ventanas cuyo borde superior toca
    /// el inferior de la anterior (con tolerancia) y que se solapan en X.
    /// Se calcula con las posiciones y tamaños actuales (antes de redimensionar).
    fn docked_column(&self) -> Vec<WinKind> {
        let tol = self.dock_threshold();
        let Some(mut prev) = self.window_rect(WinKind::Main) else {
            return Vec::new();
        };
        let mut column = vec![WinKind::Main];
        loop {
            let next = self
                .windows
                .iter()
                .filter(|(_, ws)| ws.visible && !column.contains(&ws.kind))
                .filter_map(|(_, ws)| self.window_rect(ws.kind).map(|r| (ws.kind, r)))
                .filter(|(_, r)| {
                    // Pegada al borde inferior, o montada encima (p. ej. tras
                    // un cambio de altura de la principal).
                    let bottom = prev.y + prev.h as i32;
                    // Solo las alineadas a la izquierda con la de arriba: una
                    // ventana suelta que se cruza (p. ej. Settings) no entra.
                    r.y > prev.y + tol && r.y <= bottom + tol
                        && (r.x - prev.x).abs() <= tol
                })
                .min_by_key(|(_, r)| (r.y, (r.x - prev.x).abs()));
            match next {
                Some((kind, rect)) => {
                    column.push(kind);
                    prev = rect;
                }
                None => break,
            }
        }
        column
    }

    fn resize_all_windows(&self) {
        // Al cambiar de tema o de escala cambian las alturas: las ventanas
        // acopladas en columna se vuelven a apilar sin huecos ni solapes y
        // alineadas a la izquierda con la principal.
        let column = self.docked_column();
        let main_pos = self
            .windows
            .iter()
            .find(|(_, ws)| ws.kind == WinKind::Main)
            .and_then(|(w, _)| w.outer_position().ok());
        let scale = self.scale().max(1);
        let mut heights: HashMap<WinKind, u32> = HashMap::new();
        for (window, ws) in &self.windows {
            let size = self.window_size(ws.kind);
            if ws.kind == WinKind::Playlist {
                window.set_min_inner_size(Some(LogicalSize::new(
                    MIN_PL_W.saturating_mul(scale) / 100,
                    MIN_PL_H.saturating_mul(scale) / 100,
                )));
            }
            // Keep the main window collapsed while shaded (title bar + transport row).
            let (w, h) = if ws.kind == WinKind::Main && ws.windowshade {
                (size.width, (TITLE_BAR_H + SHADED_TRANSPORT_H).saturating_mul(scale) / 100)
            } else {
                (size.width, size.height)
            };
            let _ = window.request_inner_size(LogicalSize::new(w, h));
            heights.insert(ws.kind, h);
        }
        if let (Some(origin), true) = (main_pos, column.len() > 1) {
            let mut y = origin.y + heights.get(&WinKind::Main).copied().unwrap_or(0) as i32;
            for kind in column.iter().skip(1) {
                if let Some((window, _)) = self.windows.iter().find(|(_, ws)| ws.kind == *kind) {
                    window.set_outer_position(PhysicalPosition::new(origin.x, y));
                    y += heights.get(kind).copied().unwrap_or(0) as i32;
                }
            }
        }
    }

    fn dev_status_json(&self) -> serde_json::Value {
        let pl = self.state.playlist.read();
        let cfg = self.state.config.read();
        let eq = self.state.equalizer.read();
        serde_json::json!({
            "playback": format!("{:?}", self.playback_state),
            "tracks": pl.len(),
            "current_index": pl.current_index(),
            "title": self.track_title,
            "status_message": self.status_message,
            "ui_scale": self.scale(),
            "ui_scale_percent": self.ui_scale_percent(),
            "volume": cfg.volume,
            "balance": cfg.balance,
            "position_ms": *self.state.position_ms.read(),
            "duration_ms": *self.state.duration_ms.read(),
            "shuffle": pl.shuffle(),
            "repeat": format!("{:?}", *self.state.repeat.read()),
            "playlist_scroll": self.playlist_scroll,
            "selected_tracks": pl.selected_indices(),
            "eq_enabled": eq.enabled,
            "eq_preamp_db": eq.preamp_db,
            "eq_bands_db": eq.bands_db,
            "playback_rate": self.playback_rate,
            "pitch_lock": self.pitch_lock,
            "mix_enabled": self.mix_enabled,
            "dj_enabled": self.dj_enabled,
            "dj_bars": self.dj_bars,
            "dj_status": self.dj_status,
            "dj_plan": self.dj_last_plan.as_ref().map(|p| serde_json::json!({
                "out_start_ms": p.out_start_ms,
                "in_start_ms": p.in_start_ms,
                "tempo_ratio": p.tempo_ratio,
                "fade_track_ms": p.fade_track_ms,
                "in": format!("{:?}", p.in_location),
            })),
            "reverse": self.reverse_enabled,
            "theme": self.state.config.read().theme.clone(),
            "settings_tab": self.settings_tab,
            "eq_preset": self.eq_preset,
            "preset_menu_open": self.preset_popup.is_some(),
            "tools_output": self.tools_output.clone(),
            "analysis": self.current_full.clone(),
            "analysis_running": self.analysis_running,
            "track_info_tags": self.track_info.as_ref().map(|i| i.tags.len()),
            "track_info_cover": self.track_info.as_ref().map(|i| i.cover.is_some()),
            "tools_progress": self.tools_progress.as_ref().map(|p| p.snapshot()),
            "batch_progress": self.batch_progress.as_ref().map(|p| p.snapshot()),
            "user_presets": self.user_presets.presets.iter().map(|p| p.name.clone()).collect::<Vec<_>>(),
        })
    }

    fn execute_dev_command(
        &mut self,
        event_loop: &ActiveEventLoop,
        cmd: DevCommand,
    ) -> DevResponse {
        dev_trace!(target: "rustamp_ui", ?cmd, "execute dev command");
        match cmd {
            DevCommand::Ping => DevResponse::ok("pong"),
            DevCommand::TypeText { text } => {
                for ch in text.chars() {
                    let key = if ch == ' ' { Key::Named(NamedKey::Space) } else { Key::Character(ch.to_string().into()) };
                    if !self.handle_tools_text_key(&key, ElementState::Pressed) {
                        return DevResponse::err("no text box has focus");
                    }
                }
                DevResponse::ok("typed")
            }
            DevCommand::PressKey { name } => {
                let key = match name.as_str() {
                    "tab" => Key::Named(NamedKey::Tab),
                    "enter" => Key::Named(NamedKey::Enter),
                    "escape" => Key::Named(NamedKey::Escape),
                    "backspace" => Key::Named(NamedKey::Backspace),
                    other => return DevResponse::err(format!("unknown key {other}")),
                };
                if !self.handle_tools_text_key(&key, ElementState::Pressed) {
                    return DevResponse::err("no text box has focus");
                }
                DevResponse::ok("pressed")
            }
            DevCommand::PresetClick { x, y } => {
                if self.preset_popup.is_none() {
                    return DevResponse::err("preset menu not open");
                }
                match self.preset_item_at(x, y) {
                    Some(item) => {
                        self.preset_popup_click(item);
                        DevResponse::ok(format!("{item:?}"))
                    }
                    None => DevResponse::err("no item there"),
                }
            }
            DevCommand::PresetKey { text, key } => {
                let Some(name) = self.preset_popup.as_ref().and_then(|p| p.naming.clone()) else {
                    return DevResponse::err("not naming");
                };
                match key.as_str() {
                    "enter" => {
                        let eq = *self.state.equalizer.read();
                        let saved = self.user_presets.upsert(&name, &eq);
                        self.save_user_presets();
                        self.eq_preset = Some(saved.clone());
                        self.resize_preset_popup(None);
                        DevResponse::ok(saved)
                    }
                    "escape" => {
                        self.resize_preset_popup(None);
                        DevResponse::ok("cancel")
                    }
                    _ => {
                        if let Some(p) = self.preset_popup.as_mut() {
                            p.naming = Some(format!("{name}{text}"));
                            p.window.request_redraw();
                        }
                        DevResponse::ok("typed")
                    }
                }
            }
            DevCommand::RunLibraryAction { action } => {
                let action = match action.as_str() {
                    "rename" => LibraryAction::Rename,
                    "organize" => LibraryAction::Organize,
                    "consolidate" => LibraryAction::Consolidate,
                    "complete" => LibraryAction::Complete,
                    "dedupe" => LibraryAction::Dedupe,
                    _ => return DevResponse::err("unknown action"),
                };
                if let Ok(root) = std::env::var("RUSTAMP_LIBRARY") {
                    self.tools_root = PathBuf::from(&root);
                    self.tools_panel.set_root(PathBuf::from(root));
                }
                self.run_library_action(action);
                DevResponse::ok(self.tools_output.clone())
            }
            DevCommand::RunPlaylistAnalysis => {
                self.run_playlist_analysis();
                DevResponse::ok(self.status_message.clone())
            }
            DevCommand::SubmitUrlDialog { url } => {
                self.open_url_dialog();
                if let PlaylistOverlay::UrlInput { buffer, .. } = &mut self.playlist_overlay {
                    *buffer = url;
                }
                self.submit_url_input();
                DevResponse::ok(self.status_message.clone())
            }
            DevCommand::ScrollTrackInfo { px } => {
                self.scroll_track_info(px);
                DevResponse::ok(format!("scroll {}", self.info_scroll))
            }
            DevCommand::CancelProgress => {
                for p in [&self.tools_progress, &self.batch_progress].into_iter().flatten() {
                    p.cancel();
                }
                DevResponse::ok("cancel requested")
            }
            DevCommand::Quit => {
                self.request_quit(event_loop);
                DevResponse::ok("bye")
            }
            DevCommand::Status => DevResponse::ok_data("status", self.dev_status_json()),
            DevCommand::LoadFile { path } => {
                if !path.exists() {
                    return DevResponse::err(format!("path not found: {}", path.display()));
                }
                let n = load_paths(&self.state, &self.audio, vec![path.clone()], true);
                self.status_message = format!("Loaded {n} track(s)");
                self.playlist_scroll = 0;
                DevResponse::ok_data(
                    "loaded file",
                    serde_json::json!({ "path": path, "tracks": n }),
                )
            }
            DevCommand::LoadFiles { paths } => {
                let n = load_paths(&self.state, &self.audio, paths, true);
                self.status_message = format!("Loaded {n} track(s)");
                self.playlist_scroll = 0;
                DevResponse::ok_data("loaded files", serde_json::json!({ "tracks": n }))
            }
            DevCommand::LoadFolder { path } => {
                // Handled asynchronously in poll_dev_commands — should not reach here.
                DevResponse::err(format!("internal: sync LoadFolder for {}", path.display()))
            }
            DevCommand::LoadUrl { url } => {
                DevResponse::err(format!("internal: sync LoadUrl for {url}"))
            }
            DevCommand::Play => {
                self.audio.send(PlayerCommand::Play);
                DevResponse::ok("play")
            }
            DevCommand::Pause => {
                self.audio.send(PlayerCommand::Pause);
                DevResponse::ok("pause")
            }
            DevCommand::Stop => {
                self.audio.send(PlayerCommand::Stop);
                DevResponse::ok("stop")
            }
            DevCommand::Next => {
                self.audio.send(PlayerCommand::Next);
                DevResponse::ok("next")
            }
            DevCommand::Previous => {
                self.audio.send(PlayerCommand::Previous);
                DevResponse::ok("previous")
            }
            DevCommand::PlayIndex { index } => {
                if play_playlist_index(&self.state, &self.audio, index) {
                    self.status_message = format!("Playing track {}", index + 1);
                    self.ensure_playlist_visible(index);
                    DevResponse::ok(format!("playing index {index}"))
                } else {
                    DevResponse::err(format!("invalid playlist index: {index}"))
                }
            }
            DevCommand::SetVolume { volume } => {
                self.state.config.write().volume = volume;
                self.audio.send(PlayerCommand::SetVolume(volume));
                DevResponse::ok_data("volume set", serde_json::json!({ "volume": volume }))
            }
            DevCommand::SetBalance { balance } => {
                self.state.config.write().balance = balance;
                self.audio.send(PlayerCommand::SetBalance(balance));
                DevResponse::ok_data("balance set", serde_json::json!({ "balance": balance }))
            }
            DevCommand::Seek { ms } => {
                self.audio.send(PlayerCommand::SeekMs(ms as i64));
                DevResponse::ok_data("seek", serde_json::json!({ "ms": ms }))
            }
            DevCommand::SeekRelative { delta_ms } => {
                self.audio.send(PlayerCommand::SeekRelativeMs(delta_ms));
                DevResponse::ok_data("seek relative", serde_json::json!({ "delta_ms": delta_ms }))
            }
            DevCommand::SetEqBand { index, db } => {
                if index >= 10 {
                    return DevResponse::err(format!("eq band index out of range: {index}"));
                }
                self.state.equalizer.write().set_band_db(index, db);
                DevResponse::ok_data(
                    "eq band set",
                    serde_json::json!({ "index": index, "db": db }),
                )
            }
            DevCommand::SetEqPreamp { db } => {
                self.state.equalizer.write().preamp_db = db.clamp(-12.0, 12.0);
                DevResponse::ok_data("eq preamp set", serde_json::json!({ "db": db }))
            }
            DevCommand::SetEqEnabled { enabled } => {
                self.state.equalizer.write().enabled = enabled;
                self.state.config.write().eq_enabled = enabled;
                self.audio.send(PlayerCommand::SetEqEnabled(enabled));
                DevResponse::ok_data("eq enabled", serde_json::json!({ "enabled": enabled }))
            }
            DevCommand::ToggleShuffle => {
                let shuffle = self.state.toggle_shuffle();
                self.audio.send(PlayerCommand::SetShuffle(shuffle));
                DevResponse::ok_data("shuffle toggled", serde_json::json!({ "shuffle": shuffle }))
            }
            DevCommand::CycleRepeat => {
                let mode = self.state.cycle_repeat();
                self.audio.send(PlayerCommand::SetRepeat(mode));
                DevResponse::ok_data("repeat cycled", serde_json::json!({ "repeat": format!("{mode:?}") }))
            }
            DevCommand::SetPlaylistScroll { offset } => {
                self.playlist_scroll = offset.min(self.max_playlist_scroll());
                DevResponse::ok_data(
                    "playlist scroll",
                    serde_json::json!({ "offset": self.playlist_scroll }),
                )
            }
            DevCommand::ToggleWindow { kind } => {
                let Some(parsed) = Self::parse_win_kind(&kind) else {
                    return DevResponse::err(format!(
                        "unknown window kind: {kind} (main|playlist|eq|settings|tools|speed|analysis|reverse)"
                    ));
                };
                self.toggle_window(parsed, event_loop);
                DevResponse::ok(format!("toggled {}", Self::win_kind_name(parsed)))
            }
            DevCommand::ToggleWindowshade => {
                self.toggle_windowshade();
                DevResponse::ok("toggled windowshade")
            }
            DevCommand::Windows => {
                let windows: Vec<_> = self
                    .windows
                    .iter()
                    .map(|(window, ws)| {
                        let size = window.inner_size();
                        serde_json::json!({
                            "kind": Self::win_kind_name(ws.kind),
                            "visible": ws.visible,
                            "windowshade": ws.windowshade,
                            "inner_width": size.width,
                            "inner_height": size.height,
                        })
                    })
                    .collect();
                DevResponse::ok_data("windows", serde_json::json!({ "windows": windows }))
            }
            DevCommand::AddPaths { paths } => {
                let n = self.add_dropped_paths(paths);
                let total = self.state.playlist.read().len();
                DevResponse::ok_data(
                    "added paths",
                    serde_json::json!({ "added": n, "total_tracks": total }),
                )
            }
            DevCommand::SelectTheme { index } => {
                if self.select_theme(index) {
                    let theme = self.state.config.read().theme.clone();
                    DevResponse::ok_data("theme selected", serde_json::json!({ "theme": theme }))
                } else {
                    DevResponse::err(format!("unknown theme index: {index}"))
                }
            }
            DevCommand::SelectTracks { indices } => {
                {
                    let mut pl = self.state.playlist.write();
                    for i in &indices {
                        pl.toggle_select(*i);
                    }
                }
                self.dirty_playlist = true;
                self.dirty_main = true;
                let selected = self.state.playlist.read().selected_indices();
                DevResponse::ok_data(
                    "tracks selected",
                    serde_json::json!({ "selected": selected.len(), "indices": selected }),
                )
            }
            DevCommand::RemoveSelectedTracks => {
                self.remove_selected_tracks();
                DevResponse::ok("removed selected tracks")
            }
            DevCommand::RescanLibrary => {
                let (removed, added) = self.rescan_library();
                DevResponse::ok_data(
                    "library rescanned",
                    serde_json::json!({ "removed": removed, "added": added }),
                )
            }
            DevCommand::SetPlaybackRate { rate } => {
                self.set_playback_rate(rate);
                DevResponse::ok_data(
                    "playback rate set",
                    serde_json::json!({ "rate": self.playback_rate }),
                )
            }
            DevCommand::SetPitchLock { enabled } => {
                self.pitch_lock = enabled;
                self.apply_pitch_lock();
                DevResponse::ok_data("pitch lock set", serde_json::json!({ "pitch_lock": enabled }))
            }
            DevCommand::SetReverse { enabled } => {
                self.reverse_enabled = enabled;
                self.audio.send(PlayerCommand::SetReverse(enabled));
                self.dirty_reverse = true;
                DevResponse::ok_data("reverse set", serde_json::json!({ "reverse": enabled }))
            }
            DevCommand::SetNormalizationGainDb { db } => {
                self.audio.send(PlayerCommand::SetNormalizationGainDb(db));
                DevResponse::ok_data("normalization gain set", serde_json::json!({ "db": db }))
            }
            DevCommand::SetCrossfadeMs { ms } => {
                self.set_crossfade_ms(ms);
                DevResponse::ok_data("crossfade set", serde_json::json!({ "ms": ms }))
            }
            DevCommand::RunAnalysis => {
                self.run_current_track_analysis();
                DevResponse::ok("analysis started")
            }
            DevCommand::ClickWindow { kind, x, y } => {
                let Some(parsed) = Self::parse_win_kind(&kind) else {
                    return DevResponse::err(format!(
                        "unknown window kind: {kind} (main|playlist|eq|settings|tools|speed|analysis|reverse)"
                    ));
                };
                let Some((window, _)) =
                    self.windows.iter().find(|(_, ws)| ws.kind == parsed && ws.visible)
                else {
                    return DevResponse::err(format!("window not open: {}", Self::win_kind_name(parsed)));
                };
                let id = window.id();
                // Mirror the real MouseInput path: playlist overlays consume
                // clicks before the skin button hit-test runs.
                if parsed == WinKind::Playlist && self.handle_playlist_overlay_click(x, y) {
                    return DevResponse::ok("consumed by playlist overlay");
                }
                if parsed == WinKind::Analysis && self.track_info_click(x, y) {
                    return DevResponse::ok("consumed by track info");
                }
                if parsed == WinKind::Lyrics && self.lyrics_click(x, y) {
                    return DevResponse::ok("consumed by lyrics");
                }
                if parsed == WinKind::Dj && self.dj_click(x, y) {
                    return DevResponse::ok("consumed by dj");
                }
                if parsed == WinKind::Tools && self.tools_panel_click(x, y) {
                    return DevResponse::ok("consumed by tools panel");
                }
                self.handle_mouse_press(event_loop, id, parsed, x, y);
                DevResponse::ok(format!(
                    "clicked {} at ({x}, {y})",
                    Self::win_kind_name(parsed)
                ))
            }
        }
    }

    fn poll_dev_commands(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(work) = self.pending_dev.take() {
            match work {
                PendingDevWork::FolderScan {
                    path,
                    rx,
                    response_tx,
                } => match rx.try_recv() {
                    Ok(paths) => {
                        let n = load_paths(&self.state, &self.audio, paths, true);
                        self.playlist_scroll = 0;
                        self.status_message = if n > 0 {
                            format!("Loaded {n} track(s) from folder")
                        } else {
                            "No audio files found in folder".into()
                        };
                        self.dirty_playlist = true;
                        self.dirty_main = true;
                        let _ = response_tx.send(DevResponse::ok_data(
                            "loaded folder",
                            serde_json::json!({ "path": path, "tracks": n }),
                        ));
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        self.pending_dev = Some(PendingDevWork::FolderScan {
                            path,
                            rx,
                            response_tx,
                        });
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        let _ = response_tx.send(DevResponse::err("folder scan failed"));
                    }
                },
                PendingDevWork::DropScan {
                    path,
                    rx,
                    response_tx,
                } => match rx.try_recv() {
                    Ok(paths) => {
                        let n = self.add_dropped_paths(paths);
                        self.playlist_scroll = 0;
                        let response = if n > 0 {
                            DevResponse::ok_data(
                                "added dropped folder",
                                serde_json::json!({ "path": path, "tracks": n }),
                            )
                        } else {
                            DevResponse::err("no audio files found in dropped folder")
                        };
                        let _ = response_tx.send(response);
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        self.pending_dev = Some(PendingDevWork::DropScan {
                            path,
                            rx,
                            response_tx,
                        });
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        let _ = response_tx.send(DevResponse::err("dropped folder scan failed"));
                    }
                },
                PendingDevWork::UrlResolve {
                    url,
                    rx,
                    response_tx,
                } => match rx.try_recv() {
                    Ok(result) => {
                        let response = match result {
                            Ok(entries) => {
                                let n = apply_remote_entries(
                                    &self.state,
                                    &self.audio,
                                    entries,
                                    true,
                                    true,
                                );
                                self.playlist_scroll = 0;
                                self.status_message = format!("Loaded {n} Drive track(s)");
                                self.dirty_playlist = true;
                                self.dirty_main = true;
                                DevResponse::ok_data(
                                    "loaded url",
                                    serde_json::json!({ "url": url, "tracks": n }),
                                )
                            }
                            Err(e) => {
                                self.status_message = format!("Drive load failed: {e}");
                                DevResponse::err(e)
                            }
                        };
                        let _ = response_tx.send(response);
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        self.pending_dev = Some(PendingDevWork::UrlResolve {
                            url,
                            rx,
                            response_tx,
                        });
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        let _ = response_tx.send(DevResponse::err("url resolve failed"));
                    }
                },
            }
        }

        let pending: Vec<DevRequest> = match self.dev_rx.as_ref() {
            Some(rx) => {
                let mut reqs = Vec::new();
                while let Ok(request) = rx.try_recv() {
                    reqs.push(request);
                }
                reqs
            }
            None => return,
        };
        for DevRequest { cmd, response_tx } in pending {
            if self.pending_dev.is_some() {
                let _ = response_tx.send(DevResponse::err(
                    "another async load is already in progress",
                ));
                continue;
            }
            match cmd {
                DevCommand::LoadFolder { path } => {
                    if !path.is_dir() {
                        let _ = response_tx.send(DevResponse::err(format!(
                            "not a directory: {}",
                            path.display()
                        )));
                        continue;
                    }
                    let rx = spawn_scan_audio_dir(path.clone());
                    self.pending_dev = Some(PendingDevWork::FolderScan {
                        path,
                        rx,
                        response_tx,
                    });
                    self.status_message = "Scanning folder…".into();
                }
                DevCommand::LoadUrl { url } => {
                    let rx = spawn_resolve_drive_url(url.clone());
                    self.pending_dev = Some(PendingDevWork::UrlResolve {
                        url,
                        rx,
                        response_tx,
                    });
                    self.status_message = "Resolving Drive URL…".into();
                }
                DevCommand::AddPaths { paths } if paths.iter().any(|p| p.is_dir()) => {
                    // Folder drop: scan async, append without autoplay (same as DnD).
                    if paths.len() != 1 {
                        let _ = response_tx.send(DevResponse::err(
                            "folder add expects exactly one path",
                        ));
                        continue;
                    }
                    let path = paths[0].clone();
                    let rx = spawn_scan_audio_dir(path.clone());
                    self.pending_dev = Some(PendingDevWork::DropScan {
                        path,
                        rx,
                        response_tx,
                    });
                    self.status_message = "Scanning dropped folder…".into();
                }
                other => {
                    let response = self.execute_dev_command(event_loop, other);
                    self.mark_all_dirty();
                    if response_tx.send(response).is_err() {
                        tracing::warn!(target: "rustamp_ui", "dev API response channel closed");
                    }
                }
            }
        }
    }

    fn hit_button(&self, kind: WinKind, x: i32, y: i32) -> SkinButton {
        let scale = self.scale();
        let size = match kind {
            WinKind::Playlist => self.playlist_surface_size(),
            other => self.window_size(other),
        };
        // Prefer live inner size when available.
        let size = self
            .windows
            .iter()
            .find(|(_, ws)| ws.kind == kind)
            .map(|(w, _)| w.inner_size())
            .unwrap_or(size);
        let mut button = self.theme.hit_test_with_tab(
            Self::to_window_kind(kind),
            x,
            y,
            scale,
            self.playlist_scroll,
            size.width,
            size.height,
            self.settings_tab,
        );
        // The windowshaded main window adds an icon-only transport row that the
        // skin knows nothing about: map clicks there to the transport buttons.
        if matches!(button, SkinButton::None)
            && kind == WinKind::Main
            && self
                .windows
                .iter()
                .any(|(_, ws)| ws.kind == WinKind::Main && ws.windowshade)
        {
            let s = scale.max(1) as i64;
            let title_h = (TITLE_BAR_H as i64 * s / 100) as i32;
            if y >= title_h {
                for (btn, rx, ry, rw, rh) in Self::shaded_transport_rects(scale, size.width) {
                    if x >= rx && x < rx + rw && y >= ry && y < ry + rh {
                        button = btn;
                        break;
                    }
                }
            }
        }
        dev_trace!(
            target: "rustamp_ui",
            window = Self::win_kind_name(kind),
            x,
            y,
            scale,
            ?button,
            "hit test"
        );
        button
    }

    fn absolute_playlist_index(&self, visible_row: usize) -> Option<usize> {
        let favorites = *self.state.favorites_filter.read();
        let indices = self.state.playlist.read().visible_indices(favorites);
        indices
            .get(self.playlist_scroll + visible_row)
            .copied()
    }

    fn handle_skin_button(
        &mut self,
        event_loop: &ActiveEventLoop,
        kind: WinKind,
        button: SkinButton,
        x: i32,
        y: i32,
    ) {
        // Cualquier clic en un botón repinta todas las ventanas visibles: un
        // botón puede cambiar estados que se ven en otra (EQ ON, Mix, Normalize,
        // Reverse…) y así ningún botón queda "pegado" hasta mover el ratón.
        let _ = kind;
        self.mark_all_dirty();
        match button {
            SkinButton::TitleDrag => {}
            SkinButton::Close => match kind {
                WinKind::Main => self.request_quit(event_loop),
                _ => self.toggle_window(kind, event_loop),
            },
            SkinButton::Play => {
                if self.playback_state == PlaybackState::Playing {
                    self.audio.send(PlayerCommand::Pause);
                } else {
                    self.audio.send(PlayerCommand::Play);
                }
            }
            SkinButton::Pause => self.audio.send(PlayerCommand::Pause),
            SkinButton::Stop => self.audio.send(PlayerCommand::Stop),
            SkinButton::Previous => self.audio.send(PlayerCommand::Previous),
            SkinButton::Next => self.audio.send(PlayerCommand::Next),
            SkinButton::Shuffle => {
                self.dirty_main = true;
                let shuffle = self.state.toggle_shuffle();
                self.audio.send(PlayerCommand::SetShuffle(shuffle));
                self.status_message = if shuffle {
                    "Aleatorio: activado".into()
                } else {
                    "Aleatorio: desactivado".into()
                };
            }
            SkinButton::Repeat => {
                let mode = self.state.cycle_repeat();
                self.audio.send(PlayerCommand::SetRepeat(mode));
                self.dirty_main = true;
                self.status_message = match mode {
                    rustamp_core::events::RepeatMode::Off => "Repetir: desactivado".into(),
                    rustamp_core::events::RepeatMode::All => "Repetir: toda la lista".into(),
                    rustamp_core::events::RepeatMode::One => "Repetir: una canción".into(),
                };
            }
            SkinButton::Seek => {
                self.begin_slider(SliderDrag::Seek, x, y);
            }
            SkinButton::Volume => {
                self.begin_slider(SliderDrag::Volume, x, y);
            }
            SkinButton::Balance => {
                self.begin_slider(SliderDrag::Balance, x, y);
            }
            SkinButton::EqBand(index) => {
                self.begin_slider(SliderDrag::EqBand(index), x, y);
            }
            SkinButton::EqPreamp => {
                self.begin_slider(SliderDrag::EqPreamp, x, y);
            }
            SkinButton::EqPresets => self.open_preset_popup(event_loop),
            SkinButton::EqOn => {
                let enabled = !self.state.equalizer.read().enabled;
                self.state.equalizer.write().enabled = enabled;
                self.state.config.write().eq_enabled = enabled;
                self.audio.send(PlayerCommand::SetEqEnabled(enabled));
            }
            SkinButton::PlaylistScrollBar => {
                let max = self.max_playlist_scroll();
                if max > 0 {
                    let h = self.playlist_surface_size().height;
                    self.playlist_scroll =
                        self.theme
                            .playlist_scroll_from_y(y, self.scale(), max, h);
                }
            }
            SkinButton::Windowshade => self.toggle_windowshade(),
            SkinButton::OpenFiles => self.open_audio_files(),
            SkinButton::OpenFolder => self.open_audio_folder(),
            SkinButton::OpenUrl => {
                // The playlist window may not exist yet (lazy aux windows).
                self.show_window(WinKind::Playlist, event_loop);
                self.open_url_dialog();
            }
            SkinButton::PlaylistPicker => {
                self.playlist_overlay = PlaylistOverlay::PlaylistPicker;
                self.mark_playlist_dirty();
                self.dirty_playlist = true;
            }
            SkinButton::PlaylistNew => {
                self.playlist_overlay = PlaylistOverlay::NewPlaylistMenu;
                self.mark_playlist_dirty();
            }
            SkinButton::PlaylistSort => {
                self.smart_menu = false;
                self.playlist_overlay = PlaylistOverlay::SortMenu;
                self.mark_playlist_dirty();
            }
            SkinButton::PlaylistDelete => {
                let selected = self.state.playlist.read().selected_indices();
                if selected.len() > 1 {
                    // Multi-selection: remove only the selected tracks.
                    self.playlist_overlay =
                        PlaylistOverlay::ConfirmRemoveSelected { count: selected.len() };
                    self.mark_playlist_dirty();
                    return;
                }
                let lib = self.state.library.read();
                let index = lib.active_index();
                let name = lib.active_name().to_string();
                drop(lib);
                self.playlist_overlay = PlaylistOverlay::ConfirmDelete { index, name };
                self.mark_playlist_dirty();
            }
            SkinButton::PlaylistRow(vis) => {
                if let Some(index) = self.absolute_playlist_index(vis) {
                    self.on_playlist_row_click(index);
                }
            }
            SkinButton::FavoritesFilter => {
                let on = self.state.toggle_favorites_filter();
                self.playlist_scroll = 0;
                self.dirty_playlist = true;
                self.status_message = if on {
                    "Showing favorites".into()
                } else {
                    "Showing all tracks".into()
                };
            }
            SkinButton::TogglePlaylist => self.toggle_window(WinKind::Playlist, event_loop),
            SkinButton::ToggleEq => self.toggle_window(WinKind::Eq, event_loop),
            SkinButton::ToggleTools => self.toggle_window(WinKind::Tools, event_loop),
            SkinButton::ChooseLibraryFolder => {
                self.pending_tools_folder_rx = Some(self.dialog.request_folder_channel());
                self.dirty_tools = true;
            }
            SkinButton::LibraryRescan => {
                self.rescan_library();
            }
            SkinButton::SpeedUp | SkinButton::SpeedDown => {
                let dir = if button == SkinButton::SpeedUp { 1.0 } else { -1.0 };
                let fast = self.modifiers.shift_key();
                self.step_speed(dir, fast);
                let now = Instant::now();
                self.speed_hold = Some(SpeedHold {
                    dir,
                    fast,
                    since: now,
                    next: now + Duration::from_millis(400),
                });
            }
            SkinButton::SpeedReset => self.reset_speed(),
            SkinButton::TogglePitchLock => {
                self.pitch_lock = !self.pitch_lock;
                self.apply_pitch_lock();
                self.status_message = if self.pitch_lock {
                    "Pitch bloqueado (tono constante)".into()
                } else {
                    "Pitch libre (el tono sigue a la velocidad)".into()
                };
                self.dirty_main = true;
            }
            SkinButton::ToggleReversePlayback => {
                self.reverse_enabled = !self.reverse_enabled;
                self.audio.send(PlayerCommand::SetReverse(self.reverse_enabled));
                self.dirty_main = true;
                self.dirty_reverse = true;
                self.status_message = if self.reverse_enabled {
                    "Reproducción hacia atrás activada".into()
                } else {
                    "Reproducción hacia atrás desactivada".into()
                };
            }
            SkinButton::LibraryAction(index) => {
                let action = match index {
                    0 => Some(LibraryAction::Rename),
                    1 => Some(LibraryAction::Organize),
                    2 => Some(LibraryAction::Consolidate),
                    3 => Some(LibraryAction::Complete),
                    4 => Some(LibraryAction::Dedupe),
                    5 => Some(LibraryAction::Deps),
                    _ => None,
                };
                if let Some(action) = action {
                    self.run_library_action(action);
                }
                self.dirty_tools = true;
            }
            SkinButton::ToggleSpeed => self.toggle_window(WinKind::Speed, event_loop),
            SkinButton::ToggleAnalysis => self.toggle_window(WinKind::Analysis, event_loop),
            SkinButton::ToggleLyrics => {
                self.toggle_window(WinKind::Lyrics, event_loop);
                self.maybe_load_lyrics();
            }
            SkinButton::ToggleReverse => self.toggle_window(WinKind::Reverse, event_loop),
            SkinButton::ToggleMixButton => self.toggle_mix_enabled(),
            SkinButton::DjToggle => {
                // Apagado → encender y abrir la ventana DJ. Encendido con la
                // ventana cerrada → abrirla. Encendido y abierta → apagar.
                let open = self.windows.iter().any(|(_, ws)| ws.kind == WinKind::Dj);
                if !self.dj_enabled {
                    self.toggle_dj_enabled();
                    if !open {
                        self.show_window(WinKind::Dj, event_loop);
                    }
                } else if !open && kind == WinKind::Main {
                    self.show_window(WinKind::Dj, event_loop);
                    self.dirty_main = true;
                } else {
                    self.toggle_dj_enabled();
                }
            }
            SkinButton::DjBarsSlider => {
                self.begin_slider(SliderDrag::DjBars, x, y);
            }
            SkinButton::DjBassSwap(on) => {
                if self.dj_bass_swap != on {
                    self.dj_bass_swap = on;
                    self.status_message = if on { "DJ: bass swap halfway".into() } else { "DJ: bass fades together".into() };
                    self.dj_settings_changed();
                }
            }
            SkinButton::SetSpeed(percent) => {
                let rate = (percent as f64 / 100.0).clamp(SPEED_MIN, SPEED_MAX);
                self.playback_rate = rate;
                self.audio.send(PlayerCommand::SetPlaybackRate(rate));
                self.status_message = format!("Velocidad: {rate:.2}×");
                self.dirty_speed = true;
                self.dirty_main = true;
            }
            SkinButton::RunAnalysis => {
                self.run_current_track_analysis();
            }
            SkinButton::AnalyzeAllPlaylist => {
                self.run_playlist_analysis();
            }
            SkinButton::NormalizeSlider => {
                self.begin_slider(SliderDrag::NormalizeTarget, x, y);
            }
            SkinButton::NormalizeToggle => self.toggle_normalize_enabled(),
            SkinButton::AboutLicenses => {
                self.status_message = match crate::licenses::show() {
                    Ok(p) => format!("Licenses: {}", p.display()),
                    Err(e) => format!("Could not open the licenses: {e}"),
                };
                self.dirty_main = true;
            }
            SkinButton::ScrobbleRow(i) => {
                use rustamp_tools::scrobble::{Cmd, Service};
                let v = &self.scrobble_view;
                match i {
                    0 => self.scrobbler.send(Cmd::SetEnabled(Service::ListenBrainz, !v.lb_enabled)),
                    2 => self.scrobbler.send(Cmd::SetEnabled(Service::LastFm, !v.lf_enabled)),
                    1 => match v.lb_button {
                        "Paste token" => {
                            let tx = self.scrobbler.sender();
                            self.status_message = "Checking the token with ListenBrainz…".into();
                            // Nunca leer el portapapeles en el hilo de la interfaz.
                            let _ = std::thread::Builder::new().name("clipboard".into()).spawn(move || {
                                let text = arboard::Clipboard::new().and_then(|mut c| c.get_text()).unwrap_or_default();
                                let _ = tx.send(Cmd::LbToken(text));
                            });
                        }
                        "Disconnect" => self.scrobbler.send(Cmd::Disconnect(Service::ListenBrainz)),
                        _ => {}
                    },
                    _ => match v.lf_button {
                        "Connect" => {
                            self.status_message = "Asking Last.fm…".into();
                            self.scrobbler.send(Cmd::LfConnect);
                        }
                        "I allowed it" => self.scrobbler.send(Cmd::LfFinish),
                        "Disconnect" => self.scrobbler.send(Cmd::Disconnect(Service::LastFm)),
                        _ => {}
                    },
                }
                self.dirty_settings = true;
            }
            SkinButton::LyricsOnlineToggle => {
                self.lyrics_online = !self.lyrics_online;
                self.status_message = if self.lyrics_online {
                    "Lyrics: searching LRCLIB online when there are none locally".into()
                } else {
                    "Lyrics: offline (only .lrc files and tags)".into()
                };
                self.save_session(true);
                self.dirty_settings = true;
                self.dirty_lyrics = true;
            }
            SkinButton::LyricsExtra(i) => {
                if !self.lyrics_online {
                    self.status_message = "Turn on \"Search online\" first".into();
                } else if i == 0 {
                    self.lyrics_autosave = !self.lyrics_autosave;
                    self.status_message = if self.lyrics_autosave {
                        "Lyrics found online will be saved as .lrc next to the song".into()
                    } else {
                        "Lyrics found online are not saved automatically".into()
                    };
                } else {
                    self.lyrics_analyze = !self.lyrics_analyze;
                    self.status_message = if self.lyrics_analyze {
                        "Playlist Analyze will also fetch and save lyrics".into()
                    } else {
                        "Playlist Analyze: audio only".into()
                    };
                }
                self.save_session(true);
                self.dirty_settings = true;
            }
            SkinButton::GaplessMode(on) => {
                if self.gapless != on {
                    self.gapless = on;
                    self.state.config.write().gapless = on;
                    self.status_message =
                        if on { "Without mix: gapless".into() } else { "Without mix: short gap".into() };
                    self.save_session(true);
                }
                self.dirty_settings = true;
            }
            SkinButton::NormalizeMode(album) => {
                if self.normalize_album != album {
                    self.normalize_album = album;
                    self.status_message =
                        if album { "Normalize: by album".into() } else { "Normalize: by track".into() };
                    self.apply_normalization_gain();
                    self.save_session(true);
                }
                self.dirty_settings = true;
            }
            SkinButton::TransposeSlider => self.begin_slider(SliderDrag::Transpose, x, y),
            SkinButton::PitchQuality(q) => {
                if self.stretch_quality != q {
                    self.stretch_quality = q;
                    self.audio.send(PlayerCommand::SetStretchQuality(q));
                    self.status_message = format!(
                        "Pitch quality: {}",
                        ["Fast", "Normal", "High"][q.min(2) as usize]
                    );
                    self.save_session(true);
                }
                self.dirty_settings = true;
            }
            SkinButton::BpmSlider => {
                self.begin_slider(SliderDrag::BpmTarget, x, y);
            }
            SkinButton::BpmSyncToggle | SkinButton::BpmSyncButton => self.toggle_bpm_sync_enabled(),
            SkinButton::ReverseToggle => {
                self.reverse_enabled = !self.reverse_enabled;
                self.audio.send(PlayerCommand::SetReverse(self.reverse_enabled));
                self.dirty_reverse = true;
                self.status_message = if self.reverse_enabled {
                    "Reproducción hacia atrás activada".into()
                } else {
                    "Reproducción hacia atrás desactivada".into()
                };
            }
            SkinButton::SetCrossfade(ms) => self.set_crossfade_ms(ms),
            SkinButton::CrossfadeSlider => {
                self.begin_slider(SliderDrag::Crossfade, x, y);
            }

            SkinButton::Settings => self.toggle_window(WinKind::Settings, event_loop),
            SkinButton::SettingsTab(tab) => {
                self.settings_tab = tab;
                self.dirty_settings = true;
            }
            SkinButton::SelectTheme(idx) => {
                self.select_theme(idx);
            }
            SkinButton::UiScale => {
                self.begin_slider(SliderDrag::UiScale, x, y);
            }
            SkinButton::PlaylistScrollUp => self.scroll_playlist(-1),
            SkinButton::PlaylistScrollDown => self.scroll_playlist(1),
            SkinButton::ResizeSe | SkinButton::None => {}
        }
    }

    /// Switch the active theme: swap the skin, resize windows and force a full
    /// repaint (a theme change may not alter any window size, so Resized
    /// events cannot be relied upon). Returns false for an out-of-range index.
    fn select_theme(&mut self, index: usize) -> bool {
        let Some(id) = ThemeId::all().get(index).copied() else {
            return false;
        };
        self.state.config.write().theme = id.as_str().to_string();
        self.theme = create_theme(id);
        self.playlist_custom_size = None;
        self.persist_config();
        self.resize_all_windows();
        // Reskin every visible window immediately (settings list included).
        self.mark_all_dirty();
        self.status_message = format!("Theme: {}", id.display_name());
        true
    }

    fn window_rect(&self, kind: WinKind) -> Option<WindowRect> {
        let (window, ws) = self.windows.iter().find(|(_, ws)| ws.kind == kind)?;
        if !ws.visible {
            return None;
        }
        let pos = window.outer_position().ok()?;
        let size = window.outer_size();
        Some(WindowRect {
            x: pos.x,
            y: pos.y,
            w: size.width,
            h: size.height,
        })
    }

    fn dock_threshold(&self) -> i32 {
        self.state.config.read().dock_pixels.max(8) as i32
    }

    /// Collect docked companions (edge-touching, transitive) relative to `primary`.
    fn docked_group_offsets(&self, primary: WinKind) -> Vec<(WinKind, i32, i32)> {
        let tol = self.dock_threshold();
        let Some(origin) = self.window_rect(primary) else {
            return Vec::new();
        };
        let mut group = Vec::new();
        let mut stack = vec![primary];
        let mut seen = vec![primary];
        while let Some(kind) = stack.pop() {
            let Some(rect) = self.window_rect(kind) else {
                continue;
            };
            for other in [
                WinKind::Main,
                WinKind::Eq,
                WinKind::Playlist,
                WinKind::Settings,
                WinKind::Tools,
                WinKind::Speed,
                WinKind::Analysis,
                WinKind::Reverse,
                WinKind::Lyrics,
                WinKind::Dj,
            ] {
                if seen.contains(&other) {
                    continue;
                }
                let Some(ore) = self.window_rect(other) else {
                    continue;
                };
                if WindowRect::edges_touch(&rect, &ore, tol) {
                    seen.push(other);
                    stack.push(other);
                    if other != primary {
                        group.push((other, ore.x - origin.x, ore.y - origin.y));
                    }
                }
            }
        }
        group
    }

    fn apply_window_move_with_snap(
        &mut self,
        kind: WinKind,
        proposed: PhysicalPosition<i32>,
        // When true (mouse-up), allow re-docking against any other window.
        allow_redock: bool,
    ) -> PhysicalPosition<i32> {
        let Some(size) = self
            .windows
            .iter()
            .find(|(_, ws)| ws.kind == kind)
            .map(|(w, _)| w.outer_size())
        else {
            return proposed;
        };

        let exclude: Vec<WinKind> = if allow_redock {
            vec![kind]
        } else if let Some(drag) = self.window_drag.as_ref() {
            drag.snap_exclude.clone()
        } else {
            vec![kind]
        };

        let anchors: Vec<WindowRect> = [WinKind::Main, WinKind::Eq, WinKind::Playlist, WinKind::Tools, WinKind::Speed, WinKind::Analysis, WinKind::Reverse, WinKind::Lyrics, WinKind::Dj]
            .into_iter()
            .filter(|k| !exclude.contains(k))
            .filter_map(|k| self.window_rect(k))
            .collect();
        let snapped = dock_position(
            proposed,
            (size.width, size.height),
            &anchors,
            self.dock_threshold(),
        );

        if let Some((window, _)) = self.windows.iter().find(|(_, ws)| ws.kind == kind) {
            let _ = window.set_outer_position(snapped);
        }
        if kind == WinKind::Main {
            self.main_pos = snapped;
        }

        // Move docked companions with the primary (Main group drag).
        if let Some(drag) = self.window_drag.as_ref() {
            if drag.kind == kind {
                let companions = drag.group.clone();
                for (ckind, ox, oy) in companions {
                    if let Some((window, _)) =
                        self.windows.iter().find(|(_, ws)| ws.kind == ckind)
                    {
                        let _ = window.set_outer_position(PhysicalPosition::new(
                            snapped.x + ox,
                            snapped.y + oy,
                        ));
                    }
                }
            }
        }

        if let Some(drag) = self.window_drag.as_mut() {
            if drag.kind == kind {
                drag.last_pos = snapped;
            }
        }
        snapped
    }

    /// Zona de redimensionado bajo el cursor (solo la playlist cambia de tamaño):
    /// la esquina inferior derecha y los bordes derecho e inferior.
    fn resize_dir_at(&self, window_id: WindowId, kind: WinKind, x: i32, y: i32) -> Option<ResizeDirection> {
        if kind != WinKind::Playlist {
            return None;
        }
        let size = self.windows.iter().find(|(w, _)| w.id() == window_id)?.0.inner_size();
        let (w, h) = (size.width as i32, size.height as i32);
        let edge = Self::spi(5, self.scale().max(1)).max(4);
        let corner = edge * 3;
        let near_right = x >= w - edge;
        let near_bottom = y >= h - edge;
        if self.hit_button(kind, x, y) == SkinButton::ResizeSe
            || (x >= w - corner && y >= h - corner && (near_right || near_bottom))
        {
            Some(ResizeDirection::SouthEast)
        } else if near_right && y > edge * 4 {
            Some(ResizeDirection::East)
        } else if near_bottom {
            Some(ResizeDirection::South)
        } else {
            None
        }
    }

    fn handle_mouse_press(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        kind: WinKind,
        x: i32,
        y: i32,
    ) {
        // Bordes y esquina de la playlist: redimensionar.
        if let Some(dir) = self.resize_dir_at(window_id, kind, x, y) {
            if let Some((window, _)) = self.windows.iter().find(|(w, _)| w.id() == window_id) {
                if let Err(err) = window.drag_resize_window(dir) {
                    tracing::warn!(target: "rustamp_ui", error = %err, "drag_resize_window failed");
                }
            }
            return;
        }
        let button = self.hit_button(kind, x, y);
        if button == SkinButton::TitleDrag {
            let last_pos = self
                .windows
                .iter()
                .find(|(w, _)| w.id() == window_id)
                .and_then(|(w, _)| w.outer_position().ok())
                .unwrap_or(self.main_pos);
            let cluster = self.docked_group_offsets(kind);
            // While dragging, never magnetically snap to the windows we started docked to —
            // that was freezing the cluster in place.
            let mut snap_exclude = vec![kind];
            snap_exclude.extend(cluster.iter().map(|(k, _, _)| *k));
            // Only the main player pulls the whole docked group; EQ/Playlist can be
            // dragged away alone to undock.
            let group = if kind == WinKind::Main {
                cluster
            } else {
                Vec::new()
            };
            self.window_drag = Some(WindowDrag {
                kind,
                last_pos,
                group,
                snap_exclude,
            });
            if let Some((window, _)) = self.windows.iter().find(|(w, _)| w.id() == window_id) {
                if let Err(err) = window.drag_window() {
                    tracing::warn!(target: "rustamp_ui", error = %err, "drag_window failed");
                    self.window_drag = None;
                }
            }
            return;
        }
        if button == SkinButton::ResizeSe {
            if let Some((window, _)) = self.windows.iter().find(|(w, _)| w.id() == window_id) {
                if let Err(err) = window.drag_resize_window(ResizeDirection::SouthEast) {
                    tracing::warn!(target: "rustamp_ui", error = %err, "drag_resize_window failed");
                }
            }
            return;
        }
        self.handle_skin_button(event_loop, kind, button, x, y);
    }

    fn on_playlist_row_click(&mut self, index: usize) {
        const DOUBLE_CLICK_MS: u128 = 400;
        let now = Instant::now();
        let is_double = self
            .last_playlist_click
            .map(|(t, i)| i == index && now.duration_since(t).as_millis() <= DOUBLE_CLICK_MS)
            .unwrap_or(false);

        if self.modifiers.control_key() {
            // Ctrl+click: toggle the track in the multi-selection.
            self.state.playlist.write().toggle_select(index);
            self.playlist_anchor = Some(index);
        } else if self.modifiers.shift_key() {
            // Shift+click: select the range from the anchor to this track.
            let anchor = self.playlist_anchor.unwrap_or(index);
            self.state.playlist.write().select_range(anchor, index);
        } else {
            self.state.playlist.write().select_only(index);
            self.playlist_anchor = Some(index);
        }
        self.playlist_drag_from = if self.modifiers.control_key() || self.modifiers.shift_key() {
            // Drag-reorder only makes sense for a single, plain click.
            None
        } else {
            Some(index)
        };
        self.dirty_playlist = true;

        if is_double {
            self.last_playlist_click = None;
            self.play_selected_or_index(Some(index));
        } else {
            self.last_playlist_click = Some((now, index));
            self.status_message = format!("Selected track {}", index + 1);
            self.dirty_main = true;
        }
    }

    fn play_selected_or_index(&mut self, index: Option<usize>) {
        let index = index.or_else(|| {
            self.state
                .playlist
                .read()
                .selected_indices()
                .into_iter()
                .next()
        });
        if let Some(index) = index {
            if play_playlist_index(&self.state, &self.audio, index) {
                self.status_message = format!("Playing track {}", index + 1);
                self.ensure_playlist_visible(index);
                self.dirty_playlist = true;
                self.dirty_main = true;
            }
        }
    }

    fn remove_selected_tracks(&mut self) {
        let selected = self.state.playlist.read().selected_indices();
        if selected.is_empty() {
            return;
        }
        let n = selected.len();
        self.state.playlist.write().remove_selected();
        self.state.persist_library();
        self.playlist_drag_from = None;
        self.last_playlist_click = None;
        self.status_message = if n == 1 {
            "Removed track from playlist".into()
        } else {
            format!("Removed {n} tracks from playlist")
        };
        self.dirty_playlist = true;
        self.dirty_main = true;
    }

    fn handle_playlist_drag_at(&mut self, x: i32, y: i32) {
        let Some(from) = self.playlist_drag_from else {
            return;
        };
        if let SkinButton::PlaylistRow(vis) = self.hit_button(WinKind::Playlist, x, y) {
            if let Some(to) = self.absolute_playlist_index(vis) {
                if to != from {
                    self.state.playlist.write().move_to(from, to);
                    self.playlist_drag_from = Some(to);
                    self.dirty_playlist = true;
                    self.dirty_main = true;
                }
            }
        }
    }

    /// Teclas para la casilla con foco del editor de etiquetas (Tools).
    fn handle_tools_text_key(&mut self, key: &Key, key_state: ElementState) -> bool {
        use crate::tools_panel::KeyIn;
        if self.tools_panel.focus.is_none() || !self.windows.iter().any(|(_, ws)| ws.kind == WinKind::Tools && ws.visible) {
            return false;
        }
        if key_state != ElementState::Pressed {
            return true;
        }
        let ctrl = self.modifiers.control_key() || self.modifiers.alt_key();
        let k = match key {
            Key::Named(NamedKey::Backspace) => KeyIn::Backspace,
            Key::Named(NamedKey::Tab) | Key::Named(NamedKey::Enter) => KeyIn::Next,
            Key::Named(NamedKey::Escape) => KeyIn::Escape,
            Key::Named(NamedKey::Space) => KeyIn::Text(" "),
            Key::Character(c) if !ctrl => KeyIn::Text(c.as_str()),
            _ => return true,
        };
        self.tools_panel.key(k);
        self.dirty_tools = true;
        true
    }

    fn handle_key(&mut self, event_loop: &ActiveEventLoop, key: Key, key_state: ElementState) {
        if self.handle_tools_text_key(&key, key_state) {
            return;
        }
        // URL modal captures keyboard (paste / type / enter / esc).
        if self.handle_rename_key(&key, key_state) {
            return;
        }
        if self.handle_url_input_key(&key, key_state) {
            return;
        }

        if key_state != ElementState::Pressed {
            return;
        }

        // Playlist selection shortcuts (skip when any overlay is open).
        if matches!(self.playlist_overlay, PlaylistOverlay::None) {
            if matches!(key, Key::Named(NamedKey::Enter)) {
                self.play_selected_or_index(None);
                return;
            }
            if matches!(key, Key::Named(NamedKey::Delete)) {
                self.remove_selected_tracks();
                return;
            }
        }

        let is_char = |k: &Key, letter: &str| {
            matches!(k, Key::Character(c) if c.as_str().eq_ignore_ascii_case(letter))
        };

        if is_char(&key, "z") {
            self.audio.send(PlayerCommand::Previous);
        } else if is_char(&key, "x") {
            self.audio.send(PlayerCommand::Play);
        } else if is_char(&key, "c") {
            self.audio.send(PlayerCommand::Pause);
        } else if is_char(&key, "v") {
            self.audio.send(PlayerCommand::Stop);
        } else if is_char(&key, "b") {
            self.audio.send(PlayerCommand::Next);
        } else if is_char(&key, "r") {
            self.state.cycle_repeat();
        } else if is_char(&key, "s") {
            self.state.toggle_shuffle();
        } else if matches!(key, Key::Named(NamedKey::ArrowLeft)) {
            self.audio.send(PlayerCommand::SeekRelativeMs(-5000));
        } else if matches!(key, Key::Named(NamedKey::ArrowRight)) {
            self.audio.send(PlayerCommand::SeekRelativeMs(5000));
        } else if matches!(key, Key::Named(NamedKey::ArrowUp)) {
            let mut cfg = self.state.config.write();
            cfg.volume = cfg.volume.saturating_add(5).min(255);
            self.audio.send(PlayerCommand::SetVolume(cfg.volume));
        } else if matches!(key, Key::Named(NamedKey::ArrowDown)) {
            let mut cfg = self.state.config.write();
            cfg.volume = cfg.volume.saturating_sub(5);
            self.audio.send(PlayerCommand::SetVolume(cfg.volume));
        }

        if self.modifiers.control_key() {
            if is_char(&key, "o") {
                self.open_audio_files();
            } else if is_char(&key, "l") {
                self.open_audio_folder();
            } else if is_char(&key, "w") {
                self.toggle_windowshade();
            } else if is_char(&key, "d") {
                self.doublesize = !self.doublesize;
                self.state.config.write().doublesize = self.doublesize;
                self.resize_all_windows();
            } else if is_char(&key, "t") {
                self.state.cycle_time_display();
            }
        }

        // Velocidad: teclas "+" / "-" (paso 0.01×; con Ctrl, 0.10×).
        // Shift no sirve aquí: en muchos teclados "+" ya lleva Shift.
        if is_char(&key, "+") {
            self.step_speed(1.0, self.modifiers.control_key());
            return;
        }
        if is_char(&key, "-") {
            self.step_speed(-1.0, self.modifiers.control_key());
            return;
        }

        if self.modifiers.alt_key() {
            if is_char(&key, "w") {
                self.toggle_window(WinKind::Main, event_loop);
            } else if is_char(&key, "e") {
                self.toggle_window(WinKind::Playlist, event_loop);
            } else if is_char(&key, "g") {
                self.toggle_window(WinKind::Eq, event_loop);
            } else if is_char(&key, "s") {
                self.toggle_window(WinKind::Settings, event_loop);
            } else if is_char(&key, "t") {
                self.toggle_window(WinKind::Tools, event_loop);
            } else if is_char(&key, "1") {
                self.step_speed(1.0, false);
            } else if is_char(&key, "2") {
                self.toggle_window(WinKind::Analysis, event_loop);
            } else if is_char(&key, "l") {
                self.toggle_window(WinKind::Lyrics, event_loop);
                self.maybe_load_lyrics();
            } else if is_char(&key, "3") {
                self.toggle_normalize_enabled();
            } else if is_char(&key, "4") {
                self.toggle_bpm_sync_enabled();
            } else if is_char(&key, "5") {
                self.reverse_enabled = !self.reverse_enabled;
                self.audio.send(PlayerCommand::SetReverse(self.reverse_enabled));
                self.dirty_main = true;
                self.status_message = if self.reverse_enabled {
                    "Reproducción hacia atrás activada".into()
                } else {
                    "Reproducción hacia atrás desactivada".into()
                };
            } else if is_char(&key, "6") {
                self.toggle_mix_enabled();
            } else if is_char(&key, "r") {
                self.reverse_enabled = !self.reverse_enabled;
                self.audio.send(PlayerCommand::SetReverse(self.reverse_enabled));
                self.dirty_reverse = true;
                self.status_message = if self.reverse_enabled {
                    "Reproducción hacia atrás activada".into()
                } else {
                    "Reproducción hacia atrás desactivada".into()
                };
            } else if is_char(&key, "a") {
                self.run_current_track_analysis();
                self.toggle_window(WinKind::Analysis, event_loop);
            }
        }
    }


    // ── Herramientas: velocidad, análisis, normalización, BPM sync ─────

    /// Aplica (o quita) el bloqueo de pitch en el motor.
    fn apply_pitch_lock(&self) {
        self.audio.send(PlayerCommand::SetPitchLock(self.pitch_lock));
    }

    /// Sube (`dir` = 1) o baja (`dir` = -1) la velocidad un paso.
    fn step_speed(&mut self, dir: f64, fast: bool) {
        let step = if fast { SPEED_STEP_FAST } else { SPEED_STEP };
        self.set_playback_rate(self.playback_rate + dir * step);
        self.status_message = format!("Velocidad: {:.2}×", self.playback_rate);
    }

    fn reset_speed(&mut self) {
        self.speed_hold = None;
        self.set_playback_rate(1.0);
        self.status_message = "Velocidad: 1.00×".into();
    }

    /// Mientras se mantiene pulsado +/−: primer repetido a los 400 ms y luego
    /// cada vez más rápido (120 → 60 → 30 ms).
    fn repeat_speed_hold(&mut self) {
        let Some(mut hold) = self.speed_hold else { return };
        let now = Instant::now();
        if now < hold.next {
            return;
        }
        self.step_speed(hold.dir, hold.fast);
        let held = now.duration_since(hold.since);
        let interval = if held < Duration::from_millis(1500) {
            120
        } else if held < Duration::from_millis(3000) {
            60
        } else {
            30
        };
        hold.next = now + Duration::from_millis(interval);
        self.speed_hold = Some(hold);
        let at_limit = (self.playback_rate <= SPEED_MIN + 1e-9 && hold.dir < 0.0)
            || (self.playback_rate >= SPEED_MAX - 1e-9 && hold.dir > 0.0);
        if at_limit {
            self.speed_hold = None;
        }
    }

    /// Cambia la velocidad de reproducción y refleja el estado en la UI.
    /// Se redondea a centésimas para que los pasos de 0.01× no acumulen error.
    fn set_playback_rate(&mut self, rate: f64) {
        let rate = ((rate * 100.0).round() / 100.0).clamp(SPEED_MIN, SPEED_MAX);
        self.playback_rate = rate;
        self.audio.send(PlayerCommand::SetPlaybackRate(rate));
        self.dirty_speed = true;
        self.dirty_main = true;
    }

    /// Ruta local de la pista actual (si la hay).
    fn current_track_path(&self) -> Option<PathBuf> {
        self.state
            .current_location
            .read()
            .as_ref()
            .and_then(|location| location.as_path().map(|path| path.to_path_buf()))
    }

    /// Activa/desactiva el crossfade (Mix) desde cualquier punto de entrada.
    /// Duración del crossfade (0–30 s). 0 apaga la mezcla; cualquier otro
    /// valor la enciende con esa duración.
    fn set_normalize_target(&mut self, lufs: f64) {
        let lufs = rustamp_core::sync::clamp_normalize_lufs(lufs);
        if (lufs - self.normalize_target_lufs).abs() < 0.01 {
            return;
        }
        self.normalize_target_lufs = lufs;
        self.dirty_normalize = true;
        self.dirty_settings = true;
        self.apply_normalization_gain();
        if !self.normalize_enabled {
            self.status_message = format!("Normalize target: {lufs:.1} LUFS");
            self.persist_config();
        }
    }

    fn set_bpm_target(&mut self, bpm: f64) {
        let bpm = rustamp_core::sync::clamp_bpm(bpm);
        if (bpm - self.bpm_sync_target_bpm).abs() < 0.01 {
            return;
        }
        self.bpm_sync_target_bpm = bpm;
        self.dirty_bpm_sync = true;
        self.dirty_settings = true;
        if self.bpm_sync_enabled && self.current_bpm.is_some() {
            self.apply_bpm_sync();
        } else {
            self.status_message = format!("BPM sync target: {bpm:.0} BPM");
            self.persist_config();
        }
    }

    fn set_crossfade_ms(&mut self, ms: u32) {
        let ms = ms.min(rustamp_core::session::MAX_CROSSFADE_MS);
        if ms > 0 {
            self.mix_ms = ms;
        }
        self.mix_enabled = ms > 0;
        self.audio.send(PlayerCommand::SetCrossfadeMs(ms));
        self.dirty_mix = true;
        self.dirty_main = true;
        self.dirty_settings = true;
        self.status_message = if ms > 0 {
            format!("Crossfade: {}", rustamp_skin::theme::crossfade_label(ms))
        } else {
            "Mezcla desactivada".into()
        };
    }

    /// ¿Falta analizar `path` (o le falta la rejilla de beats con modo DJ)?
    fn needs_analysis(&self, path: &std::path::Path) -> bool {
        match self.analysis_cache.get_full(path) {
            None => true,
            Some(full) => self.dj_enabled && !full.has_beat_grid(),
        }
    }

    fn toggle_dj_enabled(&mut self) {
        self.dj_enabled = !self.dj_enabled;
        if self.dj_enabled && !self.mix_enabled {
            // El modo DJ mezcla: enciende Mix si estaba apagado.
            self.toggle_mix_enabled();
        }
        self.status_message = if self.dj_enabled {
            format!("Modo DJ activado ({} compases)", self.dj_bars)
        } else {
            "Modo DJ desactivado".into()
        };
        if !self.dj_enabled && self.windows.iter().any(|(_, ws)| ws.kind == WinKind::Dj) {
            self.destroy_window(WinKind::Dj);
        }
        if self.dj_enabled {
            if let Some(p) = self.current_track_path() {
                if self.needs_analysis(&p) {
                    self.start_analysis(p);
                }
            }
        }
        self.dj_settings_changed();
    }

    fn set_dj_bars(&mut self, bars: u32) {
        if !rustamp_core::dj::DJ_BARS.contains(&bars) || bars == self.dj_bars {
            return;
        }
        self.dj_bars = bars;
        self.status_message = format!("DJ: mezcla de {bars} compases");
        self.dj_settings_changed();
    }

    fn dj_settings_changed(&mut self) {
        self.dirty_settings = true;
        self.dirty_dj = true;
        self.dirty_main = true;
        self.dj_last_plan = None;
        self.update_dj_plan();
        self.save_session(true);
    }

    /// Datos DJ de una pista (rejilla del análisis + cues manuales).
    fn dj_track(&self, path: &std::path::Path) -> Option<rustamp_core::dj::DjTrack> {
        let full = self.analysis_cache.get_full(path)?;
        if !full.has_beat_grid() {
            return None;
        }
        let cue = self.dj_cues.get(&path.display().to_string()).copied().unwrap_or_default();
        Some(rustamp_core::dj::DjTrack {
            beats: full.beats_s(),
            downbeat: full.downbeat as usize,
            confidence: full.beat_confidence.unwrap_or(0.0),
            duration_s: full.duration_s,
            bpm: full.bpm,
            auto_in_s: full.mix_in_s,
            auto_out_s: full.mix_out_s,
            cue_in_s: cue.in_ms.map(|v| v as f64 / 1000.0),
            cue_out_s: cue.out_ms.map(|v| v as f64 / 1000.0),
        })
    }

    /// Próxima pista local según la lista (sin moverla).
    fn peek_next_path(&self) -> Option<PathBuf> {
        let repeat = *self.state.repeat.read();
        let mut pl = self.state.playlist.read().clone();
        let idx = match repeat {
            rustamp_core::events::RepeatMode::One => pl.current_index(),
            rustamp_core::events::RepeatMode::All => pl.next_index(true),
            rustamp_core::events::RepeatMode::Off => pl.next_index(false),
        }?;
        pl.entries().get(idx)?.location.as_path().map(PathBuf::from)
    }

    /// Calcula la próxima mezcla DJ y se la pasa al motor (o la quita).
    fn update_dj_plan(&mut self) {
        self.dj_last_check = std::time::Instant::now();
        let old_status = self.dj_status.clone();
        let plan = self.compute_dj_plan();
        if plan != self.dj_last_plan {
            self.audio.send(PlayerCommand::SetDjPlan(plan.clone()));
            self.dj_last_plan = plan;
        }
        if self.dj_status != old_status {
            self.dirty_settings = true;
            self.dirty_dj = true;
        }
    }

    fn compute_dj_plan(&mut self) -> Option<rustamp_core::dj::DjPlan> {
        if !self.dj_enabled {
            self.dj_status.clear();
            return None;
        }
        if !self.mix_enabled {
            self.dj_status = "Turn Mix ON to use DJ mode".into();
            return None;
        }
        if self.reverse_enabled {
            self.dj_status = "Not while playing in reverse".into();
            return None;
        }
        let Some(cur) = self.current_track_path() else {
            self.dj_status = "Local files only".into();
            return None;
        };
        let Some(next) = self.peek_next_path() else {
            self.dj_status = "No next track".into();
            return None;
        };
        let out = match self.dj_track(&cur) {
            Some(t) => t,
            None => {
                if self.needs_analysis(&cur) {
                    self.start_analysis(cur.clone());
                }
                self.dj_status = "Analyzing the beats of this track…".into();
                return None;
            }
        };
        let inc = match self.dj_track(&next) {
            Some(t) => t,
            None => {
                if self.needs_analysis(&next) {
                    self.start_analysis(next.clone());
                }
                self.dj_status = "Analyzing the beats of the next track…".into();
                return None;
            }
        };
        let settings = rustamp_core::dj::DjSettings {
            bars: self.dj_bars,
            bass_swap: self.dj_bass_swap,
            bpm_sync: self.bpm_sync_enabled,
        };
        // La posición solo descarta puntos de salida ya pasados: con el
        // plan ya enviado, se conserva mientras siga por delante.
        let pos_s = *self.state.position_ms.read() as f64 / 1000.0;
        if let Some(p) = self.dj_last_plan.as_ref() {
            let same = p.out_location.as_path() == Some(cur.as_path()) && p.in_location.as_path() == Some(next.as_path());
            if same && p.out_start_ms / 1000.0 > pos_s - 1.0 {
                return self.dj_last_plan.clone();
            }
        }
        match rustamp_core::dj::plan_mix(&out, &inc, &settings, pos_s) {
            Ok(mix) => {
                let at = crate::media::format_time_ms(mix.out_start_s as u64 * 1000);
                self.dj_status = format!(
                    "Next mix at {at}: {} bars, {:.0} → {:.0} BPM",
                    mix.bars, mix.out_bpm, mix.in_bpm
                );
                Some(rustamp_core::dj::DjPlan::new(
                    rustamp_core::MediaLocation::local(&cur),
                    rustamp_core::MediaLocation::local(&next),
                    &mix,
                ))
            }
            Err(why) => {
                self.dj_status = format!("Normal crossfade: {why}");
                None
            }
        }
    }

    /// Revisión periódica del plan DJ (la lista o la posición cambian).
    fn dj_tick(&mut self) {
        if self.dj_enabled && self.dj_last_check.elapsed() >= std::time::Duration::from_secs(2) {
            self.update_dj_plan();
        }
        // La marca de reproducción de la ventana DJ avanza dos veces por segundo.
        if self.dj_last_paint.elapsed() >= std::time::Duration::from_millis(500)
            && self.windows.iter().any(|(_, ws)| ws.kind == WinKind::Dj && ws.visible)
        {
            self.dj_last_paint = std::time::Instant::now();
            self.dirty_dj = true;
        }
    }

    fn toggle_mix_enabled(&mut self) {
        self.mix_enabled = !self.mix_enabled;
        if self.mix_enabled && self.mix_ms == 0 {
            self.mix_ms = 4000;
        }
        let ms = if self.mix_enabled { self.mix_ms } else { 0 };
        self.audio.send(PlayerCommand::SetCrossfadeMs(ms));
        self.dirty_main = true;
        self.dirty_mix = true;
        self.dirty_settings = true;
        self.status_message = if self.mix_enabled {
            format!("Mezcla activada ({})", rustamp_skin::theme::crossfade_label(ms))
        } else {
            "Mezcla desactivada".into()
        };
    }

    /// Activa/desactiva la normalización de loudness.
    fn toggle_normalize_enabled(&mut self) {
        self.normalize_enabled = !self.normalize_enabled;
        self.dirty_normalize = true;
        self.dirty_settings = true;
        self.dirty_main = true;
        if self.normalize_enabled {
            self.apply_normalization_gain();
        } else {
            self.audio.send(PlayerCommand::SetNormalizationGainDb(0.0));
            self.status_message = "Normalización desactivada".into();
            self.persist_config();
        }
    }

    /// Activa/desactiva la sincronización de tempo al BPM objetivo.
    fn toggle_bpm_sync_enabled(&mut self) {
        self.bpm_sync_enabled = !self.bpm_sync_enabled;
        self.dirty_bpm_sync = true;
        self.dirty_settings = true;
        self.dirty_main = true;
        if self.bpm_sync_enabled {
            self.apply_bpm_sync();
        } else {
            self.set_playback_rate(1.0);
            self.status_message = "BPM sync off".into();
            self.persist_config();
        }
    }

    /// Lanza el análisis forense (BPM + LUFS) de la pista actual en un hilo
    /// aparte; el resultado se recoge en el siguiente tick de la UI.
    fn run_current_track_analysis(&mut self) {
        let Some(path) = self.current_track_path() else {
            self.status_message = "No hay pista local para analizar".into();
            self.dirty_analysis = true;
            return;
        };
        self.start_analysis(path);
    }

    /// Lanza el análisis completo de `path` en un hilo aparte (uno a la vez:
    /// si ya hay uno en marcha, esta queda en espera). Al terminar se guarda
    /// en `analysis.json`.
    fn start_analysis(&mut self, path: PathBuf) {
        if self.analysis_path.as_ref() == Some(&path) {
            return;
        }
        if self.analysis_running {
            self.analysis_queued = Some(path);
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.analysis_result_rx = Some(rx);
        self.analysis_running = true;
        self.analysis_path = Some(path.clone());
        if self.current_track_path().as_ref() == Some(&path) {
            self.analysis_error = None;
            self.status_message = "Analizando pista…".into();
        }
        self.dirty_analysis = true;
        let _ = std::thread::Builder::new()
            .name("analysis".into())
            .spawn(move || {
                let result = rustamp_tools::analysis::analyze_full(&path).map_err(|e| format!("{e:#}"));
                if let Ok(full) = &result {
                    // Releer y guardar justo ahora para no pisar otros análisis.
                    let mut cache = rustamp_tools::cache::AnalysisCache::load();
                    cache.insert_full(&path, full.clone());
                    let _ = cache.save();
                }
                let _ = tx.send((path, result));
            });
    }

    /// Pista actual cambió: carga etiquetas/carátula y su análisis (caché o
    /// análisis automático en segundo plano).
    fn refresh_track_info(&mut self) {
        self.dirty_analysis = true;
        self.dirty_normalize = true;
        self.dirty_bpm_sync = true;
        self.dirty_main = true;
        let path = self.current_track_path();
        if self.track_info.as_ref().map(|i| &i.path) != path.as_ref() {
            self.info_scroll = 0;
            self.track_info = None;
            self.track_info_rx = None;
            if let Some(p) = path.clone() {
                let (tx, rx) = std::sync::mpsc::channel();
                self.track_info_rx = Some(rx);
                let _ = std::thread::Builder::new().name("track-info".into()).spawn(move || {
                    let _ = tx.send(crate::track_info::load_track_info(&p));
                });
            }
        }
        self.analysis_error = None;
        if self.lyrics.as_ref().map(|(p, _)| p) != path.as_ref() {
            self.lyrics = None;
            self.lyrics_rx = None;
            self.lyrics_error = None;
            self.lyrics_scroll = 0;
            self.lyrics_confirm_save = false;
            self.lyrics_line = None;
            self.dirty_lyrics = true;
            self.maybe_load_lyrics();
        }
        if let Some(p) = path.clone() {
            if self.loudness_info.as_ref().map(|(lp, _)| lp) != Some(&p) {
                let (tx, rx) = std::sync::mpsc::channel();
                self.loudness_rx = Some(rx);
                let _ = std::thread::Builder::new().name("loudness-info".into()).spawn(move || {
                    let info = rustamp_tools::loudness::load_info(&p);
                    let _ = tx.send((p, info));
                });
            }
        }
        let cached = path.as_ref().and_then(|p| self.analysis_cache.get_full(p).cloned());
        match (path, cached) {
            (Some(p), Some(full)) => {
                // Modo DJ: análisis de antes de la rejilla de beats → rehacer.
                if self.dj_enabled && !full.has_beat_grid() && !self.batch_analysis_running {
                    self.start_analysis(p);
                }
                self.apply_full_analysis(full)
            }
            (Some(p), None) => {
                self.current_full = None;
                // BPM/LUFS sueltos de análisis antiguos, mientras tanto.
                let legacy = self.analysis_cache.get(&p);
                self.current_bpm = legacy.and_then(|e| e.bpm).map(f64::from);
                self.current_lufs = legacy.and_then(|e| e.loudness_lufs);
                if !self.batch_analysis_running {
                    self.start_analysis(p);
                }
            }
            (None, _) => {
                self.current_full = None;
                self.current_bpm = None;
                self.current_lufs = None;
            }
        }
    }

    /// Usa un análisis completo para la pista actual (UI, normalización, BPM sync).
    fn apply_full_analysis(&mut self, full: rustamp_tools::analysis::FullAnalysis) {
        self.current_bpm = full.bpm;
        self.current_lufs = full.lufs;
        self.current_full = Some(full);
        self.dirty_analysis = true;
        self.dirty_normalize = true;
        self.dirty_bpm_sync = true;
        self.dirty_settings = true;
        self.dirty_main = true;
        self.apply_normalization_gain();
        let dj_held = self.dj_rate_hold.is_some() && self.dj_rate_hold == self.current_track_path();
        if self.bpm_sync_enabled && self.current_bpm.is_some() && !dj_held {
            self.apply_bpm_sync();
        }
        self.update_dj_plan();
    }

    /// Lanza el análisis forense de todas las pistas locales de la playlist.
    fn run_playlist_analysis(&mut self) {
        if self.batch_analysis_running {
            return;
        }
        let lyric_tracks: Vec<PathBuf> = self
            .state
            .playlist
            .read()
            .entries()
            .iter()
            .filter(|e| e.location.as_cue().is_none())
            .filter_map(|e| e.location.as_path().map(PathBuf::from))
            .collect();
        let tracks: Vec<PathBuf> = self
            .state
            .playlist
            .read()
            .entries()
            .iter()
            .filter_map(|entry| entry.location.as_path().map(PathBuf::from))
            .collect();
        if tracks.is_empty() {
            self.status_message = "No hay pistas locales para analizar".into();
            return;
        }
        let with_lyrics = self.lyrics_online && self.lyrics_analyze;
        self.start_batch_analysis(tracks, if with_lyrics { lyric_tracks } else { Vec::new() });
    }

    /// Playlists inteligentes: analizar las pistas a las que les falta BPM,
    /// tono o volumen (las de la vista previa que no se pueden comprobar).
    fn smart_analyze_missing(&mut self) {
        if self.batch_analysis_running {
            return;
        }
        let Some(facts) = self.smart_facts.clone() else { return };
        let tracks: Vec<PathBuf> = facts
            .iter()
            .filter(|(e, f)| e.location.as_cue().is_none() && (f.bpm.is_none() || f.key.is_none() || f.lufs.is_none()))
            .filter_map(|(e, _)| e.location.as_path().map(PathBuf::from))
            .collect();
        if tracks.is_empty() {
            return;
        }
        self.start_batch_analysis(tracks, Vec::new());
        self.tools_panel.smart_preview.analyzing = self.smart_analyzing_progress();
        self.dirty_tools = true;
    }

    fn smart_analyzing_progress(&self) -> Option<(usize, usize)> {
        if !self.batch_analysis_running {
            return None;
        }
        let (_, total) = self.batch_analysis_progress;
        let done = self.batch_progress.as_ref().map(|p| p.snapshot().0).unwrap_or(0);
        Some((done, total))
    }

    /// Analiza estas pistas en segundo plano (las ya analizadas se saltan) y,
    /// si `lyric_tracks` no está vacío, busca también sus letras.
    fn start_batch_analysis(&mut self, tracks: Vec<PathBuf>, lyric_tracks: Vec<PathBuf>) {
        let total = tracks.len();
        let (tx, rx) = std::sync::mpsc::channel();
        self.batch_analysis_rx = Some(rx);
        self.batch_analysis_running = true;
        self.batch_analysis_progress = (0, total);
        self.status_message = format!("Analizando {total} pista(s)…");
        self.dirty_playlist = true;
        self.dirty_main = true;
        let progress = rustamp_tools::commands::Progress::default();
        progress.stage("Analizando", total);
        self.batch_progress = Some(progress.clone());
        let with_lyrics = !lyric_tracks.is_empty();
        std::thread::spawn(move || {
            let mut cache = rustamp_tools::cache::AnalysisCache::load();
            let mut analyzed = 0usize;
            let mut failed = 0usize;
            let mut cancelled = false;
            for (index, path) in tracks.iter().enumerate() {
                if progress.is_cancelled() {
                    cancelled = true;
                    break;
                }
                progress.set(index);
                if cache.get_full(path).is_some() {
                    analyzed += 1; // ya estaba analizada (no se repite)
                    continue;
                }
                match rustamp_tools::analysis::analyze_full(path) {
                    Ok(full) => {
                        cache.insert_full(path, full);
                        analyzed += 1;
                        // Guardar cada tanto: si se corta, no se pierde todo.
                        if analyzed % 10 == 0 {
                            let _ = cache.save();
                        }
                    }
                    Err(_) => failed += 1,
                }
            }
            let _ = cache.save();
            let mut summary = if cancelled {
                format!("Análisis cancelado: {analyzed} de {total} pista(s) analizadas")
            } else if failed == 0 {
                format!("Análisis completado: {analyzed} pista(s)")
            } else {
                format!("Análisis completado: {analyzed}/{total} pistas ({failed} sin resultado)")
            };
            if with_lyrics && !cancelled {
                summary.push_str(&format!(" · {}", batch_lyrics(&lyric_tracks, &cache, &progress)));
            }
            let _ = tx.send((analyzed, total, Some(summary)));
        });
    }

    /// Recoge el resultado del análisis masivo.
    fn poll_batch_analysis(&mut self) {
        let Some(rx) = &self.batch_analysis_rx else {
            return;
        };
        let Ok((analyzed, total, summary)) = rx.try_recv() else {
            return;
        };
        self.batch_analysis_rx = None;
        self.batch_analysis_running = false;
        self.invalidate_smart();
        self.batch_progress = None;
        self.batch_analysis_progress = (analyzed, total);
        self.status_message = summary.unwrap_or_else(|| format!("Análisis: {analyzed}/{total}"));
        // Recargar la caché (la escribió el hilo) y mostrar la pista actual.
        self.analysis_cache = rustamp_tools::cache::AnalysisCache::load();
        if self.current_full.is_none() {
            self.refresh_track_info();
        }
        self.dirty_playlist = true;
        self.dirty_main = true;
    }

    /// Recoge el resultado del análisis en segundo plano.
    fn poll_analysis_result(&mut self) {
        if let Some(rx) = &self.track_info_rx {
            if let Ok(info) = rx.try_recv() {
                self.track_info_rx = None;
                if self.current_track_path().as_ref() == Some(&info.path) {
                    self.track_info = Some(info);
                    self.dirty_analysis = true;
                }
            }
        }
        let Some(rx) = &self.analysis_result_rx else {
            return;
        };
        let Ok((path, result)) = rx.try_recv() else {
            return;
        };
        self.analysis_result_rx = None;
        self.analysis_running = false;
        self.analysis_path = None;
        let is_current = self.current_track_path().as_ref() == Some(&path);
        match result {
            Ok(full) => {
                self.analysis_cache.insert_full(&path, full.clone());
                self.dirty_playlist = true;
                self.invalidate_smart();
                if is_current {
                    let bpm = full.bpm;
                    let lufs = full.lufs;
                    let key = full.camelot.clone();
                    self.apply_full_analysis(full);
                    self.status_message = match (bpm, lufs) {
                        (Some(b), Some(l)) => format!(
                            "Análisis: {b:.1} BPM{} · {l:.1} LUFS",
                            key.map(|k| format!(" · {k}")).unwrap_or_default()
                        ),
                        _ => "Análisis listo".into(),
                    };
                }
            }
            Err(e) => {
                if is_current {
                    self.status_message = format!("No se pudo analizar: {e}");
                    self.analysis_error = Some(e);
                    self.dirty_analysis = true;
                }
            }
        }
        if let Some(next) = self.analysis_queued.take() {
            if self.needs_analysis(&next) {
                self.start_analysis(next);
            }
        }
        self.update_dj_plan();
    }

    /// Calcula la ganancia de normalización hacia el objetivo LUFS.
    fn apply_normalization_gain(&mut self) {
        let decision = self.normalization_decision();
        self.normalize_status = match decision {
            Some(d) => format!("Gain {}", d.describe()),
            None => String::new(),
        };
        self.dirty_settings = true;
        self.dirty_analysis = true;
        self.dirty_normalize = true;
        if !self.normalize_enabled {
            return;
        }
        let Some(d) = decision else { return };
        self.audio.send(PlayerCommand::SetNormalizationGainDb(d.gain_db as f32));
        self.status_message = if d.source == rustamp_tools::loudness::GainSource::None {
            "Normalize: analyzing this track…".into()
        } else {
            format!("Normalize: {}", d.describe())
        };
        self.persist_config();
    }

    /// Ganancia de normalización para la pista actual (pista o álbum,
    /// análisis o etiquetas ReplayGain, tope de pico −1 dBTP).
    fn normalization_decision(&self) -> Option<rustamp_tools::loudness::GainDecision> {
        let path = self.current_track_path()?;
        let info = self.loudness_info.as_ref().filter(|(p, _)| *p == path).map(|(_, i)| i);
        let default_tags = rustamp_tools::loudness::TagLoudness::default();
        let tags = info.map(|i| &i.tags).unwrap_or(&default_tags);
        let members: Vec<PathBuf> = info.map(|i| i.album_members.clone()).unwrap_or_default();
        let album_lufs: Vec<f64> = members
            .iter()
            .filter_map(|m| {
                self.analysis_cache
                    .get_full(m)
                    .and_then(|f| f.lufs)
                    .or_else(|| self.analysis_cache.get(m).and_then(|e| e.loudness_lufs))
            })
            .collect();
        let peak = self.current_full.as_ref().and_then(|f| f.true_peak_db.or(f.sample_peak_db));
        Some(rustamp_tools::loudness::decide(
            self.normalize_album,
            self.normalize_target_lufs,
            self.current_lufs,
            peak,
            tags,
            &album_lufs,
            members.len(),
        ))
    }

    /// Ajusta la velocidad para igualar el tempo de la pista al objetivo.
    fn apply_bpm_sync(&mut self) {
        let Some(bpm) = self.current_bpm else {
            self.status_message = "Analiza la pista antes de sincronizar".into();
            self.dirty_bpm_sync = true;
            return;
        };
        if bpm <= 0.0 {
            return;
        }
        // Iguala a la par, a medio o a doble tiempo (lo que menos cambie la
        // velocidad) y limita a 0.5–2×.
        let Some(m) = rustamp_core::sync::bpm_sync_match(bpm, self.bpm_sync_target_bpm) else {
            return;
        };
        let rate = m.rate;
        self.set_playback_rate(rate);
        let how = if m.factor > 1.0 { ", doble tiempo" } else if m.factor < 1.0 { ", medio tiempo" } else { "" };
        self.status_message = format!(
            "BPM sync: {bpm:.1} → {:.0} BPM ({rate:.2}×{how})",
            self.bpm_sync_target_bpm
        );
        self.dirty_bpm_sync = true;
    }

    /// Convierte el nombre textual de una ventana a `WinKind` (dev API).
    fn parse_win_kind(name: &str) -> Option<WinKind> {
        match name.to_ascii_lowercase().as_str() {
            "main" | "player" => Some(WinKind::Main),
            "playlist" => Some(WinKind::Playlist),
            "eq" | "equalizer" => Some(WinKind::Eq),
            "settings" | "preferences" => Some(WinKind::Settings),
            "tools" => Some(WinKind::Tools),
            "speed" => Some(WinKind::Speed),
            "analysis" | "analyze" => Some(WinKind::Analysis),
            "lyrics" => Some(WinKind::Lyrics),
            "dj" => Some(WinKind::Dj),
            "reverse" => Some(WinKind::Reverse),
            _ => None,
        }
    }

    // ── Ventana Tools: acciones de biblioteca de MusicManager ──────────

    /// Ejecuta una acción de `rustamp-tools` sobre la carpeta de biblioteca
    /// en un hilo aparte (la UI no se bloquea) y muestra el resultado.
    fn run_library_action(&mut self, action: LibraryAction) {
        // Las herramientas ya NO tocan archivos directamente: se abre el
        // panel en la herramienta y se simula (vista previa). Aplicar exige
        // confirmación dentro del panel.
        use crate::tools_panel::{PanelAction, Sel};
        use rustamp_tools::plan::ToolKind;
        let tool = match action {
            LibraryAction::Rename => ToolKind::Rename,
            LibraryAction::Organize => ToolKind::Organize,
            LibraryAction::Consolidate => ToolKind::Consolidate,
            LibraryAction::Complete => ToolKind::Complete,
            LibraryAction::Dedupe => ToolKind::Dedupe,
            LibraryAction::Deps => return,
        };
        self.tools_panel.handle(PanelAction::Select(Sel::Tool(tool)));
        self.tools_panel.handle(PanelAction::Simulate);
        self.tools_output = format!("Simulando {}…", action.label());
        self.dirty_tools = true;
    }

    /// Recoge la imagen elegida como carátula en el editor de etiquetas.
    fn poll_cover_image(&mut self) {
        let Some(rx) = &self.pending_cover_image_rx else { return };
        let Ok(file) = rx.try_recv() else { return };
        self.pending_cover_image_rx = None;
        if let Some(file) = file {
            self.tools_panel.set_cover_file(file);
            self.dirty_tools = true;
        }
    }

    /// Recoge la carpeta elegida para las acciones de biblioteca.
    fn poll_tools_folder(&mut self) {
        let Some(rx) = &self.pending_tools_folder_rx else {
            return;
        };
        let Ok(folder) = rx.try_recv() else {
            return;
        };
        self.pending_tools_folder_rx = None;
        if let Some(folder) = folder {
            self.tools_root = folder.clone();
            self.tools_panel.set_root(folder);
            self.tools_output = format!("Carpeta: {}", self.tools_root.display());
            self.dirty_tools = true;
        }
    }


    /// Rescanea la carpeta de la biblioteca:
    /// - elimina de la lista las pistas cuyo archivo ya no existe;
    /// - añade los archivos de audio nuevos que aparezcan en el disco.
    ///
    /// Devuelve (eliminadas, añadidas).
    fn rescan_library(&mut self) -> (usize, usize) {
        let root = self.tools_root.clone();
        let mut removed = 0_usize;
        let mut added = 0_usize;

        if !root.is_dir() {
            self.status_message = format!("No existe la carpeta: {}", root.display());
            self.dirty_playlist = true;
            self.dirty_main = true;
            return (0, 0);
        }

        // 1) Recolectar los archivos de audio del disco.
        let mut on_disk: Vec<PathBuf> = Vec::new();
        let entries = walkdir::WalkDir::new(&root)
            .follow_links(false)
            .into_iter()
            .filter_map(std::result::Result::ok);
        {
            for entry in entries {
                if !entry.file_type().is_file() {
                    continue;
                }
                let path = entry.path();
                let is_audio = path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .map(|ext| {
                        matches!(
                            ext.to_ascii_lowercase().as_str(),
                            "mp3" | "flac" | "ogg" | "oga" | "opus" | "wav" | "m4a" | "aac" | "wma" | "ape" | "wv" | "aiff" | "aif" | "cue"
                        )
                    })
                    .unwrap_or(false);
                if is_audio {
                    on_disk.push(path.to_path_buf());
                }
            }
        }

        // Las hojas CUE tapan su audio (si no, saldría dos veces).
        let sheets: Vec<PathBuf> = on_disk.iter().filter(|p| rustamp_core::cue::is_cue(p)).cloned().collect();
        if !sheets.is_empty() {
            let covered = rustamp_core::cue::covered_files(&sheets);
            on_disk.retain(|p| !covered.contains(p));
        }

        // 2) Quitar de la lista las pistas que ya no están en el disco.
        let missing: Vec<usize> = {
            let playlist = self.state.playlist.read();
            playlist
                .entries()
                .iter()
                .enumerate()
                .filter_map(|(index, entry)| match entry.location.as_path() {
                    Some(path) if !path.exists() => Some(index),
                    _ => None,
                })
                .collect()
        };
        if !missing.is_empty() {
            let mut playlist = self.state.playlist.write();
            // De mayor a menor para no invalidar los índices siguientes.
            for index in missing.into_iter().rev() {
                playlist.remove_at(index);
                removed += 1;
            }
        }

        // 3) Añadir los archivos nuevos (evitando duplicados ya en la lista).
        let known: Vec<PathBuf> = self
            .state
            .playlist
            .read()
            .entries()
            .iter()
            .flat_map(|entry| {
                let sheet = entry.location.as_cue().map(|t| t.sheet.clone());
                entry.location.as_path().map(|path| path.to_path_buf()).into_iter().chain(sheet)
            })
            .collect();
        let mut new_paths: Vec<PathBuf> = on_disk
            .into_iter()
            .filter(|path| !known.contains(path))
            .collect();
        new_paths.sort();

        if !new_paths.is_empty() {
            let locations: Vec<rustamp_core::media_location::MediaLocation> = new_paths
                .iter()
                .map(|path| rustamp_core::media_location::MediaLocation::from(path.clone()))
                .collect();
            self.audio.send(PlayerCommand::LoadPlaylist(locations));
            added = new_paths.len();
        }

        if removed > 0 || added > 0 {
            self.state.persist_library();
            self.invalidate_smart();
        }
        self.status_message = format!(
            "Rescan: {removed} eliminada(s), {added} añadida(s)"
        );
        self.playlist_scroll = 0;
        self.dirty_playlist = true;
        self.dirty_main = true;
        tracing::info!(
            target: "rustamp_ui",
            removed,
            added,
            root = %root.display(),
            "library rescanned"
        );
        (removed, added)
    }

    /// Recoge el resultado de la acción de biblioteca en curso.
    fn poll_tools_result(&mut self) {
        let Some(rx) = &self.tools_result_rx else {
            return;
        };
        let Ok(result) = rx.try_recv() else {
            return;
        };
        self.tools_result_rx = None;
        self.tools_running = false;
        self.tools_progress = None;
        self.tools_output = match result {
            Ok(message) => message,
            Err(message) => message,
        };
        self.dirty_tools = true;
        self.status_message = self.tools_output.clone();
    }
    fn poll_audio(&mut self) {
        self.dj_tick();
        self.poll_analysis_result();
        self.poll_tools_result();
        self.poll_spotdl_download();
        self.poll_tools_folder();
        self.poll_cover_image();
        self.poll_batch_analysis();
        // Coalesce: many PositionMs/Spectrum may be queued; keep only latest.
        let mut latest_spectrum: Option<Vec<f32>> = None;
        let mut saw_position = false;
        for event in self.audio.drain_events() {
            match event {
                PlaybackEvent::Spectrum(bars) => {
                    latest_spectrum = Some(bars);
                }
                PlaybackEvent::DjMixStarted { rate } => {
                    // La entrante ya suena igualada a la saliente.
                    self.playback_rate = rate;
                    self.dj_pending_hold = true;
                    self.dj_last_plan = None;
                    self.dirty_speed = true;
                    self.dirty_main = true;
                }
                PlaybackEvent::TrackChanged { index, title, .. } => {
                    self.dj_last_plan = None;
                    self.state.playlist.write().set_current(index);
                    // Entró con mezcla DJ: su velocidad ya la fijó el motor.
                    self.dj_rate_hold = if std::mem::take(&mut self.dj_pending_hold) {
                        self.current_track_path()
                    } else {
                        None
                    };
                    self.track_title = title;
                    self.ensure_playlist_visible(index);
                    self.dirty_main = true;
                    self.dirty_playlist = true;
                    self.play_counted = false;
                    self.scrobble_track_started();
                    // Info y análisis de la pista nueva (de la caché o en
                    // segundo plano si nunca se analizó).
                    self.refresh_track_info();
                    if self.dj_rate_hold.is_some() {
                        self.status_message = format!("Mezcla DJ → {}", self.track_title);
                    }
                    self.update_dj_plan();
                }
                PlaybackEvent::PositionMs(_) => {
                    // Position is also written into state by the audio thread.
                    // Seek bar paints from state; don't thrash on every event.
                    saw_position = true;
                }
                PlaybackEvent::StateChanged(state) => {
                    self.playback_state = state;
                    self.dirty_main = true;
                }
                PlaybackEvent::Error(msg) => {
                    self.status_message = msg;
                    self.dirty_main = true;
                    self.dirty_playlist = true;
                }
            }
        }
        if let Some(bars) = latest_spectrum {
            self.spectrum = bars;
            self.dirty_main = true;
        }
        if saw_position {
            self.dirty_main = true;
        }
    }
}

impl ApplicationHandler<UiAction> for RustampApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        tracing::debug!(target: "rustamp_ui", "ApplicationHandler::resumed");
        self.create_windows(event_loop);
        // Archivos pasados al abrir ("Abrir con RustAMP+", arrastrar al
        // icono): se añaden a la lista y suena el primero.
        let cli_files: Vec<PathBuf> = std::env::args()
            .skip(1)
            .filter(|a| !a.starts_with("--"))
            .map(PathBuf::from)
            .filter(|p| p.is_file())
            .collect();
        if cli_files.is_empty() {
            self.resume_last_track();
        } else {
            let first = self.state.playlist.read().entries().len();
            let added = self.add_dropped_paths(cli_files);
            if added > 0 && play_playlist_index(&self.state, &self.audio, first) {
                self.ensure_playlist_visible(first);
            }
        }
        // Reapila la columna acoplada con las alturas del tema actual (las
        // posiciones guardadas pueden venir de otro tamaño de ventana).
        self.resize_all_windows();
        for (window, ws) in &self.windows {
            if ws.visible {
                window.request_redraw();
            }
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UiAction) {
        self.handle_ui_action(event_loop, event);
        // Teclas multimedia, bandeja y atajos globales: repintar ya.
        self.mark_all_dirty();
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        self.poll_dev_commands(event_loop);
        if self.preset_popup.as_ref().is_some_and(|p| p.window.id() == window_id) {
            self.preset_popup_event(event);
            return;
        }
        if self.cover_viewer.as_ref().is_some_and(|c| c.window.id() == window_id) {
            self.cover_viewer_event(event);
            return;
        }
        match event {
            WindowEvent::CloseRequested => {
                // Aux windows: hide. Main / OS close of any window: quit app.
                if let Some((_, ws)) = self.windows.iter().find(|(w, _)| w.id() == window_id) {
                    if ws.kind != WinKind::Main {
                        let kind = ws.kind;
                        self.toggle_window(kind, event_loop);
                        return;
                    }
                }
                self.request_quit(event_loop);
            }
            WindowEvent::Focused(_) | WindowEvent::Occluded(_) => {
                // Minimizar/restaurar la principal llega como cambio de foco o
                // de visibilidad; el estado "minimizada" se comprueba en
                // about_to_wait durante un momento.
                self.minimize_watch_until = Some(Instant::now() + Duration::from_millis(1500));
            }
            WindowEvent::Moved(pos) => {
                let kind = self
                    .windows
                    .iter()
                    .find(|(w, _)| w.id() == window_id)
                    .map(|(_, ws)| ws.kind);
                let Some(kind) = kind else { return };
                if kind == WinKind::Settings {
                    return;
                }
                // Only snap/move the primary dragged window; companions follow via offsets.
                if self.window_drag.as_ref().is_some_and(|d| d.kind == kind) {
                    self.apply_window_move_with_snap(kind, pos, false);
                }
            }
            WindowEvent::Resized(size) => {
                tracing::debug!(
                    target: "rustamp_ui",
                    window_id = ?window_id,
                    size = ?size,
                    "WindowEvent::Resized"
                );
                if let Some((_, win)) = self.windows.iter().find(|(w, _)| w.id() == window_id) {
                    if win.kind == WinKind::Playlist && size.width > 0 && size.height > 0 {
                        self.playlist_custom_size = Some(size);
                    }
                }
                let resized = match self.surfaces.get_mut(&window_id) {
                    Some(ws) => Self::resize_surface(&mut ws.surface, size, "WindowEvent::Resized"),
                    None => false,
                };
                // Pintar ya, en el mismo evento: si se espera al siguiente
                // ciclo, el área nueva se ve negra mientras se arrastra.
                if resized {
                    let kind = self
                        .windows
                        .iter()
                        .find(|(w, ws)| w.id() == window_id && ws.visible)
                        .map(|(_, ws)| ws.kind);
                    if let Some(kind) = kind {
                        self.render_window(window_id, kind);
                        self.last_paint = Instant::now();
                    }
                }
            }
            WindowEvent::ModifiersChanged(m) => self.modifiers = m.state(),
            WindowEvent::KeyboardInput { event, .. } => {
                tracing::debug!(key = ?event.logical_key, state = ?event.state, "keyboard input");
                let pressed = event.state == ElementState::Pressed;
                self.handle_key(event_loop, event.logical_key, event.state);
                if pressed {
                    // Un atajo puede cambiar cualquier botón (Alt+5, R, S…).
                    self.mark_all_dirty();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = position;
                let x = position.x as i32;
                let y = position.y as i32;
                // Cursor de redimensionar sobre la esquina y los bordes.
                if let Some((window, ws)) = self.windows.iter().find(|(w, _)| w.id() == window_id) {
                    if ws.kind == WinKind::Playlist {
                        use winit::window::CursorIcon;
                        let icon = match self.resize_dir_at(window_id, ws.kind, x, y) {
                            Some(ResizeDirection::SouthEast) => CursorIcon::SeResize,
                            Some(ResizeDirection::East) => CursorIcon::EResize,
                            Some(ResizeDirection::South) => CursorIcon::SResize,
                            _ => CursorIcon::Default,
                        };
                        if self.playlist_cursor != icon {
                            self.playlist_cursor = icon;
                            window.set_cursor(icon);
                        }
                    }
                }
                // Tooltip: el botón bajo el cursor de esta ventana.
                let kind_now = self
                    .windows
                    .iter()
                    .find(|(w, _)| w.id() == window_id)
                    .map(|(_, ws)| ws.kind);
                if let Some(kind_now) = kind_now {
                    let button = self.hit_button(kind_now, x, y);
                    let has_tip = !matches!(button, SkinButton::None)
                        && !rustamp_skin::tooltip_for(button).is_empty();
                    let new_tip = if has_tip {
                        Some((kind_now, button))
                    } else {
                        None
                    };
                    if new_tip != self.hover_tooltip {
                        self.hover_tooltip = new_tip;
                        self.hover_since = Instant::now();
                        self.dirty_main = true;
                        self.dirty_playlist = true;
                        self.dirty_eq = true;
                        self.dirty_settings = true;
                        self.dirty_tools = true;
                    }
                }
                if let Some(drag) = self.slider_drag {
                    self.apply_slider_at(drag, x, y);
                }
                if self.cue_drag.is_some() {
                    self.drag_cue_to(x.max(0) as u32);
                }
                if self.tools_panel.drag_to(x) {
                    self.dirty_tools = true;
                }
                let over_playlist = self
                    .windows
                    .iter()
                    .any(|(w, ws)| w.id() == window_id && ws.kind == WinKind::Playlist);
                if over_playlist && self.playlist_drag_from.is_some() {
                    self.handle_playlist_drag_at(x, y);
                }
            }
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state,
                ..
            } => {
                let kind = self
                    .windows
                    .iter()
                    .find(|(w, _)| w.id() == window_id)
                    .map(|(_, ws)| ws.kind);
                if let Some(kind) = kind {
                    let x = self.cursor.x as i32;
                    let y = self.cursor.y as i32;
                    match state {
                        ElementState::Pressed => {
                            if self.progress_cancel_click(kind, window_id, x, y) {
                                // Botón Cancelar de la barra de progreso.
                            } else if kind == WinKind::Analysis && self.track_info_click(x, y) {
                                // Botón Analyze de Track Info.
                            } else if kind == WinKind::Lyrics && self.lyrics_click(x, y) {
                                // Ventana de letras.
                            } else if kind == WinKind::Dj && self.dj_click(x, y) {
                                // Ventana DJ.
                            } else if kind == WinKind::Tools && self.tools_panel_click(x, y) {
                                // Panel de herramientas.
                            } else if kind == WinKind::Playlist
                                && self.handle_playlist_overlay_click(x, y)
                            {
                                // Overlay consumed the click.
                            } else {
                                self.handle_mouse_press(event_loop, window_id, kind, x, y);
                            }
                        }
                        ElementState::Released => {
                            self.slider_drag = None;
                            if self.cue_drag.take().is_some() {
                                self.save_session(true);
                            }
                            self.tools_panel.end_drag();
                            self.speed_hold = None;
                            self.playlist_drag_from = None;
                            // Final snap pass when the title-bar drag ends (may re-dock).
                            if let Some(drag) = self.window_drag.take() {
                                if let Some(pos) = self
                                    .windows
                                    .iter()
                                    .find(|(_, ws)| ws.kind == drag.kind)
                                    .and_then(|(w, _)| w.outer_position().ok())
                                {
                                    let kind = drag.kind;
                                    self.window_drag = Some(drag);
                                    self.apply_window_move_with_snap(kind, pos, true);
                                    self.window_drag = None;
                                }
                            }
                        }
                    }
                }
            }
            WindowEvent::MouseInput {
                button: MouseButton::Right,
                state: ElementState::Pressed,
                ..
            } => {
                // Clic derecho en − / + / valor de velocidad: volver a 1.00×.
                let main_speed_hit = self
                    .windows
                    .iter()
                    .find(|(w, _)| w.id() == window_id)
                    .filter(|(_, ws)| ws.kind == WinKind::Main)
                    .map(|_| self.hit_button(WinKind::Main, self.cursor.x as i32, self.cursor.y as i32));
                if matches!(
                    main_speed_hit,
                    Some(SkinButton::SpeedUp | SkinButton::SpeedDown | SkinButton::SpeedReset)
                ) {
                    self.reset_speed();
                    return;
                }
                // Clic derecho en los iconos de BPM Sync / Pitch / Normalize /
                // Mix: abre su pestaña de Settings.
                let tab = match main_speed_hit {
                    Some(SkinButton::BpmSyncButton) => Some(3),
                    Some(SkinButton::TogglePitchLock) => Some(4),
                    Some(SkinButton::NormalizeToggle) => Some(2),
                    Some(SkinButton::ToggleMixButton) => Some(1),
                    Some(SkinButton::DjToggle) => Some(7),
                    _ => None,
                };
                if let Some(tab) = tab {
                    self.settings_tab = tab;
                    self.dirty_settings = true;
                    if !self.windows.iter().any(|(_, ws)| ws.kind == WinKind::Settings && ws.visible) {
                        self.toggle_window(WinKind::Settings, event_loop);
                    }
                    return;
                }
                if let Some((_, ws)) = self.windows.iter().find(|(w, _)| w.id() == window_id) {
                    if ws.kind == WinKind::Playlist {
                        let x = self.cursor.x as i32;
                        let y = self.cursor.y as i32;
                        if let SkinButton::PlaylistRow(vis) = self.hit_button(ws.kind, x, y) {
                            if let Some(index) = self.absolute_playlist_index(vis) {
                                self.state.playlist.write().select_only(index);
                                self.playlist_overlay = PlaylistOverlay::ContextMenu {
                                    track_index: index,
                                    x,
                                    y,
                                };
                                self.mark_playlist_dirty();
                            }
                        }
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if let Some((_, ws)) = self.windows.iter().find(|(w, _)| w.id() == window_id) {
                    if ws.kind == WinKind::Playlist {
                        let lines = match delta {
                            MouseScrollDelta::LineDelta(_, y) => y as i32,
                            MouseScrollDelta::PixelDelta(p) => (p.y / 30.0).round() as i32,
                        };
                        self.scroll_playlist(-lines);
                    } else if ws.kind == WinKind::Lyrics {
                        let px = match delta {
                            MouseScrollDelta::LineDelta(_, y) => (y * 48.0) as i32,
                            MouseScrollDelta::PixelDelta(p) => p.y as i32,
                        };
                        self.lyrics_wheel(-px);
                    } else if ws.kind == WinKind::Analysis {
                        let px = match delta {
                            MouseScrollDelta::LineDelta(_, y) => (y * 48.0) as i32,
                            MouseScrollDelta::PixelDelta(p) => p.y as i32,
                        };
                        self.scroll_track_info(-px);
                    } else if ws.kind == WinKind::Tools {
                        let px = match delta {
                            MouseScrollDelta::LineDelta(_, y) => (y * 48.0) as i32,
                            MouseScrollDelta::PixelDelta(p) => p.y as i32,
                        };
                        self.tools_panel.scroll_by(-px);
                        self.dirty_tools = true;
                    } else if ws.kind == WinKind::Settings && self.settings_tab == 1 {
                        // Rueda en Settings → Mix: ±0.5 s por paso.
                        let steps = match delta {
                            MouseScrollDelta::LineDelta(_, y) => y.signum() as i32,
                            MouseScrollDelta::PixelDelta(p) => p.y.signum() as i32,
                        };
                        let current = if self.mix_enabled { self.mix_ms as i32 } else { 0 };
                        let ms = (current + steps * 500).clamp(0, 30_000) as u32;
                        self.set_crossfade_ms(ms);
                    } else if ws.kind == WinKind::Settings && self.settings_tab == 7 {
                        // Rueda en Settings → DJ: compases anteriores/siguientes.
                        let steps = match delta {
                            MouseScrollDelta::LineDelta(_, y) => y.signum() as i32,
                            MouseScrollDelta::PixelDelta(p) => p.y.signum() as i32,
                        };
                        let bars = rustamp_core::dj::DJ_BARS;
                        let i = bars.iter().position(|b| *b == self.dj_bars).unwrap_or(1) as i32;
                        let j = (i + steps).clamp(0, bars.len() as i32 - 1) as usize;
                        self.set_dj_bars(bars[j]);
                    } else if ws.kind == WinKind::Settings
                        && (2..=4).contains(&self.settings_tab)
                    {
                        // Rueda: ±0.5 LUFS, ±1 BPM o ±0.5 semitonos por paso.
                        let steps = match delta {
                            MouseScrollDelta::LineDelta(_, y) => y.signum() as f64,
                            MouseScrollDelta::PixelDelta(p) => p.y.signum(),
                        };
                        if self.settings_tab == 4 {
                            self.set_transpose(self.transpose_semitones + steps * 0.5);
                        } else if self.settings_tab == 2 {
                            self.set_normalize_target(self.normalize_target_lufs + steps * 0.5);
                        } else {
                            self.set_bpm_target(self.bpm_sync_target_bpm + steps);
                        }
                    }
                }
            }
            WindowEvent::DroppedFile(path) => {
                // Only the playlist window accepts drops: files/folders are
                // appended to the active playlist.
                let over_playlist = self
                    .windows
                    .iter()
                    .any(|(w, ws)| w.id() == window_id && ws.kind == WinKind::Playlist);
                if !over_playlist {
                    return;
                }
                if path.is_dir() {
                    self.status_message = "Scanning dropped folder…".into();
                    self.pending_drop_scan_rx = Some(spawn_scan_audio_dir(path));
                } else {
                    self.add_dropped_paths(vec![path]);
                }
            }
            WindowEvent::RedrawRequested => {
                self.poll_audio();
                let kind = self
                    .windows
                    .iter()
                    .find(|(w, _)| w.id() == window_id)
                    .map(|(_, ws)| ws.kind);
                match kind {
                    Some(ws_kind) if self.windows.iter().any(|(w, ws)| w.id() == window_id && ws.visible) => {
                        tracing::trace!(
                            target: "rustamp_ui",
                            window = Self::win_kind_name(ws_kind),
                            window_id = ?window_id,
                            "RedrawRequested"
                        );
                        match ws_kind {
                            WinKind::Main => self.dirty_main = false,
                            WinKind::Playlist => self.dirty_playlist = false,
                            WinKind::Eq => self.dirty_eq = false,
                            WinKind::Settings => {
                                self.dirty_settings = false;
                                self.dirty_normalize = false;
                                self.dirty_bpm_sync = false;
                                self.dirty_mix = false;
                            }
                            WinKind::Tools => self.dirty_tools = false,
                            WinKind::Speed => self.dirty_speed = false,
                            WinKind::Analysis => self.dirty_analysis = false,
                            WinKind::Reverse => self.dirty_reverse = false,
                            WinKind::Lyrics => self.dirty_lyrics = false,
                            WinKind::Dj => self.dirty_dj = false,
                        }
                        self.render_window(window_id, ws_kind);
                    }
                    Some(ws_kind) => {
                        tracing::debug!(
                            target: "rustamp_ui",
                            window = Self::win_kind_name(ws_kind),
                            window_id = ?window_id,
                            "RedrawRequested ignored: window not visible"
                        );
                    }
                    None => {
                        tracing::warn!(
                            target: "rustamp_ui",
                            window_id = ?window_id,
                            "RedrawRequested for unknown window"
                        );
                    }
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.sync_panels_with_main_minimized();
        self.repeat_speed_hold();
        self.autosave_session();
        if self.tools_progress.is_some() {
            self.dirty_tools = true;
        }
        if self.tools_panel.poll() {
            self.dirty_tools = true;
        }
        self.poll_lyrics();
        self.maybe_count_play();
        self.poll_scrobble();
        self.poll_smart();
        if let Some(rx) = self.loudness_rx.as_ref() {
            if let Ok(result) = rx.try_recv() {
                self.loudness_rx = None;
                self.loudness_info = Some(result);
                self.apply_normalization_gain();
            }
        }
        if std::mem::take(&mut self.pending_cover_open) {
            self.open_cover_viewer(event_loop);
        }
        if self.batch_progress.is_some() {
            self.dirty_playlist = true;
        }
        self.poll_audio();
        self.poll_online();
        self.maybe_fetch_online();
        self.poll_durations();
        self.poll_file_dialogs();
        self.poll_dev_commands(event_loop);

        // Keep overlay dialogs visually responsive while open.
        if !matches!(self.playlist_overlay, PlaylistOverlay::None) {
            self.dirty_playlist = true;
        }
        // While playing, refresh main for seek bar / spectrum from shared state.
        if self.playback_state == PlaybackState::Playing {
            self.dirty_main = true;
        }

        // Wait when idle; WaitUntil only while playing / pending async work.
        // Tray/hotkeys wake the loop via EventLoopProxy user events.
        const UI_TICK: Duration = Duration::from_millis(50); // ~20 Hz
        if self.needs_ui_tick() {
            event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + UI_TICK));
        } else {
            // Despierta para el guardado automático aunque no haya actividad.
            event_loop.set_control_flow(ControlFlow::WaitUntil(self.session_check_at));
        }

        // Cap paint rate. Paint only via RedrawRequested (not here) so input can
        // interleave and we don't block the event loop inside about_to_wait.
        // Solo cuentan las ventanas visibles: una oculta "sucia" no debe
        // despertar el bucle cada 50 ms.
        let any_dirty = self
            .windows
            .iter()
            .any(|(_, ws)| ws.visible && self.kind_dirty(ws.kind));
        if !any_dirty {
            return;
        }
        if self.last_paint.elapsed() < UI_TICK {
            // Se pintó hace nada: volver a despertar cuando toque, aunque no
            // llegue ningún evento (antes el clic en un botón no se veía
            // hasta mover el ratón).
            event_loop.set_control_flow(ControlFlow::WaitUntil(self.last_paint + UI_TICK));
            return;
        }
        self.last_paint = Instant::now();
        self.request_dirty_redraws();
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        tracing::debug!(target: "rustamp_ui", "ApplicationHandler::exiting");
        self.surfaces.clear();
        self.windows.clear();
    }
}

/// Start the UI event loop. `attach` receives an `EventLoopProxy` so tray/hotkeys
/// can wake the loop with [`UiAction`]s. Return value is kept alive until exit
/// (e.g. tray icon + hotkey manager).
pub fn run<F, G>(
    state: Arc<PlayerStateMachine>,
    audio: AudioEngineHandle,
    theme: Box<dyn Theme>,
    dev_rx: Option<Receiver<DevRequest>>,
    attach: F,
) where
    F: FnOnce(EventLoopProxy<UiAction>) -> anyhow::Result<G>,
    G: 'static,
{
    tracing::info!(
        target: "rustamp_ui",
        theme = theme.id().as_str(),
        dev_mode = is_dev_mode(),
        dev_api = dev_rx.is_some(),
        "starting UI event loop"
    );
    let mut builder = EventLoop::<UiAction>::with_user_event();
    // winit 0.30 cannot hide windows or receive file drops on Wayland (no
    // wl_data_device, `set_visible` is a no-op). When both Wayland and X11/
    // XWayland are available, run on X11 so hide/show, position queries and
    // drag & drop all work. Set RUSTAMP_FORCE_WAYLAND=1 to keep Wayland.
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("WAYLAND_DISPLAY").is_some()
            && std::env::var_os("DISPLAY").is_some()
            && std::env::var_os("RUSTAMP_FORCE_WAYLAND").is_none()
        {
            use winit::platform::x11::EventLoopBuilderExtX11;
            builder.with_x11();
            tracing::info!(
                target: "rustamp_ui",
                "Wayland+X11 session detected: running on X11 so window hide/show and file drag & drop work; set RUSTAMP_FORCE_WAYLAND=1 to override"
            );
        }
    }
    let event_loop = builder.build().expect("event loop");
    let proxy = event_loop.create_proxy();
    let _guards = match attach(proxy) {
        Ok(g) => g,
        Err(err) => {
            tracing::error!(target: "rustamp_ui", error = %err, "failed to attach tray/hotkeys");
            panic!("attach tray/hotkeys: {err}");
        }
    };
    let mut app = RustampApp::new(state, audio, theme, dev_rx);
    if let Err(err) = event_loop.run_app(&mut app) {
        tracing::error!(target: "rustamp_ui", error = %err, "event loop failed");
        panic!("run app: {err}");
    }
}


// ── Presets del ecualizador ───────────────────────────────────────────

const PRESET_COLS: usize = 2;

impl RustampApp {
    /// Rectángulos (x, y, w, h en px) de cada entrada del menú y tamaño total.
    fn preset_popup_layout(
        &self,
        scale: u32,
        naming: bool,
    ) -> (u32, u32, Vec<((u32, u32, u32, u32), PresetItem)>, [u32; 4]) {
        let sp = |v: u32| Self::sp(v, scale);
        let pad = sp(6);
        let row_h = sp(16);
        let col_w = sp(112);
        let w = pad * 2 + col_w * PRESET_COLS as u32;
        let builtin = rustamp_core::EqualizerPreset::builtin_presets().len();
        let rows = builtin.div_ceil(PRESET_COLS) as u32;
        let mut items = Vec::new();
        let header_h = sp(14);
        let y0 = pad + header_h;
        for i in 0..builtin {
            let col = i as u32 / rows;
            let row = i as u32 % rows;
            items.push(((pad + col * col_w, y0 + row * row_h, col_w, row_h), PresetItem::Builtin(i)));
        }
        let mut y = y0 + rows * row_h + sp(4);
        let div1 = y;
        y += sp(4);
        let user_header = y;
        y += header_h;
        let del_w = sp(18);
        for (i, _) in self.user_presets.presets.iter().enumerate() {
            let full = w - pad * 2;
            items.push(((pad, y, full - del_w, row_h), PresetItem::User(i)));
            items.push(((pad + full - del_w, y, del_w, row_h), PresetItem::DeleteUser(i)));
            y += row_h;
        }
        if self.user_presets.presets.is_empty() {
            y += row_h;
        }
        y += sp(4);
        let div2 = y;
        y += sp(4);
        items.push(((pad, y, w - pad * 2, row_h), PresetItem::Save));
        y += row_h;
        if naming {
            y += row_h + sp(14);
        }
        let h = y + pad;
        (w, h, items, [div1, user_header, div2, y0])
    }

    fn open_preset_popup(&mut self, event_loop: &ActiveEventLoop) {
        if self.preset_popup.take().is_some() {
            return; // segundo clic en "Presets": cerrar
        }
        let scale = self.scale().max(1);
        let (w, h, _, _) = self.preset_popup_layout(scale, false);
        let eq_pos = self
            .windows
            .iter()
            .find(|(_, ws)| ws.kind == WinKind::Eq)
            .and_then(|(win, _)| win.inner_position().ok())
            .unwrap_or(self.main_pos);
        let x = eq_pos.x + self.cursor.x as i32 - Self::spi(20, scale);
        let y = eq_pos.y + self.cursor.y as i32 + Self::spi(10, scale);
        let monitors: Vec<(i32, i32, u32, u32)> = event_loop
            .available_monitors()
            .map(|m| (m.position().x, m.position().y, m.size().width, m.size().height))
            .collect();
        // Que quepa entero en la pantalla.
        let (x, y) = match monitors
            .iter()
            .find(|m| x >= m.0 && x < m.0 + m.2 as i32 && y >= m.1 && y < m.1 + m.3 as i32)
        {
            Some(m) => (
                x.min(m.0 + m.2 as i32 - w as i32).max(m.0),
                y.min(m.1 + m.3 as i32 - h as i32).max(m.1),
            ),
            None => (x, y),
        };
        let mut attrs = Window::default_attributes()
            .with_title("RustAMP presets")
            .with_decorations(false)
            .with_resizable(false)
            .with_inner_size(PhysicalSize::new(w, h))
            .with_position(PhysicalPosition::new(x, y))
            .with_window_level(winit::window::WindowLevel::AlwaysOnTop);
        #[cfg(target_os = "linux")]
        {
            attrs = attrs.with_name("rustamp", "RustAMP");
        }
        attrs = Self::secondary_window_attrs(attrs);
        let Ok(window) = event_loop.create_window(attrs) else {
            self.status_message = "No se pudo abrir el menú de presets".into();
            return;
        };
        let window = Arc::new(window);
        let Ok(context) = Context::new(window.clone()) else { return };
        let Ok(surface) = Surface::new(&context, window.clone()) else { return };
        window.focus_window();
        window.request_redraw();
        self.preset_popup = Some(PresetPopup {
            window: window.clone(),
            surface: WindowSurface { window, _context: context, surface },
            naming: None,
            confirm_delete: None,
            hover: None,
            focused: false,
        });
    }

    /// Clave de la letra: la ruta, o "archivo#n" para una pista CUE.
    fn lyrics_key(&self) -> Option<PathBuf> {
        let loc = self.state.current_location.read();
        let loc = loc.as_ref()?;
        match loc.as_cue() {
            Some(t) => Some(PathBuf::from(format!("{}#{}", t.file.to_string_lossy(), t.number))),
            None => loc.as_path().map(Path::to_path_buf),
        }
    }

    fn current_cue(&self) -> Option<rustamp_core::cue::CueTrack> {
        self.state.current_location.read().as_ref().and_then(|l| l.as_cue().cloned())
    }

    fn lyrics_visible(&self) -> bool {
        self.windows.iter().any(|(_, ws)| ws.kind == WinKind::Lyrics && ws.visible)
    }

    fn lyrics_offset(&self) -> i64 {
        self.lyrics_key()
            .and_then(|p| self.lyrics_offsets.get(&p.to_string_lossy().to_string()).copied())
            .unwrap_or(0)
    }

    fn set_lyrics_offset(&mut self, ms: i64) {
        let ms = ms.clamp(-crate::lyrics_view::OFFSET_MAX_MS, crate::lyrics_view::OFFSET_MAX_MS);
        let Some(p) = self.lyrics_key() else { return };
        let key = p.to_string_lossy().to_string();
        if ms == 0 {
            self.lyrics_offsets.remove(&key);
        } else {
            self.lyrics_offsets.insert(key, ms);
        }
        self.dirty_lyrics = true;
        self.save_session(true);
    }

    /// Busca la letra de la pista actual si la ventana está abierta y aún no
    /// se buscó: primero archivo .lrc y etiquetas; internet solo si está ON.
    fn maybe_load_lyrics(&mut self) {
        if !self.lyrics_visible() || self.lyrics_rx.is_some() {
            return;
        }
        let Some(path) = self.lyrics_key() else { return };
        if self.lyrics.as_ref().is_some_and(|(p, _)| *p == path) {
            return;
        }
        let cue = self.current_cue();
        let online = self.lyrics_online;
        let (tx, rx) = std::sync::mpsc::channel();
        self.lyrics_rx = Some(rx);
        self.lyrics_error = None;
        self.dirty_lyrics = true;
        let duration = self.current_full.as_ref().map(|f| f.duration_s);
        let _ = std::thread::Builder::new().name("lyrics".into()).spawn(move || {
            if let Some(t) = cue {
                // Pista CUE: sin .lrc propio; en internet con sus datos de la hoja.
                let result = if online {
                    rustamp_tools::lyrics::fetch_lrclib(
                        t.artist().unwrap_or(""),
                        t.title.as_deref().unwrap_or(""),
                        t.album.as_deref(),
                        t.duration_ms().map(|ms| ms as f64 / 1000.0),
                    )
                    .map_err(|e| e.to_string())
                } else {
                    Ok(None)
                };
                let _ = tx.send((path, result));
                return;
            }
            let result = match rustamp_tools::lyrics::load_local(&path) {
                Some(l) => Ok(Some(l)),
                None if online => {
                    let tags = rustamp_tools::tags::Tags::read(&path).ok();
                    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                    let (fa, ft) = match stem.split_once(" - ") {
                        Some((a, t)) => (a.trim().to_string(), t.trim().to_string()),
                        None => (String::new(), stem.clone()),
                    };
                    let artist = tags.as_ref().and_then(|t| t.artist.clone()).unwrap_or(fa);
                    let title = tags.as_ref().and_then(|t| t.title.clone()).unwrap_or(ft);
                    let album = tags.as_ref().and_then(|t| t.album.clone());
                    rustamp_tools::lyrics::fetch_lrclib(&artist, &title, album.as_deref(), duration)
                        .map_err(|e| e.to_string())
                }
                None => Ok(None),
            };
            let _ = tx.send((path, result));
        });
    }

    fn poll_lyrics(&mut self) {
        if let Some(rx) = self.lyrics_rx.as_ref() {
            if let Ok((path, result)) = rx.try_recv() {
                self.lyrics_rx = None;
                if Some(&path) == self.lyrics_key().as_ref() {
                    match result {
                        Ok(l) => {
                            if self.lyrics_online && self.lyrics_autosave && self.current_cue().is_none() {
                                if let Some(found) = l.as_ref().filter(|x| {
                                    x.source == rustamp_tools::lyrics::LyricsSource::Lrclib
                                        && !x.lines.iter().all(|line| line.text == "(instrumental)")
                                }) {
                                    use rustamp_tools::lyrics::AutoSave;
                                    match rustamp_tools::lyrics::autosave(&path, found) {
                                        AutoSave::Saved(p) => {
                                            self.status_message = format!(
                                                "Lyrics saved: {}",
                                                p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
                                            )
                                        }
                                        AutoSave::ReadOnly => {
                                            self.status_message = "Lyrics not saved: the folder is read-only".into()
                                        }
                                        AutoSave::Failed(e) => self.status_message = format!("Lyrics not saved: {e}"),
                                        AutoSave::Exists => {}
                                    }
                                }
                            }
                            self.lyrics = Some((path, l))
                        }
                        Err(e) => {
                            self.lyrics_error = Some(e);
                            self.lyrics = None;
                        }
                    }
                    self.dirty_lyrics = true;
                } else {
                    self.maybe_load_lyrics();
                }
            }
        }
        // Ventana recién abierta (botón, atajo, sesión…): buscar.
        if self.lyrics_rx.is_none() && self.lyrics_error.is_none() {
            self.maybe_load_lyrics();
        }
        // Repintar solo cuando cambia la línea que suena.
        if self.lyrics_visible() {
            if let Some((_, Some(l))) = self.lyrics.as_ref() {
                if l.synced() {
                    let pos = *self.state.position_ms.read() as i64 + self.lyrics_offset();
                    let line = l.current_line(pos);
                    if line != self.lyrics_line {
                        self.lyrics_line = line;
                        self.dirty_lyrics = true;
                    }
                }
            }
        }
    }

    fn paint_lyrics_window(&mut self, img: &mut RgbaImage) {
        use crate::lyrics_view::{LyricsInput, LyricsState};
        let scale = self.scale().max(1);
        let top_units = if self.theme.id() == ThemeId::RustampClassic { 16 } else { 24 };
        let top = Self::sp(top_units, scale);
        let style = self.theme.modal_style();
        let is_cue = self.current_cue().is_some();
        let path = self.lyrics_key();
        let state = match (&path, &self.lyrics, &self.lyrics_error) {
            (None, _, _) => LyricsState::NoTrack,
            (Some(_), _, Some(e)) => LyricsState::Failed(e),
            (Some(p), Some((lp, Some(l))), _) if lp == p => LyricsState::Ready(l),
            (Some(p), Some((lp, None)), _) if lp == p => LyricsState::NotFound,
            _ => LyricsState::Loading,
        };
        let can_save = matches!(&state, LyricsState::Ready(l) if l.source != rustamp_tools::lyrics::LyricsSource::LrcFile)
            && !is_cue
            && path.as_ref().is_some_and(|p| !rustamp_tools::lyrics::lrc_path(p).exists());
        let save_name = path
            .as_ref()
            .map(|p| rustamp_tools::lyrics::lrc_path(p))
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
            .unwrap_or_default();
        let offset = self.lyrics_offset();
        let title = if self.track_title.is_empty() { "No track" } else { self.track_title.as_str() };
        let input = LyricsInput {
            state,
            title,
            pos_ms: *self.state.position_ms.read() as i64 + offset,
            offset_ms: offset,
            online: self.lyrics_online,
            can_save,
            confirm_save: if self.lyrics_confirm_save && can_save { Some(save_name.as_str()) } else { None },
            scroll: self.lyrics_scroll,
        };
        let layout = crate::lyrics_view::paint(img, &style, scale, top, &input);
        self.lyrics_actions = layout.actions;
        self.lyrics_slider = layout.slider;
        self.lyrics_content_h = layout.content_h;
        self.lyrics_view_h = layout.view_h;
    }

    fn lyrics_click(&mut self, x: i32, y: i32) -> bool {
        use crate::lyrics_view::LyricsAction;
        let (sx, sy, sw, sh) = self.lyrics_slider;
        if sw > 0 && x >= sx as i32 && x < (sx + sw) as i32 && y >= sy as i32 && y < (sy + sh) as i32 {
            self.begin_slider(SliderDrag::LyricsOffset, x, y);
            return true;
        }
        let (ux, uy) = (x.max(0) as u32, y.max(0) as u32);
        let Some(action) = self
            .lyrics_actions
            .iter()
            .find(|((bx, by, bw, bh), _)| ux >= *bx && ux < bx + bw && uy >= *by && uy < by + bh)
            .map(|(_, a)| a.clone())
        else {
            return false;
        };
        match action {
            LyricsAction::Seek(ms) => {
                let target = (ms as i64 - self.lyrics_offset()).max(0);
                self.audio.send(PlayerCommand::SeekMs(target));
            }
            LyricsAction::ToggleOnline => {
                self.lyrics_online = !self.lyrics_online;
                self.status_message = if self.lyrics_online {
                    "Lyrics: searching LRCLIB online when there are none locally".into()
                } else {
                    "Lyrics: offline (only .lrc files and tags)".into()
                };
                // Volver a buscar si no había letra.
                if self.lyrics.as_ref().is_some_and(|(_, l)| l.is_none()) || self.lyrics_error.is_some() {
                    self.lyrics = None;
                    self.lyrics_error = None;
                }
                self.save_session(true);
                self.maybe_load_lyrics();
            }
            LyricsAction::Save => self.lyrics_confirm_save = true,
            LyricsAction::CancelSave => self.lyrics_confirm_save = false,
            LyricsAction::ConfirmSave => {
                self.lyrics_confirm_save = false;
                if let (Some(path), Some((_, Some(l)))) = (self.current_track_path(), self.lyrics.as_ref()) {
                    self.status_message = match rustamp_tools::lyrics::save_lrc(&path, l) {
                        Ok(p) => format!("Saved {}", p.display()),
                        Err(e) => format!("Could not save: {e}"),
                    };
                }
            }
            LyricsAction::Retry => {
                self.lyrics = None;
                self.lyrics_error = None;
                self.maybe_load_lyrics();
            }
        }
        self.dirty_lyrics = true;
        true
    }

    /// Rueda: sobre la barra, desfase ±0.1 s; si no, desplaza la letra
    /// (solo las que no tienen tiempos).
    fn lyrics_wheel(&mut self, px: i32) {
        let (sx, sy, sw, sh) = self.lyrics_slider;
        let (cx, cy) = (self.cursor.x as u32, self.cursor.y as u32);
        if cx >= sx && cx < sx + sw && cy >= sy && cy < sy + sh {
            let step = if px < 0 { 100 } else { -100 };
            self.set_lyrics_offset(self.lyrics_offset() + step);
            return;
        }
        let max = self.lyrics_content_h.saturating_sub(self.lyrics_view_h);
        self.lyrics_scroll = (self.lyrics_scroll as i64 + px as i64).clamp(0, max as i64) as u32;
        self.dirty_lyrics = true;
    }

    /// Abre la carátula de la pista actual a su tamaño (hasta el 90 % de la
    /// pantalla). Se cierra con Esc, un clic o el botón de cerrar.
    fn open_cover_viewer(&mut self, event_loop: &ActiveEventLoop) {
        self.cover_viewer = None;
        let Some(info) = self.track_info.as_ref() else { return };
        let Some(img) = rustamp_tools::tags::album_art(&info.path)
            .and_then(|a| image::load_from_memory(&a.data).ok())
            .map(|i| i.to_rgba8())
        else {
            self.status_message = "This track has no cover".into();
            return;
        };
        let (iw, ih) = img.dimensions();
        let (mw, mh) = event_loop
            .primary_monitor()
            .or_else(|| event_loop.available_monitors().next())
            .map(|m| (m.size().width, m.size().height))
            .unwrap_or((1920, 1080));
        let fit = (mw as f64 * 0.9 / iw as f64).min(mh as f64 * 0.85 / ih as f64).min(1.0);
        let (w, h) = (((iw as f64 * fit) as u32).max(200), ((ih as f64 * fit) as u32).max(200));
        let title = self.track_info.as_ref().map(|i| i.path.file_stem().unwrap_or_default().to_string_lossy().to_string()).unwrap_or_default();
        let mut attrs = Window::default_attributes()
            .with_title(format!("Cover · {title} ({iw}×{ih})"))
            .with_resizable(true)
            .with_inner_size(PhysicalSize::new(w, h));
        #[cfg(target_os = "linux")]
        {
            attrs = attrs.with_name("rustamp", "RustAMP");
        }
        let Ok(window) = event_loop.create_window(attrs) else { return };
        let window = Arc::new(window);
        let Ok(context) = Context::new(window.clone()) else { return };
        let Ok(surface) = Surface::new(&context, window.clone()) else { return };
        window.focus_window();
        window.request_redraw();
        self.cover_viewer = Some(CoverViewer { window: window.clone(), surface: WindowSurface { window, _context: context, surface }, image: img });
    }

    fn cover_viewer_event(&mut self, event: WindowEvent) {
        match event {
            WindowEvent::RedrawRequested => self.paint_cover_viewer(),
            WindowEvent::Resized(_) => {
                if let Some(c) = self.cover_viewer.as_ref() {
                    c.window.request_redraw();
                }
            }
            WindowEvent::CloseRequested
            | WindowEvent::MouseInput { state: ElementState::Pressed, .. } => self.cover_viewer = None,
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed
                    && matches!(event.logical_key, Key::Named(NamedKey::Escape)) =>
            {
                self.cover_viewer = None
            }
            _ => {}
        }
    }

    fn paint_cover_viewer(&mut self) {
        let Some(c) = self.cover_viewer.as_mut() else { return };
        let size = c.window.inner_size();
        if size.width == 0 || size.height == 0 || !Self::resize_surface(&mut c.surface.surface, size, "cover") {
            return;
        }
        let (iw, ih) = c.image.dimensions();
        let k = (size.width as f64 / iw as f64).min(size.height as f64 / ih as f64);
        let (dw, dh) = (((iw as f64 * k) as u32).max(1), ((ih as f64 * k) as u32).max(1));
        let scaled = if (dw, dh) == (iw, ih) {
            c.image.clone()
        } else {
            image::imageops::resize(&c.image, dw, dh, image::imageops::FilterType::Triangle)
        };
        let ox = (size.width - dw.min(size.width)) / 2;
        let oy = (size.height - dh.min(size.height)) / 2;
        let Ok(mut buf) = c.surface.surface.buffer_mut() else { return };
        for px in buf.iter_mut() {
            *px = 0x0010_1114;
        }
        for y in 0..dh.min(size.height) {
            for x in 0..dw.min(size.width) {
                let p = scaled.get_pixel(x, y).0;
                buf[((oy + y) * size.width + ox + x) as usize] = (u32::from(p[0]) << 16) | (u32::from(p[1]) << 8) | u32::from(p[2]);
            }
        }
        let _ = buf.present();
    }

    fn close_preset_popup(&mut self) {
        self.preset_popup = None;
        self.dirty_eq = true;
    }

    fn paint_preset_popup(&mut self) {
        let scale = self.scale().max(1);
        let Some(popup) = self.preset_popup.as_ref() else { return };
        let naming = popup.naming.clone();
        let confirm = popup.confirm_delete;
        let hover = popup.hover;
        let (w, h, items, [div1, user_header, div2, _]) =
            self.preset_popup_layout(scale, naming.is_some());
        let size = popup.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        let style = self.theme.modal_style();
        let mut img = RgbaImage::from_pixel(size.width, size.height, image::Rgba(style.panel));
        style.paint_panel(&mut img, 0, 0, w.min(size.width), h.min(size.height), Some(style.accent));
        let sp = |v: u32| Self::sp(v, scale);
        let pad = sp(6);
        style.draw_caption(&mut img, pad + sp(2), pad, "Presets", style.muted, scale);
        let builtins = rustamp_core::EqualizerPreset::builtin_presets();
        for (rect, item) in &items {
            let (x, y, iw, ih) = *rect;
            let (label, active): (String, bool) = match item {
                PresetItem::Builtin(i) => {
                    let name = builtins[*i].name.clone();
                    let active = self.eq_preset.as_deref() == Some(name.as_str());
                    (name, active)
                }
                PresetItem::User(i) => {
                    let name = self.user_presets.presets[*i].name.clone();
                    let active = self.eq_preset.as_deref() == Some(name.as_str());
                    (name, active)
                }
                PresetItem::DeleteUser(i) => {
                    (if confirm == Some(*i) { "?".into() } else { "x".into() }, false)
                }
                PresetItem::Save => ("+ Save current as...".into(), false),
            };
            if active || hover == Some(*item) {
                style.paint_selected_row(&mut img, x, y, iw, ih);
            }
            let color = match item {
                PresetItem::DeleteUser(i) if confirm == Some(*i) => style.danger,
                PresetItem::DeleteUser(_) => style.muted,
                PresetItem::Save => style.accent,
                _ if active => style.accent,
                _ => style.text,
            };
            style.draw_body(&mut img, x + sp(4), y + sp(2), &label, color, scale);
        }
        style.paint_divider(&mut img, pad, div1, w - pad * 2, sp(1).max(1));
        style.draw_caption(&mut img, pad + sp(2), user_header, "My presets", style.muted, scale);
        if self.user_presets.presets.is_empty() {
            style.draw_caption(
                &mut img,
                pad + sp(6),
                user_header + sp(16),
                "(none yet)",
                style.muted,
                scale,
            );
        }
        if let Some(c) = confirm {
            if let Some(p) = self.user_presets.presets.get(c) {
                let _ = p;
            }
        }
        style.paint_divider(&mut img, pad, div2, w - pad * 2, sp(1).max(1));
        if let Some(buffer) = naming {
            let save_y = items
                .iter()
                .find(|(_, it)| *it == PresetItem::Save)
                .map(|(r, _)| r.1 + r.3)
                .unwrap_or(0);
            let iy = save_y + sp(2);
            style.paint_input(&mut img, pad, iy, w - pad * 2, sp(16));
            style.draw_body(&mut img, pad + sp(4), iy + sp(2), &format!("{buffer}_"), style.text, scale);
            style.draw_caption(
                &mut img,
                pad + sp(2),
                iy + sp(18),
                "Enter = save   Esc = cancel",
                style.muted,
                scale,
            );
        }
        let pixels = rgba_to_softbuffer_pixels(&img);
        let Some(popup) = self.preset_popup.as_mut() else { return };
        if !Self::resize_surface(&mut popup.surface.surface, size, "preset_popup") {
            return;
        }
        if let Ok(mut frame) = popup.surface.surface.buffer_mut() {
            let n = frame.len().min(pixels.len());
            frame[..n].copy_from_slice(&pixels[..n]);
            let _ = frame.present();
        }
    }

    fn preset_item_at(&self, x: i32, y: i32) -> Option<PresetItem> {
        let scale = self.scale().max(1);
        let naming = self.preset_popup.as_ref().is_some_and(|p| p.naming.is_some());
        let (_, _, items, _) = self.preset_popup_layout(scale, naming);
        items.into_iter().find_map(|((rx, ry, rw, rh), item)| {
            let (rx, ry) = (rx as i32, ry as i32);
            (x >= rx && x < rx + rw as i32 && y >= ry && y < ry + rh as i32).then_some(item)
        })
    }

    /// Carga un preset (incluido o del usuario) en el EQ y lo enciende.
    fn apply_eq_preset(&mut self, preset: rustamp_core::EqualizerPreset) {
        let mut eq = *self.state.equalizer.read();
        preset.apply_to(&mut eq);
        eq.enabled = true;
        self.state.config.write().eq_enabled = true;
        self.audio.send(PlayerCommand::SetEqualizer(eq));
        self.status_message = format!("EQ: {}", preset.name);
        self.eq_preset = Some(preset.name);
        self.dirty_eq = true;
        self.dirty_main = true;
    }

    fn save_user_presets(&mut self) {
        if let Err(err) = self.user_presets.save() {
            self.status_message = format!("No se pudieron guardar los presets: {err}");
        }
    }

    fn preset_popup_click(&mut self, item: PresetItem) {
        match item {
            PresetItem::Builtin(i) => {
                if let Some(p) = rustamp_core::EqualizerPreset::builtin_presets().into_iter().nth(i) {
                    self.apply_eq_preset(p);
                }
                self.close_preset_popup();
            }
            PresetItem::User(i) => {
                if let Some(p) = self.user_presets.presets.get(i).cloned() {
                    self.apply_eq_preset(p);
                }
                self.close_preset_popup();
            }
            PresetItem::DeleteUser(i) => {
                let confirmed = self.preset_popup.as_ref().and_then(|p| p.confirm_delete) == Some(i);
                if confirmed {
                    if let Some(name) = self.user_presets.presets.get(i).map(|p| p.name.clone()) {
                        self.user_presets.remove(&name);
                        self.save_user_presets();
                        if self.eq_preset.as_deref() == Some(name.as_str()) {
                            self.eq_preset = None;
                        }
                        self.status_message = format!("Preset borrado: {name}");
                    }
                    self.resize_preset_popup(None);
                } else if let Some(p) = self.preset_popup.as_mut() {
                    // Primer clic: pedir confirmación (la "x" pasa a "?").
                    p.confirm_delete = Some(i);
                    self.status_message = "Clic otra vez en ? para borrar el preset".into();
                    self.dirty_main = true;
                }
            }
            PresetItem::Save => {
                let suggestion = self.eq_preset.clone().filter(|n| {
                    self.user_presets.presets.iter().any(|p| &p.name == n)
                });
                self.resize_preset_popup(Some(suggestion.unwrap_or_default()));
            }
        }
    }

    /// Cambia el modo (lista / escribiendo nombre) y ajusta el alto.
    fn resize_preset_popup(&mut self, naming: Option<String>) {
        let scale = self.scale().max(1);
        let (w, h, _, _) = self.preset_popup_layout(scale, naming.is_some());
        if let Some(p) = self.preset_popup.as_mut() {
            p.naming = naming;
            p.confirm_delete = None;
            let _ = p.window.request_inner_size(PhysicalSize::new(w, h));
            p.window.request_redraw();
        }
    }

    fn preset_popup_event(&mut self, event: WindowEvent) {
        match event {
            WindowEvent::RedrawRequested => self.paint_preset_popup(),
            WindowEvent::Resized(_) => {
                if let Some(p) = self.preset_popup.as_ref() {
                    p.window.request_redraw();
                }
            }
            WindowEvent::Focused(true) => {
                if let Some(p) = self.preset_popup.as_mut() {
                    p.focused = true;
                }
            }
            WindowEvent::Focused(false) => {
                if self.preset_popup.as_ref().is_some_and(|p| p.focused) {
                    self.close_preset_popup();
                }
            }
            WindowEvent::CloseRequested => self.close_preset_popup(),
            WindowEvent::CursorMoved { position, .. } => {
                let item = self.preset_item_at(position.x as i32, position.y as i32);
                if let Some(p) = self.preset_popup.as_mut() {
                    if p.hover != item {
                        p.hover = item;
                        p.window.request_redraw();
                    }
                }
            }
            WindowEvent::CursorLeft { .. } => {
                if let Some(p) = self.preset_popup.as_mut() {
                    p.hover = None;
                    p.window.request_redraw();
                }
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => {
                let item = self
                    .preset_popup
                    .as_ref()
                    .and_then(|p| p.hover);
                if let Some(item) = item {
                    self.preset_popup_click(item);
                }
                if let Some(p) = self.preset_popup.as_ref() {
                    p.window.request_redraw();
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let naming = self.preset_popup.as_ref().and_then(|p| p.naming.clone());
                match (&event.logical_key, naming) {
                    (Key::Named(NamedKey::Escape), Some(_)) => self.resize_preset_popup(None),
                    (Key::Named(NamedKey::Escape), None) => self.close_preset_popup(),
                    (Key::Named(NamedKey::Enter), Some(name)) => {
                        let eq = *self.state.equalizer.read();
                        let saved = self.user_presets.upsert(&name, &eq);
                        self.save_user_presets();
                        self.eq_preset = Some(saved.clone());
                        self.status_message = format!("Preset guardado: {saved}");
                        self.dirty_main = true;
                        self.resize_preset_popup(None);
                    }
                    (Key::Named(NamedKey::Backspace), Some(mut name)) => {
                        name.pop();
                        if let Some(p) = self.preset_popup.as_mut() {
                            p.naming = Some(name);
                            p.window.request_redraw();
                        }
                    }
                    (_, Some(mut name)) => {
                        if let Some(text) = event.text.as_ref() {
                            for ch in text.chars().filter(|c| !c.is_control()) {
                                if name.chars().count() < 24 {
                                    name.push(ch);
                                }
                            }
                            if let Some(p) = self.preset_popup.as_mut() {
                                p.naming = Some(name);
                                p.window.request_redraw();
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}


// ── Barra de progreso + Cancelar (acciones largas) ────────────────────

impl RustampApp {
    /// Progreso visible en esta ventana: Tools muestra la acción de
    /// biblioteca; Playlist, el análisis de la lista.
    /// Opción del menú Ordenar.
    /// Filas del menú de ordenar (o del submenú Smart playlist).
    fn sort_menu_rows(&self) -> Vec<(String, bool)> {
        if self.smart_menu {
            let (key, bpm) = self.current_key_bpm();
            return SMART_RULES
                .iter()
                .map(|r| {
                    let on = match r {
                        SmartRule::SameKey => key.is_some(),
                        SmartRule::SimilarBpm => bpm.is_some(),
                        _ => true,
                    };
                    (r.label().to_string(), on)
                })
                .chain(std::iter::once(("← Back".to_string(), true)))
                .collect();
        }
        let mut v = sort_menu_labels(self.playlist_sort, self.sort_undo.is_some());
        v.push(("Smart playlist ▸".into(), true));
        v
    }

    /// Camelot y BPM de la pista que suena (del análisis guardado).
    fn current_key_bpm(&self) -> (Option<String>, Option<f64>) {
        let Some(path) = self.current_track_path() else { return (None, None) };
        self.key_bpm_of(&path)
    }

    fn key_bpm_of(&self, path: &Path) -> (Option<String>, Option<f64>) {
        let Some(c) = self.analysis_cache.get(path) else { return (None, None) };
        let full = c.full.as_ref();
        (
            full.and_then(|f| f.camelot.clone()),
            full.and_then(|f| f.bpm).or(c.bpm.map(f64::from)),
        )
    }

    /// Cuenta una reproducción (local) al pasar la mitad o 4 minutos.
    fn maybe_count_play(&mut self) {
        if self.play_counted || *self.state.playback_state.read() != PlaybackState::Playing {
            return;
        }
        let pos = *self.state.position_ms.read();
        let dur = *self.state.duration_ms.read();
        if !rustamp_core::stats::counts_as_play(pos, dur) {
            return;
        }
        self.play_counted = true;
        if let Some(path) = self.current_track_path() {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            self.play_stats.record(&path, now);
            let _ = self.play_stats.save_to(&rustamp_core::stats::PlayStats::path());
            self.invalidate_smart();
        }
        self.scrobble_listen();
    }

    fn scrobble_on(&self) -> bool {
        self.scrobble_view.lb_enabled || self.scrobble_view.lf_enabled
    }

    /// Pista nueva: guarda cuándo empezó y, si hay algún servicio activo,
    /// lee sus datos y avisa "escuchando ahora" (en otro hilo).
    fn scrobble_track_started(&mut self) {
        let Some(key) = self.lyrics_key() else { return };
        let key = key.to_string_lossy().to_string();
        if let Ok(mut c) = self.scrobble_current.lock() {
            *c = Some((key, unix_now(), None));
        }
        self.scrobble_fetch_track();
    }

    /// Lee los datos de la pista actual (si hay algún servicio activo) y
    /// avisa "escuchando ahora".
    fn scrobble_fetch_track(&mut self) {
        if !self.scrobble_on() {
            return;
        }
        let Some(key) = self.lyrics_key().map(|k| k.to_string_lossy().to_string()) else { return };
        let cue = self.current_cue();
        let path = self.current_track_path();
        let dur = *self.state.duration_ms.read();
        let shared = self.scrobble_current.clone();
        let tx = self.scrobbler.sender();
        let _ = std::thread::Builder::new().name("scrobble-track".into()).spawn(move || {
            use rustamp_tools::scrobble::{Cmd, Track};
            let track = match cue {
                Some(t) => Some(Track {
                    artist: t.artist().unwrap_or("").to_string(),
                    title: t.title.clone().unwrap_or_default(),
                    album: t.album.clone(),
                    duration_s: (t.duration_ms().unwrap_or(dur) / 1000) as u32,
                }),
                None => path.and_then(|p| rustamp_tools::scrobble::track_from_file(&p, Some(dur).filter(|d| *d > 0))),
            };
            let Some(track) = track else { return };
            if let Ok(mut c) = shared.lock() {
                match c.as_mut() {
                    Some((k, _, t)) if *k == key => *t = Some(track.clone()),
                    _ => return, // ya cambió de pista
                }
            }
            let _ = tx.send(Cmd::NowPlaying(track));
        });
    }

    /// La pista actual contó como escuchada: enviarla (o encolarla).
    fn scrobble_listen(&mut self) {
        if !self.scrobble_on() {
            return;
        }
        let Some(key) = self.lyrics_key().map(|k| k.to_string_lossy().to_string()) else { return };
        let Ok(c) = self.scrobble_current.lock() else { return };
        if let Some((k, at, Some(track))) = c.as_ref() {
            if *k == key {
                self.scrobbler.send(rustamp_tools::scrobble::Cmd::Listen(rustamp_tools::scrobble::Listen {
                    track: track.clone(),
                    at: *at,
                }));
            }
        }
    }

    /// Estado del scrobbling → pestaña Scrobble de Settings y barra de estado.
    fn poll_scrobble(&mut self) {
        if let Some(msg) = self.scrobbler.take_message() {
            self.status_message = msg;
            self.dirty_main = true;
        }
        if let Some(url) = self.scrobbler.take_open_url() {
            if let Err(e) = crate::reveal::open_url(&url) {
                self.status_message = format!("Could not open the browser: {e}");
            }
        }
        let st = self.scrobbler.status();
        if st.generation == self.scrobble_gen {
            return;
        }
        let was_on = self.scrobble_on();
        self.scrobble_gen = st.generation;
        self.scrobble_view = scrobble_view(&st);
        self.dirty_settings = true;
        // Recién encendido: la pista que ya suena también puede contar.
        if !was_on && self.scrobble_on() {
            let missing = self
                .scrobble_current
                .lock()
                .map(|c| c.as_ref().is_some_and(|(_, _, t)| t.is_none()))
                .unwrap_or(false);
            if missing {
                self.scrobble_fetch_track();
            }
        }
    }

    /// Cambió algo que usan las reglas: recalcular y rehacer las guardadas.
    fn invalidate_smart(&mut self) {
        self.smart_facts = None;
        self.tools_panel.smart_changed = true;
        if !self.tools_panel.smart_saved.is_empty() {
            self.smart_refresh_pending = true;
        }
    }

    fn smart_editor_open(&self) -> bool {
        self.tools_panel.sel == crate::tools_panel::Sel::Smart
            && self.windows.iter().any(|(_, ws)| ws.kind == WinKind::Tools && ws.visible)
    }

    /// Datos para las reglas, la vista previa y el rehacer automático.
    fn poll_smart(&mut self) {
        if let Some(rx) = &self.smart_facts_rx {
            match rx.try_recv() {
                Ok(facts) => {
                    self.smart_facts_rx = None;
                    let (genres, artists) = smart_suggestions(&facts);
                    self.tools_panel.smart_genres = genres;
                    self.tools_panel.smart_artists = artists;
                    self.smart_facts = Some(std::sync::Arc::new(facts));
                    self.tools_panel.smart_changed = true;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(_) => self.smart_facts_rx = None,
            }
        }
        let editor = self.smart_editor_open();
        if editor {
            let a = self.smart_analyzing_progress();
            if a != self.tools_panel.smart_preview.analyzing {
                self.tools_panel.smart_preview.analyzing = a;
                self.dirty_tools = true;
            }
        }
        let need = self.smart_refresh_pending && !self.tools_panel.smart_saved.is_empty()
            || editor && self.tools_panel.smart_changed;
        if !need {
            return;
        }
        let Some(facts) = self.smart_facts.clone() else {
            if self.smart_facts_rx.is_none() {
                let entries = self.state.all_library_entries();
                let stats = self.play_stats.clone();
                let (tx, rx) = std::sync::mpsc::channel();
                self.smart_facts_rx = Some(rx);
                let _ = std::thread::Builder::new()
                    .name("smart-facts".into())
                    .spawn(move || {
                        let _ = tx.send(gather_smart_facts(entries, &stats));
                    });
                if editor {
                    self.tools_panel.smart_preview.loading = true;
                    self.dirty_tools = true;
                }
            }
            return;
        };
        let now = unix_now();
        if editor && self.tools_panel.smart_changed {
            self.tools_panel.smart_changed = false;
            let rule = &self.tools_panel.smart_edit;
            let mut pv = crate::tools_panel::SmartPreview {
                total: facts.len(),
                analyzing: self.smart_analyzing_progress(),
                ..Default::default()
            };
            for (e, f) in facts.iter() {
                match rule.evaluate(f, now) {
                    rustamp_core::smart::Verdict::Yes => {
                        pv.matches += 1;
                        if pv.rows.len() < crate::tools_panel::PREVIEW_ROWS {
                            pv.rows.push(crate::tools_panel::PreviewRow {
                                path: e.location.as_path().map(Path::to_path_buf),
                                title: match f.artist.as_deref().filter(|a| !a.is_empty()) {
                                    Some(a) if !e.display_title().contains(a) => format!("{} — {a}", e.display_title()),
                                    _ => e.display_title(),
                                },
                                bpm: f.bpm,
                                key: f.key.clone(),
                                year: f.year,
                                duration_s: f.duration_s,
                            });
                        }
                    }
                    rustamp_core::smart::Verdict::NoData => {
                        // ¿Falta el análisis (se puede arreglar) o un dato de las etiquetas?
                        let needs = rule.active_rules().any(|r| r.field.needs_analysis());
                        if needs && (f.bpm.is_none() || f.key.is_none() || f.lufs.is_none()) {
                            pv.no_data += 1;
                        } else {
                            pv.no_tag += 1;
                        }
                    }
                    rustamp_core::smart::Verdict::No => {}
                }
            }
            self.tools_panel.smart_preview = pv;
            self.dirty_tools = true;
        }
        if self.smart_refresh_pending {
            self.smart_refresh_pending = false;
            let saved = self.tools_panel.smart_saved.clone();
            let mut changed = 0;
            for sp in &saved {
                let entries = smart_matches(sp, &facts, now);
                if self.smart_playlist_differs(&sp.name, &entries)
                    && self.state.replace_playlist_entries(&sp.name, entries)
                {
                    changed += 1;
                }
            }
            if changed > 0 {
                self.dirty_playlist = true;
                self.dirty_main = true;
                tracing::info!(target: "rustamp_ui", changed, "smart playlists refreshed");
            }
        }
    }

    fn smart_playlist_differs(&self, name: &str, entries: &[rustamp_core::playlist::PlaylistEntry]) -> bool {
        let lib = self.state.library.read();
        let Some(idx) = lib.names().iter().position(|n| n == name) else { return false };
        let current: Vec<rustamp_core::media_location::MediaLocation> = if idx == lib.active_index() {
            self.state.playlist.read().entries().iter().map(|e| e.location.clone()).collect()
        } else {
            lib.list()[idx].playlist.entries().iter().map(|e| e.location.clone()).collect()
        };
        current.len() != entries.len() || current.iter().zip(entries).any(|(a, b)| *a != b.location)
    }

    /// Guardar la regla en edición y crear o rehacer su playlist.
    fn smart_save(&mut self) {
        let mut rule = self.tools_panel.smart_edit.clone();
        rule.name = rule.name.trim().to_string();
        if rule.name.is_empty() {
            return;
        }
        let editing = self.tools_panel.smart_editing;
        if self.tools_panel.smart_saved.iter().enumerate().any(|(i, s)| s.name == rule.name && Some(i) != editing) {
            self.tools_panel.smart_notice = Some(format!("Ya hay una regla llamada «{}». Elige otro nombre.", rule.name));
            return;
        }
        let facts = match self.smart_facts.clone() {
            Some(f) => f,
            None => {
                let f = std::sync::Arc::new(gather_smart_facts(self.state.all_library_entries(), &self.play_stats));
                self.smart_facts = Some(f.clone());
                f
            }
        };
        let entries = smart_matches(&rule, &facts, unix_now());
        let n = entries.len();
        let mut saved = self.tools_panel.smart_saved.clone();
        // Si cambió el nombre, la playlist de antes pasa a llamarse como la nueva.
        if let Some(old) = editing.and_then(|i| saved.get(i)).map(|s| s.name.clone()) {
            if old != rule.name {
                let idx = self.state.library.read().names().iter().position(|x| *x == old);
                if let Some(idx) = idx {
                    if let Ok(new_name) = self.state.rename_playlist(idx, &rule.name) {
                        rule.name = new_name;
                    }
                }
            }
        }
        let existed = self.state.replace_playlist_entries(&rule.name, entries.clone());
        if !existed {
            rule.name = self.state.create_playlist_with(&rule.name, entries);
            self.playlist_scroll = 0;
        }
        let index = match editing {
            Some(i) if i < saved.len() => {
                saved[i] = rule.clone();
                i
            }
            _ => {
                saved.push(rule.clone());
                saved.len() - 1
            }
        };
        if let Err(e) = rustamp_core::smart::save_to(&rustamp_core::smart::store_path(), &saved) {
            self.tools_panel.smart_notice = Some(format!("No se pudo guardar la regla: {e}"));
            return;
        }
        self.tools_panel.smart_edit = rule.clone();
        self.tools_panel.set_smart_saved(saved);
        // Mostrarla: pasar a esa playlist y abrir la ventana Playlist.
        let idx = self.state.library.read().names().iter().position(|x| *x == rule.name);
        if let Some(idx) = idx {
            if idx != self.state.library.read().active_index() && self.state.switch_playlist(idx).is_ok() {
                self.playlist_scroll = 0;
                self.mark_playlist_dirty();
            }
        }
        if let Some((window, ws)) = self.windows.iter_mut().find(|(_, ws)| ws.kind == WinKind::Playlist) {
            if !ws.visible {
                ws.visible = true;
                window.set_visible(true);
            }
        }
        let verb = if existed { "rehecha" } else { "creada" };
        self.tools_panel.smart_saved_ok(
            index,
            format!(
                "Guardada. Playlist «{}» {verb} con {n} pista(s): ya está abierta en la ventana Playlist (también en su lista de playlists). Se actualiza sola.",
                rule.name
            ),
        );
        self.status_message = format!("Smart playlist \"{}\": {n} track(s)", rule.name);
        self.dirty_playlist = true;
        self.dirty_main = true;
    }

    fn smart_delete(&mut self, i: usize) {
        let mut saved = self.tools_panel.smart_saved.clone();
        if i >= saved.len() {
            return;
        }
        let gone = saved.remove(i);
        if let Err(e) = rustamp_core::smart::save_to(&rustamp_core::smart::store_path(), &saved) {
            self.tools_panel.smart_notice = Some(format!("No se pudo guardar: {e}"));
            return;
        }
        self.tools_panel.set_smart_saved(saved);
        if self.tools_panel.smart_editing == Some(i) {
            self.tools_panel.smart_editing = None;
        } else if let Some(e) = self.tools_panel.smart_editing.filter(|e| *e > i) {
            self.tools_panel.smart_editing = Some(e - 1);
        }
        self.tools_panel.smart_notice = Some(format!(
            "Regla «{}» borrada. Su playlist queda como una normal (ya no se actualiza); bórrala desde la lista de playlists si no la quieres.",
            gone.name
        ));
    }

    /// Crea una playlist nueva con las pistas que cumplen la regla. Nunca
    /// cambia las playlists existentes.
    fn create_smart_playlist(&mut self, rule: SmartRule) {
        let (cur_key, cur_bpm) = self.current_key_bpm();
        let entries: Vec<_> = self
            .state
            .all_library_entries()
            .into_iter()
            .filter(|e| e.location.as_path().is_some_and(|p| p.exists()))
            .collect();
        let mut no_data = 0usize;
        let mut picked: Vec<(f64, rustamp_core::playlist::PlaylistEntry)> = Vec::new();
        let now = std::time::SystemTime::now();
        for e in entries {
            let path = e.location.as_path().unwrap().to_path_buf();
            let score = match rule {
                SmartRule::SameKey => {
                    let (k, _) = self.key_bpm_of(&path);
                    match (k, cur_key.as_deref()) {
                        (Some(k), Some(c)) if camelot_compatible(c, &k) => Some(if k == c { 0.0 } else { 1.0 }),
                        (None, _) => {
                            no_data += 1;
                            None
                        }
                        _ => None,
                    }
                }
                SmartRule::SimilarBpm => {
                    let (_, b) = self.key_bpm_of(&path);
                    match (b, cur_bpm) {
                        (Some(b), Some(c)) if c > 0.0 && ((b - c) / c).abs() <= 0.06 => Some((b - c).abs()),
                        (None, _) => {
                            no_data += 1;
                            None
                        }
                        _ => None,
                    }
                }
                SmartRule::MostPlayed => {
                    let n = self.play_stats.get(&path).count;
                    (n > 0).then(|| -(n as f64))
                }
                SmartRule::NeverPlayed => (self.play_stats.get(&path).count == 0).then_some(0.0),
                SmartRule::RecentlyAdded => std::fs::metadata(&path)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| now.duration_since(t).ok())
                    .map(|age| age.as_secs_f64())
                    .filter(|age| *age <= 30.0 * 86_400.0),
            };
            if let Some(score) = score {
                picked.push((score, e));
            }
        }
        picked.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        if rule == SmartRule::MostPlayed {
            picked.truncate(100);
        }
        let hint = if no_data > 0 {
            format!(" · {no_data} without analysis left out (Analyze all to include them)")
        } else {
            String::new()
        };
        if picked.is_empty() {
            self.status_message = format!("No tracks match \"{}\"{hint}", rule.label());
            return;
        }
        let n = picked.len();
        let name = self.state.create_playlist_with(rule.playlist_name(), picked.into_iter().map(|(_, e)| e).collect());
        self.playlist_scroll = 0;
        self.sort_undo = None;
        self.playlist_sort = None;
        let tracks = if n == 1 { "1 track".to_string() } else { format!("{n} tracks") };
        self.status_message = format!("New playlist \"{name}\": {tracks} (other playlists unchanged){hint}");
        self.dirty_main = true;
    }

    fn sort_menu_pick(&mut self, row: usize) {
        if self.smart_menu {
            self.smart_menu = false;
            match SMART_RULES.get(row) {
                Some(rule) => {
                    let enabled = self.sort_menu_rows().get(row).map(|(_, on)| *on).unwrap_or(false);
                    self.smart_menu = false;
                    if enabled {
                        self.create_smart_playlist(*rule);
                    } else {
                        self.status_message = "Play a track that has been analyzed first (Track Info → Analyze)".into();
                    }
                }
                None if row == SMART_RULES.len() => self.playlist_overlay = PlaylistOverlay::SortMenu,
                None => {}
            }
            self.dirty_playlist = true;
            return;
        }
        if row == SORT_KEYS.len() + 2 {
            self.smart_menu = true;
            self.playlist_overlay = PlaylistOverlay::SortMenu;
            self.dirty_playlist = true;
            return;
        }
        if let Some(&key) = SORT_KEYS.get(row) {
            let asc = match self.playlist_sort {
                Some((k, asc)) if k == key => !asc,
                _ => true,
            };
            self.sort_playlist(key, asc);
            return;
        }
        match row - SORT_KEYS.len() {
            0 => {
                if let Some(undo) = self.sort_undo.take() {
                    let ok = self.state.playlist.write().reorder(&undo).is_some();
                    if ok {
                        self.state.persist_library();
                        self.playlist_sort = None;
                        self.status_message = "Previous order restored".into();
                    }
                }
            }
            1 => {
                // Guardar como: copia con el orden actual y pedir el nombre.
                let name = self.state.create_playlist_from_current();
                let index = self.state.library.read().active_index();
                self.playlist_scroll = 0;
                self.sort_undo = None;
                self.playlist_overlay = PlaylistOverlay::RenamePlaylist { index, buffer: name };
                self.dirty_main = true;
            }
            _ => {}
        }
        self.dirty_playlist = true;
    }

    /// Ordena la playlist activa y la guarda con su mismo nombre.
    fn sort_playlist(&mut self, key: SortKey, asc: bool) {
        let keys: Vec<SortValue> = {
            let pl = self.state.playlist.read();
            pl.entries()
                .iter()
                .map(|e| {
                    let path = e.location.as_path();
                    let cached = path.and_then(|p| self.analysis_cache.get(p));
                    let full = cached.and_then(|c| c.full.as_ref());
                    let title = e.display_title();
                    let (artist, song) = match title.split_once(" - ") {
                        Some((a, t)) => (a.trim().to_lowercase(), t.trim().to_lowercase()),
                        None => (String::new(), title.to_lowercase()),
                    };
                    match key {
                        SortKey::Title => SortValue::Text(song),
                        SortKey::Artist => SortValue::Text(if artist.is_empty() { song } else { format!("{artist}\u{1f}{song}") }),
                        SortKey::Bpm => SortValue::Num(full.and_then(|f| f.bpm).or(cached.and_then(|c| c.bpm.map(f64::from)))),
                        SortKey::Length => SortValue::Num(
                            e.duration_ms.map(|m| m as f64).or(full.map(|f| f.duration_s * 1000.0)),
                        ),
                        SortKey::Key => SortValue::Num(full.and_then(|f| f.camelot.as_deref()).and_then(camelot_rank)),
                        SortKey::File => SortValue::Text(
                            path.and_then(|p| p.file_name())
                                .map(|n| n.to_string_lossy().to_lowercase())
                                .unwrap_or_else(|| title.to_lowercase()),
                        ),
                    }
                })
                .collect()
        };
        let mut order: Vec<usize> = (0..keys.len()).collect();
        order.sort_by(|&a, &b| compare_sort_values(&keys[a], &keys[b], asc));
        let undo = self.state.playlist.write().reorder(&order);
        if let Some(undo) = undo {
            self.sort_undo = Some(undo);
            self.playlist_sort = Some((key, asc));
            self.state.persist_library();
            let missing = keys.iter().filter(|k| matches!(k, SortValue::Num(None))).count();
            let name = self.state.library.read().active_name().to_string();
            self.status_message = format!(
                "Sorted by {} {} · saved in \"{name}\"{}",
                key.label(),
                if asc { "▲" } else { "▼" },
                if missing > 0 { format!(" · {missing} without data at the end") } else { String::new() }
            );
            self.dirty_main = true;
        }
    }

    /// Reproduce un archivo suelto (sin cambiar la playlist), p. ej. para
    /// escuchar un candidato de duplicados.
    fn play_path_now(&mut self, path: &Path) {
        self.audio.send(PlayerCommand::LoadTrack(
            rustamp_core::media_location::MediaLocation::from(path.to_path_buf()),
        ));
        self.status_message = format!("Escuchando: {}", path.file_name().unwrap_or_default().to_string_lossy());
    }

    /// Clic en el panel de herramientas. `true` si lo consumió.
    fn tools_panel_click(&mut self, x: i32, y: i32) -> bool {
        use crate::tools_panel::PanelAction;
        let Some(action) = self.tools_panel.hit(x, y) else {
            if self.tools_panel.focus.take().is_some() {
                self.dirty_tools = true;
                return true;
            }
            return false;
        };
        match self.tools_panel.handle(action) {
            Some(PanelAction::ChooseFolder) => {
                if self.pending_tools_folder_rx.is_none() {
                    self.pending_tools_folder_rx = Some(self.dialog.request_folder_channel());
                }
            }
            Some(PanelAction::Play(path)) => {
                self.play_path_now(&path);
            }
            Some(PanelAction::PickCover) => {
                if self.pending_cover_image_rx.is_none() {
                    self.pending_cover_image_rx = Some(self.dialog.request_image_channel());
                }
            }
            Some(PanelAction::SmartSave) => self.smart_save(),
            Some(PanelAction::SmartAnalyze) => self.smart_analyze_missing(),
            Some(PanelAction::SmartDelete(i)) => self.smart_delete(i),
            _ => {}
        }
        self.dirty_tools = true;
        true
    }

    /// Contenido de la ventana Track Info (debajo de la barra de título del tema).
    fn paint_track_info_window(&mut self, img: &mut RgbaImage) {
        let scale = self.scale().max(1);
        let top_units = if self.theme.id() == ThemeId::RustampClassic { 16 } else { 24 };
        let top = Self::sp(top_units, scale);
        let style = self.theme.modal_style();
        let view = match (&self.current_full, &self.analysis_error) {
            (Some(full), _) => crate::track_info::AnalysisView::Ready(full),
            _ if self.analysis_running
                && self.analysis_path.is_some()
                && self.analysis_path == self.current_track_path() =>
            {
                crate::track_info::AnalysisView::Running
            }
            (None, Some(e)) => crate::track_info::AnalysisView::Failed(e),
            _ if self.current_track_path().is_none()
                && self.state.current_location.read().is_some() =>
            {
                crate::track_info::AnalysisView::Remote
            }
            _ => crate::track_info::AnalysisView::Missing,
        };
        let title = if self.track_title.is_empty() { "No track" } else { self.track_title.as_str() };
        let online = if !self.online_enabled {
            crate::track_info::OnlineView::Off
        } else if let Some(info) = &self.online_info {
            crate::track_info::OnlineView::Ready(info)
        } else if let Some(e) = &self.online_error {
            crate::track_info::OnlineView::Failed(e)
        } else if self.online_query().is_none() {
            crate::track_info::OnlineView::Unavailable
        } else {
            crate::track_info::OnlineView::Loading
        };
        let mut playback: Vec<(String, String)> = Vec::new();
        if !self.normalize_status.is_empty() {
            let state = if self.normalize_enabled { "" } else { " (Normalize is off)" };
            let mode = if self.normalize_album { "by album" } else { "by track" };
            playback.push((
                "Normalize".into(),
                format!("{}{state}", self.normalize_status.trim_start_matches("Gain ")),
            ));
            playback.push(("Normalize mode".into(), format!("{mode}, target {:.1} LUFS", self.normalize_target_lufs)));
        }
        if self.transpose_semitones.abs() > 0.01 {
            let st = rustamp_skin::theme::semitones_label(self.transpose_semitones);
            let key = self
                .current_full
                .as_ref()
                .and_then(|f| f.camelot.as_deref())
                .map(|k| match rustamp_skin::theme::camelot_shift(k, self.transpose_semitones) {
                    Some(to) => format!(" · key {k} → {to}"),
                    None => format!(" · key {k} → between keys"),
                })
                .unwrap_or_default();
            playback.push(("Transpose".into(), format!("{st}{key}")));
        }
        if self.pitch_lock && (self.playback_rate - 1.0).abs() > 0.001 {
            playback.push(("Pitch lock".into(), format!("on at {:.2}× (key unchanged)", self.playback_rate)));
        }
        let layout = crate::track_info::paint(
            img,
            &style,
            scale,
            top,
            self.info_scroll,
            title,
            self.track_info.as_ref(),
            view,
            online,
            &playback,
        );
        self.info_content_h = layout.content_h;
        self.info_actions = layout.actions;
        // Que el scroll no quede más allá del contenido.
        let view_h = img.height().saturating_sub(top);
        self.info_scroll = self.info_scroll.min(layout.content_h.saturating_sub(view_h));
    }

    /// Ventana DJ: modo, compases, graves y puntos de mezcla.
    fn paint_dj_window(&mut self, img: &mut RgbaImage) {
        let scale = self.scale().max(1);
        let top_units = if self.theme.id() == ThemeId::RustampClassic { 16 } else { 24 };
        let top = Self::sp(top_units, scale);
        let style = self.theme.modal_style();
        // Puntos de mezcla DJ: esta pista y la siguiente.
        let mut cue_data = Vec::new();
        if let Some(cur) = self.current_track_path().filter(|_| self.dj_enabled) {
            let pos = *self.state.position_ms.read() as f64 / 1000.0;
            cue_data.push((cur, "This track".to_string(), Some(pos)));
            if let Some(next) = self.peek_next_path() {
                let name = next.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                cue_data.push((next, format!("Next: {name}"), None));
            }
        }
        let mut owned = Vec::new();
        for (path, label, pos) in cue_data {
            let (Some(t), Some(full)) = (self.dj_track(&path), self.analysis_cache.get_full(&path)) else {
                continue;
            };
            let n = self.dj_bars as usize * rustamp_core::dj::BEATS_PER_BAR;
            let in_s = t.mix_in_index().map(|k| t.beats[k]);
            let out_k = t.mix_out_index(self.dj_bars);
            let out_s = out_k.map(|k| t.beats[k]);
            let fade_s = out_k
                .map(|k| rustamp_core::dj::grid_at(&t.beats, (k + n) as f64) - t.beats[k])
                .unwrap_or(0.0);
            owned.push((path, label, pos, full.wave.clone(), full.bpm, t, in_s, out_s, fade_s));
        }
        self.dj_cue_paths = owned.iter().map(|o| o.0.clone()).collect();
        let dj_views: Vec<crate::dj_view::DjCueView<'_>> = owned
            .iter()
            .map(|(_, label, pos, wave, bpm, t, in_s, out_s, fade_s)| crate::dj_view::DjCueView {
                label: label.clone(),
                duration_s: t.duration_s,
                beats: &t.beats,
                downbeat: t.downbeat,
                wave,
                in_s: *in_s,
                out_s: *out_s,
                in_manual: t.cue_in_s.is_some(),
                out_manual: t.cue_out_s.is_some(),
                fade_s: *fade_s,
                bpm: *bpm,
                position_s: *pos,
            })
            .collect();
        let bpm_now = self.current_full.as_ref().and_then(|f| f.bpm).map(|b| b * self.playback_rate);
        let input = crate::dj_view::DjInput {
            enabled: self.dj_enabled,
            bars: self.dj_bars,
            bars_s: bpm_now.filter(|b| *b > 0.0).map(|b| self.dj_bars as f64 * 4.0 * 60.0 / b),
            bass_swap: self.dj_bass_swap,
            status: &self.dj_status,
            cues: &dj_views,
        };
        let layout = crate::dj_view::paint(img, &style, scale, top, &input);
        self.dj_actions = layout.actions;
        self.dj_slider = layout.slider;
    }

    fn dj_click(&mut self, x: i32, y: i32) -> bool {
        use crate::dj_view::DjAction;
        let (sx, sy, sw, sh) = self.dj_slider;
        if sw > 0 && x >= sx as i32 && x < (sx + sw) as i32 && y >= sy as i32 && y < (sy + sh) as i32 {
            self.begin_slider(SliderDrag::DjWindowBars, x, y);
            return true;
        }
        let (ux, uy) = (x.max(0) as u32, y.max(0) as u32);
        let Some((rect, action)) = self
            .dj_actions
            .iter()
            .find(|((bx, by, bw, bh), _)| ux >= *bx && ux < bx + bw && uy >= *by && uy < by + bh)
            .cloned()
        else {
            return false;
        };
        match action {
            DjAction::Toggle => self.toggle_dj_enabled(),
            DjAction::BassSwap => {
                self.dj_bass_swap = !self.dj_bass_swap;
                self.status_message = if self.dj_bass_swap { "DJ: bass swap halfway".into() } else { "DJ: bass fades together".into() };
                self.dj_settings_changed();
            }
            DjAction::CueStrip(slot) => {
                let is_in = self.cue_nearest_is_in(slot, rect, ux);
                self.cue_drag = Some((slot, is_in, rect));
                self.drag_cue_to(ux);
            }
            DjAction::CueReset(slot) => {
                if let Some(p) = self.dj_cue_paths.get(slot) {
                    self.dj_cues.remove(&p.display().to_string());
                    self.status_message = "DJ: back to the automatic mix points".into();
                    self.dj_cues_changed();
                }
            }
        }
        self.dirty_dj = true;
        true
    }

    /// Artista y título para buscar online (etiquetas, o "Artista - Título").
    fn online_query(&self) -> Option<(String, String)> {
        let info = self.track_info.as_ref()?;
        let tag = |k: &str| {
            info.tags
                .iter()
                .find(|(n, _)| n == k)
                .map(|(_, v)| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        match (tag("Artist"), tag("Title")) {
            (Some(a), Some(t)) => Some((a, t)),
            _ => {
                let stem = info.path.file_stem()?.to_string_lossy().to_string();
                let (a, t) = stem.split_once(" - ")?;
                Some((a.trim().to_string(), t.trim().to_string()))
            }
        }
    }

    /// Lanza la consulta online si Track Info está abierta y aún no se hizo
    /// para esta pista. Nunca bloquea: corre en un hilo.
    fn maybe_fetch_online(&mut self) {
        if !self.online_enabled || self.online_rx.is_some() {
            return;
        }
        let open = self.windows.iter().any(|(_, ws)| ws.kind == WinKind::Analysis && ws.visible);
        if !open {
            return;
        }
        let Some((artist, title)) = self.online_query() else { return };
        let key = format!("{artist}\u{1f}{title}");
        if self.online_key.as_deref() == Some(key.as_str()) {
            return;
        }
        self.online_key = Some(key.clone());
        self.online_info = None;
        self.online_error = None;
        self.dirty_analysis = true;
        let (tx, rx) = std::sync::mpsc::channel();
        self.online_rx = Some(rx);
        let _ = std::thread::Builder::new().name("online-info".into()).spawn(move || {
            let result = rustamp_tools::online::fetch(&artist, &title).map_err(|e| {
                use rustamp_tools::mb::MbError;
                match e.downcast_ref::<MbError>() {
                    Some(MbError::Busy) => "MusicBrainz is busy (tried 4 times).".to_string(),
                    Some(MbError::Offline) => "no connection to MusicBrainz.".to_string(),
                    Some(MbError::Http(c)) => format!("MusicBrainz error {c}."),
                    Some(MbError::BadData) => "unexpected answer from MusicBrainz.".to_string(),
                    None => {
                        let msg = format!("{e:#}");
                        if msg.contains("dns") || msg.contains("connect") || msg.contains("timed out") {
                            "no connection.".to_string()
                        } else {
                            msg.chars().take(60).collect()
                        }
                    }
                }
            });
            let _ = tx.send((key, result));
        });
    }

    /// Rellena la duración de las pistas locales que aún no la tienen.
    fn poll_durations(&mut self) {
        if let Some(rx) = &self.duration_rx {
            let mut got = Vec::new();
            let mut done = false;
            loop {
                match rx.try_recv() {
                    Ok(batch) => got.extend(batch),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(_) => {
                        done = true;
                        break;
                    }
                }
            }
            if done {
                self.duration_rx = None;
            }
            if !got.is_empty() {
                let map: HashMap<PathBuf, u64> = got.into_iter().filter(|(_, ms)| *ms > 0).collect();
                let mut pl = self.state.playlist.write();
                for e in pl.entries_mut() {
                    if e.duration_ms.is_none() {
                        if let Some(ms) = e.location.as_path().and_then(|p| map.get(p)) {
                            e.duration_ms = Some(*ms);
                        }
                    }
                }
                drop(pl);
                self.dirty_playlist = true;
            }
            return;
        }
        let missing: Vec<PathBuf> = self
            .state
            .playlist
            .read()
            .entries()
            .iter()
            .filter(|e| e.duration_ms.is_none())
            .filter_map(|e| e.location.as_path().map(Path::to_path_buf))
            .filter(|p| !self.duration_tried.contains(p))
            .collect();
        if missing.is_empty() {
            return;
        }
        self.duration_tried.extend(missing.iter().cloned());
        self.duration_rx = Some(spawn_duration_scan(missing));
    }

    fn poll_online(&mut self) {
        let Some(rx) = &self.online_rx else { return };
        match rx.try_recv() {
            Ok((key, result)) => {
                self.online_rx = None;
                if self.online_key.as_deref() == Some(key.as_str()) {
                    match result {
                        Ok(info) => self.online_info = Some(info),
                        Err(e) => self.online_error = Some(e),
                    }
                    self.dirty_analysis = true;
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(_) => self.online_rx = None,
        }
    }

    fn cue_time_at(&self, slot: usize, rect: crate::track_info::Rect, x: u32) -> Option<(PathBuf, rustamp_core::dj::DjTrack, f64)> {
        let path = self.dj_cue_paths.get(slot)?.clone();
        let t = self.dj_track(&path)?;
        let (rx, _, rw, _) = rect;
        let f = (x.saturating_sub(rx) as f64 / rw.max(1) as f64).clamp(0.0, 1.0);
        let time = f * t.duration_s;
        Some((path, t, time))
    }

    /// ¿El clic en la franja está más cerca de la entrada que de la salida?
    fn cue_nearest_is_in(&self, slot: usize, rect: crate::track_info::Rect, x: u32) -> bool {
        let Some((_, t, time)) = self.cue_time_at(slot, rect, x) else { return true };
        let in_s = t.mix_in_index().map(|k| t.beats[k]);
        let out_s = t.mix_out_index(self.dj_bars).map(|k| t.beats[k]);
        match (in_s, out_s) {
            (Some(i), Some(o)) => (time - i).abs() <= (time - o).abs(),
            (None, Some(_)) => false,
            _ => true,
        }
    }

    /// Lleva el punto que se arrastra al compás más cercano a `x`.
    fn drag_cue_to(&mut self, x: u32) {
        let Some((slot, is_in, rect)) = self.cue_drag else { return };
        let Some((path, t, time)) = self.cue_time_at(slot, rect, x) else { return };
        let Some(k) = t.nearest_downbeat(time) else { return };
        let ms = (t.beats[k] * 1000.0).round() as u64;
        let key = path.display().to_string();
        let cue = self.dj_cues.entry(key).or_default();
        let field = if is_in { &mut cue.in_ms } else { &mut cue.out_ms };
        if *field == Some(ms) {
            return;
        }
        *field = Some(ms);
        let when = crate::media::format_time_ms(ms);
        self.status_message = if is_in {
            format!("DJ: this track will come in at {when}")
        } else {
            format!("DJ: the mix out of this track starts at {when}")
        };
        self.dj_cues_changed();
    }

    fn dj_cues_changed(&mut self) {
        self.dj_cues.retain(|_, c| !c.is_empty());
        self.dj_last_plan = None;
        self.update_dj_plan();
        self.dirty_dj = true;
    }

    fn scroll_track_info(&mut self, delta_px: i32) {
        let next = (self.info_scroll as i64 + delta_px as i64).max(0) as u32;
        self.info_scroll = next.min(self.info_content_h);
        self.dirty_analysis = true;
    }

    /// Clic en Track Info: Analyze, Show in folder, Online ON/OFF o un enlace.
    fn track_info_click(&mut self, x: i32, y: i32) -> bool {
        let (x, y) = (x.max(0) as u32, y.max(0) as u32);
        let Some(action) = self
            .info_actions
            .iter()
            .find(|((bx, by, bw, bh), _)| x >= *bx && x < bx + bw && y >= *by && y < by + bh)
            .map(|(_, a)| a.clone())
        else {
            return false;
        };
        use crate::track_info::InfoAction;
        match action {
            InfoAction::Analyze => self.run_current_track_analysis(),
            InfoAction::Cover => {
                let now = std::time::Instant::now();
                if self.last_cover_click.is_some_and(|t| now.duration_since(t).as_millis() < 450) {
                    self.pending_cover_open = true;
                    self.last_cover_click = None;
                } else {
                    self.last_cover_click = Some(now);
                    self.status_message = "Double-click the cover to see it large".into();
                }
            }
            InfoAction::ShowInFolder => {
                if let Some(p) = self.track_info.as_ref().map(|i| i.path.clone()) {
                    self.status_message = match crate::reveal::show_in_folder(&p) {
                        Ok(()) => "Opening the folder…".into(),
                        Err(e) => format!("Could not open the folder: {e}"),
                    };
                }
            }
            InfoAction::ToggleOnline => {
                self.online_enabled = !self.online_enabled;
                if !self.online_enabled {
                    self.online_key = None;
                    self.online_info = None;
                    self.online_error = None;
                }
                self.save_session(true);
            }
            InfoAction::OpenUrl(url) => {
                if let Err(e) = crate::reveal::open_url(&url) {
                    self.status_message = format!("Could not open the link: {e}");
                }
            }
        }
        self.dirty_analysis = true;
        true
    }

    fn progress_for(&self, kind: WinKind) -> Option<&rustamp_tools::commands::Progress> {
        match kind {
            WinKind::Tools => self.tools_progress.as_ref(),
            WinKind::Playlist => self.batch_progress.as_ref(),
            _ => None,
        }
    }

    /// Rectángulos (barra, botón Cancelar) de la franja de progreso, abajo.
    fn progress_strip_rects(&self, w: u32, h: u32) -> ((u32, u32, u32, u32), (u32, u32, u32, u32)) {
        let scale = self.scale().max(1);
        let sp = |v: u32| Self::sp(v, scale);
        let strip_h = sp(24);
        let y = h.saturating_sub(strip_h);
        let btn_w = sp(58);
        let pad = sp(6);
        let btn = (w.saturating_sub(btn_w + pad), y + sp(4), btn_w, strip_h - sp(8));
        let bar = (pad, y, w.saturating_sub(btn_w + pad * 3), strip_h);
        (bar, btn)
    }

    fn paint_progress_strip(&self, kind: WinKind, img: &mut RgbaImage) {
        let Some(progress) = self.progress_for(kind) else { return };
        let (done, total, stage) = progress.snapshot();
        let cancelling = progress.is_cancelled();
        let scale = self.scale().max(1);
        let sp = |v: u32| Self::sp(v, scale);
        let style = self.theme.modal_style();
        let (w, h) = (img.width(), img.height());
        let ((bx, by, bw, bh), (cx, cy, cw, ch)) = self.progress_strip_rects(w, h);
        // Fondo de la franja a todo el ancho.
        style.paint_panel(img, 0, by, w, bh, None);
        // Texto: etapa y n/total encima de la barra.
        let label = if cancelling {
            "Cancelando…".to_string()
        } else if total > 0 {
            format!("{stage}  {done}/{total}")
        } else {
            format!("{stage}…")
        };
        style.draw_caption(img, bx, by + sp(2), &label, style.text, scale);
        // Barra.
        let track_y = by + bh - sp(8);
        let track_h = sp(4).max(2);
        rustamp_skin::modal::ModalStyle::fill(img, bx, track_y, bw, track_h, style.input_bg);
        let ratio = if total > 0 { (done as f64 / total as f64).clamp(0.0, 1.0) } else { 0.0 };
        let fill_w = (bw as f64 * ratio) as u32;
        if total == 0 {
            // Sin total conocido: segmento que se desplaza.
            let t = (std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() / 8)
                .unwrap_or(0)) as u32;
            let seg = bw / 4;
            let x = bx + (t % bw.max(1)).min(bw.saturating_sub(seg));
            rustamp_skin::modal::ModalStyle::fill(img, x, track_y, seg, track_h, style.accent);
        } else {
            rustamp_skin::modal::ModalStyle::fill(img, bx, track_y, fill_w, track_h, style.accent);
        }
        // Botón Cancelar.
        style.paint_button(img, cx, cy, cw, ch, cancelling);
        let tw = rustamp_skin::ui_font::measure_text(
            style.typography.typeface,
            "Cancel",
            rustamp_skin::ui_font::ui_px_sized(style.typography.typeface, scale, rustamp_skin::ui_font::TextSize::Caption),
        ) as u32;
        style.draw_caption(
            img,
            cx + cw.saturating_sub(tw) / 2,
            cy + ch.saturating_sub(sp(10)) / 2,
            "Cancel",
            if cancelling { style.muted } else { style.danger },
            scale,
        );
    }

    /// Clic en "Cancel" de la franja de progreso.
    fn progress_cancel_click(&mut self, kind: WinKind, window_id: WindowId, x: i32, y: i32) -> bool {
        let Some(progress) = self.progress_for(kind).cloned() else { return false };
        let Some(size) = self.surfaces.get(&window_id).map(|s| s.window.inner_size()) else {
            return false;
        };
        let (_, (cx, cy, cw, ch)) = self.progress_strip_rects(size.width, size.height);
        let inside = x >= cx as i32 && x < (cx + cw) as i32 && y >= cy as i32 && y < (cy + ch) as i32;
        if inside {
            progress.cancel();
            self.status_message = "Cancelando…".into();
            self.dirty_main = true;
            self.dirty_tools = true;
            self.dirty_playlist = true;
        }
        inside
    }
}

/// Duración para la lista: "3:45", o "1:02:10" si pasa de una hora.
fn format_track_len(ms: u64) -> String {
    let t = ms / 1000;
    if t >= 3600 {
        format!("{}:{:02}:{:02}", t / 3600, (t / 60) % 60, t % 60)
    } else {
        format!("{}:{:02}", t / 60, t % 60)
    }
}

/// Lee la duración de cada archivo desde su cabecera (sin decodificar el
/// audio) en un hilo aparte; manda los resultados por lotes.
fn spawn_duration_scan(paths: Vec<PathBuf>) -> Receiver<Vec<(PathBuf, u64)>> {
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = std::thread::Builder::new().name("durations".into()).spawn(move || {
        let mut batch = Vec::new();
        for p in paths {
            let ms = lofty::probe::Probe::open(&p)
                .ok()
                .map(|probe| probe.options(lofty::config::ParseOptions::new().read_tags(false).read_cover_art(false)))
                .and_then(|probe| probe.read().ok())
                .map(|f| lofty::file::AudioFile::properties(&f).duration().as_millis() as u64)
                .unwrap_or(0);
            batch.push((p, ms));
            if batch.len() >= 40 {
                if tx.send(std::mem::take(&mut batch)).is_err() {
                    return;
                }
            }
        }
        let _ = tx.send(batch);
    });
    rx
}

#[cfg(test)]
mod len_tests {
    #[test]
    fn track_len() {
        assert_eq!(super::format_track_len(225_000), "3:45");
        assert_eq!(super::format_track_len(3_730_000), "1:02:10");
    }
}

/// Claves del menú Ordenar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SortKey {
    Title,
    Artist,
    Bpm,
    Length,
    Key,
    File,
}

const SORT_KEYS: [SortKey; 6] = [SortKey::Title, SortKey::Artist, SortKey::Bpm, SortKey::Length, SortKey::Key, SortKey::File];

impl SortKey {
    fn label(self) -> &'static str {
        match self {
            SortKey::Title => "title",
            SortKey::Artist => "artist",
            SortKey::Bpm => "BPM",
            SortKey::Length => "length",
            SortKey::Key => "key (Camelot)",
            SortKey::File => "file name",
        }
    }
}

enum SortValue {
    Text(String),
    Num(Option<f64>),
}

/// Ordena; los que no tienen dato (sin analizar) van siempre al final.
fn compare_sort_values(a: &SortValue, b: &SortValue, asc: bool) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let o = match (a, b) {
        (SortValue::Text(x), SortValue::Text(y)) => x.cmp(y),
        (SortValue::Num(Some(x)), SortValue::Num(Some(y))) => x.partial_cmp(y).unwrap_or(Ordering::Equal),
        (SortValue::Num(None), SortValue::Num(Some(_))) => return Ordering::Greater,
        (SortValue::Num(Some(_)), SortValue::Num(None)) => return Ordering::Less,
        _ => Ordering::Equal,
    };
    if asc { o } else { o.reverse() }
}

/// "8A" → 8.0, "8B" → 8.5 (para ordenar por la rueda Camelot).
fn camelot_rank(c: &str) -> Option<f64> {
    let c = c.trim();
    let (num, letter) = c.split_at(c.len().checked_sub(1)?);
    let n: f64 = num.parse().ok()?;
    match letter {
        "A" | "a" => Some(n),
        "B" | "b" => Some(n + 0.5),
        _ => None,
    }
}

/// Textos del menú Ordenar (y si cada opción está disponible).
/// Reglas de las playlists inteligentes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SmartRule {
    SameKey,
    SimilarBpm,
    MostPlayed,
    NeverPlayed,
    RecentlyAdded,
}

const SMART_RULES: [SmartRule; 5] = [
    SmartRule::SameKey,
    SmartRule::SimilarBpm,
    SmartRule::MostPlayed,
    SmartRule::NeverPlayed,
    SmartRule::RecentlyAdded,
];

impl SmartRule {
    fn label(self) -> &'static str {
        match self {
            SmartRule::SameKey => "Key that mixes with this one",
            SmartRule::SimilarBpm => "BPM like this one (±6%)",
            SmartRule::MostPlayed => "Most played (top 100)",
            SmartRule::NeverPlayed => "Never played",
            SmartRule::RecentlyAdded => "Added in the last 30 days",
        }
    }
    fn playlist_name(self) -> &'static str {
        match self {
            SmartRule::SameKey => "Smart · Same key",
            SmartRule::SimilarBpm => "Smart · Same BPM",
            SmartRule::MostPlayed => "Smart · Most played",
            SmartRule::NeverPlayed => "Smart · Never played",
            SmartRule::RecentlyAdded => "Smart · Recent",
        }
    }
}

fn camelot_compatible(a: &str, b: &str) -> bool {
    rustamp_core::smart::camelot_compatible(a, b)
}

fn sort_menu_labels(current: Option<(SortKey, bool)>, can_undo: bool) -> Vec<(String, bool)> {
    let mut v: Vec<(String, bool)> = SORT_KEYS
        .iter()
        .map(|k| {
            let mark = match current {
                Some((c, asc)) if c == *k => if asc { "  ▲ (click: ▼)" } else { "  ▼ (click: ▲)" },
                _ => "",
            };
            let mut name = k.label().to_string();
            if let Some(first) = name.get_mut(0..1) {
                first.make_ascii_uppercase();
            }
            (format!("Sort by {name}{mark}"), true)
        })
        .collect();
    v.push(("Undo last sort".into(), can_undo));
    v.push(("Save as new playlist…".into(), true));
    v
}

#[cfg(test)]
mod sort_tests {
    use super::*;

    #[test]
    fn camelot_neighbours_mix() {
        assert!(camelot_compatible("8A", "8A"));
        assert!(camelot_compatible("8A", "9A"));
        assert!(camelot_compatible("1B", "12B"), "la rueda da la vuelta");
        assert!(camelot_compatible("8A", "8B"));
        assert!(!camelot_compatible("8A", "9B"));
        assert!(!camelot_compatible("8A", "10A"));
        assert!(!camelot_compatible("x", "8A"));
    }

    #[test]
    fn camelot_and_missing_last() {
        assert_eq!(camelot_rank("8A"), Some(8.0));
        assert_eq!(camelot_rank("12B"), Some(12.5));
        assert_eq!(camelot_rank("x"), None);
        let vals = vec![SortValue::Num(None), SortValue::Num(Some(120.0)), SortValue::Num(Some(90.0))];
        let mut o: Vec<usize> = (0..3).collect();
        o.sort_by(|&a, &b| compare_sort_values(&vals[a], &vals[b], false));
        assert_eq!(o, vec![1, 2, 0]);
        o.sort_by(|&a, &b| compare_sort_values(&vals[a], &vals[b], true));
        assert_eq!(o, vec![2, 1, 0]);
    }
}


/// Analyze con letras: busca en LRCLIB las que faltan y las guarda como .lrc
/// (nunca sobrescribe). Devuelve el resumen.
fn batch_lyrics(
    tracks: &[PathBuf],
    cache: &rustamp_tools::cache::AnalysisCache,
    progress: &rustamp_tools::commands::Progress,
) -> String {
    use rustamp_tools::lyrics::{self, AutoSave};
    progress.stage("Buscando letras", tracks.len());
    let (mut saved, mut had, mut missing, mut read_only, mut failed) = (0, 0, 0, 0, 0);
    for (i, path) in tracks.iter().enumerate() {
        if progress.is_cancelled() {
            return format!("letras canceladas ({saved} guardadas)");
        }
        progress.set(i);
        if lyrics::lrc_path(path).exists() || lyrics::load_local(path).is_some() {
            had += 1;
            continue;
        }
        let duration = cache.get_full(path).map(|f| f.duration_s);
        let started = std::time::Instant::now();
        match lyrics::fetch_for_track(path, duration) {
            Ok(Some(l)) if !l.lines.iter().all(|x| x.text == "(instrumental)") => match lyrics::autosave(path, &l) {
                AutoSave::Saved(_) => saved += 1,
                AutoSave::Exists => had += 1,
                AutoSave::ReadOnly => read_only += 1,
                AutoSave::Failed(_) => failed += 1,
            },
            Ok(_) => missing += 1,
            Err(_) => failed += 1,
        }
        // Amable con LRCLIB: como mucho ~3 consultas por segundo.
        let spent = started.elapsed();
        if spent > std::time::Duration::from_millis(20) {
            std::thread::sleep(std::time::Duration::from_millis(350).saturating_sub(spent));
        }
    }
    let mut out = format!("letras: {saved} guardadas, {had} ya tenían, {missing} sin letra");
    if read_only > 0 {
        out.push_str(&format!(", {read_only} en carpetas de solo lectura"));
    }
    if failed > 0 {
        out.push_str(&format!(", {failed} con error"));
    }
    out
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Pistas de la biblioteca que cumplen la regla, en el orden de la biblioteca.
fn smart_matches(
    rule: &rustamp_core::smart::SmartPlaylist,
    facts: &[(rustamp_core::playlist::PlaylistEntry, rustamp_core::smart::Facts)],
    now: u64,
) -> Vec<rustamp_core::playlist::PlaylistEntry> {
    facts
        .iter()
        .filter(|(_, f)| rule.evaluate(f, now) == rustamp_core::smart::Verdict::Yes)
        .map(|(e, _)| e.clone())
        .collect()
}

/// Lee etiquetas, análisis, escuchas y fecha de cada pista (en un hilo).
fn gather_smart_facts(
    entries: Vec<rustamp_core::playlist::PlaylistEntry>,
    stats: &rustamp_core::stats::PlayStats,
) -> Vec<(rustamp_core::playlist::PlaylistEntry, rustamp_core::smart::Facts)> {
    let cache = rustamp_tools::cache::AnalysisCache::load();
    let mut out = Vec::with_capacity(entries.len());
    for e in entries {
        let Some(path) = e.location.as_path().map(Path::to_path_buf) else { continue };
        let Ok(meta) = std::fs::metadata(&path) else { continue };
        let added = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs());
        let stat = stats.get(&path);
        let mut f = rustamp_core::smart::Facts {
            play_count: stat.count,
            last_played: (stat.count > 0 && stat.last > 0).then_some(stat.last),
            added,
            ..Default::default()
        };
        if let Some(t) = e.location.as_cue() {
            f.artist = t.artist().map(str::to_string);
            f.genre = t.genre.clone();
            f.year = t.date.as_deref().and_then(|d| d.get(..4)).and_then(|y| y.parse().ok());
            f.duration_s = t.duration_ms().map(|ms| ms as f64 / 1000.0);
        } else {
            if let Ok(tags) = rustamp_tools::tags::Tags::read(&path) {
                f.artist = tags.artist.or(tags.album_artist);
                f.genre = tags.genre;
                f.year = tags.year.map(|y| y as i32);
            }
            if let Some(full) = cache.get_full(&path) {
                f.bpm = full.bpm;
                f.key = full.camelot.clone();
                f.lufs = full.lufs;
                f.duration_s = Some(full.duration_s);
            }
            if f.duration_s.is_none() {
                f.duration_s = e.duration_ms.map(|ms| ms as f64 / 1000.0);
            }
        }
        out.push((e, f));
    }
    out
}

/// Texto de la pestaña Scrobble a partir del estado del scrobbler.
fn scrobble_view(st: &rustamp_tools::scrobble::Status) -> rustamp_skin::theme::ScrobbleView {
    // Que no se meta debajo del botón.
    fn fit(s: String) -> String {
        const MAX: usize = 38;
        if s.chars().count() <= MAX {
            s
        } else {
            format!("{}…", s.chars().take(MAX - 1).collect::<String>())
        }
    }
    fn account(user: &Option<String>, err: &Option<String>, queue: usize, reconnect: &'static str) -> (String, &'static str) {
        let queued = if queue > 0 { format!(" · {queue} queued") } else { String::new() };
        match (user, err) {
            (Some(u), Some(e)) if e.starts_with("will retry") => (format!("{u}{queued} · {e}"), "Disconnect"),
            (Some(u), Some(e)) => (format!("{u}: {e}"), reconnect),
            (Some(u), None) => (format!("Connected as {u}{queued}"), "Disconnect"),
            (None, Some(e)) => (e.clone(), reconnect),
            (None, None) => (String::new(), reconnect),
        }
    }
    let (mut lb_label, lb_button) = account(&st.lb_user, &st.lb_error, st.lb_queue, "Paste token");
    if lb_label.is_empty() {
        lb_label = "Not connected: copy your token, then".into();
    }
    let (lf_label, lf_button) = if !st.lf_available {
        ("Needs the app's Last.fm API key".to_string(), "")
    } else if st.lf_waiting {
        ("Allow RustAMP+ in the browser, then".to_string(), "I allowed it")
    } else {
        let (l, b) = account(&st.lf_user, &st.lf_error, st.lf_queue, "Connect");
        (if l.is_empty() { "Not connected".to_string() } else { l }, b)
    };
    let mut hints = Vec::new();
    if st.lb_user.is_none() {
        hints.push("ListenBrainz token: listenbrainz.org/settings".to_string());
    }
    hints.push(match &st.last_ok {
        Some(t) => fit(format!("Last sent: {t}")),
        None => "Tracks over 30 s count at half (or 4 min).".to_string(),
    });
    hints.push("OFF = nothing is sent. Offline plays wait in a queue.".to_string());
    rustamp_skin::theme::ScrobbleView {
        lb_enabled: st.lb_enabled,
        lb_label: fit(lb_label),
        lb_button,
        lf_available: st.lf_available,
        lf_enabled: st.lf_enabled,
        lf_label: fit(lf_label),
        lf_button,
        hints,
    }
}

/// Géneros y artistas de la biblioteca, los más frecuentes primero.
fn smart_suggestions(
    facts: &[(rustamp_core::playlist::PlaylistEntry, rustamp_core::smart::Facts)],
) -> (Vec<String>, Vec<String>) {
    let rank = |get: &dyn Fn(&rustamp_core::smart::Facts) -> Option<String>| -> Vec<String> {
        let mut count: std::collections::HashMap<String, (String, usize)> = std::collections::HashMap::new();
        for (_, f) in facts {
            if let Some(v) = get(f).map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) {
                count.entry(v.to_lowercase()).or_insert_with(|| (v, 0)).1 += 1;
            }
        }
        let mut v: Vec<(String, usize)> = count.into_values().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
        v.into_iter().map(|(s, _)| s).collect()
    };
    (rank(&|f| f.genre.clone()), rank(&|f| f.artist.clone()))
}
