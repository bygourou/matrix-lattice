//! OS integration behind the `core` ports. The only crate with `#[cfg(target_os)]`
//! and `unsafe`.

pub mod logging;
pub mod open;
pub mod paths;
pub mod secrets;
