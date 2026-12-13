//! Ventana DJ: el modo DJ (ON/OFF), cuántos compases dura la mezcla, el
//! intercambio de graves y los puntos de mezcla de la pista que suena (su
//! salida) y de la siguiente (su entrada), sobre la forma de onda con la
//! rejilla de compases. Clic o arrastre en una pista mueve su punto más
//! cercano; siempre cae en un compás.

use image::RgbaImage;
use rustamp_skin::modal::ModalStyle;
use rustamp_skin::ui_font::{self, TextSize};

use crate::track_info::fit;

pub type Rect = (u32, u32, u32, u32);

#[derive(Debug, Clone, PartialEq)]
pub enum DjAction {
    Toggle,
    BassSwap,
    /// Franja de la pista `slot` (0 = la que suena, 1 = la siguiente).
    CueStrip(usize),
    /// Volver a los puntos automáticos de la pista `slot`.
    CueReset(usize),
}

pub struct DjInput<'a> {
    pub enabled: bool,
    pub bars: u32,
    /// Segundos aproximados de esa mezcla (al tempo actual).
    pub bars_s: Option<f64>,
    pub bass_swap: bool,
    pub status: &'a str,
    pub cues: &'a [DjCueView<'a>],
}

pub struct DjLayout {
    pub actions: Vec<(Rect, DjAction)>,
    /// Barra de compases (para arrastrar).
    pub slider: Rect,
}

/// Puntos de mezcla DJ de una pista, para dibujar y editar.
pub struct DjCueView<'a> {
    /// "This track" / "Next: título".
    pub label: String,
    pub duration_s: f64,
    /// Pulsos (s) y primer tiempo fuerte.
    pub beats: &'a [f64],
    pub downbeat: usize,
    /// Forma de onda resumida (`analysis::WAVE_PER_S` puntos por s).
    pub wave: &'a [u8],
    /// Entrada y salida efectivas (s) y si las eligió el usuario.
    pub in_s: Option<f64>,
    pub out_s: Option<f64>,
    pub in_manual: bool,
    pub out_manual: bool,
    /// Cuánto dura la mezcla (s) desde la salida.
    pub fade_s: f64,
    pub bpm: Option<f64>,
    /// Posición de reproducción (solo la pista que suena).
    pub position_s: Option<f64>,
}

/// Color del punto de salida (el de entrada usa el acento del tema).
const OUT_COLOR: [u8; 4] = [235, 135, 60, 255];


/// Posición 0..1 de `bars` en la barra (paradas 4, 8, 16, 32).
pub fn bars_ratio(bars: u32) -> f64 {
    let all = rustamp_core::dj::DJ_BARS;
    let i = all.iter().position(|b| *b == bars).unwrap_or(1);
    i as f64 / (all.len() - 1) as f64
}

/// Compases de la parada más cercana a `ratio`.
pub fn bars_from_ratio(ratio: f64) -> u32 {
    let all = rustamp_core::dj::DJ_BARS;
    let n = all.len() - 1;
    all[((ratio.clamp(0.0, 1.0) * n as f64).round() as usize).min(n)]
}

fn button(img: &mut RgbaImage, style: &ModalStyle, r: Rect, label: &str, on: bool, s: u32) {
    let sp = |v: u32| v * s / 100;
    let face = style.typography.typeface;
    let cap_px = ui_font::ui_px_sized(face, s, TextSize::Caption);
    if on {
        // Encendido: relleno del color de acento (como los interruptores).
        ModalStyle::fill(img, r.0, r.1, r.2, r.3, style.accent);
    } else {
        style.paint_button(img, r.0, r.1, r.2, r.3, false);
    }
    let lw = ui_font::measure_text(face, label, cap_px) as u32;
    let _ = sp;
    style.draw_caption(img, r.0 + r.2.saturating_sub(lw) / 2, r.1 + r.3.saturating_sub(cap_px as u32) / 2, label, if on { style.panel } else { style.accent }, s);
}

pub fn paint(img: &mut RgbaImage, style: &ModalStyle, scale: u32, top: u32, input: &DjInput<'_>) -> DjLayout {
    let s = scale.max(1);
    let sp = |v: u32| v * s / 100;
    let (w, h) = (img.width(), img.height());
    ModalStyle::fill(img, 0, top, w, h.saturating_sub(top), style.panel);
    let face = style.typography.typeface;
    let cap_px = ui_font::ui_px_sized(face, s, TextSize::Caption);
    let pad = sp(12);
    let mut actions = Vec::new();

    // --- Cabecera: DJ ON/OFF, graves, estado ---
    let hy = top + sp(8);
    let bh = sp(20);
    let on_r = (pad, hy, sp(78), bh);
    button(img, style, on_r, if input.enabled { "DJ mode: ON" } else { "DJ mode: OFF" }, input.enabled, s);
    actions.push((on_r, DjAction::Toggle));
    let bass_label = if input.bass_swap { "Bass: swap halfway" } else { "Bass: fade together" };
    let bw = ui_font::measure_text(face, bass_label, cap_px) as u32 + sp(16);
    let bass_r = (w.saturating_sub(pad + bw), hy, bw, bh);
    button(img, style, bass_r, bass_label, false, s);
    actions.push((bass_r, DjAction::BassSwap));
    let status = if input.enabled {
        if input.status.is_empty() { "Waiting for the next mix…" } else { input.status }
    } else {
        "Turn it on to mix with the beats lined up (needs Mix ON)"
    };
    style.draw_caption(img, pad, hy + bh + sp(5), &fit(face, status, cap_px, w.saturating_sub(2 * pad)), style.muted, s);

    // --- Compases ---
    let sy = hy + bh + sp(26);
    style.draw_caption(img, pad, sy, "Mix length", style.muted, s);
    let val = match input.bars_s {
        Some(t) => format!("{} bars (~{t:.0} s)", input.bars),
        None => format!("{} bars", input.bars),
    };
    let vw = ui_font::measure_text(face, &val, cap_px) as u32;
    style.draw_caption(img, w - pad - vw, sy, &val, style.text, s);
    let bar = (pad, sy + sp(18), w - 2 * pad, sp(6));
    ModalStyle::fill(img, bar.0, bar.1, bar.2, bar.3, style.input_bg);
    let ratio = bars_ratio(input.bars);
    let knob_x = bar.0 + (bar.2.saturating_sub(1) as f64 * ratio) as u32;
    ModalStyle::fill(img, bar.0, bar.1, knob_x - bar.0, bar.3, style.accent);
    for (i, b) in rustamp_core::dj::DJ_BARS.iter().enumerate() {
        let x = bar.0 + (bar.2.saturating_sub(1) as f64 * i as f64 / 3.0) as u32;
        ModalStyle::fill(img, x.saturating_sub(sp(1) / 2), bar.1.saturating_sub(sp(3)), sp(1).max(1), bar.3 + sp(6), style.muted);
        let t = b.to_string();
        let tw = ui_font::measure_text(face, &t, cap_px) as u32;
        let tx = x.saturating_sub(tw / 2).clamp(bar.0, bar.0 + bar.2 - tw);
        style.draw_caption(img, tx, bar.1 + bar.3 + sp(4), &t, style.muted, s);
    }
    let kw = sp(8);
    ModalStyle::fill(img, knob_x.saturating_sub(kw / 2), bar.1.saturating_sub(sp(4)), kw, bar.3 + sp(8), style.text);
    let slider = (bar.0, bar.1.saturating_sub(sp(8)), bar.2, bar.3 + sp(16));

    // --- Puntos de mezcla ---
    let mut y = bar.1 + bar.3 + sp(24);
    style.paint_divider(img, pad, y, w - 2 * pad, sp(1).max(1));
    y += sp(6);
    if input.cues.is_empty() {
        let msg = if input.enabled { "Analyzing the beats…" } else { "" };
        style.draw_caption(img, pad, y, msg, style.muted, s);
    } else {
        paint_cues(img, style, s, pad, &mut y, input.cues, &mut actions);
    }
    DjLayout { actions, slider }
}

fn mmss(t: f64) -> String {
    let t = t.max(0.0);
    format!("{}:{:04.1}", (t / 60.0) as u64, t % 60.0)
}

/// Por pista: forma de onda con la rejilla de
/// compases, la entrada (acento) y la salida (naranja) con su mezcla.
fn paint_cues(
    canvas: &mut RgbaImage,
    style: &ModalStyle,
    s: u32,
    pad: u32,
    y: &mut u32,
    dj: &[DjCueView<'_>],
    actions: &mut Vec<(Rect, DjAction)>,
) {
    let sp = |v: u32| v * s / 100;
    let w = canvas.width();
    let face = style.typography.typeface;
    let cap_px = ui_font::ui_px_sized(face, s, TextSize::Caption);
    let line = sp(19).max(ui_font::ui_px_sized(face, s, TextSize::Body) as u32 + sp(4));
    style.draw_caption(
        canvas,
        pad,
        *y,
        &fit(face, "Click or drag: In = where it starts, Out = where the mix starts (on a bar).", cap_px, w - 2 * pad),
        style.muted,
        s,
    );
    *y += line;
    let strip_w = w.saturating_sub(2 * pad);
    let strip_h = sp(46);
    for (slot, v) in dj.iter().enumerate() {
        // Título + botón Auto.
        style.draw_body(canvas, pad, *y, &fit(face, &v.label, cap_px, strip_w.saturating_sub(sp(90))), style.text, s);
        if v.in_manual || v.out_manual {
            let label = "Reset to auto";
            let lw = ui_font::measure_text(face, label, cap_px) as u32;
            let bw = lw + sp(14);
            let bh = sp(18);
            let bx = w.saturating_sub(pad + bw);
            let by = y.saturating_sub(sp(2));
            style.paint_button(canvas, bx, by, bw, bh, false);
            style.draw_caption(canvas, bx + sp(7), by + bh.saturating_sub(cap_px as u32) / 2, label, style.accent, s);
            actions.push(((bx, by, bw, bh), DjAction::CueReset(slot)));
        }
        *y += line;
        let (sx, sy) = (pad, *y);
        ModalStyle::fill(canvas, sx, sy, strip_w, strip_h, style.input_bg);
        let dur = v.duration_s.max(0.1);
        let x_of = |t: f64| sx + ((t / dur).clamp(0.0, 1.0) * (strip_w.saturating_sub(1)) as f64) as u32;
        // Mezcla de salida (zona) debajo de todo.
        if let Some(o) = v.out_s {
            let (a, b) = (x_of(o), x_of(o + v.fade_s));
            ModalStyle::fill(canvas, a, sy, (b - a).max(1), strip_h, mix(style.input_bg, OUT_COLOR, 0.22));
        }
        // Forma de onda.
        let mid = sy + strip_h / 2;
        let half = strip_h / 2 - sp(3);
        if !v.wave.is_empty() {
            for px in 0..strip_w {
                let t0 = px as f64 / strip_w as f64 * dur;
                let t1 = (px + 1) as f64 / strip_w as f64 * dur;
                let i0 = (t0 * rustamp_tools::analysis::WAVE_PER_S) as usize;
                let i1 = ((t1 * rustamp_tools::analysis::WAVE_PER_S) as usize).max(i0 + 1);
                let pk = v.wave[i0.min(v.wave.len())..i1.min(v.wave.len())].iter().copied().max().unwrap_or(0);
                let hh = (pk as u32 * half / 255).max(1);
                ModalStyle::fill(canvas, sx + px, mid - hh, 1, hh * 2, mix(style.input_bg, style.muted, 0.75));
            }
        }
        // Compases (marcas arriba; cada 8 compases más larga).
        let mut bar = 0usize;
        for (k, b) in v.beats.iter().enumerate() {
            if k % 4 != v.downbeat % 4 {
                continue;
            }
            let tick = if bar % 8 == 0 { sp(7) } else { sp(3) };
            ModalStyle::fill(canvas, x_of(*b), sy, 1, tick.max(1), style.muted);
            bar += 1;
        }
        // Posición de reproducción.
        if let Some(p) = v.position_s {
            ModalStyle::fill(canvas, x_of(p), sy, sp(1).max(1), strip_h, style.text);
        }
        // Marcadores.
        let marker = |canvas: &mut RgbaImage, t: f64, c: [u8; 4], manual: bool| {
            let x = x_of(t);
            let mw = sp(2).max(2);
            ModalStyle::fill(canvas, x.saturating_sub(mw / 2), sy, mw, strip_h, c);
            // Bandera: llena si es manual, hueca si automática.
            let fw = sp(8);
            let fh = sp(7);
            if manual {
                ModalStyle::fill(canvas, x, sy, fw, fh, c);
            } else {
                ModalStyle::fill(canvas, x, sy, fw, 1.max(sp(1)), c);
                ModalStyle::fill(canvas, x, sy + fh - 1.max(sp(1)), fw, 1.max(sp(1)), c);
                ModalStyle::fill(canvas, x + fw - 1.max(sp(1)), sy, 1.max(sp(1)), fh, c);
            }
        };
        if let Some(t) = v.in_s {
            marker(canvas, t, style.accent, v.in_manual);
        }
        if let Some(t) = v.out_s {
            marker(canvas, t, OUT_COLOR, v.out_manual);
        }
        actions.push(((sx, sy, strip_w, strip_h), DjAction::CueStrip(slot)));
        *y += strip_h + sp(4);
        // Leyenda.
        let tag = |m: bool| if m { "set" } else { "auto" };
        let legend = format!(
            "In {} ({})   ·   Out {} ({}), mix {:.0} s{}",
            v.in_s.map(mmss).unwrap_or_else(|| "—".into()),
            tag(v.in_manual),
            v.out_s.map(mmss).unwrap_or_else(|| "—".into()),
            tag(v.out_manual),
            v.fade_s,
            v.bpm.map(|b| format!("   ·   {b:.1} BPM")).unwrap_or_default(),
        );
        style.draw_caption(canvas, pad, *y, &fit(face, &legend, cap_px, strip_w), style.muted, s);
        *y += line + sp(4);
    }
    *y += sp(2);
}

fn mix(a: [u8; 4], b: [u8; 4], t: f32) -> [u8; 4] {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    [l(a[0], b[0]), l(a[1], b[1]), l(a[2], b[2]), 255]
}

