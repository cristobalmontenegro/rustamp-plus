//! Consulta real a MusicBrainz (ignorada por defecto: necesita internet).
#[test]
#[ignore]
fn u2_i_will_follow_live() {
    let info = rustamp_tools::online::fetch("U2", "I Will Follow").expect("fetch");
    assert!(info.found, "{info:?}");
    println!("{info:#?}");
}

/// Muestra las etiquetas tal como las ve Track Info (TAGS_FILE=ruta).
#[test]
#[ignore]
fn print_tags() {
    let p = std::env::var("TAGS_FILE").expect("TAGS_FILE");
    for (k, v) in rustamp_tools::tags::all_text_tags(std::path::Path::new(&p)) {
        println!("{k}: {}", v.chars().take(80).collect::<String>());
    }
}

/// Decodifica DECODE_FILE y muestra el error completo.
#[test]
#[ignore]
fn decode_any() {
    let p = std::env::var("DECODE_FILE").expect("DECODE_FILE");
    let mut n = 0usize;
    let r = rustamp_tools::decode::decode_file(std::path::Path::new(&p), None, |_, c| {
        n += c.len();
        true
    });
    println!("samples={n} result={:?}", r.map_err(|e| format!("{e:#}")));
}
