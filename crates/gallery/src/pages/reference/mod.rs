//! Gallery pages of the reference slice (W5.1): the server-info screen, which later screens
//! copy. Fixtures are plain `core_api` data.

mod fixtures;
pub mod server_info;

use crate::registry::Page;

/// Every reference page, in display order.
pub fn all() -> Vec<Page> {
    vec![server_info::page()]
}
