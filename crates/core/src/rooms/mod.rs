//! Rooms area (W2). The handler only dispatches; features live in sibling files.

use crate::api::{Event, RoomsCmd, RoomsEvt};
use crate::ctx::{AreaHandler, CoreCtx};

/// Handles [`RoomsCmd`].
#[derive(Debug, Default)]
pub struct RoomsHandler;

impl AreaHandler for RoomsHandler {
    type Cmd = RoomsCmd;

    async fn handle(&self, cmd: RoomsCmd, ctx: &CoreCtx) {
        match cmd {
            RoomsCmd::Ping { request } => ctx.emit(Event::Rooms(RoomsEvt::Pong { request })),
        }
    }
}
