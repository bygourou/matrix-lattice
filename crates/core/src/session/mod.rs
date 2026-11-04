//! Session area (W1). The handler only dispatches; features live in sibling files.

use crate::api::{Event, SessionCmd, SessionEvt};
use crate::ctx::{AreaHandler, CoreCtx};

/// Handles [`SessionCmd`].
#[derive(Debug, Default)]
pub struct SessionHandler;

impl AreaHandler for SessionHandler {
    type Cmd = SessionCmd;

    async fn handle(&self, cmd: SessionCmd, ctx: &CoreCtx) {
        match cmd {
            SessionCmd::Ping { request } => ctx.emit(Event::Session(SessionEvt::Pong { request })),
        }
    }
}
