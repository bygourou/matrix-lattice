//! Timeline area (W3). The handler only dispatches; features live in sibling files.

use crate::api::{Event, TimelineCmd, TimelineEvt};
use crate::ctx::{AreaHandler, CoreCtx};

/// Handles [`TimelineCmd`].
#[derive(Debug, Default)]
pub struct TimelineHandler;

impl AreaHandler for TimelineHandler {
    type Cmd = TimelineCmd;

    async fn handle(&self, cmd: TimelineCmd, ctx: &CoreCtx) {
        match cmd {
            TimelineCmd::Ping { request } => {
                ctx.emit(Event::Timeline(TimelineEvt::Pong { request }))
            }
        }
    }
}
