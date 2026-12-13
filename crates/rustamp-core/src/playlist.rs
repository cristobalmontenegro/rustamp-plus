use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::media_location::MediaLocation;
use crate::metadata::{format_display_title, read_title};

pub type TrackId = usize;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PlaylistEntry {
    pub location: MediaLocation,
    pub title: String,
    pub duration_ms: Option<u64>,
    pub selected: bool,
    /// Per-track favorite flag (works in any playlist; UI can filter by it).
    #[serde(default)]
    pub favorite: bool,
}

impl PlaylistEntry {
    pub fn from_path(path: PathBuf) -> Self {
        let title = read_title(&path).unwrap_or_else(|_| {
            path.file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Unknown")
                .to_string()
        });
        Self {
            location: MediaLocation::Local(path),
            title,
            duration_ms: None,
            selected: false,
            favorite: false,
        }
    }

    /// Una ruta normal, o todas las pistas si es una hoja .cue.
    pub fn expand(path: PathBuf) -> Vec<Self> {
        if crate::cue::is_cue(&path) {
            return crate::cue::parse(&path)
                .map(|tracks| tracks.into_iter().map(Self::from_cue).collect())
                .unwrap_or_default();
        }
        vec![Self::from_path(path)]
    }

    pub fn from_cue(track: crate::cue::CueTrack) -> Self {
        Self {
            title: track.display(),
            duration_ms: track.duration_ms(),
            location: MediaLocation::Cue(Box::new(track)),
            selected: false,
            favorite: false,
        }
    }

    pub fn from_remote(url: String, title: String) -> Self {
        Self {
            location: MediaLocation::Remote(url),
            title,
            duration_ms: None,
            selected: false,
            favorite: false,
        }
    }

    pub fn display_title(&self) -> String {
        match &self.location {
            MediaLocation::Local(p) => format_display_title(p, &self.title),
            MediaLocation::Remote(_) | MediaLocation::Cue(_) => self.title.clone(),
        }
    }

    pub fn is_remote(&self) -> bool {
        matches!(self.location, MediaLocation::Remote(_))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaylistSort {
    Title,
    Filename,
    Path,
}

#[derive(Debug, Error)]
pub enum PlaylistError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid playlist format")]
    InvalidFormat,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Playlist {
    entries: Vec<PlaylistEntry>,
    current: Option<TrackId>,
    #[serde(default)]
    shuffle: bool,
    #[serde(skip)]
    shuffled_order: Vec<TrackId>,
}

impl Playlist {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn entries(&self) -> &[PlaylistEntry] {
        &self.entries
    }

    pub fn entries_mut(&mut self) -> &mut [PlaylistEntry] {
        &mut self.entries
    }

    pub fn current_index(&self) -> Option<TrackId> {
        self.current
    }

    pub fn current(&self) -> Option<&PlaylistEntry> {
        self.current.and_then(|i| self.entries.get(i))
    }

    pub fn set_shuffle(&mut self, shuffle: bool) {
        self.shuffle = shuffle;
        if shuffle {
            self.regenerate_shuffle_order();
        }
    }

    pub fn shuffle(&self) -> bool {
        self.shuffle
    }

    fn regenerate_shuffle_order(&mut self) {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};

        let mut order: Vec<_> = (0..self.entries.len()).collect();
        let mut hasher = DefaultHasher::new();
        self.entries.len().hash(&mut hasher);
        let seed = hasher.finish();
        let mut state = seed;
        for i in (1..order.len()).rev() {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            let j = (state as usize) % (i + 1);
            order.swap(i, j);
        }
        self.shuffled_order = order;
    }

    pub fn add_paths<I: IntoIterator<Item = PathBuf>>(&mut self, paths: I) {
        for path in paths {
            self.entries.extend(PlaylistEntry::expand(path));
        }
        if self.shuffle {
            self.regenerate_shuffle_order();
        }
    }

    pub fn add_media<I: IntoIterator<Item = MediaLocation>>(&mut self, media: I) {
        for loc in media {
            match loc {
                MediaLocation::Local(p) => self.entries.extend(PlaylistEntry::expand(p)),
                MediaLocation::Cue(t) => self.entries.push(PlaylistEntry::from_cue(*t)),
                MediaLocation::Remote(u) => {
                    let title = u
                        .rsplit('/')
                        .next()
                        .filter(|s| !s.is_empty() && *s != "view")
                        .unwrap_or("Remote Track")
                        .to_string();
                    self.entries
                        .push(PlaylistEntry::from_remote(u, title));
                }
            }
        }
        if self.shuffle {
            self.regenerate_shuffle_order();
        }
    }

    pub fn add_entry(&mut self, entry: PlaylistEntry) {
        self.entries.push(entry);
        if self.shuffle {
            self.regenerate_shuffle_order();
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.current = None;
        self.shuffled_order.clear();
    }

    /// Select a single track (clears any other selection).
    pub fn select_only(&mut self, index: usize) {
        for (i, e) in self.entries.iter_mut().enumerate() {
            e.selected = i == index;
        }
    }

    /// Toggle one track's selection flag (Ctrl+click multi-select).
    pub fn toggle_select(&mut self, index: usize) {
        if let Some(entry) = self.entries.get_mut(index) {
            entry.selected = !entry.selected;
        }
    }

    /// Select an inclusive range of tracks, clearing the rest (Shift+click).
    pub fn select_range(&mut self, anchor: usize, index: usize) {
        let (a, b) = if anchor <= index {
            (anchor, index)
        } else {
            (index, anchor)
        };
        for (i, e) in self.entries.iter_mut().enumerate() {
            e.selected = i >= a && i <= b;
        }
    }

    pub fn clear_selection(&mut self) {
        for e in &mut self.entries {
            e.selected = false;
        }
    }

    pub fn selected_indices(&self) -> Vec<usize> {
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.selected)
            .map(|(i, _)| i)
            .collect()
    }

    /// Remove all selected tracks from the playlist (never deletes files on disk).
    pub fn remove_selected(&mut self) {
        let mut i = 0;
        while i < self.entries.len() {
            if self.entries[i].selected {
                self.remove_at(i);
            } else {
                i += 1;
            }
        }
    }

    /// Move a track from `from` to index `to` (for drag-reorder).
    pub fn move_to(&mut self, from: usize, to: usize) {
        let len = self.entries.len();
        if from >= len || to >= len || from == to {
            return;
        }
        let entry = self.entries.remove(from);
        self.entries.insert(to, entry);
        self.current = match self.current {
            Some(c) if c == from => Some(to),
            Some(c) if from < c && to >= c => Some(c - 1),
            Some(c) if from > c && to <= c => Some(c + 1),
            other => other,
        };
        if self.shuffle {
            self.regenerate_shuffle_order();
        }
        self.select_only(to);
    }

    /// Reordena: la nueva posición `i` tendrá la entrada que estaba en
    /// `order[i]`. Conserva la pista actual y la selección. Devuelve el orden
    /// inverso (para deshacer) o `None` si `order` no es una permutación.
    pub fn reorder(&mut self, order: &[usize]) -> Option<Vec<usize>> {
        let len = self.entries.len();
        if order.len() != len {
            return None;
        }
        let mut seen = vec![false; len];
        for &i in order {
            if i >= len || seen[i] {
                return None;
            }
            seen[i] = true;
        }
        let old = std::mem::take(&mut self.entries);
        let mut slots: Vec<Option<PlaylistEntry>> = old.into_iter().map(Some).collect();
        self.entries = order.iter().map(|&i| slots[i].take().expect("permutación")).collect();
        let mut inverse = vec![0; len];
        for (new_pos, &old_pos) in order.iter().enumerate() {
            inverse[old_pos] = new_pos;
        }
        self.current = self.current.map(|c| inverse[c]);
        if self.shuffle {
            self.regenerate_shuffle_order();
        }
        Some(inverse)
    }

    /// Remove a track by index from the playlist only (never deletes files on disk).
    pub fn remove_at(&mut self, index: usize) -> Option<PlaylistEntry> {
        if index >= self.entries.len() {
            return None;
        }
        let removed = self.entries.remove(index);
        match self.current {
            Some(c) if c == index => {
                self.current = if self.entries.is_empty() {
                    None
                } else {
                    Some(index.min(self.entries.len() - 1))
                };
            }
            Some(c) if c > index => self.current = Some(c - 1),
            _ => {}
        }
        if self.shuffle {
            self.regenerate_shuffle_order();
        }
        Some(removed)
    }

    pub fn toggle_favorite(&mut self, index: usize) -> Option<bool> {
        let entry = self.entries.get_mut(index)?;
        entry.favorite = !entry.favorite;
        Some(entry.favorite)
    }

    /// Indices of entries matching the favorites filter (or all when filter is off).
    pub fn visible_indices(&self, favorites_only: bool) -> Vec<usize> {
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, e)| !favorites_only || e.favorite)
            .map(|(i, _)| i)
            .collect()
    }

    pub fn crop_to_selected(&mut self) {
        self.entries.retain(|e| e.selected);
        for e in &mut self.entries {
            e.selected = false;
        }
        self.current = if self.entries.is_empty() {
            None
        } else {
            Some(0)
        };
        if self.shuffle {
            self.regenerate_shuffle_order();
        }
    }

    pub fn select_all(&mut self) {
        for e in &mut self.entries {
            e.selected = true;
        }
    }

    pub fn invert_selection(&mut self) {
        for e in &mut self.entries {
            e.selected = !e.selected;
        }
    }

    pub fn sort_by(&mut self, sort: PlaylistSort) {
        self.entries.sort_by(|a, b| match sort {
            PlaylistSort::Title => a.title.to_lowercase().cmp(&b.title.to_lowercase()),
            PlaylistSort::Filename => match (&a.location, &b.location) {
                (MediaLocation::Local(a_path), MediaLocation::Local(b_path)) => {
                    a_path.file_name().unwrap_or_default().cmp(b_path.file_name().unwrap_or_default())
                }
                (MediaLocation::Cue(a), MediaLocation::Cue(b)) => {
                    (a.file.file_name(), a.number).cmp(&(b.file.file_name(), b.number))
                }
                (MediaLocation::Remote(a_url), MediaLocation::Remote(b_url)) => a_url.cmp(b_url),
                _ => std::cmp::Ordering::Equal,
            },
            PlaylistSort::Path => match (&a.location, &b.location) {
                (MediaLocation::Local(a_path), MediaLocation::Local(b_path)) => a_path.cmp(b_path),
                (MediaLocation::Cue(a), MediaLocation::Cue(b)) => (&a.file, a.number).cmp(&(&b.file, b.number)),
                (MediaLocation::Remote(a_url), MediaLocation::Remote(b_url)) => a_url.cmp(b_url),
                _ => std::cmp::Ordering::Equal,
            },
        });
        self.current = None;
    }

    pub fn set_current(&mut self, index: TrackId) -> bool {
        if index < self.entries.len() {
            self.current = Some(index);
            true
        } else {
            false
        }
    }

    fn logical_next_index(&self, from: TrackId) -> Option<TrackId> {
        if self.entries.is_empty() {
            return None;
        }
        if self.shuffle {
            let pos = self.shuffled_order.iter().position(|&i| i == from)?;
            self.shuffled_order.get(pos + 1).copied()
        } else if from + 1 < self.entries.len() {
            Some(from + 1)
        } else {
            None
        }
    }

    fn logical_prev_index(&self, from: TrackId) -> Option<TrackId> {
        if self.entries.is_empty() {
            return None;
        }
        if self.shuffle {
            let pos = self.shuffled_order.iter().position(|&i| i == from)?;
            pos.checked_sub(1).and_then(|p| self.shuffled_order.get(p).copied())
        } else if from > 0 {
            Some(from - 1)
        } else {
            None
        }
    }

    /// ¿Hay pista siguiente? (sin moverse). Con aleatorio y sin repetir, la
    /// lista se acaba al llegar al final del orden aleatorio.
    pub fn has_next(&self, repeat_all: bool) -> bool {
        let Some(current) = self.current else { return false };
        self.logical_next_index(current).is_some() || (repeat_all && !self.entries.is_empty())
    }

    /// El usuario eligió esta pista con aleatorio activo: el orden aleatorio
    /// empieza en ella y sigue con todas las demás (nuevo orden), así
    /// "sin repetir" suena la lista entera desde aquí.
    pub fn shuffle_from(&mut self, index: TrackId) {
        if !self.shuffle || index >= self.entries.len() {
            return;
        }
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        self.shuffled_order = shuffled_order_from(self.entries.len(), index, seed);
    }

    pub fn next_index(&mut self, repeat_all: bool) -> Option<TrackId> {
        let current = self.current?;
        if let Some(next) = self.logical_next_index(current) {
            self.current = Some(next);
            Some(next)
        } else if repeat_all && !self.entries.is_empty() {
            let first = if self.shuffle {
                self.shuffled_order.first().copied()?
            } else {
                0
            };
            self.current = Some(first);
            Some(first)
        } else {
            None
        }
    }

    pub fn prev_index(&mut self) -> Option<TrackId> {
        let current = self.current?;
        if let Some(prev) = self.logical_prev_index(current) {
            self.current = Some(prev);
            Some(prev)
        } else if !self.entries.is_empty() {
            let last = if self.shuffle {
                self.shuffled_order.last().copied()?
            } else {
                self.entries.len() - 1
            };
            self.current = Some(last);
            Some(last)
        } else {
            None
        }
    }

    pub fn save_m3u(&self, path: &Path) -> Result<(), PlaylistError> {
        let mut file = fs::File::create(path)?;
        writeln!(file, "#EXTM3U")?;
        for entry in &self.entries {
            writeln!(file, "#EXTINF:-1,{}", entry.display_title())?;
            match &entry.location {
                MediaLocation::Local(p) => writeln!(file, "{}", p.display())?,
                // M3U no tiene pistas virtuales: se guarda la hoja.
                MediaLocation::Cue(t) => writeln!(file, "{}", t.sheet.display())?,
                MediaLocation::Remote(u) => writeln!(file, "{u}")?,
            }
        }
        Ok(())
    }

    pub fn load_m3u(path: &Path) -> Result<Self, PlaylistError> {
        let file = fs::File::open(path)?;
        let reader = BufReader::new(file);
        let mut playlist = Self::new();
        let mut pending_title: Option<String> = None;

        for line in reader.lines() {
            let line = line?;
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with("#EXTM3U") {
                continue;
            }
            if let Some(title) = trimmed.strip_prefix("#EXTINF:") {
                pending_title = title
                    .split_once(',')
                    .map(|(_, t)| t.trim().to_string())
                    .or_else(|| Some(title.to_string()));
                continue;
            }
            if trimmed.starts_with('#') {
                continue;
            }

            let mut entry = if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
                PlaylistEntry::from_remote(
                    trimmed.to_string(),
                    pending_title
                        .clone()
                        .unwrap_or_else(|| trimmed.to_string()),
                )
            } else {
                PlaylistEntry::from_path(PathBuf::from(trimmed))
            };
            if let Some(title) = pending_title.take() {
                entry.title = title;
            }
            playlist.entries.push(entry);
        }
        Ok(playlist)
    }

    pub fn save_pls(&self, path: &Path) -> Result<(), PlaylistError> {
        let mut file = fs::File::create(path)?;
        writeln!(file, "[playlist]")?;
        writeln!(file, "NumberOfEntries={}", self.entries.len())?;
        for (i, entry) in self.entries.iter().enumerate() {
            let n = i + 1;
            match &entry.location {
                MediaLocation::Local(p) => writeln!(file, "File{}={}", n, p.display())?,
                MediaLocation::Cue(t) => writeln!(file, "File{}={}", n, t.sheet.display())?,
                MediaLocation::Remote(u) => writeln!(file, "File{}={u}", n)?,
            }
            writeln!(file, "Title{}={}", n, entry.display_title())?;
            if let Some(d) = entry.duration_ms {
                writeln!(file, "Length{}={}", n, d / 1000)?;
            }
        }
        writeln!(file, "Version=2")?;
        Ok(())
    }

    pub fn load_pls(path: &Path) -> Result<Self, PlaylistError> {
        let content = fs::read_to_string(path)?;
        let mut playlist = Self::new();
        let mut files: Vec<(usize, String)> = Vec::new();
        let mut titles: Vec<(usize, String)> = Vec::new();

        for line in content.lines() {
            let line = line.trim();
            if let Some(rest) = line.strip_prefix("File") {
                if let Some((num, path_str)) = rest.split_once('=') {
                    if let Ok(n) = num.parse::<usize>() {
                        files.push((n, path_str.trim().to_string()));
                    }
                }
            } else if let Some(rest) = line.strip_prefix("Title") {
                if let Some((num, title)) = rest.split_once('=') {
                    if let Ok(n) = num.parse::<usize>() {
                        titles.push((n, title.trim().to_string()));
                    }
                }
            }
        }

        files.sort_by_key(|(n, _)| *n);
        for (i, path_str) in files {
            let mut entry = if path_str.starts_with("https://") || path_str.starts_with("http://")
            {
                PlaylistEntry::from_remote(path_str.clone(), path_str)
            } else {
                PlaylistEntry::from_path(PathBuf::from(path_str))
            };
            if let Some((_, title)) = titles.iter().find(|(n, _)| *n == i) {
                entry.title = title.clone();
            }
            playlist.entries.push(entry);
        }

        if playlist.entries.is_empty() {
            return Err(PlaylistError::InvalidFormat);
        }
        Ok(playlist)
    }
}

/// A user-named playlist stored in the library (not necessarily the active one).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NamedPlaylist {
    pub name: String,
    pub playlist: Playlist,
}

/// Collection of named playlists the user can switch between and target with "Add to Playlist".
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistLibrary {
    playlists: Vec<NamedPlaylist>,
    /// Index of the playlist currently shown in the Playlist window.
    #[serde(default)]
    active: usize,
}

impl Default for PlaylistLibrary {
    fn default() -> Self {
        Self::new()
    }
}

impl PlaylistLibrary {
    pub fn new() -> Self {
        Self {
            playlists: vec![NamedPlaylist {
                name: "Library".into(),
                playlist: Playlist::new(),
            }],
            active: 0,
        }
    }

    pub fn list(&self) -> &[NamedPlaylist] {
        &self.playlists
    }

    pub fn names(&self) -> Vec<String> {
        self.playlists.iter().map(|p| p.name.clone()).collect()
    }

    pub fn active_index(&self) -> usize {
        self.active.min(self.playlists.len().saturating_sub(1))
    }

    pub fn active_name(&self) -> &str {
        self.playlists
            .get(self.active_index())
            .map(|p| p.name.as_str())
            .unwrap_or("Library")
    }

    pub fn create(&mut self, name: String) -> usize {
        self.playlists.push(NamedPlaylist {
            name,
            playlist: Playlist::new(),
        });
        self.playlists.len() - 1
    }

    pub fn create_auto_named(&mut self) -> (usize, String) {
        let n = self.playlists.len() + 1;
        let name = format!("Playlist {n}");
        let idx = self.create(name.clone());
        (idx, name)
    }

    /// Sustituye el contenido de una playlist que no está activa.
    pub fn set_playlist(&mut self, index: usize, playlist: Playlist) {
        if let Some(slot) = self.playlists.get_mut(index) {
            slot.playlist = playlist;
        }
    }

    /// Persist `working` into the active slot (call before switch / save).
    pub fn store_active(&mut self, working: &Playlist) {
        let i = self.active_index();
        if let Some(slot) = self.playlists.get_mut(i) {
            slot.playlist = working.clone();
        }
    }

    /// Switch active playlist; returns the playlist to show in the UI.
    pub fn switch_to(&mut self, index: usize, working: &Playlist) -> Option<Playlist> {
        if index >= self.playlists.len() {
            return None;
        }
        self.store_active(working);
        self.active = index;
        Some(self.playlists[index].playlist.clone())
    }

    /// Create empty playlist, switch to it; returns new working playlist.
    pub fn create_and_switch(&mut self, working: &Playlist) -> (Playlist, String) {
        self.store_active(working);
        let (idx, name) = self.create_auto_named();
        self.active = idx;
        (Playlist::new(), name)
    }

    /// Create a playlist that copies the current queue, then switch to it.
    pub fn create_from_current_and_switch(&mut self, working: &Playlist) -> (Playlist, String) {
        self.store_active(working);
        let n = self.playlists.len() + 1;
        let name = format!("Playlist {n}");
        let copy = working.clone();
        let idx = self.create(name.clone());
        if let Some(slot) = self.playlists.get_mut(idx) {
            slot.playlist = copy.clone();
        }
        self.active = idx;
        (copy, name)
    }

    /// Delete playlist at index (not allowed if only one remains).
    /// Returns new working playlist if active changed.
    pub fn delete(&mut self, index: usize, working: &Playlist) -> Result<Playlist, String> {
        if self.playlists.len() <= 1 {
            return Err("Cannot delete the last playlist".into());
        }
        if index >= self.playlists.len() {
            return Err("Invalid playlist".into());
        }
        self.store_active(working);
        self.playlists.remove(index);
        if self.active > index {
            self.active -= 1;
        } else if self.active >= self.playlists.len() {
            self.active = self.playlists.len() - 1;
        } else if self.active == index {
            // Stay on same index which now points at next item (or previous if last).
            self.active = self.active.min(self.playlists.len() - 1);
        }
        Ok(self.playlists[self.active].playlist.clone())
    }

    /// Cambia el nombre de una playlist. Quita espacios sobrantes, no admite
    /// nombres vacíos ni repetidos y limita a 40 caracteres.
    pub fn rename(&mut self, index: usize, name: &str) -> Result<String, String> {
        let clean: String = name.split_whitespace().collect::<Vec<_>>().join(" ");
        let clean: String = clean.chars().filter(|c| !c.is_control()).take(40).collect();
        if clean.is_empty() {
            return Err("The name cannot be empty".into());
        }
        if index >= self.playlists.len() {
            return Err("Invalid playlist".into());
        }
        if self
            .playlists
            .iter()
            .enumerate()
            .any(|(i, p)| i != index && p.name.eq_ignore_ascii_case(&clean))
        {
            return Err(format!("There is already a playlist called \"{clean}\""));
        }
        self.playlists[index].name = clean.clone();
        Ok(clean)
    }

    pub fn add_entry_to(&mut self, playlist_index: usize, entry: PlaylistEntry) -> bool {
        let Some(pl) = self.playlists.get_mut(playlist_index) else {
            return false;
        };
        if pl.playlist.entries.iter().any(|e| e.location == entry.location) {
            return true;
        }
        pl.playlist.add_entry(entry);
        true
    }

    pub fn len(&self) -> usize {
        self.playlists.len()
    }

    pub fn library_path() -> std::path::PathBuf {
        crate::config::AppConfig::config_dir().join("playlists.json")
    }

    pub fn load() -> Self {
        let path = Self::library_path();
        if let Ok(text) = std::fs::read_to_string(&path) {
            if let Ok(mut lib) = serde_json::from_str::<PlaylistLibrary>(&text) {
                if lib.playlists.is_empty() {
                    return Self::new();
                }
                lib.active = lib.active.min(lib.playlists.len() - 1);
                for pl in &mut lib.playlists {
                    let shuf = pl.playlist.shuffle();
                    if shuf {
                        pl.playlist.set_shuffle(true); // rebuild shuffle order
                    }
                }
                return lib;
            }
        }
        Self::new()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = Self::library_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        crate::session::write_atomic(&path, text.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::NamedTempFile;

    #[test]
    fn m3u_roundtrip() {
        let mut original = Playlist::new();
        original.add_paths([
            PathBuf::from("/music/track1.mp3"),
            PathBuf::from("/music/track2.flac"),
        ]);
        original.entries[0].title = "First Track".into();
        original.entries[1].title = "Second Track".into();

        let tmp = NamedTempFile::new().unwrap();
        original.save_m3u(tmp.path()).unwrap();
        let loaded = Playlist::load_m3u(tmp.path()).unwrap();

        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded.entries[0].title, "First Track");
        assert_eq!(loaded.entries[1].title, "Second Track");
    }

    #[test]
    fn remove_at_keeps_remaining() {
        let mut pl = Playlist::new();
        pl.add_paths([
            PathBuf::from("a.mp3"),
            PathBuf::from("b.mp3"),
            PathBuf::from("c.mp3"),
        ]);
        pl.set_current(1);
        let removed = pl.remove_at(1).unwrap();
        assert_eq!(removed.title, "b");
        assert_eq!(pl.len(), 2);
        assert_eq!(pl.current_index(), Some(1));
    }

    #[test]
    fn favorites_filter() {
        let mut pl = Playlist::new();
        pl.add_paths([PathBuf::from("a.mp3"), PathBuf::from("b.mp3")]);
        pl.toggle_favorite(1);
        assert_eq!(pl.visible_indices(true), vec![1]);
        assert_eq!(pl.visible_indices(false).len(), 2);
    }

    #[test]
    fn multi_select_toggle_range_and_remove() {
        let mut pl = Playlist::new();
        pl.add_paths([
            PathBuf::from("a.mp3"),
            PathBuf::from("b.mp3"),
            PathBuf::from("c.mp3"),
            PathBuf::from("d.mp3"),
        ]);
        pl.select_only(0);
        pl.toggle_select(2);
        assert_eq!(pl.selected_indices(), vec![0, 2]);
        pl.select_range(1, 3);
        assert_eq!(pl.selected_indices(), vec![1, 2, 3]);
        pl.remove_selected();
        assert_eq!(pl.len(), 1);
        assert_eq!(pl.entries()[0].title, "a");
    }
}

/// Orden aleatorio que empieza en `first` y sigue con el resto barajado.
fn shuffled_order_from(len: usize, first: TrackId, seed: u64) -> Vec<TrackId> {
    let mut rest: Vec<TrackId> = (0..len).filter(|&i| i != first).collect();
    let mut state = seed | 1;
    for i in (1..rest.len()).rev() {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let j = ((state >> 33) as usize) % (i + 1);
        rest.swap(i, j);
    }
    let mut order = Vec::with_capacity(len);
    order.push(first);
    order.extend(rest);
    order
}

#[cfg(test)]
mod shuffle_tests {
    use super::*;

    fn five() -> Playlist {
        let mut pl = Playlist::new();
        pl.add_paths(["/a.mp3", "/b.mp3", "/c.mp3", "/d.mp3", "/e.mp3"].iter().map(PathBuf::from));
        pl
    }

    /// El fallo de 0.5.2: con aleatorio, sin repetir y la pista actual al final
    /// del orden aleatorio, no hay siguiente (la mezcla no debe empezar).
    #[test]
    fn has_next_matches_next_index_in_shuffle() {
        let mut pl = five();
        pl.set_shuffle(true);
        for i in 0..5 {
            pl.set_current(i);
            let mut probe = pl.clone();
            assert_eq!(pl.has_next(false), probe.next_index(false).is_some(), "pista {i}");
            assert!(pl.has_next(true));
        }
        let last = *pl.shuffled_order.last().unwrap();
        pl.set_current(last);
        assert!(!pl.has_next(false));
    }

    #[test]
    fn shuffle_from_plays_every_track_once_from_the_chosen_one() {
        let mut pl = five();
        pl.set_shuffle(true);
        pl.set_current(3);
        pl.shuffle_from(3);
        let mut seen = vec![3];
        while let Some(i) = pl.next_index(false) {
            seen.push(i);
        }
        seen.sort();
        assert_eq!(seen, vec![0, 1, 2, 3, 4]);
    }
}

#[cfg(test)]
mod rename_tests {
    use super::*;

    #[test]
    fn rename_validates() {
        let mut lib = PlaylistLibrary::new();
        lib.create("Rock".into());
        assert_eq!(lib.rename(1, "  Mis   favoritas ").unwrap(), "Mis favoritas");
        assert!(lib.rename(1, "   ").is_err());
        assert!(lib.rename(1, "library").is_err());
        assert!(lib.rename(5, "x").is_err());
        assert_eq!(lib.rename(0, "Todo").unwrap(), "Todo");
        assert_eq!(lib.names(), vec!["Todo".to_string(), "Mis favoritas".to_string()]);
    }

    #[test]
    fn reorder_keeps_current_and_undoes() {
        let mut pl = Playlist::new();
        pl.add_paths(["/a.mp3", "/b.mp3", "/c.mp3"].iter().map(std::path::PathBuf::from));
        pl.set_current(2);
        let undo = pl.reorder(&[2, 0, 1]).unwrap();
        assert_eq!(pl.entries()[0].location.as_path().unwrap().to_str(), Some("/c.mp3"));
        assert_eq!(pl.current_index(), Some(0));
        assert!(pl.reorder(&[0, 0, 1]).is_none());
        pl.reorder(&undo).unwrap();
        assert_eq!(pl.entries()[2].location.as_path().unwrap().to_str(), Some("/c.mp3"));
        assert_eq!(pl.current_index(), Some(2));
    }
}
