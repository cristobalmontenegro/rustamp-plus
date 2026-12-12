//! X11: marca cada panel (EQ, playlist, ajustes…) como transitorio de la
//! ventana principal (`WM_TRANSIENT_FOR`). El gestor de ventanas los mantiene
//! encima de ella y los trae al frente juntos al volver a la app, como en
//! reproductores clásicos. En Wayland no hace nada.

use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

fn x11_id(window: &Window) -> Option<u32> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Xlib(h) => Some(h.window as u32),
        RawWindowHandle::Xcb(h) => Some(h.window.get()),
        _ => None,
    }
}

pub fn set_transient_for(panel: &Window, main: &Window) {
    let (Some(panel), Some(main)) = (x11_id(panel), x11_id(main)) else {
        tracing::debug!(target: "rustamp_ui", "sin ids X11 para WM_TRANSIENT_FOR");
        return;
    };
    tracing::debug!(target: "rustamp_ui", panel, main, "WM_TRANSIENT_FOR");
    if let Err(e) = set(panel, main) {
        tracing::warn!(target: "rustamp_ui", error = %e, "WM_TRANSIENT_FOR no aplicado");
    }
}

fn set(panel: u32, main: u32) -> Result<(), Box<dyn std::error::Error>> {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{AtomEnum, PropMode};
    use x11rb::wrapper::ConnectionExt as _;
    let (conn, _) = x11rb::connect(None)?;
    conn.change_property32(
        PropMode::REPLACE,
        panel,
        AtomEnum::WM_TRANSIENT_FOR,
        AtomEnum::WINDOW,
        &[main],
    )?
    .check()?;
    conn.flush()?;
    Ok(())
}
