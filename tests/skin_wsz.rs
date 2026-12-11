use rustamp_skin::loader::ClassicSkin;
use tempfile::NamedTempFile;

#[test]
fn skin_wsz_load() {
    let tmp = NamedTempFile::new().unwrap();
    ClassicSkin::write_minimal_wsz(tmp.path()).unwrap();
    let skin = ClassicSkin::load_wsz(tmp.path()).unwrap();
    assert!(skin.main_bitmap().is_some());
    assert!(skin.playlist_bitmap().is_some());
    assert!(skin.eq_bitmap().is_some());
}

#[test]
fn builtin_skin_has_assets() {
    let skin = ClassicSkin::builtin();
    assert!(skin.main_bitmap().is_some());
}
