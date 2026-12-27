//! Spaces, room list, right panel and shell screens.
//!
//! The screens never talk to the core directly. `update` and `on_event` queue `Command`s, the
//! app sends what each `State::take_outbox` returns, and the core's answers come back to
//! `State::on_event`. `ui` re-exports these modules as `ui::screens::{spaces, room_list,
//! right_panel, shell}`.

pub mod right_panel;
pub mod room_list;
pub mod shell;
pub mod spaces;
pub mod tab_strip;

pub mod screens {
    pub use crate::{right_panel, room_list, shell, spaces, tab_strip};
    pub use ui_extras::extras;
    pub use ui_screens_settings::user_settings;
}

pub(crate) use ui_kit::{keymap, model, t, theme, widgets};
