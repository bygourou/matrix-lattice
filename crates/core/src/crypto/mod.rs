//! Crypto area (W4). The handler only dispatches; features live in sibling files.

use crate::api::{CryptoCmd, CryptoEvt, Event};
use crate::ctx::{AreaHandler, CoreCtx};

/// Handles [`CryptoCmd`].
#[derive(Debug, Default)]
pub struct CryptoHandler;

impl AreaHandler for CryptoHandler {
    type Cmd = CryptoCmd;

    async fn handle(&self, cmd: CryptoCmd, ctx: &CoreCtx) {
        match cmd {
            CryptoCmd::Ping { request } => ctx.emit(Event::Crypto(CryptoEvt::Pong { request })),
        }
    }
}
