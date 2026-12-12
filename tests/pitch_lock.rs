//! Tests del bloqueo de pitch (time-stretch) y del rescan de la biblioteca.
//!
//! El pitch lock cambia el tempo manteniendo el tono: el `TimeStretcher`
//! re-muestrea el audio a una frecuencia virtual y el resampler de salida
//! lo lleva de vuelta a la del dispositivo.

use rustamp_audio::convert::OutputConverter;

#[test]
fn pitch_lock_can_be_toggled() {
    let mut converter = OutputConverter::new();
    converter.configure(44_100, 2, 48_000, 2);

    assert!(!converter.pitch_lock());
    assert!(converter.set_pitch_lock(true));
    assert!(converter.pitch_lock());
    assert!(!converter.set_pitch_lock(false));
    assert!(!converter.pitch_lock());
}

#[test]
fn pitch_lock_keeps_output_valid() {
    let mut converter = OutputConverter::new();
    converter.configure(44_100, 2, 48_000, 2);
    converter.set_rate(1.5);
    converter.set_pitch_lock(true);

    // 1 segundo de audio.
    let src: Vec<f32> = (0..44_100)
        .map(|i| ((i as f32) * 0.01).sin())
        .collect();
    converter.push_src(&src);
    let out = converter.take(20_000);

    assert!(!out.is_empty(), "debe haber audio con pitch bloqueado");
    assert!(
        out.iter().all(|sample| sample.is_finite()),
        "el audio con pitch bloqueado debe ser finito"
    );
    assert!(
        out.iter().any(|sample| sample.abs() > 0.01),
        "el audio con pitch bloqueado no debe ser silencio"
    );
}

#[test]
fn pitch_lock_changes_amount_of_source_consumed() {
    // Con pitch libre, a 2x se consume el doble de frames de origen.
    let mut free = OutputConverter::new();
    free.configure(44_100, 2, 48_000, 2);
    free.set_rate(2.0);
    let free_wanted = free.src_frames_wanted(48_000);

    // Con pitch bloqueado, el stretcher es el que aplica el ratio, así que
    // el kernel de salida vuelve a trabajar 1:1 con la fuente.
    let mut locked = OutputConverter::new();
    locked.configure(44_100, 2, 48_000, 2);
    locked.set_rate(2.0);
    locked.set_pitch_lock(true);
    let locked_wanted = locked.src_frames_wanted(48_000);

    assert!(
        locked_wanted != free_wanted,
        "el pitch lock debe cambiar la cantidad de origen consumida: {locked_wanted} vs {free_wanted}"
    );
}

#[test]
fn rate_change_after_pitch_lock_keeps_stretcher() {
    let mut converter = OutputConverter::new();
    converter.configure(44_100, 2, 48_000, 2);
    converter.set_pitch_lock(true);
    converter.set_rate(0.75);

    assert!((converter.rate() - 0.75).abs() < 1e-9);
    assert!(converter.pitch_lock());

    let src: Vec<f32> = (0..22_050)
        .map(|i| ((i as f32) * 0.02).sin())
        .collect();
    converter.push_src(&src);
    let out = converter.take(5_000);
    assert!(out.iter().all(|sample| sample.is_finite()));
}

/// Cruces por cero ascendentes por segundo (≈ frecuencia de un seno).
fn zero_crossing_hz(samples: &[f32], channels: usize, rate: f64) -> f64 {
    let mono: Vec<f32> = samples.chunks(channels).map(|f| f[0]).collect();
    let crossings = mono.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
    crossings as f64 / (mono.len() as f64 / rate)
}

/// Con pitch constante, 2× dura la mitad pero el tono (440 Hz) no cambia;
/// sin pitch constante el tono sube a ~880 Hz.
#[test]
fn pitch_lock_keeps_the_tone_while_changing_tempo() {
    let sr = 48_000usize;
    let seconds = 4;
    let src: Vec<f32> = (0..sr * seconds)
        .flat_map(|i| {
            let v = (i as f32 * 440.0 * std::f32::consts::TAU / sr as f32).sin() * 0.5;
            [v, v]
        })
        .collect();
    for &(pitch_lock, expected_hz) in &[(true, 440.0), (false, 880.0)] {
        let mut converter = OutputConverter::new();
        converter.configure(sr as u32, 2, sr as u32, 2);
        converter.set_pitch_lock(pitch_lock);
        converter.set_rate(2.0);
        let mut out = Vec::new();
        let mut offset = 0;
        while offset < src.len() {
            let want = converter.src_frames_wanted(1_024) * 2;
            let end = (offset + want).min(src.len());
            converter.push_src(&src[offset..end]);
            offset = end;
            out.extend(converter.take(converter.available()));
        }
        converter.flush();
        out.extend(converter.take(converter.available()));
        // Ignorar el arranque y el final (ventanas incompletas).
        let frames = out.len() / 2;
        let body = &out[(frames / 10) * 2..(frames * 9 / 10) * 2];
        let hz = zero_crossing_hz(body, 2, sr as f64);
        assert!(
            (hz - expected_hz).abs() < expected_hz * 0.05,
            "pitch_lock={pitch_lock}: {hz:.1} Hz, se esperaba ~{expected_hz}"
        );
        // A 2× la salida dura ~la mitad (2 s de 4 s).
        let secs = frames as f64 / sr as f64;
        assert!((1.7..=2.3).contains(&secs), "pitch_lock={pitch_lock}: duración {secs:.2}s");
    }
}

/// Comprobación con música real (manual): `PITCH_IN=pista.wav cargo test
/// -p rustamp-tests --test pitch_lock real_music -- --ignored --nocapture`.
/// Pasa la pista por el conversor como el motor (trozos de 1024) y compara
/// la tonalidad detectada y la duración; deja los WAV junto a la entrada
/// para escucharlos.
#[test]
#[ignore]
fn real_music_key_and_length() {
    use rustamp_audio::convert::StretchQuality;
    let Ok(input) = std::env::var("PITCH_IN") else { return };
    let mut reader = hound::WavReader::open(&input).expect("wav");
    let spec = reader.spec();
    let ch = spec.channels as usize;
    let src: Vec<f32> = reader
        .samples::<i16>()
        .map(|s| s.unwrap() as f32 / 32768.0)
        .collect();
    let mono = |v: &[f32]| -> Vec<f32> { v.chunks(ch).map(|f| f.iter().sum::<f32>() / ch as f32).collect() };
    let key0 = rustamp_tools::analysis::detect_key(&mono(&src), spec.sample_rate as f64);
    println!("original: {:?} · {:.1} s", key0, src.len() as f64 / ch as f64 / spec.sample_rate as f64);
    for (rate, lock, st, q, tag) in [
        (0.8, true, 0.0, StretchQuality::Normal, "080-lock"),
        (1.25, true, 0.0, StretchQuality::Normal, "125-lock"),
        (1.25, true, 0.0, StretchQuality::High, "125-lock-high"),
        (1.25, false, 0.0, StretchQuality::Normal, "125-free"),
        (1.0, true, 2.0, StretchQuality::Normal, "100-plus2"),
    ] {
        let mut c = OutputConverter::new();
        c.set_quality(q);
        c.set_rate(rate);
        c.set_pitch_lock(lock);
        c.set_transpose(st);
        c.configure(spec.sample_rate, ch, spec.sample_rate, ch);
        let mut out = Vec::new();
        for chunk in src.chunks(1024 * ch) {
            c.push_src(chunk);
            out.extend(c.take(c.available()));
        }
        c.flush();
        out.extend(c.take(c.available()));
        let key = rustamp_tools::analysis::detect_key(&mono(&out), spec.sample_rate as f64);
        println!(
            "{tag}: {:?} · largo {:.3}× (esperado {:.3}×)",
            key,
            out.len() as f64 / src.len() as f64,
            1.0 / rate
        );
        let path = format!("{input}.{tag}.wav");
        let mut w = hound::WavWriter::create(&path, spec).unwrap();
        for s in out {
            w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16).unwrap();
        }
        w.finalize().unwrap();
    }
}
