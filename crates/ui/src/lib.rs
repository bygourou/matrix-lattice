//! iced screens and widgets. Talks to the core only through `lattice_core::api`
//! (never matrix-sdk): `Command`s out, `Event`s and list streams in.

pub mod app;
pub mod display_prefs;
#[cfg(feature = "drive")]
pub mod drive;
pub mod extensions;
pub mod host;
pub mod i18n;
pub mod keymap;
pub mod message_ref;
pub mod permalink;
pub mod presence;
pub mod screens;
pub mod theme;
pub mod widgets;

pub use app::run;
