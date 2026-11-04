//! Search area (W4). The handler only dispatches; features live in sibling files.

use crate::api::{Event, SearchCmd, SearchEvt};
use crate::ctx::{AreaHandler, CoreCtx};

/// Handles [`SearchCmd`].
#[derive(Debug, Default)]
pub struct SearchHandler;

impl AreaHandler for SearchHandler {
    type Cmd = SearchCmd;

    async fn handle(&self, cmd: SearchCmd, ctx: &CoreCtx) {
        match cmd {
            SearchCmd::Ping { request } => ctx.emit(Event::Search(SearchEvt::Pong { request })),
        }
    }
}
