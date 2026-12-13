//! RustAMP UI.

pub mod app;
pub mod dialog;
pub mod dock;
pub mod media;
pub mod dj_view;
pub mod track_info;
pub mod lyrics_view;
pub mod tools_panel;
mod reveal;
pub mod licenses;
#[cfg(target_os = "linux")]
mod x11_group;
pub mod windows;

pub use app::{run, RustampApp, UiAction};
