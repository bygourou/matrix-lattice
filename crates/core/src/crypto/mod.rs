//! Crypto area (W4). The handler only dispatches; features live in sibling files.

mod backup;
mod dehydration;
mod error;
mod identity_reset;
mod keys;
mod members;
mod qr;
mod recovery;
mod restore;
mod sas;
mod settings;
mod status;
#[cfg(test)]
mod test_support;
mod trust;
mod utd;
mod verification;
mod wake;

pub use backup::encryption_settings;
pub(crate) use backup::{Downloads, request_utd};
pub(crate) use dehydration::on_device_setting;
pub use error::CryptoError;
pub use settings::{SharingSettings, sharing_settings};
pub use trust::shield_to_vm;
pub use utd::{UtdHook, classify as classify_utd};

use crate::api::{CryptoCmd, CryptoEvt, Event};
use crate::ctx::{AreaHandler, CoreCtx};

/// Handles [`CryptoCmd`].
#[derive(Debug, Default)]
pub struct CryptoHandler {
    resets: identity_reset::Pending,
    flows: verification::Flows,
    status: status::Nudge,
}

impl AreaHandler for CryptoHandler {
    type Cmd = CryptoCmd;

    fn start(&self, ctx: &CoreCtx) {
        backup::start_downloads(ctx);
    }

    async fn handle(&self, cmd: CryptoCmd, ctx: &CoreCtx) {
        match cmd {
            CryptoCmd::Ping { request } => ctx.emit(Event::Crypto(CryptoEvt::Pong { request })),
            CryptoCmd::WatchStatus => status::watch(ctx, &self.status).await,
            CryptoCmd::WatchBackupProgress => backup::watch_progress(ctx).await,
            CryptoCmd::DownloadRoomKey {
                request,
                room,
                session_id,
            } => backup::download_room_key(request, room, session_id, ctx).await,
            CryptoCmd::EnableRecovery {
                request,
                passphrase,
            } => recovery::enable(request, passphrase, &self.status, ctx).await,
            CryptoCmd::ChangeRecoveryKey {
                request,
                passphrase,
            } => recovery::change_key(request, passphrase, &self.status, ctx).await,
            CryptoCmd::DisableRecovery { request } => recovery::disable(request, ctx).await,
            CryptoCmd::RecoverWithKey { request, key } => {
                restore::recover(request, key, &self.status, ctx).await;
            }
            CryptoCmd::ResetIdentity { request } => {
                identity_reset::start(request, &self.resets, &self.status, ctx).await;
            }
            CryptoCmd::ResetIdentityPassword { request, password } => {
                identity_reset::password(request, password, &self.resets, &self.status, ctx).await;
            }
            CryptoCmd::CancelIdentityReset { request } => {
                identity_reset::cancel(request, &self.resets, ctx).await;
            }
            CryptoCmd::WatchVerification => verification::watch(&self.flows, ctx).await,
            CryptoCmd::RequestVerification {
                request,
                user,
                device,
            } => {
                verification::request(request, user, device, &self.flows, ctx).await;
            }
            CryptoCmd::AcceptVerification { flow } => verification::accept(flow, ctx).await,
            CryptoCmd::CancelVerification { flow } => verification::cancel(flow, ctx).await,
            CryptoCmd::StartSas { flow } => sas::start(flow, ctx).await,
            CryptoCmd::AcceptSas { flow } => sas::accept(flow, ctx).await,
            CryptoCmd::ConfirmSas { flow } => sas::confirm(flow, ctx).await,
            CryptoCmd::SasMismatch { flow } => sas::mismatch(flow, ctx).await,
            CryptoCmd::GetUserIdentity { request, user } => trust::get(request, user, ctx).await,
            CryptoCmd::PinIdentity { request, user } => trust::pin(request, user, ctx).await,
            CryptoCmd::WithdrawVerification { request, user } => {
                trust::withdraw(request, user, ctx).await;
            }
            CryptoCmd::ExportRoomKeys {
                request,
                path,
                passphrase,
            } => keys::export(request, path, passphrase, ctx).await,
            CryptoCmd::ImportRoomKeys {
                request,
                path,
                passphrase,
            } => keys::import(request, path, passphrase, ctx).await,
            CryptoCmd::GetRoomIdentities { request, room } => {
                members::room_identities(request, room, ctx).await;
            }
            CryptoCmd::ShowQr { flow } => qr::show(flow, ctx).await,
            CryptoCmd::ScanQrBytes { flow, data } => qr::scan_bytes(flow, data, ctx).await,
            CryptoCmd::ScanQrImage { flow, path } => qr::scan_image(flow, path, ctx).await,
            CryptoCmd::ConfirmQr { flow } => qr::confirm(flow, ctx).await,
        }
    }
}
