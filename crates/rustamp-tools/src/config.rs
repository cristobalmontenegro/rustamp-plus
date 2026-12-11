//! Configuración persistente y credenciales.
//!
//! Las credenciales de Spotify se guardan en el directorio de configuración
//! del sistema (no en el directorio de trabajo) y se inyectan como variables de
//! entorno al proceso de `spotdl`.

use anyhow::{Context, Result};
use directories::{ProjectDirs, UserDirs};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const DEFAULT_REDIRECT_URI: &str = "http://localhost:8888/callback";
const DEFAULT_ACOUSTID_KEY: &str = "cSpUJKpD";
const DEFAULT_MUSICBRAINZ_UA: &str = "rustamp-tools/0.1.0 (https://github.com/cristobalmontenegro)";

/// Versión del esquema de `ui.json`. Al subirla, un archivo antiguo (sin el
/// campo `version` o con una anterior) se reescribe en el siguiente arranque
/// para incorporar los campos nuevos con sus valores por defecto.
pub const SETTINGS_VERSION: u32 = 5;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Credentials {
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
    #[serde(default = "default_redirect_uri")]
    pub redirect_uri: String,
    #[serde(default)]
    pub acoustid_api_key: Option<String>,
    #[serde(default)]
    pub musicbrainz_user_agent: Option<String>,
}

impl Default for Credentials {
    fn default() -> Self {
        Self {
            client_id: String::new(),
            client_secret: String::new(),
            redirect_uri: default_redirect_uri(),
            acoustid_api_key: None,
            musicbrainz_user_agent: None,
        }
    }
}

fn default_redirect_uri() -> String {
    DEFAULT_REDIRECT_URI.to_string()
}

pub fn config_dir() -> Result<PathBuf> {
    let dirs = ProjectDirs::from("", "", "rustamp-tools")
        .context("no se pudo determinar el directorio de configuración del usuario")?;
    let dir = dirs.config_dir().to_path_buf();
    fs::create_dir_all(&dir)
        .with_context(|| format!("no se pudo crear {}", dir.display()))?;
    Ok(dir)
}

pub fn credentials_path() -> Result<PathBuf> {
    Ok(config_dir()?.join("credentials.json"))
}

pub fn load_credentials() -> Credentials {
    let Ok(path) = credentials_path() else {
        return Credentials::default();
    };
    let Ok(contents) = fs::read_to_string(&path) else {
        return Credentials::default();
    };
    serde_json::from_str(&contents).unwrap_or_else(|error| {
        eprintln!("⚠️  No se pudo leer {}: {error}", path.display());
        Credentials::default()
    })
}

pub fn save_credentials(credentials: &Credentials) -> Result<PathBuf> {
    let path = credentials_path()?;
    let contents = serde_json::to_string_pretty(credentials)?;
    fs::write(&path, contents)
        .with_context(|| format!("no se pudo escribir {}", path.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))
            .with_context(|| format!("no se pudieron ajustar los permisos de {}", path.display()))?;
    }

    Ok(path)
}

pub fn apply_spotify_env(command: &mut Command) {
    let credentials = load_credentials();
    if !credentials.client_id.is_empty() {
        command.env("SPOTIPY_CLIENT_ID", &credentials.client_id);
    }
    if !credentials.client_secret.is_empty() {
        command.env("SPOTIPY_CLIENT_SECRET", &credentials.client_secret);
    }
    command.env(
        "SPOTIPY_REDIRECT_URI",
        if credentials.redirect_uri.trim().is_empty() {
            DEFAULT_REDIRECT_URI
        } else {
            credentials.redirect_uri.as_str()
        },
    );
}

pub fn acoustid_api_key() -> String {
    std::env::var("ACOUSTID_API_KEY")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| {
            load_credentials()
                .acoustid_api_key
                .filter(|value| !value.trim().is_empty())
        })
        .unwrap_or_else(|| DEFAULT_ACOUSTID_KEY.to_string())
}

pub fn musicbrainz_user_agent() -> String {
    std::env::var("MUSICBRAINZ_USER_AGENT")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| {
            load_credentials()
                .musicbrainz_user_agent
                .filter(|value| !value.trim().is_empty())
        })
        .unwrap_or_else(|| DEFAULT_MUSICBRAINZ_UA.to_string())
}

/// Preferencias de la interfaz gráfica. Se guardan en `ui.json` dentro del
/// directorio de configuración del sistema para que la app recuerde la última
/// carpeta, las secciones visibles y los ajustes del reproductor al reabrir.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuiSettings {
    /// Versión del esquema; los archivos antiguos se migran al reabrir.
    #[serde(default)]
    pub version: u32,
    /// Última carpeta abierta. Si ya no existe, la GUI arranca en el directorio actual.
    #[serde(default)]
    pub root: Option<String>,
    #[serde(default)]
    pub recursive: bool,
    #[serde(default = "default_true")]
    pub dry_run: bool,
    #[serde(default)]
    pub library_filter: String,
    #[serde(default = "default_track_sort")]
    pub track_sort: String,
    #[serde(default)]
    pub track_sort_desc: bool,

    #[serde(default = "default_true")]
    pub show_library: bool,
    #[serde(default = "default_true")]
    pub show_metadata: bool,
    #[serde(default = "default_true")]
    pub show_downloads: bool,
    #[serde(default = "default_true")]
    pub show_player: bool,
    #[serde(default = "default_true")]
    pub show_log: bool,

    #[serde(default = "default_volume")]
    pub volume: u8,
    #[serde(default = "default_speed")]
    pub speed: f64,
    #[serde(default)]
    pub shuffle: bool,
    #[serde(default)]
    pub normalize: bool,
    /// Si es `true`, la normalización usa el volumen de la pista anterior
    /// como referencia en vez del objetivo fijo.
    #[serde(default)]
    pub normalize_previous: bool,
    /// Si es `true`, la referencia es la media de volumen de la biblioteca.
    #[serde(default)]
    pub normalize_average: bool,
    #[serde(default = "default_target_lufs")]
    pub target_lufs: f64,
    #[serde(default)]
    pub crossfade: bool,
    #[serde(default = "default_crossfade_secs")]
    pub crossfade_secs: f64,
    #[serde(default)]
    pub sync_bpm: bool,
    #[serde(default)]
    pub sync_reference_bpm: Option<u32>,
    #[serde(default)]
    pub sync_seconds: f64,

    #[serde(default = "default_window_width")]
    pub window_width: f32,
    #[serde(default = "default_window_height")]
    pub window_height: f32,
    /// Zoom de la interfaz (1.0 = normal). Escala toda la app de golpe.
    #[serde(default = "default_zoom")]
    pub ui_zoom: f32,
    /// Mostrar el espectrograma bajo el reproductor.
    #[serde(default)]
    pub show_spectrogram: bool,
    /// Vista del espectrograma: `espectro` (frecuencia), `estereo` (canales
    /// separados) u `onda` (osciloscopio).
    #[serde(default = "default_spectrogram_view")]
    pub spectrogram_view: String,
}

fn default_true() -> bool {
    true
}

fn default_track_sort() -> String {
    "artist".to_string()
}

fn default_volume() -> u8 {
    80
}

fn default_speed() -> f64 {
    1.0
}

fn default_zoom() -> f32 {
    1.0
}

fn default_spectrogram_view() -> String {
    "espectro".to_string()
}

fn default_target_lufs() -> f64 {
    -14.0
}

fn default_crossfade_secs() -> f64 {
    10.0
}

fn default_window_width() -> f32 {
    1280.0
}

fn default_window_height() -> f32 {
    800.0
}

impl Default for GuiSettings {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            root: None,
            recursive: false,
            dry_run: true,
            library_filter: String::new(),
            track_sort: default_track_sort(),
            track_sort_desc: false,
            show_library: true,
            show_metadata: true,
            show_downloads: true,
            show_player: true,
            show_log: true,
            volume: default_volume(),
            speed: default_speed(),
            shuffle: false,
            normalize: false,
            normalize_previous: false,
            normalize_average: false,
            target_lufs: default_target_lufs(),
            crossfade: false,
            crossfade_secs: default_crossfade_secs(),
            sync_bpm: false,
            sync_reference_bpm: None,
            sync_seconds: 0.0,
            window_width: default_window_width(),
            window_height: default_window_height(),
            ui_zoom: default_zoom(),
            show_spectrogram: false,
            spectrogram_view: default_spectrogram_view(),
        }
    }
}

pub fn ui_settings_path() -> Result<PathBuf> {
    Ok(config_dir()?.join("ui.json"))
}

/// Lee `ui.json`. Si no existe o está dañado se devuelven los valores por
/// defecto: la app nunca debe fallar por culpa de las preferencias.
pub fn load_ui_settings() -> GuiSettings {
    let Ok(path) = ui_settings_path() else {
        return GuiSettings::default();
    };
    let Ok(contents) = fs::read_to_string(&path) else {
        return GuiSettings::default();
    };
    serde_json::from_str(&contents).unwrap_or_else(|error| {
        eprintln!("⚠️  No se pudo leer {}: {error}", path.display());
        GuiSettings::default()
    })
}

pub fn save_ui_settings(settings: &GuiSettings) -> Result<PathBuf> {
    let path = ui_settings_path()?;
    let contents = serde_json::to_string_pretty(settings)?;
    fs::write(&path, contents)
        .with_context(|| format!("no se pudo escribir {}", path.display()))?;
    Ok(path)
}

fn home_dir() -> Option<PathBuf> {
    UserDirs::new().map(|dirs| dirs.home_dir().to_path_buf())
}

pub fn spotdl_config_path() -> Option<PathBuf> {
    home_dir().map(|home| home.join(".spotdl").join("config.json"))
}

pub fn spotify_cache_path() -> Option<PathBuf> {
    home_dir().map(|home| home.join(".spotdl").join(".spotipy"))
}

/// Actualiza el `config.json` de spotdl si ya existe, preservando el resto de
/// claves. Si no existe, spotdl usará las variables de entorno.
pub fn update_spotdl_config(credentials: &Credentials) -> Result<Option<PathBuf>> {
    let Some(path) = spotdl_config_path() else {
        return Ok(None);
    };
    if !path.exists() {
        return Ok(None);
    }

    let contents = fs::read_to_string(&path)
        .with_context(|| format!("no se pudo leer {}", path.display()))?;
    let mut config: serde_json::Value = serde_json::from_str(&contents)
        .with_context(|| format!("{} no contiene JSON válido", path.display()))?;

    let Some(object) = config.as_object_mut() else {
        anyhow::bail!("{} no contiene un objeto JSON", path.display());
    };

    object.insert(
        "client_id".into(),
        serde_json::Value::String(credentials.client_id.clone()),
    );
    object.insert(
        "client_secret".into(),
        serde_json::Value::String(credentials.client_secret.clone()),
    );

    fs::write(&path, serde_json::to_string_pretty(&config)?)
        .with_context(|| format!("no se pudo escribir {}", path.display()))?;
    Ok(Some(path))
}

pub fn clear_spotify_cache() -> Result<bool> {
    let Some(path) = spotify_cache_path() else {
        return Ok(false);
    };
    if !path.exists() {
        return Ok(false);
    }
    if path.is_dir() {
        fs::remove_dir_all(&path)
            .with_context(|| format!("no se pudo borrar {}", path.display()))?;
    } else {
        fs::remove_file(&path)
            .with_context(|| format!("no se pudo borrar {}", path.display()))?;
    }
    Ok(true)
}

pub fn ensure_dir(path: &Path) -> Result<()> {
    fs::create_dir_all(path)
        .with_context(|| format!("no se pudo crear {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gui_settings_tolerate_old_files() {
        // Un `ui.json` antiguo o incompleto no debe romper el arranque: los
        // campos que falten toman su valor por defecto.
        let settings: GuiSettings =
            serde_json::from_str(r#"{"root":"/música"}"#).expect("JSON parcial");
        assert_eq!(settings.root.as_deref(), Some("/música"));
        assert_eq!(settings.version, 0);
        assert!(settings.dry_run);
        assert!(settings.show_player);
        assert_eq!(settings.volume, 80);
        assert_eq!(settings.track_sort, "artist");
        assert_eq!(settings.target_lufs, -14.0);
        assert_eq!(settings.window_width, 1280.0);
    }

    #[test]
    fn gui_settings_roundtrip_through_json() {
        let settings = GuiSettings {
            root: Some("/música".into()),
            recursive: true,
            volume: 55,
            crossfade: true,
            track_sort: "bpm".into(),
            ..GuiSettings::default()
        };
        let json = serde_json::to_string(&settings).expect("serializar");
        let back: GuiSettings = serde_json::from_str(&json).expect("deserializar");
        assert_eq!(back.root.as_deref(), Some("/música"));
        assert!(back.recursive);
        assert_eq!(back.volume, 55);
        assert!(back.crossfade);
        assert_eq!(back.track_sort, "bpm");
    }

    #[test]
    fn gui_settings_serialize_version_and_new_fields() {
        // Un archivo reescrito debe incluir la versión y los campos añadidos,
        // aunque el valor sea el de por defecto: así una actualización de la
        // app deja el `ui.json` completo y verificable.
        assert_eq!(GuiSettings::default().version, SETTINGS_VERSION);
        let json = serde_json::to_string(&GuiSettings::default()).expect("serializar");
        assert!(json.contains("\"version\""));
        assert!(json.contains("\"normalize_previous\""));
        assert!(json.contains("\"normalize_average\""));
        assert!(json.contains("\"ui_zoom\""));
        assert!(json.contains("\"show_spectrogram\""));
        assert!(json.contains("\"spectrogram_view\""));
    }
}
