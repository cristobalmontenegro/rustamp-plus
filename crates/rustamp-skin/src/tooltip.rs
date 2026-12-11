//! Textos de ayuda (tooltips) para los botones del skin.
//!
//! Cada control del reproductor tiene una etiqueta corta que aparece al
//! dejar el cursor encima. Los textos se guardan aquí para que el tema
//! (que sabe pintar) y la UI (que detecta el hover) compartan la misma
//! fuente de verdad.

use crate::hit_test::SkinButton;

/// Texto del tooltip de un botón (vacío = sin tooltip).
pub fn tooltip_for(button: SkinButton) -> &'static str {
    match button {
        SkinButton::Play => "Play / Pause",
        SkinButton::Pause => "Pause",
        SkinButton::Stop => "Stop",
        SkinButton::Previous => "Previous track",
        SkinButton::Next => "Next track",
        SkinButton::Shuffle => "Shuffle: random order",
        SkinButton::Repeat => "Repeat: all / one / off",
        SkinButton::Volume => "Volume",
        SkinButton::Balance => "Balance",
        SkinButton::Seek => "Seek position",
        SkinButton::EqOn => "Equalizer on/off",
        SkinButton::EqPresets => "Presets: load, save or delete",
        SkinButton::Close => "Close window",
        SkinButton::Windowshade => "Window shade",
        SkinButton::TitleDrag => "",
        SkinButton::OpenFiles => "Add files",
        SkinButton::OpenFolder => "Add folder",
        SkinButton::OpenUrl => "Add URL",
        SkinButton::PlaylistRow(_) => "",
        SkinButton::PlaylistScrollUp => "Scroll up",
        SkinButton::PlaylistScrollDown => "Scroll down",
        SkinButton::PlaylistScrollBar => "Scrollbar",
        SkinButton::FavoritesFilter => "Favorites only",
        SkinButton::PlaylistPicker => "Choose playlist",
        SkinButton::PlaylistNew => "New playlist",
        SkinButton::PlaylistDelete => "Delete playlist",
        SkinButton::EqBand(_) => "Equalizer band",
        SkinButton::EqPreamp => "Equalizer preamp",
        SkinButton::TogglePlaylist => "Show / hide playlist",
        SkinButton::ToggleEq => "Show / hide equalizer",
        SkinButton::ToggleTools => "Music library tools",
        SkinButton::ToggleSpeed => "Playback speed",
        SkinButton::ToggleAnalysis => "Track analysis (BPM / LUFS)",
        SkinButton::ToggleReverse => "Reverse playback",
        SkinButton::SetSpeed(_) => "Playback speed",
        SkinButton::RunAnalysis => "Analyze current track",
        SkinButton::AnalyzeAllPlaylist => "Analyze all tracks in playlist",
        SkinButton::SetNormalizeTarget(_) => "Loudness target (LUFS)",
        SkinButton::NormalizeToggle => "Normalize on / off",
        SkinButton::SetBpmTarget(_) => "Target BPM",
        SkinButton::BpmSyncToggle => "BPM sync on / off",
        SkinButton::ReverseToggle => "Reverse playback on / off",
        SkinButton::SetCrossfade(_) => "Crossfade duration",
        SkinButton::CrossfadeSlider => "Crossfade: 0-30 s (0 = off)",
        SkinButton::LibraryAction(_) => "Library action",
        SkinButton::ChooseLibraryFolder => "Choose library folder",
        SkinButton::LibraryRescan => "Rescan library (add new / remove missing)",
        SkinButton::SpeedUp => "Speed +0.01× (Shift: +0.10×, hold to repeat, right-click: 1.00×)",
        SkinButton::SpeedDown => "Speed −0.01× (Shift: −0.10×, hold to repeat, right-click: 1.00×)",
        SkinButton::SpeedReset => "Click: reset speed to 1.00× (range 0.10×–4.00×)",
        SkinButton::TogglePitchLock => "Keep pitch constant (time-stretch)",
        SkinButton::ToggleReversePlayback => "Reverse playback",
        SkinButton::ToggleMixButton => "Mix / crossfade on / off",
        SkinButton::Settings => "Settings",
        SkinButton::SettingsTab(_) => "Settings section",
        SkinButton::SelectTheme(_) => "Select theme",
        SkinButton::UiScale => "Interface scale",
        SkinButton::ResizeSe => "Resize window",
        SkinButton::None => "",
    }
}
