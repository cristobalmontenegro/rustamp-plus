//! Organizador: clasifica en carpetas por década, género, BPM, artista o álbum,
//! y consolida todos los MP3 en la raíz.

use anyhow::Result;
use std::fs;
use std::path::Path;
use walkdir::WalkDir;

use crate::cli::OrganizeBy;
use crate::commands::Ctx;
use crate::tags::Tags;
use crate::util;

#[derive(Debug, Default)]
struct Summary {
    moved: usize,
    already: usize,
    skipped: usize,
    errors: usize,
    removed_dirs: usize,
}

#[derive(Debug)]
enum OrganizeOutcome {
    Moved(String),
    Already(String),
    MissingTag,
}

pub fn run(ctx: &Ctx, by: OrganizeBy) -> Result<()> {
    let files = ctx.mp3s();
    if files.is_empty() {
        println!(
            "No se encontraron archivos .mp3 en {}",
            ctx.root.display()
        );
        return Ok(());
    }

    let label = match by {
        OrganizeBy::Decade => "década",
        OrganizeBy::Genre => "género",
        OrganizeBy::Bpm => "BPM",
        OrganizeBy::Artist => "artista",
        OrganizeBy::Album => "álbum",
    };
    if !ctx.confirm(&format!("¿Clasificar {} archivo(s) por {label}?", files.len()))? {
        println!("Cancelado.");
        return Ok(());
    }

    let mut summary = Summary::default();
    ctx.progress.stage("Organizar", files.len());
    for path in files {
        ctx.progress.check()?;
        ctx.progress.inc();
        match organize_one(&path, ctx, by) {
            Ok(OrganizeOutcome::Moved(folder)) => {
                if ctx.dry_run {
                    println!(
                        "   {} {} → {}",
                        console::style("·").cyan(),
                        ctx.relative(&path),
                        folder
                    );
                } else {
                    println!(
                        "   {} {} → {}",
                        console::style("→").green(),
                        ctx.relative(&path),
                        folder
                    );
                }
                summary.moved += 1;
            }
            Ok(OrganizeOutcome::Already(folder)) => {
                println!(
                    "   {} {} ya está en {}",
                    console::style("✓").green(),
                    ctx.relative(&path),
                    folder
                );
                summary.already += 1;
            }
            Ok(OrganizeOutcome::MissingTag) => {
                println!(
                    "   {} {}: no tiene la etiqueta necesaria",
                    console::style("✗").yellow(),
                    ctx.relative(&path)
                );
                summary.skipped += 1;
            }
            Err(error) => {
                eprintln!(
                    "   {} {}: {error:#}",
                    console::style("✗").red(),
                    ctx.relative(&path)
                );
                summary.errors += 1;
            }
        }
    }

    print_summary("Organización finalizada", &summary, ctx.dry_run);
    Ok(())
}

fn organize_one(path: &Path, ctx: &Ctx, by: OrganizeBy) -> Result<OrganizeOutcome> {
    let tags = Tags::read(path)?;
    let Some(folder) = folder_for(&tags, by) else {
        return Ok(OrganizeOutcome::MissingTag);
    };
    let folder = util::sanitize_component(&folder);
    let directory = ctx.root.join(&folder);

    // Con el modo recursivo es habitual que el archivo ya esté en la carpeta
    // destino. No lo moved ni lo dupliquemos como `nombre_2.mp3`.
    if path.parent() == Some(directory.as_path()) {
        return Ok(OrganizeOutcome::Already(folder));
    }

    if !ctx.dry_run {
        util::move_to_dir(path, &directory)?;
    }

    Ok(OrganizeOutcome::Moved(folder))
}

fn folder_for(tags: &Tags, by: OrganizeBy) -> Option<String> {
    match by {
        OrganizeBy::Decade => tags
            .year
            .filter(|year| (1000..=9999).contains(year))
            .map(|year| format!("{}s", (year / 10) * 10)),
        OrganizeBy::Genre => tags
            .genre
            .as_deref()
            .map(|genre| util::title_case(genre.trim())),
        OrganizeBy::Bpm => tags.bpm.filter(|bpm| *bpm > 0.0).map(|bpm| {
            let start = (bpm.round() as u32 / 10) * 10;
            format!("BPM {start}-{}", start + 9)
        }),
        OrganizeBy::Artist => tags.artist.clone(),
        OrganizeBy::Album => tags.album.clone(),
    }
}

pub fn consolidate(ctx: &Ctx) -> Result<()> {
    let files = util::collect_mp3s(&ctx.root, true);
    let nested: Vec<_> = files
        .into_iter()
        .filter(|path| path.parent() != Some(ctx.root.as_path()))
        .collect();

    let prompt = format!(
        "¿Mover {} archivo(s) de subcarpetas a la raíz y borrar carpetas vacías?",
        nested.len()
    );
    if !ctx.confirm(&prompt)? {
        println!("Cancelado.");
        return Ok(());
    }

    let mut summary = Summary::default();
    ctx.progress.stage("Consolidar", nested.len());
    for path in nested {
        ctx.progress.check()?;
        ctx.progress.inc();
        if ctx.dry_run {
            println!(
                "   {} {} → {}",
                console::style("·").cyan(),
                ctx.relative(&path),
                ctx.root.display()
            );
            summary.moved += 1;
            continue;
        }

        match util::move_to_dir(&path, &ctx.root) {
            Ok(destination) => {
                println!(
                    "   {} {} → {}",
                    console::style("→").green(),
                    ctx.relative(&path),
                    destination.file_name().unwrap_or_default().to_string_lossy()
                );
                summary.moved += 1;
            }
            Err(error) => {
                eprintln!(
                    "   {} {}: {error:#}",
                    console::style("✗").red(),
                    ctx.relative(&path)
                );
                summary.errors += 1;
            }
        }
    }

    if !ctx.dry_run {
        summary.removed_dirs = remove_empty_dirs(&ctx.root);
    }

    print_summary("Consolidación finalizada", &summary, ctx.dry_run);
    if !ctx.dry_run {
        println!("   Carpetas vacías eliminadas: {}", summary.removed_dirs);
    }
    Ok(())
}

fn remove_empty_dirs(root: &Path) -> usize {
    let mut removed = 0;
    // `contents_first` asegura procesar hijas antes que sus padres.
    for entry in WalkDir::new(root)
        .min_depth(1)
        .contents_first(true)
        .into_iter()
        .filter_map(|entry| entry.ok())
    {
        if entry.file_type().is_dir() && fs::remove_dir(entry.path()).is_ok() {
            println!(
                "   {} carpeta vacía eliminada: {}",
                console::style("✓").red(),
                entry.path().strip_prefix(root).unwrap_or(entry.path()).display()
            );
            removed += 1;
        }
    }
    removed
}

fn print_summary(title: &str, summary: &Summary, dry_run: bool) {
    println!("\n{}", console::style(title).green().bold());
    println!("   Archivos movidos:  {}", summary.moved);
    println!("   Ya en su sitio:    {}", summary.already);
    println!("   Archivos omitidos: {}", summary.skipped);
    println!("   Errores:           {}", summary.errors);
    if dry_run {
        println!(
            "   {} (modo simulación: no se modificó ningún archivo)",
            console::style("dry-run").yellow()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags_with(year: Option<u32>, bpm: Option<f64>, genre: Option<&str>) -> Tags {
        Tags {
            year,
            bpm,
            genre: genre.map(str::to_string),
            ..Tags::default()
        }
    }

    #[test]
    fn decade_groups_by_ten() {
        assert_eq!(
            folder_for(&tags_with(Some(1987), None, None), OrganizeBy::Decade),
            Some("1980s".to_string())
        );
        assert_eq!(
            folder_for(&tags_with(Some(2001), None, None), OrganizeBy::Decade),
            Some("2000s".to_string())
        );
    }

    #[test]
    fn bpm_groups_into_ranges_of_ten() {
        assert_eq!(
            folder_for(&tags_with(None, Some(124.6), None), OrganizeBy::Bpm),
            Some("BPM 120-129".to_string())
        );
    }

    #[test]
    fn genre_is_title_cased() {
        assert_eq!(
            folder_for(&tags_with(None, None, Some("rock alternativo")), OrganizeBy::Genre),
            Some("Rock Alternativo".to_string())
        );
    }
}
