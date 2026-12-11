//! Uso: huella_cruda <archivo> — imprime la huella Chromaprint sin comprimir
//! (enteros, como `fpcalc -raw`) para comparar con otras implementaciones.
fn main() {
    let path = std::env::args().nth(1).expect("archivo");
    let raw = rustamp_tools::audio::raw_fingerprint(std::path::Path::new(&path)).expect("huella");
    let text: Vec<String> = raw.iter().map(|v| v.to_string()).collect();
    println!("{}", text.join(","));
}
