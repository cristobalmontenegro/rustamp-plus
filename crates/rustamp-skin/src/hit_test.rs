use crate::loader::ClassicSkin;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkinButton {
    Play,
    Pause,
    Stop,
    Previous,
    Next,
    Shuffle,
    Repeat,
    Volume,
    Balance,
    Seek,
    EqOn,
    /// Abre la lista de presets del ecualizador.
    EqPresets,
    Close,
    Windowshade,
    TitleDrag,
    OpenFiles,
    OpenFolder,
    /// Open paste/type URL dialog (Google Drive, later streams).
    OpenUrl,
    PlaylistRow(usize),
    PlaylistScrollUp,
    PlaylistScrollDown,
    PlaylistScrollBar,
    /// Toggle favorites-only filter on the playlist window.
    FavoritesFilter,
    /// Open playlist picker dropdown.
    PlaylistPicker,
    /// Create a new named playlist.
    PlaylistNew,
    /// Menú "Ordenar" de la playlist.
    PlaylistSort,
    /// Delete the active (or selected) playlist.
    PlaylistDelete,
    EqBand(usize),
    EqPreamp,
    /// Toggle playlist window visibility from the main dock.
    TogglePlaylist,
    /// Toggle equalizer window visibility from the main dock.
    ToggleEq,
    /// Open/toggle the music tools window.
    ToggleTools,
    /// Toggle speed window.
    ToggleSpeed,
    /// Toggle analysis window.
    ToggleAnalysis,
    /// Toggle reverse playback window.
    ToggleReverse,
    /// Mostrar/ocultar la ventana de letras.
    ToggleLyrics,
    /// Playback speed preset (percent: 50..=400).
    SetSpeed(u16),
    /// Analyze the current track (BPM + LUFS).
    RunAnalysis,
    /// Analyze every local track in the playlist (BPM + LUFS).
    AnalyzeAllPlaylist,
    /// Normalize target slider (−30 to −5 LUFS) in Settings → Normalize.
    NormalizeSlider,
    /// Toggle normalization on/off.
    NormalizeToggle,
    /// BPM Sync target slider (40–240 BPM) in Settings → BPM Sync.
    BpmSlider,
    /// Toggle BPM sync on/off.
    BpmSyncToggle,
    /// Botón (icono metrónomo) de BPM Sync en la ventana principal.
    BpmSyncButton,
    /// Settings → Normalize: modo (false = por pista, true = por álbum).
    NormalizeMode(bool),
    /// Mix → sin mezcla: true = gapless, false = pequeño silencio.
    GaplessMode(bool),
    /// Settings → Lyrics: buscar en LRCLIB.
    LyricsOnlineToggle,
    /// Settings → Lyrics: interruptores extra (0 autoguardar, 1 Analyze).
    LyricsExtra(usize),
    /// Settings → Scrobble: fila 0 LB on/off, 1 botón LB, 2 Last.fm on/off, 3 botón Last.fm.
    ScrobbleRow(usize),
    /// Settings → Appearance: acerca de y licencias.
    AboutLicenses,
    /// Settings → Pitch: barra de transposición (−12…+12 semitonos).
    TransposeSlider,
    /// Settings → Pitch: calidad (0 rápida, 1 normal, 2 alta).
    PitchQuality(u8),
    /// Toggle reverse playback on/off.
    ReverseToggle,
    /// Crossfade duration in milliseconds.
    SetCrossfade(u32),
    /// Crossfade duration slider (0–30 s) in Settings → Mix.
    CrossfadeSlider,
    /// Library action from the Tools window (index into the action list).
    LibraryAction(usize),
    /// Choose the folder the library actions operate on.
    ChooseLibraryFolder,
    /// Rescan the library folder: drop missing tracks, pick up new files.
    LibraryRescan,
    /// Increase playback speed by one step.
    SpeedUp,
    /// Decrease playback speed by one step.
    SpeedDown,
    /// Click on the speed value: back to 1.00×.
    SpeedReset,
    /// Toggle pitch-preserving playback (independent of speed).
    TogglePitchLock,
    /// Reverse playback toggle (button next to Play).
    ToggleReversePlayback,
    /// Mix / crossfade on/off toggle (crossed arrows).
    ToggleMixButton,
    /// Modo DJ on/off (ventana principal y Settings → DJ).
    DjToggle,
    /// Settings → DJ: barra de compases de mezcla (4/8/16/32).
    DjBarsSlider,
    /// Settings → DJ: graves (true = intercambio a mitad de mezcla).
    DjBassSwap(bool),
    /// Open settings window.
    Settings,
    /// Settings tab index (0 = Appearance).
    SettingsTab(usize),
    /// Select theme by index in ThemeId::all().
    SelectTheme(usize),
    /// UI scale slider in settings.
    UiScale,
    /// Bottom-right resize grip (playlist).
    ResizeSe,
    None,
}

#[derive(Debug, Clone, Copy)]
pub struct HitRegion {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub button: SkinButton,
}

impl HitRegion {
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

/// Classic main window layout (275×116 at 1×).
pub mod main_layout {
    pub const TITLE_X: i32 = 20;
    pub const TITLE_Y: i32 = 30;
    pub const TITLE_W: i32 = 84;
    pub const TIME_X: i32 = 110;
    pub const TIME_Y: i32 = 30;
    pub const TIME_W: i32 = 58;
    pub const VOL_X: i32 = 107;
    pub const VOL_Y: i32 = 58;
    pub const VOL_W: i32 = 68;
    pub const VOL_H: i32 = 10;
    pub const BAL_X: i32 = 177;
    pub const BAL_Y: i32 = 58;
    pub const BAL_W: i32 = 38;
    pub const BAL_H: i32 = 10;
    pub const SEEK_X: i32 = 107;
    pub const SEEK_Y: i32 = 89;
    pub const SEEK_W: i32 = 57;
    pub const SEEK_H: i32 = 10;
    pub const TRANSPORT_Y: i32 = 89;
    pub const TRANSPORT_H: i32 = 18;
    pub const TRANSPORT_W: i32 = 18;
    /// Five transport buttons fit within 275px width.
    pub const TRANSPORT_X: [i32; 5] = [158, 176, 194, 212, 230];
}

pub mod playlist_layout {
    pub const LIST_X: i32 = 8;
    pub const LIST_Y: i32 = 18;
    pub const LIST_W: i32 = 236;
    pub const ROW_H: i32 = 14;
    pub const VISIBLE_ROWS: usize = 11;
    pub const SCROLLBAR_X: i32 = 246;
    pub const SCROLLBAR_Y: i32 = 18;
    pub const SCROLLBAR_W: i32 = 8;
    pub const SCROLLBAR_H: i32 = 154;
}

pub mod eq_layout {
    pub const GRAPH_TOP: i32 = 40;
    pub const GRAPH_BOTTOM: i32 = 90;
    pub const BAND_X0: i32 = 21;
    pub const BAND_SPACING: i32 = 22;
    pub const BAND_W: i32 = 8;
    pub const PREAMP_X: i32 = 3;
    pub const PREAMP_W: i32 = 8;
}
use main_layout as ml;
use playlist_layout as pl;
use eq_layout as el;

fn title_bar_hits(width: i32, scale: u32, shade: bool) -> Vec<HitRegion> {
    let s = scale.max(1) as i32;
    let mut regions = Vec::new();
    if shade {
        regions.push(HitRegion {
            x: (width - 24) * s,
            y: 3 * s,
            w: 10 * s,
            h: 9 * s,
            button: SkinButton::Windowshade,
        });
    }
    regions.push(HitRegion {
        x: (width - 12) * s,
        y: 3 * s,
        w: 10 * s,
        h: 9 * s,
        button: SkinButton::Close,
    });
    regions.push(HitRegion {
        x: 14 * s,
        y: 0,
        w: (width - 38) * s,
        h: 14 * s,
        button: SkinButton::TitleDrag,
    });
    regions
}

/// Default hit regions for classic main window (275x116 at 1x).
pub fn main_window_hits(scale: u32) -> Vec<HitRegion> {
    let s = scale.max(1) as i32;
    let mut regions = title_bar_hits(275, scale, true);
    let transport = [
        SkinButton::Previous,
        SkinButton::Play,
        SkinButton::Pause,
        SkinButton::Stop,
        SkinButton::Next,
    ];
    for (i, button) in transport.iter().enumerate() {
        regions.push(HitRegion {
            x: ml::TRANSPORT_X[i] * s,
            y: ml::TRANSPORT_Y * s,
            w: ml::TRANSPORT_W * s,
            h: ml::TRANSPORT_H * s,
            button: *button,
        });
    }
    regions.extend([
        HitRegion {
            x: 246 * s,
            y: 58 * s,
            w: 14 * s,
            h: 11 * s,
            button: SkinButton::Shuffle,
        },
        HitRegion {
            x: 260 * s,
            y: 58 * s,
            w: 14 * s,
            h: 11 * s,
            button: SkinButton::Repeat,
        },
        HitRegion {
            x: ml::SEEK_X * s,
            y: ml::SEEK_Y * s,
            w: ml::SEEK_W * s,
            h: ml::SEEK_H * s,
            button: SkinButton::Seek,
        },
        HitRegion {
            x: ml::VOL_X * s,
            y: ml::VOL_Y * s,
            w: ml::VOL_W * s,
            h: ml::VOL_H * s,
            button: SkinButton::Volume,
        },
        HitRegion {
            x: ml::BAL_X * s,
            y: ml::BAL_Y * s,
            w: ml::BAL_W * s,
            h: ml::BAL_H * s,
            button: SkinButton::Balance,
        },
    ]);
    regions
}

/// Playlist editor hit regions (260x200 at 1x).
pub fn playlist_window_hits(scale: u32, scroll: usize) -> Vec<HitRegion> {
    let s = scale.max(1) as i32;
    let mut regions = title_bar_hits(260, scale, false);
    // Row index is visible slot 0..VISIBLE_ROWS; UI maps through scroll + filter.
    let _ = scroll;
    for i in 0..pl::VISIBLE_ROWS {
        regions.push(HitRegion {
            x: pl::LIST_X * s,
            y: (pl::LIST_Y + i as i32 * pl::ROW_H) * s,
            w: pl::LIST_W * s,
            h: pl::ROW_H * s,
            button: SkinButton::PlaylistRow(i),
        });
    }
    regions.push(HitRegion {
        x: pl::SCROLLBAR_X * s,
        y: pl::SCROLLBAR_Y * s,
        w: pl::SCROLLBAR_W * s,
        h: pl::SCROLLBAR_H * s,
        button: SkinButton::PlaylistScrollBar,
    });
    regions.extend([
        HitRegion {
            x: 8 * s,
            y: 182 * s,
            w: 78 * s,
            h: 16 * s,
            button: SkinButton::OpenFiles,
        },
        HitRegion {
            x: 90 * s,
            y: 182 * s,
            w: 78 * s,
            h: 16 * s,
            button: SkinButton::OpenFolder,
        },
        HitRegion {
            x: 172 * s,
            y: 182 * s,
            w: 78 * s,
            h: 16 * s,
            button: SkinButton::OpenUrl,
        },
    ]);
    regions
}

/// EQ window hit regions (275x116 at 1x).
pub fn eq_window_hits(scale: u32) -> Vec<HitRegion> {
    let s = scale.max(1) as i32;
    let mut regions = title_bar_hits(275, scale, false);
    regions.push(HitRegion {
        x: el::PREAMP_X * s,
        y: el::GRAPH_TOP * s,
        w: el::PREAMP_W * s,
        h: (el::GRAPH_BOTTOM - el::GRAPH_TOP) * s,
        button: SkinButton::EqPreamp,
    });
    for i in 0..10usize {
        regions.push(HitRegion {
            x: (el::BAND_X0 + i as i32 * el::BAND_SPACING) * s,
            y: el::GRAPH_TOP * s,
            w: el::BAND_W * s,
            h: (el::GRAPH_BOTTOM - el::GRAPH_TOP) * s,
            button: SkinButton::EqBand(i),
        });
    }
    regions
}

pub fn hit_test_main(skin: &ClassicSkin, x: i32, y: i32, scale: u32) -> SkinButton {
    if !skin.regions.contains("Normal", x, y) {
        return SkinButton::None;
    }
    for region in main_window_hits(scale) {
        if region.contains(x, y) {
            return region.button;
        }
    }
    SkinButton::None
}

pub fn hit_test_playlist(_skin: &ClassicSkin, x: i32, y: i32, scale: u32, scroll: usize) -> SkinButton {
    for region in playlist_window_hits(scale, scroll) {
        if region.contains(x, y) {
            return region.button;
        }
    }
    SkinButton::None
}

pub fn hit_test_eq(_skin: &ClassicSkin, x: i32, y: i32, scale: u32) -> SkinButton {
    for region in eq_window_hits(scale) {
        if region.contains(x, y) {
            return region.button;
        }
    }
    SkinButton::None
}

/// Map x within a horizontal slider to 0.0–1.0.
pub fn slider_ratio_from_x(x: i32, bar_x: i32, bar_w: i32, scale: u32) -> f64 {
    let s = scale.max(1) as i32;
    ((x - bar_x * s) as f64 / (bar_w * s) as f64).clamp(0.0, 1.0)
}

/// Map y within the EQ graph to dB (-12..+12).
pub fn eq_db_from_y(y: i32, scale: u32) -> f32 {
    let s = scale.max(1) as i32;
    let top = el::GRAPH_TOP * s;
    let bottom = el::GRAPH_BOTTOM * s;
    let h = (bottom - top).max(1) as f64;
    let ratio = 1.0 - ((y - top) as f64 / h);
    (ratio * 24.0 - 12.0) as f32
}

/// Map x within the classic seek bar to a 0.0–1.0 ratio.
pub fn seek_ratio_from_x(x: i32, scale: u32) -> f64 {
    slider_ratio_from_x(x, ml::SEEK_X, ml::SEEK_W, scale)
}

pub fn hit_test_window(
    skin: &ClassicSkin,
    kind: WindowKind,
    x: i32,
    y: i32,
    scale: u32,
    playlist_scroll: usize,
) -> SkinButton {
    match kind {
        WindowKind::Main => hit_test_main(skin, x, y, scale),
        WindowKind::Playlist => hit_test_playlist(skin, x, y, scale, playlist_scroll),
        WindowKind::Eq => hit_test_eq(skin, x, y, scale),
        WindowKind::Settings => SkinButton::None,
        WindowKind::Tools => SkinButton::None,
        WindowKind::Speed => SkinButton::None,
        WindowKind::Analysis => SkinButton::None,
        WindowKind::Lyrics => SkinButton::None,
        WindowKind::Dj => SkinButton::None,
        WindowKind::Reverse => SkinButton::None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowKind {
    Main,
    Playlist,
    Eq,
    Settings,
    Tools,
    Speed,
    Analysis,
    Reverse,
    Lyrics,
    /// Ventana DJ: puntos de mezcla de esta pista y la siguiente.
    Dj,
}
