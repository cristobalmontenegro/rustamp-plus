//! Tests de la reversa de pista y de la ganancia de normalización.
//!
//! La reversa se comprueba a nivel de lógica de frames (el motor invierte el
//! PCM antes de convertirlo) y la normalización a nivel del DSP.

use rustamp_audio::dsp::DspChain;

/// Invierte frames intercalados de `channels` canales.
fn reverse_frames(pcm: &[f32], channels: usize) -> Vec<f32> {
    let channels = channels.max(1);
    let frames = pcm.len() / channels;
    let mut out = Vec::with_capacity(pcm.len());
    for index in (0..frames).rev() {
        let start = index * channels;
        out.extend_from_slice(&pcm[start..start + channels]);
    }
    out
}

#[test]
fn reversing_frames_restores_the_original_order() {
    // 3 frames estéreo: (0,1) (2,3) (4,5)
    let pcm = vec![0.0, 1.0, 2.0, 3.0, 4.0, 5.0];
    let reversed = reverse_frames(&pcm, 2);
    assert_eq!(reversed, vec![4.0, 5.0, 2.0, 3.0, 0.0, 1.0]);

    // Doble reversa = original.
    assert_eq!(reverse_frames(&reversed, 2), pcm);
}

#[test]
fn reversing_preserves_frame_count_and_channels() {
    let pcm: Vec<f32> = (0..300).map(|i| i as f32).collect();
    let reversed = reverse_frames(&pcm, 2);
    assert_eq!(reversed.len(), pcm.len());
    assert_eq!(reversed.len() % 2, 0);
    // La energía total se conserva (solo cambia el orden temporal).
    let energy = |data: &[f32]| data.iter().map(|s| s * s).sum::<f32>();
    assert!((energy(&pcm) - energy(&reversed)).abs() < 1e-3);
}

#[test]
fn mono_frames_reverse_one_to_one() {
    let pcm = vec![1.0, 2.0, 3.0, 4.0];
    assert_eq!(reverse_frames(&pcm, 1), vec![4.0, 3.0, 2.0, 1.0]);
}

/// Medio segundo de seno de 440 Hz en estéreo a `amp`.
fn sine(amp: f32) -> Vec<f32> {
    (0..22_050)
        .flat_map(|i| {
            let v = amp * (i as f32 * 440.0 * std::f32::consts::TAU / 44_100.0).sin();
            [v, v]
        })
        .collect()
}

/// Pico del último cuarto (ya estable: rampas y retardo pasados).
fn tail_peak(x: &[f32]) -> f32 {
    x[x.len() * 3 / 4..].iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

#[test]
fn normalization_gain_scales_the_signal() {
    let mut dsp = DspChain::new(44_100);
    let mut plain = sine(0.2);
    dsp.process_interleaved(&mut plain, 2);
    let plain_level = tail_peak(&plain);

    // +6 dB ≈ ×1.995 de amplitud (llega en rampa de ~20 ms).
    let mut dsp = DspChain::new(44_100);
    dsp.set_normalization_gain_db(6.0);
    assert!((dsp.normalization_gain_db() - 6.0).abs() < 1e-6);
    let mut boosted = sine(0.2);
    dsp.process_interleaved(&mut boosted, 2);
    let boosted_level = tail_peak(&boosted);
    assert!(
        boosted_level > plain_level * 1.9,
        "la ganancia debe aumentar el nivel: {boosted_level} vs {plain_level}"
    );

    // Más fuerte de lo que cabe: el limitador lo deja en −1 dBFS, sin recortar.
    let mut dsp = DspChain::new(44_100);
    dsp.set_normalization_gain_db(12.0);
    let mut loud = sine(0.5);
    dsp.process_interleaved(&mut loud, 2);
    let peak = loud.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(peak <= rustamp_audio::dsp::LIMIT_CEILING + 1e-4, "pico {peak}");
    assert!(tail_peak(&loud) > 0.85, "el limitador no debe bajar de más");
}

#[test]
fn normalization_gain_is_clamped() {
    let mut dsp = DspChain::new(44_100);
    dsp.set_normalization_gain_db(999.0);
    assert!((dsp.normalization_gain_db() - 30.0).abs() < 1e-6);
    dsp.set_normalization_gain_db(-999.0);
    assert!((dsp.normalization_gain_db() + 30.0).abs() < 1e-6);
    dsp.set_normalization_gain_db(0.0);
    assert!(dsp.normalization_gain_db().abs() < 1e-6);
}

#[test]
fn zero_normalization_gain_is_transparent() {
    let mut dsp = DspChain::new(44_100);
    dsp.set_normalization_gain_db(0.0);
    // Sin ganancia: sale igual, solo retrasada por la anticipación del
    // limitador (1,5 ms).
    let input = sine(0.4);
    let mut samples = input.clone();
    dsp.process_interleaved(&mut samples, 2);
    let d = dsp.latency_frames() * 2;
    for i in (d..samples.len()).step_by(97) {
        assert!((samples[i] - input[i - d]).abs() < 1e-4, "muestra {i}");
    }
}
