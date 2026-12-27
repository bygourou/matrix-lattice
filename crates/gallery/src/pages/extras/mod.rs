//! Gallery pages for extras (W10): register each page in [`all`].

pub mod autocorrect;
pub mod blur_media;
pub mod code_previews;
pub mod custom_commands;
pub mod fake_core;
pub mod features;
pub mod gif_picker;
pub mod hidden_rooms;
pub mod image_editor;
pub mod message_logger;
pub mod message_reminders;
pub mod notification_sounds;
pub mod pinned_rooms;
pub mod playback_speed;
pub mod room_folders;
pub mod saved_messages;
pub mod sections;
pub mod split_long_messages;
pub mod status;
pub mod subscriptions;
pub mod text_replace;
pub mod themes;
pub mod translate;

use crate::registry::Page;

/// Every extras page, in display order. A new page goes at the end.
pub fn all() -> Vec<Page> {
    vec![
        autocorrect::page(),
        blur_media::page(),
        code_previews::page(),
        custom_commands::page(),
        features::page(),
        gif_picker::page(),
        hidden_rooms::page(),
        message_logger::page(),
        pinned_rooms::page(),
        saved_messages::page(),
        sections::page(),
        split_long_messages::page(),
        status::page(),
        subscriptions::page(),
        text_replace::page(),
        themes::page(),
        playback_speed::page(),
        notification_sounds::page(),
        message_reminders::page(),
        translate::page(),
        image_editor::page(),
        room_folders::page(),
    ]
}
