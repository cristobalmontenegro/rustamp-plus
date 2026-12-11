use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

use image::RgbaImage;
use thiserror::Error;
use zip::ZipArchive;

use crate::debug_stats::rgba_stats;
use crate::font::draw_text;
use crate::region::SkinRegion;

#[derive(Debug, Error)]
pub enum SkinError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("zip: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("image: {0}")]
    Image(#[from] image::ImageError),
    #[error("missing asset: {0}")]
    MissingAsset(String),
}

#[derive(Debug, Clone)]
pub struct SkinAsset {
    pub name: String,
    pub image: RgbaImage,
}

#[derive(Debug, Clone)]
pub struct ClassicSkin {
    pub name: String,
    pub assets: HashMap<String, SkinAsset>,
    pub regions: SkinRegion,
}

impl ClassicSkin {
    pub fn load_wsz(path: &Path) -> Result<Self, SkinError> {
        tracing::debug!(target: "rustamp_skin", path = ?path, "opening wsz");
        let file = File::open(path)?;
        Self::load_wsz_reader(file, path.file_stem().and_then(|s| s.to_str()).unwrap_or("skin"))
    }

    pub fn load_wsz_reader<R: Read + std::io::Seek>(
        reader: R,
        name: &str,
    ) -> Result<Self, SkinError> {
        let mut archive = ZipArchive::new(reader)?;
        let mut assets = HashMap::new();
        let mut region_text = String::new();

        for i in 0..archive.len() {
            let mut file = archive.by_index(i)?;
            let file_name = file.name().replace('\\', "/");
            let base = file_name
                .rsplit('/')
                .next()
                .unwrap_or(&file_name)
                .to_lowercase();

            if base == "region.txt" {
                file.read_to_string(&mut region_text)?;
                tracing::debug!(
                    target: "rustamp_skin",
                    bytes = region_text.len(),
                    "loaded region.txt"
                );
                continue;
            }

            if base.ends_with(".bmp") {
                let mut data = Vec::new();
                file.read_to_end(&mut data)?;
                match image::load_from_memory_with_format(&data, image::ImageFormat::Bmp) {
                    Ok(img) => {
                        let rgba = img.to_rgba8();
                        let stats = rgba_stats(&rgba);
                        tracing::debug!(
                            target: "rustamp_skin",
                            asset = %base,
                            bytes = data.len(),
                            ?stats,
                            "loaded bmp asset"
                        );
                        assets.insert(
                            base.clone(),
                            SkinAsset {
                                name: base,
                                image: rgba,
                            },
                        );
                    }
                    Err(err) => {
                        tracing::warn!(
                            target: "rustamp_skin",
                            asset = %base,
                            bytes = data.len(),
                            error = %err,
                            "failed to decode bmp from wsz"
                        );
                    }
                }
            }
        }

        tracing::debug!(
            target: "rustamp_skin",
            name,
            asset_count = assets.len(),
            region_bytes = region_text.len(),
            "wsz archive parsed"
        );

        let regions = SkinRegion::parse(&region_text);

        let mut skin = Self {
            name: name.to_string(),
            assets,
            regions,
        };
        skin.fill_missing_from_builtin();
        Ok(skin)
    }

    pub fn asset(&self, name: &str) -> Option<&SkinAsset> {
        self.assets.get(&name.to_lowercase())
    }

    pub fn main_bitmap(&self) -> Option<&RgbaImage> {
        self.asset("main.bmp").map(|a| &a.image)
    }

    pub fn playlist_bitmap(&self) -> Option<&RgbaImage> {
        self.asset("pledit.bmp").map(|a| &a.image)
    }

    pub fn eq_bitmap(&self) -> Option<&RgbaImage> {
        self.asset("eqmain.bmp").map(|a| &a.image)
    }

    /// Fill any missing standard bitmaps from the built-in skin.
    pub fn fill_missing_from_builtin(&mut self) {
        let builtin = Self::builtin();
        for key in ["main.bmp", "pledit.bmp", "eqmain.bmp"] {
            let needs = self
                .assets
                .get(key)
                .map(|a| a.image.width() == 0 || a.image.height() == 0)
                .unwrap_or(true);
            if needs {
                if let Some(asset) = builtin.assets.get(key) {
                    tracing::info!(
                        target: "rustamp_skin",
                        skin = %self.name,
                        asset = key,
                        "filled missing skin asset from built-in"
                    );
                    self.assets.insert(key.to_string(), asset.clone());
                }
            }
        }
    }

    /// Log asset dimensions and pixel statistics for startup diagnostics.
    pub fn log_diagnostics(&self, source: &str) {
        tracing::info!(
            target: "rustamp_skin",
            source,
            skin = %self.name,
            asset_count = self.assets.len(),
            "skin diagnostics"
        );
        for key in ["main.bmp", "pledit.bmp", "eqmain.bmp"] {
            match self.asset(key) {
                Some(asset) => {
                    let stats = rgba_stats(&asset.image);
                    tracing::info!(
                        target: "rustamp_skin",
                        source,
                        asset = key,
                        ?stats,
                        "skin asset stats"
                    );
                    if stats.near_white_opaque * 100 / stats.total.max(1) > 90 {
                        tracing::warn!(
                            target: "rustamp_skin",
                            source,
                            asset = key,
                            white_pct = stats.near_white_opaque * 100 / stats.total.max(1),
                            "asset is mostly near-white opaque pixels — window may appear blank"
                        );
                    }
                }
                None => {
                    tracing::warn!(
                        target: "rustamp_skin",
                        source,
                        asset = key,
                        "standard asset missing after load"
                    );
                }
            }
        }
    }

    pub fn main_bitmap_or_builtin(&self) -> RgbaImage {
        self.main_bitmap()
            .filter(|b| b.width() > 0 && b.height() > 0)
            .cloned()
            .unwrap_or_else(|| Self::builtin().main_bitmap().unwrap().clone())
    }

    pub fn playlist_bitmap_or_builtin(&self) -> RgbaImage {
        self.playlist_bitmap()
            .filter(|b| b.width() > 0 && b.height() > 0)
            .cloned()
            .unwrap_or_else(|| Self::builtin().playlist_bitmap().unwrap().clone())
    }

    pub fn eq_bitmap_or_builtin(&self) -> RgbaImage {
        self.eq_bitmap()
            .filter(|b| b.width() > 0 && b.height() > 0)
            .cloned()
            .unwrap_or_else(|| Self::builtin().eq_bitmap().unwrap().clone())
    }

    /// Create a minimal built-in skin when no WSZ is available.
    pub fn builtin() -> Self {
        let mut assets = HashMap::new();
        let mut main = RgbaImage::from_fn(275, 116, |x, y| {
            if y < 14 {
                image::Rgba([40, 40, 80, 255])
            } else if x < 10 || x > 265 || y > 110 {
                image::Rgba([20, 20, 40, 255])
            } else {
                image::Rgba([30, 30, 60, 255])
            }
        });
        draw_builtin_main_chrome(&mut main);
        assets.insert(
            "main.bmp".into(),
            SkinAsset {
                name: "main.bmp".into(),
                image: main,
            },
        );

        let mut pledit = RgbaImage::from_fn(260, 200, |_, y| {
            if y < 14 {
                image::Rgba([40, 40, 80, 255])
            } else {
                image::Rgba([25, 25, 50, 255])
            }
        });
        draw_builtin_playlist_chrome(&mut pledit);
        assets.insert(
            "pledit.bmp".into(),
            SkinAsset {
                name: "pledit.bmp".into(),
                image: pledit,
            },
        );

        let eq = RgbaImage::from_fn(275, 116, |_, y| {
            if y < 14 {
                image::Rgba([40, 40, 80, 255])
            } else {
                image::Rgba([35, 35, 70, 255])
            }
        });
        assets.insert(
            "eqmain.bmp".into(),
            SkinAsset {
                name: "eqmain.bmp".into(),
                image: eq,
            },
        );

        Self {
            name: "Built-in".into(),
            assets,
            regions: SkinRegion::default(),
        }
    }

    pub fn write_minimal_wsz(path: &Path) -> Result<(), SkinError> {
        let skin = Self::builtin();
        let file = File::create(path)?;
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);

        for asset in skin.assets.values() {
            zip.start_file(&asset.name, options)?;
            let dynamic = image::DynamicImage::ImageRgba8(asset.image.clone());
            let mut bytes = Vec::new();
            dynamic.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Bmp)?;
            zip.write_all(&bytes)?;
        }

        zip.start_file("region.txt", options)?;
        zip.write_all(b"[Normal]\nNumPoints=1\nPointList=0,0,275,0,275,116,0,116\n")?;
        zip.finish()?;
        Ok(())
    }
}

fn fill_rect(img: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, color: image::Rgba<u8>) {
    for py in y..y.saturating_add(h).min(img.height()) {
        for px in x..x.saturating_add(w).min(img.width()) {
            img.put_pixel(px, py, color);
        }
    }
}

fn draw_builtin_main_chrome(img: &mut RgbaImage) {
    let btn = image::Rgba([70, 110, 170, 255]);
    let btn_hi = image::Rgba([110, 150, 210, 255]);
    let display = image::Rgba([12, 12, 28, 255]);
    let label = image::Rgba([160, 180, 230, 255]);
    use crate::hit_test::main_layout as ml;

    // Title marquee area (overlay draws clipped title here)
    fill_rect(img, 18, 28, 88, 12, image::Rgba([45, 45, 85, 255]));
    fill_rect(img, 20, 30, 84, 8, display);

    // Time display (overlay draws elapsed/total here)
    fill_rect(img, 108, 28, 63, 12, image::Rgba([45, 45, 85, 255]));
    fill_rect(img, 110, 30, 59, 8, display);

    // Volume / balance slider tracks
    fill_rect(img, ml::VOL_X as u32, ml::VOL_Y as u32, ml::VOL_W as u32, ml::VOL_H as u32, image::Rgba([25, 25, 45, 255]));
    draw_label(img, ml::VOL_X as u32, ml::VOL_Y as u32 - 9, "VOL", label);
    fill_rect(img, ml::BAL_X as u32, ml::BAL_Y as u32, ml::BAL_W as u32, ml::BAL_H as u32, image::Rgba([25, 25, 45, 255]));
    draw_label(img, ml::BAL_X as u32, ml::BAL_Y as u32 - 9, "BAL", label);

    // Shuffle / repeat indicators
    fill_rect(img, 246, 58, 14, 11, image::Rgba([55, 55, 95, 255]));
    draw_label(img, 248, 59, "S", label);
    fill_rect(img, 260, 58, 14, 11, image::Rgba([55, 55, 95, 255]));
    draw_label(img, 262, 59, "R", label);

    // Seek bar track
    fill_rect(img, ml::SEEK_X as u32, ml::SEEK_Y as u32, ml::SEEK_W as u32, ml::SEEK_H as u32, image::Rgba([25, 25, 45, 255]));

    // Transport buttons — fit within 275px width
    for (i, text) in ["|<<", ">", "||", "[]", ">>|"].iter().enumerate() {
        let x = ml::TRANSPORT_X[i] as u32;
        fill_rect(img, x, ml::TRANSPORT_Y as u32, ml::TRANSPORT_W as u32, ml::TRANSPORT_H as u32, btn);
        fill_rect(img, x + 1, ml::TRANSPORT_Y as u32 + 1, ml::TRANSPORT_W as u32 - 2, 2, btn_hi);
        draw_label(img, x + 3, ml::TRANSPORT_Y as u32 + 5, text, label);
    }
}

fn draw_builtin_playlist_chrome(img: &mut RgbaImage) {
    use crate::hit_test::playlist_layout as pl;
    fill_rect(img, pl::LIST_X as u32, pl::LIST_Y as u32, pl::LIST_W as u32, pl::SCROLLBAR_H as u32, image::Rgba([18, 18, 38, 255]));
    fill_rect(img, pl::SCROLLBAR_X as u32, pl::SCROLLBAR_Y as u32, pl::SCROLLBAR_W as u32, pl::SCROLLBAR_H as u32, image::Rgba([30, 30, 55, 255]));

    let btn = image::Rgba([60, 90, 150, 255]);
    let label = image::Rgba([140, 160, 210, 255]);
    fill_rect(img, 8, 182, 118, 16, btn);
    draw_label(img, 14, 185, "+ ADD FILES", label);
    fill_rect(img, 134, 182, 118, 16, btn);
    draw_label(img, 138, 185, "+ ADD FOLDER", label);
}

fn draw_label(img: &mut RgbaImage, x: u32, y: u32, text: &str, color: image::Rgba<u8>) {
    draw_text(img, x, y, text, color, 1);
}
