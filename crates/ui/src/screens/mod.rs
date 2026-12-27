//! One folder per screen (`docs/rules/ui.md`). Each has `State`, `Message`,
//! `update` and `view`; `app.rs` holds one of each.

pub use ui_extras::extras;
pub use ui_screens_misc::{app_lock, auth, call, dialogs, misc, search, server_info};
pub use ui_screens_nav::{right_panel, room_list, shell, spaces, tab_strip};
pub use ui_screens_room::composer;
pub use ui_screens_room::message_dialogs;
pub use ui_screens_room::room;
pub use ui_screens_room::thread;
pub use ui_screens_settings::room_settings;
pub use ui_screens_settings::user_settings;
pub use ui_screens_settings::verification;
