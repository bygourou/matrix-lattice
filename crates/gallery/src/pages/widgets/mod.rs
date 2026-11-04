//! Gallery pages for widgets (W5): register each page in [`all`].

use crate::registry::Page;

pub mod emoji;
pub mod virtual_list;

/// Every widgets page, in display order.
pub fn all() -> Vec<Page> {
    vec![virtual_list::page(), emoji::page()]
}
