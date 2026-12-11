//! Application icon (window, tray, branding).
//!
//! Source: `assets/icons/app-icon.png` — CDJ-style waveform glyph on a dark circle.

/// Embedded app icon PNG bytes (RGBA circle on transparent).
pub const APP_ICON_PNG: &[u8] = include_bytes!("../assets/icons/app-icon.png");

/// Decode the app icon to raw RGBA8 (`width * height * 4` bytes).
pub fn app_icon_rgba() -> Result<(Vec<u8>, u32, u32), String> {
    // 128 px basta para barra de tareas y Alt+Tab; el PNG original (512 px)
    // pesa 1 MB como propiedad _NET_WM_ICON y X11 la rechazaba (quedaba vacía).
    let img = image::load_from_memory(APP_ICON_PNG)
        .map_err(|e| format!("decode app icon: {e}"))?
        .resize_exact(128, 128, image::imageops::FilterType::Lanczos3)
        .to_rgba8();
    let (w, h) = img.dimensions();
    Ok((img.into_raw(), w, h))
}
