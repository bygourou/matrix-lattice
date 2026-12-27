//! Dialogs, auth, call, search, server info and misc screens.
//!
//! `ui` re-exports these modules under `ui::screens::{auth, call, dialogs, misc, search,
//! server_info}`.

pub mod app_lock;
pub mod auth;
pub mod call;
pub mod dialogs;
pub mod misc;
pub mod search;
pub mod server_info;

pub(crate) use ui_kit::{display_prefs, model, permalink, t, theme, widgets};

pub mod screens {
    pub use crate::{app_lock, auth, call, dialogs, misc, search, server_info};
    pub use ui_extras::extras;
}
