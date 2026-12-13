use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::Arc;

use rustamp_audio::AudioEngineHandle;
use rustamp_core::events::PlayerCommand;
use rustamp_core::media_location::MediaLocation;
use rustamp_core::media_scan::scan_audio_dir;
use rustamp_core::player::PlayerStateMachine;
use rustamp_core::playlist::PlaylistEntry;

const AUDIO_FILTER: &[&str] = &["mp3", "flac", "ogg", "wav", "m4a", "aac", "opus", "wma", "ape", "wv", "aiff", "aif", "cue"];

pub fn pick_audio_files() -> Option<Vec<PathBuf>> {
    rfd::FileDialog::new()
        .add_filter("Audio", AUDIO_FILTER)
        .pick_files()
}

pub fn pick_audio_folder() -> Option<PathBuf> {
    rfd::FileDialog::new().pick_folder()
}

pub fn load_paths(
    state: &Arc<PlayerStateMachine>,
    audio: &AudioEngineHandle,
    paths: Vec<PathBuf>,
    autoplay: bool,
) -> usize {
    if paths.is_empty() {
        return 0;
    }
    let count = paths.len();
    let locations: Vec<MediaLocation> = paths.iter().cloned().map(MediaLocation::from).collect();
    audio.send(PlayerCommand::LoadPlaylist(locations));
    state.playlist.write().set_current(0);
    if autoplay {
        if let Some(first) = paths.first() {
            audio.send(PlayerCommand::LoadTrack(MediaLocation::from(first.clone())));
        }
    }
    count
}

pub fn load_folder(
    state: &Arc<PlayerStateMachine>,
    audio: &AudioEngineHandle,
    folder: &std::path::Path,
) -> usize {
    let paths = scan_audio_dir(folder);
    load_paths(state, audio, paths, true)
}

/// Scan a folder for audio on a background thread (never call from the UI loop).
pub fn spawn_scan_audio_dir(folder: PathBuf) -> Receiver<Vec<PathBuf>> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("rustamp-folder-scan".into())
        .spawn(move || {
            let paths = scan_audio_dir(&folder);
            let _ = tx.send(paths);
        })
        .expect("spawn folder scan");
    rx
}

/// Download a playlist entry on a background thread.
pub fn spawn_download_entry(
    entry: PlaylistEntry,
    folder: PathBuf,
) -> Receiver<Result<PathBuf, String>> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("rustamp-download".into())
        .spawn(move || {
            let result = download_entry_to_folder(&entry, &folder);
            let _ = tx.send(result);
        })
        .expect("spawn download");
    rx
}

/// Load Google Drive file or folder URL into the playlist and optionally play first track.
///
/// When `replace` is true, clears the active playlist first (Dev API default).
/// When false, appends to the current playlist (UI "Add URL").
pub fn load_drive_url(
    state: &Arc<PlayerStateMachine>,
    audio: &AudioEngineHandle,
    url: &str,
    autoplay: bool,
) -> Result<usize, String> {
    load_drive_url_ex(state, audio, url, autoplay, true)
}

pub fn load_drive_url_ex(
    state: &Arc<PlayerStateMachine>,
    audio: &AudioEngineHandle,
    url: &str,
    autoplay: bool,
    replace: bool,
) -> Result<usize, String> {
    // Network listing — prefer `spawn_resolve_drive_url` from the UI so this
    // does not block the event loop.
    let entries = rustamp_audio::resolve_drive_url(url).map_err(|e| e.to_string())?;
    if entries.is_empty() {
        return Err("no audio files found".into());
    }
    let pairs: Vec<(String, String)> = entries
        .into_iter()
        .map(|e| (e.location_url, e.title))
        .collect();
    Ok(apply_remote_entries(state, audio, pairs, autoplay, replace))
}

/// Apply already-resolved remote tracks (no network). Only metadata is added;
/// audio bytes download when a track is played.
pub fn apply_remote_entries(
    state: &Arc<PlayerStateMachine>,
    audio: &AudioEngineHandle,
    entries: Vec<(String, String)>,
    autoplay: bool,
    replace: bool,
) -> usize {
    if entries.is_empty() {
        return 0;
    }

    let start_len = if replace {
        state.playlist.write().clear();
        0
    } else {
        state.playlist.read().len()
    };

    for (location_url, title) in &entries {
        state
            .playlist
            .write()
            .add_entry(PlaylistEntry::from_remote(location_url.clone(), title.clone()));
    }

    if state.playlist.read().current_index().is_none() && !entries.is_empty() {
        state.playlist.write().set_current(start_len);
    }

    let count = entries.len();
    if autoplay {
        if let Some((url, _)) = entries.first() {
            state.playlist.write().set_current(start_len);
            audio.send(PlayerCommand::LoadTrack(MediaLocation::Remote(url.clone())));
        }
    }
    count
}

/// Resolve a Drive URL on a background thread (folder HTML list only — no audio download).
pub fn spawn_resolve_drive_url(
    url: String,
) -> Receiver<Result<Vec<(String, String)>, String>> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("rustamp-drive-list".into())
        .spawn(move || {
            let result = rustamp_audio::resolve_drive_url(&url)
                .map_err(|e| e.to_string())
                .and_then(|entries| {
                    if entries.is_empty() {
                        Err("no audio files found".into())
                    } else {
                        Ok(entries
                            .into_iter()
                            .map(|e| (e.location_url, e.title))
                            .collect())
                    }
                });
            let _ = tx.send(result);
        })
        .expect("spawn drive list thread");
    rx
}

pub fn play_playlist_index(
    state: &Arc<PlayerStateMachine>,
    audio: &AudioEngineHandle,
    index: usize,
) -> bool {
    let entry = state.playlist.read().entries().get(index).cloned();
    if let Some(entry) = entry {
        {
            let mut pl = state.playlist.write();
            pl.set_current(index);
            // Con aleatorio, desde la pista elegida suenan todas las demás.
            pl.shuffle_from(index);
        }
        audio.send(PlayerCommand::PlayTrack(entry.location));
        true
    } else {
        false
    }
}

pub fn format_time_ms(ms: u64) -> String {
    let total_secs = ms / 1000;
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    format!("{mins}:{secs:02}")
}

/// Sanitize a filename for writing downloads.
pub fn safe_filename(title: &str) -> String {
    let mut s: String = title
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    if s.trim().is_empty() {
        s = "track".into();
    }
    // Ensure audio extension for remote titles that already include one.
    if !s.contains('.') {
        s.push_str(".mp3");
    }
    s
}

/// Download a remote track into `folder`. Local tracks are copied.
/// Never deletes the source; returns the destination path.
pub fn download_entry_to_folder(
    entry: &PlaylistEntry,
    folder: &std::path::Path,
) -> Result<std::path::PathBuf, String> {
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let name = safe_filename(&entry.title);
    let dest = folder.join(&name);

    match &entry.location {
        MediaLocation::Local(src) => {
            std::fs::copy(src, &dest).map_err(|e| e.to_string())?;
            Ok(dest)
        }
        MediaLocation::Cue(_) => Err("a CUE track is part of a bigger file; copy the whole album folder".into()),
        MediaLocation::Remote(url) => {
            let file_id = rustamp_audio::google_drive::file_id_from_location_url(url)
                .ok_or_else(|| "not a Google Drive file URL".to_string())?;
            rustamp_audio::google_drive::download_drive_file_to_path(&file_id, &dest)
                .map_err(|e| e.to_string())?;
            Ok(dest)
        }
    }
}

pub fn remove_playlist_index(state: &Arc<PlayerStateMachine>, index: usize) -> bool {
    state.playlist.write().remove_at(index).is_some()
}

pub fn toggle_favorite(state: &Arc<PlayerStateMachine>, index: usize) -> Option<bool> {
    state.playlist.write().toggle_favorite(index)
}

pub fn add_entry_to_named_playlist(
    state: &Arc<PlayerStateMachine>,
    entry_index: usize,
    playlist_index: usize,
) -> Result<(), String> {
    let entry = state
        .playlist
        .read()
        .entries()
        .get(entry_index)
        .cloned()
        .ok_or_else(|| "track not found".to_string())?;
    if state.library.write().add_entry_to(playlist_index, entry) {
        Ok(())
    } else {
        Err("playlist not found".into())
    }
}

pub fn create_named_playlist(state: &Arc<PlayerStateMachine>) -> (usize, String) {
    state.library.write().create_auto_named()
}
