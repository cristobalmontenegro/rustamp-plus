//! Dark Studio — clean modern default theme (~15% smaller than the first pass).

use image::RgbaImage;
use rustamp_core::events::PlaybackState;

use crate::hit_test::{HitRegion, SkinButton, WindowKind};
use crate::icons::IconId;
use crate::modal::ModalStyle;
use crate::theme::{Theme, ThemeContext, ThemeId, ThemeResources};
use crate::ui_font::{self, UiTypeface};

// Logical sizes at 1× (then multiplied by ui_scale). ~15% smaller than prior.
pub const MAIN_W: u32 = 300;
/// Hasta el final de la fila inferior (DOCK_Y + DOCK_H = 168) + margen.
/// Analysis va en esa misma fila (antes ocupaba una fila entera sola y
/// sobraba espacio vacío debajo).
pub const MAIN_H: u32 = 174;
pub const PL_W: u32 = MAIN_W;
pub const PL_H: u32 = 268;
/// Mismo ancho que la principal y la playlist: se acoplan en columna.
pub const EQ_W: u32 = MAIN_W;
pub const EQ_H: u32 = 141;
pub const SETTINGS_W: u32 = 440;
pub const SETTINGS_H: u32 = 252;
/// Settings → Lyrics: filas de interruptores extra.
const EXTRA_ROW_Y: i32 = 138;
const EXTRA_ROW_STEP: i32 = 32;
/// Settings → Mix: y de la barra de crossfade.
const MIX_SLIDER_Y: i32 = 140;
/// Fila del control segmentado de Settings (bajo las dos líneas de ayuda).
const SEGMENT_Y: i32 = 216;
pub const TOOLS_W: u32 = 420;
pub const TOOLS_H: u32 = 320;
/// Panel de herramientas (más grande: lista, vista previa, historial).
pub const TOOLS_PANEL_W: u32 = 740;
pub const TOOLS_PANEL_H: u32 = 540;
/// Alto de la ventana Track Info.
pub const INFO_H: u32 = 460;
/// Alto de la ventana DJ.
pub const DJ_H: u32 = 330;

/// Layout de la ventana Tools (acciones de biblioteca).
pub mod tools_window {
    pub const PAD: u32 = 12;
    pub const ROW_Y: u32 = 34;
    pub const BTN_W: u32 = 108;
    pub const BTN_H: u32 = 22;
    pub const GAP: u32 = 6;
    pub const ROOT_Y: u32 = 66;
    pub const OUTPUT_Y: u32 = 92;
}

/// Nombres de las acciones de biblioteca (orden de los botones).
pub const LIBRARY_ACTIONS: [&str; 6] = [
    "Rename",
    "Organize",
    "Consolidate",
    "Complete",
    "Dedupe",
    "Deps",
];

/// Layout común de las ventanas de herramientas.
pub mod tool {
    pub const PAD: u32 = 12;
    pub const TITLE_H: u32 = 22;
    pub const ROW_Y: u32 = 34;
    pub const ROW_H: u32 = 26;
    pub const ROW_GAP: u32 = 8;
    pub const BTN_W: u32 = 54;
    pub const BTN_H: u32 = 24;
    pub const LABEL_W: u32 = 96;
    pub const VALUE_X: u32 = 120;
    pub const INFO_Y: u32 = 214;
}

pub const VISIBLE_ROWS: usize = 11;
pub const MIN_PL_W: u32 = 240;
pub const MIN_PL_H: u32 = 200;

// Colors — muted teal accent (less neon than the first pass)
const BG: [u8; 4] = [18, 20, 26, 255];
const PANEL: [u8; 4] = [26, 29, 38, 255];
const PANEL2: [u8; 4] = [34, 38, 50, 255];
const ACCENT: [u8; 4] = [52, 168, 148, 255];
const ACCENT_DIM: [u8; 4] = [40, 128, 114, 255];
const TEXT: [u8; 4] = [232, 238, 248, 255];
const MUTED: [u8; 4] = [154, 163, 181, 255];
const TRACK: [u8; 4] = [40, 44, 58, 255];
const DANGER: [u8; 4] = [200, 80, 80, 255];
const BAL_FILL: [u8; 4] = [120, 140, 210, 255];


/// `scale` is layout hundredths (100% UI == 150).
#[inline]
fn sx(v: i32, scale_x100: u32) -> i32 {
    (i64::from(v) * i64::from(scale_x100.max(1)) / 100) as i32
}

#[inline]
fn su(v: u32, scale_x100: u32) -> u32 {
    (u64::from(v) * u64::from(scale_x100.max(1)) / 100) as u32
}


mod layout {
    pub const TITLE_BAR_H: i32 = 22;
    pub const PAD: i32 = 8;

    // Main
    pub const TITLE_Y: i32 = 29;
    pub const TIME_W: i32 = 72;
    pub const SEEK_Y: i32 = 44;
    pub const SEEK_H: i32 = 6;
    pub const SPEC_X: i32 = 8;
    pub const SPEC_Y: i32 = 58;
    pub const SPEC_W: i32 = 70;
    pub const SPEC_H: i32 = 22;
    pub const VOL_X: i32 = 87;
    pub const VOL_Y: i32 = 63;
    pub const VOL_W: i32 = 92;
    pub const VOL_H: i32 = 8;
    pub const BAL_X: i32 = 189;
    pub const BAL_Y: i32 = 63;
    pub const BAL_W: i32 = 78;
    pub const BAL_H: i32 = 8;
    pub const TRANSPORT_Y: i32 = 92;
    pub const BTN: i32 = 24;
    pub const BTN_PLAY: i32 = 30;
    pub const TOGGLE: i32 = 20;
    pub const SETTINGS_BTN: i32 = 22;
    /// Fila de iconos a la derecha del transporte (shuffle / repeat / mix / normalize / pitch).
    pub const TOGGLE_ROW_Y: i32 = 122;
    pub const TOGGLE_ROW_X: i32 = 134;
    /// Fila de velocidad (y / +) y pitch.
    pub const SPEED_ROW_Y: i32 = 118;
    /// Fila de herramientas.
    /// Analysis comparte la fila inferior, a la derecha de Tools.
    pub const TOOLS_ROW_Y: i32 = DOCK_Y;
    pub const TOOLS_ROW_X: i32 = PAD + 3 * (DOCK_BTN_W + DOCK_GAP);
    /// Botón de reproducción hacia atrás (junto al Play).
    pub const REVERSE_BTN: i32 = 22;
    /// Botones +/− de velocidad.
    pub const SPEED_BTN: i32 = 18;
    /// Velocidad mostrada junto a los botones.
    pub const SPEED_LABEL_X: i32 = 54;
    /// Tool row (analysis).
    pub const TOOL_ROW_H: i32 = 18;
    pub const TOOL_BTN_W: i32 = 26;
    /// Bottom dock strip for EQ / Playlist / Settings / Tools.
    pub const DOCK_Y: i32 = 148;
    pub const DOCK_H: i32 = 20;
    /// EQ, Playlist y Tools: botones de icono del mismo tamaño que ⓘ.
    pub const DOCK_BTN_W: i32 = 26;
    pub const DOCK_GAP: i32 = 4;
    pub const TOOLS_BTN_W: i32 = DOCK_BTN_W;

    // Playlist
    pub const LIST_X: i32 = 8;
    /// Track list starts below title + playlist toolbar.
    pub const LIST_Y: i32 = 46;
    pub const TOOLBAR_Y: i32 = 24;
    pub const TOOLBAR_H: i32 = 18;
    pub const ROW_H: i32 = 15;
    pub const SCROLL_W: i32 = 8;
    pub const FOOTER_H: i32 = 20;
    pub const RESIZE: i32 = 16;

    // EQ
    /// Debajo del botón EQ ON (y 26..40) con margen para el pulgar.
    pub const EQ_GRAPH_TOP: i32 = 47;
    pub const EQ_GRAPH_BOTTOM: i32 = 114;
    pub const EQ_BAND0_X: i32 = 56;
    pub const EQ_BAND_SPACING: i32 = 24;
    pub const EQ_BAND_W: i32 = 9;
    /// Columna de etiquetas +12/0/-12 en x 2..PREAMP_X-3.
    pub const PREAMP_X: i32 = 30;
    pub const EQ_ON_X: i32 = 234;
    pub const EQ_ON_Y: i32 = 25;
    pub const EQ_ON_W: i32 = 56;
    pub const EQ_ON_H: i32 = 15;
    /// Botón "Presets" a la izquierda de EQ ON, misma fila.
    pub const EQ_PRESETS_X: i32 = 166;
    pub const EQ_PRESETS_W: i32 = 62;
    pub const PREAMP_W: i32 = 11;

    // Settings
    pub const TAB_Y: i32 = 30;
    pub const TAB_H: i32 = 22;
    /// Primera fila de temas (debajo de la etiqueta "Theme", que va en y 55).
    pub const THEME_ROWS_Y: i32 = 68;
    // Below three theme rows (68 + 3*28).
    pub const SCALE_Y: i32 = 168;
    pub const SCALE_H: i32 = 10;
}

pub struct DarkStudioTheme {
    resources: ThemeResources,
    id: ThemeId,
    /// Pestaña activa de Settings (para el hit-test).
    settings_tab: std::cell::Cell<usize>,
}

impl DarkStudioTheme {
    // ── Tool windows ──────────────────────────────────────────────────────

    /// Botón rectangular con etiqueta centrada y estado on/off.
    fn tool_button(
        &self,
        img: &mut RgbaImage,
        x: u32,
        y: u32,
        w: u32,
        h: u32,
        label: &str,
        active: bool,
        scale: u32,
    ) {
        let bg = if active { ACCENT } else { PANEL2 };
        Self::rounded_fill(img, x, y, w, h, su(4, scale), bg);
        let fg = if active { [18, 20, 26, 255] } else { TEXT };
        self.draw_clipped(
            img,
            x + su(5, scale),
            y + su(5, scale),
            w.saturating_sub(su(10, scale)),
            label,
            image::Rgba(fg),
            scale,
        );
    }

    /// Fila de etiqueta + valor a la derecha.
    fn tool_row(
        &self,
        img: &mut RgbaImage,
        y: u32,
        label: &str,
        value: &str,
        scale: u32,
    ) {
        let s = scale.max(1);
        self.draw(
            img,
            su(tool::PAD, s),
            y + su(5, s),
            label,
            image::Rgba(MUTED),
            s,
        );
        self.draw(
            img,
            su(tool::VALUE_X, s),
            y + su(5, s),
            value,
            image::Rgba(TEXT),
            s,
        );
    }

}

impl DarkStudioTheme {
    pub fn new() -> Self {
        Self::clean()
    }

    pub fn clean() -> Self {
        Self {
            resources: ThemeResources::new(),
            id: ThemeId::DarkStudio,
            settings_tab: std::cell::Cell::new(0),
        }
    }

    pub fn pixel() -> Self {
        Self {
            resources: ThemeResources::new(),
            id: ThemeId::DarkStudioPixel,
            settings_tab: std::cell::Cell::new(0),
        }
    }

    fn draw(
        &self,
        img: &mut RgbaImage,
        x: u32,
        y: u32,
        text: &str,
        color: image::Rgba<u8>,
        scale: u32,
    ) {
        ui_font::draw_text(self.typeface(), img, x, y, text, color, scale);
    }

    fn draw_caption(
        &self,
        img: &mut RgbaImage,
        x: u32,
        y: u32,
        text: &str,
        color: image::Rgba<u8>,
        scale: u32,
    ) {
        ui_font::draw_text_caption(self.typeface(), img, x, y, text, color, scale);
    }

    fn draw_clipped(
        &self,
        img: &mut RgbaImage,
        x: u32,
        y: u32,
        w: u32,
        text: &str,
        color: image::Rgba<u8>,
        scale: u32,
    ) {
        ui_font::draw_text_clipped(self.typeface(), img, x, y, w, text, color, scale);
    }
}

impl DarkStudioTheme {
    fn draw_centered(
        &self,
        img: &mut RgbaImage,
        x: u32,
        y: u32,
        w: u32,
        text: &str,
        color: image::Rgba<u8>,
        scale: u32,
        size: ui_font::TextSize,
    ) {
        let tw = self.measure(text, scale, size);
        let tx = x + w.saturating_sub(tw) / 2;
        ui_font::draw_text_sized(self.typeface(), img, tx, y, text, color, scale, size);
    }
    fn hslider(
        img: &mut RgbaImage,
        x: u32,
        y: u32,
        w: u32,
        h: u32,
        ratio: f64,
        fill: [u8; 4],
    ) {
        Self::rounded_fill(img, x, y, w, h, h / 2, TRACK);
        let fill_w = ((w as f64 * ratio).round() as u32).clamp(2, w);
        Self::rounded_fill(img, x, y, fill_w, h, h / 2, fill);
        let thumb_x = x + fill_w.saturating_sub(h / 2 + 1);
        Self::rounded_fill(img, thumb_x, y.saturating_sub(1), h + 2, h + 2, (h + 2) / 2, TEXT);
    }
    fn typeface(&self) -> UiTypeface {
        self.id.typeface()
    }
    fn measure(&self, text: &str, scale: u32, size: ui_font::TextSize) -> u32 {
        let px = ui_font::ui_px_sized(self.typeface(), scale, size);
        ui_font::measure_text(self.typeface(), text, px).ceil() as u32
    }
    fn fill(img: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, c: [u8; 4]) {
        let color = image::Rgba(c);
        for py in y..y.saturating_add(h).min(img.height()) {
            for px in x..x.saturating_add(w).min(img.width()) {
                img.put_pixel(px, py, color);
            }
        }
    }
    fn blend_over(dst: &mut image::Rgba<u8>, src: [u8; 4], cover: f32) {
        let a = (src[3] as f32 / 255.0) * cover.clamp(0.0, 1.0);
        if a <= 0.001 {
            return;
        }
        let inv = 1.0 - a;
        dst.0[0] = (src[0] as f32 * a + dst.0[0] as f32 * inv).round() as u8;
        dst.0[1] = (src[1] as f32 * a + dst.0[1] as f32 * inv).round() as u8;
        dst.0[2] = (src[2] as f32 * a + dst.0[2] as f32 * inv).round() as u8;
        dst.0[3] = 255;
    }
    fn rounded_fill(img: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, r: u32, c: [u8; 4]) {
        if w == 0 || h == 0 {
            return;
        }
        let rr = r.min(w / 2).min(h / 2) as f32;
        let x0 = x as f32;
        let y0 = y as f32;
        let x1 = x0 + w as f32;
        let y1 = y0 + h as f32;
        let cx = (x0 + x1) * 0.5;
        let cy = (y0 + y1) * 0.5;
        let hw = (w as f32) * 0.5 - rr;
        let hh = (h as f32) * 0.5 - rr;
        let min_x = x.saturating_sub(1);
        let min_y = y.saturating_sub(1);
        let max_x = (x + w + 1).min(img.width());
        let max_y = (y + h + 1).min(img.height());
        for py in min_y..max_y {
            for px in min_x..max_x {
                let pxf = px as f32 + 0.5;
                let pyf = py as f32 + 0.5;
                let dx = (pxf - cx).abs() - hw;
                let dy = (pyf - cy).abs() - hh;
                let ax = dx.max(0.0);
                let ay = dy.max(0.0);
                let outside = (ax * ax + ay * ay).sqrt();
                let inside = dx.max(dy).min(0.0);
                let dist = outside + inside - rr;
                let cover = (0.5 - dist).clamp(0.0, 1.0);
                if cover <= 0.001 {
                    continue;
                }
                let pixel = img.get_pixel_mut(px, py);
                Self::blend_over(pixel, c, cover);
            }
        }
    }
    fn title_bar(&mut self, img: &mut RgbaImage, title: &str, scale: u32, width: u32) {
        let s = scale.max(1);
        let bar_h = su(layout::TITLE_BAR_H as u32, s);
        Self::fill(img, 0, 0, width, bar_h, PANEL);
        self.draw(img, su(8, s), su(6, s), title, image::Rgba(TEXT), s);

        let close_x = width.saturating_sub(su(22, s));
        let shade_x = width.saturating_sub(su(44, s));
        Self::rounded_fill(img, shade_x, su(4, s), su(16, s), su(14, s), su(3, s), PANEL2);
        self.draw(img, shade_x + su(4, s), su(6, s), "_", image::Rgba(MUTED), s);
        Self::rounded_fill(img, close_x, su(4, s), su(16, s), su(14, s), su(3, s), DANGER);
        self.draw(img, close_x + su(4, s), su(6, s), "X", image::Rgba(TEXT), s);
    }
    fn title_bar_close_only(&mut self, img: &mut RgbaImage, title: &str, scale: u32, width: u32) {
        let s = scale.max(1);
        let bar_h = su(layout::TITLE_BAR_H as u32, s);
        Self::fill(img, 0, 0, width, bar_h, PANEL);
        self.draw(img, su(8, s), su(6, s), title, image::Rgba(TEXT), s);
        let close_x = width.saturating_sub(su(22, s));
        Self::rounded_fill(img, close_x, su(4, s), su(16, s), su(14, s), su(3, s), DANGER);
        self.draw(img, close_x + su(4, s), su(6, s), "X", image::Rgba(TEXT), s);
    }
    fn pl_metrics(surface_w: u32, surface_h: u32, scale: u32) -> (u32, u32, usize, u32, u32) {
        let s = scale.max(1);
        let w = surface_w.max(su(MIN_PL_W, s));
        let h = surface_h.max(su(MIN_PL_H, s));
        let footer_y = h.saturating_sub(su((layout::FOOTER_H as u32) + (layout::PAD as u32), s));
        let list_y = su(layout::LIST_Y as u32, s);
        let list_h = footer_y.saturating_sub(list_y + su(4, s));
        let row_h = su(layout::ROW_H as u32, s).max(1);
        let rows = (list_h / row_h).max(3) as usize;
        let scroll_x = w.saturating_sub(su((layout::PAD as u32) + (layout::SCROLL_W as u32), s));
        let list_w = scroll_x.saturating_sub(su((layout::LIST_X as u32) + 4, s));
        (w, h, rows, list_w, list_h.min(rows as u32 * row_h))
    }
    fn main_hits(scale: u32) -> Vec<HitRegion> {
        let s = scale.max(1);
        let w = MAIN_W as i32;
        let mut r = Vec::new();
        r.push(HitRegion {
            x: 0,
            y: 0,
            w: sx(w - 46, s),
            h: sx(layout::TITLE_BAR_H, s),
            button: SkinButton::TitleDrag,
        });
        r.push(HitRegion {
            x: sx(w - 44, s),
            y: sx(4, s),
            w: sx(16, s),
            h: sx(14, s),
            button: SkinButton::Windowshade,
        });
        r.push(HitRegion {
            x: sx(w - 22, s),
            y: sx(4, s),
            w: sx(16, s),
            h: sx(14, s),
            button: SkinButton::Close,
        });
        r.push(HitRegion {
            x: sx(layout::PAD, s),
            y: sx(layout::SEEK_Y, s),
            w: sx(MAIN_W as i32 - 2 * layout::PAD, s),
            h: sx(layout::SEEK_H, s),
            button: SkinButton::Seek,
        });
        r.push(HitRegion {
            x: sx(layout::VOL_X, s),
            y: sx(layout::VOL_Y, s),
            w: sx(layout::VOL_W, s),
            h: sx(layout::VOL_H, s),
            button: SkinButton::Volume,
        });
        r.push(HitRegion {
            x: sx(layout::BAL_X, s),
            y: sx(layout::BAL_Y, s),
            w: sx(layout::BAL_W, s),
            h: sx(layout::BAL_H, s),
            button: SkinButton::Balance,
        });

        let total = layout::BTN * 3 + layout::BTN_PLAY + layout::REVERSE_BTN + 2 + 6 + 10 * 3;
        let start = (MAIN_W as i32 - total) / 2;
        let y = sx(layout::TRANSPORT_Y, s);
        let mut x = sx(start, s);
        r.push(HitRegion {
            x,
            y,
            w: sx(layout::BTN, s),
            h: sx(layout::BTN, s),
            button: SkinButton::Previous,
        });
        x += sx(layout::BTN + 10, s);
        r.push(HitRegion {
            x,
            y: y - sx(3, s),
            w: sx(layout::BTN_PLAY, s),
            h: sx(layout::BTN_PLAY, s),
            button: SkinButton::Play,
        });
        // Botón de reversa justo al lado del Play.
        r.push(HitRegion {
            x: x + sx(layout::BTN_PLAY + 2, s),
            y: y + sx(3, s),
            w: sx(layout::REVERSE_BTN, s),
            h: sx(layout::REVERSE_BTN, s),
            button: SkinButton::ToggleReversePlayback,
        });
        x += sx(layout::BTN_PLAY + 2 + layout::REVERSE_BTN + 6, s);
        r.push(HitRegion {
            x,
            y,
            w: sx(layout::BTN, s),
            h: sx(layout::BTN, s),
            button: SkinButton::Stop,
        });
        x += sx(layout::BTN + 10, s);
        r.push(HitRegion {
            x,
            y,
            w: sx(layout::BTN, s),
            h: sx(layout::BTN, s),
            button: SkinButton::Next,
        });

        // Fila de toggles a la derecha: shuffle / repeat / mix.
        let toggle_y = sx(layout::TOGGLE_ROW_Y, s);
        let toggle_x0 = sx(layout::TOGGLE_ROW_X, s);
        r.push(HitRegion {
            x: toggle_x0,
            y: toggle_y,
            w: sx(layout::TOGGLE, s),
            h: sx(layout::TOGGLE, s),
            button: SkinButton::Shuffle,
        });
        r.push(HitRegion {
            x: toggle_x0 + sx(layout::TOGGLE + 3, s),
            y: toggle_y,
            w: sx(layout::TOGGLE, s),
            h: sx(layout::TOGGLE, s),
            button: SkinButton::Repeat,
        });
        r.push(HitRegion {
            x: toggle_x0 + sx(2 * (layout::TOGGLE + 3), s),
            y: toggle_y,
            w: sx(layout::TOGGLE, s),
            h: sx(layout::TOGGLE, s),
            button: SkinButton::ToggleMixButton,
        });
        r.push(HitRegion {
            x: toggle_x0 + sx(3 * (layout::TOGGLE + 3), s),
            y: toggle_y,
            w: sx(layout::TOGGLE, s),
            h: sx(layout::TOGGLE, s),
            button: SkinButton::DjToggle,
        });
        r.push(HitRegion {
            x: toggle_x0 + sx(4 * (layout::TOGGLE + 3), s),
            y: toggle_y,
            w: sx(layout::TOGGLE, s),
            h: sx(layout::TOGGLE, s),
            button: SkinButton::NormalizeToggle,
        });
        r.push(HitRegion {
            x: toggle_x0 + sx(5 * (layout::TOGGLE + 3), s),
            y: toggle_y,
            w: sx(layout::TOGGLE, s),
            h: sx(layout::TOGGLE, s),
            button: SkinButton::TogglePitchLock,
        });
        r.push(HitRegion {
            x: toggle_x0 + sx(6 * (layout::TOGGLE + 3), s),
            y: toggle_y,
            w: sx(layout::TOGGLE, s),
            h: sx(layout::TOGGLE, s),
            button: SkinButton::BpmSyncButton,
        });
        // Bottom dock: EQ · Playlist · Settings
        let dock_y = sx(layout::DOCK_Y, s);
        let dock_h = sx(layout::DOCK_H, s);
        r.push(HitRegion {
            x: sx(layout::PAD, s),
            y: dock_y,
            w: sx(layout::DOCK_BTN_W, s),
            h: dock_h,
            button: SkinButton::ToggleEq,
        });
        r.push(HitRegion {
            x: sx(layout::PAD + layout::DOCK_BTN_W + layout::DOCK_GAP, s),
            y: dock_y,
            w: sx(layout::DOCK_BTN_W, s),
            h: dock_h,
            button: SkinButton::TogglePlaylist,
        });
        r.push(HitRegion {
            x: sx(layout::PAD + 2 * (layout::DOCK_BTN_W + layout::DOCK_GAP), s),
            y: dock_y,
            w: sx(layout::TOOLS_BTN_W, s),
            h: dock_h,
            button: SkinButton::ToggleTools,
        });
        r.push(HitRegion {
            x: sx(MAIN_W as i32 - layout::PAD - layout::SETTINGS_BTN, s),
            y: dock_y,
            w: sx(layout::SETTINGS_BTN, s),
            h: dock_h,
            button: SkinButton::Settings,
        });
        // Velocidad: botones − / +.
        let speed_y = sx(layout::SPEED_ROW_Y, s);
        let speed_w = sx(layout::SPEED_BTN, s);
        r.push(HitRegion {
            x: sx(layout::PAD, s),
            y: speed_y,
            w: speed_w,
            h: sx(layout::TOOL_ROW_H, s),
            button: SkinButton::SpeedDown,
        });
        r.push(HitRegion {
            x: sx(layout::PAD + layout::SPEED_BTN + 4, s),
            y: speed_y,
            w: speed_w,
            h: sx(layout::TOOL_ROW_H, s),
            button: SkinButton::SpeedUp,
        });
        // Valor de velocidad ("1.00×"): clic = volver a 1.00×.
        r.push(HitRegion {
            x: sx(layout::SPEED_LABEL_X, s),
            y: speed_y,
            w: sx(34, s),
            h: sx(layout::TOOL_ROW_H, s),
            button: SkinButton::SpeedReset,
        });
        // Tool row: Analysis
        let tool_y = sx(layout::TOOLS_ROW_Y, s);
        let tool_h = sx(layout::DOCK_H, s);
        let tool_w = sx(layout::TOOL_BTN_W, s);
        let tool_x0 = sx(layout::TOOLS_ROW_X, s);
        let tool_buttons = [
            SkinButton::ToggleAnalysis,
            SkinButton::ToggleLyrics,
        ];
        for (i, button) in tool_buttons.iter().enumerate() {
            r.push(HitRegion {
                x: tool_x0 + (tool_w + sx(4, s)) * i as i32,
                y: tool_y,
                w: tool_w,
                h: tool_h,
                button: *button,
            });
        }
        r
    }
    fn playlist_hits(scale: u32, surface_w: u32, surface_h: u32) -> Vec<HitRegion> {
        let s = scale.max(1);
        let (w, h, rows, list_w, list_h) = Self::pl_metrics(surface_w, surface_h, scale);
        let mut r = Vec::new();
        r.push(HitRegion {
            x: 0,
            y: 0,
            w: (w as i32 - sx(44, s)).max(0),
            h: sx(layout::TITLE_BAR_H, s),
            button: SkinButton::TitleDrag,
        });
        r.push(HitRegion {
            x: w as i32 - sx(22, s),
            y: sx(4, s),
            w: sx(16, s),
            h: sx(14, s),
            button: SkinButton::Close,
        });
        // Toolbar: name picker, +, -, favorites
        let tb_y = sx(layout::TOOLBAR_Y, s);
        let tb_h = sx(layout::TOOLBAR_H, s);
        let pad = sx(layout::PAD, s);
        let chip_w = sx(58, s);
        let plus_w = sx(18, s);
        let minus_w = sx(18, s);
        let rescan_w = sx(20, s);
        let sort_w = sx(20, s);
        let name_w = ((w as i32)
            - pad * 2
            - plus_w
            - minus_w
            - rescan_w
            - sort_w
            - chip_w
            - sx(20, s))
            .max(sx(72, s));
        r.push(HitRegion {
            x: pad,
            y: tb_y,
            w: name_w,
            h: tb_h,
            button: SkinButton::PlaylistPicker,
        });
        r.push(HitRegion {
            x: pad + name_w + sx(4, s),
            y: tb_y,
            w: plus_w,
            h: tb_h,
            button: SkinButton::PlaylistNew,
        });
        r.push(HitRegion {
            x: pad + name_w + sx(4, s) + plus_w + sx(4, s),
            y: tb_y,
            w: minus_w,
            h: tb_h,
            button: SkinButton::PlaylistDelete,
        });
        // Botón circular de rescan: sincroniza la biblioteca con el disco.
        r.push(HitRegion {
            x: pad + name_w + sx(4, s) + plus_w + sx(4, s) + minus_w + sx(4, s),
            y: tb_y,
            w: rescan_w,
            h: tb_h,
            button: SkinButton::LibraryRescan,
        });
        r.push(HitRegion {
            x: pad + name_w + sx(4, s) + plus_w + sx(4, s) + minus_w + sx(4, s) + rescan_w + sx(4, s),
            y: tb_y,
            w: sort_w,
            h: tb_h,
            button: SkinButton::PlaylistSort,
        });
        r.push(HitRegion {
            x: w as i32 - chip_w - pad,
            y: tb_y,
            w: chip_w,
            h: tb_h,
            button: SkinButton::FavoritesFilter,
        });
        for i in 0..rows {
            r.push(HitRegion {
                x: sx(layout::LIST_X, s),
                y: sx(layout::LIST_Y + i as i32 * layout::ROW_H, s),
                w: list_w as i32,
                h: sx(layout::ROW_H, s),
                button: SkinButton::PlaylistRow(i),
            });
        }
        let scroll_x = w as i32 - sx(layout::PAD + layout::SCROLL_W, s);
        r.push(HitRegion {
            x: scroll_x,
            y: sx(layout::LIST_Y, s),
            w: sx(layout::SCROLL_W, s),
            h: list_h as i32,
            button: SkinButton::PlaylistScrollBar,
        });
        let footer_y = h as i32 - sx(layout::FOOTER_H + layout::PAD, s);
        let fw = (w as i32 - 5 * sx(layout::PAD, s)) / 4;
        r.push(HitRegion {
            x: sx(layout::PAD, s),
            y: footer_y,
            w: fw,
            h: sx(layout::FOOTER_H, s),
            button: SkinButton::OpenFiles,
        });
        r.push(HitRegion {
            x: sx(layout::PAD, s) + fw + sx(layout::PAD, s),
            y: footer_y,
            w: fw,
            h: sx(layout::FOOTER_H, s),
            button: SkinButton::OpenFolder,
        });
        r.push(HitRegion {
            x: sx(layout::PAD, s) + 2 * (fw + sx(layout::PAD, s)),
            y: footer_y,
            w: fw,
            h: sx(layout::FOOTER_H, s),
            button: SkinButton::OpenUrl,
        });
        r.push(HitRegion {
            x: sx(layout::PAD, s) + 3 * (fw + sx(layout::PAD, s)),
            y: footer_y,
            w: fw,
            h: sx(layout::FOOTER_H, s),
            button: SkinButton::AnalyzeAllPlaylist,
        });
        // Bottom-right resize grip.
        r.push(HitRegion {
            x: w as i32 - sx(layout::RESIZE, s),
            y: h as i32 - sx(layout::RESIZE, s),
            w: sx(layout::RESIZE, s),
            h: sx(layout::RESIZE, s),
            button: SkinButton::ResizeSe,
        });
        r
    }
    fn eq_hits(scale: u32) -> Vec<HitRegion> {
        let s = scale.max(1);
        let mut r = Vec::new();
        r.push(HitRegion {
            x: 0,
            y: 0,
            w: sx(EQ_W as i32 - 46, s),
            h: sx(layout::TITLE_BAR_H, s),
            button: SkinButton::TitleDrag,
        });
        r.push(HitRegion {
            x: sx(EQ_W as i32 - 22, s),
            y: sx(4, s),
            w: sx(16, s),
            h: sx(14, s),
            button: SkinButton::Close,
        });
        r.push(HitRegion {
            x: sx(layout::EQ_ON_X, s),
            y: sx(layout::EQ_ON_Y, s),
            w: sx(layout::EQ_ON_W, s),
            h: sx(layout::EQ_ON_H, s),
            button: SkinButton::EqOn,
        });
        r.push(HitRegion {
            x: sx(layout::EQ_PRESETS_X, s),
            y: sx(layout::EQ_ON_Y, s),
            w: sx(layout::EQ_PRESETS_W, s),
            h: sx(layout::EQ_ON_H, s),
            button: SkinButton::EqPresets,
        });
        r.push(HitRegion {
            x: sx(layout::PREAMP_X, s),
            y: sx(layout::EQ_GRAPH_TOP, s),
            w: sx(layout::PREAMP_W, s),
            h: sx(layout::EQ_GRAPH_BOTTOM - layout::EQ_GRAPH_TOP, s),
            button: SkinButton::EqPreamp,
        });
        for i in 0..10i32 {
            r.push(HitRegion {
                x: sx(layout::EQ_BAND0_X + i * layout::EQ_BAND_SPACING, s),
                y: sx(layout::EQ_GRAPH_TOP, s),
                w: sx(layout::EQ_BAND_W, s),
                h: sx(layout::EQ_GRAPH_BOTTOM - layout::EQ_GRAPH_TOP, s),
                button: SkinButton::EqBand(i as usize),
            });
        }
        r
    }
    fn tool_hits(kind: WindowKind, scale: u32) -> Vec<HitRegion> {
        let s = scale.max(1);
        let mut r = Vec::new();
        r.push(HitRegion {
            x: 0,
            y: 0,
            w: sx(TOOLS_W as i32 - 28, s),
            h: sx(layout::TITLE_BAR_H, s),
            button: SkinButton::TitleDrag,
        });
        r.push(HitRegion {
            x: sx(TOOLS_W as i32 - 22, s),
            y: sx(4, s),
            w: sx(16, s),
            h: sx(14, s),
            button: SkinButton::Close,
        });

        let pad = sx(tool::PAD as i32, s);
        let btn_w = sx(tool::BTN_W as i32, s);
        let btn_h = sx(tool::BTN_H as i32, s);
        let gap = sx(6, s);
        let row_y = sx(tool::ROW_Y as i32, s);

        match kind {
            WindowKind::Speed => {
                let presets = [50u16, 75, 100, 125, 150, 200];
                for (i, percent) in presets.iter().enumerate() {
                    r.push(HitRegion {
                        x: pad + (btn_w + gap) * i as i32,
                        y: row_y,
                        w: btn_w,
                        h: btn_h,
                        button: SkinButton::SetSpeed(*percent),
                    });
                }
            }
            // Info de pista: el contenido lo pinta y lo maneja la app.
            WindowKind::Analysis => {}
            WindowKind::Reverse => {
                r.push(HitRegion {
                    x: pad,
                    y: row_y,
                    w: sx(170, s),
                    h: btn_h,
                    button: SkinButton::ReverseToggle,
                });
            }
            _ => {}
        }
        r
    }

    /// Hit regions for the Tools window (library actions).
    fn tools_window_hits(scale: u32) -> Vec<HitRegion> {
        let s = scale.max(1);
        vec![
            HitRegion {
                x: 0,
                y: 0,
                w: sx(TOOLS_PANEL_W as i32 - 28, s),
                h: sx(layout::TITLE_BAR_H, s),
                button: SkinButton::TitleDrag,
            },
            HitRegion {
                x: sx(TOOLS_PANEL_W as i32 - 22, s),
                y: sx(4, s),
                w: sx(16, s),
                h: sx(14, s),
                button: SkinButton::Close,
            },
        ]
    }

    fn settings_hits(tab: usize, scale: u32) -> Vec<HitRegion> {
        let s = scale.max(1);
        let mut r = Vec::new();
        r.push(HitRegion {
            x: 0,
            y: 0,
            w: sx(SETTINGS_W as i32 - 28, s),
            h: sx(layout::TITLE_BAR_H, s),
            button: SkinButton::TitleDrag,
        });
        r.push(HitRegion {
            x: sx(SETTINGS_W as i32 - 22, s),
            y: sx(4, s),
            w: sx(16, s),
            h: sx(14, s),
            button: SkinButton::Close,
        });
        // Pestañas: Appearance | Mix | Normalize | BPM Sync | Pitch | Lyrics
        for index in 0..crate::theme::SETTINGS_TABS.len() {
            r.push(HitRegion {
                x: sx(layout::PAD + index as i32 * crate::theme::SETTINGS_TAB_STEP, s),
                y: sx(layout::TAB_Y, s),
                w: sx(crate::theme::SETTINGS_TAB_W, s),
                h: sx(layout::TAB_H, s),
                button: SkinButton::SettingsTab(index),
            });
        }
        // Los controles del tema solo aplican a la pestaña Appearance.
        if tab == 0 {
            for (i, _) in ThemeId::all().iter().enumerate() {
                r.push(HitRegion {
                    x: sx(layout::PAD, s),
                    y: sx(layout::THEME_ROWS_Y + i as i32 * 28, s),
                    w: sx(SETTINGS_W as i32 - 2 * layout::PAD, s),
                    h: sx(24, s),
                    button: SkinButton::SelectTheme(i),
                });
            }
            r.push(HitRegion {
                x: sx(layout::PAD, s),
                y: sx(layout::SCALE_Y, s),
                w: sx(SETTINGS_W as i32 - 2 * layout::PAD, s),
                h: sx(layout::SCALE_H, s),
                button: SkinButton::UiScale,
            });
            let (x, y, w, h) = crate::theme::about_hit(layout::PAD);
            r.push(HitRegion { x: sx(x, s), y: sx(y, s), w: sx(w, s), h: sx(h, s), button: SkinButton::AboutLicenses });
        } else if tab == 1 {
            // Mix: on/off + duración en segundos.
            r.push(HitRegion {
                x: sx(SETTINGS_W as i32 - layout::PAD - 44, s),
                y: sx(82, s),
                w: sx(38, s),
                h: sx(18, s),
                button: SkinButton::ToggleMixButton,
            });
            r.push(Self::settings_slider_hit(SkinButton::CrossfadeSlider, s));
        } else if tab == 2 {
            // Normalize: on/off + objetivos en LUFS.
            r.push(HitRegion {
                x: sx(SETTINGS_W as i32 - layout::PAD - 44, s),
                y: sx(82, s),
                w: sx(38, s),
                h: sx(18, s),
                button: SkinButton::NormalizeToggle,
            });
            r.push(Self::settings_slider_hit(SkinButton::NormalizeSlider, s));
        } else if tab == 3 {
            // BPM Sync: on/off + tempo objetivo.
            r.push(HitRegion {
                x: sx(SETTINGS_W as i32 - layout::PAD - 44, s),
                y: sx(82, s),
                w: sx(38, s),
                h: sx(18, s),
                button: SkinButton::BpmSyncToggle,
            });
            r.push(Self::settings_slider_hit(SkinButton::BpmSlider, s));
        } else if tab == 7 {
            // DJ: on/off + compases.
            r.push(HitRegion {
                x: sx(SETTINGS_W as i32 - layout::PAD - 44, s),
                y: sx(82, s),
                w: sx(38, s),
                h: sx(18, s),
                button: SkinButton::DjToggle,
            });
            r.push(Self::settings_slider_hit(SkinButton::DjBarsSlider, s));
        } else if tab == 6 {
            for i in 0..4 {
                let (x, y, w, h) = crate::theme::settings_row_hit(i, i % 2 == 0, layout::PAD);
                r.push(HitRegion { x: sx(x, s), y: sx(y, s), w: sx(w, s), h: sx(h, s), button: SkinButton::ScrobbleRow(i) });
            }
        } else if tab == 5 {
            r.push(HitRegion {
                x: sx(SETTINGS_W as i32 - layout::PAD - 44, s),
                y: sx(82, s),
                w: sx(38, s),
                h: sx(18, s),
                button: SkinButton::LyricsOnlineToggle,
            });
            for i in 0..2 {
                r.push(HitRegion {
                    x: sx(layout::PAD, s),
                    y: sx(EXTRA_ROW_Y + i * EXTRA_ROW_STEP, s),
                    w: sx(SETTINGS_W as i32 - 2 * layout::PAD, s),
                    h: sx(26, s),
                    button: SkinButton::LyricsExtra(i as usize),
                });
            }
        } else {
            // Pitch: pitch fijo on/off + transponer + calidad.
            r.push(HitRegion {
                x: sx(SETTINGS_W as i32 - layout::PAD - 44, s),
                y: sx(82, s),
                w: sx(38, s),
                h: sx(18, s),
                button: SkinButton::TogglePitchLock,
            });
            r.push(Self::settings_slider_hit(SkinButton::TransposeSlider, s));
        }
        // Control segmentado (Normalize: modo; Pitch: calidad).
        let options = match tab {
            1 | 2 | 7 => 2,
            4 => 3,
            _ => 0,
        };
        for i in 0..options {
            let (x, w) = Self::segment_rect(i, options);
            r.push(HitRegion {
                x: sx(x, s),
                y: sx(SEGMENT_Y, s),
                w: sx(w, s),
                h: sx(20, s),
                button: if tab == 1 {
                    SkinButton::GaplessMode(i == 0)
                } else if tab == 7 {
                    SkinButton::DjBassSwap(i == 0)
                } else if tab == 2 {
                    SkinButton::NormalizeMode(i == 1)
                } else {
                    SkinButton::PitchQuality(i as u8)
                },
            });
        }
        r
    }

    /// Posición (x, ancho) lógica de la opción `i` de `n` del control
    /// segmentado de Settings (alineado a la derecha).
    fn segment_rect(i: usize, n: usize) -> (i32, i32) {
        let total = 216;
        let gap = 4;
        let w = (total - gap * (n as i32 - 1)) / n as i32;
        let x0 = SETTINGS_W as i32 - layout::PAD - total;
        (x0 + i as i32 * (w + gap), w)
    }
    /// Zona de la barra de Settings (alta para acertar fácil).
    fn settings_slider_hit(button: SkinButton, s: u32) -> HitRegion {
        HitRegion {
            x: sx(layout::PAD, s),
            y: sx(MIX_SLIDER_Y - 6, s),
            w: sx(SETTINGS_W as i32 - 2 * layout::PAD, s),
            h: sx(layout::SCALE_H + 12, s),
            button,
        }
    }
    fn ratio_x(x: i32, bar_x: i32, bar_w: i32, scale: u32) -> f64 {
        let s = scale.max(1);
        ((x - sx(bar_x, s)) as f64 / sx(bar_w, s).max(1) as f64).clamp(0.0, 1.0)
    }

}

impl Theme for DarkStudioTheme {
    fn id(&self) -> ThemeId {
        self.id
    }
    fn modal_style(&self) -> ModalStyle {
        ModalStyle::dark_studio(self.typeface())
    }
    fn window_size(&self, kind: WindowKind, scale: u32) -> (u32, u32) {
        let s = scale.max(1);
        match kind {
            WindowKind::Main => (su(MAIN_W, s), su(MAIN_H, s)),
            WindowKind::Playlist => (su(PL_W, s), su(PL_H, s)),
            WindowKind::Eq => (su(EQ_W, s), su(EQ_H, s)),
            WindowKind::Settings => (su(SETTINGS_W, s), su(SETTINGS_H, s)),
            WindowKind::Analysis | WindowKind::Lyrics => (su(TOOLS_W, s), su(INFO_H, s)),
            WindowKind::Dj => (su(TOOLS_W, s), su(DJ_H, s)),
            WindowKind::Tools => (su(TOOLS_PANEL_W, s), su(TOOLS_PANEL_H, s)),
            WindowKind::Speed | WindowKind::Reverse => (su(TOOLS_W, s), su(TOOLS_H, s)),
        }
    }
    fn playlist_visible_rows(&self) -> usize {
        VISIBLE_ROWS
    }
    fn playlist_visible_rows_for_height(&self, height_px: u32, scale: u32) -> usize {
        let (_, _, rows, _, _) = Self::pl_metrics(su(PL_W, scale.max(1)), height_px, scale);
        rows
    }
    fn paint_main(&mut self, ctx: &ThemeContext<'_>) -> RgbaImage {
        let s = ctx.scale.max(1);
        let (w, h) = self.window_size(WindowKind::Main, s);
        let mut img = RgbaImage::from_pixel(w, h, image::Rgba(BG));
        self.title_bar(&mut img, "RustAMP", s, w);

        let title = if ctx.track_title.is_empty() {
            ctx.status_message
        } else {
            ctx.track_title
        };
        let title_w = su((MAIN_W as i32 - layout::PAD * 2 - layout::TIME_W) as u32, s);
        self.draw_clipped(
            &mut img,
            su(layout::PAD as u32, s),
            su(layout::TITLE_Y as u32, s),
            title_w,
            title,
            image::Rgba(TEXT),
            s,
        );
        self.draw_clipped(
            &mut img,
            su(MAIN_W as u32 - layout::TIME_W as u32 - layout::PAD as u32, s),
            su(layout::TITLE_Y as u32, s),
            su(layout::TIME_W as u32, s),
            ctx.time_text,
            image::Rgba(ACCENT),
            s,
        );

        let seek_x = su(layout::PAD as u32, s);
        let seek_y = su(layout::SEEK_Y as u32, s);
        let seek_w = su(MAIN_W as u32 - 2 * layout::PAD as u32, s);
        let seek_h = su(layout::SEEK_H as u32, s);
        let ratio = if ctx.duration_ms > 0 {
            (ctx.position_ms as f64 / ctx.duration_ms as f64).clamp(0.0, 1.0)
        } else {
            0.0
        };
        Self::hslider(&mut img, seek_x, seek_y, seek_w, seek_h, ratio, ACCENT);

        let sx = su(layout::SPEC_X as u32, s);
        let sy = su(layout::SPEC_Y as u32, s);
        let sw = su(layout::SPEC_W as u32, s);
        let sh = su(layout::SPEC_H as u32, s);
        Self::rounded_fill(&mut img, sx, sy, sw, sh, su(3, s), PANEL);
        // Estado en reposo: 16 barras bajas apagadas, para que el analizador no
        // se vea como un recuadro vacío cuando no suena nada.
        {
            let bars = 16u32;
            let bw = (sw / bars).max(2);
            let idle_h = su(2, s).max(1);
            for i in 0..bars {
                let bx = sx + i * bw + 1;
                Self::fill(
                    &mut img,
                    bx,
                    sy + sh.saturating_sub(idle_h + su(2, s)),
                    bw.saturating_sub(2),
                    idle_h,
                    TRACK,
                );
            }
        }
        if !ctx.spectrum.is_empty() {
            let bars = ctx.spectrum.len().min(16);
            let bw = (sw / bars as u32).max(2);
            for (i, &v) in ctx.spectrum.iter().take(bars).enumerate() {
                let bh = ((v.clamp(0.0, 1.0) as f32) * sh as f32) as u32;
                let bx = sx + i as u32 * bw + 1;
                Self::fill(
                    &mut img,
                    bx,
                    sy + sh.saturating_sub(bh),
                    bw.saturating_sub(2),
                    bh.max(1),
                    ACCENT,
                );
            }
        }

        self.resources.icons.blit(
            &mut img,
            IconId::Volume,
            su(layout::VOL_X as u32 - 16, s),
            su(layout::VOL_Y as u32 - 2, s),
            su(12, s),
        );
        Self::hslider(
            &mut img,
            su(layout::VOL_X as u32, s),
            su(layout::VOL_Y as u32, s),
            su(layout::VOL_W as u32, s),
            su(layout::VOL_H as u32, s),
            ctx.volume as f64 / 255.0,
            ACCENT,
        );
        let vol_pct = ctx.volume as u32 * 100 / 255;
        let vol_label = format!("VOL {vol_pct}%");
        self.draw_centered(
            &mut img,
            su(layout::VOL_X as u32, s),
            su(layout::VOL_Y as u32 + 11, s),
            su(layout::VOL_W as u32, s),
            &vol_label,
            image::Rgba(MUTED),
            s,
            ui_font::TextSize::Caption,
        );

        self.resources.icons.blit(
            &mut img,
            IconId::Balance,
            su(layout::BAL_X as u32 - 16, s),
            su(layout::BAL_Y as u32 - 2, s),
            su(12, s),
        );
        Self::hslider(
            &mut img,
            su(layout::BAL_X as u32, s),
            su(layout::BAL_Y as u32, s),
            su(layout::BAL_W as u32, s),
            su(layout::BAL_H as u32, s),
            ctx.balance as f64 / 255.0,
            BAL_FILL,
        );
        let bal_label = match ctx.balance {
            0..=85 => "L",
            86..=170 => "C",
            _ => "R",
        };
        let bal_text = format!("BAL {bal_label}");
        self.draw_centered(
            &mut img,
            su(layout::BAL_X as u32, s),
            su(layout::BAL_Y as u32 + 11, s),
            su(layout::BAL_W as u32, s),
            &bal_text,
            image::Rgba(MUTED),
            s,
            ui_font::TextSize::Caption,
        );

        let sh_bg = if ctx.shuffle { ACCENT } else { PANEL2 };
        let rp_bg = if !matches!(ctx.repeat, rustamp_core::events::RepeatMode::Off) {
            ACCENT
        } else {
            PANEL2
        };
        // Fila de iconos a la derecha del transporte:
        // shuffle · repeat · mix (flechas entrelazadas) · normalize · pitch.
        let toggle_y = layout::TOGGLE_ROW_Y;
        let toggle_x0 = layout::TOGGLE_ROW_X;
        let toggle_size = layout::TOGGLE;
        let icon_sz = 14;

        // Shuffle
        Self::rounded_fill(
            &mut img,
            su(toggle_x0 as u32, s),
            su(toggle_y as u32, s),
            su(toggle_size as u32, s),
            su(toggle_size as u32, s),
            su(5, s),
            sh_bg,
        );
        self.resources.icons.blit(
            &mut img,
            IconId::Shuffle,
            su(toggle_x0 as u32 + 3, s),
            su(toggle_y as u32 + 3, s),
            su(icon_sz, s),
        );

        // Repeat (con "1" cuando repite una sola canción).
        let repeat_x = toggle_x0 + toggle_size + 3;
        Self::rounded_fill(
            &mut img,
            su(repeat_x as u32, s),
            su(toggle_y as u32, s),
            su(toggle_size as u32, s),
            su(toggle_size as u32, s),
            su(5, s),
            rp_bg,
        );
        // Apagado: icono atenuado. Toda la lista: fondo de acento.
        // Una canción: fondo de acento + bucle con un "1" grande.
        let rep_icon = if ctx.repeat == rustamp_core::events::RepeatMode::One {
            IconId::RepeatOne
        } else {
            IconId::Repeat
        };
        let rep_rgb = if ctx.repeat == rustamp_core::events::RepeatMode::Off { [120, 128, 142] } else { [236, 242, 250] };
        self.resources.icons.blit_tinted(
            &mut img,
            rep_icon,
            su((repeat_x + 3) as u32, s),
            su(toggle_y as u32 + 3, s),
            su(icon_sz, s),
            rep_rgb,
        );

        // Mix (flechas entrelazadas) — activa/desactiva el crossfade.
        let mix_x = toggle_x0 + 2 * (toggle_size + 3);
        let mix_bg = if ctx.mix_enabled { ACCENT } else { PANEL2 };
        Self::rounded_fill(
            &mut img,
            su(mix_x as u32, s),
            su(toggle_y as u32, s),
            su(toggle_size as u32, s),
            su(toggle_size as u32, s),
            su(5, s),
            mix_bg,
        );
        self.resources.icons.blit(
            &mut img,
            IconId::Mix,
            su(mix_x as u32 + 3, s),
            su(toggle_y as u32 + 3, s),
            su(icon_sz, s),
        );

        // Normalize (niveles bajo un techo) — on/off.
        // DJ (disco) — mezcla con beats alineados, junto a Mix.
        let dj_x = toggle_x0 + 3 * (toggle_size + 3);
        Self::rounded_fill(
            &mut img,
            su(dj_x as u32, s),
            su(toggle_y as u32, s),
            su(toggle_size as u32, s),
            su(toggle_size as u32, s),
            su(5, s),
            if ctx.dj_enabled { ACCENT } else { PANEL2 },
        );
        self.resources.icons.blit(
            &mut img,
            IconId::Dj,
            su(dj_x as u32 + 3, s),
            su(toggle_y as u32 + 3, s),
            su(icon_sz, s),
        );

        let norm_x = toggle_x0 + 4 * (toggle_size + 3);
        let norm_bg = if ctx.normalize_enabled { ACCENT } else { PANEL2 };
        Self::rounded_fill(
            &mut img,
            su(norm_x as u32, s),
            su(toggle_y as u32, s),
            su(toggle_size as u32, s),
            su(toggle_size as u32, s),
            su(5, s),
            norm_bg,
        );
        self.resources.icons.blit(
            &mut img,
            IconId::Normalize,
            su(norm_x as u32 + 3, s),
            su(toggle_y as u32 + 3, s),
            su(icon_sz, s),
        );

        // Pitch lock (nota: tono constante) — on/off.
        let pitch_icon_x = toggle_x0 + 5 * (toggle_size + 3);
        let pitch_icon_bg = if ctx.pitch_lock { ACCENT } else { PANEL2 };
        Self::rounded_fill(
            &mut img,
            su(pitch_icon_x as u32, s),
            su(toggle_y as u32, s),
            su(toggle_size as u32, s),
            su(toggle_size as u32, s),
            su(5, s),
            pitch_icon_bg,
        );
        self.resources.icons.blit(
            &mut img,
            IconId::Pitch,
            su(pitch_icon_x as u32 + 3, s),
            su(toggle_y as u32 + 3, s),
            su(icon_sz, s),
        );
        // BPM Sync (metrónomo) — on/off; el tempo objetivo va en el tooltip.
        let bpm_x = toggle_x0 + 6 * (toggle_size + 3);
        Self::rounded_fill(
            &mut img,
            su(bpm_x as u32, s),
            su(toggle_y as u32, s),
            su(toggle_size as u32, s),
            su(toggle_size as u32, s),
            su(5, s),
            if ctx.bpm_sync_enabled { ACCENT } else { PANEL2 },
        );
        self.resources.icons.blit(
            &mut img,
            IconId::Metronome,
            su(bpm_x as u32 + 3, s),
            su(toggle_y as u32 + 3, s),
            su(icon_sz, s),
        );


        let total = layout::BTN * 3 + layout::BTN_PLAY + layout::REVERSE_BTN + 2 + 6 + 10 * 3;
        let start = (MAIN_W as i32 - total) / 2;
        let mut x = start;
        let y = layout::TRANSPORT_Y;

        let draw_btn = |img: &mut RgbaImage,
                        icons: &mut crate::icons::IconAtlas,
                        x: i32,
                        y: i32,
                        size: i32,
                        icon: IconId,
                        primary: bool| {
            let bg = if primary { ACCENT_DIM } else { PANEL2 };
            Self::rounded_fill(
                img,
                su(x as u32, s),
                su(y as u32, s),
                su(size as u32, s),
                su(size as u32, s),
                su(7, s),
                bg,
            );
            let icon_sz = su(size as u32 - 8, s);
            icons.blit(img, icon, su(x as u32 + 4, s), su(y as u32 + 4, s), icon_sz);
        };

        draw_btn(
            &mut img,
            &mut self.resources.icons,
            x,
            y,
            layout::BTN,
            IconId::Prev,
            false,
        );
        x += layout::BTN + 10;
        let play_icon = if ctx.playback == PlaybackState::Playing {
            IconId::Pause
        } else {
            IconId::Play
        };
        draw_btn(
            &mut img,
            &mut self.resources.icons,
            x,
            y - 3,
            layout::BTN_PLAY,
            play_icon,
            true,
        );
        // Botón de reversa (flecha invertida) junto al Play.
        {
            let rev_x = x + layout::BTN_PLAY + 2;
            let rev_y = y + 3;
            let rev_size = layout::REVERSE_BTN;
            let bg = if ctx.reverse_enabled { ACCENT } else { PANEL2 };
            Self::rounded_fill(
                &mut img,
                su(rev_x as u32, s),
                su(rev_y as u32, s),
                su(rev_size as u32, s),
                su(rev_size as u32, s),
                su(4, s),
                bg,
            );
            let rev_icon = su(rev_size as u32 - 8, s);
            self.resources.icons.blit(
                &mut img,
                IconId::Reverse,
                su(rev_x as u32 + 4, s),
                su(rev_y as u32 + 4, s),
                rev_icon,
            );
        }
        x += layout::BTN_PLAY + 2 + layout::REVERSE_BTN + 6;
        draw_btn(
            &mut img,
            &mut self.resources.icons,
            x,
            y,
            layout::BTN,
            IconId::Stop,
            false,
        );
        x += layout::BTN + 10;
        draw_btn(
            &mut img,
            &mut self.resources.icons,
            x,
            y,
            layout::BTN,
            IconId::Next,
            false,
        );

        // Velocidad: − [valor] + y checkbox de pitch.
        let speed_y = su(layout::SPEED_ROW_Y as u32, s);
        let speed_h = su(layout::TOOL_ROW_H as u32, s);
        let speed_w = su(layout::SPEED_BTN as u32, s);
        let speed_x = su(layout::PAD as u32, s);
        Self::rounded_fill(&mut img, speed_x, speed_y, speed_w, speed_h, su(4, s), PANEL2);
        self.draw_centered(
            &mut img,
            speed_x,
            speed_y + su(2, s),
            speed_w,
            "−",
            image::Rgba(TEXT),
            s,
            ui_font::TextSize::Body,
        );
        let plus_x = speed_x + speed_w + su(4, s);
        Self::rounded_fill(&mut img, plus_x, speed_y, speed_w, speed_h, su(4, s), PANEL2);
        self.draw_centered(
            &mut img,
            plus_x,
            speed_y + su(2, s),
            speed_w,
            "+",
            image::Rgba(TEXT),
            s,
            ui_font::TextSize::Body,
        );
        // Valor actual de la velocidad.
        let label_x = su(layout::SPEED_LABEL_X as u32, s);
        self.draw(
            &mut img,
            label_x,
            speed_y + su(3, s),
            &format!("{:.2}×", ctx.playback_rate),
            image::Rgba(ACCENT),
            s,
        );
        // Tool row — Analysis
        let tool_y = su(layout::TOOLS_ROW_Y as u32, s);
        let tool_h = su(layout::DOCK_H as u32, s);
        let tool_w = su(layout::TOOL_BTN_W as u32, s);
        let tool_gap = su(4, s);
        let tool_x0 = su(layout::TOOLS_ROW_X as u32, s);
        let _ = tool_gap;
        // Info de pista: botón con icono ⓘ (activo = fondo acentuado).
        {
            let x = tool_x0;
            let bg = if ctx.analysis_open { ACCENT } else { PANEL2 };
            Self::rounded_fill(&mut img, x, tool_y, tool_w, tool_h, su(4, s), bg);
            let sz = tool_h.saturating_sub(su(4, s)).max(8);
            self.resources.icons.blit(
                &mut img,
                IconId::Info,
                x + tool_w.saturating_sub(sz) / 2,
                tool_y + tool_h.saturating_sub(sz) / 2,
                sz,
            );
        }
        // Letras: segundo botón de la fila.
        {
            let x = tool_x0 + tool_w + su(4, s);
            let bg = if ctx.lyrics_open { ACCENT } else { PANEL2 };
            Self::rounded_fill(&mut img, x, tool_y, tool_w, tool_h, su(4, s), bg);
            let sz = tool_h.saturating_sub(su(4, s)).max(8);
            self.resources.icons.blit(
                &mut img,
                IconId::Lyrics,
                x + tool_w.saturating_sub(sz) / 2,
                tool_y + tool_h.saturating_sub(sz) / 2,
                sz,
            );
        }

        // Bottom dock — reopen EQ / Playlist after closing them.
        let dock_y = su(layout::DOCK_Y as u32, s);
        let dock_h = su(layout::DOCK_H as u32, s);
        Self::fill(
            &mut img,
            0,
            dock_y.saturating_sub(su(2, s)),
            w,
            su(2, s),
            PANEL,
        );

        // EQ (texto), Playlist y Tools (iconos): mismo tamaño que ⓘ.
        let on_fg = [18, 20, 26, 255];
        let bw = su(layout::DOCK_BTN_W as u32, s);
        let step = su((layout::DOCK_BTN_W + layout::DOCK_GAP) as u32, s);
        let x0 = su(layout::PAD as u32, s);
        let eq_x = x0;
        Self::rounded_fill(&mut img, eq_x, dock_y, bw, dock_h, su(5, s), if ctx.eq_open { ACCENT } else { PANEL2 });
        self.draw_centered(
            &mut img,
            eq_x,
            dock_y + su(4, s),
            bw,
            "EQ",
            image::Rgba(if ctx.eq_open { on_fg } else { TEXT }),
            s,
            ui_font::TextSize::Body,
        );
        let isz = dock_h.saturating_sub(su(4, s)).max(8);
        for (i, (icon, open)) in [(IconId::PlaylistIcon, ctx.playlist_open), (IconId::Tools, ctx.tools_open)].iter().enumerate() {
            let x = x0 + step * (i as u32 + 1);
            Self::rounded_fill(&mut img, x, dock_y, bw, dock_h, su(5, s), if *open { ACCENT } else { PANEL2 });
            self.resources.icons.blit(&mut img, *icon, x + bw.saturating_sub(isz) / 2, dock_y + dock_h.saturating_sub(isz) / 2, isz);
        }

        let gx = su(MAIN_W as u32 - layout::PAD as u32 - layout::SETTINGS_BTN as u32, s);
        Self::rounded_fill(
            &mut img,
            gx,
            dock_y,
            su(layout::SETTINGS_BTN as u32, s),
            dock_h,
            su(4, s),
            if ctx.settings_open { ACCENT_DIM } else { PANEL2 },
        );
        if ctx.settings_open {
            self.resources.icons.blit_tinted(
                &mut img,
                IconId::Settings,
                gx + su(4, s),
                dock_y + su(3, s),
                su(14, s),
                [on_fg[0], on_fg[1], on_fg[2]],
            );
        } else {
            self.resources.icons.blit(
                &mut img,
                IconId::Settings,
                gx + su(4, s),
                dock_y + su(3, s),
                su(14, s),
            );
        }

        img
    }
    fn paint_playlist(&mut self, ctx: &ThemeContext<'_>) -> RgbaImage {
        let s = ctx.scale.max(1);
        let (w, h, rows, list_w, list_h) = Self::pl_metrics(ctx.surface_w, ctx.surface_h, s);
        let mut img = RgbaImage::from_pixel(w, h, image::Rgba(BG));
        let title = if ctx.favorites_filter {
            "Playlist · Favorites"
        } else {
            "Playlist"
        };
        self.title_bar_close_only(&mut img, title, s, w);

        // Playlist toolbar: [icon name ▼] [+] [-] .............. [☆ Favs]
        let tb_y = su(layout::TOOLBAR_Y as u32, s);
        let tb_h = su(layout::TOOLBAR_H as u32, s);
        let pad = su(layout::PAD as u32, s);
        let chip_w = su(58, s);
        let chip_x = w.saturating_sub(chip_w + pad);
        let plus_w = su(18, s);
        let minus_w = su(18, s);
        let rescan_w = su(20, s);
        let sort_w = su(20, s);
        let icon_sz = su(12, s);
        let name_w = w
            .saturating_sub(pad * 2 + plus_w + minus_w + rescan_w + sort_w + chip_w + su(20, s))
            .max(su(72, s));
        Self::rounded_fill(&mut img, pad, tb_y, name_w, tb_h, su(4, s), PANEL2);
        self.resources.icons.blit(
            &mut img,
            IconId::Library,
            pad + su(3, s),
            tb_y + (tb_h.saturating_sub(icon_sz)) / 2,
            icon_sz,
        );
        self.draw_clipped(
            &mut img,
            pad + su(18, s),
            tb_y + su(3, s),
            name_w.saturating_sub(su(22, s)),
            &format!("▾ {}", ctx.active_playlist_name),
            image::Rgba(TEXT),
            s,
        );
        let plus_x = pad + name_w + su(4, s);
        Self::rounded_fill(&mut img, plus_x, tb_y, plus_w, tb_h, su(4, s), PANEL2);
        self.draw_centered(
            &mut img,
            plus_x,
            tb_y + su(2, s),
            plus_w,
            "+",
            image::Rgba(ACCENT),
            s,
            ui_font::TextSize::Body,
        );
        let minus_x = plus_x + plus_w + su(4, s);
        Self::rounded_fill(&mut img, minus_x, tb_y, minus_w, tb_h, su(4, s), PANEL2);
        self.draw_centered(
            &mut img,
            minus_x,
            tb_y + su(2, s),
            minus_w,
            "−",
            image::Rgba(DANGER),
            s,
            ui_font::TextSize::Body,
        );
        // Botón circular de rescan de la biblioteca.
        let rescan_x = minus_x + minus_w + su(4, s);
        Self::rounded_fill(&mut img, rescan_x, tb_y, rescan_w, tb_h, su(4, s), PANEL2);
        let rescan_icon = su(11, s);
        self.resources.icons.blit(
            &mut img,
            IconId::Refresh,
            rescan_x + (rescan_w.saturating_sub(rescan_icon)) / 2,
            tb_y + (tb_h.saturating_sub(rescan_icon)) / 2,
            rescan_icon,
        );
        // Botón "Ordenar": tres barras de largo creciente.
        let sort_x = rescan_x + rescan_w + su(4, s);
        Self::rounded_fill(&mut img, sort_x, tb_y, sort_w, tb_h, su(4, s), PANEL2);
        sort_glyph(&mut img, sort_x, tb_y, sort_w, tb_h, s, TEXT);
        let chip_bg = if ctx.favorites_filter { ACCENT_DIM } else { PANEL2 };
        Self::rounded_fill(&mut img, chip_x, tb_y, chip_w, tb_h, su(4, s), chip_bg);
        let star = if ctx.favorites_filter {
            IconId::StarFill
        } else {
            IconId::Star
        };
        self.resources.icons.blit(
            &mut img,
            star,
            chip_x + su(4, s),
            tb_y + (tb_h.saturating_sub(icon_sz)) / 2,
            icon_sz,
        );
        self.draw_caption(
            &mut img,
            chip_x + su(18, s),
            tb_y + su(4, s),
            "Favs",
            image::Rgba(if ctx.favorites_filter {
                [18, 20, 26, 255]
            } else {
                TEXT
            }),
            s,
        );

        let list_x = su(layout::LIST_X as u32, s);
        let list_y = su(layout::LIST_Y as u32, s);
        Self::rounded_fill(&mut img, list_x, list_y, list_w, list_h, su(5, s), PANEL);

        if ctx.playlist_len == 0 {
            self.draw(
                &mut img,
                list_x + su(8, s),
                list_y + su(32, s),
                if ctx.favorites_filter {
                    "No favorites yet"
                } else {
                    "No tracks — add files"
                },
                image::Rgba(MUTED),
                s,
            );
        } else {
            let row_h = su(layout::ROW_H as u32, s);
            for (vis, row) in ctx.playlist_rows.iter().enumerate().take(rows) {
                let y = list_y + vis as u32 * row_h;
                if row.selected {
                    Self::fill(&mut img, list_x + su(2, s), y, list_w - su(4, s), row_h, PANEL2);
                }
                if row.playing {
                    Self::fill(&mut img, list_x + su(2, s), y, su(2, s), row_h, ACCENT);
                }
                let mark = if row.favorite { "+ " } else { "  " };
                let fg = if row.playing {
                    ACCENT
                } else if row.selected {
                    TEXT
                } else {
                    MUTED
                };
                let mut title_w = list_w - su(12, s);
                if let Some(extra) = row.extra.as_deref() {
                    let ew = self.measure(extra, s, ui_font::TextSize::Caption);
                    let right = list_x + list_w - su(16, s);
                    ui_font::draw_text_sized(
                        self.typeface(),
                        &mut img,
                        right.saturating_sub(ew),
                        y + su(4, s),
                        extra,
                        image::Rgba(if row.playing { ACCENT } else { MUTED }),
                        s,
                        ui_font::TextSize::Caption,
                    );
                    title_w = title_w.saturating_sub(ew + su(14, s));
                }
                self.draw_clipped(
                    &mut img,
                    list_x + su(6, s),
                    y + su(3, s),
                    title_w,
                    &format!("{mark}{:02}. {}", row.index + 1, row.title),
                    image::Rgba(fg),
                    s,
                );
            }
        }

        if ctx.playlist_len > rows {
            let sb_x = w.saturating_sub(su(layout::PAD as u32 + layout::SCROLL_W as u32, s));
            let sb_w = su(layout::SCROLL_W as u32, s);
            Self::rounded_fill(&mut img, sb_x, list_y, sb_w, list_h, su(3, s), PANEL2);
            let max_scroll = ctx.playlist_len.saturating_sub(rows);
            let thumb_h = (list_h * rows as u32 / ctx.playlist_len as u32).max(su(10, s));
            let travel = list_h.saturating_sub(thumb_h);
            let thumb_y = if max_scroll > 0 {
                list_y + travel * ctx.playlist_scroll as u32 / max_scroll as u32
            } else {
                list_y
            };
            Self::rounded_fill(&mut img, sb_x + 1, thumb_y, sb_w - 2, thumb_h, su(2, s), ACCENT);
        }

        let footer_y = h.saturating_sub(su(layout::FOOTER_H as u32 + layout::PAD as u32, s));
        let fw = (w.saturating_sub(su(5 * layout::PAD as u32, s))) / 4;
        let footer_buttons = ["+ Files", "+ Folder", "+ URL", "Analyze"];
        for (i, label) in footer_buttons.iter().enumerate() {
            let bx = su(layout::PAD as u32, s) + i as u32 * (fw + su(layout::PAD as u32, s));
            let fh = su(layout::FOOTER_H as u32, s);
            Self::rounded_fill(&mut img, bx, footer_y, fw, fh, su(5, s), PANEL2);
            self.draw_centered(
                &mut img,
                bx,
                footer_y + su(4, s),
                fw,
                label,
                image::Rgba(TEXT),
                s,
                ui_font::TextSize::Caption,
            );
        }

        // Resize grip (bottom-right)
        let grip = su(layout::RESIZE as u32, s);
        let gx = w.saturating_sub(grip);
        let gy = h.saturating_sub(grip);
        for i in 0..3u32 {
            let o = su(4 + i as u32 * 3, s);
            Self::fill(
                &mut img,
                gx + o,
                gy + grip.saturating_sub(su(3, s)),
                su(2, s),
                su(2, s),
                MUTED,
            );
            Self::fill(
                &mut img,
                gx + grip.saturating_sub(su(3, s)),
                gy + o,
                su(2, s),
                su(2, s),
                MUTED,
            );
        }

        img
    }
    fn paint_eq(&mut self, ctx: &ThemeContext<'_>) -> RgbaImage {
        let s = ctx.scale.max(1);
        let (w, h) = self.window_size(WindowKind::Eq, s);
        let mut img = RgbaImage::from_pixel(w, h, image::Rgba(BG));
        self.title_bar_close_only(&mut img, "Equalizer", s, w);

        let eq = ctx.equalizer;
        let on_label = if eq.enabled { "EQ ON" } else { "EQ OFF" };
        let on_bg = if eq.enabled { ACCENT } else { PANEL2 };
        let (on_x, on_y) = (su(layout::EQ_ON_X as u32, s), su(layout::EQ_ON_Y as u32, s));
        let (on_w, on_h) = (su(layout::EQ_ON_W as u32, s), su(layout::EQ_ON_H as u32, s));
        Self::rounded_fill(&mut img, on_x, on_y, on_w, on_h, su(3, s), on_bg);
        let caption_px = ui_font::ui_px_sized(self.typeface(), s, ui_font::TextSize::Caption) as u32;
        self.draw_centered(
            &mut img,
            on_x,
            on_y + on_h.saturating_sub(caption_px) / 2,
            on_w,
            on_label,
            image::Rgba(if eq.enabled {
                [18, 20, 26, 255]
            } else {
                TEXT
            }),
            s,
            ui_font::TextSize::Caption,
        );

        let (pr_x, pr_w) = (
            su(layout::EQ_PRESETS_X as u32, s),
            su(layout::EQ_PRESETS_W as u32, s),
        );
        Self::rounded_fill(&mut img, pr_x, on_y, pr_w, on_h, su(3, s), PANEL2);
        self.draw_centered(
            &mut img,
            pr_x,
            on_y + on_h.saturating_sub(caption_px) / 2,
            pr_w,
            "Presets",
            image::Rgba(TEXT),
            s,
            ui_font::TextSize::Caption,
        );

        let top = su(layout::EQ_GRAPH_TOP as u32, s);
        let bottom = su(layout::EQ_GRAPH_BOTTOM as u32, s);
        let graph_h = bottom.saturating_sub(top).max(1);
        let zero_y = top + graph_h / 2;

        // Etiquetas de escala alineadas a la derecha en su propia columna,
        // a la izquierda del deslizador PRE (antes se solapaban).
        let caption_px = ui_font::ui_px_sized(self.typeface(), s, ui_font::TextSize::Caption) as u32;
        let label_col_w = su(layout::PREAMP_X as u32 - 3, s);
        for (text, y) in [
            ("+12", top.saturating_sub(caption_px / 2)),
            ("0", zero_y.saturating_sub(caption_px / 2)),
            ("-12", bottom.saturating_sub(caption_px / 2)),
        ] {
            let tw = self.measure(text, s, ui_font::TextSize::Caption);
            let x = (su(2, s) + label_col_w).saturating_sub(tw);
            ui_font::draw_text_sized(
                self.typeface(),
                &mut img,
                x,
                y,
                text,
                image::Rgba(MUTED),
                s,
                ui_font::TextSize::Caption,
            );
        }
        // Línea de 0 dB (1 unidad de alto; antes usaba `s` píxeles y pintaba
        // un bloque gris hasta el fondo de la ventana).
        let line_x = su(layout::EQ_BAND0_X as u32 - 4, s);
        Self::fill(
            &mut img,
            line_x,
            zero_y,
            w.saturating_sub(line_x + su(8, s)),
            su(1, s).max(1),
            PANEL2,
        );

        let draw_vslider = |img: &mut RgbaImage, x: u32, db: f32, color: [u8; 4]| {
            let track_w = su(5, s);
            let tx = x + su(2, s);
            Self::rounded_fill(img, tx, top, track_w, graph_h, su(2, s), TRACK);
            let ratio = ((db + 12.0) / 24.0).clamp(0.0, 1.0);
            let fill_h = (graph_h as f32 * ratio) as u32;
            Self::rounded_fill(
                img,
                tx,
                bottom.saturating_sub(fill_h),
                track_w,
                fill_h.max(2),
                su(2, s),
                color,
            );
            let thumb_y = bottom.saturating_sub(fill_h).saturating_sub(su(3, s));
            Self::rounded_fill(img, x, thumb_y, su(10, s), su(8, s), su(3, s), TEXT);
        };

        draw_vslider(
            &mut img,
            su(layout::PREAMP_X as u32, s),
            eq.preamp_db,
            [255, 180, 100, 255],
        );
        {
            let tw = self.measure("PRE", s, ui_font::TextSize::Caption);
            let cx = (su(layout::PREAMP_X as u32, s) + su(5, s)).saturating_sub(tw / 2);
            ui_font::draw_text_sized(
                self.typeface(),
                &mut img,
                cx,
                bottom + su(4, s),
                "PRE",
                image::Rgba([255, 180, 100, 255]),
                s,
                ui_font::TextSize::Caption,
            );
        }

        const LABELS: [&str; 10] = [
            "70", "180", "320", "600", "1K", "3K", "6K", "12K", "14K", "16K",
        ];
        for (i, &gain) in eq.bands_db.iter().enumerate() {
            let x = su((layout::EQ_BAND0_X + i as i32 * layout::EQ_BAND_SPACING) as u32, s);
            draw_vslider(&mut img, x, gain, ACCENT);
            // Centrada bajo el deslizador (10 unidades de ancho), tamaño caption.
            let tw = self.measure(LABELS[i], s, ui_font::TextSize::Caption);
            let cx = (x + su(5, s)).saturating_sub(tw / 2);
            ui_font::draw_text_sized(
                self.typeface(),
                &mut img,
                cx,
                bottom + su(4, s),
                LABELS[i],
                image::Rgba(MUTED),
                s,
                ui_font::TextSize::Caption,
            );
        }

        img
    }

    fn paint_tools(&mut self, ctx: &ThemeContext<'_>) -> RgbaImage {
        // Solo el marco: el contenido lo pinta el panel de herramientas
        // (rustamp-ui/tools_panel.rs) con el estilo de este tema.
        let s = ctx.scale.max(1);
        let (w, h) = self.window_size(WindowKind::Tools, s);
        let mut img = RgbaImage::from_pixel(w, h, image::Rgba(BG));
        self.title_bar_close_only(&mut img, "Herramientas de biblioteca", s, w);
        img
    }

    fn paint_tool_window(&mut self, ctx: &ThemeContext<'_>, kind: WindowKind) -> RgbaImage {
        let s = ctx.scale.max(1);
        let (w, h) = self.window_size(kind, s);
        let mut img = RgbaImage::from_pixel(w, h, image::Rgba(BG));
        let title = match kind {
            WindowKind::Speed => "Playback Speed",
            WindowKind::Analysis => "Track Info",
            WindowKind::Lyrics => "Lyrics",
            WindowKind::Dj => "DJ",
            WindowKind::Reverse => "Reverse Playback",
            _ => "Tools",
        };
        self.title_bar_close_only(&mut img, title, s, w);

        let pad = su(tool::PAD, s);
        let btn_w = su(tool::BTN_W, s);
        let btn_h = su(tool::BTN_H, s);
        let gap = su(6, s);
        let row_y = su(tool::ROW_Y, s);
        let row_h = su(tool::ROW_H, s);

        match kind {
            WindowKind::Speed => {
                // Presets de velocidad (tape-style: cambia tempo y tono).
                let presets: [(&str, f64); 6] = [
                    ("0.50x", 0.5),
                    ("0.75x", 0.75),
                    ("1.00x", 1.0),
                    ("1.25x", 1.25),
                    ("1.50x", 1.5),
                    ("2.00x", 2.0),
                ];
                for (i, (label, value)) in presets.iter().enumerate() {
                    let x = pad + (btn_w + gap) * i as u32;
                    self.tool_button(
                        &mut img,
                        x,
                        row_y,
                        btn_w,
                        btn_h,
                        label,
                        (ctx.playback_rate - value).abs() < 0.01,
                        s,
                    );
                }
                self.tool_row(
                    &mut img,
                    row_y + row_h + su(6, s),
                    "Current rate",
                    &format!("{:.2}x", ctx.playback_rate),
                    s,
                );
                self.tool_row(
                    &mut img,
                    row_y + row_h + su(6, s) + su(22, s),
                    "Pitch",
                    "follows speed (tape)",
                    s,
                );
            }
            WindowKind::Analysis => {}
            WindowKind::Reverse => {
                self.tool_button(
                    &mut img,
                    pad,
                    row_y,
                    su(170, s),
                    btn_h,
                    "Reverse ON/OFF",
                    ctx.reverse_enabled,
                    s,
                );
                self.tool_row(
                    &mut img,
                    row_y + row_h + su(10, s),
                    "Status",
                    if ctx.reverse_enabled {
                        "playing backwards"
                    } else {
                        "forward"
                    },
                    s,
                );
                self.tool_row(
                    &mut img,
                    row_y + row_h + su(32, s),
                    "Note",
                    "track is decoded in memory",
                    s,
                );
            }
            _ => {
                self.tool_row(&mut img, row_y, "Tools", "library manager", s);
            }
        }

        img
    }
    fn paint_settings(&mut self, ctx: &ThemeContext<'_>) -> RgbaImage {
        let s = ctx.scale.max(1);
        let (w, h) = self.window_size(WindowKind::Settings, s);
        let mut img = RgbaImage::from_pixel(w, h, image::Rgba(BG));
        self.title_bar_close_only(&mut img, "Settings", s, w);

        // Pestañas: Appearance | Mix | Normalize | BPM Sync
        let tabs = crate::theme::SETTINGS_TABS;
        for (index, label) in tabs.iter().enumerate() {
            let tab_bg = if ctx.settings_tab == index { ACCENT } else { PANEL2 };
            let tab_x = su((layout::PAD + index as i32 * crate::theme::SETTINGS_TAB_STEP) as u32, s);
            let tab_w = su(crate::theme::SETTINGS_TAB_W as u32, s);
            Self::rounded_fill(
                &mut img,
                tab_x,
                su(layout::TAB_Y as u32, s),
                tab_w,
                su(layout::TAB_H as u32, s),
                su(4, s),
                tab_bg,
            );
            self.draw_centered(
                &mut img,
                tab_x,
                su(layout::TAB_Y as u32 + 5, s),
                tab_w,
                label,
                image::Rgba(if ctx.settings_tab == index {
                    [18, 20, 26, 255]
                } else {
                    TEXT
                }),
                s,
                ui_font::TextSize::Caption,
            );
        }

        // Pestañas hechas de filas (Scrobble).
        let rows = crate::theme::settings_rows(ctx);
        for (i, row) in rows.iter().enumerate() {
            use crate::theme::{SETTINGS_ROW_BTN_W, SETTINGS_ROW_H, SETTINGS_ROW_STEP, SETTINGS_ROWS_Y, SettingsRowKind};
            let y = su((SETTINGS_ROWS_Y + i as i32 * SETTINGS_ROW_STEP) as u32, s);
            let rh = su(SETTINGS_ROW_H as u32, s);
            let pad = su(layout::PAD as u32, s);
            match row.kind {
                SettingsRowKind::Toggle(on) => {
                    Self::rounded_fill(&mut img, pad, y, w - 2 * pad, rh, su(5, s), PANEL);
                    self.draw(&mut img, pad + su(10, s), y + su(5, s), &row.label, image::Rgba(TEXT), s);
                    let sx0 = w - su(layout::PAD as u32 + 44, s);
                    Self::rounded_fill(&mut img, sx0, y + su(3, s), su(38, s), su(18, s), su(4, s), if on { ACCENT } else { PANEL2 });
                    self.draw_centered(
                        &mut img,
                        sx0,
                        y + su(6, s),
                        su(38, s),
                        if on { "ON" } else { "OFF" },
                        image::Rgba(if on { [18, 20, 26, 255] } else { TEXT }),
                        s,
                        ui_font::TextSize::Body,
                    );
                }
                SettingsRowKind::Button(label) => {
                    self.draw(&mut img, pad + su(10, s), y + su(5, s), &row.label, image::Rgba(MUTED), s);
                    if !label.is_empty() {
                        let bw = su(SETTINGS_ROW_BTN_W as u32, s);
                        let bx = w - pad - bw;
                        Self::rounded_fill(&mut img, bx, y, bw, rh, su(4, s), PANEL2);
                        self.draw_centered(&mut img, bx, y + su(6, s), bw, label, image::Rgba(TEXT), s, ui_font::TextSize::Body);
                    }
                }
            }
        }
        if !rows.is_empty() {
            use crate::theme::{SETTINGS_ROW_STEP, SETTINGS_ROWS_Y};
            for (i, hint) in crate::theme::settings_rows_hints(ctx).iter().enumerate() {
                self.draw(
                    &mut img,
                    su(layout::PAD as u32, s),
                    su((SETTINGS_ROWS_Y + rows.len() as i32 * SETTINGS_ROW_STEP + 4 + 16 * i as i32) as u32, s),
                    hint,
                    image::Rgba(MUTED),
                    s,
                );
            }
            return img;
        }

        if let Some((section, toggle_label, enabled)) = crate::theme::settings_toggle(ctx) {
            let row_y = su(78, s);
            self.draw(
                &mut img,
                su(layout::PAD as u32, s),
                su(60, s),
                section,
                image::Rgba(MUTED),
                s,
            );
            let row_h = su(26, s);
            Self::rounded_fill(
                &mut img,
                su(layout::PAD as u32, s),
                row_y,
                w - 2 * su(layout::PAD as u32, s),
                row_h,
                su(5, s),
                PANEL,
            );
            self.draw(
                &mut img,
                su(layout::PAD as u32 + 10, s),
                row_y + su(6, s),
                toggle_label,
                image::Rgba(TEXT),
                s,
            );
            // Estado on/off a la derecha.
            let state_x = w - su(layout::PAD as u32 + 44, s);
            let state_bg = if enabled { ACCENT } else { PANEL2 };
            Self::rounded_fill(
                &mut img,
                state_x,
                row_y + su(4, s),
                su(38, s),
                su(18, s),
                su(4, s),
                state_bg,
            );
            self.draw_centered(
                &mut img,
                state_x,
                row_y + su(7, s),
                su(38, s),
                if enabled { "ON" } else { "OFF" },
                image::Rgba(if enabled { [18, 20, 26, 255] } else { TEXT }),
                s,
                ui_font::TextSize::Body,
            );

            // Fila de opciones
            let opts_y = su(116, s);
            self.draw(
                &mut img,
                su(layout::PAD as u32, s),
                opts_y,
                crate::theme::settings_slider_title(ctx.settings_tab),
                image::Rgba(MUTED),
                s,
            );
            if let Some(slider) = crate::theme::settings_slider(ctx) {
                let lw = self.measure(&slider.value, s, ui_font::TextSize::Body);
                self.draw(
                    &mut img,
                    w - su(layout::PAD as u32, s) - lw,
                    opts_y,
                    &slider.value,
                    image::Rgba(TEXT),
                    s,
                );
                let track_x = su(layout::PAD as u32, s);
                let track_w = su(SETTINGS_W - 2 * layout::PAD as u32, s);
                Self::hslider(
                    &mut img,
                    track_x,
                    su(MIX_SLIDER_Y as u32, s),
                    track_w,
                    su(layout::SCALE_H as u32, s),
                    slider.ratio,
                    ACCENT,
                );
                for (ratio, label) in &slider.ticks {
                    let lw = self.measure(label, s, ui_font::TextSize::Caption);
                    let cx = track_x + (track_w as f64 * ratio) as u32;
                    let x = cx.saturating_sub(lw / 2).clamp(track_x, track_x + track_w - lw);
                    ui_font::draw_text_sized(
                        self.typeface(),
                        &mut img,
                        x,
                        su(MIX_SLIDER_Y as u32 + 14, s),
                        label,
                        image::Rgba(MUTED),
                        s,
                        ui_font::TextSize::Caption,
                    );
                }
                for (i, hint) in slider.hints.iter().enumerate() {
                    self.draw(
                        &mut img,
                        su(layout::PAD as u32, s),
                        su(MIX_SLIDER_Y as u32 + 34 + 16 * i as u32, s),
                        hint,
                        image::Rgba(MUTED),
                        s,
                    );
                }
            }
            // Interruptores extra (pestaña Lyrics), con el mismo estilo.
            let extras = crate::theme::settings_extra_toggles(ctx);
            for (i, (label, on)) in extras.iter().enumerate() {
                let y = su((EXTRA_ROW_Y + i as i32 * EXTRA_ROW_STEP) as u32, s);
                Self::rounded_fill(&mut img, su(layout::PAD as u32, s), y, w - 2 * su(layout::PAD as u32, s), su(26, s), su(5, s), PANEL);
                self.draw(&mut img, su(layout::PAD as u32 + 10, s), y + su(6, s), label, image::Rgba(TEXT), s);
                let sx0 = w - su(layout::PAD as u32 + 44, s);
                Self::rounded_fill(&mut img, sx0, y + su(4, s), su(38, s), su(18, s), su(4, s), if *on { ACCENT } else { PANEL2 });
                self.draw_centered(
                    &mut img,
                    sx0,
                    y + su(7, s),
                    su(38, s),
                    if *on { "ON" } else { "OFF" },
                    image::Rgba(if *on { [18, 20, 26, 255] } else { TEXT }),
                    s,
                    ui_font::TextSize::Body,
                );
            }
            if !extras.is_empty() {
                for (i, hint) in crate::theme::settings_extra_hints(ctx).iter().enumerate() {
                    self.draw(
                        &mut img,
                        su(layout::PAD as u32, s),
                        su((EXTRA_ROW_Y + 2 * EXTRA_ROW_STEP + 4 + 16 * i as i32) as u32, s),
                        hint,
                        image::Rgba(MUTED),
                        s,
                    );
                }
            }
            if let Some(seg) = crate::theme::settings_segmented(ctx) {
                self.draw(
                    &mut img,
                    su(layout::PAD as u32, s),
                    su(SEGMENT_Y as u32 + 4, s),
                    seg.label,
                    image::Rgba(MUTED),
                    s,
                );
                let n = seg.options.len();
                for (i, label) in seg.options.iter().enumerate() {
                    let (x, sw) = Self::segment_rect(i, n);
                    let on = i == seg.selected;
                    Self::rounded_fill(
                        &mut img,
                        su(x as u32, s),
                        su(SEGMENT_Y as u32, s),
                        su(sw as u32, s),
                        su(20, s),
                        su(4, s),
                        if on { ACCENT } else { PANEL2 },
                    );
                    self.draw_centered(
                        &mut img,
                        su(x as u32, s),
                        su(SEGMENT_Y as u32 + 4, s),
                        su(sw as u32, s),
                        label,
                        image::Rgba(if on { [18, 20, 26, 255] } else { TEXT }),
                        s,
                        ui_font::TextSize::Body,
                    );
                }
            }
            return img;
        }

        // Bajo la fila de pestañas (que termina en TAB_Y + TAB_H = 52).
        ui_font::draw_text_sized(
            self.typeface(),
            &mut img,
            su(layout::PAD as u32, s),
            su(55, s),
            "Theme",
            image::Rgba(MUTED),
            s,
            ui_font::TextSize::Caption,
        );

        for (i, theme) in ThemeId::all().iter().enumerate() {
            let y = su((layout::THEME_ROWS_Y + i as i32 * 28) as u32, s);
            let selected = ctx.active_theme == *theme;
            let bg = if selected { PANEL2 } else { PANEL };
            Self::rounded_fill(
                &mut img,
                su(layout::PAD as u32, s),
                y,
                w - 2 * su(layout::PAD as u32, s),
                su(24, s),
                su(5, s),
                bg,
            );
            if selected {
                Self::fill(
                    &mut img,
                    su(layout::PAD as u32, s),
                    y,
                    su(3, s),
                    su(24, s),
                    ACCENT,
                );
            }
            self.draw(
                &mut img,
                su(layout::PAD as u32 + 12, s),
                y + su(6, s),
                theme.display_name(),
                image::Rgba(TEXT),
                s,
            );
        }

        self.draw(
            &mut img,
            su(layout::PAD as u32, s),
            su(layout::SCALE_Y as u32 - 16, s),
            &format!("UI Scale  {}%", ctx.ui_scale_setting),
            image::Rgba(MUTED),
            s,
        );
        let scale_ratio = ((ctx.ui_scale_setting.saturating_sub(50)) as f64) / 250.0;
        Self::hslider(
            &mut img,
            su(layout::PAD as u32, s),
            su(layout::SCALE_Y as u32, s),
            su(SETTINGS_W as u32 - 2 * layout::PAD as u32, s),
            su(layout::SCALE_H as u32, s),
            scale_ratio,
            ACCENT,
        );
        // Marcas en su posición real sobre la barra (antes iban espaciadas
        // a ojo y 300% quedaba a mitad de camino).
        let track_x = su(layout::PAD as u32, s);
        let track_w = su(SETTINGS_W as u32 - 2 * layout::PAD as u32, s);
        for pct in [50u32, 100, 200, 300] {
            let label = format!("{pct}%");
            let lw = self.measure(&label, s, ui_font::TextSize::Caption);
            let cx = track_x + (track_w as u64 * (pct - 50) as u64 / 250) as u32;
            let x = cx.saturating_sub(lw / 2).clamp(track_x, track_x + track_w - lw);
            ui_font::draw_text_sized(
                self.typeface(),
                &mut img,
                x,
                su(layout::SCALE_Y as u32 + 14, s),
                &label,
                image::Rgba(MUTED),
                s,
                ui_font::TextSize::Caption,
            );
        }

        // Acerca de / licencias.
        {
            use crate::theme::{ABOUT_BTN_W, ABOUT_H, ABOUT_LABEL, ABOUT_Y};
            let y = su(ABOUT_Y as u32, s);
            let pad = su(layout::PAD as u32, s);
            self.draw(&mut img, pad, y + su(6, s), ABOUT_LABEL, image::Rgba(MUTED), s);
            let bw = su(ABOUT_BTN_W as u32, s);
            let bx = w - pad - bw;
            Self::rounded_fill(&mut img, bx, y, bw, su(ABOUT_H as u32, s), su(4, s), PANEL2);
            self.draw_centered(&mut img, bx, y + su(6, s), bw, "About & licenses", image::Rgba(TEXT), s, ui_font::TextSize::Body);
        }

        let _ = h;
        img
    }

    fn paint_tooltip(&mut self, img: &mut RgbaImage, text: &str, x: u32, y: u32, scale: u32) {
        if text.is_empty() {
            return;
        }
        let s = scale.max(1);
        let pad = su(5, s);
        let text_w = self.measure(text, s, ui_font::TextSize::Body);
        let box_w = text_w + pad * 2;
        let box_h = su(16, s);
        // Posición: debajo del cursor, ajustada a los bordes de la ventana.
        let mut box_x = x.saturating_sub(box_w / 2);
        let mut box_y = y.saturating_add(su(16, s));
        if box_x + box_w > img.width() {
            box_x = img.width().saturating_sub(box_w);
        }
        if box_y + box_h > img.height() {
            box_y = y.saturating_sub(box_h + su(4, s));
        }
        // Sombra + fondo + borde.
        Self::rounded_fill(
            img,
            box_x + su(1, s),
            box_y + su(1, s),
            box_w,
            box_h,
            su(3, s),
            [0, 0, 0, 160],
        );
        Self::rounded_fill(img, box_x, box_y, box_w, box_h, su(3, s), [14, 16, 22, 245]);
        Self::rounded_fill(img, box_x, box_y, box_w, su(1, s), su(1, s), ACCENT);
        self.draw(
            img,
            box_x + pad,
            box_y + su(3, s),
            text,
            image::Rgba(TEXT),
            s,
        );
    }


    fn hit_test_with_tab(
        &self,
        kind: WindowKind,
        x: i32,
        y: i32,
        scale: u32,
        playlist_scroll: usize,
        surface_w: u32,
        surface_h: u32,
        settings_tab: usize,
    ) -> SkinButton {
        self.settings_tab.set(settings_tab);
        self.hit_test(kind, x, y, scale, playlist_scroll, surface_w, surface_h)
    }

    fn hit_test(
        &self,
        kind: WindowKind,
        x: i32,
        y: i32,
        scale: u32,
        _playlist_scroll: usize,
        surface_w: u32,
        surface_h: u32,
    ) -> SkinButton {
        let regions = match kind {
            WindowKind::Main => Self::main_hits(scale),
            WindowKind::Playlist => Self::playlist_hits(scale, surface_w, surface_h),
            WindowKind::Eq => Self::eq_hits(scale),
            WindowKind::Settings => Self::settings_hits(self.settings_tab.get(), scale),
            WindowKind::Tools => Self::tools_window_hits(scale),
            WindowKind::Speed | WindowKind::Analysis | WindowKind::Reverse | WindowKind::Lyrics | WindowKind::Dj => {
                Self::tool_hits(kind, scale)
            }
        };
        for region in regions {
            if region.contains(x, y) {
                return region.button;
            }
        }
        SkinButton::None
    }
    fn volume_from_x(&self, x: i32, scale: u32) -> u8 {
        (Self::ratio_x(x, layout::VOL_X, layout::VOL_W, scale) * 255.0).round() as u8
    }
    fn balance_from_x(&self, x: i32, scale: u32) -> u8 {
        (Self::ratio_x(x, layout::BAL_X, layout::BAL_W, scale) * 255.0).round() as u8
    }
    fn seek_ratio_from_x(&self, x: i32, scale: u32) -> f64 {
        Self::ratio_x(x, layout::PAD, MAIN_W as i32 - 2 * layout::PAD, scale)
    }
    fn eq_db_from_y(&self, y: i32, scale: u32) -> f32 {
        let s = scale.max(1);
        let top = sx(layout::EQ_GRAPH_TOP, s);
        let bottom = sx(layout::EQ_GRAPH_BOTTOM, s);
        let h = (bottom - top).max(1) as f64;
        let ratio = 1.0 - ((y - top) as f64 / h);
        ((ratio * 24.0 - 12.0) as f32).clamp(-12.0, 12.0)
    }
    fn playlist_scroll_from_y(
        &self,
        y: i32,
        scale: u32,
        max_scroll: usize,
        surface_h: u32,
    ) -> usize {
        let s = scale.max(1);
        let (_, _, rows, _, list_h) = Self::pl_metrics(su(PL_W, s), surface_h, s);
        let bar_y = su(layout::LIST_Y as u32, s);
        let ratio = ((y as i32 - bar_y as i32) as f64 / list_h.max(1) as f64).clamp(0.0, 1.0);
        let _ = rows;
        (ratio * max_scroll as f64).round() as usize
    }
    fn crossfade_ms_from_x(&self, x: i32, scale: u32) -> u32 {
        crate::theme::crossfade_ms_from_ratio(self.settings_slider_ratio(x, scale))
    }
    fn settings_slider_ratio(&self, x: i32, scale: u32) -> f64 {
        Self::ratio_x(x, layout::PAD, SETTINGS_W as i32 - 2 * layout::PAD, scale)
    }
    fn ui_scale_from_x(&self, x: i32, scale: u32) -> u32 {
        let ratio = Self::ratio_x(
            x,
            layout::PAD,
            SETTINGS_W as i32 - 2 * layout::PAD,
            scale,
        );
        // Map 0..1 → 50..=300 in 10% steps.
        let raw = 50.0 + ratio * 250.0;
        let stepped = ((raw / 10.0).round() as u32) * 10;
        stepped.clamp(50, 300)
    }
}

impl Default for DarkStudioTheme {
    fn default() -> Self {
        Self::new()
    }
}

/// Icono de ordenar: tres barras horizontales de largo creciente.
pub(crate) fn sort_glyph(img: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, s: u32, color: [u8; 4]) {
    let bar_h = su(2, s).max(1);
    let gap = su(2, s).max(1);
    let total = bar_h * 3 + gap * 2;
    let top = y + h.saturating_sub(total) / 2;
    let full = w.saturating_sub(su(8, s)).max(3);
    let left = x + (w - full) / 2;
    for i in 0..3u32 {
        let len = full * (i + 2) / 4;
        let by = top + i * (bar_h + gap);
        for yy in by..(by + bar_h).min(img.height()) {
            for xx in left..(left + len).min(img.width()) {
                img.put_pixel(xx, yy, image::Rgba(color));
            }
        }
    }
}
