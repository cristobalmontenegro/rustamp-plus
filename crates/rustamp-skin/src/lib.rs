//! Skin loader, theme system, and UI rendering helpers.

pub mod app_icon;
pub mod debug_stats;
pub mod font;
pub mod hit_test;
pub mod icons;
pub mod loader;
pub mod modal;
pub mod region;
pub mod render;
pub mod theme;
pub mod tooltip;
pub mod themes;
pub mod ui_font;

pub use app_icon::{app_icon_rgba, APP_ICON_PNG};

pub use debug_stats::{rgba_stats, softbuffer_bg_pixel, softbuffer_stats, RgbaStats, SoftBufferStats};
/// Classic WSZ title-bar painter (legacy bitmap glyphs).
pub use font::draw_title_bar;
pub use hit_test::{
    eq_db_from_y, hit_test_eq, hit_test_main, hit_test_playlist, hit_test_window, seek_ratio_from_x,
    slider_ratio_from_x, HitRegion, SkinButton, WindowKind,
};
pub use hit_test::{eq_layout, main_layout, playlist_layout};
pub use loader::{ClassicSkin, SkinAsset};
pub use region::SkinRegion;
pub use tooltip::tooltip_for;
pub use render::{
    blit_rgba, draw_spectrum, resize_to_exact, rgba_to_softbuffer_pixels, scale_bitmap, RgbaImage,
    SKIN_BG,
};
pub use modal::{ModalStyle, ThemeTypography};
pub use theme::{
    create_theme, create_theme_from_config, PlaylistRowView, Theme, ThemeContext, ThemeId,
};
/// Single font API for modern UI (windows, settings, playlist overlays/modals).
/// Pass the active theme's [`UiTypeface`] — do not call [`font`] from app/theme code.
pub use ui_font::{
    char_width, char_width_default, draw_text, draw_text_caption, draw_text_clipped, truncate_text,
    TextSize, UiTypeface,
};
