//! Shared UI building blocks: theme, i18n (`t!`), widgets, host, keymap, permalink,
//! message_ref and display_prefs. Talks to the core only through `core_api` (never
//! matrix-sdk); `ui` re-exports these modules at their old paths.

pub mod display_prefs;
pub mod host;
pub mod i18n;
pub mod keymap;
pub mod message_ref;
pub mod permalink;
pub mod theme;
pub mod widgets;
