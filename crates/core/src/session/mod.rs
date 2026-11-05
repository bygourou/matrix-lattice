//! Session area (W1). The handler only dispatches; features live in sibling files.

mod error;
mod login;
mod server_info;
mod store;

pub use error::SessionError;
/// Finishes the erases a previous logout could not do. Call before any store is opened.
pub use store::erase_pending;

use crate::api::{Area, ErrorKind, Event, SessionCmd, SessionEvt};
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
            // Temporary: replaced by the features of tasks 1.3 to 1.5.
            SessionCmd::ReauthPassword { request, .. }
            | SessionCmd::RestoreSession { request }
            | SessionCmd::LoginSso { request, .. }
            | SessionCmd::LoginOidc { request, .. } => ctx.error(
                Area::Session,
                Some(request),
                ErrorKind::Other("not implemented".to_owned()),
            ),
            // No RequestId, so no answer is owed.
            SessionCmd::CancelLogin { .. } => {}
        }
    }
}
