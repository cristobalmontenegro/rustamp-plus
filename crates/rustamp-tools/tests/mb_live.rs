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
