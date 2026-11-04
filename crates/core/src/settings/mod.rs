//! Settings area (W7). The handler only dispatches; features live in sibling files.

use crate::api::{Event, SettingsCmd, SettingsEvt};
use crate::ctx::{AreaHandler, CoreCtx};

/// Handles [`SettingsCmd`].
#[derive(Debug, Default)]
pub struct SettingsHandler;

impl AreaHandler for SettingsHandler {
    type Cmd = SettingsCmd;

    async fn handle(&self, cmd: SettingsCmd, ctx: &CoreCtx) {
        match cmd {
            SettingsCmd::Ping { request } => {
                ctx.emit(Event::Settings(SettingsEvt::Pong { request }))
            }
        }
    }
}
