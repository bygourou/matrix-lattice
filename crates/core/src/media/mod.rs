//! Media area (W3). The handler only dispatches; features live in sibling files.

use crate::api::{Event, MediaCmd, MediaEvt};
use crate::ctx::{AreaHandler, CoreCtx};

/// Handles [`MediaCmd`].
#[derive(Debug, Default)]
pub struct MediaHandler;

impl AreaHandler for MediaHandler {
    type Cmd = MediaCmd;

    async fn handle(&self, cmd: MediaCmd, ctx: &CoreCtx) {
        match cmd {
            MediaCmd::Ping { request } => ctx.emit(Event::Media(MediaEvt::Pong { request })),
            // Stub until task 3.6.
            MediaCmd::Fetch { .. } | MediaCmd::DecodeBlurhash { .. } => {}
        }
    }
}
