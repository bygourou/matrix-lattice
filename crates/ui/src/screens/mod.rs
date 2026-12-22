//! One folder per screen (`docs/rules/ui.md`). Each has `State`, `Message`,
//! `update` and `view`; `app.rs` holds one of each.

pub mod auth;
pub mod call;
pub use ui_screens_room::composer;
pub mod dialogs;
pub use ui_extras::extras;
pub use ui_screens_room::message_dialogs;
pub mod misc;
pub mod right_panel;
pub use ui_screens_room::room;
pub mod room_list;
pub mod room_settings;
pub mod search;
pub mod server_info;
pub mod shell;
pub mod spaces;
pub use ui_screens_room::thread;
pub mod user_settings;
pub mod verification;
