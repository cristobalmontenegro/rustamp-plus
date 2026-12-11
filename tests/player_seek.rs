use hound::{SampleFormat, WavSpec, WavWriter};
use rustamp_audio::AudioEngine;
use rustamp_core::media_location::MediaLocation;
use tempfile::NamedTempFile;

fn write_test_wav(path: &std::path::Path) {
    let spec = WavSpec {
        channels: 1,
        sample_rate: 44100,
        bits_per_sample: 16,
        sample_format: SampleFormat::Int,
    };
    let mut writer = WavWriter::create(path, spec).unwrap();
    for i in 0..44100 {
        let t = i as f32 / 44100.0;
        let sample = (t * 440.0 * 2.0 * std::f32::consts::PI).sin();
        writer.write_sample((sample * i16::MAX as f32) as i16).unwrap();
    }
    writer.finalize().unwrap();
}

#[test]
fn player_seek_advances_position() {
    let tmp = NamedTempFile::new().unwrap();
    write_test_wav(tmp.path());

    let result =
        AudioEngine::seek_test(MediaLocation::local(tmp.path().to_path_buf()), 1000).unwrap();
    assert_eq!(result.position_ms, 1000);
    assert!(result.duration_ms > 0);
}
