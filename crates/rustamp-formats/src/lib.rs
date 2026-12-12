//! Formatos que Symphonia no trae, sin instalar nada:
//!
//! - **Opus**: decodificador en Rust puro (`opus-decoder`) conectado a Symphonia.
//! - **Monkey's Audio (.ape)**: `ape-decoder` (Rust puro) → WAV en memoria.
//! - **WavPack (.wv)**: `wavicle` (Rust puro, sin pérdida 16/24/32 bits) → WAV en memoria.
//! - **WMA / ASF**: no existe decodificador libre en Rust; se usa `ffmpeg` solo
//!   si ya está instalado. Si no, se explica con un mensaje claro.

use std::io::Cursor;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use symphonia::core::codecs::CodecRegistry;
use symphonia::core::io::MediaSource;
use symphonia::core::probe::Hint;

mod opus;

pub use opus::OpusDecoder;

/// Códecs de Symphonia más Opus.
pub fn codecs() -> &'static CodecRegistry {
    static REG: OnceLock<CodecRegistry> = OnceLock::new();
    REG.get_or_init(|| {
        let mut r = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut r);
        r.register_all::<OpusDecoder>();
        r
    })
}

/// Extensiones que se pueden abrir (además de las de Symphonia).
pub const EXTRA_EXTS: &[&str] = &["opus", "ape", "wv", "wma", "asf"];

/// Lo que hay que hacer para abrir un archivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// Symphonia lo abre directo (incluye Opus).
    Native,
    Ape,
    WavPack,
    /// Solo con ffmpeg instalado.
    Ffmpeg,
}

pub fn route(path: &Path) -> Route {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "ape" => Route::Ape,
        "wv" => Route::WavPack,
        "wma" | "asf" | "wmv" => Route::Ffmpeg,
        _ => Route::Native,
    }
}

/// Error al abrir un formato extra.
#[derive(Debug)]
pub struct FormatError(pub String);

impl std::fmt::Display for FormatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for FormatError {}

/// Abre un archivo local para Symphonia. Los formatos sin demuxer en
/// Symphonia se decodifican enteros a WAV en memoria (así el seek funciona).
pub fn open(path: &Path) -> Result<(Box<dyn MediaSource>, Hint), FormatError> {
    let mut hint = Hint::new();
    match route(path) {
        Route::Native => {
            if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                hint.with_extension(ext);
            }
            let f = std::fs::File::open(path).map_err(|e| FormatError(e.to_string()))?;
            Ok((Box::new(f), hint))
        }
        route => {
            let wav = cached_wav(path, route)?;
            hint.with_extension("wav");
            Ok((Box::new(Cursor::new(SharedBytes(wav))), hint))
        }
    }
}

/// Bytes compartidos (para no decodificar dos veces el mismo archivo).
struct SharedBytes(Arc<Vec<u8>>);

impl AsRef<[u8]> for SharedBytes {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

/// Los últimos archivos decodificados (el motor abre el mismo archivo varias
/// veces: reproducción, mezcla, reversa).
fn cached_wav(path: &Path, route: Route) -> Result<Arc<Vec<u8>>, FormatError> {
    type Key = (std::path::PathBuf, Option<std::time::SystemTime>);
    static CACHE: Mutex<Vec<(Key, Arc<Vec<u8>>)>> = Mutex::new(Vec::new());
    let key: Key = (path.to_path_buf(), std::fs::metadata(path).and_then(|m| m.modified()).ok());
    if let Some((_, v)) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(k, _)| *k == key) {
        return Ok(v.clone());
    }
    let wav = Arc::new(decode_to_wav(path, route)?);
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    c.push((key, wav.clone()));
    if c.len() > 3 {
        c.remove(0);
    }
    Ok(wav)
}

/// Decodifica un formato extra a un WAV completo en memoria.
pub fn decode_to_wav(path: &Path, route: Route) -> Result<Vec<u8>, FormatError> {
    match route {
        Route::Ape => {
            let f = std::fs::File::open(path).map_err(|e| FormatError(e.to_string()))?;
            let mut dec = ape_decoder::ApeDecoder::new(std::io::BufReader::new(f))
                .map_err(|e| FormatError(format!("Monkey's Audio: {e}")))?;
            let info = dec.info().clone();
            let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).min(8);
            let pcm = dec
                .decode_all_parallel(threads)
                .map_err(|e| FormatError(format!("Monkey's Audio: {e}")))?;
            if info.is_floating_point || info.is_big_endian {
                return Err(FormatError("Monkey's Audio: variante no soportada (float/big-endian)".into()));
            }
            Ok(wav_bytes(info.sample_rate, info.channels, info.bits_per_sample, &pcm))
        }
        Route::WavPack => {
            let data = std::fs::read(path).map_err(|e| FormatError(e.to_string()))?;
            let s = wavicle::decode_stream(wavpack_blocks(&data)).map_err(|e| FormatError(format!("WavPack: {e}")))?;
            if s.is_float {
                // Las muestras son los bits de f32: WAV IEEE float.
                let mut pcm = Vec::with_capacity(s.samples.len() * 4);
                for v in &s.samples {
                    pcm.extend_from_slice(&v.to_le_bytes());
                }
                let mut wav = wav_bytes(s.sample_rate, s.channels as u16, 32, &pcm);
                wav[20..22].copy_from_slice(&3u16.to_le_bytes());
                return Ok(wav);
            }
            let bytes_ps = s.bits_per_sample.div_ceil(8).clamp(2, 4) as usize;
            let mut pcm = Vec::with_capacity(s.samples.len() * bytes_ps);
            for v in &s.samples {
                pcm.extend_from_slice(&v.to_le_bytes()[..bytes_ps]);
            }
            Ok(wav_bytes(s.sample_rate, s.channels as u16, (bytes_ps * 8) as u16, &pcm))
        }
        Route::Ffmpeg => ffmpeg_to_wav(path),
        Route::Native => Err(FormatError("no hace falta convertir".into())),
    }
}

/// Solo los bloques WavPack: sin la etiqueta APEv2/ID3 que suele ir al final.
fn wavpack_blocks(data: &[u8]) -> &[u8] {
    let mut pos = 0;
    while pos + 8 <= data.len() && &data[pos..pos + 4] == b"wvpk" {
        let size = u32::from_le_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]]) as usize;
        if pos + 8 + size > data.len() {
            break;
        }
        pos += 8 + size;
    }
    &data[..pos]
}

/// ¿Hay ffmpeg en el PATH?
pub fn ffmpeg_available() -> bool {
    static HAS: OnceLock<bool> = OnceLock::new();
    *HAS.get_or_init(|| {
        let mut cmd = std::process::Command::new("ffmpeg");
        cmd.arg("-version").stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        no_window(&mut cmd);
        cmd.status().map(|s| s.success()).unwrap_or(false)
    })
}

fn ffmpeg_to_wav(path: &Path) -> Result<Vec<u8>, FormatError> {
    if !ffmpeg_available() {
        return Err(FormatError(
            "WMA necesita ffmpeg (no existe un decodificador libre de WMA en Rust). Instálalo y RustAMP+ lo usará solo."
                .into(),
        ));
    }
    let mut cmd = std::process::Command::new("ffmpeg");
    cmd.args(["-v", "error", "-nostdin", "-i"])
        .arg(path)
        .args(["-vn", "-f", "wav", "-acodec", "pcm_s16le", "-"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    no_window(&mut cmd);
    let out = cmd.output().map_err(|e| FormatError(format!("ffmpeg: {e}")))?;
    if !out.status.success() || out.stdout.len() < 44 {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(FormatError(format!("ffmpeg no pudo leerlo: {}", err.lines().next().unwrap_or("?"))));
    }
    let mut wav = out.stdout;
    // ffmpeg escribe a una tubería: corregir los tamaños del encabezado.
    fix_wav_sizes(&mut wav);
    Ok(wav)
}

#[cfg(windows)]
fn no_window(cmd: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000);
}

#[cfg(not(windows))]
fn no_window(_cmd: &mut std::process::Command) {}

fn fix_wav_sizes(wav: &mut [u8]) {
    if wav.len() < 12 || &wav[0..4] != b"RIFF" {
        return;
    }
    let riff = (wav.len() - 8) as u32;
    wav[4..8].copy_from_slice(&riff.to_le_bytes());
    let mut pos = 12;
    while pos + 8 <= wav.len() {
        let id = &wav[pos..pos + 4];
        let size = u32::from_le_bytes([wav[pos + 4], wav[pos + 5], wav[pos + 6], wav[pos + 7]]) as usize;
        if id == b"data" {
            let real = (wav.len() - pos - 8) as u32;
            wav[pos + 4..pos + 8].copy_from_slice(&real.to_le_bytes());
            return;
        }
        pos += 8 + size + (size & 1);
    }
}

/// WAV PCM entero, little-endian.
pub fn wav_bytes(rate: u32, channels: u16, bits: u16, pcm: &[u8]) -> Vec<u8> {
    let block = channels as u32 * (bits as u32 / 8);
    let mut v = Vec::with_capacity(44 + pcm.len());
    v.extend_from_slice(b"RIFF");
    v.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt ");
    v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&channels.to_le_bytes());
    v.extend_from_slice(&rate.to_le_bytes());
    v.extend_from_slice(&(rate * block).to_le_bytes());
    v.extend_from_slice(&(block as u16).to_le_bytes());
    v.extend_from_slice(&bits.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    v.extend_from_slice(pcm);
    v
}
