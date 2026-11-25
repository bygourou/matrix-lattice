//! Calls area (W8). The handler only dispatches; features live in sibling files.

pub mod error;
/// The LiveKit focus of a call: the service URL the homeserver advertises, and the JWT grant.
pub mod focus;
/// MatrixRTC membership of a room call: the state events that say a device is in it.
pub mod membership;

pub use error::CallsError;

use crate::api::{CallsCmd, CallsEvt, Event};
use crate::ctx::{AreaHandler, CoreCtx};

/// Handles [`CallsCmd`].
#[derive(Debug, Default)]
pub struct CallsHandler;

impl AreaHandler for CallsHandler {
    type Cmd = CallsCmd;

    async fn handle(&self, cmd: CallsCmd, ctx: &CoreCtx) {
        match cmd {
            CallsCmd::Ping { request } => ctx.emit(Event::Calls(CallsEvt::Pong { request })),
        }
    }
}
