use serde::{Deserialize, Serialize};

use crate::eq::Equalizer;
use crate::media_location::MediaLocation;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RepeatMode {
    Off,
    All,
    One,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeDisplayMode {
    Elapsed,
    Remaining,
    Total,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlaybackState {
    Stopped,
    Playing,
    Paused,
}

#[derive(Debug, Clone)]
pub enum PlayerCommand {
    Play,
    Pause,
    Stop,
    /// Tear down the audio thread (used on app exit). Not a user transport control.
    Shutdown,
    StopAfterCurrent,
    Previous,
    Next,
    SeekMs(i64),
    SeekRelativeMs(i64),
    SetVolume(u8),
    SetBalance(u8),
    LoadTrack(MediaLocation),
    /// Cambio manual a otra pista de la playlist (doble clic): con Mix
    /// activo hace la mezcla solapada igual que Siguiente/Anterior.
    PlayTrack(MediaLocation),
    /// Abre la pista en pausa en la posición dada (retomar la sesión al
    /// arrancar, sin empezar a sonar).
    CueTrack(MediaLocation, u64),
    LoadPlaylist(Vec<MediaLocation>),
    SetShuffle(bool),
    SetRepeat(RepeatMode),
    SetEqualizer(Equalizer),
    SetCrossfadeMs(u32),
    SetEqEnabled(bool),
    /// Tape-style playback rate: 1.0 = normal, 0.5 = half speed, 2.0 = double.
    SetPlaybackRate(f64),
    /// Reverse playback: the current track is decoded and played backwards.
    SetReverse(bool),
    /// Normalization gain in dB, applied on top of user volume (0.0 = off).
    SetNormalizationGainDb(f32),
    /// Pitch lock: tempo changes but the pitch stays constant.
    SetPitchLock(bool),
    /// Transposición en semitonos (−12…+12), sin cambiar la velocidad.
    SetTranspose(f32),
    /// Calidad del time-stretch: 0 rápida, 1 normal, 2 alta.
    SetStretchQuality(u8),
    /// Modo DJ: próxima mezcla con los beats alineados (`None` = mezcla
    /// normal).
    SetDjPlan(Option<crate::dj::DjPlan>),
}

#[derive(Debug, Clone)]
pub enum PlaybackEvent {
    StateChanged(PlaybackState),
    TrackChanged {
        index: usize,
        location: MediaLocation,
        title: String,
        duration_ms: u64,
    },
    PositionMs(u64),
    Spectrum(Vec<f32>),
    Error(String),
    /// Empezó una mezcla DJ: la entrante suena a `rate` (antes del
    /// `TrackChanged` de la entrante).
    DjMixStarted { rate: f64 },
}
