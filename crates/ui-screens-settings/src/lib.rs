//! Settings and verification screens: user settings, room settings and device verification.
//!
//! The screens never talk to the core directly. `update` and `on_event` queue `Command`s, the
//! app sends what each `State::take_outbox` returns, and the core's answers come back to
//! `State::on_event`. `ui` re-exports these modules as `ui::screens::{user_settings, room_settings,
//! verification}`.

pub mod room_settings;
pub mod user_settings;
pub mod verification;

pub(crate) use ui_kit::{display_prefs, host, i18n, keymap, model, t, theme, widgets};

pub mod screens {
    pub use crate::{room_settings, user_settings, verification};
    pub use ui_extras::extras;
}
