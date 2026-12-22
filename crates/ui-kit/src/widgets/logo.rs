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
