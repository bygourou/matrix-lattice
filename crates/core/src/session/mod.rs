//! Session area (W1). The handler only dispatches; features live in sibling files.

mod account;
mod browser_login;
pub(crate) mod capabilities;
mod devices;
mod error;
mod links;
mod login;
mod loopback;
mod oidc;
mod presence;
mod qr_grant;
mod qr_login;
mod register;
mod reset;
mod restore;
mod server_info;
mod sso;
mod store;
mod wipe;

pub use error::SessionError;
/// Finishes the erases a previous logout could not do. Call before any store is opened.
pub use store::erase_pending;
/// The user IDs of the saved accounts, from the index only (no keyring).
pub use store::saved_accounts;
pub(crate) use store::{account_dir, store_dir_name};
/// The erase of every account, for the forgotten passcode of the app lock.
pub use wipe::{ErasingLock, finish_erase_all, has_saved_session, request_erase_all};

use std::sync::Arc;

use crate::api::{Event, SessionCmd, SessionEvt};
use crate::ctx::{AreaHandler, CoreCtx};

use browser_login::PendingLogins;
use links::open_url;

/// The session lock: held by every command that changes the session, and by the session watcher
/// for each change it applies, so those changes never interleave.
pub(super) type SessionLock = Arc<tokio::sync::Mutex<()>>;

/// Handles [`SessionCmd`].
#[derive(Debug, Default)]
pub struct SessionHandler {
    /// Held across login, logout, restore and re-authentication, and shared with the watcher.
    /// A browser login holds it only at its start and at its install, never while waiting.
    lock: SessionLock,
    /// The browser logins waiting for the user, so `CancelLogin` can reach them.
    pending: PendingLogins,
    /// The check codes the QR logins of this device wait for, so `QrLoginCheckCode` can reach them.
    qr_checks: qr_login::CheckCodes,
    /// The QR grants of this device waiting for the user: the check codes of the generate flow and
    /// the approval, so `GrantQrCheckCode` and `GrantQrContinue` can reach them.
    qr_grants: qr_grant::Waiting,
    /// The password registration waiting for the user's answer to its next stage. Locked after
    /// `lock`, never the other way round.
    registration: tokio::sync::Mutex<Option<register::Pending>>,
    /// The password reset whose link was sent, waiting for the new password.
    reset: tokio::sync::Mutex<Option<reset::Pending>>,
}

impl AreaHandler for SessionHandler {
    type Cmd = SessionCmd;

    fn start(&self, ctx: &CoreCtx) {
        account::watch_own_profile(ctx);
    }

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
                // The grants hold a client of this session: they are cancelled before the erase.
                qr_grant::cancel_all(&self.qr_grants, &self.pending);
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
            SessionCmd::LoginSso {
                request,
                homeserver_url,
                provider_id,
            } => {
                sso::login_sso(
                    request,
                    homeserver_url,
                    provider_id,
                    ctx,
                    &self.lock,
                    &self.pending,
                    browser_login::LOGIN_TIMEOUT,
                )
                .await;
            }
            SessionCmd::LoginOidc {
                request,
                homeserver_url,
                sign_up,
            } => {
                oidc::login_oidc(
                    request,
                    homeserver_url,
                    sign_up,
                    ctx,
                    &self.lock,
                    &self.pending,
                    browser_login::LOGIN_TIMEOUT,
                )
                .await;
            }
            SessionCmd::LoginQrGenerate {
                request,
                homeserver_url,
            } => {
                qr_login::login_qr_generate(
                    request,
                    homeserver_url,
                    ctx,
                    &self.lock,
                    &self.pending,
                    &self.qr_checks,
                )
                .await;
            }
            SessionCmd::LoginQrScan {
                request,
                homeserver_url,
                qr,
            } => {
                qr_login::login_qr_scan(
                    request,
                    homeserver_url,
                    qr,
                    ctx,
                    &self.lock,
                    &self.pending,
                    &self.qr_checks,
                )
                .await;
            }
            SessionCmd::QrLoginCheckCode { login, code } => {
                qr_login::check_code(login, code, &self.qr_checks).await;
            }
            SessionCmd::GrantQrGenerate { request } => {
                qr_grant::grant_qr_generate(
                    request,
                    ctx,
                    &self.lock,
                    &self.pending,
                    &self.qr_grants,
                )
                .await;
            }
            SessionCmd::GrantQrScan { request, qr } => {
                qr_grant::grant_qr_scan(
                    request,
                    qr,
                    ctx,
                    &self.lock,
                    &self.pending,
                    &self.qr_grants,
                )
                .await;
            }
            SessionCmd::GrantQrCheckCode { login, code } => {
                qr_grant::check_code(login, code, &self.qr_grants).await;
            }
            SessionCmd::GrantQrContinue { login } => {
                qr_grant::continue_grant(login, &self.qr_grants).await;
            }
            SessionCmd::ReauthOidc { request } => {
                oidc::reauth_oidc(
                    request,
                    ctx,
                    &self.lock,
                    &self.pending,
                    browser_login::LOGIN_TIMEOUT,
                )
                .await;
            }
            SessionCmd::GetOwnProfile { request } => account::get_own_profile(request, ctx).await,
            SessionCmd::SetDisplayName { request, name } => {
                account::set_display_name(request, name, ctx).await;
            }
            SessionCmd::SetOwnAvatar { request, image } => {
                account::set_own_avatar(request, image, ctx).await;
            }
            SessionCmd::GetThreepids { request } => account::get_threepids(request, ctx).await,
            SessionCmd::AddEmail { request, email } => {
                account::add_email(request, email, ctx).await;
            }
            SessionCmd::ConfirmEmail {
                request,
                validation,
                password,
            } => account::confirm_email(request, validation, password, ctx).await,
            SessionCmd::RemoveThreepid { request, threepid } => {
                account::remove_threepid(request, threepid, ctx).await;
            }
            SessionCmd::ChangePassword {
                request,
                current,
                new,
            } => account::change_password(request, current, new, ctx).await,
            SessionCmd::DeactivateAccount {
                request,
                password,
                erase,
            } => {
                let _guard = self.lock.lock().await;
                account::deactivate(request, password, erase, ctx).await;
            }
            SessionCmd::Register {
                request,
                homeserver_url,
                username,
                password,
            } => {
                let _guard = self.lock.lock().await;
                let mut slot = self.registration.lock().await;
                register::start(
                    request,
                    homeserver_url,
                    username,
                    password,
                    ctx,
                    &self.lock,
                    &mut slot,
                )
                .await;
            }
            SessionCmd::RegisterContinue { request, auth } => {
                let _guard = self.lock.lock().await;
                let mut slot = self.registration.lock().await;
                register::continue_(request, auth, ctx, &self.lock, &mut slot).await;
            }
            SessionCmd::RegisterCancel => *self.registration.lock().await = None,
            SessionCmd::RequestPasswordReset {
                request,
                homeserver_url,
                email,
            } => {
                let mut slot = self.reset.lock().await;
                reset::request_link(request, homeserver_url, email, ctx, &mut slot).await;
            }
            SessionCmd::ResetPassword {
                request,
                new_password,
                logout_devices,
            } => {
                let mut slot = self.reset.lock().await;
                reset::set_password(request, new_password, logout_devices, ctx, &mut slot).await;
            }
            // No session lock: presence does not change the session.
            SessionCmd::SetPresence {
                request,
                state,
                status_msg,
            } => presence::set_presence(request, state, status_msg, ctx).await,
            SessionCmd::GetPresence { request, user } => {
                presence::get_presence(request, user, ctx).await;
            }
            SessionCmd::WatchPresence { users } => presence::watch(users, ctx),
            // No session lock: the device commands do not change this session.
            SessionCmd::GetDevices { request } => devices::get_devices(request, ctx).await,
            SessionCmd::RenameDevice {
                request,
                device,
                name,
            } => devices::rename_device(request, device, name, ctx).await,
            SessionCmd::SignOutDevices {
                request,
                devices,
                password,
            } => devices::sign_out_devices(request, devices, password, ctx).await,
            SessionCmd::OpenUrl { url } => open_url(&url, ctx),
            // No RequestId, so no answer is owed: the cancelled login answers LoginCancelled.
            // Cancelling a login that is not in flight does nothing.
            SessionCmd::CancelLogin { login } => {
                self.pending.cancel(login);
            }
        }
    }
}
