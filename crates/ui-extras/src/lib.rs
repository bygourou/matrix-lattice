//! Native mods (W10): the Extensions tab of user settings and the extras dialog.
//!
//! The screen never talks to the core. `update` and the events queue `Command`s, the app
//! sends what [`extras::State::take_outbox`] returns, and the core's answers come back to
//! [`extras::State::on_event`]. `ui` re-exports this module as `ui::screens::extras`.

pub mod extras;

pub(crate) use ui_kit::{i18n, image_edit, t, theme, widgets};
