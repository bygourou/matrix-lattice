//! Matrix logic behind the [`api`] contract. No UI dependencies; OS access only
//! through the [`ports`] traits (`platform` implements them, `app` injects them).

pub mod api;
pub mod ports;
pub mod test_util;
