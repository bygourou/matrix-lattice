//! Calls area (W8). The handler only dispatches; features live in sibling files.

pub mod error;
#[allow(dead_code)] // used by 8.1b
pub(crate) mod focus;
#[allow(dead_code)] // used by 8.1b
pub(crate) mod membership;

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
