//! Detección de duplicados perceptuales.
//!
//! Flujo: huella Chromaprint (rusty-chromaprint) → AcoustID → agrupar por grabación. Cuando dos
//! archivos apuntan a la misma grabación se comparan sus datos técnicos y sus
//! etiquetas; si son idénticos se mueve el duplicado a `duplicados/`, y si no,
//! se pregunta (o se omite en modo automático).

use anyhow::{Context, Result};
use reqwest::blocking::Client;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::audio::{self, Fingerprint};
use crate::commands::Ctx;
use crate::config;
use crate::report::{DedupeReport, ReportError, ReportFile};
use crate::cache::AnalysisCache;
use crate::tags::{self, Tags};
use crate::util;

const ACOUSTID_URL: &str = "https://api.acoustid.org/v2/lookup";
const DUPLICATES_DIR: &str = "duplicados";
const DAMAGED_DIR: &str = "danados";
const MIN_ACOUSTID_SCORE: f64 = 0.5;

#[derive(Debug)]
enum Decision {
    Keep(PathBuf),
    Skip,
    Stop,
}


/// Hash MD5 del archivo, leído por bloques. Sirve para detectar copias
/// byte-idénticas sin tocar `fpcalc` ni la red.
fn exact_hash(path: &Path) -> Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hasher = md5::Context::new();
    let mut buf = [0_u8; 64 * 1024];
    loop {
        let read = std::io::Read::read(&mut file, &mut buf)?;
        if read == 0 {
            break;
        }
        hasher.consume(&buf[..read]);
    }
    let digest = hasher.compute();
    Ok(digest.0.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Grupos de archivos byte-idénticos: primero por tamaño (gratis) y luego
/// por MD5 dentro de cada grupo de tamaño. Solo se devuelven grupos con 2+
/// miembros, ordenados por ruta para ser deterministas.
fn exact_duplicate_groups(files: &[PathBuf]) -> Result<Vec<Vec<PathBuf>>> {
    let mut by_size: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    for path in files {
        let size = fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
        by_size.entry(size).or_default().push(path.clone());
    }
    let mut groups = Vec::new();
    for (_size, same_size) in by_size {
        if same_size.len() < 2 {
            continue;
        }
        let mut by_hash: HashMap<String, Vec<PathBuf>> = HashMap::new();
        for path in same_size {
            match exact_hash(&path) {
                Ok(hash) => by_hash.entry(hash).or_default().push(path),
                Err(error) => eprintln!(
                    "   {} no se pudo leer {}: {error:#}",
                    console::style("⚠️").yellow(),
                    path.display()
                ),
            }
        }
        for members in by_hash.into_values() {
            if members.len() >= 2 {
                let mut members = members;
                members.sort();
                groups.push(members);
            }
        }
    }
    groups.sort_by(|a, b| a[0].cmp(&b[0]));
    Ok(groups)
}

/// Huella perceptual con cache: si `analysis.json` ya tiene la huella del
/// archivo (misma firma tamaño/fecha), se reusa sin invocar `fpcalc`.
fn fingerprint_cached(path: &Path, cache: &mut AnalysisCache) -> Option<Fingerprint> {
    if let Some(entry) = cache.get(path) {
        if let (Some(fp), Some(duration)) = (&entry.fingerprint, entry.fp_duration) {
            if !fp.trim().is_empty() {
                return Some(Fingerprint {
                    duration,
                    fingerprint: fp.clone(),
                });
            }
        }
    }
    match audio::fingerprint(path) {
        Ok(fingerprint) => {
            cache.insert_fingerprint(
                path,
                Some(&fingerprint.fingerprint),
                Some(fingerprint.duration),
                None,
            );
            Some(fingerprint)
        }
        Err(_) => None,
    }
}

/// ¿Hay algún *otro* archivo con duración comparable (±1 s)? Si no, la
/// consulta a AcoustID no puede producir pareja y se ahorra la petición.
fn has_duration_neighbour(histogram: &HashMap<i64, usize>, duration: f64) -> bool {
    let bucket = duration.floor() as i64;
    let total: usize = (bucket - 1..=bucket + 1)
        .map(|key| histogram.get(&key).copied().unwrap_or(0))
        .sum();
    total > 1
}

pub fn run(ctx: &Ctx, automatic: bool) -> Result<()> {
    let files = ctx.mp3s();
    if files.is_empty() {
        println!(
            "No se encontraron archivos .mp3 en {}",
            ctx.root.display()
        );
        return Ok(());
    }

    let automatic = if automatic || ctx.yes {
        true
    } else {
        ctx.confirm(
            "¿Ejecutar solo el proceso automático? (las diferencias se omiten sin preguntar)",
        )?
    };

    let client = Client::builder()
        .user_agent(config::musicbrainz_user_agent())
        .timeout(Duration::from_secs(45))
        .build()
        .context("no se pudo crear el cliente HTTP")?;
    let api_key = config::acoustid_api_key();

    let analyzed: usize;
    let mut duplicate_pairs = 0_usize;
    let mut moved = 0_usize;
    let mut damaged = 0_usize;

    // ── Etapa 0: archivos dañados (ni etiquetas ni audio legibles) ──────────
    let mut remaining: Vec<PathBuf> = Vec::new();
    ctx.progress.stage("Duplicados: revisar archivos", files.len());
    for path in files {
        ctx.progress.check()?;
        ctx.progress.inc();
        if !path.exists() {
            continue;
        }
        let tags = Tags::read(&path);
        if tags.is_err() && tags::audio_info(&path).is_err() {
            println!(
                "{} {} → {DAMAGED_DIR}/",
                console::style("CORRUPTO:").red().bold(),
                ctx.relative(&path)
            );
            if !ctx.dry_run {
                util::move_to_dir(&path, &ctx.root.join(DAMAGED_DIR))?;
            }
            damaged += 1;
            continue;
        }
        remaining.push(path);
    }

    // ── Etapa 1: duplicados EXACTOS por tamaño + MD5 ─────────────────────
    // Coste: leer cada archivo una vez (en streaming), sin fpcalc ni red.
    println!(
        "🔐 Etapa 1/3 — duplicados exactos (tamaño + MD5) entre {} archivos…",
        remaining.len()
    );
    let exact_groups = exact_duplicate_groups(&remaining)?;
    let mut exact_moved = 0_usize;
    let mut moved_out: HashSet<PathBuf> = HashSet::new();
    for group in &exact_groups {
        let keeper = group[0].clone(); // ya ordenados: determinista
        for loser in &group[1..] {
            println!(
                "{} Duplicado exacto: {} ↔ {}",
                console::style("✅").green(),
                ctx.relative(&keeper),
                ctx.relative(loser)
            );
            if !ctx.dry_run {
                util::move_to_dir(loser, &ctx.root.join(DUPLICATES_DIR))?;
            }
            moved_out.insert(loser.clone());
            exact_moved += 1;
            duplicate_pairs += 1;
        }
    }
    println!("   {} duplicado(s) exacto(s) resuelto(s).", exact_moved);
    remaining.retain(|path| !moved_out.contains(path));
    moved += exact_moved;

    if remaining.is_empty() {
        println!("
{}", console::style("Búsqueda finalizada").green().bold());
        println!("   Duplicados exactos movidos: {exact_moved}");
        println!("   Archivos dañados movidos:   {damaged}");
        if ctx.dry_run {
            println!(
                "   {} (modo simulación: no se movió ningún archivo)",
                console::style("dry-run").yellow()
            );
        }
        return Ok(());
    }

    // ── Etapa 2: huellas perceptuales (Chromaprint local, cacheado) ──────
    println!(
        "🧫 Etapa 2/3 — huellas perceptuales en {} archivo(s) restante(s)…",
        remaining.len()
    );
    let mut cache = AnalysisCache::load();
    let mut fingerprints: HashMap<PathBuf, Fingerprint> = HashMap::new();
    ctx.progress.stage("Duplicados: huellas", remaining.len());
    for path in &remaining {
        if ctx.progress.is_cancelled() {
            // Lo ya calculado queda en la caché para la próxima vez.
            let _ = cache.save();
        }
        ctx.progress.check()?;
        ctx.progress.inc();
        match fingerprint_cached(path, &mut cache) {
            Some(fingerprint) => {
                fingerprints.insert(path.clone(), fingerprint);
            }
            None => eprintln!(
                "   {} no se pudo calcular la huella de {}",
                console::style("⚠️").yellow(),
                ctx.relative(path)
            ),
        }
    }
    analyzed = fingerprints.len();
    println!("   {analyzed} huella(s) calculada(s)/cacheada(s).");

    // ── Etapa 3: AcoustID, solo para pistas con duración comparable ─────
    let mut histogram: HashMap<i64, usize> = HashMap::new();
    for fingerprint in fingerprints.values() {
        *histogram.entry(fingerprint.duration.floor() as i64).or_default() += 1;
    }

    let mut keys_by_path: HashMap<PathBuf, Vec<String>> = HashMap::new();
    let mut acoustid_lookups = 0_usize;
    let mut acoustid_skipped = 0_usize;
    for (path, fingerprint) in &fingerprints {
        let mut keys: Vec<String> = Vec::new();
        if !fingerprint.fingerprint.trim().is_empty() {
            keys.push(fingerprint.local_key());
        }
        let cached_id = cache.get(path).and_then(|entry| entry.recording_id.clone());
        if let Some(recording_id) = cached_id {
            keys.push(format!("acoustid:{recording_id}"));
        } else if has_duration_neighbour(&histogram, fingerprint.duration) {
            acoustid_lookups += 1;
            match acoustid_lookup(&client, &api_key, fingerprint, Tags::read(path).ok().as_ref()) {
                Ok(Some(recording_id)) => {
                    keys.push(format!("acoustid:{recording_id}"));
                    cache.insert_fingerprint(path, None, None, Some(&recording_id));
                }
                Ok(None) => {}
                Err(error) => eprintln!(
                    "   {} AcoustID no disponible para {}: {error:#}",
                    console::style("⚠️").yellow(),
                    ctx.relative(path)
                ),
            }
        } else {
            acoustid_skipped += 1;
        }
        if keys.is_empty() {
            // Clave única: no se agrupa con otros archivos sin huella.
            keys.push(format!("sin-huella:{}", ctx.relative(path)));
        }
        keys_by_path.insert(path.clone(), keys);
    }
    println!(
        "   🌍 AcoustID: {acoustid_lookups} consulta(s) ({acoustid_skipped} omitidas por duración única)"
    );
    let _ = cache.save();

    // ── Agrupar y resolver ───────────────────────────────────────────────
    let mut groups: HashMap<String, PathBuf> = HashMap::new();
    let mut order: Vec<PathBuf> = keys_by_path.keys().cloned().collect();
    order.sort();

    'outer: for path in order {
        if !path.exists() {
            continue;
        }
        let keys = keys_by_path.get(&path).cloned().unwrap_or_default();

        let mut matched: Option<(String, PathBuf)> = None;
        for key in &keys {
            if let Some(original) = groups.get(key) {
                if original.exists() && original != &path {
                    matched = Some((key.clone(), original.clone()));
                    break;
                }
            }
        }

        let Some((matched_key, original)) = matched else {
            for key in keys {
                groups.insert(key, path.clone());
            }
            continue;
        };

        println!(
            "\n{} ¡DUPLICADO! {} ↔ {}",
            console::style("🔥").red(),
            ctx.relative(&original),
            ctx.relative(&path)
        );
        duplicate_pairs += 1;

        match process_pair(ctx, &original, &path, automatic)? {
            Decision::Keep(keeper) => {
                groups.insert(matched_key, keeper.clone());
                for key in keys {
                    groups.insert(key, keeper.clone());
                }
                moved += 1;
            }
            Decision::Skip => {}
            Decision::Stop => {
                println!("\n🛑 Proceso detenido por el usuario.");
                break 'outer;
            }
        }
    }

    println!("\n{}", console::style("Búsqueda finalizada").green().bold());
    println!("   Archivos analizados:      {analyzed}");
    println!("   Duplicados exactos (MD5): {exact_moved}");
    println!("   Pares de duplicados:      {duplicate_pairs}");
    println!("   Duplicados movidos:       {moved}");
    println!("   Archivos dañados movidos: {damaged}");
    if ctx.dry_run {
        println!(
            "   {} (modo simulación: no se movió ningún archivo)",
            console::style("dry-run").yellow()
        );
    }
    Ok(())
}

pub fn run_report(ctx: &Ctx, report_path: &Path) -> Result<()> {
    let files = ctx.mp3s();
    if files.is_empty() {
        println!(
            "No se encontraron archivos .mp3 en {}",
            ctx.root.display()
        );
    }

    println!(
        "🎧 Analizando {} para revisión en {}...",
        ctx.root.display(),
        report_path.display()
    );
    println!("   Ningún archivo se moverá ni se borrará durante el análisis.\n");

    let mut entries: Vec<(Vec<String>, ReportFile)> = Vec::new();
    let mut damaged: Vec<ReportFile> = Vec::new();
    let mut errors: Vec<ReportError> = Vec::new();
    let mut analyzed = 0_usize;

    // Etapa 0: dañados (se incluyen en el informe para poder verlos).
    let mut remaining: Vec<PathBuf> = Vec::new();
    ctx.progress.stage("Duplicados: revisar archivos", files.len());
    for path in files {
        ctx.progress.check()?;
        ctx.progress.inc();
        if !path.exists() {
            continue;
        }
        let tags = Tags::read(&path).ok();
        let info = tags::audio_info(&path).ok();
        if tags.is_none() && info.is_none() {
            println!("{} {}", console::style("CORRUPTO:").red().bold(), ctx.relative(&path));
            damaged.push(report_file(
                ctx,
                &path,
                Tags::default(),
                None,
                Some("No se pudo leer el archivo".to_string()),
            ));
            continue;
        }
        remaining.push(path);
    }

    // Etapa 1: duplicados exactos por tamaño + MD5 (sin fpcalc ni red).
    println!("🔐 Etapa 1/3 — duplicados exactos (tamaño + MD5)…");
    for group in exact_duplicate_groups(&remaining)? {
        let digest = exact_hash(&group[0])?;
        let key = format!("md5:{digest}");
        for path in &group {
            let tags = Tags::read(path).ok();
            let info = tags::audio_info(path).ok();
            entries.push((
                vec![key.clone()],
                report_file(
                    ctx,
                    path,
                    tags.unwrap_or_default(),
                    info,
                    Some("Duplicado exacto (MD5)".to_string()),
                ),
            ));
            analyzed += 1;
        }
    }
    let exact_paths: HashSet<PathBuf> = exact_duplicate_groups(&remaining)?
        .into_iter()
        .flatten()
        .collect();
    remaining.retain(|path| !exact_paths.contains(path));

    // Etapa 2/3: huellas perceptuales + AcoustID solo con vecinos de duración.
    if !remaining.is_empty() {
        let client = Client::builder()
            .user_agent(config::musicbrainz_user_agent())
            .timeout(Duration::from_secs(45))
            .build()
            .context("no se pudo crear el cliente HTTP")?;
        let api_key = config::acoustid_api_key();

        println!("🧫 Etapa 2/3 — huellas perceptuales en {} archivo(s)…", remaining.len());
        let mut cache = AnalysisCache::load();
        let mut fingerprints: HashMap<PathBuf, Fingerprint> = HashMap::new();
        for path in &remaining {
            match fingerprint_cached(path, &mut cache) {
                Some(fingerprint) => {
                    fingerprints.insert(path.clone(), fingerprint);
                }
                None => {
                    let relative = ctx.relative(path);
                    errors.push(ReportError {
                        path: relative.clone(),
                        message: "No se pudo calcular la huella perceptual".to_string(),
                    });
                }
            }
        }
        analyzed += fingerprints.len();

        let mut histogram: HashMap<i64, usize> = HashMap::new();
        for fingerprint in fingerprints.values() {
            *histogram.entry(fingerprint.duration.floor() as i64).or_default() += 1;
        }

        for path in remaining {
            let tags = Tags::read(&path).ok();
            let info = tags::audio_info(&path).ok();
            let relative = ctx.relative(&path);
            let fingerprint = match fingerprints.get(&path) {
                Some(fingerprint) => fingerprint,
                None => {
                    entries.push((
                        vec![format!("sin-huella:{relative}")],
                        report_file(ctx, &path, tags.unwrap_or_default(), info, None),
                    ));
                    continue;
                }
            };

            let mut keys: Vec<String> = Vec::new();
            let mut note = None;
            if fingerprint.fingerprint.trim().is_empty() {
                note = Some("Huella perceptual vacía; no se puede comparar".to_string());
            } else {
                keys.push(fingerprint.local_key());
                let cached_id = cache.get(&path).and_then(|entry| entry.recording_id.clone());
                if let Some(recording_id) = cached_id {
                    keys.push(format!("acoustid:{recording_id}"));
                } else if has_duration_neighbour(&histogram, fingerprint.duration) {
                    match acoustid_lookup(&client, &api_key, fingerprint, tags.as_ref()) {
                        Ok(Some(recording_id)) => {
                            keys.push(format!("acoustid:{recording_id}"));
                        }
                        Ok(None) => {}
                        Err(error) => {
                            eprintln!(
                                "   {} AcoustID no disponible: {error:#}",
                                console::style("⚠️").yellow()
                            );
                            errors.push(ReportError {
                                path: relative.clone(),
                                message: format!("AcoustID no disponible: {error:#}"),
                            });
                            note = Some("AcoustID no disponible; se usó la huella local".to_string());
                        }
                    }
                }
            }

            if keys.is_empty() {
                keys.push(format!("sin-huella:{relative}"));
            }
            entries.push((keys, report_file(ctx, &path, tags.unwrap_or_default(), info, note)));
        }
        let _ = cache.save();
    }

    let mut report = DedupeReport::from_entries_keys(&ctx.root, analyzed, entries, damaged, errors);

    // BPM y volumen de las copias: solo se analizan los archivos que forman
    // parte de un grupo, para no encarecer el informe de una biblioteca grande.
    if !report.groups.is_empty() {
        println!(
            "🔬 Midiendo BPM y volumen de {} grupo(s) de duplicados…",
            report.groups.len()
        );
        for group in &mut report.groups {
            for file in &mut group.files {
                let absolute = ctx.root.join(&file.path);
                if file.bpm.is_none() {
                    file.bpm = audio::analyze_bpm(&absolute).map(f64::from);
                }
                if file.loudness_lufs.is_none() {
                    file.loudness_lufs = audio::analyze_loudness(&absolute);
                }
            }
        }
    }

    report.write(report_path)?;

    println!("\n{}", console::style("Informe preparado").green().bold());
    println!("   Archivos analizados:       {}", report.scanned);
    println!("   Grupos de duplicados:      {}", report.groups.len());
    println!("   Archivos duplicados:       {}", report.duplicate_files());
    println!("   Archivos únicos:           {}", report.singles.len());
    println!("   Archivos dañados:          {}", report.damaged.len());
    println!("   Avisos de análisis:        {}", report.errors.len());
    println!("   Informe:                   {}", report_path.display());
    println!(
        "   {}",
        console::style("no se movió ni se borró ningún archivo").dim()
    );
    Ok(())
}

fn report_file(
    ctx: &Ctx,
    path: &Path,
    tags: Tags,
    info: Option<tags::AudioInfo>,
    note: Option<String>,
) -> ReportFile {
    let size = fs::metadata(path).map(|metadata| metadata.len()).unwrap_or(0);
    ReportFile {
        path: ctx.relative(path),
        name: path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default(),
        size,
        duration_secs: info.as_ref().map(|info| info.duration_secs).unwrap_or(0.0),
        bitrate_kbps: info.as_ref().and_then(|info| info.bitrate_kbps),
        sample_rate: info.as_ref().and_then(|info| info.sample_rate),
        channels: info.as_ref().and_then(|info| info.channels),
        artist: tags.artist,
        title: tags.title,
        album: tags.album,
        genre: tags.genre,
        year: tags.year,
        bpm: tags.bpm,
        loudness_lufs: None,
        has_art: tags.has_art,
        note,
    }
}

fn acoustid_lookup(
    client: &Client,
    api_key: &str,
    fingerprint: &Fingerprint,
    tags: Option<&Tags>,
) -> Result<Option<String>> {
    if fingerprint.fingerprint.trim().is_empty() {
        return Ok(None);
    }

    let duration = format!("{:.0}", fingerprint.duration);
    let form = [
        ("client", api_key),
        ("meta", "recordings"),
        ("duration", duration.as_str()),
        ("fingerprint", fingerprint.fingerprint.as_str()),
    ];

    let response = client
        .post(ACOUSTID_URL)
        .form(&form)
        .send()
        .context("falló la petición a AcoustID")?;
    if !response.status().is_success() {
        anyhow::bail!("AcoustID respondió {}", response.status());
    }

    let value: Value = response.json().context("respuesta JSON inválida")?;
    if value.get("status").and_then(Value::as_str) != Some("ok") {
        return Ok(None);
    }

    let title = tags.and_then(|tags| tags.title.as_deref()).unwrap_or("");
    let artist = tags.and_then(|tags| tags.artist.as_deref()).unwrap_or("");
    Ok(pick_recording(&value, title, artist))
}

/// Elige la grabación de AcoustID que de verdad corresponde al archivo.
///
/// Una misma huella puede devolver varias grabaciones (por ejemplo, una pista
/// escondida dentro de otra canción): quedarse con la primera del resultado de
/// mayor puntuación produce falsos duplicados. Se compara el título y el artista
/// de las etiquetas con los de cada grabación y solo se acepta si el título
/// coincide lo suficiente.
fn pick_recording(value: &Value, title: &str, artist: &str) -> Option<String> {
    let want_title = normalize_for_match(title);
    if want_title.is_empty() {
        // Sin título no hay forma fiable de desambiguar; se usa solo la huella
        // local, que ya distingue copias exactas.
        return None;
    }
    let want_artist = normalize_for_match(artist);

    let results = value.get("results")?.as_array()?;
    let mut best: Option<(f64, String)> = None;
    for result in results {
        let result_score = result.get("score").and_then(Value::as_f64).unwrap_or(0.0);
        if result_score < MIN_ACOUSTID_SCORE {
            continue;
        }
        let Some(recordings) = result.get("recordings").and_then(Value::as_array) else {
            continue;
        };
        for recording in recordings {
            let Some(id) = recording.get("id").and_then(Value::as_str) else {
                continue;
            };
            let candidate_title = recording
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let title_score = token_overlap(&want_title, &normalize_for_match(candidate_title));
            if title_score < 0.6 {
                continue;
            }
            let candidate_artists: String = recording
                .get("artists")
                .and_then(Value::as_array)
                .map(|artists| {
                    artists
                        .iter()
                        .filter_map(|artist| artist.get("name").and_then(Value::as_str))
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .unwrap_or_default();
            let artist_score =
                token_overlap(&want_artist, &normalize_for_match(&candidate_artists));
            let score = 0.70 * title_score + 0.20 * artist_score + 0.10 * result_score;
            if best
                .as_ref()
                .is_none_or(|(best_score, _)| score > *best_score)
            {
                best = Some((score, id.to_string()));
            }
        }
    }
    best.map(|(_, id)| id)
}

/// Palabras en minúsculas y sin puntuación, para comparar títulos y artistas.
fn normalize_for_match(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|character: char| !character.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .collect()
}

/// Similitud por solapamiento: proporción de palabras del texto más corto que
/// también aparecen en el otro. Es tolerante con subtítulos y remasterizados.
fn token_overlap(left: &[String], right: &[String]) -> f64 {
    if left.is_empty() || right.is_empty() {
        return 0.0;
    }
    let left_set: HashSet<&str> = left.iter().map(String::as_str).collect();
    let right_set: HashSet<&str> = right.iter().map(String::as_str).collect();
    let shared = left_set.intersection(&right_set).count();
    shared as f64 / left_set.len().min(right_set.len()) as f64
}

fn process_pair(ctx: &Ctx, a: &Path, b: &Path, automatic: bool) -> Result<Decision> {
    let tags_a = Tags::read(a).unwrap_or_default();
    let tags_b = Tags::read(b).unwrap_or_default();
    let info_a = tags::audio_info(a).ok();
    let info_b = tags::audio_info(b).ok();
    let size_a = fs::metadata(a).map(|meta| meta.len()).unwrap_or(0);
    let size_b = fs::metadata(b).map(|meta| meta.len()).unwrap_or(0);

    let loudness_a = audio::analyze_loudness(a);
    let loudness_b = audio::analyze_loudness(b);
    let bpm_a = audio::analyze_bpm(a);
    let bpm_b = audio::analyze_bpm(b);

    let mut rows: Vec<Row> = Vec::new();

    let bitrate_a = info_a
        .as_ref()
        .and_then(|info| info.bitrate_kbps)
        .map(|value| format!("{value} kbps"))
        .unwrap_or_else(|| "-".to_string());
    let bitrate_b = info_b
        .as_ref()
        .and_then(|info| info.bitrate_kbps)
        .map(|value| format!("{value} kbps"))
        .unwrap_or_else(|| "-".to_string());
    rows.push(Row::new("Bitrate", bitrate_a, bitrate_b));

    let duration_a = info_a
        .as_ref()
        .map(|info| format!("{:.2} s", info.duration_secs))
        .unwrap_or_else(|| "-".to_string());
    let duration_b = info_b
        .as_ref()
        .map(|info| format!("{:.2} s", info.duration_secs))
        .unwrap_or_else(|| "-".to_string());
    rows.push(Row::new("Duración", duration_a, duration_b));

    rows.push(Row::new(
        "Volumen",
        format_float(loudness_a, " LUFS"),
        format_float(loudness_b, " LUFS"),
    ));
    rows.push(Row::new(
        "Tamaño",
        util::format_bytes(size_a),
        util::format_bytes(size_b),
    ));
    rows.push(Row::new(
        "Extensión",
        extension(a),
        extension(b),
    ));
    let sample_rate_a = info_a
        .as_ref()
        .and_then(|info| info.sample_rate)
        .map(|value| format!("{value} Hz"))
        .unwrap_or_else(|| "-".to_string());
    let sample_rate_b = info_b
        .as_ref()
        .and_then(|info| info.sample_rate)
        .map(|value| format!("{value} Hz"))
        .unwrap_or_else(|| "-".to_string());
    rows.push(Row::new("Sample rate", sample_rate_a, sample_rate_b));
    let channels_a = info_a
        .as_ref()
        .and_then(|info| info.channels)
        .map(|value| value.to_string())
        .unwrap_or_else(|| "-".to_string());
    let channels_b = info_b
        .as_ref()
        .and_then(|info| info.channels)
        .map(|value| value.to_string())
        .unwrap_or_else(|| "-".to_string());
    rows.push(Row::new("Canales", channels_a, channels_b));
    rows.push(Row::new(
        "BPM (audio)",
        format_float(bpm_a.map(f64::from), ""),
        format_float(bpm_b.map(f64::from), ""),
    ));

    rows.push(Row::new("Artista", opt(&tags_a.artist), opt(&tags_b.artist)));
    rows.push(Row::new("Título", opt(&tags_a.title), opt(&tags_b.title)));
    rows.push(Row::new("Álbum", opt(&tags_a.album), opt(&tags_b.album)));
    rows.push(Row::new(
        "Año",
        tags_a.year.map(|year| year.to_string()).unwrap_or_else(|| "-".into()),
        tags_b.year.map(|year| year.to_string()).unwrap_or_else(|| "-".into()),
    ));
    rows.push(Row::new("Género", opt(&tags_a.genre), opt(&tags_b.genre)));
    rows.push(Row::new(
        "Carátula",
        yes_no(tags_a.has_art),
        yes_no(tags_b.has_art),
    ));
    rows.push(Row::new(
        "Nº Pista",
        tags_a.track.map(|value| value.to_string()).unwrap_or_else(|| "-".into()),
        tags_b.track.map(|value| value.to_string()).unwrap_or_else(|| "-".into()),
    ));
    rows.push(Row::new(
        "Nº Disco",
        tags_a.disk.map(|value| value.to_string()).unwrap_or_else(|| "-".into()),
        tags_b.disk.map(|value| value.to_string()).unwrap_or_else(|| "-".into()),
    ));
    rows.push(Row::new(
        "Compositor",
        opt(&tags_a.composer),
        opt(&tags_b.composer),
    ));
    rows.push(Row::new(
        "BPM (etiqueta)",
        format_float(tags_a.bpm, ""),
        format_float(tags_b.bpm, ""),
    ));

    let differences = rows.iter().filter(|row| row.differs).count();

    if differences == 0 {
        println!(
            "{} Duplicados idénticos. Moviendo (B) a {DUPLICATES_DIR}/: {}",
            console::style("✅").green(),
            ctx.relative(b)
        );
        if !ctx.dry_run {
            util::move_to_dir(b, &ctx.root.join(DUPLICATES_DIR))?;
        }
        return Ok(Decision::Keep(a.to_path_buf()));
    }

    if automatic {
        println!(
            "{} {differences} diferencia(s); en modo automático se conservan ambos.",
            console::style("⏭️").yellow()
        );
        return Ok(Decision::Skip);
    }

    print_comparison(ctx, a, b, &rows, differences);

    let items = [
        format!("Conservar A: {}", ctx.relative(a)),
        format!("Conservar B: {}", ctx.relative(b)),
        "Saltar este par".to_string(),
        "Detener el proceso".to_string(),
    ];
    let choice = dialoguer::Select::new()
        .with_prompt("¿Qué archivo conservar?")
        .items(&items)
        .default(0)
        .interact()?;

    match choice {
        0 => {
            move_loser(ctx, b)?;
            Ok(Decision::Keep(a.to_path_buf()))
        }
        1 => {
            move_loser(ctx, a)?;
            Ok(Decision::Keep(b.to_path_buf()))
        }
        2 => {
            println!("⏭️  Par omitido.");
            Ok(Decision::Skip)
        }
        _ => Ok(Decision::Stop),
    }
}

fn move_loser(ctx: &Ctx, loser: &Path) -> Result<()> {
    if ctx.dry_run {
        println!(
            "   {} se movería a {DUPLICATES_DIR}/: {}",
            console::style("·").cyan(),
            ctx.relative(loser)
        );
        return Ok(());
    }
    let destination = util::move_to_dir(loser, &ctx.root.join(DUPLICATES_DIR))?;
    println!(
        "   {} movido a {}",
        console::style("→").green(),
        destination.display()
    );
    Ok(())
}

fn print_comparison(ctx: &Ctx, a: &Path, b: &Path, rows: &[Row], differences: usize) {
    println!(
        "\n🔬 {differences} diferencia(s). Se requiere decisión manual."
    );
    println!("   (A) Original:  {}", ctx.relative(a));
    println!("   (B) Duplicado: {}", ctx.relative(b));
    println!();
    println!(
        "{:<18} | {:<38} | {:<38} |",
        "MÉTRICA", "ARCHIVO (A)", "ARCHIVO (B)"
    );
    println!("{}", "-".repeat(101));
    for row in rows {
        let marker = if row.differs {
            console::style("≠").yellow().to_string()
        } else {
            " ".to_string()
        };
        println!(
            "{:<18} | {:<38} | {:<38} | {marker}",
            row.label,
            util::truncate(&row.a, 38),
            util::truncate(&row.b, 38)
        );
    }
    println!();
}

struct Row {
    label: &'static str,
    a: String,
    b: String,
    differs: bool,
}

impl Row {
    fn new(label: &'static str, a: String, b: String) -> Self {
        let differs = a != b;
        Self {
            label,
            a,
            b,
            differs,
        }
    }
}

fn opt(value: &Option<String>) -> String {
    value.clone().unwrap_or_else(|| "-".to_string())
}

fn yes_no(value: bool) -> String {
    if value { "Sí" } else { "No" }.to_string()
}

fn format_float(value: Option<f64>, suffix: &str) -> String {
    value
        .map(|value| {
            if suffix.is_empty() {
                format!("{value:.1}")
            } else {
                format!("{value:.1}{suffix}")
            }
        })
        .unwrap_or_else(|| "-".to_string())
}

fn extension(path: &Path) -> String {
    path.extension()
        .map(|extension| extension.to_string_lossy().to_uppercase())
        .unwrap_or_else(|| "-".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_detect_differences() {
        let same = Row::new("A", "x".into(), "x".into());
        assert!(!same.differs);
        let different = Row::new("A", "x".into(), "y".into());
        assert!(different.differs);
    }

    #[test]
    fn formats_optional_floats() {
        assert_eq!(format_float(Some(1.25), " LUFS"), "1.2 LUFS");
        assert_eq!(format_float(None, ""), "-");
    }

    #[test]
    fn acoustid_picks_the_recording_that_matches_the_tags() {
        // Caso real: la huella de «Before It's Too Late» devuelve primero
        // «Sympathy» (una pista escondida) con la puntuación más alta.
        // Quedarse con la primera grabación creaba un falso duplicado.
        let value = serde_json::json!({
            "status": "ok",
            "results": [
                {
                    "score": 0.97,
                    "recordings": [
                        { "id": "sympathy", "title": "Sympathy",
                          "artists": [{ "name": "The Goo Goo Dolls" }] },
                        { "id": "correcta", "title": "Before It's Too Late (Sam and Mikaela's Theme)",
                          "artists": [{ "name": "Goo Goo Dolls" }] }
                    ]
                },
                {
                    "score": 0.95,
                    "recordings": [
                        { "id": "sympathy", "title": "Sympathy",
                          "artists": [{ "name": "The Goo Goo Dolls" }] }
                    ]
                }
            ]
        });

        assert_eq!(
            pick_recording(
                &value,
                "Before It's Too Late - Sam and Mikaela's Theme",
                "The Goo Goo Dolls"
            )
            .as_deref(),
            Some("correcta")
        );
        // Sin título no se arriesga una agrupación por AcoustID.
        assert_eq!(pick_recording(&value, "", "The Goo Goo Dolls"), None);
        // Un título que no aparece en ninguna grabación tampoco se acepta.
        assert_eq!(pick_recording(&value, "Otra canción", ""), None);
    }

    #[test]
    fn exact_duplicate_groups_finds_byte_identical_files() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.mp3");
        let copy = dir.path().join("a_copy.mp3");
        let b_same_size = dir.path().join("b.mp3");
        let c_other = dir.path().join("c.mp3");
        std::fs::write(&a, b"same-bytes-content").unwrap();
        std::fs::write(&copy, b"same-bytes-content").unwrap();
        // Mismo tamaño, distinto contenido: no son duplicados.
        std::fs::write(&b_same_size, b"diff-bytes_content").unwrap();
        std::fs::write(&c_other, b"unique-content").unwrap();

        let files = vec![a.clone(), copy.clone(), b_same_size, c_other];
        let groups = exact_duplicate_groups(&files).unwrap();

        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0], vec![a, copy]);
    }

    #[test]
    fn exact_hash_matches_file_identity() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("x.bin");
        let b = dir.path().join("y.bin");
        std::fs::write(&a, b"payload").unwrap();
        std::fs::write(&b, b"payload!").unwrap();
        // hashes iguales => mismo contenido
        assert_eq!(exact_hash(&a).unwrap(), exact_hash(&dir.path().join("x.bin")).unwrap());
        assert_ne!(exact_hash(&a).unwrap(), exact_hash(&b).unwrap());
    }

    #[test]
    fn title_matching_tolerates_punctuation_and_subtitles() {
        let left = normalize_for_match("Before It's Too Late - Sam and Mikaela's Theme");
        let right = normalize_for_match("Before It’s Too Late (Sam and Mikaela’s Theme)");
        assert_eq!(token_overlap(&left, &right), 1.0);
        assert_eq!(token_overlap(&left, &normalize_for_match("Sympathy")), 0.0);
        assert_eq!(
            token_overlap(
                &normalize_for_match("The Goo Goo Dolls"),
                &normalize_for_match("Goo Goo Dolls")
            ),
            1.0
        );
    }
}

/// Resultado de buscar duplicados sin tocar nada (vista previa de Tools).
#[derive(Debug, Default, Clone)]
pub struct Scan {
    /// Archivos que no se pueden leer (ni etiquetas ni audio).
    pub damaged: Vec<PathBuf>,
    /// Grupos de 2+ archivos que son la misma grabación.
    pub groups: Vec<Vec<PathBuf>>,
}

/// Busca duplicados (MD5 exacto, huella local y, si `online`, AcoustID)
/// y devuelve los grupos. No mueve ni borra nada.
pub fn scan(files: &[PathBuf], progress: &crate::commands::Progress, online: bool) -> Result<Scan> {
    let mut out = Scan::default();
    let mut remaining = Vec::new();
    progress.stage("Duplicados: revisar archivos", files.len());
    for path in files {
        progress.check()?;
        progress.inc();
        if Tags::read(path).is_err() && tags::audio_info(path).is_err() {
            out.damaged.push(path.clone());
        } else {
            remaining.push(path.clone());
        }
    }

    // Unión de claves: cada archivo tiene una o más claves (md5, huella,
    // grabación AcoustID); dos archivos con una clave común van juntos.
    let mut parent: Vec<usize> = (0..remaining.len()).collect();
    fn find(parent: &mut Vec<usize>, i: usize) -> usize {
        let mut r = i;
        while parent[r] != r {
            r = parent[r];
        }
        let mut c = i;
        while parent[c] != r {
            let n = parent[c];
            parent[c] = r;
            c = n;
        }
        r
    }
    let mut owner: HashMap<String, usize> = HashMap::new();
    let mut link = |parent: &mut Vec<usize>, key: String, i: usize| {
        if let Some(&j) = owner.get(&key) {
            let (a, b) = (find(parent, i), find(parent, j));
            if a != b {
                parent[a] = b;
            }
        } else {
            owner.insert(key, i);
        }
    };

    progress.stage("Duplicados: copias exactas", remaining.len());
    for group in exact_duplicate_groups(&remaining)? {
        let key = format!("md5:{}", group[0].display());
        for p in &group {
            if let Some(i) = remaining.iter().position(|r| r == p) {
                link(&mut parent, key.clone(), i);
            }
        }
    }

    let mut cache = AnalysisCache::load();
    let mut fingerprints: Vec<Option<Fingerprint>> = Vec::with_capacity(remaining.len());
    progress.stage("Duplicados: huellas de audio", remaining.len());
    for path in &remaining {
        if progress.is_cancelled() {
            let _ = cache.save();
        }
        progress.check()?;
        progress.inc();
        fingerprints.push(fingerprint_cached(path, &mut cache));
    }
    let mut histogram: HashMap<i64, usize> = HashMap::new();
    for fp in fingerprints.iter().flatten() {
        *histogram.entry(fp.duration.floor() as i64).or_default() += 1;
    }
    let client = Client::builder()
        .user_agent(config::musicbrainz_user_agent())
        .timeout(Duration::from_secs(45))
        .build()
        .context("no se pudo crear el cliente HTTP")?;
    let api_key = config::acoustid_api_key();
    progress.stage("Duplicados: comparar", remaining.len());
    for (i, path) in remaining.iter().enumerate() {
        progress.check()?;
        progress.inc();
        let Some(fp) = &fingerprints[i] else { continue };
        if !fp.fingerprint.trim().is_empty() {
            link(&mut parent, fp.local_key(), i);
        }
        let cached = cache.get(path).and_then(|e| e.recording_id.clone());
        if let Some(id) = cached {
            link(&mut parent, format!("acoustid:{id}"), i);
        } else if online && has_duration_neighbour(&histogram, fp.duration) {
            if let Ok(Some(id)) = acoustid_lookup(&client, &api_key, fp, Tags::read(path).ok().as_ref()) {
                cache.insert_fingerprint(path, None, None, Some(&id));
                link(&mut parent, format!("acoustid:{id}"), i);
            }
        }
    }
    let _ = cache.save();

    let mut by_root: HashMap<usize, Vec<PathBuf>> = HashMap::new();
    for i in 0..remaining.len() {
        let r = find(&mut parent, i);
        by_root.entry(r).or_default().push(remaining[i].clone());
    }
    let mut groups: Vec<Vec<PathBuf>> = by_root.into_values().filter(|g| g.len() > 1).collect();
    for g in &mut groups {
        g.sort();
    }
    groups.sort();
    out.groups = groups;
    Ok(out)
}
