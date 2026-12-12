use std::path::Path;

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

/// Decodifica a mono f32 y devuelve (frecuencia de muestreo, muestras).
fn decode(name: &str) -> (u32, Vec<f32>) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(name);
    let (src, hint) = rustamp_formats::open(&path).expect("open");
    let mss = MediaSourceStream::new(src, Default::default());
    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
        .expect("probe");
    let mut format = probed.format;
    let track = format.default_track().unwrap().clone();
    let mut dec = rustamp_formats::codecs().make(&track.codec_params, &DecoderOptions::default()).expect("codec");
    let mut out = Vec::new();
    let mut rate = 0;
    while let Ok(packet) = format.next_packet() {
        let Ok(buf) = dec.decode(&packet) else { continue };
        rate = buf.spec().rate;
        let ch = buf.spec().channels.count();
        let mut sb = SampleBuffer::<f32>::new(buf.capacity() as u64, *buf.spec());
        sb.copy_interleaved_ref(buf);
        out.extend(sb.samples().chunks(ch).map(|f| f[0]));
    }
    (rate, out)
}

fn check_tone(name: &str) {
    let (rate, s) = decode(name);
    let secs = s.len() as f64 / rate as f64;
    assert!((0.9..1.15).contains(&secs), "{name}: {secs} s");
    let mid = &s[s.len() / 4..s.len() * 3 / 4];
    let rms = (mid.iter().map(|x| x * x).sum::<f32>() / mid.len() as f32).sqrt();
    assert!(rms > 0.05, "{name}: rms {rms}");
    let crossings = mid.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
    let hz = crossings as f64 / (mid.len() as f64 / rate as f64);
    assert!((420.0..460.0).contains(&hz), "{name}: {hz} Hz");
}

#[test]
fn opus_plays_without_anything_installed() {
    check_tone("tone.opus");
}

#[test]
fn wavpack_plays_without_anything_installed() {
    check_tone("tone.wv");
}

#[test]
fn wma_plays_with_ffmpeg_or_explains_why_not() {
    if rustamp_formats::ffmpeg_available() {
        check_tone("tone.wma");
    } else {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/tone.wma");
        let err = rustamp_formats::open(&path).err().expect("must fail without ffmpeg");
        assert!(err.to_string().contains("ffmpeg"));
    }
}

#[test]
fn bad_ape_gives_clear_error() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("x.ape");
    std::fs::write(&p, b"not an ape file at all").unwrap();
    let err = rustamp_formats::open(&p).err().expect("error");
    assert!(err.to_string().contains("Monkey"));
}

#[test]
fn wavpack_float_plays() {
    check_tone("tone-float.wv");
}
