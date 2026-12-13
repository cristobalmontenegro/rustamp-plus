//! Núcleo de las herramientas de RustAMP+.
//!
//! Port de la lógica de MusicManager al workspace de RustAMP+.
//! La interacción visual vive en `rustamp-ui`; este crate contiene la
//! lógica de negocio reutilizable por la CLI y por la interfaz gráfica.

pub mod analysis;
pub mod online;
pub mod audio;
pub mod beats;
pub mod cache;
pub mod cli;
pub mod commands;
pub mod config;
pub mod convert;
pub mod decode;
pub mod deps;
pub mod report;
pub mod tags;
pub mod tagfields;
pub mod plan;
pub mod loudness;
pub mod mb;
pub mod lyrics;
pub mod scrobble;
pub mod util;

use anyhow::{Context, Result};
use clap::Parser;
use std::path::PathBuf;

use cli::{Cli, Command};
use commands::Ctx;

/// Instala el proveedor criptográfico de rustls usado por `reqwest`.
pub fn init_tls() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

/// Punto de entrada del CLI: lee los argumentos del proceso.
pub fn run_cli() -> Result<()> {
    run_cli_from(std::env::args_os())
}

/// Punto de entrada del CLI con argumentos explícitos.
pub fn run_cli_from<I, T>(args: I) -> Result<()>
where
    I: IntoIterator<Item = T>,
    T: Into<std::ffi::OsString> + Clone,
{
    let cli = Cli::parse_from(args);
    run_with_cli(cli)
}

/// Ejecuta una invocación ya parseada.
pub fn run_with_cli(cli: Cli) -> Result<()> {
    let root = resolve_root(cli.path)?;
    let ctx = Ctx {
        root,
        dry_run: cli.dry_run,
        yes: cli.yes,
        recursive: cli.recursive,
        progress: Default::default(),
    };

    let command = cli.command.unwrap_or(Command::Menu);
    let cli = CliFlags { apply: cli.apply };
    match command {
        Command::Menu => commands::menu::run(&ctx),
        Command::Rename => run_planned(&ctx, plan::ToolKind::Rename, base_options(&ctx), cli.apply),
        Command::Organize { by } => {
            let mut o = base_options(&ctx);
            o.organize = organize_mode(by)?;
            run_planned(&ctx, plan::ToolKind::Organize, o, cli.apply)
        }
        Command::Consolidate { remove_empty } => {
            let mut o = base_options(&ctx);
            o.remove_empty_dirs = remove_empty;
            run_planned(&ctx, plan::ToolKind::Consolidate, o, cli.apply)
        }
        Command::Complete => run_planned(&ctx, plan::ToolKind::Complete, base_options(&ctx), cli.apply),
        Command::Dedupe { online, damaged, report } => match report {
            Some(path) => commands::dedupe::run_report(&ctx, &path),
            None => {
                let mut o = base_options(&ctx);
                o.dedupe_online = online;
                o.dedupe_damaged = damaged;
                run_planned(&ctx, plan::ToolKind::Dedupe, o, cli.apply)
            }
        },
        Command::History => {
            let dir = plan::history_dir()?;
            let list = plan::load_history(&dir);
            if list.is_empty() {
                println!("No hay ejecuciones guardadas.");
            }
            for j in list {
                println!("{}  {}  ({})", j.id, j.title(), j.root.display());
            }
            Ok(())
        }
        Command::Undo { id } => {
            let dir = plan::history_dir()?;
            if !ctx.confirm(&format!("¿Deshacer la ejecución {id}?"))? {
                println!("Cancelado.");
                return Ok(());
            }
            let s = plan::undo(&dir, &id, &Default::default(), &mut |line| println!("   {line}"))?;
            println!("Deshechos: {}  ·  No se pudieron deshacer: {}", s.done, s.errors);
            Ok(())
        }
        Command::Download { url, dir } => {
            let dir = dir.map(|dir| {
                if dir.is_absolute() {
                    dir
                } else {
                    ctx.root.join(dir)
                }
            });
            commands::download::run(&ctx, url, dir)
        }
        Command::Config => commands::config::run(&ctx),
        Command::Deps => {
            deps::print_report();
            Ok(())
        }
    }
}

/// Comprueba que la ruta exista y la convierte en absoluta sin el prefijo
/// `\\\\?\\` de Windows.
pub fn validate_root(path: &std::path::Path) -> Result<PathBuf> {
    let absolute = std::path::absolute(path)
        .with_context(|| format!("el directorio no existe o no es accesible: {}", path.display()))?;

    if !absolute.is_dir() {
        anyhow::bail!("{} no es un directorio", absolute.display());
    }

    Ok(absolute)
}

fn resolve_root(path: Option<PathBuf>) -> Result<PathBuf> {
    let path = match path {
        Some(path) => path,
        None => std::env::current_dir().context("no se pudo obtener el directorio actual")?,
    };
    validate_root(&path)
}

struct CliFlags {
    apply: bool,
}

fn base_options(ctx: &Ctx) -> plan::ToolOptions {
    plan::ToolOptions { recursive: ctx.recursive, ..plan::ToolOptions::default() }
}

fn organize_mode(by: cli::OrganizeBy) -> Result<plan::OrganizeMode> {
    Ok(match by {
        cli::OrganizeBy::Artist => plan::OrganizeMode::Artist,
        cli::OrganizeBy::Album => plan::OrganizeMode::ArtistAlbum,
        cli::OrganizeBy::Genre => plan::OrganizeMode::Genre,
        cli::OrganizeBy::Decade => plan::OrganizeMode::Decade,
        cli::OrganizeBy::Bpm => anyhow::bail!("organizar por BPM ya no está disponible"),
    })
}

/// Planifica, muestra la lista de cambios y, solo con `--apply` (y
/// confirmación salvo `-y`), los aplica con registro para deshacer.
pub fn run_planned(ctx: &Ctx, tool: plan::ToolKind, options: plan::ToolOptions, apply: bool) -> Result<()> {
    println!("{}", console::style(tool.label()).bold());
    println!("   {}", tool.summary());
    if tool == plan::ToolKind::Organize {
        println!("   Patrón: {}", options.organize.pattern());
    }
    let progress = commands::Progress::default();
    let p = plan::plan(tool, &ctx.root, &options, &progress)?;
    println!("\nArchivos revisados: {}", p.scanned);
    for c in &p.changes {
        let w = c.warning.as_deref().map(|w| format!("  ⚠ {w}")).unwrap_or_default();
        println!("   {:<10} {}  →  {}{}", c.action.verb(), c.before, c.after, w);
    }
    for (file, why) in &p.skipped {
        println!("   {:<10} {}  ({})", "Omitido", file, why);
    }
    let totals = plan::totals(&p);
    if p.changes.is_empty() {
        println!("\nNo hay nada que cambiar.");
        return Ok(());
    }
    println!(
        "\nTotal: {} cambio(s) [{}], {} omitido(s).",
        p.changes.len(),
        totals.iter().map(|(k, n)| format!("{k}: {n}")).collect::<Vec<_>>().join(", "),
        p.skipped.len()
    );
    if !apply {
        println!("{}", console::style("Simulación: no se modificó nada. Añade --apply para aplicar.").yellow());
        return Ok(());
    }
    if !ctx.confirm(&format!("¿Aplicar {} cambio(s)?", p.selected()))? {
        println!("Cancelado.");
        return Ok(());
    }
    let dir = plan::history_dir()?;
    let s = plan::apply(&p, &dir, &progress, &mut |line| println!("   {line}"))?;
    println!(
        "\nHechos: {} · Errores: {} · Para deshacer: rustamp tools undo {}",
        s.done,
        s.errors,
        s.journal_id.unwrap_or_default()
    );
    Ok(())
}
