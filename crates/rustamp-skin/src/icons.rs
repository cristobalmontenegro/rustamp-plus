use std::collections::HashMap;

use image::RgbaImage;
use resvg::render;
use usvg::{Options, Tree};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconId {
    Prev,
    Play,
    Pause,
    Stop,
    Next,
    Shuffle,
    Repeat,
    Add,
    Volume,
    Balance,
    Settings,
    Library,
    Star,
    StarFill,
    /// Circular arrow: rescan / refresh the library.
    Refresh,
    /// Crossed arrows: mix / crossfade.
    Mix,
    /// Reverse arrow with a bar (mirror playback).
    Reverse,
    /// Even bars under a ceiling (loudness normalization).
    Normalize,
    /// Musical note (constant pitch / time-stretch).
    Pitch,
    /// Circled "i": track info window.
    Info,
    /// Repeat loop with a "1": repeat the current track.
    RepeatOne,
    Metronome,
    Lyrics,
    PlaylistIcon,
    Tools,
    /// Disco con brazo: modo DJ (mezcla con beats alineados).
    Dj,
}

impl IconId {
    fn svg(self) -> &'static str {
        match self {
            IconId::Prev => include_str!("../assets/icons/prev.svg"),
            IconId::Play => include_str!("../assets/icons/play.svg"),
            IconId::Pause => include_str!("../assets/icons/pause.svg"),
            IconId::Stop => include_str!("../assets/icons/stop.svg"),
            IconId::Next => include_str!("../assets/icons/next.svg"),
            IconId::Shuffle => include_str!("../assets/icons/shuffle.svg"),
            IconId::Repeat => include_str!("../assets/icons/repeat.svg"),
            IconId::Add => include_str!("../assets/icons/add.svg"),
            IconId::Volume => include_str!("../assets/icons/volume.svg"),
            IconId::Balance => include_str!("../assets/icons/balance.svg"),
            IconId::Settings => include_str!("../assets/icons/settings.svg"),
            IconId::Library => include_str!("../assets/icons/library.svg"),
            IconId::Star => include_str!("../assets/icons/star.svg"),
            IconId::StarFill => include_str!("../assets/icons/star_fill.svg"),
            IconId::Refresh => include_str!("../assets/icons/refresh.svg"),
            IconId::Mix => include_str!("../assets/icons/mix.svg"),
            IconId::Reverse => include_str!("../assets/icons/reverse.svg"),
            IconId::Normalize => include_str!("../assets/icons/normalize.svg"),
            IconId::Pitch => include_str!("../assets/icons/pitch.svg"),
            IconId::Info => include_str!("../assets/icons/info.svg"),
            IconId::RepeatOne => include_str!("../assets/icons/repeat_one.svg"),
            IconId::Metronome => include_str!("../assets/icons/metronome.svg"),
            IconId::Lyrics => include_str!("../assets/icons/lyrics.svg"),
            IconId::PlaylistIcon => include_str!("../assets/icons/playlist.svg"),
            IconId::Tools => include_str!("../assets/icons/tools.svg"),
            IconId::Dj => include_str!("../assets/icons/dj.svg"),
        }
    }
}

/// Cached SVG → RGBA rasterizations keyed by (icon, pixel size).
pub struct IconAtlas {
    cache: HashMap<(IconId, u32), RgbaImage>,
}

impl Default for IconAtlas {
    fn default() -> Self {
        Self::new()
    }
}

impl IconAtlas {
    pub fn new() -> Self {
        Self {
            cache: HashMap::new(),
        }
    }

    pub fn get(&mut self, id: IconId, size_px: u32) -> &RgbaImage {
        let size_px = size_px.max(8);
        self.cache
            .entry((id, size_px))
            .or_insert_with(|| rasterize_svg(id.svg(), size_px))
    }

    pub fn blit(
        &mut self,
        img: &mut RgbaImage,
        id: IconId,
        x: u32,
        y: u32,
        size_px: u32,
    ) {
        let icon = self.get(id, size_px).clone();
        blit_premul(img, &icon, x, y);
    }

    /// Blit icon with RGB replaced (alpha preserved) — for chrome that needs dark glyphs.
    pub fn blit_tinted(
        &mut self,
        img: &mut RgbaImage,
        id: IconId,
        x: u32,
        y: u32,
        size_px: u32,
        rgb: [u8; 3],
    ) {
        let icon = self.get(id, size_px).clone();
        for (sy, row) in icon.rows().enumerate() {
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
                    ((rgb[0] as f32 * a) + bg[0] as f32 * (1.0 - a)) as u8,
                    ((rgb[1] as f32 * a) + bg[1] as f32 * (1.0 - a)) as u8,
                    ((rgb[2] as f32 * a) + bg[2] as f32 * (1.0 - a)) as u8,
                    255,
                ];
                img.put_pixel(dx, dy, image::Rgba(out));
            }
        }
    }
}

fn rasterize_svg(svg: &str, size_px: u32) -> RgbaImage {
    let opt = Options::default();
    let tree = match Tree::from_str(svg, &opt) {
        Ok(t) => t,
        Err(err) => {
            tracing::warn!(target: "rustamp_skin", error = %err, "svg parse failed");
            return RgbaImage::new(size_px, size_px);
        }
    };

    let mut pixmap = match tiny_skia::Pixmap::new(size_px, size_px) {
        Some(p) => p,
        None => return RgbaImage::new(size_px, size_px),
    };

    let size = tree.size();
    let sx = size_px as f32 / size.width().max(1.0);
    let sy = size_px as f32 / size.height().max(1.0);
    let transform = tiny_skia::Transform::from_scale(sx, sy);
    render(&tree, transform, &mut pixmap.as_mut());

    let mut out = RgbaImage::new(size_px, size_px);
    for (i, pixel) in pixmap.pixels().iter().enumerate() {
        let x = (i as u32) % size_px;
        let y = (i as u32) / size_px;
        let rgba = pixel.demultiply();
        out.put_pixel(
            x,
            y,
            image::Rgba([rgba.red(), rgba.green(), rgba.blue(), rgba.alpha()]),
        );
    }
    out
}

fn blit_premul(dst: &mut RgbaImage, src: &RgbaImage, x0: u32, y0: u32) {
    for (sy, row) in src.rows().enumerate() {
        for (sx, p) in row.enumerate() {
            let a = p[3] as f32 / 255.0;
            if a <= 0.0 {
                continue;
            }
            let dx = x0 + sx as u32;
            let dy = y0 + sy as u32;
            if dx >= dst.width() || dy >= dst.height() {
                continue;
            }
            let bg = dst.get_pixel(dx, dy).0;
            let out = [
                ((p[0] as f32 * a) + bg[0] as f32 * (1.0 - a)) as u8,
                ((p[1] as f32 * a) + bg[1] as f32 * (1.0 - a)) as u8,
                ((p[2] as f32 * a) + bg[2] as f32 * (1.0 - a)) as u8,
                255,
            ];
            dst.put_pixel(dx, dy, image::Rgba(out));
        }
    }
}
