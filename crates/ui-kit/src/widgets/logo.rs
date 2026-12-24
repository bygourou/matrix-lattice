//! The app logo (the 128 px icon of `assets/brand`), shown by the auth card and the room home.
//! The image is decoded once and shared: iced keeps its texture by the handle's id.

use std::sync::LazyLock;

use iced::widget::image::Handle;

/// The app icon, as compiled in.
const LOGO: &[u8] = include_bytes!("../../assets/brand/logo.png");

/// The logo, built once.
static LOGO_HANDLE: LazyLock<Handle> = LazyLock::new(|| Handle::from_bytes(LOGO));

/// The handle of the logo, for an `image` widget.
pub fn handle() -> Handle {
    LOGO_HANDLE.clone()
}

/// The logo as a window icon (taskbar, dock, title bar), decoded from the compiled-in PNG, so an
/// uninstalled binary has it too. `None` (logged) if it cannot be decoded.
pub fn window_icon() -> Option<iced::window::Icon> {
    let decoded = match image::load_from_memory_with_format(LOGO, image::ImageFormat::Png) {
        Ok(decoded) => decoded.into_rgba8(),
        Err(error) => {
            tracing::warn!(%error, "cannot decode the window icon");
            return None;
        }
    };
    let (width, height) = decoded.dimensions();
    iced::window::icon::from_rgba(decoded.into_raw(), width, height)
        .map_err(|error| tracing::warn!(%error, "bad window icon"))
        .ok()
}
