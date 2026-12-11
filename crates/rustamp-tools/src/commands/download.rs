//! Descarga con `spotdl`.
//!
//! No se reimplementa la integración Spotify/YouTube: `spotdl` + `yt-dlp`
//! cambian con frecuencia y hacerlo nativo en Rust sería frágil. Aquí se
//! conserva el comportamiento del script original (reintento, errores y
//! reparación de archivos truncados) pero con manejo de procesos portable.

use anyhow::{Context, Result, bail};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::commands::Ctx;
use crate::config;
use crate::deps;
use crate::tags::Tags;
use crate::util;

const TRUNCATED_THRESHOLD: u64 = 100 * 1024;
const SPOTIFY_TRACK_PREFIX: &str = "https://open.spotify.com/track/";

pub fn run(_ctx: &Ctx, url: Option<String>, dir: Option<PathBuf>) -> Result<()> {
    deps::require("spotdl")?;

    let url = match url {
        Some(url) if !url.trim().is_empty() => url.trim().to_string(),
        _ => dialoguer::Input::<String>::new()
            .with_prompt("URL de Spotify (canción, álbum o playlist)")
            .interact_text()?,
    };

    if url.trim().is_empty() {
        bail!("la URL no puede estar vacía");
    }

    let credentials = config::load_credentials();
    if credentials.client_id.is_empty() {
        println!(
            "{}",
            console::style(
                "⚠️  No hay credenciales de Spotify configuradas; podrías sufrir Rate Limit (86400).\n\
                    Configúralas con: rustamp tools config"
            )
            .yellow()
        );
    }

    let download_dir = match dir {
        Some(dir) => dir,
        None => choose_download_dir()?,
    };
    config::ensure_dir(&download_dir)?;

    println!(
        "\n{} Descargando en {}",
        console::style("🎵").cyan(),
        download_dir.display()
    );

    let errors_path = temp_errors_path();
    let first_ok = run_spotdl(
        &download_dir,
        std::slice::from_ref(&url),
        &errors_path,
        false,
        4,
    )?;

    let mut failed = failed_track_urls(&errors_path);
    let mut remaining_errors = count_errors(&errors_path);

    if !failed.is_empty() {
        println!(
            "\n{} Reintentando {} canción(es) fallidas con 1 hilo...",
            console::style("↻").cyan(),
            failed.len()
        );
        let first_error_count = remaining_errors;
        fs::write(&errors_path, b"")?;
        let _ = run_spotdl(&download_dir, &failed, &errors_path, false, 1)?;
        remaining_errors = count_errors(&errors_path);
        let recovered = first_error_count.saturating_sub(remaining_errors);
        if recovered > 0 {
            println!(
                "{} {recovered} canción(es) recuperadas en el reintento.",
                console::style("✔").green()
            );
        }
        failed = failed_track_urls(&errors_path);
    }

    if !first_ok && failed.is_empty() {
        println!(
            "\n{} spotdl terminó con error. Si ves 'Rate Limit (86400)', configura tus credenciales.",
            console::style("⚠️").yellow()
        );
    } else if !failed.is_empty() {
        println!(
            "\n{} Descarga finalizada, pero {} canción(es) no se pudieron bajar:",
            console::style("⚠️").yellow(),
            failed.len()
        );
        for url in &failed {
            println!("   - {url}");
        }
        println!(
            "   Consejo: si los errores son de YouTube/yt-dlp, espera un poco y reintenta."
        );
    } else {
        println!("\n{} Descarga completada.", console::style("✔").green());
    }

    repair_truncated(&download_dir, &errors_path)?;
    let _ = fs::remove_file(&errors_path);

    Ok(())
}

fn choose_download_dir() -> Result<PathBuf> {
    let home = directories::UserDirs::new()
        .map(|dirs| dirs.home_dir().to_path_buf())
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    let default_dir = home.join("Music").join("SpotDL");
    let music_dir = home.join("Music");

    let items = [
        format!("Predeterminada ({})", default_dir.display()),
        format!("Carpeta de música del sistema ({})", music_dir.display()),
        "Carpeta personalizada".to_string(),
    ];
    let choice = dialoguer::Select::new()
        .with_prompt("Carpeta de descarga")
        .items(&items)
        .default(0)
        .interact()?;

    Ok(match choice {
        0 => default_dir,
        1 => music_dir,
        _ => {
            let input = dialoguer::Input::<String>::new()
                .with_prompt("Ruta completa de la carpeta")
                .interact_text()?;
            expand_tilde(input.trim())
        }
    })
}

fn expand_tilde(input: &str) -> PathBuf {
    if input == "~" {
        return directories::UserDirs::new()
            .map(|dirs| dirs.home_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from(input));
    }
    for prefix in ["~/", "~\\"] {
        if let Some(rest) = input.strip_prefix(prefix) {
            if let Some(dirs) = directories::UserDirs::new() {
                return dirs.home_dir().join(rest);
            }
        }
    }
    PathBuf::from(input)
}

fn run_spotdl(
    dir: &Path,
    urls: &[String],
    errors_path: &Path,
    overwrite: bool,
    threads: u8,
) -> Result<bool> {
    let mut command = Command::new("spotdl");
    command
        .current_dir(dir)
        .arg("download")
        .args(urls)
        .arg("--save-errors")
        .arg(errors_path)
        .arg("--threads")
        .arg(threads.to_string());

    if overwrite {
        command.arg("--overwrite").arg("force");
    }

    config::apply_spotify_env(&mut command);

    println!(
        "{} spotdl download {}",
        console::style("▶").dim(),
        urls.join(" ")
    );
    let status = command
        .status()
        .with_context(|| "no se pudo ejecutar spotdl")?;
    Ok(status.success())
}

fn temp_errors_path() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "rustamp-tools-spotdl-{}-{nanos}.txt",
        std::process::id()
    ))
}

fn count_errors(path: &Path) -> usize {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|line| !is_ignorable(line))
        .count()
}

fn failed_track_urls(path: &Path) -> Vec<String> {
    let contents = fs::read_to_string(path).unwrap_or_default();
    let mut urls = Vec::new();

    for line in contents.lines() {
        if is_ignorable(line) {
            continue;
        }
        let mut rest = line;
        while let Some(position) = rest.find(SPOTIFY_TRACK_PREFIX) {
            let after = &rest[position + SPOTIFY_TRACK_PREFIX.len()..];
            let id: String = after
                .chars()
                .take_while(|ch| ch.is_ascii_alphanumeric())
                .collect();
            if id.is_empty() {
                break;
            }
            urls.push(format!("{SPOTIFY_TRACK_PREFIX}{id}"));
            rest = &after[id.len()..];
        }
    }

    urls.sort();
    urls.dedup();
    urls
}

/// Las líneas que spotdl escribe con solo la fecha (`YYYY-MM-DD-HH-MM-SS`) no
/// son errores.
fn is_ignorable(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return true;
    }

    let parts: Vec<&str> = trimmed.split('-').collect();
    parts.len() == 6
        && parts[0].len() == 4
        && parts[0].chars().all(|ch| ch.is_ascii_digit())
        && parts[1..]
            .iter()
            .all(|part| part.len() == 2 && part.chars().all(|ch| ch.is_ascii_digit()))
}

fn repair_truncated(dir: &Path, errors_path: &Path) -> Result<()> {
    println!(
        "\n{}",
        console::style("---- Verificación de archivos cortados/truncados ----").cyan()
    );

    let mut repair_urls = Vec::new();
    let mut suspects = 0_usize;

    for path in util::collect_mp3s(dir, false) {
        let size = fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
        if size >= TRUNCATED_THRESHOLD {
            continue;
        }
        suspects += 1;
        let url = Tags::read(&path)
            .ok()
            .and_then(|tags| tags.audio_source_url);

        match url {
            Some(url) => {
                println!(
                    "   - {} ({}) → reparable",
                    path.file_name().unwrap_or_default().to_string_lossy(),
                    util::format_bytes(size)
                );
                repair_urls.push(url);
            }
            None => println!(
                "   - {} ({}) → sin URL de Spotify (no reparable)",
                path.file_name().unwrap_or_default().to_string_lossy(),
                util::format_bytes(size)
            ),
        }
    }

    if suspects == 0 {
        println!("   No se encontraron archivos sospechosos (menores a 100 KB).");
        return Ok(());
    }

    if repair_urls.is_empty() {
        println!(
            "{}",
            console::style(
                "   Los archivos sospechosos no tienen etiqueta WOAS; no se pueden reparar."
            )
            .yellow()
        );
        return Ok(());
    }

    println!(
        "\n{} Re-descargando {} archivo(s) cortado(s)...",
        console::style("↻").cyan(),
        repair_urls.len()
    );
    fs::write(errors_path, b"")?;
    let _ = run_spotdl(dir, &repair_urls, errors_path, true, 1)?;
    println!("{}", console::style("Reparación finalizada.").green());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_timestamp_only_lines() {
        assert!(is_ignorable(""));
        assert!(is_ignorable("   "));
        assert!(is_ignorable("2024-05-01-12-30-45"));
        assert!(!is_ignorable("2024-05-01-12-30-45 https://open.spotify.com/track/abc"));
        assert!(!is_ignorable("Some download error"));
    }

    #[test]
    fn extracts_and_deduplicates_track_urls() {
        let dir = std::env::temp_dir();
        let path = dir.join(format!(
            "mm-test-errors-{}-{}.txt",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::write(
            &path,
            "2024-05-01-12-30-45\n\
             error https://open.spotify.com/track/abc123?si=x\n\
             error https://open.spotify.com/track/abc123\n",
        )
        .unwrap();
        let urls = failed_track_urls(&path);
        let _ = fs::remove_file(&path);
        assert_eq!(urls, vec!["https://open.spotify.com/track/abc123"]);
    }
}

/// ¿Es un enlace que sabe bajar spotdl (Spotify o YouTube)?
pub fn is_download_url(url: &str) -> bool {
    let u = url.trim().to_ascii_lowercase();
    [
        "open.spotify.com/",
        "spotify:",
        "youtube.com/",
        "youtu.be/",
        "music.youtube.com/",
    ]
    .iter()
    .any(|p| u.contains(p))
}

/// Resultado de una descarga desde la interfaz gráfica.
pub struct GuiDownload {
    /// Archivos de audio nuevos en la carpeta.
    pub new_files: Vec<PathBuf>,
    /// Canciones que no se pudieron bajar.
    pub failed: usize,
}

/// Descarga sin consola (para la app): spotdl con su salida descartada,
/// reintento de los fallos con 1 hilo, cancelable con `ctx.progress`.
/// Devuelve los archivos nuevos para añadirlos a la lista.
pub fn run_gui(ctx: &Ctx, url: &str, dir: &Path) -> Result<GuiDownload> {
    deps::require("spotdl")?;
    config::ensure_dir(dir)?;
    let before: std::collections::HashSet<PathBuf> =
        util::collect_mp3s(dir, false).into_iter().collect();
    ctx.progress.stage("Descargando", 0);
    let errors_path = temp_errors_path();
    let _ = fs::write(&errors_path, b"");
    let ok = run_spotdl_quiet(ctx, dir, &[url.trim().to_string()], &errors_path, 4)?;
    let mut failed = failed_track_urls(&errors_path);
    if !failed.is_empty() {
        ctx.progress.stage("Reintentando", 0);
        fs::write(&errors_path, b"")?;
        let _ = run_spotdl_quiet(ctx, dir, &failed, &errors_path, 1)?;
        failed = failed_track_urls(&errors_path);
    }
    let _ = fs::remove_file(&errors_path);
    let mut new_files: Vec<PathBuf> = util::collect_mp3s(dir, false)
        .into_iter()
        .filter(|p| !before.contains(p))
        .collect();
    new_files.sort();
    if !ok && new_files.is_empty() {
        bail!("spotdl terminó con error (¿Rate Limit? configura credenciales de Spotify)");
    }
    Ok(GuiDownload {
        new_files,
        failed: failed.len(),
    })
}

fn run_spotdl_quiet(
    ctx: &Ctx,
    dir: &Path,
    urls: &[String],
    errors_path: &Path,
    threads: u8,
) -> Result<bool> {
    let mut command = Command::new("spotdl");
    command
        .current_dir(dir)
        .arg("download")
        .args(urls)
        .arg("--save-errors")
        .arg(errors_path)
        .arg("--threads")
        .arg(threads.to_string())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    config::apply_spotify_env(&mut command);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = command.spawn().context("no se pudo ejecutar spotdl")?;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status.success());
        }
        if ctx.progress.is_cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            let _ = fs::remove_file(errors_path);
            bail!("cancelado");
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

#[cfg(test)]
mod gui_tests {
    use super::is_download_url;

    #[test]
    fn detects_download_urls() {
        assert!(is_download_url("https://open.spotify.com/track/abc"));
        assert!(is_download_url("https://www.youtube.com/watch?v=x"));
        assert!(is_download_url("https://youtu.be/x"));
        assert!(!is_download_url("https://drive.google.com/drive/folders/x"));
        assert!(!is_download_url("https://example.com/song.mp3"));
    }
}
