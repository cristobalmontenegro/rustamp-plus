//! Shared modal / popup chrome + typography for in-app overlays.
//!
//! Themes own a complete [`ModalStyle`] (colors, bevel, typeface, text scale).
//! UI code must paint popups exclusively through this API — never hardcode
//! palette or font sizes in `rustamp-ui`.

use crate::render::RgbaImage;
use crate::ui_font::{self, TextSize, UiTypeface};

/// Typography used by a theme for windows *and* overlays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemeTypography {
    pub typeface: UiTypeface,
    /// Percent of layout `scale_x100` applied to glyph size (100 = match layout).
    pub scale_percent: u32,
}

impl ThemeTypography {
    pub const fn new(typeface: UiTypeface, scale_percent: u32) -> Self {
        Self {
            typeface,
            scale_percent,
        }
    }

    /// Layout scale → text scale used by [`ui_font`].
    pub fn text_scale(self, layout_scale: u32) -> u32 {
        let p = u64::from(self.scale_percent.max(1));
        ((u64::from(layout_scale.max(1)) * p) / 100).max(1) as u32
    }

    pub fn draw(
        self,
        img: &mut RgbaImage,
        x: u32,
        y: u32,
        text: &str,
        color: image::Rgba<u8>,
        layout_scale: u32,
        size: TextSize,
    ) {
        ui_font::draw_text_sized(
            self.typeface,
            img,
            x,
            y,
            text,
            color,
            self.text_scale(layout_scale),
            size,
        );
    }

    pub fn draw_body(
        self,
        img: &mut RgbaImage,
        x: u32,
        y: u32,
        text: &str,
        color: image::Rgba<u8>,
        layout_scale: u32,
    ) {
        self.draw(img, x, y, text, color, layout_scale, TextSize::Body);
    }

    pub fn draw_caption(
        self,
        img: &mut RgbaImage,
        x: u32,
        y: u32,
        text: &str,
        color: image::Rgba<u8>,
        layout_scale: u32,
    ) {
        self.draw(img, x, y, text, color, layout_scale, TextSize::Caption);
    }
}

/// Complete popup theme: chrome + typography.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModalStyle {
    pub typography: ThemeTypography,
    pub panel: [u8; 4],
    pub panel_raised: [u8; 4],
    pub input_bg: [u8; 4],
    pub accent: [u8; 4],
    pub text: [u8; 4],
    pub muted: [u8; 4],
    pub danger: [u8; 4],
    pub on_danger: [u8; 4],
    pub selected: [u8; 4],
    pub divider: [u8; 4],
    pub bevel: bool,
    pub bevel_lt: [u8; 4],
    pub bevel_dk: [u8; 4],
}

impl ModalStyle {
    /// Dark Studio (clean or pixel typeface; full layout text scale).
    pub fn dark_studio(typeface: UiTypeface) -> Self {
        Self {
            typography: ThemeTypography::new(typeface, 100),
            panel: [26, 29, 38, 255],
            panel_raised: [34, 38, 50, 255],
            input_bg: [34, 38, 50, 255],
            accent: [52, 168, 148, 255],
            text: [232, 238, 248, 255],
            muted: [154, 163, 181, 255],
            danger: [200, 80, 80, 255],
            on_danger: [255, 255, 255, 255],
            selected: [34, 38, 50, 255],
            divider: [50, 56, 70, 255],
            bevel: false,
            bevel_lt: [92, 98, 110, 255],
            bevel_dk: [22, 24, 28, 255],
        }
    }

    /// RUSTAMP Classic — pixel face + tighter text scale matching window chrome.
    pub fn rustamp_classic() -> Self {
        Self {
            typography: ThemeTypography::new(UiTypeface::Pixel, 78),
            panel: [46, 50, 58, 255],
            panel_raised: [62, 68, 78, 255],
            input_bg: [0, 0, 0, 255],
            accent: [0, 220, 80, 255],
            text: [230, 234, 240, 255],
            muted: [150, 156, 168, 255],
            danger: [200, 70, 70, 255],
            on_danger: [255, 255, 255, 255],
            selected: [20, 70, 55, 255],
            divider: [22, 24, 28, 255],
            bevel: true,
            bevel_lt: [92, 98, 110, 255],
            bevel_dk: [22, 24, 28, 255],
        }
    }

    pub fn draw_body(
        &self,
        img: &mut RgbaImage,
        x: u32,
        y: u32,
        text: &str,
        color: [u8; 4],
        layout_scale: u32,
    ) {
        self.typography
            .draw_body(img, x, y, text, image::Rgba(color), layout_scale);
    }

    pub fn draw_caption(
        &self,
        img: &mut RgbaImage,
        x: u32,
        y: u32,
        text: &str,
        color: [u8; 4],
        layout_scale: u32,
    ) {
        self.typography
            .draw_caption(img, x, y, text, image::Rgba(color), layout_scale);
    }

    pub fn fill(img: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, c: [u8; 4]) {
        let color = image::Rgba(c);
        for py in y..y.saturating_add(h).min(img.height()) {
            for px in x..x.saturating_add(w).min(img.width()) {
                img.put_pixel(px, py, color);
            }
        }
    }

    fn bevel_box(&self, img: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, raised: bool) {
        if !self.bevel || w < 2 || h < 2 {
            return;
        }
        let (top, bot) = if raised {
            (self.bevel_lt, self.bevel_dk)
        } else {
            (self.bevel_dk, self.bevel_lt)
        };
        Self::fill(img, x, y, w, 1, top);
        Self::fill(img, x, y, 1, h, top);
        Self::fill(img, x, y + h - 1, w, 1, bot);
        Self::fill(img, x + w - 1, y, 1, h, bot);
    }

    pub fn paint_panel(
        &self,
        img: &mut RgbaImage,
        x: u32,
        y: u32,
        w: u32,
        h: u32,
        bar: Option<[u8; 4]>,
    ) {
        Self::fill(img, x, y, w, h, self.panel);
        self.bevel_box(img, x, y, w, h, true);
        if let Some(c) = bar {
            let bar_h = 2u32.min(h);
            Self::fill(img, x, y, w, bar_h, c);
        }
    }

    pub fn paint_button(
        &self,
        img: &mut RgbaImage,
        x: u32,
        y: u32,
        w: u32,
        h: u32,
        danger: bool,
    ) {
        let fill = if danger { self.danger } else { self.panel_raised };
        Self::fill(img, x, y, w, h, fill);
        self.bevel_box(img, x, y, w, h, true);
    }

    pub fn paint_input(&self, img: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32) {
        Self::fill(img, x, y, w, h, self.input_bg);
        self.bevel_box(img, x, y, w, h, false);
    }

    pub fn paint_selected_row(&self, img: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32) {
        Self::fill(img, x, y, w, h, self.selected);
    }

    pub fn paint_divider(&self, img: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32) {
        Self::fill(img, x, y, w, h, self.divider);
    }
}
