//! Uso: cargo run --release -p rustamp-tools --example analizar -- <archivos…>
//! Imprime BPM, LUFS y el comienzo de la huella de cada archivo (análisis en
//! Rust puro), para compararlos con herramientas externas.
fn main() {
    for arg in std::env::args().skip(1) {
        let path = std::path::Path::new(&arg);
        let t = std::time::Instant::now();
        let bpm = rustamp_tools::audio::analyze_bpm(path);
        let t_bpm = t.elapsed();
        let lufs = rustamp_tools::audio::analyze_loudness(path);
        let fp = rustamp_tools::audio::fingerprint(path);
        let (dur, fp) = match fp {
            Ok(f) => (f.duration, f.fingerprint),
            Err(e) => (0.0, format!("ERR {e}")),
        };
        println!("{}\t{:?}\t{:?}\t{:.2}\t{}\t{:?}", arg, bpm, lufs, dur, &fp[..fp.len().min(40)], t_bpm);
    }
}
