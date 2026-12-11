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

    /// Muestra lo que se haría sin tocar archivos.
    #[arg(long, global = true)]
    pub dry_run: bool,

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
    /// Renombra a "Artista - Título.mp3" leyendo etiquetas.
    Rename,
    /// Clasifica los MP3 en carpetas.
    Organize {
        #[arg(value_enum, default_value_t = OrganizeBy::Artist)]
        by: OrganizeBy,
    },
    /// Mueve todos los MP3 del árbol a la raíz y borra carpetas vacías.
    Consolidate,
    /// Completa metadatos con MusicBrainz y CoverArt Archive.
    Complete,
    /// Busca duplicados perceptuales con Chromaprint + AcoustID.
    Dedupe {
        /// Omite la comparación manual y salta los pares con diferencias.
        #[arg(long)]
        automatic: bool,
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
