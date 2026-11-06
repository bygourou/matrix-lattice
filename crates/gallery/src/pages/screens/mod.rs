//! Gallery pages for screens (W6): register each page in [`all`].
//!
//! One `mod` line and one `pages.push` line per screen; each task edits only its own lines.

use crate::registry::Page;

pub mod auth;
pub mod room_list;
pub mod shell;

/// Every screens page, in display order.
pub fn all() -> Vec<Page> {
    vec![auth::page(), shell::page(), room_list::page()]
}
