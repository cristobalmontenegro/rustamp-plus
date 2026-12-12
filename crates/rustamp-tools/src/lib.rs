//! Núcleo de las herramientas de RustAMP+.
//!
//! Port de la lógica de MusicManager al workspace de RustAMP+.
//! La interacción visual vive en `rustamp-ui`; este crate contiene la
//! lógica de negocio reutilizable por la CLI y por la interfaz gráfica.

pub mod analysis;
pub mod online;
pub mod audio;
pub mod cache;
pub mod cli;
pub mod commands;
pub mod config;
pub mod decode;
pub mod deps;
pub mod report;
pub mod tags;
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
    match command {
        Command::Menu => commands::menu::run(&ctx),
        Command::Rename => commands::rename::run(&ctx),
        Command::Organize { by } => commands::organize::run(&ctx, by),
        Command::Consolidate => commands::organize::consolidate(&ctx),
        Command::Complete => commands::complete::run(&ctx),
        Command::Dedupe { automatic, report } => match report {
            Some(path) => commands::dedupe::run_report(&ctx, &path),
            None => commands::dedupe::run(&ctx, automatic),
        },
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
