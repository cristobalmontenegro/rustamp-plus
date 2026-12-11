//! Detección de dependencias externas.
//!
//! El port elimina `eyeD3`, `jq`, `curl` y `pyacoustid`. BPM, volumen (LUFS)
//! y huellas Chromaprint se calculan en Rust puro (antes `ffmpeg`, `bpm` y
//! `fpcalc`). Solo queda `spotdl`, opcional, para descargar de Spotify.

use std::env;
use std::path::Path;

pub struct Tool {
    pub name: &'static str,
    pub purpose: &'static str,
    pub install_hint: &'static str,
}

pub const TOOLS: &[Tool] = &[
    Tool {
        name: "spotdl",
        purpose: "Descargar canciones/playlists de Spotify",
        install_hint: "pipx install spotdl   (o: pip install --user spotdl)",
    },
];

pub fn command_exists(name: &str) -> bool {
    if name.contains(std::path::MAIN_SEPARATOR) {
        return Path::new(name).is_file();
    }

    let Some(path) = env::var_os("PATH") else {
        return false;
    };

    let extensions: Vec<String> = if cfg!(windows) {
        env::var("PATHEXT")
            .unwrap_or_else(|_| ".EXE;.CMD;.BAT;.COM".to_string())
            .split(';')
            .filter(|ext| !ext.is_empty())
            .map(|ext| ext.to_ascii_lowercase())
            .collect()
    } else {
        vec![String::new()]
    };

    env::split_paths(&path).any(|dir| {
        extensions.iter().any(|extension| {
            let candidate = if extension.is_empty() || name.to_ascii_lowercase().ends_with(extension)
            {
                dir.join(name)
            } else {
                dir.join(format!("{name}{extension}"))
            };
            candidate.is_file()
        })
    })
}

pub fn require(name: &str) -> anyhow::Result<()> {
    if command_exists(name) {
        return Ok(());
    }

    let hint = TOOLS
        .iter()
        .find(|tool| tool.name == name)
        .map(|tool| tool.install_hint)
        .unwrap_or("instálalo y vuelve a intentarlo");

    anyhow::bail!("falta la dependencia '{name}'. Instalación sugerida: {hint}")
}

pub fn print_report() {
    println!("\nDependencias externas\n");
    println!("{:<12} {:<8} {}", "Herramienta", "Estado", "Uso");
    println!("{}", "-".repeat(78));
    for tool in TOOLS {
        let present = command_exists(tool.name);
        let status = if present {
            console::style("✓").green().to_string()
        } else {
            console::style("✗").red().to_string()
        };
        println!("{:<12} {:<8} {}", tool.name, status, tool.purpose);
        if !present {
            println!("{:<21} └─ {}", "", tool.install_hint);
        }
    }

    println!(
        "\n{}",
        console::style(
            "El port en Rust ya no necesita eyeD3, jq, curl ni pyacoustid."
        )
        .dim()
    );
    println!(
        "{}",
        console::style(
            "Nota: spotdl es una aplicación Python; para descargar sigue haciendo falta Python 3."
        )
        .dim()
    );
}
