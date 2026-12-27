//! Session restore at app start, soft-logout re-authentication, and the watcher that follows the
//! running client's session changes (refreshed tokens, rejected tokens).

use std::time::Duration;

use matrix_sdk::authentication::matrix::MatrixSession;
use matrix_sdk::authentication::oauth::{ClientId, OAuthSession, UserSession};
use matrix_sdk::ruma::api::error::{ErrorKind as MatrixErrorKind, UnknownTokenErrorData};
use matrix_sdk::ruma::{OwnedDeviceId, OwnedUserId};
use matrix_sdk::{AuthSession, Client, HttpError, SessionChange, SessionMeta, SessionTokens};
use tokio::sync::broadcast::{self, error::RecvError, error::TryRecvError};
use tokio::time::{Instant, sleep_until};

use crate::api::session::{Account, Password};
use crate::api::{Area, Event, RequestId, RoomsEvt, SessionEvt};
use crate::ctx::CoreCtx;
use crate::ports::AccountSlot;

use super::login::{self, account_of};
use super::store::{self, SavedSession};
use super::{SessionError, SessionLock};

/// Registered in the ctx, so logout and a new login replace the watcher.
const WATCH_TASK: &str = "session-changes";

/// What a restore decided, before it is sent as an event.
enum Answer {
    Restored(Account),
    LoginRequired,
    /// A saved account that can no longer be used: the server ended its session for good, or its
    /// keys or its store are gone.
    Ended,
    /// The account to sign in again, and whether that takes the browser (OAuth account).
    SoftLogout(Account, bool),
}

/// Handles `SessionCmd::RestoreSession`: answers `Restored`, `LoginRequired` or `SoftLogout`.
/// `LoginRequired` is followed by a `LoggedOut` when a saved account is gone, so the
/// UI says it and shows another one.
pub(super) async fn restore(request: RequestId, ctx: &CoreCtx, lock: &SessionLock) {
    let event = match restore_session(ctx, lock).await {
        Ok(Answer::Restored(account)) => SessionEvt::Restored { request, account },
        Ok(Answer::LoginRequired) => SessionEvt::LoginRequired { request },
        Ok(Answer::Ended) => {
            ctx.emit(Event::Session(SessionEvt::LoginRequired { request }));
            SessionEvt::LoggedOut { request: None }
        }
        Ok(Answer::SoftLogout(account, oidc)) => SessionEvt::SoftLogout {
            request: Some(request),
            account,
            oidc,
        },
        Err(err) => {
            tracing::warn!(error = %err, "restoring the session failed");
            ctx.error(Area::Session, Some(request), err.kind());
            return;
        }
    };
    ctx.emit(Event::Session(event));
}

/// Opens the saved account, checks its token with the server and installs the client.
async fn restore_session(ctx: &CoreCtx, lock: &SessionLock) -> Result<Answer, SessionError> {
    if let Some(client) = ctx.client() {
        // Already running (a background account shown again): its announcement fired
        // while backgrounded and was dropped, so probe again for the UI now showing it.
        super::capabilities::announce(ctx, &client);
        return Ok(Answer::Restored(account_of(&store::saved_from_client(
            &client,
        )?)));
    }
    // Before any store is opened: finish the erases a previous logout could not do. (The live
    // client check above comes first: a live store is never erased.)
    store::erase_pending(&ctx.config().data_dir).await;
    let Some((saved, passphrase, store_dir)) = slot_saved(ctx).await? else {
        // The app starts one core per account of the index: this one was there.
        return Ok(match ctx.config().account {
            AccountSlot::Saved(_) => Answer::Ended,
            _ => Answer::LoginRequired,
        });
    };
    // Claimed before the store is opened or erased: refused while another core has the account.
    let claim = login::claim_account(ctx, &saved.user_id)?;
    // Checked before the store is opened, since opening creates the directory. Without its store
    // the device keys are gone, so the account cannot be used: it is erased.
    if !store_dir.is_dir() {
        tracing::warn!("saved store directory is missing, the account is erased");
        erase_account(ctx, &saved.user_id).await;
        return Ok(Answer::Ended);
    }

    let client = open_client(ctx, &saved, &passphrase, &store_dir).await?;
    // Subscribed before the first request, so a rejection during it is not missed.
    let mut changes = client.subscribe_to_session_changes();
    client.restore_session(auth_session(&saved)?).await?;
    match client.whoami().await {
        Ok(_) => {}
        Err(err) => {
            if let Some(data) = unknown_token(&err, &mut changes) {
                return reject(ctx, &saved, client, data.soft_logout).await;
            }
            if !is_transport(&err) {
                return Err(SessionError::Http(err));
            }
            // No network: the saved session is kept, the watcher reacts once the server answers.
            tracing::warn!(error = %err, "homeserver unreachable, session restored offline");
        }
    }

    ctx.set_client(Some(client.clone()));
    super::capabilities::announce(ctx, &client);
    ctx.set_claim(Some(claim));
    persist_tokens(ctx, &client).await;
    watch(ctx, client, changes, lock.clone());
    Ok(Answer::Restored(account_of(&saved)))
}

/// The server rejected the saved token. A soft logout keeps the store for a re-login; a hard one
/// erases the account, which then needs a fresh login. An OAuth account is always soft: the SDK's
/// flag is not reliable for OAuth servers, and the account can be re-logged in through the browser.
async fn reject(
    ctx: &CoreCtx,
    saved: &SavedSession,
    client: Client,
    soft: bool,
) -> Result<Answer, SessionError> {
    drop(client);
    if soft || saved.oauth_client_id.is_some() {
        return Ok(Answer::SoftLogout(
            account_of(saved),
            saved.oauth_client_id.is_some(),
        ));
    }
    erase_account(ctx, &saved.user_id).await;
    Ok(Answer::Ended)
}

/// Erases the local data of an account that can no longer be used. A failure is logged only:
/// the answer to the caller does not depend on it.
async fn erase_account(ctx: &CoreCtx, user_id: &str) {
    if let Err(err) = store::erase_at_logout(ctx, user_id, store::ERASE_BACKOFF).await {
        tracing::warn!(error = %err, "erasing the local session failed");
    }
    // The account is gone: the core no longer holds it.
    ctx.set_claim(None);
}

/// Handles `SessionCmd::ReauthPassword`: answers `LoggedIn` or an error.
pub(super) async fn reauth(
    request: RequestId,
    password: Password,
    ctx: &CoreCtx,
    lock: &SessionLock,
) {
    match reauth_session(&password, ctx, lock).await {
        Ok(account) => ctx.emit(Event::Session(SessionEvt::LoggedIn { request, account })),
        Err(err) => {
            tracing::warn!(error = %err, "re-authentication failed");
            ctx.error(Area::Session, Some(request), err.kind());
        }
    }
}

/// Logs in again on the store of the soft-logged-out account, so it keeps its device ID and
/// its local data. A wrong password leaves everything as it was.
async fn reauth_session(
    password: &Password,
    ctx: &CoreCtx,
    lock: &SessionLock,
) -> Result<Account, SessionError> {
    if ctx.client().is_some() {
        return Err(SessionError::AlreadyLoggedIn);
    }
    store::erase_pending(&ctx.config().data_dir).await;
    let Some((saved, passphrase, store_dir)) = slot_saved(ctx).await? else {
        return Err(SessionError::NoSavedAccount);
    };
    if saved.oauth_client_id.is_some() {
        return Err(SessionError::OidcAccount);
    }

    // Claimed before the store is opened: refused while another core has the account open.
    let claim = login::claim_account(ctx, &saved.user_id)?;
    let client = open_client(ctx, &saved, &passphrase, &store_dir).await?;
    let changes = client.subscribe_to_session_changes();
    client
        .matrix_auth()
        .login_username(&saved.user_id, &password.0)
        .device_id(&saved.device_id)
        .initial_device_display_name(brand::APP_NAME)
        .request_refresh_token()
        .send()
        .await
        .map_err(SessionError::Login)?;

    // The new token must be saved. If it cannot be, the device is revoked: the keyring keeps the
    // old token, so the new session would be unreachable.
    let renewed = match store::saved_from_client(&client) {
        Ok(saved) => saved,
        Err(err) => {
            login::revoke(&client).await;
            return Err(err);
        }
    };
    if let Err(err) = store::update_session(ctx, &renewed).await {
        login::revoke(&client).await;
        return Err(err);
    }
    ctx.set_client(Some(client.clone()));
    super::capabilities::announce(ctx, &client);
    ctx.set_claim(Some(claim));
    watch(ctx, client, changes, lock.clone());
    Ok(account_of(&renewed))
}

/// Stops the session watcher. Logout calls it under the session lock, so the watcher is idle or
/// waiting for that lock, never in the middle of a change.
pub(super) fn stop_watch(ctx: &CoreCtx) {
    ctx.abort_task(WATCH_TASK);
}

/// Starts the watcher of the running client's session changes, replacing any previous one.
pub(super) fn watch(
    ctx: &CoreCtx,
    client: Client,
    changes: broadcast::Receiver<SessionChange>,
    lock: SessionLock,
) {
    // Subscribed here, so a status published right after the watcher starts is not missed.
    let events = ctx.subscribe_events();
    let task = tokio::spawn(run(ctx.clone(), client, changes, events, lock));
    ctx.replace_task(WATCH_TASK, task.abort_handle());
}

/// How often a failing sync re-checks the session, when the check could not decide.
const RECHECK_EVERY: Duration = Duration::from_secs(30);

/// Follows the session changes until the session ends. Each change is applied under the session
/// lock: a logout or login that holds the lock never sees a change half-applied, and a watcher
/// waiting for it is ended by the abort that logout sends.
///
/// The SDK broadcasts a rejection only when the request could not be retried after a refresh
/// (no refresh token, or the refresh refused). When the refresh succeeds and the retried request
/// is rejected again, it only returns the error: nothing is broadcast and the session looks
/// merely offline. So a degraded sync status also makes the watcher ask the server itself
/// ([`rejected_session`]), now and every [`RECHECK_EVERY`] while the sync stays degraded.
async fn run(
    ctx: CoreCtx,
    client: Client,
    mut changes: broadcast::Receiver<SessionChange>,
    mut events: broadcast::Receiver<Event>,
    lock: SessionLock,
) {
    let mut degraded = false;
    let mut check_at: Option<Instant> = None;
    let mut events_open = true;
    loop {
        tokio::select! {
            change = changes.recv() => match change {
                // A lagged receiver may have missed a refresh: saving the current tokens is always right.
                Ok(SessionChange::TokensRefreshed) | Err(RecvError::Lagged(_)) => {
                    let _guard = lock.lock().await;
                    persist_tokens(&ctx, &client).await;
                }
                Ok(SessionChange::UnknownToken(data)) => {
                    let _guard = lock.lock().await;
                    on_unknown_token(&ctx, client, data.soft_logout).await;
                    return;
                }
                Err(RecvError::Closed) => return,
            },
            event = events.recv(), if events_open => match event {
                Ok(Event::Rooms(RoomsEvt::SyncState(status))) => {
                    let now_degraded = status.is_degraded();
                    // Only a change to degraded starts the check: the status is published once.
                    if now_degraded && !degraded {
                        check_at = Some(Instant::now());
                    } else if !now_degraded {
                        check_at = None;
                    }
                    degraded = now_degraded;
                }
                Ok(_) | Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => events_open = false,
            },
            () = sleep_until(check_at.unwrap_or_else(Instant::now)), if check_at.is_some() => {
                check_at = Some(Instant::now() + RECHECK_EVERY);
                if let Some(data) = rejected_session(&client).await {
                    let _guard = lock.lock().await;
                    on_unknown_token(&ctx, client, data.soft_logout).await;
                    return;
                }
            }
        }
    }
}

/// Asks the server whether it still accepts the session (`whoami`, which the SDK sends after a
/// token refresh when it needs one). `Some` when the answer is `M_UNKNOWN_TOKEN`: the token is
/// refused even after that refresh. Any other failure (no network, a server error) decides
/// nothing.
async fn rejected_session(client: &Client) -> Option<UnknownTokenErrorData> {
    match client.whoami().await {
        Err(err) => match err.client_api_error_kind() {
            Some(MatrixErrorKind::UnknownToken(data)) => Some(data.clone()),
            _ => None,
        },
        Ok(_) => None,
    }
}

/// The server rejected the running session: the client goes away, as at logout. Every branch
/// tells the app what happened: a soft logout, or a logout (hard, or a session with nothing to
/// keep).
async fn on_unknown_token(ctx: &CoreCtx, client: Client, soft: bool) {
    tracing::warn!(
        soft_logout = soft,
        "the server rejected the running session"
    );
    ctx.lists().reset();
    super::capabilities::cancel(ctx);
    ctx.set_client(None);
    let saved = store::saved_from_client(&client);
    // An OAuth account is always soft, as in `reject`.
    let soft = soft || matches!(&saved, Ok(saved) if saved.oauth_client_id.is_some());
    let user_id = client.user_id().map(|id| id.to_string());
    drop(client);
    match saved {
        Ok(saved) if soft => {
            ctx.emit(Event::Session(SessionEvt::SoftLogout {
                request: None,
                account: account_of(&saved),
                oidc: saved.oauth_client_id.is_some(),
            }));
            return;
        }
        Ok(saved) => erase_account(ctx, &saved.user_id).await,
        Err(err) => {
            tracing::warn!(error = %err, "the rejected session cannot be saved");
            if let (false, Some(user_id)) = (soft, user_id) {
                erase_account(ctx, &user_id).await;
            }
        }
    }
    ctx.emit(Event::Session(SessionEvt::LoggedOut { request: None }));
}

/// Saves the client's current tokens, keeping the rest of the saved session. Does nothing once
/// the client is gone (logout racing the watcher) or the account is erased: a saved session is
/// never written back after its erase. Called under the session lock.
async fn persist_tokens(ctx: &CoreCtx, client: &Client) {
    if ctx.client().is_none() {
        return;
    }
    if let Err(err) = save_tokens(ctx, client).await {
        tracing::warn!(error = %err, "saving the session tokens failed");
    }
}

async fn save_tokens(ctx: &CoreCtx, client: &Client) -> Result<(), SessionError> {
    let mut saved = store::saved_from_client(client)?;
    let Some(old) = store::read_session(ctx, &saved.user_id).await? else {
        return Ok(());
    };
    saved.oauth_client_id = old.oauth_client_id;
    store::update_session(ctx, &saved).await
}

/// The saved account of the core's [`AccountSlot`], with its store passphrase and store directory.
/// `Fresh` has none and reads no keyring, until this core logs in: its account is then the one
/// it holds (a soft logout keeps it), so the sign-in again finds it. `FirstSaved` is the first
/// account of the index.
pub(super) async fn slot_saved(
    ctx: &CoreCtx,
) -> Result<Option<(SavedSession, String, std::path::PathBuf)>, SessionError> {
    match &ctx.config().account {
        AccountSlot::Saved(user_id) => store::load_one(ctx, user_id).await,
        AccountSlot::Fresh => match ctx.claimed_user() {
            Some(user_id) => store::load_one(ctx, &user_id).await,
            None => Ok(None),
        },
        AccountSlot::FirstSaved => Ok(store::load_all(ctx).await?.into_iter().next()),
    }
}

/// Opens the persistent client of a saved account.
async fn open_client(
    ctx: &CoreCtx,
    saved: &SavedSession,
    passphrase: &str,
    store_dir: &std::path::Path,
) -> Result<Client, SessionError> {
    let exclude = login::exclude_insecure_devices(ctx).await;
    store::build_client(
        &saved.homeserver_url,
        store_dir,
        passphrase,
        exclude,
        ctx.config(),
        &saved.user_id,
    )
    .await
}

/// The matrix-sdk session of a saved account: an OAuth session when the account has a client ID,
/// a native Matrix one otherwise.
fn auth_session(saved: &SavedSession) -> Result<AuthSession, SessionError> {
    let user_id = OwnedUserId::try_from(saved.user_id.as_str())
        .map_err(|err| SessionError::InvalidSaved(err.to_string()))?;
    let meta = SessionMeta {
        user_id,
        device_id: OwnedDeviceId::from(saved.device_id.as_str()),
    };
    let tokens = SessionTokens {
        access_token: saved.access_token.clone(),
        refresh_token: saved.refresh_token.clone(),
    };
    Ok(match &saved.oauth_client_id {
        Some(client_id) => AuthSession::OAuth(Box::new(OAuthSession {
            client_id: ClientId::new(client_id.clone()),
            user: UserSession { meta, tokens },
        })),
        None => AuthSession::Matrix(MatrixSession { meta, tokens }),
    })
}

/// Whether the request never got an answer (no network, refused connection). The SDK may wrap
/// the transport error in its cache wrapper.
fn is_transport(err: &HttpError) -> bool {
    match err {
        HttpError::Reqwest(_) => true,
        HttpError::Cached(inner) => is_transport(inner),
        _ => false,
    }
}

/// The rejection the server sent, if any. Taken from the error itself, or from the session
/// changes the client broadcast while the request failed (a failed refresh does not return it).
fn unknown_token(
    err: &HttpError,
    changes: &mut broadcast::Receiver<SessionChange>,
) -> Option<UnknownTokenErrorData> {
    if let Some(MatrixErrorKind::UnknownToken(data)) = err.client_api_error_kind() {
        return Some(data.clone());
    }
    loop {
        match changes.try_recv() {
            Ok(SessionChange::UnknownToken(data)) => return Some(data),
            Ok(SessionChange::TokensRefreshed) | Err(TryRecvError::Lagged(_)) => {}
            Err(TryRecvError::Empty | TryRecvError::Closed) => return None,
        }
    }
}

#[cfg(test)]
mod tests;
