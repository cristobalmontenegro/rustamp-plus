//! Información online de una pista para la ventana Track Info: créditos,
//! fecha y géneros desde MusicBrainz, y la biografía del artista desde
//! Wikipedia (enlazada por MusicBrainz → Wikidata).
//!
//! - MusicBrainz pide como mucho 1 consulta por segundo y un User-Agent con
//!   el nombre de la aplicación: se respeta con un candado global.
//! - Todo se guarda en `online.json` (directorio de configuración): una pista
//!   ya consultada no vuelve a internet. Lo no encontrado se reintenta a los
//!   7 días; los errores de red no se guardan (sin conexión no pasa nada).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const USER_AGENT: &str = concat!(
    "RustAMP-Plus/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/cristobalmontenegro/rustamp-plus)"
);
const CACHE_VERSION: u32 = 3;
const RETRY_NOT_FOUND_SECS: u64 = 7 * 24 * 3600;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct OnlineInfo {
    pub version: u32,
    /// Momento de la consulta (segundos Unix).
    pub fetched_at: u64,
    /// `false` si MusicBrainz no conoce la grabación.
    pub found: bool,
    pub recording_url: Option<String>,
    pub release_date: Option<String>,
    pub release_title: Option<String>,
    pub label: Option<String>,
    /// (rol, nombres): "Composer", "Lyricist", "Writer", "Producer"…
    pub credits: Vec<(String, String)>,
    pub genres: Vec<String>,
    pub artist_name: Option<String>,
    pub artist_country: Option<String>,
    pub artist_active: Option<String>,
    pub artist_summary: Option<String>,
    pub wikipedia_url: Option<String>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn cache_path() -> Option<PathBuf> {
    crate::config::config_dir().ok().map(|d| d.join("online.json"))
}

fn cache_key(artist: &str, title: &str) -> String {
    format!("{}\u{1f}{}", artist.trim().to_lowercase(), title.trim().to_lowercase())
}

fn load_cache() -> HashMap<String, OnlineInfo> {
    cache_path()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save_cache(map: &HashMap<String, OnlineInfo>) {
    if let Some(p) = cache_path() {
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_vec(map) {
            let tmp = p.with_extension("json.tmp");
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(tmp, p);
            }
        }
    }
}

/// Lo guardado para esta pista, si sirve todavía.
pub fn cached(artist: &str, title: &str) -> Option<OnlineInfo> {
    let info = load_cache().remove(&cache_key(artist, title))?;
    let fresh = info.version == CACHE_VERSION
        && (info.found || now().saturating_sub(info.fetched_at) < RETRY_NOT_FOUND_SECS);
    fresh.then_some(info)
}

/// Consulta internet (o la caché). Bloquea: llamar desde un hilo aparte.
pub fn fetch(artist: &str, title: &str) -> Result<OnlineInfo> {
    if let Some(info) = cached(artist, title) {
        return Ok(info);
    }
    crate::init_tls();
    let client = Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(15))
        .build()?;
    let info = lookup(&client, artist, title)?;
    let mut map = load_cache();
    map.insert(cache_key(artist, title), info.clone());
    save_cache(&map);
    Ok(info)
}

static MB_LAST: Mutex<Option<Instant>> = Mutex::new(None);

/// GET a MusicBrainz respetando 1 consulta por segundo.
fn mb_get(client: &Client, url: &str) -> Result<Value> {
    {
        let mut last = MB_LAST.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = *last {
            let wait = Duration::from_millis(1100).saturating_sub(t.elapsed());
            if !wait.is_zero() {
                std::thread::sleep(wait);
            }
        }
        *last = Some(Instant::now());
    }
    get_json(client, url)
}

fn get_json(client: &Client, url: &str) -> Result<Value> {
    let resp = client.get(url).send().with_context(|| format!("GET {url}"))?;
    let status = resp.status();
    if !status.is_success() {
        anyhow::bail!("HTTP {status} en {url}");
    }
    Ok(resp.json()?)
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).filter(|t| !t.is_empty()).map(str::to_string)
}

/// Quita comillas y caracteres especiales de Lucene de la búsqueda.
fn lucene(text: &str) -> String {
    text.chars()
        .map(|c| if "+-&|!(){}[]^\"~*?:\\/".contains(c) { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn lookup(client: &Client, artist: &str, title: &str) -> Result<OnlineInfo> {
    let mut info = OnlineInfo { version: CACHE_VERSION, fetched_at: now(), ..Default::default() };
    let query = format!("recording:\"{}\" AND artist:\"{}\"", lucene(title), lucene(artist));
    let url = format!(
        "https://musicbrainz.org/ws/2/recording?query={}&limit=5&fmt=json",
        urlencoding::encode(&query)
    );
    let found = mb_get(client, &url)?;
    let recordings = found.get("recordings").and_then(Value::as_array).cloned().unwrap_or_default();
    // Candidatas con buena puntuación, de la más antigua (la original) a la más
    // nueva. Se mira el detalle de hasta 3 hasta encontrar créditos.
    let mut candidates: Vec<&Value> = recordings
        .iter()
        .filter(|r| r.get("score").and_then(Value::as_u64).unwrap_or(0) >= 85)
        .collect();
    candidates.sort_by_key(|r| s(r, "first-release-date").unwrap_or_else(|| "9999".into()));
    let Some(first) = candidates.first() else {
        return Ok(info);
    };
    info.found = true;
    info.release_date = s(first, "first-release-date");
    let mut rec = (*first).clone();
    for cand in candidates.iter().take(3) {
        let Some(rec_id) = s(cand, "id") else { continue };
        let Ok(detail) = mb_get(
            client,
            &format!(
                "https://musicbrainz.org/ws/2/recording/{rec_id}?inc=artist-credits+artist-rels+work-rels+work-level-rels+genres+releases+release-groups&fmt=json"
            ),
        ) else {
            break;
        };
        let credits = credits_of(&detail);
        let has = !credits.is_empty();
        if info.recording_url.is_none() || has {
            info.recording_url = Some(format!("https://musicbrainz.org/recording/{rec_id}"));
            rec = detail;
            info.credits = credits;
        }
        if has {
            break;
        }
    }

    let mut genres: Vec<(u64, String)> = rec
        .get("genres")
        .and_then(Value::as_array)
        .map(|g| g.iter().filter_map(|x| Some((x.get("count")?.as_u64()?, s(x, "name")?))).collect())
        .unwrap_or_default();

    // Disco original: el oficial más antiguo que sea álbum, single o EP
    // (sin recopilatorios, directos ni programas de radio).
    if let Some(releases) = rec.get("releases").and_then(Value::as_array) {
        let clean = |r: &&Value| {
            let official = s(r, "status").map_or(true, |st| st == "Official");
            let rg = r.get("release-group");
            let primary_ok = rg
                .and_then(|g| s(g, "primary-type"))
                .map_or(true, |t| matches!(t.as_str(), "Album" | "Single" | "EP"));
            let no_secondary = rg
                .and_then(|g| g.get("secondary-types"))
                .and_then(Value::as_array)
                .map_or(true, |v| v.is_empty());
            official && primary_ok && no_secondary
        };
        let by_date = |r: &&Value| s(r, "date").unwrap_or_else(|| "9999".into());
        // Si solo hay recopilatorios no se muestra el título (sería engañoso).
        if let Some(first) = releases.iter().filter(clean).min_by_key(by_date) {
            info.release_title = s(first, "title");
            if info.release_date.is_none() {
                info.release_date = s(first, "date");
            }
        }
    }

    // Artista principal → país, años, géneros y Wikipedia.
    let artist_id = rec
        .get("artist-credit")
        .and_then(Value::as_array)
        .and_then(|c| c.first())
        .and_then(|c| c.get("artist"))
        .and_then(|a| s(a, "id"));
    if let Some(aid) = artist_id {
        if let Ok(a) = mb_get(
            client,
            &format!("https://musicbrainz.org/ws/2/artist/{aid}?inc=url-rels+genres&fmt=json"),
        ) {
            info.artist_name = s(&a, "name");
            info.artist_country = a.get("area").and_then(|x| s(x, "name")).or_else(|| s(&a, "country"));
            let span = a.get("life-span");
            let begin = span.and_then(|x| s(x, "begin")).map(|d| d.chars().take(4).collect::<String>());
            let end = span.and_then(|x| s(x, "end")).map(|d| d.chars().take(4).collect::<String>());
            info.artist_active = match (begin, end) {
                (Some(b), Some(e)) => Some(format!("{b}–{e}")),
                (Some(b), None) => Some(format!("since {b}")),
                _ => None,
            };
            if genres.is_empty() {
                genres = a
                    .get("genres")
                    .and_then(Value::as_array)
                    .map(|g| g.iter().filter_map(|x| Some((x.get("count")?.as_u64()?, s(x, "name")?))).collect())
                    .unwrap_or_default();
            }
            let urls: Vec<(String, String)> = rels(&a)
                .iter()
                .filter_map(|r| Some((s(r, "type")?, r.get("url").and_then(|u| s(u, "resource"))?)))
                .collect();
            let wiki_title = urls
                .iter()
                .find(|(t, _)| t == "wikidata")
                .and_then(|(_, u)| u.rsplit('/').next().map(str::to_string))
                .and_then(|qid| wikidata_title(client, &qid))
                .or_else(|| {
                    urls.iter().find(|(t, _)| t == "wikipedia").and_then(|(_, u)| {
                        let (host, title) = u.split_once("/wiki/")?;
                        let lang = host.split("//").nth(1)?.split('.').next()?.to_string();
                        Some((lang, title.to_string()))
                    })
                });
            if let Some((lang, title)) = wiki_title {
                if let Some((summary, page)) = wikipedia_summary(client, &lang, &title) {
                    info.artist_summary = Some(summary);
                    info.wikipedia_url = Some(page);
                }
            }
        }
    }
    genres.sort_by(|a, b| b.0.cmp(&a.0));
    info.genres = genres.into_iter().take(5).map(|(_, g)| g).collect();
    Ok(info)
}

fn rels(v: &Value) -> Vec<Value> {
    v.get("relations").and_then(Value::as_array).cloned().unwrap_or_default()
}

/// Compositores, letristas, productores… de la grabación y de su obra.
fn credits_of(rec: &Value) -> Vec<(String, String)> {
    let mut credits: Vec<(String, Vec<String>)> = Vec::new();
    let mut add = |role: &str, name: String| {
        let role = match role {
            "composer" => "Composer",
            "lyricist" => "Lyricist",
            "writer" => "Writer",
            "producer" => "Producer",
            "arranger" => "Arranger",
            "conductor" => "Conductor",
            "mix" => "Mix",
            "engineer" => "Engineer",
            _ => return,
        };
        match credits.iter_mut().find(|(r, _)| r == role) {
            Some((_, names)) if !names.contains(&name) => names.push(name),
            Some(_) => {}
            None => credits.push((role.to_string(), vec![name])),
        }
    };
    for rel in rels(rec) {
        let ty = s(&rel, "type").unwrap_or_default();
        if let Some(name) = rel.get("artist").and_then(|a| s(a, "name")) {
            add(&ty, name);
        }
        if let Some(work) = rel.get("work") {
            for wrel in rels(work) {
                let wty = s(&wrel, "type").unwrap_or_default();
                if let Some(name) = wrel.get("artist").and_then(|a| s(a, "name")) {
                    add(&wty, name);
                }
            }
        }
    }
    credits.into_iter().map(|(r, n)| (r, n.join(", "))).collect()
}

/// Wikidata → título del artículo (inglés, o español si no hay).
fn wikidata_title(client: &Client, qid: &str) -> Option<(String, String)> {
    if !qid.starts_with('Q') {
        return None;
    }
    let v = get_json(
        client,
        &format!("https://www.wikidata.org/wiki/Special:EntityData/{qid}.json"),
    )
    .ok()?;
    let links = v.get("entities")?.get(qid)?.get("sitelinks")?;
    for (site, lang) in [("enwiki", "en"), ("eswiki", "es")] {
        if let Some(t) = links.get(site).and_then(|l| s(l, "title")) {
            return Some((lang.to_string(), t));
        }
    }
    None
}

/// Resumen de Wikipedia (primer párrafo) y enlace al artículo.
fn wikipedia_summary(client: &Client, lang: &str, title: &str) -> Option<(String, String)> {
    let title = title.replace(' ', "_");
    let url = format!(
        "https://{lang}.wikipedia.org/api/rest_v1/page/summary/{}",
        urlencoding::encode(&urlencoding::decode(&title).map(|t| t.into_owned()).unwrap_or(title.clone()))
    );
    let v = get_json(client, &url).ok()?;
    if s(&v, "type").as_deref() == Some("disambiguation") {
        return None;
    }
    let extract = s(&v, "extract")?;
    let page = v
        .get("content_urls")
        .and_then(|c| c.get("desktop"))
        .and_then(|d| s(d, "page"))
        .unwrap_or_else(|| format!("https://{lang}.wikipedia.org/wiki/{title}"));
    Some((extract, page))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lucene_strips_specials() {
        assert_eq!(lucene("AC/DC: \"Back\" (Live)"), "AC DC Back Live");
    }

    #[test]
    fn key_is_case_insensitive() {
        assert_eq!(cache_key("Adele ", "Hello"), cache_key("adele", "HELLO"));
    }
}
