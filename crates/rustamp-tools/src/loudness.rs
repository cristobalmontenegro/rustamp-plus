//! Normalización por pista o por álbum.
//!
//! La ganancia sale, por orden de preferencia, de:
//! - Pista: el análisis propio (LUFS integrados) o, si aún no hay, la
//!   etiqueta ReplayGain de pista (REPLAYGAIN_TRACK_GAIN / R128_TRACK_GAIN).
//! - Álbum: la etiqueta ReplayGain de álbum o, si no la hay, el loudness
//!   conjunto de las pistas del álbum ya analizadas; si no hay nada de
//!   álbum, la de pista.
//!
//! Las etiquetas ReplayGain 2 están referidas a −18 LUFS y las R128 a
//! −23 LUFS: se ajustan al objetivo elegido. Al final se limita la
//! ganancia para que el pico real quede por debajo de −1 dBTP.

use std::path::{Path, PathBuf};

/// Pico máximo permitido tras la ganancia (dBTP).
pub const PEAK_CEILING_DB: f64 = -1.0;
/// Ganancia máxima en cualquier sentido.
pub const MAX_GAIN_DB: f64 = 18.0;
/// Referencia de ReplayGain 2 (LUFS).
const RG_REFERENCE_LUFS: f64 = -18.0;
/// Referencia de R128 (Opus).
const R128_REFERENCE_LUFS: f64 = -23.0;

/// Ganancias de las etiquetas, ya llevadas a "LUFS medido" equivalente.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TagLoudness {
    /// Loudness de la pista según la etiqueta (LUFS).
    pub track_lufs: Option<f64>,
    /// Pico de la pista según la etiqueta (dBFS).
    pub track_peak_db: Option<f64>,
    /// Loudness del álbum según la etiqueta (LUFS).
    pub album_lufs: Option<f64>,
}

/// Lo que se lee en segundo plano al cambiar de pista.
#[derive(Debug, Clone, Default)]
pub struct LoudnessInfo {
    pub tags: TagLoudness,
    /// Álbum (etiqueta) y pistas de la misma carpeta con ese álbum
    /// (incluida la actual).
    pub album: Option<String>,
    pub album_members: Vec<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GainSource {
    /// Análisis propio de la pista.
    TrackAnalysis,
    /// Etiqueta ReplayGain/R128 de pista.
    TrackTag,
    /// Etiqueta ReplayGain de álbum.
    AlbumTag,
    /// Loudness conjunto de las pistas analizadas del álbum.
    AlbumAnalysis { analyzed: usize, total: usize },
    /// Sin datos: 0 dB hasta que se analice.
    None,
}

impl GainSource {
    pub fn label(self) -> String {
        match self {
            GainSource::TrackAnalysis => "track, analysis".into(),
            GainSource::TrackTag => "track, ReplayGain tag".into(),
            GainSource::AlbumTag => "album, ReplayGain tag".into(),
            GainSource::AlbumAnalysis { analyzed, total } => {
                format!("album, {analyzed}/{total} tracks analyzed")
            }
            GainSource::None => "no data yet".into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GainDecision {
    pub gain_db: f64,
    pub source: GainSource,
    /// Se bajó la ganancia para no pasar de −1 dBTP.
    pub peak_limited: bool,
    /// En modo álbum se usó la de pista porque no había datos de álbum.
    pub album_fallback: bool,
}

impl GainDecision {
    /// "−3.2 dB (album, ReplayGain tag) · peak-limited"
    pub fn describe(&self) -> String {
        let mut s = format!("{:+.1} dB ({})", self.gain_db, self.source.label());
        if self.album_fallback {
            s.push_str(" · no album data");
        }
        if self.peak_limited {
            s.push_str(" · peak-limited");
        }
        s
    }
}

/// Loudness conjunto de varias pistas (media de energía, como hace
/// ReplayGain para el álbum).
pub fn album_loudness(lufs: &[f64]) -> Option<f64> {
    let vals: Vec<f64> = lufs.iter().copied().filter(|l| l.is_finite()).collect();
    if vals.is_empty() {
        return None;
    }
    let mean = vals.iter().map(|l| 10f64.powf(l / 10.0)).sum::<f64>() / vals.len() as f64;
    Some(10.0 * mean.log10())
}

/// Limita la ganancia para que `peak + gain ≤ ceiling`. Devuelve
/// (ganancia, si se limitó).
pub fn limit_to_peak(gain_db: f64, peak_db: Option<f64>, ceiling_db: f64) -> (f64, bool) {
    match peak_db {
        Some(p) if p.is_finite() && p + gain_db > ceiling_db => (ceiling_db - p, true),
        _ => (gain_db, false),
    }
}

/// Elige la ganancia. `album_analyzed` son los LUFS de las pistas del
/// álbum ya analizadas (incluida la actual si lo está); `album_total`, las
/// pistas del álbum en la carpeta.
pub fn decide(
    album_mode: bool,
    target_lufs: f64,
    track_lufs: Option<f64>,
    track_peak_db: Option<f64>,
    tags: &TagLoudness,
    album_analyzed: &[f64],
    album_total: usize,
) -> GainDecision {
    let track = track_lufs
        .map(|l| (l, GainSource::TrackAnalysis))
        .or(tags.track_lufs.map(|l| (l, GainSource::TrackTag)));
    let album = if album_mode {
        tags.album_lufs.map(|l| (l, GainSource::AlbumTag)).or_else(|| {
            // Con una sola pista analizada no es "álbum" todavía.
            (album_analyzed.len() >= 2 && album_total >= 2)
                .then(|| album_loudness(album_analyzed))
                .flatten()
                .map(|l| {
                    (
                        l,
                        GainSource::AlbumAnalysis {
                            analyzed: album_analyzed.len(),
                            total: album_total.max(album_analyzed.len()),
                        },
                    )
                })
        })
    } else {
        None
    };
    let album_fallback = album_mode && album.is_none() && track.is_some();
    let Some((lufs, source)) = album.or(track) else {
        return GainDecision { gain_db: 0.0, source: GainSource::None, peak_limited: false, album_fallback: false };
    };
    let raw = (target_lufs - lufs).clamp(-MAX_GAIN_DB, MAX_GAIN_DB);
    let peak = track_peak_db.or(tags.track_peak_db);
    let (gain_db, peak_limited) = limit_to_peak(raw, peak, PEAK_CEILING_DB);
    GainDecision { gain_db, source, peak_limited, album_fallback }
}

/// "−7.50 dB" → −7.5
fn parse_db(s: &str) -> Option<f64> {
    let t = s.trim().trim_end_matches(|c: char| c.is_alphabetic() || c.is_whitespace());
    t.trim().replace(',', ".").parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Lee las etiquetas ReplayGain (ID3 TXXX, Vorbis, APE, MP4) y R128 (Opus).
pub fn read_tag_loudness(path: &Path) -> TagLoudness {
    use lofty::file::TaggedFileExt;
    use lofty::tag::ItemKey;
    let mut out = TagLoudness::default();
    let Ok(tagged) = lofty::read_from_path(path) else {
        return out;
    };
    for tag in tagged.tags() {
        if out.track_lufs.is_none() {
            out.track_lufs = tag
                .get_string(ItemKey::ReplayGainTrackGain)
                .and_then(parse_db)
                .map(|g| RG_REFERENCE_LUFS - g);
        }
        if out.album_lufs.is_none() {
            out.album_lufs = tag
                .get_string(ItemKey::ReplayGainAlbumGain)
                .and_then(parse_db)
                .map(|g| RG_REFERENCE_LUFS - g);
        }
        if out.track_peak_db.is_none() {
            out.track_peak_db = tag
                .get_string(ItemKey::ReplayGainTrackPeak)
                .and_then(parse_db)
                .filter(|p| *p > 0.0)
                .map(|p| 20.0 * p.log10());
        }
    }
    if out.track_lufs.is_none() && is_opus(path) {
        if let Some((track, album)) = read_r128(path) {
            out.track_lufs = track.map(|g| R128_REFERENCE_LUFS - g);
            out.album_lufs = out.album_lufs.or(album.map(|g| R128_REFERENCE_LUFS - g));
        }
    }
    out
}

fn is_opus(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("opus"))
}

/// R128_TRACK_GAIN / R128_ALBUM_GAIN: enteros Q7.8 (dB × 256).
fn read_r128(path: &Path) -> Option<(Option<f64>, Option<f64>)> {
    use lofty::config::ParseOptions;
    use lofty::file::AudioFile;
    let mut file = std::fs::File::open(path).ok()?;
    let opus = lofty::ogg::OpusFile::read_from(&mut file, ParseOptions::new()).ok()?;
    let vc = opus.vorbis_comments();
    let q = |k: &str| vc.get(k).and_then(|v| v.trim().parse::<i32>().ok()).map(|v| v as f64 / 256.0);
    Some((q("R128_TRACK_GAIN"), q("R128_ALBUM_GAIN")))
}

/// Etiquetas de la pista y miembros de su álbum (misma carpeta, misma
/// etiqueta de álbum). Pensado para un hilo aparte.
pub fn load_info(path: &Path) -> LoudnessInfo {
    let tags = read_tag_loudness(path);
    let album = crate::tags::Tags::read(path).ok().and_then(|t| t.album);
    let mut members = Vec::new();
    if let (Some(album), Some(dir)) = (album.as_ref(), path.parent()) {
        if let Ok(rd) = std::fs::read_dir(dir) {
            let mut files: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| crate::plan::AUDIO_EXTS.contains(&e.to_ascii_lowercase().as_str()))
                })
                .collect();
            files.sort();
            // Carpetas enormes (todo suelto): no es un álbum.
            if files.len() <= 200 {
                for f in files {
                    let same = f == path
                        || crate::tags::Tags::read(&f)
                            .ok()
                            .and_then(|t| t.album)
                            .is_some_and(|a| a.eq_ignore_ascii_case(album));
                    if same {
                        members.push(f);
                    }
                }
            }
        }
    }
    if members.is_empty() {
        members.push(path.to_path_buf());
    }
    LoudnessInfo { tags, album, album_members: members }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn album_loudness_is_energy_mean() {
        assert_eq!(album_loudness(&[]), None);
        let one = album_loudness(&[-14.0]).unwrap();
        assert!((one + 14.0).abs() < 1e-9);
        // −10 y −20: domina la más fuerte (≈ −12.6), no la media simple (−15).
        let two = album_loudness(&[-10.0, -20.0]).unwrap();
        assert!((two + 12.596).abs() < 0.01, "{two}");
    }

    #[test]
    fn peak_limit_keeps_minus_one_dbtp() {
        assert_eq!(limit_to_peak(6.0, Some(-3.0), -1.0), (2.0, true));
        assert_eq!(limit_to_peak(-2.0, Some(-0.1), -1.0), (-2.0, false));
        assert_eq!(limit_to_peak(4.0, None, -1.0), (4.0, false));
    }

    #[test]
    fn decide_prefers_album_then_falls_back() {
        let tags = TagLoudness::default();
        // Álbum de dos pistas analizadas: −10 y −20 → −12.6; objetivo −14.
        let d = decide(true, -14.0, Some(-20.0), Some(-12.0), &tags, &[-10.0, -20.0], 2);
        assert!(matches!(d.source, GainSource::AlbumAnalysis { analyzed: 2, total: 2 }));
        assert!((d.gain_db + 1.40).abs() < 0.02, "{}", d.gain_db);
        // La misma pista en modo pista: sube 6 dB, pero el pico (−12) la
        // limita a +11 → no; −12 + 6 = −6 < −1, no limita.
        let t = decide(false, -14.0, Some(-20.0), Some(-12.0), &tags, &[], 0);
        assert_eq!(t.source, GainSource::TrackAnalysis);
        assert!((t.gain_db - 6.0).abs() < 1e-9 && !t.peak_limited);
        // Pico alto: limita.
        let l = decide(false, -14.0, Some(-20.0), Some(-3.0), &tags, &[], 0);
        assert!(l.peak_limited && (l.gain_db - 2.0).abs() < 1e-9);
        // Modo álbum sin datos de álbum: usa la de pista y lo dice.
        let f = decide(true, -14.0, Some(-20.0), None, &tags, &[-20.0], 5);
        assert!(f.album_fallback && f.source == GainSource::TrackAnalysis);
        // Etiqueta ReplayGain de álbum manda sobre el análisis.
        let rg = TagLoudness { track_lufs: Some(-9.0), track_peak_db: Some(-0.5), album_lufs: Some(-10.0) };
        let a = decide(true, -14.0, None, None, &rg, &[], 1);
        assert_eq!(a.source, GainSource::AlbumTag);
        assert!((a.gain_db + 4.0).abs() < 1e-9);
        // Sin nada: 0 dB.
        let n = decide(true, -14.0, None, None, &TagLoudness::default(), &[], 1);
        assert_eq!((n.gain_db, n.source), (0.0, GainSource::None));
    }

    #[test]
    fn parses_replaygain_strings() {
        assert_eq!(parse_db("-7.50 dB"), Some(-7.5));
        assert_eq!(parse_db("+2,3 dB"), Some(2.3));
        assert_eq!(parse_db("x"), None);
    }
}
