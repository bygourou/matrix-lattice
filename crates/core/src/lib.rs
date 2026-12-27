//! Matrix logic behind the [`api`] contract. No UI dependencies; OS access only
//! through the [`ports`] traits (`platform` implements them, `app` injects them).
//!
//! [`Core::start`] runs the dispatch loop, which routes each command area to its
//! [`AreaHandler`](ctx::AreaHandler) in `<area>/mod.rs`.

// matrix-sdk-ui's `Timeline::send` future overflows the default `Send` check depth.
#![recursion_limit = "256"]

pub use core_api as api;
pub mod ctx;
pub mod lists;
pub mod ports;
mod runtime;
pub mod shared;
pub mod test_util;

pub mod calls;
pub mod crypto;
mod event_cache_ext;
pub mod extras;
pub mod media;
pub mod rooms;
pub mod scheduled;
pub mod search;
pub mod session;
pub mod settings;
pub mod timeline;
mod turns;

pub use runtime::{Core, CoreShutdown};
