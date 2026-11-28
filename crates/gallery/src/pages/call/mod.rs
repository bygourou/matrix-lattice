//! Gallery pages for call (W8): register each page in [`all`].

pub mod in_call;
pub mod incoming;
pub mod legacy;
pub mod lobby;

use crate::registry::Page;

/// Every call page, in display order.
pub fn all() -> Vec<Page> {
    vec![
        in_call::page(),
        lobby::page(),
        incoming::page(),
        legacy::page(),
    ]
}
