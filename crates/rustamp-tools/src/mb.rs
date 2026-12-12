//! Acceso común a MusicBrainz para todo el programa (Track Info, Completar
//! etiquetas, Duplicados):
//!
//! - User-Agent con nombre, versión y contacto, como pide MusicBrainz.
//! - Un solo límite global de 1 consulta por segundo, compartido por todos.
//! - 503/429 y fallos de red se reintentan con espera creciente (+ azar) y
//!   respetando `Retry-After`.
//! - Los errores se explican en palabras, sin el texto HTTP crudo.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use reqwest::StatusCode;
use reqwest::blocking::Client;
use serde_json::Value;

/// User-Agent que exige MusicBrainz: aplicación/versión ( contacto ).
pub const USER_AGENT: &str = concat!(
    "RustAMP-Plus/",
    env!("CARGO_PKG_VERSION"),
    " ( https://github.com/cristobalmontenegro/rustamp-plus )"
);

/// Intentos totales ante 503/429/red.
const ATTEMPTS: u32 = 4;

static LAST: Mutex<Option<Instant>> = Mutex::new(None);
/// Tras agotar los reintentos por 503/429, no volver a llamar durante un rato.
static BUSY_UNTIL: Mutex<Option<Instant>> = Mutex::new(None);
const BUSY_COOLDOWN: Duration = Duration::from_secs(30);

/// Espera lo necesario para no pasar de 1 consulta por segundo (global).
pub fn throttle() {
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = *last {
        let wait = Duration::from_millis(1100).saturating_sub(t.elapsed());
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
    }
    *last = Some(Instant::now());
}

/// Error explicado de MusicBrainz.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MbError {
    /// 503/429 tras todos los reintentos.
    Busy,
    /// Sin conexión, DNS, tiempo agotado.
    Offline,
    /// Otro código HTTP (404 se trata aparte por quien llama).
    Http(u16),
    /// Respuesta que no es JSON.
    BadData,
}

impl std::fmt::Display for MbError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MbError::Busy => write!(f, "MusicBrainz está ocupado ahora mismo (se reintentó varias veces). Prueba en unos minutos."),
            MbError::Offline => write!(f, "Sin conexión con MusicBrainz (revisa internet)."),
            MbError::Http(c) => write!(f, "MusicBrainz respondió con un error ({c})."),
            MbError::BadData => write!(f, "MusicBrainz devolvió una respuesta que no se entiende."),
        }
    }
}

impl std::error::Error for MbError {}

/// Cliente con el User-Agent correcto.
pub fn client() -> anyhow::Result<Client> {
    crate::init_tls();
    Ok(Client::builder().user_agent(USER_AGENT).timeout(Duration::from_secs(20)).build()?)
}

/// Espera antes del intento `n` (0, 1, 2…): 1 s, 2 s, 4 s… con ±25 % de azar.
pub fn backoff(n: u32, retry_after: Option<Duration>) -> Duration {
    let base = Duration::from_millis(1000u64 << n.min(5));
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let jitter = 0.75 + (nanos % 1000) as f64 / 2000.0; // 0.75..1.25
    let wait = base.mul_f64(jitter);
    match retry_after {
        Some(r) => r.max(wait).min(Duration::from_secs(60)),
        None => wait,
    }
}

/// GET JSON con límite global y reintentos. `Ok(None)` si es 404.
pub fn get_json(client: &Client, url: &str) -> Result<Option<Value>, MbError> {
    if BUSY_UNTIL.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| Instant::now() < t) {
        return Err(MbError::Busy);
    }
    let r = get_json_inner(client, url);
    if r == Err(MbError::Busy) {
        *BUSY_UNTIL.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now() + BUSY_COOLDOWN);
    }
    r
}

fn get_json_inner(client: &Client, url: &str) -> Result<Option<Value>, MbError> {
    let mut last_err = MbError::Offline;
    for attempt in 0..ATTEMPTS {
        throttle();
        let resp = client.get(url).header("Accept", "application/json").send();
        match resp {
            Ok(r) => {
                let status = r.status();
                if status == StatusCode::NOT_FOUND {
                    return Ok(None);
                }
                if status.is_success() {
                    return r.json::<Value>().map(Some).map_err(|_| MbError::BadData);
                }
                if status == StatusCode::SERVICE_UNAVAILABLE || status == StatusCode::TOO_MANY_REQUESTS {
                    let ra = r
                        .headers()
                        .get(reqwest::header::RETRY_AFTER)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| v.trim().parse::<u64>().ok())
                        .map(Duration::from_secs);
                    last_err = MbError::Busy;
                    if attempt + 1 < ATTEMPTS {
                        std::thread::sleep(backoff(attempt, ra));
                    }
                    continue;
                }
                if status.is_server_error() {
                    last_err = MbError::Http(status.as_u16());
                    if attempt + 1 < ATTEMPTS {
                        std::thread::sleep(backoff(attempt, None));
                    }
                    continue;
                }
                return Err(MbError::Http(status.as_u16()));
            }
            Err(_) => {
                last_err = MbError::Offline;
                if attempt + 1 < ATTEMPTS {
                    std::thread::sleep(backoff(attempt, None));
                }
            }
        }
    }
    Err(last_err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_agent_has_app_version_and_contact() {
        assert!(USER_AGENT.starts_with("RustAMP-Plus/"));
        assert!(USER_AGENT.contains("( https://github.com/"));
    }

    #[test]
    fn backoff_grows_and_honors_retry_after() {
        let a = backoff(0, None);
        let c = backoff(2, None);
        assert!(a >= Duration::from_millis(750) && a <= Duration::from_millis(1250));
        assert!(c >= Duration::from_millis(3000) && c <= Duration::from_millis(5000));
        assert!(backoff(0, Some(Duration::from_secs(7))) >= Duration::from_secs(7));
        assert!(backoff(0, Some(Duration::from_secs(600))) <= Duration::from_secs(60));
    }
}
