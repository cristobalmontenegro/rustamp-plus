//! Renombrador: `Artista - Título.mp3` a partir de las etiquetas.

use anyhow::{Context, Result};
use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use crate::commands::Ctx;
use crate::tags::Tags;
use crate::util;

#[derive(Debug, Default)]
struct Summary {
    renamed: usize,
    already: usize,
    skipped: usize,
    errors: usize,
}

pub fn run(ctx: &Ctx) -> Result<()> {
    let files = ctx.mp3s();
    if files.is_empty() {
        println!(
            "No se encontraron archivos .mp3 en {}",
            ctx.root.display()
        );
        return Ok(());
    }

    let prompt = format!("¿Renombrar {} archivo(s) con sus etiquetas?", files.len());
    if !ctx.confirm(&prompt)? {
        println!("Cancelado.");
        return Ok(());
    }

    let mut summary = Summary::default();
    let mut planned = HashSet::new();
    ctx.progress.stage("Renombrar", files.len());
    for path in files {
        ctx.progress.check()?;
        ctx.progress.inc();
        match rename_one(&path, ctx, &mut planned) {
            Ok(Outcome::Renamed) => summary.renamed += 1,
            Ok(Outcome::AlreadyCorrect) => summary.already += 1,
            Ok(Outcome::Skipped(reason)) => {
                println!(
                    "   {} {}: {reason}",
                    console::style("✗").red(),
                    path.display()
                );
                summary.skipped += 1;
            }
            Err(error) => {
                eprintln!(
                    "   {} {}: {error:#}",
                    console::style("✗").red(),
                    path.display()
                );
                summary.errors += 1;
            }
        }
    }

    println!("\n{}", console::style("Renombrado finalizado").green().bold());
    println!("   Renombrados: {}", summary.renamed);
    println!("   Ya correctos: {}", summary.already);
    println!("   Omitidos:    {}", summary.skipped);
    println!("   Errores:     {}", summary.errors);
    if ctx.dry_run {
        println!(
            "   {} (modo simulación: no se modificó ningún archivo)",
            console::style("dry-run").yellow()
        );
    }
    Ok(())
}

#[derive(Debug)]
enum Outcome {
    Renamed,
    AlreadyCorrect,
    Skipped(&'static str),
}

fn rename_one(path: &Path, ctx: &Ctx, planned: &mut HashSet<PathBuf>) -> Result<Outcome> {
    let tags = Tags::read(path)?;
    let (Some(artist), Some(title)) = (tags.artist.as_deref(), tags.title.as_deref()) else {
        return Ok(Outcome::Skipped("faltan Artista o Título"));
    };

    let stem = format!(
        "{} - {}",
        util::sanitize_component(artist),
        util::sanitize_component(title)
    );
    // ".mp3" son 4 bytes; dejamos margen para el sufijo `_2` de colisiones.
    let stem = util::truncate_bytes(&stem, 235);
    let new_name = format!("{stem}.mp3");
    let destination = path.with_file_name(&new_name);
    let current_name = path
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or_default();

    if current_name == new_name {
        println!(
            "   {} {} ya está correcto",
            console::style("✓").green(),
            current_name
        );
        return Ok(Outcome::AlreadyCorrect);
    }

    let case_only = current_name.eq_ignore_ascii_case(&new_name);
    if (destination.exists() && !case_only) || planned.contains(&destination) {
        return Ok(Outcome::Skipped("el destino ya existe"));
    }
    planned.insert(destination.clone());

    println!(
        "   {} {} {} {}",
        console::style("→").cyan(),
        current_name,
        console::style("→").dim(),
        new_name
    );

    if ctx.dry_run {
        return Ok(Outcome::Renamed);
    }

    if case_only && destination.exists() {
        // En sistemas de archivos que no distinguen mayúsculas, hay que pasar
        // por un nombre temporal para que el cambio de caja se aplique.
        let temp = temp_path(path);
        fs::rename(path, &temp)
            .with_context(|| format!("no se pudo renombrar {}", path.display()))?;
        fs::rename(&temp, &destination)
            .with_context(|| format!("no se pudo renombrar {}", temp.display()))?;
    } else {
        fs::rename(path, &destination)
            .with_context(|| format!("no se pudo renombrar {}", path.display()))?;
    }

    Ok(Outcome::Renamed)
}

fn temp_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or("track");
    path.with_file_name(format!(".mm-rename-{}-{name}.tmp", std::process::id()))
}
