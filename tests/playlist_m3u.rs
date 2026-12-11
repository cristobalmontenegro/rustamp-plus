use std::path::PathBuf;

use rustamp_core::playlist::Playlist;
use tempfile::NamedTempFile;

#[test]
fn playlist_m3u_roundtrip() {
    let mut original = Playlist::new();
    original.add_paths([
        PathBuf::from("/music/track1.mp3"),
        PathBuf::from("/music/track2.flac"),
    ]);
    original.entries_mut()[0].title = "First Track".into();
    original.entries_mut()[1].title = "Second Track".into();

    let tmp = NamedTempFile::new().unwrap();
    original.save_m3u(tmp.path()).unwrap();
    let loaded = Playlist::load_m3u(tmp.path()).unwrap();

    assert_eq!(loaded.len(), 2);
    assert_eq!(loaded.entries()[0].title, "First Track");
    assert_eq!(loaded.entries()[1].title, "Second Track");
}
