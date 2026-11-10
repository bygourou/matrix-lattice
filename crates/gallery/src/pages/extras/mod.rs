//! Gallery pages for extras (W10): register each page in [`all`].

pub mod features;

use crate::registry::Page;

/// Every extras page, in display order.
pub fn all() -> Vec<Page> {
    vec![features::page()]
}
