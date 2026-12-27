//! Gallery pages for screens (W6): register each page in [`all`].
//!
//! One `mod` line and one entry in [`all`] per screen; each task edits only its own lines.

use crate::registry::Page;

pub mod app;
pub mod app_lock;
pub mod auth;
pub mod composer;
pub mod create_room;
pub mod devtools_dialog;
pub mod edit_history_dialog;
pub mod explore_rooms;
pub mod export_chat_dialog;
pub mod feedback_dialog;
pub mod invite_dialog;
pub mod message_dialogs;
pub mod quick_switcher;
pub mod rageshake_dialog;
pub mod right_panel;
pub mod right_panel_polls;
pub mod room;
pub mod room_actions;
pub mod room_decorations;
pub mod room_list;
pub mod room_preview;
pub mod room_settings;
pub mod room_tiles;
pub mod schedule_dialog;
pub mod scheduled_list_dialog;
pub mod search;
pub mod share_location_dialog;
pub mod share_room_dialog;
pub mod shell;
pub mod sign_out_dialog;
pub mod spaces;
pub mod start_dm;
pub mod tab_strip;
pub mod thread;
pub mod user_settings;
pub mod verification;

/// Every screens page, in display order.
pub fn all() -> Vec<Page> {
    vec![
        auth::page(),
        app_lock::page(),
        shell::page(),
        app::page(),
        room_list::page(),
        quick_switcher::page(),
        create_room::page(),
        start_dm::page(),
        invite_dialog::page(),
        explore_rooms::page(),
        room_preview::page(),
        room::page(),
        room_tiles::page(),
        room_decorations::page(),
        right_panel::page(),
        right_panel_polls::page(),
        room_actions::page(),
        message_dialogs::page(),
        share_location_dialog::page(),
        share_room_dialog::page(),
        export_chat_dialog::page(),
        schedule_dialog::page(),
        scheduled_list_dialog::page(),
        rageshake_dialog::page(),
        feedback_dialog::page(),
        sign_out_dialog::page(),
        devtools_dialog::page(),
        edit_history_dialog::page(),
        search::page(),
        composer::page(),
        verification::page(),
        thread::page(),
        spaces::page(),
        room_settings::page(),
        user_settings::page(),
        tab_strip::page(),
    ]
}
