//! RUSTAMP Classic — dark classic-player chrome inspired by 90s desktop players.
//!
//! Layout follows classic 275×116 main / 275×116 EQ / resizable playlist
//! proportions. Painted procedurally so it stays sharp at UI scale and keeps
//! RustAMP features (library toolbar, settings, URL add).

use image::imageops::{self, FilterType};
use image::RgbaImage;
use rustamp_core::events::PlaybackState;

use crate::app_icon;
use crate::hit_test::{HitRegion, SkinButton, WindowKind};
use crate::icons::IconId;
use crate::modal::ModalStyle;
use crate::theme::{Theme, ThemeContext, ThemeId, ThemeResources};
use crate::ui_font::{self, UiTypeface};

/// Slightly smaller type than layout scale (pixel face reads large on classic chrome).
#[inline]
fn ts(scale_x100: u32) -> u32 {
    (u64::from(scale_x100.max(1)) * 78 / 100).max(80) as u32
}

/// Light ink for icons on dark chrome.
const INK: [u8; 3] = [220, 226, 234];
const INK_ON: [u8; 3] = [40, 220, 120];

pub const MAIN_W: u32 = 275;
pub const MAIN_H: u32 = 118;
pub const PL_W: u32 = MAIN_W;
pub const PL_H: u32 = 268;
pub const EQ_W: u32 = 275;
pub const EQ_H: u32 = 102;
pub const SETTINGS_W: u32 = 440;
pub const SETTINGS_H: u32 = 252;
/// Settings → Lyrics: filas de interruptores extra.
const CLASSIC_EXTRA_Y: i32 = 124;
/// Settings → Mix: y de la barra de crossfade.
const CLASSIC_MIX_SLIDER_Y: i32 = 126;
/// Fila del control segmentado de Settings.
const CLASSIC_SEGMENT_Y: i32 = 198;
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
    pub const PAD: u32 = 8;
    pub const ROW_Y: u32 = 26;
    pub const BTN_W: u32 = 106;
    pub const BTN_H: u32 = 16;
    pub const GAP: u32 = 6;
    pub const ROOT_Y: u32 = 64;
    pub const OUTPUT_Y: u32 = 86;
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

/// Layout común de las ventanas de herramientas (tema clásico).
pub mod tool {
    pub const PAD: u32 = 8;
    pub const ROW_Y: u32 = 26;
    pub const ROW_H: u32 = 18;
    pub const BTN_W: u32 = 56;
    pub const BTN_H: u32 = 16;
    pub const VALUE_X: u32 = 96;
}
pub const VISIBLE_ROWS: usize = 12;
pub const MIN_PL_W: u32 = 240;
pub const MIN_PL_H: u32 = 200;

// Dark classic palette (charcoal chrome + green LCD).
const FACE: [u8; 4] = [46, 50, 58, 255];
const FACE_DK: [u8; 4] = [22, 24, 28, 255];
const FACE_LT: [u8; 4] = [92, 98, 110, 255];
const FACE_MID: [u8; 4] = [62, 68, 78, 255];
const LCD_BG: [u8; 4] = [0, 0, 0, 255];
const LCD_FG: [u8; 4] = [0, 220, 80, 255];
const LCD_DIM: [u8; 4] = [0, 100, 40, 255];
const TITLE_ACT: [u8; 4] = [230, 234, 240, 255];
const TITLE_DIM: [u8; 4] = [150, 156, 168, 255];
const PL_BG: [u8; 4] = [0, 0, 0, 255];
const PL_FG: [u8; 4] = [0, 230, 90, 255];
const PL_SEL_BG: [u8; 4] = [20, 70, 55, 255];
const PL_SEL_FG: [u8; 4] = [220, 255, 230, 255];
const BTN_ON: [u8; 4] = [40, 200, 100, 255];
const PRE_ORG: [u8; 4] = [255, 150, 60, 255];
const SETTINGS_BG: [u8; 4] = [28, 32, 38, 255];
const CLOSE_X: [u8; 4] = [220, 80, 80, 255];

#[inline]
fn sx(v: i32, scale_x100: u32) -> i32 {
    (i64::from(v) * i64::from(scale_x100.max(1)) / 100) as i32
}

#[inline]
fn su(v: u32, scale_x100: u32) -> u32 {
    (u64::from(v) * u64::from(scale_x100.max(1)) / 100) as u32
}

mod layout {
    pub const TITLE_H: i32 = 14;
    pub const SPEC_X: i32 = 8;
    pub const SPEC_Y: i32 = 38;
    pub const SPEC_W: i32 = 70;
    pub const SPEC_H: i32 = 16;
    pub const TITLE_X: i32 = 84;
    pub const TITLE_Y: i32 = 20;
    pub const TITLE_W: i32 = 183;
    pub const TIME_X: i32 = 8;
    pub const TIME_Y: i32 = 20;
    pub const VOL_X: i32 = 84;
    pub const VOL_Y: i32 = 40;
    pub const VOL_W: i32 = 80;
    pub const VOL_H: i32 = 13;
    pub const BAL_X: i32 = 170;
    pub const BAL_Y: i32 = 40;
    pub const BAL_W: i32 = 40;
    pub const BAL_H: i32 = 13;
    pub const SEEK_X: i32 = 8;
    pub const SEEK_Y: i32 = 58;
    pub const SEEK_W: i32 = 259;
    pub const SEEK_H: i32 = 10;
    pub const TRANSPORT_Y: i32 = 72;
    pub const TRANSPORT_H: i32 = 18;
    pub const TRANSPORT_W: i32 = 23;
    pub const TRANSPORT_X: [i32; 5] = [8, 31, 54, 77, 100];
    /// Fila de herramientas clásicas: Analysis / Normalize.
    pub const TOOL_ROW_Y: i32 = 96;
    pub const TOOL_ROW_H: u32 = 16;
    pub const TOOL_BTN_W: u32 = 60;
    pub const TOOL_GAP: u32 = 6;
    /// Botón BPM Sync (metrónomo) tras Normalize.
    pub const BPM_BTN_X: i32 = 140;
    /// Info (ⓘ) y Letras comparten el hueco del primer botón de la fila.
    pub const INFO_BTN_W: i32 = 28;
    pub const BPM_BTN_W: i32 = 22;
    pub const TOOL_X0: u32 = 8;
    /// Velocidad en la fila de herramientas: [-] 1.00x [+] PITCH.
    pub const SPEED_DOWN_X: i32 = 168;
    pub const SPEED_LCD_X: i32 = 183;
    pub const SPEED_LCD_W: i32 = 38;
    pub const SPEED_UP_X: i32 = 223;
    pub const SPEED_BTN_W: i32 = 13;
    pub const PITCH_X: i32 = 240;
    pub const PITCH_W: i32 = 27;
    /// Botón de reversa junto al transporte.
    pub const REVERSE_X: i32 = 125;
    pub const REVERSE_W: i32 = 20;
    pub const SHUF_X: i32 = 168;
    pub const REP_X: i32 = 193;
    pub const TOGGLE_Y: i32 = 72;
    pub const TOGGLE_W: i32 = 22;
    pub const DJ_BTN_X: i32 = 243;
    pub const TOGGLE_H: i32 = 18;
    pub const MIX_BTN_X: i32 = 218;
    pub const TOOLS_BTN_X: i32 = 214;
    pub const EQ_BTN_X: i32 = 232;
    pub const PL_BTN_X: i32 = 250;
    pub const SIDE_BTN_Y: i32 = 40;
    pub const SIDE_BTN_W: i32 = 17;
    pub const SIDE_BTN_H: i32 = 13;
    /// Left of close box — must not overlap the red X.
    pub const GEAR_X: i32 = 236;
    pub const GEAR_Y: i32 = 2;
    pub const GEAR_W: i32 = 12;
    pub const GEAR_H: i32 = 11;

    pub const PL_TOOL_Y: i32 = 16;
    pub const PL_TOOL_H: i32 = 16;
    pub const PL_LIST_X: i32 = 8;
    pub const PL_LIST_Y: i32 = 36;
    pub const PL_ROW_H: i32 = 14;
    pub const PL_SCROLL_W: i32 = 8;
    pub const PL_FOOTER_H: i32 = 18;
    pub const PL_PAD: i32 = 6;
    pub const PL_RESIZE: i32 = 14;

    pub const EQ_GRAPH_TOP: i32 = 36;
    pub const EQ_GRAPH_BOTTOM: i32 = 84;
    pub const EQ_BAND0_X: i32 = 62;
    pub const EQ_BAND_SPACING: i32 = 20;
    pub const EQ_BAND_W: i32 = 10;
    pub const PREAMP_X: i32 = 34;
    /// Botón PRESETS arriba a la derecha del EQ (misma fila que ON).
    pub const EQ_PRESETS_X: i32 = 213;
    pub const EQ_PRESETS_W: i32 = 54;
    pub const PREAMP_W: i32 = 12;

    pub const SET_TAB_Y: i32 = 30;
    pub const SET_SCALE_Y: i32 = 168;
}

pub struct RustampClassicTheme {
    resources: ThemeResources,
    app_icon: Option<RgbaImage>,
    /// Pestaña activa de Settings (para el hit-test).
    settings_tab: std::cell::Cell<usize>,
}

impl RustampClassicTheme {
    pub fn new() -> Self {
        let app_icon = app_icon::app_icon_rgba()
            .ok()
            .and_then(|(raw, w, h)| RgbaImage::from_raw(w, h, raw));
        Self {
            resources: ThemeResources::new(),
            app_icon,
            settings_tab: std::cell::Cell::new(0),
        }
    }

    fn typeface(&self) -> UiTypeface {
        UiTypeface::Pixel
    }

    fn caption_width(&self, label: &str, s: u32) -> u32 {
        let px = ui_font::ui_px_sized(self.typeface(), ts(s), ui_font::TextSize::Caption);
        ui_font::measure_text(self.typeface(), label, px).ceil() as u32
    }

    /// X para centrar `label` (tamaño caption) en el tramo `x .. x + w`.
    /// Puede sobresalir por los lados si la etiqueta es más ancha que el tramo.
    fn centered_caption_x(&self, x: u32, w: u32, label: &str, s: u32) -> u32 {
        let tw = self.caption_width(label, s);
        (x + w / 2).saturating_sub(tw / 2)
    }

    /// X para centrar una etiqueta corta (EQ / PL / TL) en su botón lateral.
    fn side_caption_x(&self, btn_x: i32, label: &str, s: u32) -> u32 {
        let px = ui_font::ui_px_sized(self.typeface(), ts(s), ui_font::TextSize::Caption);
        let tw = ui_font::measure_text(self.typeface(), label, px).ceil() as u32;
        su(btn_x as u32, s) + su(layout::SIDE_BTN_W as u32, s).saturating_sub(tw) / 2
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
        ui_font::draw_text(self.typeface(), img, x, y, text, color, ts(scale));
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
        ui_font::draw_text_caption(self.typeface(), img, x, y, text, color, ts(scale));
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
        // Truncation width uses layout scale; glyphs use the smaller text scale.
        let truncated = ui_font::truncate_text(self.typeface(), text, w, ts(scale));
        ui_font::draw_text(self.typeface(), img, x, y, &truncated, color, ts(scale));
    }

    fn icon_btn(
        icons: &mut crate::icons::IconAtlas,
        img: &mut RgbaImage,
        x: u32,
        y: u32,
        w: u32,
        h: u32,
        icon: IconId,
        pressed: bool,
        on: bool,
    ) {
        Self::button(img, x, y, w, h, pressed || on);
        let sz = h.saturating_sub(4).min(w.saturating_sub(4)).max(8);
        let ix = x + w.saturating_sub(sz) / 2;
        let iy = y + h.saturating_sub(sz) / 2;
        let rgb = if on { INK_ON } else { INK };
        icons.blit_tinted(img, icon, ix, iy, sz, rgb);
    }

    fn fill(img: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, c: [u8; 4]) {
        let color = image::Rgba(c);
        for py in y..y.saturating_add(h).min(img.height()) {
            for px in x..x.saturating_add(w).min(img.width()) {
                img.put_pixel(px, py, color);
            }
        }
    }

    /// Classic 3D raised panel.
    fn bevel_up(img: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32) {
        Self::fill(img, x, y, w, h, FACE);
        if w < 2 || h < 2 {
            return;
        }
        Self::fill(img, x, y, w, 1, FACE_LT);
        Self::fill(img, x, y, 1, h, FACE_LT);
        Self::fill(img, x, y + h - 1, w, 1, FACE_DK);
        Self::fill(img, x + w - 1, y, 1, h, FACE_DK);
        if w > 3 && h > 3 {
            Self::fill(img, x + 1, y + h - 2, w - 2, 1, FACE_MID);
            Self::fill(img, x + w - 2, y + 1, 1, h - 2, FACE_MID);
        }
    }

    /// Classic 3D sunken (LCD / pressed) well.
    fn bevel_down(img: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, fill: [u8; 4]) {
        Self::fill(img, x, y, w, h, fill);
        if w < 2 || h < 2 {
            return;
        }
        Self::fill(img, x, y, w, 1, FACE_DK);
        Self::fill(img, x, y, 1, h, FACE_DK);
        Self::fill(img, x, y + h - 1, w, 1, FACE_LT);
        Self::fill(img, x + w - 1, y, 1, h, FACE_LT);
    }

    fn button(
        img: &mut RgbaImage,
        x: u32,
        y: u32,
        w: u32,
        h: u32,
        pressed: bool,
    ) {
        if pressed {
            Self::bevel_down(img, x, y, w, h, FACE_MID);
        } else {
            Self::bevel_up(img, x, y, w, h);
        }
    }

    fn blit_app_icon(&self, img: &mut RgbaImage, x: u32, y: u32, size: u32) {
        let Some(src) = &self.app_icon else {
            return;
        };
        let size = size.max(8);
        let scaled = imageops::resize(src, size, size, FilterType::Triangle);
        for (sy, row) in scaled.rows().enumerate() {
            for (sx, p) in row.enumerate() {
                let a = p[3] as f32 / 255.0;
                if a <= 0.0 {
                    continue;
                }
                let dx = x + sx as u32;
                let dy = y + sy as u32;
                if dx >= img.width() || dy >= img.height() {
                    continue;
                }
                let bg = img.get_pixel(dx, dy).0;
                let out = [
                    ((p[0] as f32 * a) + bg[0] as f32 * (1.0 - a)) as u8,
                    ((p[1] as f32 * a) + bg[1] as f32 * (1.0 - a)) as u8,
                    ((p[2] as f32 * a) + bg[2] as f32 * (1.0 - a)) as u8,
                    255,
                ];
                img.put_pixel(dx, dy, image::Rgba(out));
            }
        }
    }

    fn title_bar(
        &self,
        img: &mut RgbaImage,
        title: &str,
        scale: u32,
        width: u32,
        active: bool,
        with_logo: bool,
    ) {
        let s = scale.max(1);
        let h = su(layout::TITLE_H as u32, s);
        // Active titlebar: dark striped chrome.
        for i in 0..h {
            let c = if active {
                if i % 2 == 0 {
                    FACE_MID
                } else {
                    FACE
                }
            } else {
                FACE_DK
            };
            Self::fill(img, 0, i, width, 1, c);
        }
        Self::fill(img, 0, 0, width, 1, FACE_LT);
        Self::fill(img, 0, h.saturating_sub(1), width, 1, FACE_DK);

        let mut text_x = su(6, s);
        if with_logo {
            let icon_sz = h.saturating_sub(su(2, s)).max(su(10, s));
            let ix = su(2, s);
            let iy = h.saturating_sub(icon_sz) / 2;
            self.blit_app_icon(img, ix, iy, icon_sz);
            text_x = ix + icon_sz + su(3, s);
        }
        self.draw(
            img,
            text_x,
            su(3, s),
            title,
            image::Rgba(if active { TITLE_ACT } else { TITLE_DIM }),
            s,
        );
        // Close box
        let cx = width.saturating_sub(su(12, s));
        Self::button(img, cx, su(2, s), su(9, s), su(9, s), false);
        Self::fill(img, cx + su(2, s), su(4, s), su(5, s), su(1, s), CLOSE_X);
        Self::fill(img, cx + su(2, s), su(6, s), su(5, s), su(1, s), CLOSE_X);
    }

    fn classic_slider(
        img: &mut RgbaImage,
        x: u32,
        y: u32,
        w: u32,
        h: u32,
        ratio: f64,
        green_to_red: bool,
    ) {
        Self::bevel_down(img, x, y, w, h, LCD_BG);
        let inner_w = w.saturating_sub(2).max(1);
        let fill_w = ((inner_w as f64 * ratio).round() as u32).min(inner_w);
        for i in 0..fill_w {
            let t = i as f32 / inner_w as f32;
            let c = if green_to_red {
                let r = (t * 255.0) as u8;
                let g = ((1.0 - t * 0.55) * 220.0) as u8;
                [r, g, 0, 255]
            } else {
                LCD_FG
            };
            Self::fill(img, x + 1 + i, y + 2, 1, h.saturating_sub(4), c);
        }
        let tw = (h + 2).min(w);
        let travel = w.saturating_sub(tw);
        let thumb_x = x + ((travel as f64 * ratio).round() as u32).min(travel);
        Self::button(img, thumb_x, y.saturating_sub(1), tw, h + 2, false);
    }

    fn pl_metrics(surface_w: u32, surface_h: u32, s: u32) -> (u32, u32, usize, u32, u32) {
        let w = surface_w.max(su(MIN_PL_W, s));
        let h = surface_h.max(su(MIN_PL_H, s));
        let list_x = su(layout::PL_LIST_X as u32, s);
        let list_y = su(layout::PL_LIST_Y as u32, s);
        let footer = su(layout::PL_FOOTER_H as u32 + layout::PL_PAD as u32 * 2, s);
        let list_h = h.saturating_sub(list_y + footer).max(su(40, s));
        let list_w = w
            .saturating_sub(list_x + su(layout::PL_PAD as u32 + layout::PL_SCROLL_W as u32, s))
            .max(su(80, s));
        let row_h = su(layout::PL_ROW_H as u32, s).max(1);
        let rows = (list_h / row_h).max(1) as usize;
        (w, h, rows, list_w, list_h)
    }

    fn main_hits(scale: u32) -> Vec<HitRegion> {
        let s = scale.max(1);
        let mut r = vec![
            // Gear + close sit on the right; keep drag clear of both.
            HitRegion {
                x: 0,
                y: 0,
                w: sx(layout::GEAR_X - 2, s),
                h: sx(layout::TITLE_H, s),
                button: SkinButton::TitleDrag,
            },
            HitRegion {
                x: sx(layout::GEAR_X, s),
                y: sx(layout::GEAR_Y, s),
                w: sx(layout::GEAR_W, s),
                h: sx(layout::GEAR_H, s),
                button: SkinButton::Settings,
            },
            HitRegion {
                x: sx(MAIN_W as i32 - 12, s),
                y: sx(2, s),
                w: sx(9, s),
                h: sx(9, s),
                button: SkinButton::Close,
            },
            HitRegion {
                x: sx(layout::VOL_X, s),
                y: sx(layout::VOL_Y, s),
                w: sx(layout::VOL_W, s),
                h: sx(layout::VOL_H, s),
                button: SkinButton::Volume,
            },
            HitRegion {
                x: sx(layout::BAL_X, s),
                y: sx(layout::BAL_Y, s),
                w: sx(layout::BAL_W, s),
                h: sx(layout::BAL_H, s),
                button: SkinButton::Balance,
            },
            HitRegion {
                x: sx(layout::SEEK_X, s),
                y: sx(layout::SEEK_Y, s),
                w: sx(layout::SEEK_W, s),
                h: sx(layout::SEEK_H, s),
                button: SkinButton::Seek,
            },
            HitRegion {
                x: sx(layout::SHUF_X, s),
                y: sx(layout::TOGGLE_Y, s),
                w: sx(layout::TOGGLE_W, s),
                h: sx(layout::TOGGLE_H, s),
                button: SkinButton::Shuffle,
            },
            HitRegion {
                x: sx(layout::REP_X, s),
                y: sx(layout::TOGGLE_Y, s),
                w: sx(layout::TOGGLE_W, s),
                h: sx(layout::TOGGLE_H, s),
                button: SkinButton::Repeat,
            },
            HitRegion {
                x: sx(layout::EQ_BTN_X, s),
                y: sx(layout::SIDE_BTN_Y, s),
                w: sx(layout::SIDE_BTN_W, s),
                h: sx(layout::SIDE_BTN_H, s),
                button: SkinButton::ToggleEq,
            },
            HitRegion {
                x: sx(layout::PL_BTN_X, s),
                y: sx(layout::SIDE_BTN_Y, s),
                w: sx(layout::SIDE_BTN_W, s),
                h: sx(layout::SIDE_BTN_H, s),
                button: SkinButton::TogglePlaylist,
            },
            HitRegion {
                x: sx(layout::TOOLS_BTN_X, s),
                y: sx(layout::SIDE_BTN_Y, s),
                w: sx(layout::SIDE_BTN_W, s),
                h: sx(layout::SIDE_BTN_H, s),
                button: SkinButton::ToggleTools,
            },
            HitRegion {
                x: sx(layout::MIX_BTN_X, s),
                y: sx(layout::TOGGLE_Y, s),
                w: sx(layout::TOGGLE_W, s),
                h: sx(layout::TOGGLE_H, s),
                button: SkinButton::ToggleMixButton,
            },
            HitRegion {
                x: sx(layout::DJ_BTN_X, s),
                y: sx(layout::TOGGLE_Y, s),
                w: sx(layout::TOGGLE_W, s),
                h: sx(layout::TOGGLE_H, s),
                button: SkinButton::DjToggle,
            },
        ];
        let transport = [
            SkinButton::Previous,
            SkinButton::Play,
            SkinButton::Pause,
            SkinButton::Stop,
            SkinButton::Next,
        ];
        for (i, button) in transport.iter().enumerate() {
            r.push(HitRegion {
                x: sx(layout::TRANSPORT_X[i], s),
                y: sx(layout::TRANSPORT_Y, s),
                w: sx(layout::TRANSPORT_W, s),
                h: sx(layout::TRANSPORT_H, s),
                button: *button,
            });
        }
        // Botón de reversa junto al transporte.
        r.push(HitRegion {
            x: sx(layout::REVERSE_X, s),
            y: sx(layout::TRANSPORT_Y, s),
            w: sx(layout::REVERSE_W, s),
            h: sx(layout::TRANSPORT_H, s),
            button: SkinButton::ToggleReversePlayback,
        });
        // Fila de herramientas clásicas: Analysis / Normalize.
        let tool_y = sx(layout::TOOL_ROW_Y, s);
        let tool_h = sx(layout::TOOL_ROW_H as i32, s);
        let tool_w = sx(layout::TOOL_BTN_W as i32, s);
        let gap = sx(layout::TOOL_GAP as i32, s);
        let analysis_x = sx(layout::TOOL_X0 as i32, s);
        r.push(HitRegion {
            x: analysis_x,
            y: tool_y,
            w: sx(layout::INFO_BTN_W, s),
            h: tool_h,
            button: SkinButton::ToggleAnalysis,
        });
        r.push(HitRegion {
            x: analysis_x + sx(layout::INFO_BTN_W + 4, s),
            y: tool_y,
            w: sx(layout::INFO_BTN_W, s),
            h: tool_h,
            button: SkinButton::ToggleLyrics,
        });
        r.push(HitRegion {
            x: analysis_x + tool_w + gap,
            y: tool_y,
            w: tool_w,
            h: tool_h,
            button: SkinButton::NormalizeToggle,
        });
        r.push(HitRegion {
            x: sx(layout::BPM_BTN_X, s),
            y: tool_y,
            w: sx(layout::BPM_BTN_W, s),
            h: tool_h,
            button: SkinButton::BpmSyncButton,
        });
        for (x, w, button) in [
            (layout::SPEED_DOWN_X, layout::SPEED_BTN_W, SkinButton::SpeedDown),
            (layout::SPEED_LCD_X, layout::SPEED_LCD_W, SkinButton::SpeedReset),
            (layout::SPEED_UP_X, layout::SPEED_BTN_W, SkinButton::SpeedUp),
            (layout::PITCH_X, layout::PITCH_W, SkinButton::TogglePitchLock),
        ] {
            r.push(HitRegion { x: sx(x, s), y: tool_y, w: sx(w, s), h: tool_h, button });
        }
        r
    }

    fn playlist_hits(scale: u32, surface_w: u32, surface_h: u32) -> Vec<HitRegion> {
        let s = scale.max(1);
        let (w, h, rows, list_w, list_h) = Self::pl_metrics(surface_w, surface_h, s);
        let mut r = Vec::new();
        r.push(HitRegion {
            x: 0,
            y: 0,
            w: w as i32 - sx(16, s),
            h: sx(layout::TITLE_H, s),
            button: SkinButton::TitleDrag,
        });
        r.push(HitRegion {
            x: w as i32 - sx(12, s),
            y: sx(2, s),
            w: sx(9, s),
            h: sx(9, s),
            button: SkinButton::Close,
        });
        let pad = sx(layout::PL_PAD, s);
        let tb_y = sx(layout::PL_TOOL_Y, s);
        let tb_h = sx(layout::PL_TOOL_H, s);
        let chip_w = sx(54, s);
        let plus_w = sx(16, s);
        let minus_w = sx(16, s);
        let rescan_w = sx(18, s);
        let sort_w = sx(18, s);
        let name_w = ((w as i32)
            - pad * 2
            - plus_w
            - minus_w
            - rescan_w
            - sort_w
            - chip_w
            - sx(15, s))
            .max(sx(70, s));
        r.push(HitRegion {
            x: pad,
            y: tb_y,
            w: name_w,
            h: tb_h,
            button: SkinButton::PlaylistPicker,
        });
        r.push(HitRegion {
            x: pad + name_w + sx(3, s),
            y: tb_y,
            w: plus_w,
            h: tb_h,
            button: SkinButton::PlaylistNew,
        });
        r.push(HitRegion {
            x: pad + name_w + sx(3, s) + plus_w + sx(3, s),
            y: tb_y,
            w: minus_w,
            h: tb_h,
            button: SkinButton::PlaylistDelete,
        });
        // Botón circular de rescan: sincroniza la biblioteca con el disco.
        r.push(HitRegion {
            x: pad + name_w + sx(3, s) + plus_w + sx(3, s) + minus_w + sx(3, s),
            y: tb_y,
            w: rescan_w,
            h: tb_h,
            button: SkinButton::LibraryRescan,
        });
        r.push(HitRegion {
            x: pad + name_w + sx(3, s) + plus_w + sx(3, s) + minus_w + sx(3, s) + rescan_w + sx(3, s),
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
                x: sx(layout::PL_LIST_X, s),
                y: sx(layout::PL_LIST_Y + i as i32 * layout::PL_ROW_H, s),
                w: list_w as i32,
                h: sx(layout::PL_ROW_H, s),
                button: SkinButton::PlaylistRow(i),
            });
        }
        r.push(HitRegion {
            x: w as i32 - sx(layout::PL_PAD + layout::PL_SCROLL_W, s),
            y: sx(layout::PL_LIST_Y, s),
            w: sx(layout::PL_SCROLL_W, s),
            h: list_h as i32,
            button: SkinButton::PlaylistScrollBar,
        });
        let footer_y = h as i32 - sx(layout::PL_FOOTER_H + layout::PL_PAD, s);
        let fw = (w as i32 - 5 * pad) / 4;
        r.push(HitRegion {
            x: pad,
            y: footer_y,
            w: fw,
            h: sx(layout::PL_FOOTER_H, s),
            button: SkinButton::OpenFiles,
        });
        r.push(HitRegion {
            x: pad + fw + pad,
            y: footer_y,
            w: fw,
            h: sx(layout::PL_FOOTER_H, s),
            button: SkinButton::OpenFolder,
        });
        r.push(HitRegion {
            x: pad + 2 * (fw + pad),
            y: footer_y,
            w: fw,
            h: sx(layout::PL_FOOTER_H, s),
            button: SkinButton::OpenUrl,
        });
        r.push(HitRegion {
            x: pad + 3 * (fw + pad),
            y: footer_y,
            w: fw,
            h: sx(layout::PL_FOOTER_H, s),
            button: SkinButton::AnalyzeAllPlaylist,
        });
        r.push(HitRegion {
            x: w as i32 - sx(layout::PL_RESIZE, s),
            y: h as i32 - sx(layout::PL_RESIZE, s),
            w: sx(layout::PL_RESIZE, s),
            h: sx(layout::PL_RESIZE, s),
            button: SkinButton::ResizeSe,
        });
        r
    }

    fn eq_hits(scale: u32) -> Vec<HitRegion> {
        let s = scale.max(1);
        let mut r = vec![
            HitRegion {
                x: 0,
                y: 0,
                w: sx(EQ_W as i32 - 28, s),
                h: sx(layout::TITLE_H, s),
                button: SkinButton::TitleDrag,
            },
            HitRegion {
                x: sx(EQ_W as i32 - 12, s),
                y: sx(2, s),
                w: sx(9, s),
                h: sx(9, s),
                button: SkinButton::Close,
            },
            HitRegion {
                x: sx(layout::PREAMP_X, s),
                y: sx(18, s),
                w: sx(26, s),
                h: sx(12, s),
                button: SkinButton::EqOn,
            },
            HitRegion {
                x: sx(layout::EQ_PRESETS_X, s),
                y: sx(18, s),
                w: sx(layout::EQ_PRESETS_W, s),
                h: sx(12, s),
                button: SkinButton::EqPresets,
            },
            HitRegion {
                x: sx(layout::PREAMP_X, s),
                y: sx(layout::EQ_GRAPH_TOP, s),
                w: sx(layout::PREAMP_W, s),
                h: sx(layout::EQ_GRAPH_BOTTOM - layout::EQ_GRAPH_TOP, s),
                button: SkinButton::EqPreamp,
            },
        ];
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


    /// Hit regions for the tool windows (classic skin).
    fn tool_hits(kind: WindowKind, scale: u32) -> Vec<HitRegion> {
        let s = scale.max(1);
        let mut r = Vec::new();
        r.push(HitRegion {
            x: 0,
            y: 0,
            w: sx(TOOLS_W as i32 - 28, s),
            h: sx(layout::TITLE_H, s),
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
            WindowKind::Analysis | WindowKind::Lyrics | WindowKind::Dj => {}
            WindowKind::Reverse => {
                r.push(HitRegion {
                    x: pad,
                    y: row_y,
                    w: btn_w * 2,
                    h: btn_h,
                    button: SkinButton::ReverseToggle,
                });
            }
            _ => {}
        }
        r
    }


    /// Hit regions for the Tools window (classic skin).
    fn tools_window_hits(scale: u32) -> Vec<HitRegion> {
        let s = scale.max(1);
        vec![
            HitRegion {
                x: 0,
                y: 0,
                w: sx(TOOLS_PANEL_W as i32 - 28, s),
                h: sx(layout::TITLE_H, s),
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
        let mut r = vec![
            HitRegion {
                x: 0,
                y: 0,
                w: sx(SETTINGS_W as i32 - 28, s),
                h: sx(layout::TITLE_H, s),
                button: SkinButton::TitleDrag,
            },
            HitRegion {
                x: sx(SETTINGS_W as i32 - 12, s),
                y: sx(2, s),
                w: sx(9, s),
                h: sx(9, s),
                button: SkinButton::Close,
            },
        ];
        // Pestañas Appearance | Mix | Normalize | BPM Sync | Pitch
        for index in 0..crate::theme::SETTINGS_TABS.len() {
            r.push(HitRegion {
                x: sx(8 + index as i32 * crate::theme::SETTINGS_TAB_STEP, s),
                y: sx(layout::SET_TAB_Y, s),
                w: sx(crate::theme::SETTINGS_TAB_W, s),
                h: sx(20, s),
                button: SkinButton::SettingsTab(index),
            });
        }
        if tab == 0 {
            for (i, _) in ThemeId::all().iter().enumerate() {
                r.push(HitRegion {
                    x: sx(8, s),
                    y: sx(62 + i as i32 * 28, s),
                    w: sx(SETTINGS_W as i32 - 16, s),
                    h: sx(24, s),
                    button: SkinButton::SelectTheme(i),
                });
            }
            r.push(HitRegion {
                x: sx(8, s),
                y: sx(layout::SET_SCALE_Y, s),
                w: sx(SETTINGS_W as i32 - 16, s),
                h: sx(10, s),
                button: SkinButton::UiScale,
            });
            let (x, y, w, h) = crate::theme::about_hit(8);
            r.push(HitRegion { x: sx(x, s), y: sx(y, s), w: sx(w, s), h: sx(h, s), button: SkinButton::AboutLicenses });
        } else if tab == 1 {
            // Mix: on/off + duración en segundos.
            r.push(HitRegion {
                x: sx(8, s),
                y: sx(74, s),
                w: sx(SETTINGS_W as i32 - 16, s),
                h: sx(22, s),
                button: SkinButton::ToggleMixButton,
            });
            r.push(Self::settings_slider_hit(SkinButton::CrossfadeSlider, s));
        } else if tab == 2 {
            // Normalize: on/off + objetivos en LUFS.
            r.push(HitRegion {
                x: sx(8, s),
                y: sx(74, s),
                w: sx(SETTINGS_W as i32 - 16, s),
                h: sx(22, s),
                button: SkinButton::NormalizeToggle,
            });
            r.push(Self::settings_slider_hit(SkinButton::NormalizeSlider, s));
        } else if tab == 3 {
            // BPM Sync: on/off + tempo objetivo.
            r.push(HitRegion {
                x: sx(8, s),
                y: sx(74, s),
                w: sx(SETTINGS_W as i32 - 16, s),
                h: sx(22, s),
                button: SkinButton::BpmSyncToggle,
            });
            r.push(Self::settings_slider_hit(SkinButton::BpmSlider, s));
        } else if tab == 7 {
            // DJ: on/off + compases.
            r.push(HitRegion {
                x: sx(8, s),
                y: sx(74, s),
                w: sx(SETTINGS_W as i32 - 16, s),
                h: sx(22, s),
                button: SkinButton::DjToggle,
            });
            r.push(Self::settings_slider_hit(SkinButton::DjBarsSlider, s));
        } else if tab == 6 {
            for i in 0..4 {
                let (x, y, w, h) = crate::theme::settings_row_hit(i, i % 2 == 0, 8);
                r.push(HitRegion { x: sx(x, s), y: sx(y, s), w: sx(w, s), h: sx(h, s), button: SkinButton::ScrobbleRow(i) });
            }
        } else if tab == 5 {
            r.push(HitRegion {
                x: sx(8, s),
                y: sx(74, s),
                w: sx(SETTINGS_W as i32 - 16, s),
                h: sx(22, s),
                button: SkinButton::LyricsOnlineToggle,
            });
            for i in 0..2 {
                r.push(HitRegion {
                    x: sx(8, s),
                    y: sx(CLASSIC_EXTRA_Y + i * 28, s),
                    w: sx(SETTINGS_W as i32 - 16, s),
                    h: sx(22, s),
                    button: SkinButton::LyricsExtra(i as usize),
                });
            }
        } else {
            // Pitch: pitch fijo on/off + transponer + calidad.
            r.push(HitRegion {
                x: sx(8, s),
                y: sx(74, s),
                w: sx(SETTINGS_W as i32 - 16, s),
                h: sx(22, s),
                button: SkinButton::TogglePitchLock,
            });
            r.push(Self::settings_slider_hit(SkinButton::TransposeSlider, s));
        }
        let options = match tab {
            1 | 2 | 7 => 2,
            4 => 3,
            _ => 0,
        };
        for i in 0..options {
            let (x, w) = Self::segment_rect(i, options);
            r.push(HitRegion {
                x: sx(x, s),
                y: sx(CLASSIC_SEGMENT_Y, s),
                w: sx(w, s),
                h: sx(18, s),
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

    fn segment_rect(i: usize, n: usize) -> (i32, i32) {
        let total = 216;
        let gap = 3;
        let w = (total - gap * (n as i32 - 1)) / n as i32;
        let x0 = SETTINGS_W as i32 - 8 - total;
        (x0 + i as i32 * (w + gap), w)
    }

    fn settings_slider_hit(button: SkinButton, s: u32) -> HitRegion {
        HitRegion {
            x: sx(8, s),
            y: sx(CLASSIC_MIX_SLIDER_Y - 6, s),
            w: sx(SETTINGS_W as i32 - 16, s),
            h: sx(22, s),
            button,
        }
    }

    fn ratio_x(x: i32, bar_x: i32, bar_w: i32, scale: u32) -> f64 {
        let s = scale.max(1);
        ((x - sx(bar_x, s)) as f64 / sx(bar_w, s).max(1) as f64).clamp(0.0, 1.0)
    }
}

impl Default for RustampClassicTheme {
    fn default() -> Self {
        Self::new()
    }
}

impl Theme for RustampClassicTheme {
    fn id(&self) -> ThemeId {
        ThemeId::RustampClassic
    }

    fn typeface(&self) -> UiTypeface {
        UiTypeface::Pixel
    }

    fn modal_style(&self) -> ModalStyle {
        ModalStyle::rustamp_classic()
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
        let s = scale.max(1);
        let (_, _, rows, _, _) = Self::pl_metrics(su(PL_W, s), height_px, s);
        rows
    }

    fn paint_main(&mut self, ctx: &ThemeContext<'_>) -> RgbaImage {
        let s = ctx.scale.max(1);
        let (w, h) = self.window_size(WindowKind::Main, s);
        let mut img = RgbaImage::from_pixel(w, h, image::Rgba(FACE));
        Self::bevel_up(&mut img, 0, 0, w, h);
        self.title_bar(&mut img, "RUSTAMP", s, w, true, true);

        // Settings gear (left of close) — required to leave this skin.
        let gx = su(layout::GEAR_X as u32, s);
        let gy = su(layout::GEAR_Y as u32, s);
        let gw = su(layout::GEAR_W as u32, s);
        let gh = su(layout::GEAR_H as u32, s);
        Self::button(&mut img, gx, gy, gw, gh, ctx.settings_open);
        let icon_sz = gh.saturating_sub(2).max(8);
        self.resources.icons.blit_tinted(
            &mut img,
            IconId::Settings,
            gx + gw.saturating_sub(icon_sz) / 2,
            gy + gh.saturating_sub(icon_sz) / 2,
            icon_sz,
            if ctx.settings_open { [BTN_ON[0], BTN_ON[1], BTN_ON[2]] } else { INK },
        );


        // Spectrum LCD
        let sx0 = su(layout::SPEC_X as u32, s);
        let sy0 = su(layout::SPEC_Y as u32, s);
        let sw = su(layout::SPEC_W as u32, s);
        let sh = su(layout::SPEC_H as u32, s);
        Self::bevel_down(&mut img, sx0, sy0, sw, sh, LCD_BG);
        // Reposo: línea de barras apagadas (el recuadro no queda negro vacío).
        {
            let bars = 19u32;
            let bw = (sw.saturating_sub(2) / bars).max(1);
            for i in 0..bars {
                Self::fill(
                    &mut img,
                    sx0 + 1 + i * bw,
                    sy0 + sh.saturating_sub(2 + su(1, s)),
                    bw.saturating_sub(1).max(1),
                    su(1, s).max(1),
                    LCD_DIM,
                );
            }
        }
        if !ctx.spectrum.is_empty() {
            let bars = ctx.spectrum.len().min(19);
            let bw = (sw.saturating_sub(2) / bars as u32).max(1);
            for (i, &v) in ctx.spectrum.iter().take(bars).enumerate() {
                let bh = ((v.clamp(0.0, 1.0) as f32) * (sh.saturating_sub(2) as f32)) as u32;
                let t = i as f32 / bars.max(1) as f32;
                let c = if t < 0.45 {
                    [0, 220, 0, 255]
                } else if t < 0.75 {
                    [220, 220, 0, 255]
                } else {
                    [220, 40, 0, 255]
                };
                Self::fill(
                    &mut img,
                    sx0 + 1 + i as u32 * bw,
                    sy0 + sh.saturating_sub(1 + bh),
                    bw.saturating_sub(1).max(1),
                    bh.max(1),
                    c,
                );
            }
        }

        // Time LCD
        Self::bevel_down(
            &mut img,
            su(layout::TIME_X as u32, s),
            su(layout::TIME_Y as u32, s),
            su(70, s),
            su(14, s),
            LCD_BG,
        );
        self.draw(
            &mut img,
            su(layout::TIME_X as u32 + 4, s),
            su(layout::TIME_Y as u32 + 2, s),
            ctx.time_text,
            image::Rgba(LCD_FG),
            s,
        );

        // Song ticker
        Self::bevel_down(
            &mut img,
            su(layout::TITLE_X as u32, s),
            su(layout::TITLE_Y as u32, s),
            su(layout::TITLE_W as u32, s),
            su(13, s),
            LCD_BG,
        );
        let title = if ctx.status_message.is_empty() {
            ctx.track_title
        } else {
            ctx.status_message
        };
        let title = if title.is_empty() {
            "RUSTAMP - add files to start"
        } else {
            title
        };
        self.draw_clipped(
            &mut img,
            su(layout::TITLE_X as u32 + 3, s),
            su(layout::TITLE_Y as u32 + 2, s),
            su(layout::TITLE_W as u32 - 6, s),
            title,
            image::Rgba(LCD_FG),
            s,
        );

        // Volume / balance
        Self::classic_slider(
            &mut img,
            su(layout::VOL_X as u32, s),
            su(layout::VOL_Y as u32, s),
            su(layout::VOL_W as u32, s),
            su(layout::VOL_H as u32, s),
            ctx.volume as f64 / 255.0,
            true,
        );
        let bal_ratio = ctx.balance as f64 / 255.0;
        Self::classic_slider(
            &mut img,
            su(layout::BAL_X as u32, s),
            su(layout::BAL_Y as u32, s),
            su(layout::BAL_W as u32, s),
            su(layout::BAL_H as u32, s),
            bal_ratio,
            false,
        );

        // EQ / PL / Tools side buttons
        Self::button(
            &mut img,
            su(layout::EQ_BTN_X as u32, s),
            su(layout::SIDE_BTN_Y as u32, s),
            su(layout::SIDE_BTN_W as u32, s),
            su(layout::SIDE_BTN_H as u32, s),
            ctx.eq_open,
        );
        self.draw_caption(
            &mut img,
            self.side_caption_x(layout::EQ_BTN_X, "EQ", s),
            su(layout::SIDE_BTN_Y as u32 + 3, s),
            "EQ",
            image::Rgba(if ctx.eq_open { BTN_ON } else { TITLE_ACT }),
            s,
        );
        Self::button(
            &mut img,
            su(layout::PL_BTN_X as u32, s),
            su(layout::SIDE_BTN_Y as u32, s),
            su(layout::SIDE_BTN_W as u32, s),
            su(layout::SIDE_BTN_H as u32, s),
            ctx.playlist_open,
        );
        self.draw_caption(
            &mut img,
            self.side_caption_x(layout::PL_BTN_X, "PL", s),
            su(layout::SIDE_BTN_Y as u32 + 3, s),
            "PL",
            image::Rgba(if ctx.playlist_open { BTN_ON } else { TITLE_ACT }),
            s,
        );
        Self::button(
            &mut img,
            su(layout::TOOLS_BTN_X as u32, s),
            su(layout::SIDE_BTN_Y as u32, s),
            su(layout::SIDE_BTN_W as u32, s),
            su(layout::SIDE_BTN_H as u32, s),
            ctx.tools_open,
        );
        self.draw_caption(
            &mut img,
            self.side_caption_x(layout::TOOLS_BTN_X, "TL", s),
            su(layout::SIDE_BTN_Y as u32 + 3, s),
            "TL",
            image::Rgba(if ctx.tools_open { BTN_ON } else { TITLE_ACT }),
            s,
        );
        // Botón de mezcla (flechas entrelazadas) junto a shuffle/repeat.
        let mix_y = layout::TOGGLE_Y;
        Self::icon_btn(
            &mut self.resources.icons,
            &mut img,
            su(layout::MIX_BTN_X as u32, s),
            su(mix_y as u32, s),
            su(layout::TOGGLE_W as u32, s),
            su(layout::TOGGLE_H as u32, s),
            IconId::Mix,
            false,
            ctx.mix_enabled,
        );
        Self::icon_btn(
            &mut self.resources.icons,
            &mut img,
            su(layout::DJ_BTN_X as u32, s),
            su(mix_y as u32, s),
            su(layout::TOGGLE_W as u32, s),
            su(layout::TOGGLE_H as u32, s),
            IconId::Dj,
            false,
            ctx.dj_enabled,
        );

        // Fila de herramientas clásicas: Analysis (abre ventana) / Normalize (on-off).
        let tool_y = su(layout::TOOL_ROW_Y as u32, s);
        let tool_h = su(layout::TOOL_ROW_H as u32, s);
        let tool_w = su(layout::TOOL_BTN_W as u32, s);
        let gap = su(layout::TOOL_GAP as u32, s);
        let x0 = su(layout::TOOL_X0 as u32, s);
        let tool_items: [(&str, bool); 2] = [
            ("Analysis", ctx.analysis_open),
            ("Normalize", ctx.normalize_enabled),
        ];
        for (index, (label, active)) in tool_items.iter().enumerate() {
            let x = x0 + index as u32 * (tool_w + gap);
            if index == 0 {
                // Info de pista (ⓘ) y Letras, dos iconos en el hueco.
                let iw = su(layout::INFO_BTN_W as u32, s);
                Self::icon_btn(
                    &mut self.resources.icons,
                    &mut img,
                    x,
                    tool_y,
                    iw,
                    tool_h,
                    IconId::Info,
                    false,
                    *active,
                );
                Self::icon_btn(
                    &mut self.resources.icons,
                    &mut img,
                    x + iw + su(4, s),
                    tool_y,
                    iw,
                    tool_h,
                    IconId::Lyrics,
                    false,
                    ctx.lyrics_open,
                );
                continue;
            }
            Self::button(&mut img, x, tool_y, tool_w, tool_h, *active);
            let px = ui_font::ui_px_sized(self.typeface(), s, ui_font::TextSize::Caption);
            let tw = ui_font::measure_text(self.typeface(), label, px).ceil() as u32;
            self.draw_caption(
                &mut img,
                x + tool_w.saturating_sub(tw) / 2,
                tool_y + su(4, s),
                label,
                image::Rgba(if *active {
                    [INK_ON[0], INK_ON[1], INK_ON[2], 255]
                } else {
                    [INK[0], INK[1], INK[2], 255]
                }),
                s,
            );
        }

        // BPM Sync (metrónomo).
        Self::icon_btn(
            &mut self.resources.icons,
            &mut img,
            su(layout::BPM_BTN_X as u32, s),
            tool_y,
            su(layout::BPM_BTN_W as u32, s),
            tool_h,
            IconId::Metronome,
            false,
            ctx.bpm_sync_enabled,
        );

        // Velocidad: [-] 1.00x [+] y PITCH (tono constante), como en Dark Studio.
        let ink = |on: bool| {
            let c = if on { INK_ON } else { INK };
            image::Rgba([c[0], c[1], c[2], 255])
        };
        for (x, label) in [(layout::SPEED_DOWN_X, "-"), (layout::SPEED_UP_X, "+")] {
            let bx = su(x as u32, s);
            let bw = su(layout::SPEED_BTN_W as u32, s);
            Self::button(&mut img, bx, tool_y, bw, tool_h, false);
            self.draw_caption(
                &mut img,
                self.centered_caption_x(bx, bw, label, s),
                tool_y + su(4, s),
                label,
                ink(false),
                s,
            );
        }
        let (lx, lw) = (su(layout::SPEED_LCD_X as u32, s), su(layout::SPEED_LCD_W as u32, s));
        Self::bevel_down(&mut img, lx, tool_y, lw, tool_h, LCD_BG);
        let speed = format!("{:.2}x", ctx.playback_rate);
        let off_normal = (ctx.playback_rate - 1.0).abs() > 0.004;
        self.draw_caption(
            &mut img,
            self.centered_caption_x(lx, lw, &speed, s),
            tool_y + su(4, s),
            &speed,
            image::Rgba(if off_normal { LCD_FG } else { LCD_DIM }),
            s,
        );
        let (px, pw) = (su(layout::PITCH_X as u32, s), su(layout::PITCH_W as u32, s));
        Self::button(&mut img, px, tool_y, pw, tool_h, ctx.pitch_lock);
        self.draw_caption(
            &mut img,
            self.centered_caption_x(px, pw, "PITCH", s),
            tool_y + su(4, s),
            "PITCH",
            ink(ctx.pitch_lock),
            s,
        );

        // Seek
        let ratio = if ctx.duration_ms > 0 {
            (ctx.position_ms as f64 / ctx.duration_ms as f64).clamp(0.0, 1.0)
        } else {
            0.0
        };
        Self::classic_slider(
            &mut img,
            su(layout::SEEK_X as u32, s),
            su(layout::SEEK_Y as u32, s),
            su(layout::SEEK_W as u32, s),
            su(layout::SEEK_H as u32, s),
            ratio,
            true,
        );

        // Transport (classic separate Play / Pause) — SVG icons
        let icons = [
            IconId::Prev,
            IconId::Play,
            IconId::Pause,
            IconId::Stop,
            IconId::Next,
        ];
        let playing = ctx.playback == PlaybackState::Playing;
        let paused = ctx.playback == PlaybackState::Paused;
        let stopped = matches!(ctx.playback, PlaybackState::Stopped);
        for (i, icon) in icons.iter().enumerate() {
            let pressed = match i {
                1 => playing,
                2 => paused,
                3 => stopped,
                _ => false,
            };
            Self::icon_btn(
                &mut self.resources.icons,
                &mut img,
                su(layout::TRANSPORT_X[i] as u32, s),
                su(layout::TRANSPORT_Y as u32, s),
                su(layout::TRANSPORT_W as u32, s),
                su(layout::TRANSPORT_H as u32, s),
                *icon,
                pressed,
                pressed,
            );
        }
        // Botón de reversa (flecha invertida) junto al transporte.
        Self::icon_btn(
            &mut self.resources.icons,
            &mut img,
            su(layout::REVERSE_X as u32, s),
            su(layout::TRANSPORT_Y as u32, s),
            su(layout::REVERSE_W as u32, s),
            su(layout::TRANSPORT_H as u32, s),
            IconId::Reverse,
            false,
            ctx.reverse_enabled,
        );

        // Shuffle / Repeat — SVG icons
        let rep_on = !matches!(ctx.repeat, rustamp_core::events::RepeatMode::Off);
        Self::icon_btn(
            &mut self.resources.icons,
            &mut img,
            su(layout::SHUF_X as u32, s),
            su(layout::TOGGLE_Y as u32, s),
            su(layout::TOGGLE_W as u32, s),
            su(layout::TOGGLE_H as u32, s),
            IconId::Shuffle,
            false,
            ctx.shuffle,
        );
        Self::icon_btn(
            &mut self.resources.icons,
            &mut img,
            su(layout::REP_X as u32, s),
            su(layout::TOGGLE_Y as u32, s),
            su(layout::TOGGLE_W as u32, s),
            su(layout::TOGGLE_H as u32, s),
            if ctx.repeat == rustamp_core::events::RepeatMode::One { IconId::RepeatOne } else { IconId::Repeat },
            false,
            rep_on,
        );

        let _ = h;
        img
    }

    fn paint_playlist(&mut self, ctx: &ThemeContext<'_>) -> RgbaImage {
        let s = ctx.scale.max(1);
        let (w, h, rows, list_w, list_h) = Self::pl_metrics(ctx.surface_w, ctx.surface_h, s);
        let mut img = RgbaImage::from_pixel(w, h, image::Rgba(FACE));
        Self::bevel_up(&mut img, 0, 0, w, h);
        let title = if ctx.favorites_filter {
            "PLAYLIST - FAVS"
        } else {
            "PLAYLIST"
        };
        self.title_bar(&mut img, title, s, w, true, false);

        let pad = su(layout::PL_PAD as u32, s);
        let tb_y = su(layout::PL_TOOL_Y as u32, s);
        let tb_h = su(layout::PL_TOOL_H as u32, s);
        let chip_w = su(54, s);
        let plus_w = su(16, s);
        let minus_w = su(16, s);
        let rescan_w = su(18, s);
        let sort_w = su(18, s);
        let icon_sz = su(11, s);
        let name_w = w
            .saturating_sub(pad * 2 + plus_w + minus_w + rescan_w + sort_w + chip_w + su(15, s))
            .max(su(70, s));
        let chip_x = w.saturating_sub(chip_w + pad);

        Self::bevel_up(&mut img, pad, tb_y, name_w, tb_h);
        self.resources.icons.blit_tinted(
            &mut img,
            IconId::Library,
            pad + su(3, s),
            tb_y + tb_h.saturating_sub(icon_sz) / 2,
            icon_sz,
            INK,
        );
        self.draw_clipped(
            &mut img,
            pad + su(17, s),
            tb_y + su(3, s),
            name_w.saturating_sub(su(20, s)),
            ctx.active_playlist_name,
            image::Rgba(TITLE_ACT),
            s,
        );
        let plus_x = pad + name_w + su(3, s);
        Self::button(&mut img, plus_x, tb_y, plus_w, tb_h, false);
        self.draw(
            &mut img,
            plus_x + su(4, s),
            tb_y + su(2, s),
            "+",
            image::Rgba(BTN_ON),
            s,
        );
        let minus_x = plus_x + plus_w + su(3, s);
        Self::button(&mut img, minus_x, tb_y, minus_w, tb_h, false);
        self.draw(
            &mut img,
            minus_x + su(4, s),
            tb_y + su(2, s),
            "-",
            image::Rgba([180, 0, 0, 255]),
            s,
        );
        // Botón circular de rescan.
        let rescan_x = minus_x + minus_w + su(3, s);
        Self::button(&mut img, rescan_x, tb_y, rescan_w, tb_h, false);
        self.resources.icons.blit_tinted(
            &mut img,
            IconId::Refresh,
            rescan_x + su(3, s),
            tb_y + (tb_h.saturating_sub(su(11, s))) / 2,
            su(11, s),
            INK,
        );
        let sort_x = rescan_x + rescan_w + su(3, s);
        Self::button(&mut img, sort_x, tb_y, sort_w, tb_h, false);
        crate::themes::dark_studio::sort_glyph(&mut img, sort_x, tb_y, sort_w, tb_h, s, [INK[0], INK[1], INK[2], 255]);
        Self::button(&mut img, chip_x, tb_y, chip_w, tb_h, ctx.favorites_filter);
        let star = if ctx.favorites_filter {
            IconId::StarFill
        } else {
            IconId::Star
        };
        self.resources.icons.blit_tinted(
            &mut img,
            star,
            chip_x + su(4, s),
            tb_y + tb_h.saturating_sub(icon_sz) / 2,
            icon_sz,
            if ctx.favorites_filter { INK_ON } else { INK },
        );
        self.draw_caption(
            &mut img,
            chip_x + su(18, s),
            tb_y + su(3, s),
            "FAVS",
            image::Rgba(if ctx.favorites_filter {
                BTN_ON
            } else {
                TITLE_ACT
            }),
            s,
        );

        let list_x = su(layout::PL_LIST_X as u32, s);
        let list_y = su(layout::PL_LIST_Y as u32, s);
        Self::bevel_down(&mut img, list_x, list_y, list_w, list_h, PL_BG);

        if ctx.playlist_len == 0 {
            self.draw(
                &mut img,
                list_x + su(6, s),
                list_y + su(24, s),
                if ctx.favorites_filter {
                    "No favorites yet"
                } else {
                    "Playlist empty — add files"
                },
                image::Rgba(LCD_DIM),
                s,
            );
        } else {
            let row_h = su(layout::PL_ROW_H as u32, s);
            for (vis, row) in ctx.playlist_rows.iter().enumerate().take(rows) {
                let y = list_y + vis as u32 * row_h;
                if row.selected {
                    Self::fill(
                        &mut img,
                        list_x + 1,
                        y,
                        list_w.saturating_sub(2),
                        row_h,
                        PL_SEL_BG,
                    );
                }
                if row.playing {
                    Self::fill(&mut img, list_x + 1, y, su(2, s), row_h, LCD_FG);
                }
                let mark = if row.favorite { "+ " } else { "  " };
                let fg = if row.playing {
                    LCD_FG
                } else if row.selected {
                    PL_SEL_FG
                } else {
                    PL_FG
                };
                let mut title_w = list_w.saturating_sub(su(8, s));
                if let Some(extra) = row.extra.as_deref() {
                    let ew = self.caption_width(extra, s);
                    let right = list_x + list_w - su(14, s);
                    self.draw_caption(
                        &mut img,
                        right.saturating_sub(ew),
                        y + su(3, s),
                        extra,
                        image::Rgba(fg),
                        s,
                    );
                    title_w = title_w.saturating_sub(ew + su(12, s));
                }
                self.draw_clipped(
                    &mut img,
                    list_x + su(4, s),
                    y + su(2, s),
                    title_w,
                    &format!("{mark}{:02}. {}", row.index + 1, row.title),
                    image::Rgba(fg),
                    s,
                );
            }
        }

        if ctx.playlist_len > rows {
            let sb_x = w.saturating_sub(su(layout::PL_PAD as u32 + layout::PL_SCROLL_W as u32, s));
            let sb_w = su(layout::PL_SCROLL_W as u32, s);
            Self::bevel_down(&mut img, sb_x, list_y, sb_w, list_h, FACE_DK);
            let max_scroll = ctx.playlist_len.saturating_sub(rows);
            let thumb_h = (list_h * rows as u32 / ctx.playlist_len as u32).max(su(12, s));
            let travel = list_h.saturating_sub(thumb_h);
            let thumb_y = if max_scroll > 0 {
                list_y + travel * ctx.playlist_scroll as u32 / max_scroll as u32
            } else {
                list_y
            };
            Self::bevel_up(&mut img, sb_x + 1, thumb_y, sb_w.saturating_sub(2), thumb_h);
        }

        let footer_y = h.saturating_sub(su(layout::PL_FOOTER_H as u32 + layout::PL_PAD as u32, s));
        let fw = (w.saturating_sub(su(5 * layout::PL_PAD as u32, s))) / 4;
        for (i, label) in ["+ File", "+ Dir", "+ URL", "Analyze"].iter().enumerate() {
            let bx = pad + i as u32 * (fw + pad);
            Self::button(
                &mut img,
                bx,
                footer_y,
                fw,
                su(layout::PL_FOOTER_H as u32, s),
                false,
            );
            self.draw_caption(
                &mut img,
                bx + su(3, s),
                footer_y + su(4, s),
                label,
                image::Rgba(TITLE_ACT),
                s,
            );
        }

        // Resize grip
        let grip = su(layout::PL_RESIZE as u32, s);
        let gx = w.saturating_sub(grip);
        let gy = h.saturating_sub(grip);
        for i in 0..3u32 {
            Self::fill(
                &mut img,
                gx + su(3 + i * 3, s),
                gy + grip.saturating_sub(su(3, s)),
                su(2, s),
                su(2, s),
                FACE_DK,
            );
        }

        img
    }

    fn paint_eq(&mut self, ctx: &ThemeContext<'_>) -> RgbaImage {
        let s = ctx.scale.max(1);
        let (w, h) = self.window_size(WindowKind::Eq, s);
        let mut img = RgbaImage::from_pixel(w, h, image::Rgba(FACE));
        Self::bevel_up(&mut img, 0, 0, w, h);
        self.title_bar(&mut img, "EQUALIZER", s, w, true, false);

        let eq = ctx.equalizer;
        Self::button(
            &mut img,
            su(layout::PREAMP_X as u32, s),
            su(18, s),
            su(26, s),
            su(12, s),
            eq.enabled,
        );
        self.draw_caption(
            &mut img,
            self.centered_caption_x(su(layout::PREAMP_X as u32, s), su(26, s), "ON", s),
            su(21, s),
            "ON",
            image::Rgba(if eq.enabled { BTN_ON } else { TITLE_ACT }),
            s,
        );

        let (pr_x, pr_w) = (
            su(layout::EQ_PRESETS_X as u32, s),
            su(layout::EQ_PRESETS_W as u32, s),
        );
        Self::button(&mut img, pr_x, su(18, s), pr_w, su(12, s), false);
        self.draw_caption(
            &mut img,
            self.centered_caption_x(pr_x, pr_w, "PRESETS", s),
            su(21, s),
            "PRESETS",
            image::Rgba(TITLE_ACT),
            s,
        );

        let top = su(layout::EQ_GRAPH_TOP as u32, s);
        let bottom = su(layout::EQ_GRAPH_BOTTOM as u32, s);
        let graph_h = bottom.saturating_sub(top).max(1);
        let box_x = su(layout::PREAMP_X as u32 - 4, s);
        Self::bevel_down(
            &mut img,
            box_x,
            top.saturating_sub(su(2, s)),
            w.saturating_sub(box_x + su(8, s)),
            graph_h + su(4, s),
            LCD_BG,
        );
        // Escala en su columna (fuera del recuadro negro), en gris claro.
        let cap_px = ui_font::ui_px_sized(self.typeface(), ts(s), ui_font::TextSize::Caption) as u32;
        for (label, y) in [
            ("+12", top),
            ("0", top + graph_h / 2),
            ("-12", bottom),
        ] {
            let tw = self.caption_width(label, s);
            let right = box_x.saturating_sub(su(3, s));
            self.draw_caption(
                &mut img,
                right.saturating_sub(tw),
                y.saturating_sub(cap_px / 2),
                label,
                image::Rgba(TITLE_DIM),
                s,
            );
        }

        let draw_band = |img: &mut RgbaImage, x: u32, db: f32, hot: [u8; 4]| {
            let track_w = su(4, s);
            let tx = x + su(3, s);
            Self::fill(img, tx, top, track_w, graph_h, FACE_DK);
            let ratio = ((db + 12.0) / 24.0).clamp(0.0, 1.0);
            let fill_h = (graph_h as f32 * ratio) as u32;
            Self::fill(
                img,
                tx,
                bottom.saturating_sub(fill_h),
                track_w,
                fill_h.max(2),
                hot,
            );
            let thumb_y = bottom.saturating_sub(fill_h).saturating_sub(su(2, s));
            Self::button(img, x, thumb_y, su(10, s), su(7, s), false);
        };

        draw_band(
            &mut img,
            su(layout::PREAMP_X as u32, s),
            eq.preamp_db,
            PRE_ORG,
        );
        let band_w = su(10, s);
        let label_y = bottom + su(5, s);
        self.draw_caption(
            &mut img,
            self.centered_caption_x(su(layout::PREAMP_X as u32, s), band_w, "PRE", s),
            label_y,
            "PRE",
            image::Rgba(PRE_ORG),
            s,
        );

        const LABELS: [&str; 10] = [
            "70", "180", "320", "600", "1K", "3K", "6K", "12K", "14K", "16K",
        ];
        for (i, &gain) in eq.bands_db.iter().enumerate() {
            let x = su((layout::EQ_BAND0_X + i as i32 * layout::EQ_BAND_SPACING) as u32, s);
            // Classic EQ sliders go green→yellow→red by band height, not band index.
            let t = ((gain + 12.0) / 24.0).clamp(0.0, 1.0);
            let hot = [
                (t * 255.0) as u8,
                ((1.0 - t * 0.5) * 220.0) as u8,
                0,
                255,
            ];
            draw_band(&mut img, x, gain, hot);
            // Centrada bajo su banda, fuera del recuadro y en gris claro.
            self.draw_caption(
                &mut img,
                self.centered_caption_x(x, band_w, LABELS[i], s),
                label_y,
                LABELS[i],
                image::Rgba(TITLE_DIM),
                s,
            );
        }

        let _ = h;
        img
    }



    fn paint_tools(&mut self, ctx: &ThemeContext<'_>) -> RgbaImage {
        // Solo el marco: el contenido lo pinta el panel de herramientas
        // (rustamp-ui/tools_panel.rs) con el estilo de este tema.
        let s = ctx.scale.max(1);
        let (w, h) = self.window_size(WindowKind::Tools, s);
        let mut img = RgbaImage::from_pixel(w, h, image::Rgba(FACE_DK));
        self.title_bar(&mut img, "Herramientas de biblioteca", s, w, true, false);
        img
    }

    fn paint_tool_window(&mut self, ctx: &ThemeContext<'_>, kind: WindowKind) -> RgbaImage {
        let s = ctx.scale.max(1);
        let (w, h) = self.window_size(kind, s);
        let mut img = RgbaImage::from_pixel(w, h, image::Rgba(FACE_DK));
        let title = match kind {
            WindowKind::Speed => "Playback Speed",
            WindowKind::Analysis => "Track Info",
            WindowKind::Lyrics => "Lyrics",
            WindowKind::Dj => "DJ",
            WindowKind::Reverse => "Reverse Playback",
            _ => "Tools",
        };
        self.title_bar(&mut img, title, s, w, true, false);

        let pad = su(tool::PAD, s);
        let btn_w = su(tool::BTN_W, s);
        let btn_h = su(tool::BTN_H, s);
        let gap = su(6, s);
        let row_y = su(tool::ROW_Y, s);

        // Dibuja una fila de botones con estado activo.
        let draw_buttons = |img: &mut RgbaImage, y: u32, items: &[(&str, bool)]| {
            for (index, (label, active)) in items.iter().enumerate() {
                let x = pad + (btn_w + gap) * index as u32;
                Self::button(
                    img,
                    x,
                    y,
                    btn_w,
                    btn_h,
                    *active,
                );
                let px = ui_font::ui_px_sized(self.typeface(), s, ui_font::TextSize::Body);
                let tw = ui_font::measure_text(self.typeface(), label, px).ceil() as u32;
                let tx = x + (btn_w.saturating_sub(tw)) / 2;
                self.draw_caption(
                    img,
                    tx,
                    y + su(3, s),
                    label,
                    image::Rgba(if *active {
                        [INK_ON[0], INK_ON[1], INK_ON[2], 255]
                    } else {
                        [INK[0], INK[1], INK[2], 255]
                    }),
                    s,
                );
            }
        };

        // Fila etiqueta + valor.
        let draw_row = |img: &mut RgbaImage, y: u32, label: &str, value: &str| {
            self.draw_caption(
                img,
                pad,
                y + su(3, s),
                label,
                image::Rgba([INK[0], INK[1], INK[2], 255]),
                s,
            );
            self.draw_caption(
                img,
                su(tool::VALUE_X, s),
                y + su(3, s),
                value,
                image::Rgba([INK_ON[0], INK_ON[1], INK_ON[2], 255]),
                s,
            );
        };

        match kind {
            WindowKind::Speed => {
                let presets = [("0.50x", 0.5), ("0.75x", 0.75), ("1.00x", 1.0), ("1.25x", 1.25), ("1.50x", 1.5), ("2.00x", 2.0)];
                let items: Vec<(&str, bool)> = presets
                    .iter()
                    .map(|(label, value)| (*label, (ctx.playback_rate - value).abs() < 0.01))
                    .collect();
                draw_buttons(&mut img, row_y, &items);
                draw_row(&mut img, row_y + btn_h + su(6, s), "Rate", &format!("{:.2}x", ctx.playback_rate));
            }
            WindowKind::Analysis | WindowKind::Lyrics | WindowKind::Dj => {}
            WindowKind::Reverse => {
                draw_buttons(&mut img, row_y, &[("Reverse ON/OFF", ctx.reverse_enabled)]);
                draw_row(
                    &mut img,
                    row_y + btn_h + su(10, s),
                    "Status",
                    if ctx.reverse_enabled { "backwards" } else { "forward" },
                );
            }
            _ => {
                draw_row(&mut img, row_y, "Tools", "library manager");
            }
        }
        img
    }

    fn paint_settings(&mut self, ctx: &ThemeContext<'_>) -> RgbaImage {
        let s = ctx.scale.max(1);
        let (w, h) = self.window_size(WindowKind::Settings, s);
        let mut img = RgbaImage::from_pixel(w, h, image::Rgba(SETTINGS_BG));
        Self::bevel_up(&mut img, 0, 0, w, h);
        self.title_bar(&mut img, "PREFS", s, w, true, false);

        // Pestañas: Appearance | Mix | Normalize | BPM Sync
        let tabs = crate::theme::SETTINGS_TABS;
        for (index, label) in tabs.iter().enumerate() {
            let tab_x = 8 + index as i32 * crate::theme::SETTINGS_TAB_STEP;
            Self::button(
                &mut img,
                su(tab_x as u32, s),
                su(layout::SET_TAB_Y as u32, s),
                su(crate::theme::SETTINGS_TAB_W as u32, s),
                su(20, s),
                ctx.settings_tab == index,
            );
            let cx = self.centered_caption_x(su(tab_x as u32, s), su(crate::theme::SETTINGS_TAB_W as u32, s), label, s);
            self.draw_caption(
                &mut img,
                cx,
                su(layout::SET_TAB_Y as u32 + 6, s),
                label,
                image::Rgba(TITLE_ACT),
                s,
            );
        }

        // Pestañas hechas de filas (Scrobble).
        let rows = crate::theme::settings_rows(ctx);
        for (i, row) in rows.iter().enumerate() {
            use crate::theme::{SETTINGS_ROW_BTN_W, SETTINGS_ROW_H, SETTINGS_ROW_STEP, SETTINGS_ROWS_Y, SettingsRowKind};
            let y = (SETTINGS_ROWS_Y + i as i32 * SETTINGS_ROW_STEP) as u32;
            match row.kind {
                SettingsRowKind::Toggle(on) => {
                    Self::button(&mut img, su(8, s), su(y, s), su(SETTINGS_W as u32 - 16, s), su(SETTINGS_ROW_H as u32, s), on);
                    self.draw(&mut img, su(16, s), su(y + 7, s), &row.label, image::Rgba(TITLE_ACT), s);
                    self.draw(
                        &mut img,
                        su(SETTINGS_W - 52, s),
                        su(y + 7, s),
                        if on { "ON" } else { "OFF" },
                        image::Rgba(if on { BTN_ON } else { FACE_LT }),
                        s,
                    );
                }
                SettingsRowKind::Button(label) => {
                    self.draw(&mut img, su(16, s), su(y + 7, s), &row.label, image::Rgba(FACE_LT), s);
                    if !label.is_empty() {
                        let bx = SETTINGS_W - 8 - SETTINGS_ROW_BTN_W as u32;
                        Self::button(&mut img, su(bx, s), su(y, s), su(SETTINGS_ROW_BTN_W as u32, s), su(SETTINGS_ROW_H as u32, s), false);
                        let bxs = self.centered_caption_x(su(bx, s), su(SETTINGS_ROW_BTN_W as u32, s), label, s);
                        self.draw_caption(&mut img, bxs, su(y + 8, s), label, image::Rgba(TITLE_ACT), s);
                    }
                }
            }
        }
        if !rows.is_empty() {
            use crate::theme::{SETTINGS_ROW_STEP, SETTINGS_ROWS_Y};
            for (i, hint) in crate::theme::settings_rows_hints(ctx).iter().enumerate() {
                self.draw(
                    &mut img,
                    su(8, s),
                    su((SETTINGS_ROWS_Y + rows.len() as i32 * SETTINGS_ROW_STEP + 4 + 16 * i as i32) as u32, s),
                    hint,
                    image::Rgba(FACE_LT),
                    s,
                );
            }
            return img;
        }

        if let Some((section, toggle_label, enabled)) = crate::theme::settings_toggle(ctx) {
            let row_y = 74_u32;
            self.draw(
                &mut img,
                su(8, s),
                su(58, s),
                section,
                image::Rgba(FACE_LT),
                s,
            );
            Self::button(
                &mut img,
                su(8, s),
                su(row_y, s),
                su(SETTINGS_W as u32 - 16, s),
                su(22, s),
                enabled,
            );
            self.draw(
                &mut img,
                su(16, s),
                su(row_y + 6, s),
                toggle_label,
                image::Rgba(TITLE_ACT),
                s,
            );
            let state_x = SETTINGS_W as i32 - 52;
            self.draw(
                &mut img,
                su(state_x as u32, s),
                su(row_y + 6, s),
                if enabled { "ON" } else { "OFF" },
                image::Rgba(if enabled { BTN_ON } else { FACE_LT }),
                s,
            );

            // Opciones
            let opts_y = 106_u32;
            self.draw(
                &mut img,
                su(8, s),
                su(opts_y, s),
                crate::theme::settings_slider_title(ctx.settings_tab),
                image::Rgba(FACE_LT),
                s,
            );

            if let Some(slider) = crate::theme::settings_slider(ctx) {
                let lw = self.caption_width(&slider.value, s);
                self.draw(
                    &mut img,
                    w - su(8, s) - lw - su(4, s),
                    su(opts_y, s),
                    &slider.value,
                    image::Rgba(TITLE_ACT),
                    s,
                );
                let track_x = su(8, s);
                let track_w = w - su(16, s);
                Self::classic_slider(
                    &mut img,
                    track_x,
                    su(CLASSIC_MIX_SLIDER_Y as u32, s),
                    track_w,
                    su(10, s),
                    slider.ratio,
                    true,
                );
                for (ratio, label) in &slider.ticks {
                    let lw = self.caption_width(label, s);
                    let cx = track_x + (track_w as f64 * ratio) as u32;
                    let x = cx.saturating_sub(lw / 2).clamp(track_x, track_x + track_w - lw);
                    self.draw_caption(
                        &mut img,
                        x,
                        su(CLASSIC_MIX_SLIDER_Y as u32 + 14, s),
                        label,
                        image::Rgba(TITLE_ACT),
                        s,
                    );
                }
                for (i, hint) in slider.hints.iter().enumerate() {
                    self.draw(
                        &mut img,
                        su(8, s),
                        su(CLASSIC_MIX_SLIDER_Y as u32 + 32 + 16 * i as u32, s),
                        &hint.replace('·', "-").replace('→', "->").replace('×', "x"),
                        image::Rgba(FACE_LT),
                        s,
                    );
                }
            }
            let extras = crate::theme::settings_extra_toggles(ctx);
            for (i, (label, on)) in extras.iter().enumerate() {
                let y = (CLASSIC_EXTRA_Y + i as i32 * 28) as u32;
                Self::button(&mut img, su(8, s), su(y, s), su(SETTINGS_W as u32 - 16, s), su(22, s), *on);
                self.draw(&mut img, su(16, s), su(y + 6, s), label, image::Rgba(TITLE_ACT), s);
                self.draw(
                    &mut img,
                    su(SETTINGS_W - 52, s),
                    su(y + 6, s),
                    if *on { "ON" } else { "OFF" },
                    image::Rgba(if *on { BTN_ON } else { FACE_LT }),
                    s,
                );
            }
            if !extras.is_empty() {
                for (i, hint) in crate::theme::settings_extra_hints(ctx).iter().enumerate() {
                    self.draw(
                        &mut img,
                        su(8, s),
                        su((CLASSIC_EXTRA_Y + 60 + 16 * i as i32) as u32, s),
                        hint,
                        image::Rgba(FACE_LT),
                        s,
                    );
                }
            }
            if let Some(seg) = crate::theme::settings_segmented(ctx) {
                self.draw(
                    &mut img,
                    su(8, s),
                    su(CLASSIC_SEGMENT_Y as u32 + 5, s),
                    seg.label,
                    image::Rgba(FACE_LT),
                    s,
                );
                let n = seg.options.len();
                for (i, label) in seg.options.iter().enumerate() {
                    let (x, sw) = Self::segment_rect(i, n);
                    let on = i == seg.selected;
                    Self::button(&mut img, su(x as u32, s), su(CLASSIC_SEGMENT_Y as u32, s), su(sw as u32, s), su(18, s), on);
                    let lw = self.caption_width(label, s);
                    self.draw_caption(
                        &mut img,
                        su(x as u32, s) + (su(sw as u32, s).saturating_sub(lw)) / 2,
                        su(CLASSIC_SEGMENT_Y as u32 + 6, s),
                        label,
                        image::Rgba(if on { BTN_ON } else { TITLE_ACT }),
                        s,
                    );
                }
            }
            return img;
        }
        self.draw(
            &mut img,
            su(8, s),
            su(53, s),
            "Theme",
            image::Rgba(TITLE_ACT),
            s,
        );

        for (i, theme) in ThemeId::all().iter().enumerate() {
            let y = su((62 + i as i32 * 28) as u32, s);
            let selected = ctx.active_theme == *theme;
            Self::button(
                &mut img,
                su(8, s),
                y,
                w - su(16, s),
                su(24, s),
                selected,
            );
            self.draw(
                &mut img,
                su(18, s),
                y + su(6, s),
                theme.display_name(),
                image::Rgba(if selected { BTN_ON } else { TITLE_ACT }),
                s,
            );
        }

        self.draw(
            &mut img,
            su(8, s),
            su(layout::SET_SCALE_Y as u32 - 16, s),
            &format!("UI Scale  {}%", ctx.ui_scale_setting),
            image::Rgba(TITLE_ACT),
            s,
        );
        let scale_ratio = ((ctx.ui_scale_setting.saturating_sub(50)) as f64) / 250.0;
        Self::classic_slider(
            &mut img,
            su(8, s),
            su(layout::SET_SCALE_Y as u32, s),
            w - su(16, s),
            su(10, s),
            scale_ratio,
            true,
        );
        let track_x = su(8, s);
        let track_w = w - su(16, s);
        for pct in [50u32, 100, 200, 300] {
            let label = format!("{pct}%");
            let lw = self.caption_width(&label, s);
            let cx = track_x + (track_w as u64 * (pct - 50) as u64 / 250) as u32;
            let x = cx.saturating_sub(lw / 2).clamp(track_x, track_x + track_w - lw);
            self.draw_caption(
                &mut img,
                x,
                su(layout::SET_SCALE_Y as u32 + 14, s),
                &label,
                image::Rgba(TITLE_ACT),
                s,
            );
        }

        // Acerca de / licencias.
        {
            use crate::theme::{ABOUT_BTN_W, ABOUT_H, ABOUT_LABEL, ABOUT_Y};
            let y = ABOUT_Y as u32;
            self.draw(&mut img, su(8, s), su(y + 7, s), ABOUT_LABEL, image::Rgba(FACE_LT), s);
            let bx = SETTINGS_W - 8 - ABOUT_BTN_W as u32;
            Self::button(&mut img, su(bx, s), su(y, s), su(ABOUT_BTN_W as u32, s), su(ABOUT_H as u32, s), false);
            let label = "About & licenses";
            let cx = self.centered_caption_x(su(bx, s), su(ABOUT_BTN_W as u32, s), label, s);
            self.draw_caption(&mut img, cx, su(y + 8, s), label, image::Rgba(TITLE_ACT), s);
        }

        let _ = h;
        img
    }


    fn paint_tooltip(&mut self, img: &mut RgbaImage, text: &str, x: u32, y: u32, scale: u32) {
        if text.is_empty() {
            return;
        }
        let s = scale.max(1);
        let px = ui_font::ui_px_sized(self.typeface(), s, ui_font::TextSize::Body);
        let text_w = ui_font::measure_text(self.typeface(), text, px).ceil() as u32;
        let pad = su(4, s);
        let box_w = text_w + pad * 2;
        let box_h = su(15, s);
        let mut box_x = x.saturating_sub(box_w / 2);
        let mut box_y = y.saturating_add(su(15, s));
        if box_x + box_w > img.width() {
            box_x = img.width().saturating_sub(box_w);
        }
        if box_y + box_h > img.height() {
            box_y = y.saturating_sub(box_h + su(4, s));
        }
        Self::fill(img, box_x + su(1, s), box_y + su(1, s), box_w, box_h, [0, 0, 0, 170]);
        Self::fill(img, box_x, box_y, box_w, box_h, [12, 14, 18, 245]);
        Self::fill(img, box_x, box_y, box_w, su(1, s), [40, 128, 114, 255]);
        self.draw(
            img,
            box_x + pad,
            box_y + su(2, s),
            text,
            image::Rgba([232, 238, 248, 255]),
            s,
        );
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

    fn volume_from_x(&self, x: i32, scale: u32) -> u8 {
        (Self::ratio_x(x, layout::VOL_X, layout::VOL_W, scale) * 255.0).round() as u8
    }

    fn balance_from_x(&self, x: i32, scale: u32) -> u8 {
        (Self::ratio_x(x, layout::BAL_X, layout::BAL_W, scale) * 255.0).round() as u8
    }

    fn seek_ratio_from_x(&self, x: i32, scale: u32) -> f64 {
        Self::ratio_x(x, layout::SEEK_X, layout::SEEK_W, scale)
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
        let (_, _, _, _, list_h) = Self::pl_metrics(su(PL_W, s), surface_h, s);
        let bar_y = su(layout::PL_LIST_Y as u32, s);
        let ratio = ((y as i32 - bar_y as i32) as f64 / list_h.max(1) as f64).clamp(0.0, 1.0);
        (ratio * max_scroll as f64).round() as usize
    }

    fn crossfade_ms_from_x(&self, x: i32, scale: u32) -> u32 {
        crate::theme::crossfade_ms_from_ratio(self.settings_slider_ratio(x, scale))
    }
    fn settings_slider_ratio(&self, x: i32, scale: u32) -> f64 {
        Self::ratio_x(x, 8, SETTINGS_W as i32 - 16, scale)
    }
    fn ui_scale_from_x(&self, x: i32, scale: u32) -> u32 {
        let ratio = Self::ratio_x(x, 8, SETTINGS_W as i32 - 16, scale);
        let raw = 50.0 + ratio * 250.0;
        let stepped = ((raw / 10.0).round() as u32) * 10;
        stepped.clamp(50, 300)
    }
}
