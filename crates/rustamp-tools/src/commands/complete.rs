//! MetaCompletador: rellena BPM, año, álbum, pista, disco, género y carátula.
//!
//! Sustituye `curl` + `jq` + `eyeD3` por `reqwest` + `serde_json` + `lofty`.
//! Respeta el límite de MusicBrainz (1 petición/segundo).

use anyhow::{Context, Result, bail};
use reqwest::blocking::Client;
use serde_json::Value;
use std::path::Path;
use std::thread;
use std::time::Duration;

use crate::audio;
use crate::commands::Ctx;
use crate::config;
use crate::tags::{self, TagEdits, Tags};
use crate::util;

const MUSICBRAINZ_BASE: &str = "https://musicbrainz.org/ws/2";
const COVERART_BASE: &str = "https://coverartarchive.org";
const RATE_LIMIT_DELAY: Duration = Duration::from_millis(1100);

pub fn run(ctx: &Ctx) -> Result<()> {
    let files = ctx.mp3s();
    if files.is_empty() {
        println!(
            "No se encontraron archivos .mp3 en {}",
            ctx.root.display()
        );
        return Ok(());
    }

    if !ctx.confirm(&format!(
        "¿Completar metadatos de {} archivo(s)? Se consultará MusicBrainz.",
        files.len()
    ))? {
        println!("Cancelado.");
        return Ok(());
    }

    let client = build_client()?;
    let mut modified = 0_usize;
    let mut untouched = 0_usize;
    let mut errors = 0_usize;

    ctx.progress.stage("Completar etiquetas", files.len());
    for path in files {
        ctx.progress.check()?;
        ctx.progress.inc();
        match complete_one(&client, &path, ctx) {
            Ok(true) => modified += 1,
            Ok(false) => untouched += 1,
            Err(error) => {
                eprintln!(
                    "   {} {}: {error:#}",
                    console::style("✗").red(),
                    ctx.relative(&path)
                );
                errors += 1;
            }
        }
    }

    println!(
        "\n{}",
        console::style("Metadatos finalizados").green().bold()
    );
    println!("   Archivos modificados: {modified}");
    println!("   Sin cambios:          {untouched}");
    println!("   Errores:              {errors}");
    if ctx.dry_run {
        println!(
            "   {} (modo simulación: no se modificó ningún archivo)",
            console::style("dry-run").yellow()
        );
    }
    Ok(())
}

fn build_client() -> Result<Client> {
    Client::builder()
        .user_agent(config::musicbrainz_user_agent())
        .timeout(Duration::from_secs(30))
        .build()
        .context("no se pudo crear el cliente HTTP")
}

/// Cliente HTTP para MusicBrainz / CoverArt (para la vista previa de Tools).
pub fn client() -> Result<Client> {
    build_client()
}

/// Calcula los datos que faltan en el archivo SIN escribir nada: solo
/// rellena campos vacíos (nunca sobrescribe). Lo usa la vista previa de Tools.
pub fn propose(client: &Client, path: &Path) -> Result<TagEdits> {
    Ok(compute_edits(client, path)?.0)
}

/// Devuelve `true` si encontró (o simularía) cambios.
fn complete_one(client: &Client, path: &Path, ctx: &Ctx) -> Result<bool> {
    println!(
        "\n{} {}",
        console::style("🔎").cyan(),
        ctx.relative(path)
    );
    let (edits, changes) = compute_edits(client, path)?;
    if changes == 0 {
        println!(
            "   {} el archivo ya tiene los datos necesarios",
            console::style("✨").dim()
        );
        return Ok(false);
    }

    if ctx.dry_run {
        println!(
            "   {} se aplicarían {changes} cambio(s) (dry-run)",
            console::style("·").cyan()
        );
        return Ok(true);
    }

    tags::write_edits(path, &edits)?;
    println!(
        "   {} {changes} cambio(s) guardados",
        console::style("✓").green()
    );
    Ok(true)
}

fn compute_edits(client: &Client, path: &Path) -> Result<(TagEdits, usize)> {

    let tags = Tags::read(path)?;
    let mut edits = TagEdits::default();
    let mut changes = 0_usize;

    if tags.bpm.is_none() {
        if let Some(bpm) = audio::analyze_bpm(path) {
            println!("   {} BPM calculado: {bpm}", console::style("✓").green());
            edits.bpm = Some(bpm);
            changes += 1;
        } else {
            println!(
                "   {} no se pudo calcular BPM (sin pulso claro o audio ilegible)",
                console::style("⚠️").yellow()
            );
        }
    }

    let needs_online = tags.album.is_none()
        || tags.year.is_none()
        || tags.genre.is_none()
        || tags.track.is_none()
        || tags.disk.is_none()
        || !tags.has_art;

    if needs_online {
        match (tags.artist.as_deref(), tags.title.as_deref()) {
            (Some(artist), Some(title)) => {
                match fill_from_musicbrainz(client, artist, title, &tags, &mut edits) {
                    Ok(extra) => changes += extra,
                    Err(error) => {
                        eprintln!(
                            "   {} MusicBrainz: {error:#}",
                            console::style("⚠️").yellow()
                        );
                    }
                }
            }
            _ => println!(
                "   {} se omite la búsqueda online: faltan Artista o Título",
                console::style("⚠️").yellow()
            ),
        }
    }

    Ok((edits, changes))
}

/// Consulta MusicBrainz y CoverArt Archive y rellena `edits`.
fn fill_from_musicbrainz(
    client: &Client,
    artist: &str,
    title: &str,
    tags: &Tags,
    edits: &mut TagEdits,
) -> Result<usize> {
    let query = format!(
        "{MUSICBRAINZ_BASE}/recording/?query=artist:{}%20AND%20recording:{}&fmt=json&limit=1",
        urlencoding::encode(artist),
        urlencoding::encode(title)
    );

    println!(
        "   {} Buscando en MusicBrainz: {artist} — {title}",
        console::style("…").dim()
    );
    let response = client
        .get(&query)
        .header("Accept", "application/json")
        .send()
        .context("falló la petición a MusicBrainz")?;
    if !response.status().is_success() {
        bail!("MusicBrainz respondió {}", response.status());
    }
    let value: Value = response.json().context("respuesta JSON inválida")?;
    thread::sleep(RATE_LIMIT_DELAY);

    let release = value
        .get("recordings")
        .and_then(|recordings| recordings.get(0))
        .and_then(|recording| recording.get("releases"))
        .and_then(|releases| releases.get(0));

    let Some(release) = release else {
        println!(
            "   {} sin resultados en MusicBrainz",
            console::style("✗").yellow()
        );
        return Ok(0);
    };

    let mut changes = 0_usize;

    if tags.year.is_none() {
        if let Some(year) = release
            .get("date")
            .and_then(Value::as_str)
            .and_then(parse_year)
        {
            println!("   {} Año: {year}", console::style("✓").green());
            edits.year = Some(year);
            changes += 1;
        }
    }

    if tags.album.is_none() {
        if let Some(album) = release.get("title").and_then(Value::as_str) {
            println!("   {} Álbum: {album}", console::style("✓").green());
            edits.album = Some(album.to_string());
            changes += 1;
        }
    }

    let media = release
        .get("media")
        .and_then(|media| media.get(0));

    if tags.track.is_none() {
        let offset = media
            .and_then(|media| media.get("track-offset"))
            .and_then(Value::as_u64);
        let total = media
            .and_then(|media| media.get("track-count"))
            .and_then(Value::as_u64);
        if let Some(offset) = offset {
            let track = offset as u32 + 1;
            println!(
                "   {} Pista: {track}{}",
                console::style("✓").green(),
                total.map(|total| format!("/{total}")).unwrap_or_default()
            );
            edits.track = Some((track, total.map(|total| total as u32)));
            changes += 1;
        }
    }

    if tags.disk.is_none() {
        let disk = media
            .and_then(|media| media.get("position"))
            .and_then(Value::as_u64);
        let total = release.get("media-count").and_then(Value::as_u64);
        if let Some(disk) = disk {
            println!(
                "   {} Disco: {disk}{}",
                console::style("✓").green(),
                total.map(|total| format!("/{total}")).unwrap_or_default()
            );
            edits.disk = Some((disk as u32, total.map(|total| total as u32)));
            changes += 1;
        }
    }

    if tags.genre.is_none() {
        if let Some(release_group_id) = release
            .get("release-group")
            .and_then(|group| group.get("id"))
            .and_then(Value::as_str)
        {
            if let Some(genre) = fetch_genre(client, release_group_id)? {
                println!("   {} Género: {genre}", console::style("✓").green());
                edits.genre = Some(genre);
                changes += 1;
            }
        }
    }

    if !tags.has_art {
        if let Some(release_id) = release.get("id").and_then(Value::as_str) {
            match fetch_cover(client, release_id) {
                Ok(Some(cover)) => {
                    println!("   {} Carátula añadida", console::style("✓").green());
                    edits.cover = Some(cover);
                    changes += 1;
                }
                Ok(None) => println!(
                    "   {} sin carátula en CoverArt Archive",
                    console::style("✗").yellow()
                ),
                Err(error) => eprintln!(
                    "   {} CoverArt: {error:#}",
                    console::style("⚠️").yellow()
                ),
            }
        }
    }

    Ok(changes)
}

fn fetch_genre(client: &Client, release_group_id: &str) -> Result<Option<String>> {
    let url = format!(
        "{MUSICBRAINZ_BASE}/release-group/{release_group_id}?inc=tags&fmt=json"
    );
    let response = client
        .get(&url)
        .header("Accept", "application/json")
        .send()
        .context("falló la petición de género a MusicBrainz")?;
    if !response.status().is_success() {
        bail!("MusicBrainz respondió {}", response.status());
    }
    let value: Value = response.json().context("respuesta JSON inválida")?;
    thread::sleep(RATE_LIMIT_DELAY);

    let Some(tags) = value.get("tags").and_then(Value::as_array) else {
        return Ok(None);
    };

    let best = tags
        .iter()
        .filter_map(|tag| {
            let name = tag.get("name").and_then(Value::as_str)?.trim();
            if name.is_empty() {
                return None;
            }
            let count = tag.get("count").and_then(Value::as_u64).unwrap_or(0);
            Some((name, count))
        })
        .max_by_key(|(_, count)| *count)
        .map(|(name, _)| util::title_case(name));

    Ok(best)
}

fn fetch_cover(client: &Client, release_id: &str) -> Result<Option<Vec<u8>>> {
    let url = format!("{COVERART_BASE}/release/{release_id}/front");
    let response = client
        .get(&url)
        .header("Accept", "image/jpeg, image/png")
        .send()
        .context("falló la petición a CoverArt Archive")?;

    if !response.status().is_success() {
        return Ok(None);
    }

    let size = response.content_length().unwrap_or(0);
    if size > 20 * 1024 * 1024 {
        bail!("la carátula pesa más de 20 MB; se omite");
    }

    let bytes = response.bytes().context("no se pudo leer la carátula")?;
    Ok(Some(bytes.to_vec()))
}

fn parse_year(date: &str) -> Option<u32> {
    let year = date.get(0..4)?;
    if year.chars().all(|ch| ch.is_ascii_digit()) {
        year.parse().ok()
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_musicbrainz_dates() {
        assert_eq!(parse_year("1999-05-01"), Some(1999));
        assert_eq!(parse_year("1999"), Some(1999));
        assert_eq!(parse_year("abcd-01-01"), None);
        assert_eq!(parse_year("19"), None);
    }
}
