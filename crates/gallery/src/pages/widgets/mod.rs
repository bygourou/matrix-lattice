//! Gallery pages for widgets (W5): register each page in [`all`].

use crate::registry::Page;

pub mod avatar_buttons;
pub mod display_basics;
pub mod emoji;
pub mod inputs;
pub mod virtual_list;

/// Every widgets page, in display order.
pub fn all() -> Vec<Page> {
    vec![
        virtual_list::page(),
        emoji::page(),
        avatar_buttons::page(),
        display_basics::page(),
        inputs::page(),
    ]
}
