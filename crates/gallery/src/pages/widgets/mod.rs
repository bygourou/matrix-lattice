//! Gallery pages for widgets (W5): register each page in [`all`].

use crate::registry::Page;

pub mod audio_tile;
pub mod autocomplete;
pub mod avatar_buttons;
pub mod composer;
pub mod display_basics;
pub mod emoji;
pub mod emoji_picker;
pub mod error_text;
pub mod i18n;
pub mod inputs;
pub mod lightbox;
pub mod media;
pub mod overlays_dialogs;
pub mod overlays_menu;
pub mod rich_text;
pub mod time;
pub mod video_controls;
pub mod video_view;
pub mod virtual_list;
pub mod voice_tile;

/// Every widgets page, in display order.
pub fn all() -> Vec<Page> {
    vec![
        virtual_list::page(),
        emoji::page(),
        emoji_picker::page(),
        avatar_buttons::page(),
        display_basics::page(),
        error_text::page(),
        inputs::page(),
        media::page(),
        voice_tile::page(),
        audio_tile::page(),
        video_controls::page(),
        lightbox::page(),
        video_view::page(),
        overlays_dialogs::page(),
        overlays_menu::page(),
        rich_text::page(),
        time::page(),
        composer::page(),
        autocomplete::page(),
        i18n::page(),
    ]
}
#[cfg(test)]
mod virtual_list_perf;
