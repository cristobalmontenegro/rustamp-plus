use crate::render::SKIN_BG;
use image::RgbaImage;

/// Pixel statistics for diagnosing blank/white render output.
#[derive(Debug, Clone)]
pub struct RgbaStats {
    pub width: u32,
    pub height: u32,
    pub total: u64,
    pub opaque: u64,
    pub transparent: u64,
    pub near_white_opaque: u64,
    pub matches_skin_bg: u64,
    pub mean_rgb: [u8; 3],
    pub top_left_rgba: [u8; 4],
    pub center_rgba: [u8; 4],
}

#[derive(Debug, Clone)]
pub struct SoftBufferStats {
    pub total: u64,
    pub near_white: u64,
    pub matches_bg: u64,
    pub high_byte_nonzero: u64,
    pub first_pixel: u32,
    pub center_pixel: u32,
}

pub fn rgba_stats(img: &RgbaImage) -> RgbaStats {
    let mut opaque = 0u64;
    let mut transparent = 0u64;
    let mut near_white_opaque = 0u64;
    let mut matches_skin_bg = 0u64;
    let mut sum_r = 0u64;
    let mut sum_g = 0u64;
    let mut sum_b = 0u64;

    for p in img.pixels() {
        let [r, g, b, a] = p.0;
        if a < 128 {
            transparent += 1;
            continue;
        }
        opaque += 1;
        sum_r += u64::from(r);
        sum_g += u64::from(g);
        sum_b += u64::from(b);
        if r > 240 && g > 240 && b > 240 {
            near_white_opaque += 1;
        }
        if p.0 == SKIN_BG.0 {
            matches_skin_bg += 1;
        }
    }

    let total = img.width() as u64 * img.height() as u64;
    let mean_rgb = if opaque > 0 {
        [
            (sum_r / opaque) as u8,
            (sum_g / opaque) as u8,
            (sum_b / opaque) as u8,
        ]
    } else {
        [0, 0, 0]
    };

    let top_left_rgba = img.get_pixel(0, 0).0;
    let center_rgba = img
        .get_pixel(img.width() / 2, img.height() / 2)
        .0;

    RgbaStats {
        width: img.width(),
        height: img.height(),
        total,
        opaque,
        transparent,
        near_white_opaque,
        matches_skin_bg,
        mean_rgb,
        top_left_rgba,
        center_rgba,
    }
}

pub fn softbuffer_stats(pixels: &[u32]) -> SoftBufferStats {
    let bg = {
        let [r, g, b, _] = SKIN_BG.0;
        ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
    };

    let mut near_white = 0u64;
    let mut matches_bg = 0u64;
    let mut high_byte_nonzero = 0u64;

    for &px in pixels {
        if px & 0xFF00_0000 != 0 {
            high_byte_nonzero += 1;
        }
        let r = (px >> 16) & 0xFF;
        let g = (px >> 8) & 0xFF;
        let b = px & 0xFF;
        if r > 240 && g > 240 && b > 240 {
            near_white += 1;
        }
        if px == bg {
            matches_bg += 1;
        }
    }

    let center_pixel = pixels.get(pixels.len() / 2).copied().unwrap_or(0);
    SoftBufferStats {
        total: pixels.len() as u64,
        near_white,
        matches_bg,
        high_byte_nonzero,
        first_pixel: pixels.first().copied().unwrap_or(0),
        center_pixel,
    }
}

pub fn softbuffer_bg_pixel() -> u32 {
    let [r, g, b, _] = SKIN_BG.0;
    ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
}
