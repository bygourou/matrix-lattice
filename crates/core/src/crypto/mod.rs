//! Crypto area (W4). The handler only dispatches; features live in sibling files.

mod backup;
mod error;
mod recovery;
mod restore;
mod status;
mod utd;

pub use backup::encryption_settings;
pub use error::CryptoError;
pub use utd::{UtdHook, classify as classify_utd};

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
            CryptoCmd::WatchStatus => status::watch(ctx).await,
            CryptoCmd::WatchBackupProgress => backup::watch_progress(ctx).await,
            CryptoCmd::DownloadRoomKey {
                request,
                room,
                session_id,
            } => backup::download_room_key(request, room, session_id, ctx).await,
            CryptoCmd::EnableRecovery {
                request,
                passphrase,
            } => recovery::enable(request, passphrase, ctx).await,
            CryptoCmd::ChangeRecoveryKey {
                request,
                passphrase,
            } => recovery::change_key(request, passphrase, ctx).await,
            CryptoCmd::DisableRecovery { request } => recovery::disable(request, ctx).await,
            CryptoCmd::RecoverWithKey { request, key } => restore::recover(request, key, ctx).await,
        }
    }
}
