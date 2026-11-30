//! Rooms contract: room list, room state, membership, spaces (W2). Owned by one workstream; append-only.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{ErrorKind, EventId, MxcUri, RequestId, RoomId, UserId};

mod cmd;
mod evt;
mod spaces;
mod state;
mod summary;

pub use cmd::*;
pub use evt::*;
pub use spaces::*;
pub use state::*;
pub use summary::*;
