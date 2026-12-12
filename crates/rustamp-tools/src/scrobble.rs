//! Scrobbling a ListenBrainz y Last.fm.
//!
//! Reglas (las mismas para los dos servicios):
//! - Apagado por defecto: si un servicio está apagado no se le envía nada,
//!   ni siquiera "escuchando ahora", y no se encola nada para él.
//! - Solo pistas de más de 30 s, con artista y título; cuentan al pasar la
//!   mitad o 4 minutos (lo decide `rustamp_core::stats::counts_as_play`).
//! - Cola en disco: lo que no se pudo enviar (sin red, servicio caído) se
//!   reintenta en lotes, con espera creciente (1 min … 30 min).
//! - Si el servicio rechaza la cuenta (token o sesión inválidos), la cola se
//!   guarda y no se reintenta hasta volver a conectar.
//!
//! Last.fm necesita una API key y su secreto de la aplicación: se leen al
//! compilar (`LASTFM_API_KEY`, `LASTFM_API_SECRET`). Sin ellos Last.fm queda
//! "no disponible en esta compilación". De cada usuario solo se guarda la
//! clave de sesión (nunca su contraseña).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;

pub const LISTENBRAINZ_API: &str = "https://api.listenbrainz.org";
pub const LASTFM_API: &str = "https://ws.audioscrobbler.com/2.0/";
pub const LASTFM_AUTH: &str = "https://www.last.fm/api/auth/";
/// Página donde cada usuario copia su token de ListenBrainz.
pub const LISTENBRAINZ_TOKEN_PAGE: &str = "https://listenbrainz.org/settings/";

const LB_BATCH: usize = 100;
const LF_BATCH: usize = 50;
const RETRY_MIN: Duration = Duration::from_secs(60);
const RETRY_MAX: Duration = Duration::from_secs(30 * 60);

/// API key y secreto de Last.fm de esta compilación (si los hay).
pub fn lastfm_keys() -> Option<(String, String)> {
    let key = option_env!("LASTFM_API_KEY").unwrap_or("").trim();
    let secret = option_env!("LASTFM_API_SECRET").unwrap_or("").trim();
    (!key.is_empty() && !secret.is_empty()).then(|| (key.to_string(), secret.to_string()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Service {
    ListenBrainz,
    LastFm,
}

impl Service {
    pub fn name(self) -> &'static str {
        match self {
            Service::ListenBrainz => "ListenBrainz",
            Service::LastFm => "Last.fm",
        }
    }
}

/// Lo que se envía de cada pista.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    pub artist: String,
    pub title: String,
    pub album: Option<String>,
    pub duration_s: u32,
}

impl Track {
    /// Más de 30 s y con artista y título.
    pub fn eligible(&self) -> bool {
        self.duration_s > 30 && !self.artist.trim().is_empty() && !self.title.trim().is_empty()
    }
    pub fn display(&self) -> String {
        format!("{} - {}", self.artist, self.title)
    }
}

/// Datos de un archivo para enviar: etiquetas o, si faltan, el nombre
/// "Artista - Título". `None` si no hay forma de saber artista y título.
pub fn track_from_file(path: &Path, duration_ms: Option<u64>) -> Option<Track> {
    use lofty::prelude::*;
    let tags = crate::tags::Tags::read(path).ok();
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let (fa, ft) = match stem.split_once(" - ") {
        Some((a, t)) => (a.trim().to_string(), t.trim().to_string()),
        None => (String::new(), String::new()),
    };
    let artist = tags.as_ref().and_then(|t| t.artist.clone()).filter(|a| !a.trim().is_empty()).unwrap_or(fa);
    let title = tags.as_ref().and_then(|t| t.title.clone()).filter(|t| !t.trim().is_empty()).unwrap_or(ft);
    let album = tags.as_ref().and_then(|t| t.album.clone()).filter(|a| !a.trim().is_empty());
    let duration_s = lofty::read_from_path(path)
        .ok()
        .map(|f| f.properties().duration().as_secs())
        .filter(|d| *d > 0)
        .or(duration_ms.map(|ms| ms / 1000))
        .unwrap_or(0) as u32;
    let t = Track { artist, title, album, duration_s };
    (!t.artist.trim().is_empty() && !t.title.trim().is_empty()).then_some(t)
}

/// Una escucha: la pista y cuándo empezó (segundos Unix).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listen {
    pub track: Track,
    pub at: u64,
}

/// Cuentas y preferencias (archivo `scrobble.json`, solo legible por el usuario).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Accounts {
    pub lb_enabled: bool,
    pub lb_token: Option<String>,
    pub lb_user: Option<String>,
    pub lf_enabled: bool,
    pub lf_session: Option<String>,
    pub lf_user: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Queue {
    lb: Vec<Listen>,
    lf: Vec<Listen>,
}

/// Estado para mostrar en Settings.
#[derive(Debug, Clone, Default)]
pub struct Status {
    pub lb_enabled: bool,
    pub lb_user: Option<String>,
    pub lb_queue: usize,
    pub lb_error: Option<String>,
    pub lf_available: bool,
    pub lf_enabled: bool,
    pub lf_user: Option<String>,
    pub lf_queue: usize,
    pub lf_error: Option<String>,
    /// Esperando que el usuario autorice en el navegador.
    pub lf_waiting: bool,
    /// Último envío correcto: "Artista - Título".
    pub last_ok: Option<String>,
    /// Trabajando (validando, conectando).
    pub busy: bool,
    /// Mensaje para la barra de estado (se consume con `take_message`).
    pub message: Option<String>,
    /// URL para abrir en el navegador (se consume con `take_open_url`).
    pub open_url: Option<String>,
    /// Cambia cada vez que cambia algo (para redibujar).
    pub generation: u64,
}

// ---------------------------------------------------------------- HTTP

pub struct Resp {
    pub status: u16,
    pub body: String,
}

/// HTTP mínimo (real o simulado en las pruebas). Un `Err` es un fallo de red.
pub trait Http: Send {
    fn get(&self, url: &str, auth: Option<&str>) -> Result<Resp>;
    fn post_json(&self, url: &str, auth: Option<&str>, body: &str) -> Result<Resp>;
    fn post_form(&self, url: &str, form: &[(String, String)]) -> Result<Resp>;
}

pub struct RealHttp(reqwest::blocking::Client);

impl RealHttp {
    pub fn new() -> Result<Self> {
        Ok(Self(
            reqwest::blocking::Client::builder()
                .user_agent(crate::mb::USER_AGENT)
                .timeout(Duration::from_secs(20))
                .build()?,
        ))
    }
    fn finish(r: reqwest::blocking::Response) -> Result<Resp> {
        let status = r.status().as_u16();
        Ok(Resp { status, body: r.text().unwrap_or_default() })
    }
}

impl Http for RealHttp {
    fn get(&self, url: &str, auth: Option<&str>) -> Result<Resp> {
        let mut rq = self.0.get(url);
        if let Some(a) = auth {
            rq = rq.header("Authorization", a);
        }
        Self::finish(rq.send()?)
    }
    fn post_json(&self, url: &str, auth: Option<&str>, body: &str) -> Result<Resp> {
        let mut rq = self.0.post(url).header("Content-Type", "application/json").body(body.to_string());
        if let Some(a) = auth {
            rq = rq.header("Authorization", a);
        }
        Self::finish(rq.send()?)
    }
    fn post_form(&self, url: &str, form: &[(String, String)]) -> Result<Resp> {
        Self::finish(self.0.post(url).form(form).send()?)
    }
}

/// Resultado de un envío.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sent {
    Ok,
    /// Fallo pasajero (red, servicio caído, límite): reintentar más tarde.
    Retry(String),
    /// La cuenta ya no vale: hay que volver a conectar.
    Auth(String),
    /// El servicio rechazó estos datos: no reintentar.
    Rejected(String),
}

// ---------------------------------------------------------------- ListenBrainz

fn lb_payload(listen: &Listen, with_time: bool) -> serde_json::Value {
    let t = &listen.track;
    let mut meta = json!({
        "artist_name": t.artist,
        "track_name": t.title,
        "additional_info": {
            "duration_ms": t.duration_s as u64 * 1000,
            "media_player": "RustAMP+",
            "submission_client": "RustAMP+",
            "submission_client_version": env!("CARGO_PKG_VERSION"),
        }
    });
    if let Some(a) = t.album.as_ref().filter(|a| !a.trim().is_empty()) {
        meta["release_name"] = json!(a);
    }
    if with_time {
        json!({ "listened_at": listen.at, "track_metadata": meta })
    } else {
        json!({ "track_metadata": meta })
    }
}

fn lb_status(r: &Resp) -> Sent {
    let msg = || {
        serde_json::from_str::<serde_json::Value>(&r.body)
            .ok()
            .and_then(|v| v["error"].as_str().map(str::to_string))
            .unwrap_or_else(|| format!("HTTP {}", r.status))
    };
    match r.status {
        200..=299 => Sent::Ok,
        401 | 403 => Sent::Auth(msg()),
        400 => Sent::Rejected(msg()),
        _ => Sent::Retry(msg()),
    }
}

/// Comprueba un token y devuelve el usuario.
pub fn lb_validate(http: &dyn Http, base: &str, token: &str) -> Result<std::result::Result<String, String>> {
    let r = http.get(&format!("{base}/1/validate-token"), Some(&format!("Token {token}")))?;
    let v: serde_json::Value = serde_json::from_str(&r.body).unwrap_or_default();
    if r.status == 200 && v["valid"].as_bool() == Some(true) {
        Ok(Ok(v["user_name"].as_str().unwrap_or("?").to_string()))
    } else if r.status == 200 || r.status == 401 || r.status == 400 {
        Ok(Err("ListenBrainz did not accept this token".into()))
    } else {
        anyhow::bail!("ListenBrainz answered HTTP {}", r.status)
    }
}

pub fn lb_submit(http: &dyn Http, base: &str, token: &str, listens: &[Listen]) -> Sent {
    let kind = if listens.len() == 1 { "single" } else { "import" };
    let body = json!({
        "listen_type": kind,
        "payload": listens.iter().map(|l| lb_payload(l, true)).collect::<Vec<_>>(),
    });
    match http.post_json(&format!("{base}/1/submit-listens"), Some(&format!("Token {token}")), &body.to_string()) {
        Ok(r) => lb_status(&r),
        Err(_) => Sent::Retry("no connection".into()),
    }
}

pub fn lb_now_playing(http: &dyn Http, base: &str, token: &str, track: &Track) -> Sent {
    let l = Listen { track: track.clone(), at: 0 };
    let body = json!({ "listen_type": "playing_now", "payload": [lb_payload(&l, false)] });
    match http.post_json(&format!("{base}/1/submit-listens"), Some(&format!("Token {token}")), &body.to_string()) {
        Ok(r) => lb_status(&r),
        Err(_) => Sent::Retry("no connection".into()),
    }
}

// ---------------------------------------------------------------- Last.fm

/// Firma de la API de Last.fm: md5 de los parámetros ordenados (nombre y
/// valor seguidos, sin `format`) más el secreto.
pub fn lastfm_sign(params: &BTreeMap<String, String>, secret: &str) -> String {
    let mut s = String::new();
    for (k, v) in params {
        if k == "format" || k == "callback" {
            continue;
        }
        s.push_str(k);
        s.push_str(v);
    }
    s.push_str(secret);
    format!("{:x}", md5::compute(s.as_bytes()))
}

pub struct LastFm<'a> {
    pub http: &'a dyn Http,
    pub base: &'a str,
    pub key: &'a str,
    pub secret: &'a str,
}

impl LastFm<'_> {
    /// Llamada firmada. `Ok(Ok(json))`, `Ok(Err(Sent))` si Last.fm respondió
    /// con error, `Err` si no hubo conexión.
    fn call(&self, method: &str, extra: BTreeMap<String, String>) -> Result<std::result::Result<serde_json::Value, Sent>> {
        let mut p = extra;
        p.insert("method".into(), method.into());
        p.insert("api_key".into(), self.key.into());
        let sig = lastfm_sign(&p, self.secret);
        p.insert("api_sig".into(), sig);
        p.insert("format".into(), "json".into());
        let form: Vec<(String, String)> = p.into_iter().collect();
        let r = self.http.post_form(self.base, &form)?;
        let v: serde_json::Value = serde_json::from_str(&r.body).unwrap_or_default();
        if let Some(code) = v["error"].as_i64() {
            let msg = v["message"].as_str().unwrap_or("error").to_string();
            return Ok(Err(match code {
                // 4 auth, 9 sesión inválida, 10 key inválida, 14 token sin autorizar, 26 key suspendida
                4 | 9 | 10 | 14 | 26 => Sent::Auth(msg),
                // 8 fallo del servicio, 11 fuera de servicio, 16 temporal, 29 límite
                8 | 11 | 16 | 29 => Sent::Retry(msg),
                _ => Sent::Rejected(msg),
            }));
        }
        if !(200..300).contains(&r.status) {
            return Ok(Err(Sent::Retry(format!("HTTP {}", r.status))));
        }
        Ok(Ok(v))
    }

    pub fn get_token(&self) -> Result<String> {
        match self.call("auth.getToken", BTreeMap::new())? {
            Ok(v) => v["token"].as_str().map(str::to_string).context("Last.fm did not send a token"),
            Err(e) => anyhow::bail!("Last.fm: {e:?}"),
        }
    }

    pub fn auth_url(&self, token: &str) -> String {
        format!("{LASTFM_AUTH}?api_key={}&token={}", self.key, token)
    }

    /// `Ok(None)`: el usuario todavía no autorizó.
    pub fn get_session(&self, token: &str) -> Result<Option<(String, String)>> {
        let mut p = BTreeMap::new();
        p.insert("token".to_string(), token.to_string());
        match self.call("auth.getSession", p)? {
            Ok(v) => {
                let key = v["session"]["key"].as_str().context("Last.fm did not send a session")?;
                let name = v["session"]["name"].as_str().unwrap_or("?");
                Ok(Some((key.to_string(), name.to_string())))
            }
            Err(Sent::Auth(_)) => Ok(None),
            Err(e) => anyhow::bail!("Last.fm: {e:?}"),
        }
    }

    pub fn scrobble(&self, session: &str, listens: &[Listen]) -> Sent {
        let mut p = BTreeMap::new();
        p.insert("sk".to_string(), session.to_string());
        for (i, l) in listens.iter().enumerate() {
            p.insert(format!("artist[{i}]"), l.track.artist.clone());
            p.insert(format!("track[{i}]"), l.track.title.clone());
            p.insert(format!("timestamp[{i}]"), l.at.to_string());
            p.insert(format!("duration[{i}]"), l.track.duration_s.to_string());
            if let Some(a) = l.track.album.as_ref().filter(|a| !a.trim().is_empty()) {
                p.insert(format!("album[{i}]"), a.clone());
            }
        }
        match self.call("track.scrobble", p) {
            Ok(Ok(_)) => Sent::Ok,
            Ok(Err(e)) => e,
            Err(_) => Sent::Retry("no connection".into()),
        }
    }

    pub fn now_playing(&self, session: &str, t: &Track) -> Sent {
        let mut p = BTreeMap::new();
        p.insert("sk".to_string(), session.to_string());
        p.insert("artist".to_string(), t.artist.clone());
        p.insert("track".to_string(), t.title.clone());
        p.insert("duration".to_string(), t.duration_s.to_string());
        if let Some(a) = t.album.as_ref().filter(|a| !a.trim().is_empty()) {
            p.insert("album".to_string(), a.clone());
        }
        match self.call("track.updateNowPlaying", p) {
            Ok(Ok(_)) => Sent::Ok,
            Ok(Err(e)) => e,
            Err(_) => Sent::Retry("no connection".into()),
        }
    }
}

// ---------------------------------------------------------------- Motor

/// Órdenes desde la interfaz.
#[derive(Debug, Clone)]
pub enum Cmd {
    NowPlaying(Track),
    Listen(Listen),
    SetEnabled(Service, bool),
    /// Token de ListenBrainz pegado por el usuario.
    LbToken(String),
    /// Pedir token a Last.fm y abrir el navegador.
    LfConnect,
    /// El usuario dice que ya autorizó.
    LfFinish,
    Disconnect(Service),
    /// Reintentar ahora lo pendiente.
    Flush,
}

pub struct Endpoints {
    pub listenbrainz: String,
    pub lastfm: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self { listenbrainz: LISTENBRAINZ_API.into(), lastfm: LASTFM_API.into() }
    }
}

impl Endpoints {
    /// Los reales, salvo que se cambien para pruebas con
    /// `RUSTAMP_LISTENBRAINZ_API` / `RUSTAMP_LASTFM_API`.
    pub fn from_env() -> Self {
        let d = Self::default();
        Self {
            listenbrainz: std::env::var("RUSTAMP_LISTENBRAINZ_API").unwrap_or(d.listenbrainz),
            lastfm: std::env::var("RUSTAMP_LASTFM_API").unwrap_or(d.lastfm),
        }
    }
}

/// Lógica sin hilos (las pruebas la usan directo).
pub struct Engine {
    dir: PathBuf,
    http: Box<dyn Http>,
    ep: Endpoints,
    lf_keys: Option<(String, String)>,
    accounts: Accounts,
    queue: Queue,
    lf_token: Option<String>,
    pub status: Status,
    retry_at: Option<Instant>,
    retry_delay: Duration,
    /// Servicios cuya cuenta fue rechazada: no reintentar hasta reconectar.
    lb_blocked: bool,
    lf_blocked: bool,
}

impl Engine {
    pub fn new(dir: &Path, http: Box<dyn Http>, ep: Endpoints, lf_keys: Option<(String, String)>) -> Self {
        let accounts = read_json(&dir.join("scrobble.json"));
        let queue = read_json(&dir.join("scrobble_queue.json"));
        let mut e = Self {
            dir: dir.to_path_buf(),
            http,
            ep,
            lf_keys,
            accounts,
            queue,
            lf_token: None,
            status: Status::default(),
            retry_at: None,
            retry_delay: RETRY_MIN,
            lb_blocked: false,
            lf_blocked: false,
        };
        if e.has_pending() {
            e.retry_at = Some(Instant::now());
        }
        e.refresh_status();
        e
    }

    pub fn accounts(&self) -> &Accounts {
        &self.accounts
    }

    fn lb_ready(&self) -> bool {
        self.accounts.lb_enabled && self.accounts.lb_token.is_some()
    }
    fn lf_ready(&self) -> bool {
        self.accounts.lf_enabled && self.accounts.lf_session.is_some() && self.lf_keys.is_some()
    }
    fn has_pending(&self) -> bool {
        (self.lb_ready() && !self.queue.lb.is_empty() && !self.lb_blocked)
            || (self.lf_ready() && !self.queue.lf.is_empty() && !self.lf_blocked)
    }

    /// Cuándo hay que llamar a `flush` (si hay algo pendiente).
    pub fn next_retry(&self) -> Option<Instant> {
        self.retry_at.filter(|_| self.has_pending())
    }

    fn refresh_status(&mut self) {
        let s = &mut self.status;
        s.lb_enabled = self.accounts.lb_enabled;
        s.lb_user = self.accounts.lb_user.clone();
        s.lb_queue = self.queue.lb.len();
        s.lf_available = self.lf_keys.is_some();
        s.lf_enabled = self.accounts.lf_enabled;
        s.lf_user = self.accounts.lf_user.clone();
        s.lf_queue = self.queue.lf.len();
        s.lf_waiting = self.lf_token.is_some();
        s.generation += 1;
    }

    fn save_accounts(&self) {
        write_private(&self.dir.join("scrobble.json"), &self.accounts);
    }
    fn save_queue(&self) {
        write_private(&self.dir.join("scrobble_queue.json"), &self.queue);
    }

    fn lastfm(&self) -> Option<LastFm<'_>> {
        let (k, s) = self.lf_keys.as_ref()?;
        Some(LastFm { http: self.http.as_ref(), base: &self.ep.lastfm, key: k, secret: s })
    }

    pub fn handle(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::NowPlaying(t) => {
                if !t.eligible() {
                    return;
                }
                if self.lb_ready() && !self.lb_blocked {
                    let tok = self.accounts.lb_token.clone().unwrap_or_default();
                    let _ = lb_now_playing(self.http.as_ref(), &self.ep.listenbrainz, &tok, &t);
                }
                if self.lf_ready() && !self.lf_blocked {
                    let sk = self.accounts.lf_session.clone().unwrap_or_default();
                    if let Some(lf) = self.lastfm() {
                        let _ = lf.now_playing(&sk, &t);
                    }
                }
            }
            Cmd::Listen(l) => {
                if !l.track.eligible() {
                    return;
                }
                let mut any = false;
                if self.lb_ready() {
                    self.queue.lb.push(l.clone());
                    any = true;
                }
                if self.lf_ready() {
                    self.queue.lf.push(l);
                    any = true;
                }
                if any {
                    self.save_queue();
                    self.retry_delay = RETRY_MIN;
                    self.flush();
                }
            }
            Cmd::SetEnabled(svc, on) => {
                match svc {
                    Service::ListenBrainz => self.accounts.lb_enabled = on,
                    Service::LastFm => {
                        if on && self.lf_keys.is_none() {
                            self.status.message = Some("Last.fm is not available in this build".into());
                            self.refresh_status();
                            return;
                        }
                        self.accounts.lf_enabled = on;
                    }
                }
                self.save_accounts();
                self.status.message = Some(format!(
                    "{} scrobbling {}",
                    svc.name(),
                    if on { "ON" } else { "OFF: nothing is sent" }
                ));
                if on {
                    self.retry_at = Some(Instant::now());
                    self.flush();
                }
            }
            Cmd::LbToken(token) => {
                let token = token.trim().to_string();
                if token.len() < 8 || token.contains(char::is_whitespace) {
                    self.status.lb_error = Some("The clipboard does not hold a ListenBrainz token".into());
                    self.status.message = self.status.lb_error.clone();
                } else {
                    match lb_validate(self.http.as_ref(), &self.ep.listenbrainz, &token) {
                        Ok(Ok(user)) => {
                            self.accounts.lb_token = Some(token);
                            self.accounts.lb_user = Some(user.clone());
                            self.accounts.lb_enabled = true;
                            self.lb_blocked = false;
                            self.status.lb_error = None;
                            self.status.message = Some(format!("ListenBrainz connected as {user}"));
                            self.save_accounts();
                            self.retry_at = Some(Instant::now());
                            self.flush();
                        }
                        Ok(Err(why)) => {
                            self.status.lb_error = Some(why.clone());
                            self.status.message = Some(why);
                        }
                        Err(e) => {
                            let m = format!("Could not reach ListenBrainz: {e}");
                            self.status.lb_error = Some(m.clone());
                            self.status.message = Some(m);
                        }
                    }
                }
            }
            Cmd::LfConnect => match self.lastfm() {
                None => self.status.message = Some("Last.fm is not available in this build".into()),
                Some(lf) => match lf.get_token() {
                    Ok(tok) => {
                        self.status.open_url = Some(lf.auth_url(&tok));
                        self.lf_token = Some(tok);
                        self.status.lf_error = None;
                        self.status.message =
                            Some("Allow RustAMP+ in the browser, then press \"I allowed it\"".into());
                    }
                    Err(e) => {
                        let m = format!("Could not reach Last.fm: {e}");
                        self.status.lf_error = Some(m.clone());
                        self.status.message = Some(m);
                    }
                },
            },
            Cmd::LfFinish => {
                let Some(tok) = self.lf_token.clone() else { return };
                let Some(lf) = self.lastfm() else { return };
                match lf.get_session(&tok) {
                    Ok(Some((key, user))) => {
                        self.lf_token = None;
                        self.accounts.lf_session = Some(key);
                        self.accounts.lf_user = Some(user.clone());
                        self.accounts.lf_enabled = true;
                        self.lf_blocked = false;
                        self.status.lf_error = None;
                        self.status.message = Some(format!("Last.fm connected as {user}"));
                        self.save_accounts();
                        self.retry_at = Some(Instant::now());
                        self.flush();
                    }
                    Ok(None) => {
                        self.status.message =
                            Some("Last.fm says it is not allowed yet: allow it in the browser and try again".into())
                    }
                    Err(e) => {
                        let m = format!("Last.fm: {e}");
                        self.status.lf_error = Some(m.clone());
                        self.status.message = Some(m);
                    }
                }
            }
            Cmd::Disconnect(svc) => {
                match svc {
                    Service::ListenBrainz => {
                        self.accounts.lb_token = None;
                        self.accounts.lb_user = None;
                        self.accounts.lb_enabled = false;
                        self.queue.lb.clear();
                        self.status.lb_error = None;
                        self.lb_blocked = false;
                    }
                    Service::LastFm => {
                        self.accounts.lf_session = None;
                        self.accounts.lf_user = None;
                        self.accounts.lf_enabled = false;
                        self.queue.lf.clear();
                        self.status.lf_error = None;
                        self.lf_token = None;
                        self.lf_blocked = false;
                    }
                }
                self.save_accounts();
                self.save_queue();
                self.status.message = Some(format!("{} disconnected: its account was forgotten here", svc.name()));
            }
            Cmd::Flush => {
                self.retry_at = Some(Instant::now());
                self.flush();
            }
        }
        self.refresh_status();
    }

    /// Envía lo pendiente en lotes. Ante un fallo pasajero programa el reintento.
    pub fn flush(&mut self) {
        let mut retry: Option<String> = None;
        if self.lb_ready() && !self.lb_blocked {
            let tok = self.accounts.lb_token.clone().unwrap_or_default();
            while !self.queue.lb.is_empty() {
                let n = self.queue.lb.len().min(LB_BATCH);
                match lb_submit(self.http.as_ref(), &self.ep.listenbrainz, &tok, &self.queue.lb[..n]) {
                    Sent::Ok => {
                        self.status.last_ok = Some(self.queue.lb[n - 1].track.display());
                        self.queue.lb.drain(..n);
                        self.status.lb_error = None;
                    }
                    Sent::Retry(m) => {
                        self.status.lb_error = Some(format!("will retry: {m}"));
                        retry = Some(m);
                        break;
                    }
                    Sent::Auth(m) => {
                        self.status.lb_error = Some(format!("token rejected, paste it again ({m})"));
                        self.lb_blocked = true;
                        break;
                    }
                    Sent::Rejected(m) => {
                        self.status.lb_error = Some(format!("{n} listen(s) refused: {m}"));
                        self.queue.lb.drain(..n);
                    }
                }
            }
        }
        if self.lf_ready() && !self.lf_blocked {
            let sk = self.accounts.lf_session.clone().unwrap_or_default();
            while !self.queue.lf.is_empty() {
                let n = self.queue.lf.len().min(LF_BATCH);
                let Some(lf) = self.lastfm() else { break };
                match lf.scrobble(&sk, &self.queue.lf[..n]) {
                    Sent::Ok => {
                        self.status.last_ok = Some(self.queue.lf[n - 1].track.display());
                        self.queue.lf.drain(..n);
                        self.status.lf_error = None;
                    }
                    Sent::Retry(m) => {
                        self.status.lf_error = Some(format!("will retry: {m}"));
                        retry = Some(m);
                        break;
                    }
                    Sent::Auth(m) => {
                        self.status.lf_error = Some(format!("session rejected, connect again ({m})"));
                        self.lf_blocked = true;
                        break;
                    }
                    Sent::Rejected(m) => {
                        self.status.lf_error = Some(format!("{n} scrobble(s) refused: {m}"));
                        self.queue.lf.drain(..n);
                    }
                }
            }
        }
        self.save_queue();
        if retry.is_some() {
            self.retry_at = Some(Instant::now() + self.retry_delay);
            self.retry_delay = (self.retry_delay * 2).min(RETRY_MAX);
        } else {
            self.retry_at = None;
            self.retry_delay = RETRY_MIN;
        }
        self.refresh_status();
    }
}

fn read_json<T: for<'de> Deserialize<'de> + Default>(path: &Path) -> T {
    std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Escribe sin dejar el archivo a medias y, en Unix, solo legible por el usuario.
fn write_private<T: Serialize>(path: &Path, value: &T) {
    let Ok(bytes) = serde_json::to_vec_pretty(value) else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("json.tmp");
    #[cfg(unix)]
    let file = {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)
    };
    #[cfg(not(unix))]
    let file = std::fs::File::create(&tmp);
    if let Ok(mut f) = file {
        use std::io::Write;
        if f.write_all(&bytes).is_ok() {
            drop(f);
            let _ = std::fs::rename(&tmp, path);
        }
    }
}

// ---------------------------------------------------------------- Hilo

/// El motor en su propio hilo (la red nunca bloquea la interfaz).
pub struct Scrobbler {
    tx: mpsc::Sender<Cmd>,
    status: Arc<Mutex<Status>>,
}

impl Scrobbler {
    /// `dir`: carpeta de configuración del reproductor.
    pub fn start(dir: PathBuf) -> Self {
        let status = Arc::new(Mutex::new(Status::default()));
        let (tx, rx) = mpsc::channel::<Cmd>();
        let shared = status.clone();
        let _ = std::thread::Builder::new().name("scrobble".into()).spawn(move || {
            let http: Box<dyn Http> = match RealHttp::new() {
                Ok(h) => Box::new(h),
                Err(_) => return,
            };
            let mut engine = Engine::new(&dir, http, Endpoints::from_env(), lastfm_keys());
            let publish = |e: &mut Engine| {
                if let Ok(mut s) = shared.lock() {
                    let message = e.status.message.take().or(s.message.take());
                    let open_url = e.status.open_url.take().or(s.open_url.take());
                    *s = Status { message, open_url, ..e.status.clone() };
                }
            };
            publish(&mut engine);
            loop {
                let wait = engine
                    .next_retry()
                    .map(|t| t.saturating_duration_since(Instant::now()))
                    .unwrap_or(Duration::from_secs(3600));
                match rx.recv_timeout(wait) {
                    Ok(cmd) => {
                        if let Ok(mut s) = shared.lock() {
                            s.busy = true;
                            s.generation += 1;
                        }
                        engine.handle(cmd);
                        engine.status.busy = false;
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if engine.next_retry().is_some() {
                            engine.flush();
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
                publish(&mut engine);
            }
        });
        Self { tx, status }
    }

    pub fn send(&self, cmd: Cmd) {
        let _ = self.tx.send(cmd);
    }

    /// Para enviar órdenes desde otro hilo.
    pub fn sender(&self) -> mpsc::Sender<Cmd> {
        self.tx.clone()
    }

    pub fn status(&self) -> Status {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn take_message(&self) -> Option<String> {
        self.status.lock().ok().and_then(|mut s| s.message.take())
    }

    pub fn take_open_url(&self) -> Option<String> {
        self.status.lock().ok().and_then(|mut s| s.open_url.take())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Debug, Clone)]
    #[allow(dead_code)]
    struct Req {
        method: &'static str,
        url: String,
        auth: Option<String>,
        body: String,
        form: BTreeMap<String, String>,
    }

    /// HTTP simulado: responde según la URL/método y guarda cada petición.
    #[derive(Clone, Default)]
    struct Mock {
        log: Arc<Mutex<Vec<Req>>>,
        offline: Arc<Mutex<bool>>,
        lb_status: Arc<Mutex<u16>>,
        lf_authorized: Arc<Mutex<bool>>,
    }

    impl Mock {
        fn reqs(&self) -> Vec<Req> {
            self.log.lock().unwrap().clone()
        }
        fn clear(&self) {
            self.log.lock().unwrap().clear();
        }
        fn respond(&self, r: Req) -> Result<Resp> {
            self.log.lock().unwrap().push(r.clone());
            if *self.offline.lock().unwrap() {
                anyhow::bail!("offline");
            }
            if r.url.ends_with("/1/validate-token") {
                let ok = r.auth.as_deref() == Some("Token good-token-123");
                let body = if ok { r#"{"valid":true,"user_name":"cris"}"# } else { r#"{"valid":false}"# };
                return Ok(Resp { status: 200, body: body.into() });
            }
            if r.url.ends_with("/1/submit-listens") {
                let st = *self.lb_status.lock().unwrap();
                let st = if st == 0 { 200 } else { st };
                return Ok(Resp { status: st, body: if st == 200 { r#"{"status":"ok"}"# } else { r#"{"error":"x"}"# }.into() });
            }
            match r.form.get("method").map(String::as_str) {
                Some("auth.getToken") => Ok(Resp { status: 200, body: r#"{"token":"tok42"}"#.into() }),
                Some("auth.getSession") => {
                    if *self.lf_authorized.lock().unwrap() {
                        Ok(Resp { status: 200, body: r#"{"session":{"name":"cris","key":"sess-key","subscriber":0}}"#.into() })
                    } else {
                        Ok(Resp { status: 403, body: r#"{"error":14,"message":"Unauthorized Token"}"#.into() })
                    }
                }
                Some(_) => Ok(Resp { status: 200, body: r#"{"scrobbles":{"@attr":{"accepted":1}}}"#.into() }),
                None => Ok(Resp { status: 404, body: String::new() }),
            }
        }
    }

    impl Http for Mock {
        fn get(&self, url: &str, auth: Option<&str>) -> Result<Resp> {
            self.respond(Req { method: "GET", url: url.into(), auth: auth.map(Into::into), body: String::new(), form: BTreeMap::new() })
        }
        fn post_json(&self, url: &str, auth: Option<&str>, body: &str) -> Result<Resp> {
            self.respond(Req { method: "POST", url: url.into(), auth: auth.map(Into::into), body: body.into(), form: BTreeMap::new() })
        }
        fn post_form(&self, url: &str, form: &[(String, String)]) -> Result<Resp> {
            self.respond(Req { method: "FORM", url: url.into(), auth: None, body: String::new(), form: form.iter().cloned().collect() })
        }
    }

    fn ep() -> Endpoints {
        Endpoints { listenbrainz: "http://lb.test".into(), lastfm: "http://lf.test/2.0/".into() }
    }
    fn keys() -> Option<(String, String)> {
        Some(("KEY".into(), "SECRET".into()))
    }
    fn listen(title: &str, at: u64) -> Listen {
        Listen {
            track: Track { artist: "Adele".into(), title: title.into(), album: Some("21".into()), duration_s: 240 },
            at,
        }
    }

    #[test]
    fn signature_matches_lastfm_rules() {
        let mut p = BTreeMap::new();
        p.insert("method".to_string(), "auth.getSession".to_string());
        p.insert("api_key".to_string(), "KEY".to_string());
        p.insert("token".to_string(), "T".to_string());
        p.insert("format".to_string(), "json".to_string());
        // md5("api_keyKEYmethodauth.getSessiontokenTSECRET")
        let expected = format!("{:x}", md5::compute("api_keyKEYmethodauth.getSessiontokenTSECRET"));
        assert_eq!(lastfm_sign(&p, "SECRET"), expected);
    }

    #[test]
    fn nothing_is_sent_or_queued_while_disabled() {
        let dir = tempfile::tempdir().unwrap();
        let m = Mock::default();
        let mut e = Engine::new(dir.path(), Box::new(m.clone()), ep(), keys());
        e.handle(Cmd::NowPlaying(listen("A", 1).track));
        e.handle(Cmd::Listen(listen("A", 1)));
        e.handle(Cmd::Flush);
        assert!(m.reqs().is_empty());
        assert_eq!(e.status.lb_queue + e.status.lf_queue, 0);
        // Conectado pero apagado: tampoco.
        e.handle(Cmd::LbToken("good-token-123".into()));
        e.handle(Cmd::SetEnabled(Service::ListenBrainz, false));
        m.clear();
        e.handle(Cmd::NowPlaying(listen("B", 2).track));
        e.handle(Cmd::Listen(listen("B", 2)));
        assert!(m.reqs().is_empty());
        // Pista corta: nunca.
        e.handle(Cmd::SetEnabled(Service::ListenBrainz, true));
        m.clear();
        let mut short = listen("C", 3);
        short.track.duration_s = 30;
        e.handle(Cmd::Listen(short));
        assert!(m.reqs().is_empty());
    }

    #[test]
    fn listenbrainz_token_validation_and_listen_format() {
        let dir = tempfile::tempdir().unwrap();
        let m = Mock::default();
        let mut e = Engine::new(dir.path(), Box::new(m.clone()), ep(), None);
        e.handle(Cmd::LbToken("bad-token-xyz".into()));
        assert!(e.accounts().lb_token.is_none());
        assert!(e.status.lb_error.is_some());
        e.handle(Cmd::LbToken("  good-token-123\n".into()));
        assert_eq!(e.status.lb_user.as_deref(), Some("cris"));
        assert!(e.status.lb_enabled);
        m.clear();
        e.handle(Cmd::NowPlaying(listen("Rain", 0).track));
        e.handle(Cmd::Listen(listen("Rain", 1_700_000_000)));
        let r = m.reqs();
        assert_eq!(r.len(), 2);
        let now: serde_json::Value = serde_json::from_str(&r[0].body).unwrap();
        assert_eq!(now["listen_type"], "playing_now");
        assert!(now["payload"][0].get("listened_at").is_none());
        let one: serde_json::Value = serde_json::from_str(&r[1].body).unwrap();
        assert_eq!(r[1].auth.as_deref(), Some("Token good-token-123"));
        assert_eq!(one["listen_type"], "single");
        assert_eq!(one["payload"][0]["listened_at"], 1_700_000_000u64);
        assert_eq!(one["payload"][0]["track_metadata"]["artist_name"], "Adele");
        assert_eq!(one["payload"][0]["track_metadata"]["release_name"], "21");
        assert_eq!(e.status.last_ok.as_deref(), Some("Adele - Rain"));
        // El token se guarda solo legible por el usuario.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join("scrobble.json")).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0);
        }
    }

    #[test]
    fn offline_queue_survives_restart_and_is_sent_in_one_batch() {
        let dir = tempfile::tempdir().unwrap();
        let m = Mock::default();
        {
            let mut e = Engine::new(dir.path(), Box::new(m.clone()), ep(), keys());
            e.handle(Cmd::LbToken("good-token-123".into()));
            *m.offline.lock().unwrap() = true;
            for i in 0..3 {
                e.handle(Cmd::Listen(listen(&format!("T{i}"), 100 + i)));
            }
            assert_eq!(e.status.lb_queue, 3);
            assert!(e.status.lb_error.as_deref().unwrap().starts_with("will retry"));
            assert!(e.next_retry().is_some());
        }
        // Reinicio con red: la cola sigue en disco y sale en un lote "import".
        *m.offline.lock().unwrap() = false;
        m.clear();
        let mut e = Engine::new(dir.path(), Box::new(m.clone()), ep(), keys());
        assert_eq!(e.status.lb_queue, 3);
        assert!(e.next_retry().is_some());
        e.flush();
        let r = m.reqs();
        assert_eq!(r.len(), 1);
        let v: serde_json::Value = serde_json::from_str(&r[0].body).unwrap();
        assert_eq!(v["listen_type"], "import");
        assert_eq!(v["payload"].as_array().unwrap().len(), 3);
        assert_eq!(e.status.lb_queue, 0);
        assert!(e.next_retry().is_none());
    }

    #[test]
    fn rejected_token_keeps_queue_and_stops_retrying() {
        let dir = tempfile::tempdir().unwrap();
        let m = Mock::default();
        let mut e = Engine::new(dir.path(), Box::new(m.clone()), ep(), None);
        e.handle(Cmd::LbToken("good-token-123".into()));
        *m.lb_status.lock().unwrap() = 401;
        e.handle(Cmd::Listen(listen("X", 5)));
        assert_eq!(e.status.lb_queue, 1);
        assert!(e.status.lb_error.as_deref().unwrap().contains("paste it again"));
        assert!(e.next_retry().is_none());
        // Volver a conectar lo envía.
        *m.lb_status.lock().unwrap() = 200;
        e.handle(Cmd::LbToken("good-token-123".into()));
        assert_eq!(e.status.lb_queue, 0);
        // Desconectar olvida la cuenta.
        e.handle(Cmd::Disconnect(Service::ListenBrainz));
        assert!(e.accounts().lb_token.is_none());
        let saved = std::fs::read_to_string(dir.path().join("scrobble.json")).unwrap();
        assert!(!saved.contains("good-token"));
    }

    #[test]
    fn lastfm_desktop_auth_and_signed_batch() {
        let dir = tempfile::tempdir().unwrap();
        let m = Mock::default();
        let mut e = Engine::new(dir.path(), Box::new(m.clone()), ep(), keys());
        e.handle(Cmd::LfConnect);
        assert!(e.status.lf_waiting);
        let url = e.status.open_url.take().unwrap();
        assert_eq!(url, "https://www.last.fm/api/auth/?api_key=KEY&token=tok42");
        // Todavía sin autorizar: no se conecta.
        e.handle(Cmd::LfFinish);
        assert!(e.accounts().lf_session.is_none());
        *m.lf_authorized.lock().unwrap() = true;
        e.handle(Cmd::LfFinish);
        assert_eq!(e.status.lf_user.as_deref(), Some("cris"));
        assert!(e.status.lf_enabled && !e.status.lf_waiting);
        m.clear();
        e.handle(Cmd::Listen(listen("Rain", 1_700_000_000)));
        let r = m.reqs();
        assert_eq!(r.len(), 1);
        let f = &r[0].form;
        assert_eq!(f["method"], "track.scrobble");
        assert_eq!(f["sk"], "sess-key");
        assert_eq!(f["artist[0]"], "Adele");
        assert_eq!(f["timestamp[0]"], "1700000000");
        let mut unsigned = f.clone();
        let sig = unsigned.remove("api_sig").unwrap();
        assert_eq!(sig, lastfm_sign(&unsigned, "SECRET"));
        // Sin claves en la compilación: no disponible.
        let dir2 = tempfile::tempdir().unwrap();
        let mut e2 = Engine::new(dir2.path(), Box::new(m.clone()), ep(), None);
        e2.handle(Cmd::SetEnabled(Service::LastFm, true));
        assert!(!e2.status.lf_available && !e2.status.lf_enabled);
    }
}
