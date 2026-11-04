//! Session area (W1). The handler only dispatches; features live in sibling files.

mod error;
mod login;
mod server_info;
mod store;

pub use error::SessionError;

use crate::api::{Event, SessionCmd, SessionEvt};
use crate::ctx::{AreaHandler, CoreCtx};

/// Handles [`SessionCmd`].
#[derive(Debug, Default)]
pub struct SessionHandler {
    /// Held across login and logout, so their session and account-index changes never interleave.
    lock: tokio::sync::Mutex<()>,
}

impl AreaHandler for SessionHandler {
    type Cmd = SessionCmd;

    async fn handle(&self, cmd: SessionCmd, ctx: &CoreCtx) {
        match cmd {
            SessionCmd::Ping { request } => ctx.emit(Event::Session(SessionEvt::Pong { request })),
            SessionCmd::FetchServerInfo { request, server } => {
                server_info::handle(request, server, ctx).await;
            }
            SessionCmd::LoginPassword {
                request,
                homeserver_url,
                username,
                password,
            } => {
                let _guard = self.lock.lock().await;
                login::login_password(request, homeserver_url, username, password, ctx).await;
            }
            SessionCmd::Logout { request } => {
                let _guard = self.lock.lock().await;
                login::logout(request, ctx).await;
            }
        }
    }
}
