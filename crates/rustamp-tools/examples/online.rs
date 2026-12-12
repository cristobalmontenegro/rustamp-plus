//! Uso: cargo run --release -p rustamp-tools --example online -- "Artista" "Título"
fn main() {
    let a: Vec<String> = std::env::args().collect();
    match rustamp_tools::online::fetch(&a[1], &a[2]) {
        Ok(i) => println!("{i:#?}"),
        Err(e) => println!("error: {e:#}"),
    }
}
