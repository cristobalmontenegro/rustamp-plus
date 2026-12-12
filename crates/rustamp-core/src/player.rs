use parking_lot::RwLock;

use crate::config::AppConfig;
use crate::eq::Equalizer;
use crate::events::{PlaybackState, PlayerCommand, RepeatMode, TimeDisplayMode};
use crate::media_location::MediaLocation;
use crate::playlist::{Playlist, PlaylistLibrary};

/// UI-facing player state coordinating playlist and transport settings.
pub struct PlayerStateMachine {
    /// Active playlist shown in the Playlist window.
    pub playlist: RwLock<Playlist>,
    /// Named playlists for "Add to Playlist".
    pub library: RwLock<PlaylistLibrary>,
    /// When true, playlist UI shows only favorited tracks.
    pub favorites_filter: RwLock<bool>,
    pub config: RwLock<AppConfig>,
    pub equalizer: RwLock<Equalizer>,
    pub playback_state: RwLock<PlaybackState>,
    pub repeat: RwLock<RepeatMode>,
    pub time_display: RwLock<TimeDisplayMode>,
    pub position_ms: RwLock<u64>,
    pub duration_ms: RwLock<u64>,
    pub stop_after_current: RwLock<bool>,
    pub current_location: RwLock<Option<MediaLocation>>,
}

impl Default for PlayerStateMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl PlayerStateMachine {
    pub fn new() -> Self {
        let library = PlaylistLibrary::load();
        let active = library.active_index();
        let playlist = library
            .list()
            .get(active)
            .map(|n| n.playlist.clone())
            .unwrap_or_default();
        Self {
            playlist: RwLock::new(playlist),
            library: RwLock::new(library),
            favorites_filter: RwLock::new(false),
            config: RwLock::new(AppConfig::load()),
            equalizer: RwLock::new(Equalizer::default()),
            playback_state: RwLock::new(PlaybackState::Stopped),
            repeat: RwLock::new(RepeatMode::Off),
            time_display: RwLock::new(TimeDisplayMode::Elapsed),
            position_ms: RwLock::new(0),
            duration_ms: RwLock::new(0),
            stop_after_current: RwLock::new(false),
            current_location: RwLock::new(None),
        }
    }

    pub fn toggle_favorites_filter(&self) -> bool {
        let mut f = self.favorites_filter.write();
        *f = !*f;
        *f
    }

    /// Write the working playlist into the library active slot and save to disk.
    pub fn persist_library(&self) {
        let working = self.playlist.read().clone();
        let mut lib = self.library.write();
        lib.store_active(&working);
        let _ = lib.save();
    }

    pub fn switch_playlist(&self, index: usize) -> Result<(), String> {
        let working = self.playlist.read().clone();
        let mut lib = self.library.write();
        let next = lib
            .switch_to(index, &working)
            .ok_or_else(|| "Invalid playlist".to_string())?;
        let _ = lib.save();
        drop(lib);
        *self.playlist.write() = next;
        Ok(())
    }

    pub fn create_playlist(&self) -> String {
        let working = self.playlist.read().clone();
        let mut lib = self.library.write();
        let (next, name) = lib.create_and_switch(&working);
        let _ = lib.save();
        drop(lib);
        *self.playlist.write() = next;
        name
    }

    /// Todas las pistas de todas las playlists (sin repetir), para las
    /// playlists inteligentes.
    pub fn all_library_entries(&self) -> Vec<crate::playlist::PlaylistEntry> {
        let working = self.playlist.read().clone();
        let lib = self.library.read();
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        let lists = lib.list().iter().map(|n| &n.playlist).chain(std::iter::once(&working));
        for pl in lists {
            for e in pl.entries() {
                if seen.insert(format!("{:?}", e.location)) {
                    out.push(e.clone());
                }
            }
        }
        out
    }

    /// Playlist nueva con estas pistas (no toca ninguna otra) y pasa a ella.
    pub fn create_playlist_with(&self, base_name: &str, entries: Vec<crate::playlist::PlaylistEntry>) -> String {
        let working = self.playlist.read().clone();
        let mut lib = self.library.write();
        let names = lib.names();
        let mut name = base_name.to_string();
        let mut n = 2;
        while names.iter().any(|x| x.eq_ignore_ascii_case(&name)) {
            name = format!("{base_name} {n}");
            n += 1;
        }
        let idx = lib.create(name.clone());
        let mut pl = crate::playlist::Playlist::new();
        for mut e in entries {
            e.selected = false;
            pl.add_entry(e);
        }
        let _ = lib.switch_to(idx, &working);
        lib.store_active(&pl);
        let _ = lib.save();
        drop(lib);
        *self.playlist.write() = pl;
        name
    }

    /// Rehace el contenido de una playlist (inteligente) por nombre. Si es la
    /// que está a la vista, se conserva la pista actual si sigue en la lista.
    /// Devuelve false si no existe.
    pub fn replace_playlist_entries(&self, name: &str, entries: Vec<crate::playlist::PlaylistEntry>) -> bool {
        let mut lib = self.library.write();
        let Some(idx) = lib.names().iter().position(|n| n == name) else {
            return false;
        };
        let mut pl = crate::playlist::Playlist::new();
        for mut e in entries {
            e.selected = false;
            pl.add_entry(e);
        }
        if idx == lib.active_index() {
            let mut working = self.playlist.write();
            let current = working.current_index().and_then(|i| working.entries().get(i)).map(|e| e.location.clone());
            if let Some(loc) = current {
                if let Some(i) = pl.entries().iter().position(|e| e.location == loc) {
                    pl.set_current(i);
                }
            }
            pl.set_shuffle(working.shuffle());
            *working = pl.clone();
            drop(working);
            lib.store_active(&pl);
        } else {
            lib.set_playlist(idx, pl);
        }
        let _ = lib.save();
        true
    }

    /// New named playlist seeded with the current queue.
    pub fn create_playlist_from_current(&self) -> String {
        let working = self.playlist.read().clone();
        let mut lib = self.library.write();
        let (next, name) = lib.create_from_current_and_switch(&working);
        let _ = lib.save();
        drop(lib);
        *self.playlist.write() = next;
        name
    }

    pub fn rename_playlist(&self, index: usize, name: &str) -> Result<String, String> {
        let mut lib = self.library.write();
        let name = lib.rename(index, name)?;
        let _ = lib.save();
        Ok(name)
    }

    pub fn delete_playlist(&self, index: usize) -> Result<(), String> {
        let working = self.playlist.read().clone();
        let mut lib = self.library.write();
        let next = lib.delete(index, &working)?;
        let _ = lib.save();
        drop(lib);
        *self.playlist.write() = next;
        Ok(())
    }

    pub fn apply_command(&self, cmd: &PlayerCommand) -> Option<PlayerCommand> {
        match cmd {
            PlayerCommand::SetShuffle(shuffle) => {
                self.playlist.write().set_shuffle(*shuffle);
                None
            }
            PlayerCommand::SetRepeat(mode) => {
                *self.repeat.write() = *mode;
                None
            }
            PlayerCommand::SetVolume(v) => {
                self.config.write().volume = *v;
                None
            }
            PlayerCommand::SetBalance(b) => {
                self.config.write().balance = *b;
                None
            }
            PlayerCommand::SetEqualizer(eq) => {
                *self.equalizer.write() = eq.clone();
                None
            }
            PlayerCommand::SetCrossfadeMs(ms) => {
                self.equalizer.write().crossfade_ms = *ms;
                self.config.write().crossfade_ms = *ms;
                None
            }
            PlayerCommand::SetEqEnabled(enabled) => {
                self.equalizer.write().enabled = *enabled;
                self.config.write().eq_enabled = *enabled;
                None
            }
            PlayerCommand::SetNormalizationGainDb(db) => {
                self.config.write().normalization_gain_db = *db;
                None
            }
            PlayerCommand::LoadPlaylist(locations) => {
                self.playlist.write().add_media(locations.clone());
                if self.playlist.read().current_index().is_none() && !locations.is_empty() {
                    self.playlist.write().set_current(0);
                }
                None
            }
            PlayerCommand::StopAfterCurrent => {
                *self.stop_after_current.write() = true;
                None
            }
            _ => Some(cmd.clone()),
        }
    }

    pub fn cycle_time_display(&self) {
        let mut mode = self.time_display.write();
        *mode = match *mode {
            TimeDisplayMode::Elapsed => TimeDisplayMode::Remaining,
            TimeDisplayMode::Remaining => TimeDisplayMode::Total,
            TimeDisplayMode::Total => TimeDisplayMode::Elapsed,
        };
    }

    pub fn toggle_shuffle(&self) -> bool {
        let mut pl = self.playlist.write();
        let next = !pl.shuffle();
        pl.set_shuffle(next);
        next
    }

    pub fn cycle_repeat(&self) -> RepeatMode {
        let mut repeat = self.repeat.write();
        *repeat = match *repeat {
            RepeatMode::Off => RepeatMode::All,
            RepeatMode::All => RepeatMode::One,
            RepeatMode::One => RepeatMode::Off,
        };
        *repeat
    }
}
