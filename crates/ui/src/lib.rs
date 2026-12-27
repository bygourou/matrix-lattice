//! iced screens and widgets. Talks to the core only through `core_api`
//! (never matrix-sdk): `Command`s out, `Event`s and list streams in.

pub mod app;
#[cfg(feature = "drive")]
pub mod drive;
pub mod extensions;
pub mod presence;
pub mod screens;

pub use app::run;
pub use ui_kit::{
    display_prefs, host, i18n, image_edit, keymap, message_ref, model, permalink, t, theme, widgets,
};
