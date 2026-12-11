use rustamp_core::eq::{Equalizer, EqualizerPreset, EQ_BAND_COUNT, EQ_BAND_FREQUENCIES};

#[test]
fn eq_preset_flat_applies() {
    let flat = EqualizerPreset::builtin_presets()
        .into_iter()
        .find(|p| p.name == "Flat")
        .unwrap();
    let mut eq = Equalizer::default();
    eq.set_band_db(0, 6.0);
    flat.apply_to(&mut eq);
    assert!(eq.bands_db.iter().all(|&g| g == 0.0));
}

#[test]
fn eq_band_frequencies_match_classic() {
    assert_eq!(EQ_BAND_FREQUENCIES.len(), EQ_BAND_COUNT);
    assert!((Equalizer::band_frequency(0).unwrap() - 70.0).abs() < f32::EPSILON);
    assert!((Equalizer::band_frequency(9).unwrap() - 16000.0).abs() < f32::EPSILON);
}
