//! End-to-end tests (W9.3): real cores against the local Synapse + MAS of `testing/`.
//! Ignored by default; run them with `tools/e2e [filter]`, which starts the stack and
//! registers fresh users for the run.

#![allow(clippy::unwrap_used, clippy::expect_used)]
// Spawning `Client::sync` (calls spike) needs the same depth as core (lib.rs).
#![recursion_limit = "256"]

#[cfg(feature = "calls")]
mod calls;
mod harness;
mod login;
mod messaging;
mod perf;
mod recovery;
mod rooms;
mod verification;
