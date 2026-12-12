//! Definición de la interfaz de línea de comandos.

use clap::{Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(
    name = "rustamp tools",
    bin_name = "rustamp tools",
    version,
    about = "Gestor de biblioteca musical para RustAMP+: renombrar, organizar, etiquetar, deduplicar y descargar",
    long_about = None
)]
pub struct Cli {
    /// Directorio de trabajo (por defecto, el actual).
    #[arg(short, long, global = true, value_name = "DIR")]
    pub path: Option<PathBuf>,

    /// Solo muestra lo que se haría (es lo predeterminado: no toca archivos).
    #[arg(long, global = true)]
    pub dry_run: bool,

    /// Aplica los cambios mostrados (pide confirmación salvo con -y).
    /// Cada cambio queda en el historial y se puede deshacer con `undo`.
    #[arg(long, global = true, conflicts_with = "dry_run")]
    pub apply: bool,

    /// Incluye también los MP3 de las subcarpetas.
    #[arg(short = 'r', long, global = true)]
    pub recursive: bool,

    /// No pedir confirmación (pensado para scripts).
    #[arg(short = 'y', long, global = true)]
    pub yes: bool,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Menú interactivo (por defecto).
    Menu,
    /// Renombra a "Artista - Título.ext" leyendo etiquetas.
    Rename,
    /// Clasifica los MP3 en carpetas.
    Organize {
        #[arg(value_enum, default_value_t = OrganizeBy::Artist)]
        by: OrganizeBy,
    },
    /// Mueve todos los archivos del árbol a la carpeta elegida.
    Consolidate {
        /// Borra también las carpetas que queden vacías.
        #[arg(long)]
        remove_empty: bool,
    },
    /// Completa metadatos con MusicBrainz y CoverArt Archive.
    Complete,
    /// Busca duplicados (copias exactas y huella acústica) y aparta las copias.
    Dedupe {
        /// Consulta también AcoustID (internet).
        #[arg(long)]
        online: bool,
        /// Aparta también los archivos ilegibles a danados/.
        #[arg(long)]
        damaged: bool,
        /// Escribe un informe JSON sin mover archivos, para revisarlo en la GUI.
        #[arg(long, value_name = "ARCHIVO")]
        report: Option<PathBuf>,
    },
    /// Descarga una canción, álbum o playlist usando spotdl.
    Download {
        /// URL de Spotify. Si se omite, se pregunta.
        url: Option<String>,
        /// Carpeta de destino.
        #[arg(short, long)]
        dir: Option<PathBuf>,
    },
    /// Configura las credenciales de Spotify.
    Config,
    /// Comprueba las dependencias externas.
    Deps,
    /// Lista las ejecuciones guardadas (para deshacer).
    History,
    /// Deshace una ejecución del historial (por su id, ver `history`).
    Undo { id: String },
}

#[derive(ValueEnum, Clone, Copy, Debug, Eq, PartialEq)]
pub enum OrganizeBy {
    Decade,
    Genre,
    Bpm,
    Artist,
    Album,
}

impl OrganizeBy {
    /// Valor aceptado por `rustamp tools organize`.
    pub fn as_arg(self) -> &'static str {
        match self {
            Self::Decade => "decade",
            Self::Genre => "genre",
            Self::Bpm => "bpm",
            Self::Artist => "artist",
            Self::Album => "album",
        }
    }

    /// Etiqueta para la interfaz gráfica.
    pub fn label_es(self) -> &'static str {
        match self {
            Self::Decade => "Década",
            Self::Genre => "Género",
            Self::Bpm => "BPM",
            Self::Artist => "Artista",
            Self::Album => "Álbum",
        }
    }

    pub const ALL: [Self; 5] = [
        Self::Artist,
        Self::Album,
        Self::Decade,
        Self::Genre,
        Self::Bpm,
    ];
}
