//! Muestra el análisis completo de los archivos pasados como argumentos.
fn main() {
    for arg in std::env::args().skip(1) {
        let t = std::time::Instant::now();
        match rustamp_tools::analysis::analyze_full(std::path::Path::new(&arg)) {
            Ok(a) => println!("{arg} ({:.2} s)\n{a:#?}\nestado: {}", t.elapsed().as_secs_f64(), a.status()),
            Err(e) => println!("{arg}: {e:#}"),
        }
    }
}
