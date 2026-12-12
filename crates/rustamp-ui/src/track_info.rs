//! Ventana "Track Info" (Info de pista): carátula, etiquetas y todo el
//! análisis de la pista actual. Se pinta con el estilo del tema activo
//! (`ModalStyle`), así se ve igual de legible en los tres temas.

use std::path::{Path, PathBuf};

use image::RgbaImage;
use rustamp_skin::modal::ModalStyle;
use rustamp_skin::ui_font::{self, TextSize};
use rustamp_tools::analysis::FullAnalysis;
use rustamp_tools::online::OnlineInfo;

/// Datos del archivo que no dependen del análisis (se leen al cambiar de pista).
#[derive(Clone)]
pub struct TrackInfo {
    pub path: PathBuf,
    pub tags: Vec<(String, String)>,
    pub cover: Option<RgbaImage>,
    pub file_size: u64,
}

/// Lee etiquetas y carátula (en un hilo aparte: la carátula hay que decodificarla).
pub fn load_track_info(path: &Path) -> TrackInfo {
    let tags = rustamp_tools::tags::all_text_tags(path);
    let cover = rustamp_tools::tags::album_art(path)
        .and_then(|art| image::load_from_memory(&art.data).ok())
        .map(|img| img.thumbnail(320, 320).to_rgba8());
    TrackInfo {
        path: path.to_path_buf(),
        tags,
        cover,
        file_size: std::fs::metadata(path).map(|m| m.len()).unwrap_or(0),
    }
}

/// Estado del análisis para mostrar.
pub enum AnalysisView<'a> {
    Ready(&'a FullAnalysis),
    Running,
    Missing,
    Failed(&'a str),
    /// Pista remota (URL): no se analiza.
    Remote,
}

/// Rectángulo del botón "Analyze" (en coordenadas de la ventana, ya con scroll).
pub type Rect = (u32, u32, u32, u32);

/// Estado de la información online.
pub enum OnlineView<'a> {
    /// Desactivada por el usuario.
    Off,
    Loading,
    Ready(&'a OnlineInfo),
    /// Sin artista/título para buscar, o pista remota.
    Unavailable,
    Failed(&'a str),
}

/// Lo que se puede pulsar en la ventana.
#[derive(Debug, Clone, PartialEq)]
pub enum InfoAction {
    Analyze,
    /// Clic en la carátula (doble clic = verla en grande).
    Cover,
    ShowInFolder,
    ToggleOnline,
    OpenUrl(String),
}

pub struct InfoLayout {
    /// Alto total del contenido (para el scroll).
    pub content_h: u32,
    /// Zonas pulsables (coordenadas de ventana), ya recortadas al área visible.
    pub actions: Vec<(Rect, InfoAction)>,
}

/// Etiquetas que se muestran como "Credits" (en este orden).
const CREDIT_TAGS: &[&str] = &[
    "Year",
    "Release date",
    "Original date",
    "Composer",
    "Lyricist",
    "Writer",
    "Original lyricist",
    "Original artist",
    "Performer",
    "Conductor",
    "Arranger",
    "Producer",
    "Engineer",
    "Mix engineer",
    "Remixer",
    "Label",
    "Catalog number",
    "ISRC",
    "Work",
    "Mood",
    "Language",
];

const COVER: u32 = 112;

/// Pinta el contenido debajo de la barra de título (`top`), desplazado
/// `scroll` píxeles. Devuelve el alto total y dónde quedó el botón.
pub fn paint(
    img: &mut RgbaImage,
    style: &ModalStyle,
    scale: u32,
    top: u32,
    scroll: u32,
    title: &str,
    info: Option<&TrackInfo>,
    analysis: AnalysisView<'_>,
    online: OnlineView<'_>,
    playback: &[(String, String)],
) -> InfoLayout {
    let s = scale.max(1);
    let sp = |v: u32| v * s / 100;
    let (w, h) = (img.width(), img.height());
    // Fondo del área de contenido.
    ModalStyle::fill(img, 0, top, w, h.saturating_sub(top), style.panel);
    // Lienzo alto aparte para poder desplazar y recortar fácil.
    let canvas_h = sp(2400);
    let mut canvas = RgbaImage::from_pixel(w, canvas_h, image::Rgba(style.panel));
    let pad = sp(14);
    let face = style.typography.typeface;
    let body_px = ui_font::ui_px_sized(face, s, TextSize::Body);
    let cap_px = ui_font::ui_px_sized(face, s, TextSize::Caption);
    let line = sp(19).max(body_px as u32 + sp(4));
    let mut y = sp(10);

    // --- Cabecera: carátula + título/artista/álbum ---
    let cover_sz = sp(COVER);
    let mut cover_rect: Option<Rect> = None;
    match info.and_then(|i| i.cover.as_ref()) {
        Some(cover) => {
            let scaled = image::imageops::resize(cover, cover_sz, cover_sz, image::imageops::FilterType::Triangle);
            image::imageops::overlay(&mut canvas, &scaled, pad as i64, y as i64);
            cover_rect = Some((pad, y, cover_sz, cover_sz));
        }
        None => {
            ModalStyle::fill(&mut canvas, pad, y, cover_sz, cover_sz, style.input_bg);
            let label = "No cover";
            let tw = ui_font::measure_text(face, label, cap_px) as u32;
            style.draw_caption(&mut canvas, pad + cover_sz.saturating_sub(tw) / 2, y + cover_sz / 2 - sp(6), label, style.muted, s);
        }
    }
    let tx = pad + cover_sz + sp(12);
    let tw_max = w.saturating_sub(tx + pad);
    let tag = |k: &str| info.and_then(|i| i.tags.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str()));
    let head_title = tag("Title").unwrap_or(title);
    style.draw_body(&mut canvas, tx, y, &fit(face, head_title, body_px, tw_max), style.text, s);
    let mut hy = y + line;
    for (key, color) in [("Artist", style.text), ("Album", style.muted), ("Year", style.muted), ("Genre", style.muted)] {
        if let Some(v) = tag(key) {
            style.draw_caption(&mut canvas, tx, hy, &fit(face, v, cap_px, tw_max), color, s);
            hy += line - sp(3);
        }
    }
    // Estado del análisis + botón.
    let (status, can_run) = match &analysis {
        AnalysisView::Ready(a) => (format!("Analyzed · {}", a.status()), true),
        AnalysisView::Running => ("Analyzing…".to_string(), false),
        AnalysisView::Missing => ("Not analyzed yet".to_string(), true),
        AnalysisView::Failed(e) => (format!("Analysis failed: {e}"), true),
        AnalysisView::Remote => ("Remote track: no analysis".to_string(), false),
    };
    let by = (y + cover_sz).saturating_sub(sp(22)).max(hy);
    let bw = sp(86);
    let bh = sp(20);
    let mut actions: Vec<(Rect, InfoAction)> = Vec::new();
    if let Some(r) = cover_rect {
        actions.push((r, InfoAction::Cover));
    }
    if can_run {
        style.paint_button(&mut canvas, tx, by, bw, bh, false);
        let label = "Analyze";
        let lw = ui_font::measure_text(face, label, cap_px) as u32;
        style.draw_caption(&mut canvas, tx + bw.saturating_sub(lw) / 2, by + bh.saturating_sub(cap_px as u32) / 2, label, style.accent, s);
        actions.push(((tx, by, bw, bh), InfoAction::Analyze));
    }
    let sx = if can_run { tx + bw + sp(8) } else { tx };
    style.draw_caption(&mut canvas, sx, by + sp(5), &fit(face, &status, cap_px, w.saturating_sub(sx + pad)), style.muted, s);
    y += cover_sz.max(by + bh - y) + sp(14);

    // --- Secciones ---
    let value_x = pad + sp(128);
    let value_w = w.saturating_sub(value_x + pad);
    let section = |canvas: &mut RgbaImage, y: &mut u32, name: &str, rows: &[(String, String)]| {
        if rows.is_empty() {
            return;
        }
        style.paint_divider(canvas, pad, *y, w - 2 * pad, sp(1).max(1));
        *y += sp(6);
        style.draw_caption(canvas, pad, *y, name, style.accent, s);
        *y += line;
        for (k, v) in rows {
            style.draw_caption(canvas, pad, *y + sp(1), &fit(face, k, cap_px, value_x - pad - sp(6)), style.muted, s);
            style.draw_body(canvas, value_x, *y, &fit(face, v, body_px, value_w), style.text, s);
            *y += line;
        }
        *y += sp(6);
    };
    let opt = |v: Option<f64>, unit: &str| v.map(|v| format!("{v:.1} {unit}"));
    let push = |rows: &mut Vec<(String, String)>, k: &str, v: Option<String>| {
        if let Some(v) = v {
            rows.push((k.to_string(), v));
        }
    };
    // Créditos que vienen en las etiquetas del archivo.
    let tag_credits: Vec<(String, String)> = CREDIT_TAGS
        .iter()
        .filter_map(|k| tag(k).map(|v| (k.to_string(), v.lines().next().unwrap_or("").trim().to_string())))
        .filter(|(_, v)| !v.is_empty())
        .collect();
    section(&mut canvas, &mut y, "Credits", &tag_credits);

    // Lo que el reproductor aplica ahora (normalize, transponer).
    section(&mut canvas, &mut y, "Playback", playback);

    if let AnalysisView::Ready(a) = &analysis {
        let mut tempo = Vec::new();
        push(&mut tempo, "BPM", a.bpm.map(|b| match a.bpm_confidence {
            Some(c) => format!("{b:.1}  ({})", confidence_word(c, 0.15, 0.35)),
            None => format!("{b:.1}"),
        }));
        push(&mut tempo, "Key", a.key.as_ref().map(|k| match (&a.camelot, a.key_confidence) {
            (Some(cam), Some(c)) => format!("{k} · {cam}  ({})", confidence_word(c, 0.5, 0.7)),
            (Some(cam), None) => format!("{k} · {cam}"),
            _ => k.clone(),
        }));
        section(&mut canvas, &mut y, "Tempo & key", &tempo);

        let mut loud = Vec::new();
        push(&mut loud, "Loudness", opt(a.lufs, "LUFS"));
        push(&mut loud, "Loudness range", opt(a.lra, "LU"));
        push(&mut loud, "True peak", opt(a.true_peak_db, "dBTP"));
        push(&mut loud, "Sample peak", opt(a.sample_peak_db, "dBFS"));
        push(&mut loud, "RMS", opt(a.rms_db, "dBFS"));
        push(&mut loud, "Crest factor", opt(a.crest_db, "dB"));
        push(&mut loud, "Dynamic range", a.dynamic_range_db.map(|v| format!("DR{:.0}", v.max(0.0))));
        push(&mut loud, "Track gain", a.replaygain_db.map(|v| format!("{v:+.1} dB (ReplayGain)")));
        section(&mut canvas, &mut y, "Loudness", &loud);

        let mut st = Vec::new();
        push(&mut st, "Status", Some(a.status()));
        push(&mut st, "Silence start", Some(format!("{:.2} s", a.silence_start_s)));
        push(&mut st, "Silence end", Some(format!("{:.2} s", a.silence_end_s)));
        push(&mut st, "Clipping", Some(if a.clipping_events == 0 { "none".into() } else { format!("{} events", a.clipping_events) }));
        push(&mut st, "Decode errors", Some(a.decode_errors.to_string()));
        section(&mut canvas, &mut y, "Status", &st);
    }

    // Archivo (técnico).
    let mut file = Vec::new();
    if let AnalysisView::Ready(a) = &analysis {
        push(&mut file, "Format", Some(format!("{} ({})", a.codec, a.container)));
        push(&mut file, "Duration", Some(format_duration(a.duration_s)));
        push(&mut file, "Sample rate", Some(format!("{} Hz", a.sample_rate)));
        push(&mut file, "Channels", Some(match a.channels { 1 => "1 (mono)".into(), 2 => "2 (stereo)".into(), n => n.to_string() }));
        push(&mut file, "Bit depth", a.bits_per_sample.map(|b| format!("{b} bit")));
        push(&mut file, "Bitrate", a.bitrate_kbps.map(|b| format!("{b} kbps (avg)")));
    }
    if let Some(i) = info {
        push(&mut file, "Size", Some(format_bytes(i.file_size)));
        push(&mut file, "File", Some(fit_left(face, &i.path.display().to_string(), body_px, value_w)));
    }
    let file_header_y = y + sp(6);
    section(&mut canvas, &mut y, "File", &file);
    if info.is_some() {
        // Botón "Show in folder" a la derecha del título de la sección.
        let label = "Show in folder";
        let lw = ui_font::measure_text(face, label, cap_px) as u32;
        let bw = lw + sp(34);
        let bh = sp(20);
        let bx = w.saturating_sub(pad + bw);
        let by = file_header_y.saturating_sub(sp(3));
        style.paint_button(&mut canvas, bx, by, bw, bh, false);
        folder_glyph(&mut canvas, bx + sp(8), by + sp(5), sp(16), sp(11), style.accent);
        style.draw_caption(&mut canvas, bx + sp(28), by + bh.saturating_sub(cap_px as u32) / 2, label, style.accent, s);
        actions.push(((bx, by, bw, bh), InfoAction::ShowInFolder));
    }

    // --- Información online (MusicBrainz + Wikipedia) ---
    {
        style.paint_divider(&mut canvas, pad, y, w - 2 * pad, sp(1).max(1));
        y += sp(6);
        style.draw_caption(&mut canvas, pad, y, "Online", style.accent, s);
        // Interruptor ON/OFF a la derecha.
        let on = !matches!(online, OnlineView::Off);
        let label = if on { "Online info: ON" } else { "Online info: OFF" };
        let lw = ui_font::measure_text(face, label, cap_px) as u32;
        let bw = lw + sp(16);
        let bh = sp(20);
        let bx = w.saturating_sub(pad + bw);
        let by = y.saturating_sub(sp(3));
        style.paint_button(&mut canvas, bx, by, bw, bh, false);
        style.draw_caption(&mut canvas, bx + sp(8), by + bh.saturating_sub(cap_px as u32) / 2, label, if on { style.accent } else { style.muted }, s);
        actions.push(((bx, by, bw, bh), InfoAction::ToggleOnline));
        y += line + sp(4);
        let note = |canvas: &mut RgbaImage, y: &mut u32, text: &str| {
            style.draw_caption(canvas, pad, *y, &fit(face, text, cap_px, w - 2 * pad), style.muted, s);
            *y += line;
        };
        match &online {
            OnlineView::Off => note(&mut canvas, &mut y, "Turn it on to look up credits and the artist bio (MusicBrainz, Wikipedia)."),
            OnlineView::Loading => note(&mut canvas, &mut y, "Looking up MusicBrainz and Wikipedia…"),
            OnlineView::Unavailable => note(&mut canvas, &mut y, "Needs artist and title tags to search."),
            OnlineView::Failed(e) => note(&mut canvas, &mut y, &format!("Not available right now: {e} It will try again next time you open this track.")),
            OnlineView::Ready(o) if !o.found => note(&mut canvas, &mut y, "Not found on MusicBrainz."),
            OnlineView::Ready(o) => {
                let mut rows: Vec<(String, String)> = Vec::new();
                match (&o.release_title, &o.release_date) {
                    (Some(t), Some(d)) => rows.push(("First release".into(), format!("{t} ({d})"))),
                    (None, Some(d)) => rows.push(("First release".into(), d.clone())),
                    (Some(t), None) => rows.push(("First release".into(), t.clone())),
                    _ => {}
                }
                if let Some(l) = &o.label {
                    rows.push(("Label".into(), l.clone()));
                }
                for (role, names) in &o.credits {
                    rows.push((role.clone(), names.clone()));
                }
                if !o.genres.is_empty() {
                    rows.push(("Genres".into(), o.genres.join(", ")));
                }
                let about: Vec<&str> = [o.artist_country.as_deref(), o.artist_active.as_deref()]
                    .into_iter()
                    .flatten()
                    .collect();
                if let Some(n) = &o.artist_name {
                    rows.push(("Artist".into(), if about.is_empty() { n.clone() } else { format!("{n} · {}", about.join(" · ")) }));
                }
                for (k, v) in &rows {
                    style.draw_caption(&mut canvas, pad, y + sp(1), &fit(face, k, cap_px, value_x - pad - sp(6)), style.muted, s);
                    style.draw_body(&mut canvas, value_x, y, &fit(face, v, body_px, value_w), style.text, s);
                    y += line;
                }
                if let Some(summary) = &o.artist_summary {
                    y += sp(6);
                    for l in wrap(face, summary, body_px, w - 2 * pad).into_iter().take(14) {
                        style.draw_body(&mut canvas, pad, y, &l, style.text, s);
                        y += line;
                    }
                }
                y += sp(6);
                // Enlaces y atribución.
                let mut lx = pad;
                for (label, url) in [
                    ("Wikipedia ↗", o.wikipedia_url.as_ref()),
                    ("MusicBrainz ↗", o.recording_url.as_ref()),
                ] {
                    let Some(url) = url else { continue };
                    let lw = ui_font::measure_text(face, label, cap_px) as u32;
                    style.draw_caption(&mut canvas, lx, y, label, style.accent, s);
                    ModalStyle::fill(&mut canvas, lx, y + cap_px as u32 + sp(1), lw, sp(1).max(1), style.accent);
                    actions.push(((lx, y.saturating_sub(sp(2)), lw, cap_px as u32 + sp(6)), InfoAction::OpenUrl(url.clone())));
                    lx += lw + sp(16);
                }
                y += line;
                if o.artist_summary.is_some() {
                    note(&mut canvas, &mut y, "Bio text from Wikipedia, CC BY-SA 4.0. Credits from MusicBrainz (CC0).");
                }
            }
        }
        y += sp(6);
    }

    // Todas las etiquetas.
    if let Some(i) = info {
        let tags: Vec<(String, String)> = i
            .tags
            .iter()
            .map(|(k, v)| {
                let one_line = v.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
                let more = if v.lines().filter(|l| !l.trim().is_empty()).count() > 1 { " …" } else { "" };
                (k.clone(), format!("{one_line}{more}"))
            })
            .collect();
        if tags.is_empty() {
            section(&mut canvas, &mut y, "Tags", &[("Tags".into(), "none".into())]);
        } else {
            section(&mut canvas, &mut y, "Tags", &tags);
        }
    }

    let content_h = (y + sp(8)).min(canvas_h);
    // Copiar la parte visible.
    let view_h = h.saturating_sub(top);
    let max_scroll = content_h.saturating_sub(view_h);
    let scroll = scroll.min(max_scroll);
    for py in 0..view_h.min(content_h.saturating_sub(scroll)) {
        let src_y = py + scroll;
        for px in 0..w {
            img.put_pixel(px, top + py, *canvas.get_pixel(px, src_y));
        }
    }
    // Barra de desplazamiento.
    if content_h > view_h && view_h > 0 {
        let sb_w = sp(4).max(3);
        let sb_x = w - sb_w - sp(3);
        let thumb_h = (view_h as u64 * view_h as u64 / content_h as u64).max(sp(16) as u64) as u32;
        let travel = view_h.saturating_sub(thumb_h);
        let thumb_y = top + if max_scroll > 0 { travel * scroll / max_scroll } else { 0 };
        ModalStyle::fill(img, sb_x, top, sb_w, view_h, style.input_bg);
        ModalStyle::fill(img, sb_x, thumb_y, sb_w, thumb_h, style.accent);
    }
    let actions = actions
        .into_iter()
        .filter_map(|((x, by, bw, bh), a)| {
            let wy = (top + by).checked_sub(scroll)?;
            (wy >= top && wy + bh <= h).then_some(((x, wy, bw, bh), a))
        })
        .collect();
    InfoLayout { content_h, actions }
}

/// Icono de carpeta dibujado a mano (pestaña + cuerpo).
fn folder_glyph(img: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, c: [u8; 4]) {
    let tab_h = (h / 4).max(2);
    ModalStyle::fill(img, x, y, w * 2 / 5, tab_h + 1, c);
    ModalStyle::fill(img, x, y + tab_h, w, h.saturating_sub(tab_h), c);
}

/// Parte un texto en líneas que caben en `max_w`.
pub(crate) fn wrap(face: ui_font::UiTypeface, text: &str, px: f32, max_w: u32) -> Vec<String> {
    let mut lines = Vec::new();
    for para in text.lines() {
        let mut cur = String::new();
        for word in para.split_whitespace() {
            let next = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
            if ui_font::measure_text(face, &next, px) as u32 <= max_w || cur.is_empty() {
                cur = next;
            } else {
                lines.push(std::mem::take(&mut cur));
                cur = word.to_string();
            }
        }
        if !cur.is_empty() {
            lines.push(cur);
        }
    }
    lines
}

fn confidence_word(c: f64, low: f64, high: f64) -> &'static str {
    if c >= high {
        "clear"
    } else if c >= low {
        "likely"
    } else {
        "uncertain"
    }
}

fn format_duration(secs: f64) -> String {
    let total = secs.round() as u64;
    format!("{}:{:02} ({secs:.1} s)", total / 60, total % 60)
}

fn format_bytes(bytes: u64) -> String {
    if bytes >= 1 << 20 {
        format!("{:.1} MB", bytes as f64 / (1 << 20) as f64)
    } else {
        format!("{} KB", bytes / 1024)
    }
}

/// Recorta por la derecha con "…" para que quepa en `max_w`.
pub(crate) fn fit(face: ui_font::UiTypeface, text: &str, px: f32, max_w: u32) -> String {
    if ui_font::measure_text(face, text, px) as u32 <= max_w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut n = chars.len();
    while n > 0 {
        let candidate: String = chars[..n].iter().collect::<String>() + "…";
        if ui_font::measure_text(face, &candidate, px) as u32 <= max_w {
            return candidate;
        }
        n -= 1;
    }
    "…".into()
}

/// Recorta por la izquierda (rutas: se ve el final, el nombre del archivo).
pub(crate) fn fit_left(face: ui_font::UiTypeface, text: &str, px: f32, max_w: u32) -> String {
    if ui_font::measure_text(face, text, px) as u32 <= max_w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut start = 0;
    while start < chars.len() {
        let candidate: String = "…".to_string() + &chars[start..].iter().collect::<String>();
        if ui_font::measure_text(face, &candidate, px) as u32 <= max_w {
            return candidate;
        }
        start += 1;
    }
    "…".into()
}
