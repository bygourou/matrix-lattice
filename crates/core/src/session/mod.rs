//! Session area (W1). The handler only dispatches; features live in sibling files.

mod error;
mod login;
mod restore;
mod server_info;
mod store;

pub use error::SessionError;
/// Finishes the erases a previous logout could not do. Call before any store is opened.
pub use store::erase_pending;

use std::sync::Arc;

use crate::api::{Area, ErrorKind, Event, SessionCmd, SessionEvt};
use crate::ctx::{AreaHandler, CoreCtx};

/// The session lock: held by every command that changes the session, and by the session watcher
/// for each change it applies, so those changes never interleave.
pub(super) type SessionLock = Arc<tokio::sync::Mutex<()>>;

/// Handles [`SessionCmd`].
#[derive(Debug, Default)]
pub struct SessionHandler {
    /// Held across login, logout, restore and re-authentication, and shared with the watcher.
    lock: SessionLock,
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
                login::login_password(request, homeserver_url, username, password, ctx, &self.lock)
                    .await;
            }
            SessionCmd::Logout { request } => {
                let _guard = self.lock.lock().await;
                login::logout(request, ctx).await;
            }
            SessionCmd::RestoreSession { request } => {
                let _guard = self.lock.lock().await;
                restore::restore(request, ctx, &self.lock).await;
            }
            SessionCmd::ReauthPassword { request, password } => {
                let _guard = self.lock.lock().await;
                restore::reauth(request, password, ctx, &self.lock).await;
            }
            // Temporary: replaced by the browser login flows (not part of this change).
            SessionCmd::LoginSso { request, .. } | SessionCmd::LoginOidc { request, .. } => ctx
                .error(
                    Area::Session,
                    Some(request),
                    ErrorKind::Other("not implemented".to_owned()),
                ),
            // No RequestId, so no answer is owed.
            SessionCmd::CancelLogin { .. } => {}
        }
    }
}
