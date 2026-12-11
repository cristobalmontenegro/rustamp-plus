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

/// Simula el callback de audio del motor: pide `frames` de salida y va
/// leyendo origen (un seno de 440 Hz) hasta tenerlos, como `read_output_frames`.
fn simulate_callback(
    converter: &mut OutputConverter,
    src_pos: &mut usize,
    frames: usize,
) -> Vec<f32> {
    let needed = frames * 2;
    for _ in 0..64 {
        if converter.available() >= needed {
            break;
        }
        let have = converter.available() / 2;
        let want = converter.src_frames_wanted(frames - have);
        let src: Vec<f32> = (*src_pos..*src_pos + want)
            .flat_map(|i| {
                let v = (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5;
                [v, v]
            })
            .collect();
        *src_pos += want;
        converter.push_src(&src);
    }
    converter.take(needed)
}

/// Cambiar la velocidad muchas veces seguidas (como al mantener +/− pulsado)
/// no debe dejar el buffer sin audio ni producir saltos bruscos: antes cada
/// cambio reconstruía el resampler y vaciaba los buffers.
#[test]
fn rapid_rate_changes_do_not_cut_or_click() {
    for &pitch_lock in &[false, true] {
        let mut converter = OutputConverter::new();
        converter.configure(48_000, 2, 48_000, 2);
        converter.set_pitch_lock(pitch_lock);
        let mut src_pos = 0usize;
        // Arranque.
        for _ in 0..20 {
            simulate_callback(&mut converter, &mut src_pos, 512);
        }
        let mut prev = None::<f32>;
        let mut rate = 1.0;
        let mut max_jump = 0.0f32;
        for step in 0..600 {
            // Sube 0.01× por callback hasta 2.5× y luego baja hasta 0.3×.
            rate = if step < 150 { rate + 0.01 } else { (rate - 0.01_f64).max(0.3) };
            converter.set_rate(rate);
            let out = simulate_callback(&mut converter, &mut src_pos, 512);
            assert_eq!(out.len(), 1024, "underrun a {rate:.2}× (pitch_lock={pitch_lock})");
            for frame in out.chunks(2) {
                if let Some(p) = prev {
                    max_jump = max_jump.max((frame[0] - p).abs());
                }
                prev = Some(frame[0]);
            }
        }
        // Un seno de amplitud 0.5 a 440 Hz cambia como mucho ~0.03 por
        // muestra a 1×; a 2.5× ~0.08. Un corte o reinicio salta mucho más.
        // Con pitch constante el solapado de ventanas suaviza las uniones.
        let limit = if pitch_lock { 0.35 } else { 0.15 };
        assert!(max_jump < limit, "salto de {max_jump} (pitch_lock={pitch_lock})");
    }
}
