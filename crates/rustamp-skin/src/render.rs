pub use image::RgbaImage;

/// Classic dark background for filling transparent pixels.
pub const SKIN_BG: image::Rgba<u8> = image::Rgba([30, 30, 60, 255]);

pub fn blit_rgba(dest: &mut RgbaImage, src: &RgbaImage, dx: u32, dy: u32) {
    for y in 0..src.height() {
        for x in 0..src.width() {
            let px = src.get_pixel(x, y);
            if px[3] == 0 {
                continue;
            }
            let tx = dx + x;
            let ty = dy + y;
            if tx < dest.width() && ty < dest.height() {
                dest.put_pixel(tx, ty, *px);
            }
        }
    }
}

pub fn scale_bitmap(src: &RgbaImage, scale: u32) -> RgbaImage {
    if scale <= 1 {
        return src.clone();
    }
    let w = src.width() * scale;
    let h = src.height() * scale;
    RgbaImage::from_fn(w, h, |x, y| {
        *src.get_pixel(x / scale, y / scale)
    })
}

/// Crop the top `height` rows of the image. Used by the windowshaded main
/// window: only the title bar strip should be presented, never a squashed
/// render of the full window.
pub fn crop_top(src: &RgbaImage, height: u32) -> RgbaImage {
    let h = height.min(src.height()).max(1);
    if h == src.height() {
        return src.clone();
    }
    image::imageops::crop_imm(src, 0, 0, src.width(), h).to_image()
}

pub fn resize_to_exact(src: &RgbaImage, width: u32, height: u32) -> RgbaImage {
    if width == 0 || height == 0 {
        return RgbaImage::from_pixel(1, 1, SKIN_BG);
    }
    if src.width() == width && src.height() == height {
        return src.clone();
    }
    RgbaImage::from_fn(width, height, |x, y| {
        let sx = x * src.width() / width;
        let sy = y * src.height() / height;
        let px = src.get_pixel(
            sx.min(src.width().saturating_sub(1)),
            sy.min(src.height().saturating_sub(1)),
        );
        if px[3] < 128 {
            SKIN_BG
        } else {
            *px
        }
    })
}

/// Convert RGBA to softbuffer's required `0x00RRGGBB` pixel format.
pub fn rgba_to_softbuffer_pixels(img: &RgbaImage) -> Vec<u32> {
    img.pixels()
        .map(|p| {
            let [r, g, b, a] = p.0;
            if a < 128 {
                let [r, g, b, _] = SKIN_BG.0;
                return ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
            }
            ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
        })
        .collect()
}

#[deprecated(note = "use rgba_to_softbuffer_pixels")]
pub fn rgba_to_argb_buffer(img: &RgbaImage) -> Vec<u32> {
    rgba_to_softbuffer_pixels(img)
}

pub fn draw_spectrum(img: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, bars: &[f32]) {
    if bars.is_empty() {
        return;
    }
    let bar_w = (w / bars.len() as u32).max(1);
    for (i, &level) in bars.iter().enumerate() {
        let bar_h = (level.min(1.0) * h as f32) as u32;
        let bx = x + i as u32 * bar_w;
        for py in 0..bar_h {
            for px in 0..bar_w.saturating_sub(1) {
                let yy = y + h - py - 1;
                if bx + px < img.width() && yy < img.height() {
                    img.put_pixel(bx + px, yy, image::Rgba([0, 255, 100, 255]));
                }
            }
        }
    }
}
