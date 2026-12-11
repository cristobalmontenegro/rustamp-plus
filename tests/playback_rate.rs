//! Tests de la velocidad de reproducción, reversa y crossfade en el motor.
//!
//! Se prueban a nivel de `OutputConverter` (sin dispositivo de audio) para que
//! sean deterministas y no dependan de una tarjeta de sonido.

use rustamp_audio::convert::OutputConverter;

#[test]
fn playback_rate_changes_effective_source_rate() {
    let mut converter = OutputConverter::new();
    converter.configure(44_100, 2, 48_000, 2);

    assert!((converter.rate() - 1.0).abs() < 1e-9);

    let applied = converter.set_rate(2.0);
    assert!((applied - 2.0).abs() < 1e-9);
    assert!((converter.rate() - 2.0).abs() < 1e-9);

    // El ratio se limita a un rango audible y seguro.
    assert!((converter.set_rate(99.0) - 4.0).abs() < 1e-9);
    assert!((converter.set_rate(0.01) - 0.10).abs() < 1e-9);
}

#[test]
fn faster_rate_consumes_more_source_frames() {
    // A velocidad normal, 48 kHz de salida consumen 44.1 kHz de origen.
    let mut normal = OutputConverter::new();
    normal.configure(44_100, 2, 48_000, 2);
    let src_normal = normal.src_frames_wanted(48_000);

    // A 2× se necesitan el doble de frames de origen para el mismo tiempo.
    let mut fast = OutputConverter::new();
    fast.configure(44_100, 2, 48_000, 2);
    fast.set_rate(2.0);
    let src_fast = fast.src_frames_wanted(48_000);

    assert!(
        src_fast > src_normal,
        "a 2× deben consumirse más frames de origen: {src_fast} vs {src_normal}"
    );
    // Relación aproximada 2:1 (±25 % por el redondeo del chunk del resampler).
    let ratio = src_fast as f64 / src_normal as f64;
    assert!(
        (1.75..=2.25).contains(&ratio),
        "ratio inesperado: {ratio}"
    );
}

#[test]
fn slower_rate_consumes_fewer_source_frames() {
    let mut normal = OutputConverter::new();
    normal.configure(44_100, 2, 48_000, 2);
    let src_normal = normal.src_frames_wanted(48_000);

    let mut slow = OutputConverter::new();
    slow.configure(44_100, 2, 48_000, 2);
    slow.set_rate(0.5);
    let src_slow = slow.src_frames_wanted(48_000);

    assert!(src_slow < src_normal);
    let ratio = src_normal as f64 / src_slow as f64;
    assert!((1.75..=2.25).contains(&ratio), "ratio inesperado: {ratio}");
}

#[test]
fn rate_change_keeps_output_valid() {
    let mut converter = OutputConverter::new();
    converter.configure(44_100, 2, 48_000, 2);

    let src: Vec<f32> = (0..44_100).map(|i| (i as f32 * 0.01).sin()).collect();
    converter.push_src(&src);
    let before = converter.take(1_000);

    converter.set_rate(1.5);
    let src2: Vec<f32> = (0..44_100).map(|i| (i as f32 * 0.02).sin()).collect();
    converter.push_src(&src2);
    let after = converter.take(1_000);

    assert!(before.iter().all(|sample| sample.is_finite()));
    assert!(after.iter().all(|sample| sample.is_finite()));
    assert!(!after.is_empty(), "tras cambiar la velocidad debe seguir habiendo audio");
}

/// En los extremos del rango (0.10× y 4.00×), con y sin pitch constante, la
/// salida es válida y el buffer interno no crece sin control.
#[test]
fn extreme_rates_stay_stable() {
    for &pitch_lock in &[false, true] {
        for &rate in &[0.10_f64, 4.0] {
            let mut converter = OutputConverter::new();
            converter.configure(44_100, 2, 48_000, 2);
            converter.set_pitch_lock(pitch_lock);
            assert!((converter.set_rate(rate) - rate).abs() < 1e-9);
            let mut produced = 0usize;
            for block in 0..200 {
                let want = converter.src_frames_wanted(1_024);
                assert!(want > 0 && want < 1_000_000, "src_frames_wanted={want}");
                let src: Vec<f32> = (0..want * 2)
                    .map(|i| ((block * 7 + i) as f32 * 0.01).sin() * 0.5)
                    .collect();
                converter.push_src(&src);
                let out = converter.take(1_024 * 2);
                assert!(out.iter().all(|s| s.is_finite()));
                produced += out.len();
                assert!(
                    converter.available() < 48_000 * 2 * 4,
                    "buffer runaway at rate {rate} (pitch_lock={pitch_lock}): {}",
                    converter.available()
                );
            }
            assert!(produced > 0, "no output at rate {rate} (pitch_lock={pitch_lock})");
        }
    }
}
