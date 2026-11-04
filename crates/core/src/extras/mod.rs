//! Extras area (W10). The handler only dispatches; features live in sibling files.

use crate::api::{Event, ExtrasCmd, ExtrasEvt};
use crate::ctx::{AreaHandler, CoreCtx};

/// Handles [`ExtrasCmd`].
#[derive(Debug, Default)]
pub struct ExtrasHandler;

impl AreaHandler for ExtrasHandler {
    type Cmd = ExtrasCmd;

    async fn handle(&self, cmd: ExtrasCmd, ctx: &CoreCtx) {
        match cmd {
            ExtrasCmd::Ping { request } => ctx.emit(Event::Extras(ExtrasEvt::Pong { request })),
        }
    }
}
