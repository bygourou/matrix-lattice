//! One folder per screen (`docs/rules/ui.md`). Each has `State`, `Message`,
//! `update` and `view`; `app.rs` holds one of each.

pub mod auth;
pub mod call;
pub mod composer;
pub mod dialogs;
pub use ui_extras::extras;
pub mod message_dialogs;
pub mod misc;
pub mod right_panel;
pub mod room;
pub mod room_list;
pub use ui_screens_settings::room_settings;
pub mod search;
pub mod server_info;
pub mod shell;
pub mod spaces;
pub mod thread;
pub use ui_screens_settings::user_settings;
pub use ui_screens_settings::verification;
