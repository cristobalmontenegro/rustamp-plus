//! Ventana de letras: sincronizadas (la línea actual resaltada y centrada,
//! clic en una línea = ir a ese momento) o de texto plano (con rueda).
//! Abajo, una barra de desfase (−10…+10 s) por si la letra va adelantada o
//! atrasada.

use image::RgbaImage;
use rustamp_skin::modal::ModalStyle;
use rustamp_skin::ui_font::{self, TextSize};
use rustamp_tools::lyrics::Lyrics;

use crate::track_info::{fit, wrap};

pub type Rect = (u32, u32, u32, u32);

/// Rango del desfase (ms).
pub const OFFSET_MAX_MS: i64 = 10_000;

#[derive(Debug, Clone, PartialEq)]
pub enum LyricsAction {
    Seek(u64),
    ToggleOnline,
    Save,
    ConfirmSave,
    CancelSave,
    Retry,
}

pub enum LyricsState<'a> {
    NoTrack,
    Loading,
    NotFound,
    Failed(&'a str),
    Ready(&'a Lyrics),
}

pub struct LyricsInput<'a> {
    pub state: LyricsState<'a>,
    pub title: &'a str,
    /// Posición de reproducción con el desfase ya aplicado.
    pub pos_ms: i64,
    pub offset_ms: i64,
    pub online: bool,
    /// Se puede guardar como .lrc (vino de internet o de etiquetas y aún no
    /// hay .lrc junto a la canción).
    pub can_save: bool,
    pub confirm_save: Option<&'a str>,
    /// Desplazamiento manual (letras sin tiempos), en px.
    pub scroll: u32,
}

pub struct LyricsLayout {
    pub actions: Vec<(Rect, LyricsAction)>,
    /// Barra de desfase (para arrastrar).
    pub slider: Rect,
    /// Alto del texto (letras sin tiempos) y del área visible.
    pub content_h: u32,
    pub view_h: u32,
}

/// Desfase ↔ posición 0..1 de la barra.
pub fn offset_ratio(ms: i64) -> f64 {
    (ms + OFFSET_MAX_MS) as f64 / (2 * OFFSET_MAX_MS) as f64
}

pub fn offset_from_ratio(r: f64) -> i64 {
    let ms = r.clamp(0.0, 1.0) * (2 * OFFSET_MAX_MS) as f64 - OFFSET_MAX_MS as f64;
    ((ms / 100.0).round() * 100.0) as i64
}

pub fn offset_label(ms: i64) -> String {
    if ms == 0 {
        "0.0 s".into()
    } else {
        format!("{:+.1} s", ms as f64 / 1000.0)
    }
}

fn button(img: &mut RgbaImage, style: &ModalStyle, r: Rect, label: &str, on: bool, s: u32) {
    let (x, y, w, h) = r;
    if on {
        ModalStyle::fill(img, x, y, w, h, style.selected);
    } else {
        style.paint_button(img, x, y, w, h, false);
    }
    let face = style.typography.typeface;
    let px = ui_font::ui_px_sized(face, s, TextSize::Caption);
    let lw = ui_font::measure_text(face, label, px) as u32;
    style.draw_caption(
        img,
        x + w.saturating_sub(lw) / 2,
        y + h.saturating_sub(px as u32) / 2,
        label,
        if on { style.accent } else { style.text },
        s,
    );
}

pub fn paint(img: &mut RgbaImage, style: &ModalStyle, scale: u32, top: u32, input: &LyricsInput<'_>) -> LyricsLayout {
    let s = scale.max(1);
    let sp = |v: u32| v * s / 100;
    let (w, h) = (img.width(), img.height());
    ModalStyle::fill(img, 0, top, w, h.saturating_sub(top), style.panel);
    let face = style.typography.typeface;
    let body_px = ui_font::ui_px_sized(face, s, TextSize::Body);
    let cap_px = ui_font::ui_px_sized(face, s, TextSize::Caption);
    let pad = sp(12);
    let mut actions = Vec::new();

    // --- Cabecera: título, origen y botones ---
    let hy = top + sp(8);
    let bh = sp(20);
    let online_w = sp(88);
    let save_w = sp(72);
    let online_r = (w.saturating_sub(pad + online_w), hy, online_w, bh);
    let save_r = (online_r.0.saturating_sub(sp(6) + save_w), hy, save_w, bh);
    let right_edge = if input.can_save { save_r.0 } else { online_r.0 };
    let title_w = right_edge.saturating_sub(pad + sp(8));
    style.draw_body(img, pad, hy + sp(2), &fit(face, input.title, body_px, title_w), style.text, s);
    let status = match &input.state {
        LyricsState::NoTrack => "No track playing".to_string(),
        LyricsState::Loading => {
            if input.online {
                "Searching (files, tags, LRCLIB)…".into()
            } else {
                "Searching (files and tags)…".into()
            }
        }
        LyricsState::NotFound => {
            if input.online {
                "No lyrics found".into()
            } else {
                "No lyrics in a .lrc file or tags · turn Online on to search LRCLIB".into()
            }
        }
        LyricsState::Failed(e) => format!("Online search failed: {e}"),
        LyricsState::Ready(l) => format!(
            "{} · {}",
            l.source.label(),
            if l.synced() { "synced" } else { "not synced" }
        ),
    };
    style.draw_caption(img, pad, hy + bh + sp(4), &fit(face, &status, cap_px, w.saturating_sub(2 * pad)), style.muted, s);
    button(img, style, online_r, if input.online { "Online: ON" } else { "Online: OFF" }, input.online, s);
    actions.push((online_r, LyricsAction::ToggleOnline));
    if input.can_save {
        button(img, style, save_r, "Save .lrc", false, s);
        actions.push((save_r, LyricsAction::Save));
    }
    if matches!(input.state, LyricsState::Failed(_)) {
        let retry = (pad, hy + bh + sp(20), sp(60), bh);
        button(img, style, retry, "Retry", false, s);
        actions.push((retry, LyricsAction::Retry));
    }

    // --- Confirmación de guardar ---
    let mut area_top = top + sp(58);
    if let Some(name) = input.confirm_save {
        let cy = area_top;
        let ch = sp(44);
        style.paint_panel(img, pad, cy, w - 2 * pad, ch, Some(style.accent));
        let q = format!("Save \"{name}\" next to the song? (never overwrites)");
        style.draw_caption(img, pad + sp(8), cy + sp(6), &fit(face, &q, cap_px, w - 2 * pad - sp(16)), style.text, s);
        let yes = (pad + sp(8), cy + sp(20), sp(64), sp(18));
        let no = (yes.0 + yes.2 + sp(6), yes.1, sp(64), sp(18));
        button(img, style, yes, "Save", false, s);
        button(img, style, no, "Cancel", false, s);
        actions.push((yes, LyricsAction::ConfirmSave));
        actions.push((no, LyricsAction::CancelSave));
        area_top = cy + ch + sp(6);
    }

    // --- Pie: desfase ---
    let foot_h = sp(40);
    let foot_y = h.saturating_sub(foot_h);
    style.paint_divider(img, pad, foot_y, w - 2 * pad, sp(1).max(1));
    style.draw_caption(img, pad, foot_y + sp(6), "Offset (if the lyrics run early or late)", style.muted, s);
    let val = offset_label(input.offset_ms);
    let vw = ui_font::measure_text(face, &val, cap_px) as u32;
    style.draw_caption(img, w - pad - vw, foot_y + sp(6), &val, style.text, s);
    let bar = (pad, foot_y + sp(24), w - 2 * pad, sp(6));
    ModalStyle::fill(img, bar.0, bar.1, bar.2, bar.3, style.input_bg);
    let ratio = offset_ratio(input.offset_ms);
    let mid = bar.0 + bar.2 / 2;
    let knob_x = bar.0 + (bar.2 as f64 * ratio) as u32;
    let (a, b) = if knob_x < mid { (knob_x, mid) } else { (mid, knob_x) };
    ModalStyle::fill(img, a, bar.1, b - a, bar.3, style.accent);
    ModalStyle::fill(img, mid.saturating_sub(sp(1)), bar.1.saturating_sub(sp(3)), sp(2).max(1), bar.3 + sp(6), style.muted);
    let kw = sp(8);
    ModalStyle::fill(img, knob_x.saturating_sub(kw / 2), bar.1.saturating_sub(sp(4)), kw, bar.3 + sp(8), style.text);
    let slider = (bar.0, bar.1.saturating_sub(sp(8)), bar.2, bar.3 + sp(16));

    // --- Letras ---
    let area_bottom = foot_y.saturating_sub(sp(4));
    let view_h = area_bottom.saturating_sub(area_top);
    let LyricsState::Ready(lyrics) = &input.state else {
        return LyricsLayout { actions, slider, content_h: 0, view_h };
    };
    let line_h = sp(22).max(body_px as u32 + sp(6));
    let max_w = w.saturating_sub(2 * pad + sp(8));
    // Cada línea de la letra puede ocupar varias líneas en pantalla.
    let mut rows: Vec<(usize, String)> = Vec::new();
    for (i, l) in lyrics.lines.iter().enumerate() {
        if l.text.is_empty() {
            rows.push((i, String::new()));
            continue;
        }
        for part in wrap(face, &l.text, body_px, max_w) {
            rows.push((i, part));
        }
    }
    let content_h = rows.len() as u32 * line_h;
    let current = if lyrics.synced() { lyrics.current_line(input.pos_ms) } else { None };
    let scroll = if lyrics.synced() {
        // La línea actual a un 40 % del alto del área.
        let first_row = current.and_then(|c| rows.iter().position(|(i, _)| *i == c)).unwrap_or(0) as u32;
        (first_row * line_h).saturating_sub(view_h * 2 / 5)
    } else {
        input.scroll.min(content_h.saturating_sub(view_h))
    };
    for (r, (idx, text)) in rows.iter().enumerate() {
        let ry = (r as u32 * line_h) as i64 - scroll as i64;
        if ry < 0 || ry as u32 + line_h > view_h {
            continue;
        }
        let y = area_top + ry as u32;
        let line = &lyrics.lines[*idx];
        let is_current = current == Some(*idx);
        let color = match (current, line.time_ms) {
            _ if is_current => style.accent,
            (Some(c), Some(_)) if *idx < c => style.muted,
            _ => style.text,
        };
        if is_current {
            ModalStyle::fill(img, pad, y, w - 2 * pad, line_h, style.selected);
        }
        let tw = ui_font::measure_text(face, text, body_px) as u32;
        style.draw_body(img, (w.saturating_sub(tw)) / 2, y + line_h.saturating_sub(body_px as u32) / 2, text, color, s);
        if let Some(t) = line.time_ms {
            actions.push(((pad, y, w - 2 * pad, line_h), LyricsAction::Seek(t)));
        }
    }
    LyricsLayout { actions, slider, content_h, view_h }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offset_slider_maps_both_ways() {
        assert_eq!(offset_from_ratio(0.5), 0);
        assert_eq!(offset_from_ratio(0.0), -10_000);
        assert_eq!(offset_from_ratio(1.0), 10_000);
        assert_eq!(offset_from_ratio(offset_ratio(1_300)), 1_300);
        assert_eq!(offset_label(-500), "-0.5 s");
    }
}
