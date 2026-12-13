//! Core types and services for RustAMP.

pub mod config;
pub mod cue;
pub mod dev;
pub mod dj;
pub mod eq;
pub mod events;
pub mod media_location;
pub mod media_scan;
pub mod metadata;
pub mod player;
pub mod playlist;
pub mod session;
pub mod smart;
pub mod stats;
pub mod sync;

pub use config::AppConfig;
pub use dev::{
    is_dev_api_enabled, is_dev_mode, DevCommand, DevRequest, DevResponse, DEV_API_PORT,
};
pub use eq::{Equalizer, EqualizerPreset, UserEqPresets, EQ_BAND_COUNT, EQ_BAND_FREQUENCIES};
pub use events::{PlaybackEvent, PlaybackState, PlayerCommand, RepeatMode, TimeDisplayMode};
pub use media_location::MediaLocation;
pub use media_scan::{is_audio_file, scan_audio_dir};
pub use metadata::read_title;
pub use player::PlayerStateMachine;
pub use session::{clamp_to_monitors, write_atomic, SessionState, WindowState};
pub use playlist::{
    NamedPlaylist, Playlist, PlaylistEntry, PlaylistLibrary, PlaylistSort, TrackId,
};
