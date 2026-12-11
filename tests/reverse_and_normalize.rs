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

#[test]
fn normalization_gain_scales_the_signal() {
    let mut dsp = DspChain::new(44_100);
    let input = vec![0.5_f32, -0.5, 0.25, -0.25];

    let mut plain = input.clone();
    dsp.process_interleaved(&mut plain, 2);
    let plain_level = plain[0].abs();

    // +6 dB ≈ ×1.995 de amplitud.
    dsp.set_normalization_gain_db(6.0);
    assert!((dsp.normalization_gain_db() - 6.0).abs() < 1e-6);

    let mut boosted = input.clone();
    dsp.process_interleaved(&mut boosted, 2);
    let boosted_level = boosted[0].abs();

    assert!(
        boosted_level > plain_level * 1.8,
        "la ganancia debe aumentar el nivel: {boosted_level} vs {plain_level}"
    );
    // Se satura a ±1.0 (el DSP ya clampa).
    assert!(boosted[0].abs() <= 1.0001);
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
    let mut samples = vec![0.4_f32, -0.4, 0.2, -0.2];
    dsp.process_interleaved(&mut samples, 2);
    assert!((samples[0] - 0.4).abs() < 1e-4);
}
