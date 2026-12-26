//! Room, composer, thread and message dialog screens.
//!
//! The screens never talk to the core. `update` queues [`core_api::Command`]s, the app sends
//! what the state's outbox returns, and the core's answers come back to `on_event`. `ui`
//! re-exports these modules as `ui::screens::{room, composer, message_dialogs, thread}`.

pub mod composer;
pub mod message_dialogs;
pub mod room;
pub mod thread;

pub mod screens {
    pub use crate::{composer, message_dialogs, room, thread};
    pub use ui_extras::extras;
}

pub(crate) use ui_kit::{
    display_prefs, host, i18n, image_edit, message_ref, model, permalink, t, theme, widgets,
};
