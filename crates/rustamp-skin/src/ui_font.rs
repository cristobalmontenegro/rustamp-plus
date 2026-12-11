//! Centralized UI text for all modern theme surfaces (windows, modals, menus).
//!
//! Typefaces:
//! - [`UiTypeface::Clean`] — smooth system UI sans (Dark Studio)
//! - [`UiTypeface::Pixel`] — Silkscreen (Dark Studio Pixel)
//!
//! Classic `.wsz` skins keep using the legacy bitmap font in `font.rs`.

use std::sync::OnceLock;

use fontdue::{Font, FontSettings};
use image::RgbaImage;

use crate::font as classic_bitmap;

/// Which typeface a modern theme uses for all of its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UiTypeface {
    Clean,
    Pixel,
}

static CLEAN_FONT: OnceLock<Option<Font>> = OnceLock::new();
static PIXEL_FONT: OnceLock<Font> = OnceLock::new();

fn pixel_font_bytes() -> &'static [u8] {
    include_bytes!("../assets/fonts/Silkscreen-Regular.ttf")
}

fn load_clean_font() -> Option<Font> {
    let settings = FontSettings::default();
    let candidates: &[&str] = if cfg!(windows) {
        &[
            r"C:\Windows\Fonts\segoeui.ttf",
            r"C:\Windows\Fonts\arial.ttf",
            r"C:\Windows\Fonts\calibri.ttf",
            r"C:\Windows\Fonts\tahoma.ttf",
        ]
    } else if cfg!(target_os = "macos") {
        &[
            "/Library/Fonts/Arial.ttf",
            "/System/Library/Fonts/Supplemental/Arial.ttf",
            "/System/Library/Fonts/Helvetica.ttc",
        ]
    } else {
        &[
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        ]
    };

    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            if let Ok(font) = Font::from_bytes(bytes, settings) {
                if font.horizontal_line_metrics(16.0).is_some() {
                    tracing::info!(target: "rustamp_skin", path, "loaded clean UI font");
                    return Some(font);
                }
            }
        }
    }
    tracing::warn!(target: "rustamp_skin", "no clean system font; clean typeface unavailable");
    None
}

fn clean_font() -> Option<&'static Font> {
    CLEAN_FONT.get_or_init(load_clean_font).as_ref()
}

fn pixel_font() -> &'static Font {
    PIXEL_FONT.get_or_init(|| {
        Font::from_bytes(pixel_font_bytes(), FontSettings::default()).unwrap_or_else(|err| {
            panic!("embedded Silkscreen font failed to load: {err}");
        })
    })
}

fn font(typeface: UiTypeface) -> Option<&'static Font> {
    match typeface {
        UiTypeface::Clean => clean_font(),
        UiTypeface::Pixel => Some(pixel_font()),
    }
}

/// Sustituto ASCII para un carácter que la fuente no tiene, o `None` si no
/// hay sustituto conocido. Silkscreen (tema Pixel) solo cubre ASCII básico:
/// sin esto "−", "▾", "×"… se dibujaban como el glifo de "no definido".
fn ascii_substitute(ch: char) -> Option<&'static str> {
    Some(match ch {
        '−' | '–' | '—' | '‐' => "-",
        '×' => "x",
        '▾' | '▼' => "v",
        '▴' | '▲' => "^",
        '▸' | '▶' | '►' => ">",
        '◂' | '◀' | '◄' => "<",
        '…' => "...",
        '→' => "->",
        '←' => "<-",
        '↻' | '⟳' => "R",
        '•' | '·' | '●' => ".",
        '✓' | '✔' => "v",
        '✗' | '✕' | '✖' => "x",
        '★' | '☆' => "*",
        '°' => "o",
        '“' | '”' | '«' | '»' => "\"",
        '‘' | '’' => "'",
        '¿' | '¡' => "",
        'á' | 'à' | 'ä' | 'â' => "a",
        'é' | 'è' | 'ë' | 'ê' => "e",
        'í' | 'ì' | 'ï' | 'î' => "i",
        'ó' | 'ò' | 'ö' | 'ô' => "o",
        'ú' | 'ù' | 'ü' | 'û' => "u",
        'Á' | 'À' | 'Ä' | 'Â' => "A",
        'É' | 'È' | 'Ë' | 'Ê' => "E",
        'Í' | 'Ì' | 'Ï' | 'Î' => "I",
        'Ó' | 'Ò' | 'Ö' | 'Ô' => "O",
        'Ú' | 'Ù' | 'Ü' | 'Û' => "U",
        'ñ' => "n",
        'Ñ' => "N",
        'ç' => "c",
        'Ç' => "C",
        '\u{00a0}' => " ",
        _ => return None,
    })
}

fn has_glyph(font: &Font, ch: char) -> bool {
    ch.is_whitespace() || font.lookup_glyph_index(ch) != 0
}

/// Texto con los caracteres que la fuente no tiene sustituidos por ASCII
/// (y `?` si no hay sustituto). Se usa al medir y al dibujar.
fn displayable<'a>(font: &Font, text: &'a str) -> std::borrow::Cow<'a, str> {
    if text.chars().all(|ch| has_glyph(font, ch)) {
        return std::borrow::Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if has_glyph(font, ch) {
            out.push(ch);
        } else if let Some(sub) = ascii_substitute(ch) {
            out.push_str(sub);
        } else {
            out.push('?');
        }
    }
    std::borrow::Cow::Owned(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextSize {
    /// Primary UI labels / titles.
    Body,
    /// Secondary labels (VOL %, BAL, freq ticks) — a bit smaller.
    Caption,
}

/// Pixel size for a typeface.
///
/// `scale_x100` is layout hundredths (100% appearance → 150).
pub fn ui_px(typeface: UiTypeface, scale_x100: u32) -> f32 {
    ui_px_sized(typeface, scale_x100, TextSize::Body)
}

pub fn ui_px_sized(typeface: UiTypeface, scale_x100: u32, size: TextSize) -> f32 {
    let s = scale_x100.max(1) as f32 / 100.0; // 1.5 at default 100%
    let body = match typeface {
        // Slightly tighter than before for a cleaner density.
        UiTypeface::Clean => (10.6 * s).clamp(9.5, 44.0),
        UiTypeface::Pixel => {
            let raw = 11.0 * s;
            ((raw * 0.5).round() * 2.0).clamp(10.0, 44.0)
        }
    };
    match size {
        TextSize::Body => body,
        TextSize::Caption => (body * 0.82).clamp(8.5, 36.0),
    }
}

/// Approximate advance used by layout/hit-testing helpers.
pub fn char_width(typeface: UiTypeface, scale: u32) -> u32 {
    let px = ui_px(typeface, scale);
    let factor = match typeface {
        UiTypeface::Clean => 0.55,
        UiTypeface::Pixel => 0.72,
    };
    ((px * factor).round() as u32).max(5)
}

/// Back-compat: pixel-ish average width (prefer [`char_width`] with a typeface).
pub fn char_width_default(scale: u32) -> u32 {
    char_width(UiTypeface::Clean, scale)
}

pub fn measure_text(typeface: UiTypeface, text: &str, px: f32) -> f32 {
    let Some(font) = font(typeface) else {
        return classic_bitmap::char_width((px / 7.0).ceil() as u32) as f32
            * text.chars().count() as f32;
    };
    let text = displayable(font, text);
    let mut w = 0.0f32;
    for ch in text.chars() {
        if ch == '\n' {
            break;
        }
        w += font.metrics(ch, px).advance_width;
    }
    w
}

pub fn truncate_text(typeface: UiTypeface, text: &str, max_pixels: u32, scale: u32) -> String {
    let px = ui_px(typeface, scale);
    if measure_text(typeface, text, px) <= max_pixels as f32 {
        return text.to_string();
    }
    let ellipsis = "…";
    let ell_w = measure_text(typeface, ellipsis, px);
    let budget = (max_pixels as f32 - ell_w).max(0.0);
    let mut out = String::new();
    let mut w = 0.0f32;
    let f = font(typeface);
    let text = match f {
        Some(font) => displayable(font, text),
        None => std::borrow::Cow::Borrowed(text),
    };
    for ch in text.chars() {
        let cw = f.map(|font| font.metrics(ch, px).advance_width).unwrap_or(6.0);
        if w + cw > budget {
            break;
        }
        out.push(ch);
        w += cw;
    }
    out.push_str(ellipsis);
    out
}

pub fn draw_text(
    typeface: UiTypeface,
    img: &mut RgbaImage,
    x: u32,
    y: u32,
    text: &str,
    color: image::Rgba<u8>,
    scale: u32,
) {
    draw_text_sized(typeface, img, x, y, text, color, scale, TextSize::Body);
}

pub fn draw_text_caption(
    typeface: UiTypeface,
    img: &mut RgbaImage,
    x: u32,
    y: u32,
    text: &str,
    color: image::Rgba<u8>,
    scale: u32,
) {
    draw_text_sized(typeface, img, x, y, text, color, scale, TextSize::Caption);
}

pub fn draw_text_sized(
    typeface: UiTypeface,
    img: &mut RgbaImage,
    x: u32,
    y: u32,
    text: &str,
    color: image::Rgba<u8>,
    scale: u32,
    size: TextSize,
) {
    let px = ui_px_sized(typeface, scale, size);
    let Some(font) = font(typeface) else {
        classic_bitmap::draw_text(img, x, y, text, color, scale.max(1) / 100 + 1);
        return;
    };
    let crisp = matches!(typeface, UiTypeface::Pixel);
    blit_string(img, font, x as f32, y as f32, text, color, px, crisp);
}

pub fn draw_text_clipped(
    typeface: UiTypeface,
    img: &mut RgbaImage,
    x: u32,
    y: u32,
    w: u32,
    text: &str,
    color: image::Rgba<u8>,
    scale: u32,
) {
    let truncated = truncate_text(typeface, text, w, scale);
    draw_text(typeface, img, x, y, &truncated, color, scale);
}

/// Classic title-bar helper (bitmap) — only for legacy WSZ chrome.
pub fn draw_title_bar_classic(img: &mut RgbaImage, title: &str, scale: u32) {
    classic_bitmap::draw_title_bar(img, title, scale);
}

fn blit_string(
    img: &mut RgbaImage,
    font: &Font,
    mut x: f32,
    y: f32,
    text: &str,
    color: image::Rgba<u8>,
    px: f32,
    crisp: bool,
) {
    let ascent = font
        .horizontal_line_metrics(px)
        .map(|m| m.ascent)
        .unwrap_or(px * 0.8);
    let baseline = y + ascent;

    let text = displayable(font, text);
    for ch in text.chars() {
        if ch == '\n' {
            break;
        }
        let (metrics, coverage) = font.rasterize(ch, px);
        let gx = x + metrics.xmin as f32;
        let gy = baseline - metrics.height as f32 - metrics.ymin as f32;
        blit_glyph(
            img,
            gx,
            gy,
            metrics.width,
            metrics.height,
            &coverage,
            color,
            crisp,
        );
        x += metrics.advance_width;
        if x >= img.width() as f32 {
            break;
        }
    }
}

fn blit_glyph(
    img: &mut RgbaImage,
    x: f32,
    y: f32,
    width: usize,
    height: usize,
    coverage: &[u8],
    color: image::Rgba<u8>,
    crisp: bool,
) {
    let x0 = x.round() as i32;
    let y0 = y.round() as i32;
    let min_cov = if crisp { 96 } else { 8 };
    for row in 0..height {
        for col in 0..width {
            let cov = coverage[row * width + col];
            if cov < min_cov {
                continue;
            }
            let a = if crisp {
                1.0
            } else {
                (cov as f32 / 255.0).clamp(0.0, 1.0)
            };
            let px = x0 + col as i32;
            let py = y0 + row as i32;
            if px < 0 || py < 0 {
                continue;
            }
            let px = px as u32;
            let py = py as u32;
            if px >= img.width() || py >= img.height() {
                continue;
            }
            let dst = img.get_pixel(px, py).0;
            let out = [
                ((color[0] as f32 * a) + (dst[0] as f32 * (1.0 - a))).round() as u8,
                ((color[1] as f32 * a) + (dst[1] as f32 * (1.0 - a))).round() as u8,
                ((color[2] as f32 * a) + (dst[2] as f32 * (1.0 - a))).round() as u8,
                255,
            ];
            img.put_pixel(px, py, image::Rgba(out));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Caracteres no ASCII que aparecen dentro de literales de texto en el
    /// código que pinta la UI.
    fn non_ascii_in_string_literals(source: &str) -> Vec<char> {
        let mut out = Vec::new();
        for line in source.lines() {
            let code = line.trim_start();
            if code.starts_with("//") {
                continue;
            }
            let mut in_str = false;
            let mut prev = ' ';
            for ch in line.chars() {
                if ch == '"' && prev != '\\' {
                    in_str = !in_str;
                } else if in_str && !ch.is_ascii() && !out.contains(&ch) {
                    out.push(ch);
                }
                prev = ch;
            }
        }
        out
    }

    /// Todo símbolo usado en los textos de la UI debe tener glifo en la fuente
    /// Pixel o un sustituto ASCII definido (si no, se vería como "?").
    #[test]
    fn every_ui_symbol_is_drawable_in_the_pixel_font() {
        let sources = [
            include_str!("themes/dark_studio.rs"),
            include_str!("themes/rustamp_classic.rs"),
            include_str!("tooltip.rs"),
            include_str!("hit_test.rs"),
            include_str!("../../rustamp-ui/src/app.rs"),
        ];
        let font = pixel_font();
        let mut missing = Vec::new();
        for source in sources {
            for ch in non_ascii_in_string_literals(source) {
                if !has_glyph(font, ch) && ascii_substitute(ch).is_none() && !missing.contains(&ch) {
                    missing.push(ch);
                }
            }
        }
        assert!(missing.is_empty(), "sin glifo ni sustituto en la fuente Pixel: {missing:?}");
    }

    #[test]
    fn missing_glyphs_are_substituted() {
        let font = pixel_font();
        assert_eq!(displayable(font, "−"), "-");
        // "×" sí existe en Silkscreen: se deja tal cual.
        assert_eq!(displayable(font, "1.00×"), "1.00×");
        assert_eq!(displayable(font, "Library ▾"), "Library v");
        assert_eq!(displayable(font, "Play"), "Play");
    }

    #[test]
    fn pixel_font_baselines_align() {
        let font = pixel_font();
        let px = ui_px(UiTypeface::Pixel, 1);
        let ascent = font.horizontal_line_metrics(px).unwrap().ascent;
        let baseline = 40.0f32 + ascent;
        let mut bottoms = Vec::new();
        for ch in "RustAMP".chars() {
            let m = font.metrics(ch, px);
            let top = baseline - m.height as f32 - m.ymin as f32;
            bottoms.push(top + m.height as f32);
        }
        let min = bottoms.iter().copied().fold(f32::INFINITY, f32::min);
        let max = bottoms.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        assert!((max - min) < 3.0, "span={}", max - min);
    }
}
