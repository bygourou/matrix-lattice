//! Session restore at app start, soft-logout re-authentication, and the watcher that follows the
//! running client's session changes (refreshed tokens, rejected tokens).

use matrix_sdk::authentication::matrix::MatrixSession;
use matrix_sdk::authentication::oauth::{ClientId, OAuthSession, UserSession};
use matrix_sdk::ruma::api::error::{ErrorKind as MatrixErrorKind, UnknownTokenErrorData};
use matrix_sdk::ruma::{OwnedDeviceId, OwnedUserId};
use matrix_sdk::{AuthSession, Client, HttpError, SessionChange, SessionMeta, SessionTokens};
use tokio::sync::broadcast::{self, error::RecvError, error::TryRecvError};

use crate::api::session::{Account, Password};
use crate::api::{Area, Event, RequestId, SessionEvt};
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
    /// The account to sign in again, and whether that takes the browser (OAuth account).
    SoftLogout(Account, bool),
}

/// Handles `SessionCmd::RestoreSession`: answers `Restored`, `LoginRequired` or `SoftLogout`.
pub(super) async fn restore(request: RequestId, ctx: &CoreCtx, lock: &SessionLock) {
    let event = match restore_session(ctx, lock).await {
        Ok(Answer::Restored(account)) => SessionEvt::Restored { request, account },
        Ok(Answer::LoginRequired) => SessionEvt::LoginRequired { request },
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
        return Ok(Answer::Restored(account_of(&store::saved_from_client(
            &client,
        )?)));
    }
    // Before any store is opened: finish the erases a previous logout could not do. (The live
    // client check above comes first: a live store is never erased.)
    store::erase_pending(&ctx.config().data_dir).await;
    let Some((saved, passphrase, store_dir)) = slot_saved(ctx).await? else {
        return Ok(Answer::LoginRequired);
    };
    // Claimed before the store is opened or erased: refused while another core has the account.
    let claim = login::claim_account(ctx, &saved.user_id)?;
    // Checked before the store is opened, since opening creates the directory. Without its store
    // the device keys are gone, so the account cannot be used: it is erased.
    if !store_dir.is_dir() {
        tracing::warn!("saved store directory is missing, the account is erased");
        erase_account(ctx, &saved.user_id).await;
        return Ok(Answer::LoginRequired);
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
    Ok(Answer::LoginRequired)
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
    let task = tokio::spawn(run(ctx.clone(), client, changes, lock));
    ctx.replace_task(WATCH_TASK, task.abort_handle());
}

/// Follows the session changes until the session ends. Each change is applied under the session
/// lock: a logout or login that holds the lock never sees a change half-applied, and a watcher
/// waiting for it is ended by the abort that logout sends.
async fn run(
    ctx: CoreCtx,
    client: Client,
    mut changes: broadcast::Receiver<SessionChange>,
    lock: SessionLock,
) {
    loop {
        match changes.recv().await {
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
        }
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
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use wiremock::matchers::{body_partial_json, method, path};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::{ErrorKind, RequestId, SessionCmd};
    use crate::ctx::AreaHandler;
    use crate::ports::{AccountSlot, CoreConfig, SecretStore};
    use crate::session::SessionHandler;
    use crate::test_util::{self, await_event};

    const TIMEOUT: Duration = Duration::from_secs(5);
    const USER: &str = "@cheeky_monkey:matrix.org";
    const DEVICE: &str = "SAVEDDEVICE";

    /// A context on `config`, with its event receiver.
    fn ctx_with(config: CoreConfig) -> (CoreCtx, broadcast::Receiver<Event>) {
        let (events, rx) = broadcast::channel(64);
        (CoreCtx::new(config, events), rx)
    }

    /// Stops the core's tasks and drops its client, as a shutdown would, before the store is
    /// opened again by another context.
    fn shut_down(ctx: &CoreCtx) {
        ctx.abort_all_tasks();
        ctx.set_client(None);
    }

    /// The first session answer or error.
    async fn answer(rx: &mut broadcast::Receiver<Event>) -> Option<Event> {
        await_event(rx, TIMEOUT, |evt| {
            matches!(evt, Event::Session(_) | Event::Error { .. })
        })
        .await
    }

    /// A mock homeserver that answers the version check, for tests that make their own calls.
    async fn bare_server() -> MatrixMockServer {
        let server = MatrixMockServer::new().await;
        server.mock_versions().ok().mount().await;
        server
    }

    /// A mock homeserver with the version check and a successful password login.
    async fn server_with_login() -> MatrixMockServer {
        let server = MatrixMockServer::new().await;
        server.mock_versions().ok().mount().await;
        server.mock_login().ok().mount().await;
        server
    }

    /// Logs in through the handler and returns the account of the `LoggedIn` answer.
    async fn login(
        ctx: &CoreCtx,
        rx: &mut broadcast::Receiver<Event>,
        server: &MatrixMockServer,
    ) -> Account {
        let request = RequestId::next();
        SessionHandler::default()
            .handle(
                SessionCmd::LoginPassword {
                    request,
                    homeserver_url: server.server().uri(),
                    username: "joe".to_owned(),
                    password: Password("secret".to_owned()),
                },
                ctx,
            )
            .await;
        match answer(rx).await {
            Some(Event::Session(SessionEvt::LoggedIn { account, .. })) => account,
            other => panic!("no LoggedIn event: {other:?}"),
        }
    }

    /// The saved session of [`USER`] on the homeserver `homeserver`, without a refresh token.
    fn saved_session(homeserver: &str) -> SavedSession {
        SavedSession {
            user_id: USER.to_owned(),
            device_id: DEVICE.to_owned(),
            homeserver_url: homeserver.to_owned(),
            access_token: "saved-token".to_owned(),
            refresh_token: None,
            oauth_client_id: None,
        }
    }

    /// Saves `saved` and its store directory, as a login does.
    async fn seed_saved(ctx: &CoreCtx, saved: SavedSession) {
        store::save(ctx, &saved, &store::new_passphrase())
            .await
            .unwrap();
        tokio::fs::create_dir_all(store::store_dir(&ctx.config().data_dir, USER))
            .await
            .unwrap();
    }

    /// Saves a session of [`USER`] on `homeserver`, as a previous login would.
    async fn seed(ctx: &CoreCtx, homeserver: &str) {
        seed_saved(ctx, saved_session(homeserver)).await;
    }

    /// Waits until the keyring holds `token` as the saved access token.
    async fn saved_token_is(ctx: &CoreCtx, token: &str) -> bool {
        let deadline = tokio::time::Instant::now() + TIMEOUT;
        while tokio::time::Instant::now() < deadline {
            let saved = store::read_session(ctx, USER).await.unwrap();
            if saved.is_some_and(|saved| saved.access_token == token) {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        false
    }

    /// The data of a rejected token, with or without a soft logout.
    #[allow(clippy::field_reassign_with_default)]
    fn rejection(soft_logout: bool) -> UnknownTokenErrorData {
        let mut data = UnknownTokenErrorData::default();
        data.soft_logout = soft_logout;
        data
    }

    /// Answers `/account/whoami` with `status` and `body`.
    async fn mock_whoami(server: &MatrixMockServer, status: u16, body: Value) {
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/account/whoami"))
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .mount(server.server())
            .await;
    }

    /// The body of a rejected token, with or without a soft logout.
    fn unknown_token_body(soft_logout: bool) -> Value {
        json!({
            "errcode": "M_UNKNOWN_TOKEN",
            "error": "Invalid access token",
            "soft_logout": soft_logout,
        })
    }

    async fn restore(ctx: &CoreCtx, request: RequestId) {
        SessionHandler::default()
            .handle(SessionCmd::RestoreSession { request }, ctx)
            .await;
    }

    #[tokio::test]
    async fn restore_without_saved_session_requires_login() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        let request = RequestId::next();

        restore(&ctx, request).await;

        assert_eq!(
            answer(&mut rx).await,
            Some(Event::Session(SessionEvt::LoginRequired { request }))
        );
        assert!(ctx.client().is_none());
    }

    #[tokio::test]
    async fn restore_with_valid_session_emits_restored_and_sets_client() {
        let server = server_with_login().await;
        mock_whoami(
            &server,
            200,
            json!({ "user_id": USER, "device_id": DEVICE }),
        )
        .await;
        let dir = tempfile::tempdir().unwrap();
        let config = test_util::test_config(dir.path());
        let (first, mut first_rx) = ctx_with(config.clone());
        let account = login(&first, &mut first_rx, &server).await;
        shut_down(&first);
        let (ctx, mut rx) = ctx_with(config);
        let request = RequestId::next();

        restore(&ctx, request).await;

        assert_eq!(
            answer(&mut rx).await,
            Some(Event::Session(SessionEvt::Restored { request, account }))
        );
        assert!(ctx.client().is_some());
        shut_down(&ctx);
    }

    #[tokio::test]
    async fn restore_when_offline_still_restores() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        // Port 9 (discard) refuses the connection at once.
        seed(&ctx, "http://127.0.0.1:9").await;
        let request = RequestId::next();

        restore(&ctx, request).await;

        let got = answer(&mut rx).await;
        assert!(
            matches!(
                &got,
                Some(Event::Session(SessionEvt::Restored { request: r, .. })) if *r == request
            ),
            "{got:?}"
        );
        assert!(ctx.client().is_some());
        shut_down(&ctx);
    }

    #[tokio::test]
    async fn restore_with_hard_invalid_token_erases_and_requires_login() {
        let server = bare_server().await;
        mock_whoami(&server, 401, unknown_token_body(false)).await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        seed(&ctx, &server.server().uri()).await;
        let request = RequestId::next();

        restore(&ctx, request).await;

        assert_eq!(
            answer(&mut rx).await,
            Some(Event::Session(SessionEvt::LoginRequired { request }))
        );
        assert!(ctx.client().is_none());
        assert!(store::load_all(&ctx).await.unwrap().is_empty());
        assert_eq!(ctx.secrets().get(&format!("{USER}/session")).unwrap(), None);
        assert!(!store::store_dir(&ctx.config().data_dir, USER).exists());
    }

    #[tokio::test]
    async fn restore_with_soft_logout_keeps_store_and_emits_soft_logout() {
        let server = bare_server().await;
        mock_whoami(&server, 401, unknown_token_body(true)).await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        seed(&ctx, &server.server().uri()).await;
        let request = RequestId::next();

        restore(&ctx, request).await;

        let got = answer(&mut rx).await;
        assert!(
            matches!(
                &got,
                Some(Event::Session(SessionEvt::SoftLogout { request: Some(r), account, oidc: false }))
                    if *r == request && account.user_id.as_str() == USER
            ),
            "{got:?}"
        );
        assert!(ctx.client().is_none());
        assert_eq!(store::load_all(&ctx).await.unwrap().len(), 1);
        assert!(
            ctx.secrets()
                .get(&format!("{USER}/session"))
                .unwrap()
                .is_some()
        );
    }

    #[tokio::test]
    async fn reauth_after_soft_logout_keeps_device_id_and_emits_logged_in() {
        let server = bare_server().await;
        mock_whoami(&server, 401, unknown_token_body(true)).await;
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/login"))
            .and(body_partial_json(json!({ "device_id": DEVICE })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "user_id": USER,
                "access_token": "new-token",
                "device_id": DEVICE,
            })))
            .expect(1)
            .mount(server.server())
            .await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        seed(&ctx, &server.server().uri()).await;
        restore(&ctx, RequestId::next()).await;
        answer(&mut rx).await;
        let request = RequestId::next();

        SessionHandler::default()
            .handle(
                SessionCmd::ReauthPassword {
                    request,
                    password: Password("secret".to_owned()),
                },
                &ctx,
            )
            .await;

        let got = answer(&mut rx).await;
        assert!(
            matches!(
                &got,
                Some(Event::Session(SessionEvt::LoggedIn { account, .. }))
                    if account.device_id.as_str() == DEVICE
            ),
            "{got:?}"
        );
        assert!(ctx.client().is_some());
        assert_eq!(store::load_all(&ctx).await.unwrap().len(), 1);
        shut_down(&ctx);
    }

    #[tokio::test]
    async fn reauth_with_wrong_password_fails_with_auth_and_keeps_store() {
        let server = bare_server().await;
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/login"))
            .respond_with(ResponseTemplate::new(403).set_body_json(json!({
                "errcode": "M_FORBIDDEN",
                "error": "Invalid username or password",
            })))
            .mount(server.server())
            .await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        seed(&ctx, &server.server().uri()).await;
        let request = RequestId::next();

        SessionHandler::default()
            .handle(
                SessionCmd::ReauthPassword {
                    request,
                    password: Password("wrong".to_owned()),
                },
                &ctx,
            )
            .await;

        assert_eq!(
            answer(&mut rx).await,
            Some(Event::Error {
                area: Area::Session,
                request: Some(request),
                kind: ErrorKind::Auth,
            })
        );
        assert!(ctx.client().is_none());
        assert_eq!(store::load_all(&ctx).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn reauth_without_saved_account_fails_with_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        let request = RequestId::next();

        SessionHandler::default()
            .handle(
                SessionCmd::ReauthPassword {
                    request,
                    password: Password("secret".to_owned()),
                },
                &ctx,
            )
            .await;

        assert_eq!(
            answer(&mut rx).await,
            Some(Event::Error {
                area: Area::Session,
                request: Some(request),
                kind: ErrorKind::NotFound,
            })
        );
    }

    #[tokio::test]
    async fn running_soft_logout_clears_client_and_emits_soft_logout() {
        let server = server_with_login().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        let account = login(&ctx, &mut rx, &server).await;
        let user = account.user_id.as_str();
        mock_whoami(&server, 401, unknown_token_body(true)).await;
        let client = ctx.client().unwrap();

        assert!(client.whoami().await.is_err());

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(
                evt,
                Event::Session(SessionEvt::SoftLogout {
                    request: None,
                    oidc: false,
                    ..
                })
            )
        })
        .await;
        assert!(got.is_some(), "no SoftLogout event");
        assert!(ctx.client().is_none());
        assert_eq!(store::load_all(&ctx).await.unwrap().len(), 1);
        assert!(
            ctx.secrets()
                .get(&format!("{user}/session"))
                .unwrap()
                .is_some()
        );
    }

    #[tokio::test]
    async fn reauth_after_running_soft_logout_finds_the_account_of_a_fresh_core() {
        // A first start has no saved account: the core runs on the fresh slot and logs in. When the
        // server rejects the session later, the sign-in again must find that account.
        let server = server_with_login().await;
        let dir = tempfile::tempdir().unwrap();
        let mut config = test_util::test_config(dir.path());
        config.account = AccountSlot::Fresh;
        let (ctx, mut rx) = ctx_with(config);
        let account = login(&ctx, &mut rx, &server).await;
        mock_whoami(&server, 401, unknown_token_body(true)).await;
        assert!(ctx.client().unwrap().whoami().await.is_err());
        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Session(SessionEvt::SoftLogout { .. }))
        })
        .await;
        assert!(got.is_some(), "no SoftLogout event");
        let request = RequestId::next();

        SessionHandler::default()
            .handle(
                SessionCmd::ReauthPassword {
                    request,
                    password: Password("secret".to_owned()),
                },
                &ctx,
            )
            .await;

        let got = answer(&mut rx).await;
        assert!(
            matches!(
                &got,
                Some(Event::Session(SessionEvt::LoggedIn { account: back, .. }))
                    if back.device_id == account.device_id
            ),
            "{got:?}"
        );
        assert!(ctx.client().is_some());
        shut_down(&ctx);
    }

    #[tokio::test]
    async fn reauth_on_a_fresh_core_without_login_finds_no_account() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = test_util::test_config(dir.path());
        config.account = AccountSlot::Fresh;
        let (ctx, mut rx) = ctx_with(config);
        let request = RequestId::next();

        SessionHandler::default()
            .handle(
                SessionCmd::ReauthPassword {
                    request,
                    password: Password("secret".to_owned()),
                },
                &ctx,
            )
            .await;

        assert_eq!(
            answer(&mut rx).await,
            Some(Event::Error {
                area: Area::Session,
                request: Some(request),
                kind: ErrorKind::NotFound,
            })
        );
    }

    #[tokio::test]
    async fn running_hard_unknown_token_erases_and_emits_logged_out() {
        let server = server_with_login().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        let account = login(&ctx, &mut rx, &server).await;
        let user = account.user_id.as_str();
        mock_whoami(&server, 401, unknown_token_body(false)).await;
        let client = ctx.client().unwrap();

        assert!(client.whoami().await.is_err());

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Session(SessionEvt::LoggedOut { request: None }))
        })
        .await;
        assert!(got.is_some(), "no LoggedOut event");
        assert!(ctx.client().is_none());
        assert!(store::load_all(&ctx).await.unwrap().is_empty());
        assert_eq!(ctx.secrets().get(&format!("{user}/session")).unwrap(), None);
        assert!(!store::store_dir(&ctx.config().data_dir, user).exists());
    }

    #[tokio::test]
    async fn tokens_refreshed_are_persisted_to_keyring() {
        let server = bare_server().await;
        mock_whoami(
            &server,
            200,
            json!({ "user_id": USER, "device_id": DEVICE }),
        )
        .await;
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/refresh"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "access_token": "new-token",
                "refresh_token": "new-refresh",
            })))
            .expect(1)
            .mount(server.server())
            .await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        seed_saved(
            &ctx,
            SavedSession {
                refresh_token: Some("old-refresh".to_owned()),
                ..saved_session(&server.server().uri())
            },
        )
        .await;
        restore(&ctx, RequestId::next()).await;
        answer(&mut rx).await;
        let client = ctx.client().unwrap();

        client.matrix_auth().refresh_access_token().await.unwrap();

        assert!(saved_token_is(&ctx, "new-token").await, "tokens not saved");
        shut_down(&ctx);
    }

    #[tokio::test]
    async fn lagged_receiver_repersists_the_current_tokens() {
        let server = server_with_login().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        let account = login(&ctx, &mut rx, &server).await;
        let user = account.user_id.as_str().to_owned();
        let client = ctx.client().unwrap();
        let fresh = store::read_session(&ctx, &user).await.unwrap().unwrap();
        // The saved tokens are stale, as if the last refresh had not been written.
        store::update_session(
            &ctx,
            &SavedSession {
                access_token: "stale".to_owned(),
                ..fresh.clone()
            },
        )
        .await
        .unwrap();
        // The login's watcher is stopped, and `run` is fed by a channel of capacity 1: the two
        // sends make the receiver lag, and the soft logout last ends the loop.
        stop_watch(&ctx);
        let (tx, changes) = broadcast::channel(1);
        tx.send(SessionChange::TokensRefreshed).unwrap();
        tx.send(SessionChange::UnknownToken(rejection(true)))
            .unwrap();

        run(ctx.clone(), client, changes, SessionLock::default()).await;

        let saved = store::read_session(&ctx, &user).await.unwrap().unwrap();
        assert_eq!(saved.access_token, fresh.access_token);
        assert!(ctx.client().is_none());
    }

    #[tokio::test]
    async fn reauth_when_logged_in_is_rejected() {
        let server = server_with_login().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        login(&ctx, &mut rx, &server).await;
        let request = RequestId::next();

        SessionHandler::default()
            .handle(
                SessionCmd::ReauthPassword {
                    request,
                    password: Password("secret".to_owned()),
                },
                &ctx,
            )
            .await;

        assert_eq!(
            answer(&mut rx).await,
            Some(Event::Error {
                area: Area::Session,
                request: Some(request),
                kind: ErrorKind::Other("already logged in".to_owned()),
            })
        );
        assert!(ctx.client().is_some());
        shut_down(&ctx);
    }

    #[tokio::test]
    async fn restore_twice_emits_restored_both_times() {
        let server = bare_server().await;
        mock_whoami(
            &server,
            200,
            json!({ "user_id": USER, "device_id": DEVICE }),
        )
        .await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        seed(&ctx, &server.server().uri()).await;

        let mut accounts = Vec::new();
        for _ in 0..2 {
            let request = RequestId::next();
            restore(&ctx, request).await;
            match answer(&mut rx).await {
                Some(Event::Session(SessionEvt::Restored {
                    request: r,
                    account,
                })) if r == request => {
                    accounts.push(account);
                }
                other => panic!("no Restored event: {other:?}"),
            }
        }

        // The homeserver URL may differ by a trailing slash between the two answers.
        assert_eq!(accounts[0].user_id, accounts[1].user_id);
        assert_eq!(accounts[0].device_id, accounts[1].device_id);
        assert!(ctx.client().is_some());
        shut_down(&ctx);
    }

    /// The saved OAuth session of [`USER`] on `homeserver`, without a refresh token.
    fn saved_oauth_session(homeserver: &str) -> SavedSession {
        SavedSession {
            oauth_client_id: Some("client-id".to_owned()),
            ..saved_session(homeserver)
        }
    }

    #[tokio::test]
    async fn restore_with_oauth_session_emits_restored_and_sets_client() {
        let server = bare_server().await;
        mock_whoami(
            &server,
            200,
            json!({ "user_id": USER, "device_id": DEVICE }),
        )
        .await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        seed_saved(&ctx, saved_oauth_session(&server.server().uri())).await;
        let request = RequestId::next();

        restore(&ctx, request).await;

        let got = answer(&mut rx).await;
        assert!(
            matches!(
                &got,
                Some(Event::Session(SessionEvt::Restored { request: r, .. })) if *r == request
            ),
            "{got:?}"
        );
        let client = ctx.client().unwrap();
        assert!(matches!(client.session(), Some(AuthSession::OAuth(_))));
        shut_down(&ctx);
    }

    #[tokio::test]
    async fn oauth_refresh_persists_tokens_and_keeps_client_id() {
        let server = bare_server().await;
        mock_whoami(
            &server,
            200,
            json!({ "user_id": USER, "device_id": DEVICE }),
        )
        .await;
        server.oauth().mock_server_metadata().ok().mount().await;
        server
            .oauth()
            .mock_token()
            .ok_with_tokens("refreshed-access", "refreshed-refresh")
            .mount()
            .await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        seed_saved(
            &ctx,
            SavedSession {
                refresh_token: Some("old-refresh".to_owned()),
                ..saved_oauth_session(&server.server().uri())
            },
        )
        .await;
        restore(&ctx, RequestId::next()).await;
        answer(&mut rx).await;
        let client = ctx.client().unwrap();

        client.refresh_access_token().await.unwrap();

        assert!(
            saved_token_is(&ctx, "refreshed-access").await,
            "tokens not saved"
        );
        let saved = store::read_session(&ctx, USER).await.unwrap().unwrap();
        assert_eq!(saved.oauth_client_id.as_deref(), Some("client-id"));
        assert_eq!(saved.refresh_token.as_deref(), Some("refreshed-refresh"));
        shut_down(&ctx);
    }

    #[tokio::test]
    async fn restore_with_rejected_oauth_session_is_soft_logout_and_keeps_store() {
        let server = bare_server().await;
        // The SDK reads the server metadata before it tries a refresh, so it is mocked too.
        server.oauth().mock_server_metadata().ok().mount().await;
        // Hard rejection: the flag says the account is gone, but an OAuth account is never erased.
        mock_whoami(&server, 401, unknown_token_body(false)).await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        seed_saved(&ctx, saved_oauth_session(&server.server().uri())).await;
        let request = RequestId::next();

        restore(&ctx, request).await;

        let got = answer(&mut rx).await;
        assert!(
            matches!(
                &got,
                Some(Event::Session(SessionEvt::SoftLogout { request: Some(r), account, oidc: true }))
                    if *r == request && account.user_id.as_str() == USER
            ),
            "{got:?}"
        );
        assert!(ctx.client().is_none());
        assert_eq!(store::load_all(&ctx).await.unwrap().len(), 1);
        assert!(saved_token_is(&ctx, "saved-token").await);
        shut_down(&ctx);
    }

    #[tokio::test]
    async fn running_oauth_unknown_token_is_soft_logout_and_keeps_store() {
        let server = bare_server().await;
        server.oauth().mock_server_metadata().ok().mount().await;
        // Accepted once, for the restore; every later call is rejected.
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/account/whoami"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "user_id": USER,
                "device_id": DEVICE,
            })))
            .up_to_n_times(1)
            .mount(server.server())
            .await;
        mock_whoami(&server, 401, unknown_token_body(false)).await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        seed_saved(&ctx, saved_oauth_session(&server.server().uri())).await;
        restore(&ctx, RequestId::next()).await;
        answer(&mut rx).await;
        let client = ctx.client().unwrap();

        assert!(client.whoami().await.is_err());

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(
                evt,
                Event::Session(SessionEvt::SoftLogout {
                    request: None,
                    oidc: true,
                    ..
                })
            )
        })
        .await;
        assert!(got.is_some(), "no SoftLogout event for the browser");
        assert!(ctx.client().is_none());
        assert_eq!(store::load_all(&ctx).await.unwrap().len(), 1);
        assert!(saved_token_is(&ctx, "saved-token").await);
    }

    #[tokio::test]
    async fn reauth_password_on_oauth_account_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        seed_saved(&ctx, saved_oauth_session("http://127.0.0.1:9")).await;
        let request = RequestId::next();

        SessionHandler::default()
            .handle(
                SessionCmd::ReauthPassword {
                    request,
                    password: Password("secret".to_owned()),
                },
                &ctx,
            )
            .await;

        assert_eq!(
            answer(&mut rx).await,
            Some(Event::Error {
                area: Area::Session,
                request: Some(request),
                kind: ErrorKind::Other(
                    "this account signs in through the browser: use ReauthOidc".to_owned()
                ),
            })
        );
        assert!(ctx.client().is_none());
        assert_eq!(store::load_all(&ctx).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn restore_with_rejected_request_emits_error_once() {
        let server = bare_server().await;
        // A 400 is not retried by the SDK (5xx is), so the answer comes at once.
        mock_whoami(
            &server,
            400,
            json!({ "errcode": "M_BAD_JSON", "error": "boom" }),
        )
        .await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        seed(&ctx, &server.server().uri()).await;
        let request = RequestId::next();

        restore(&ctx, request).await;

        let got = answer(&mut rx).await;
        assert!(
            matches!(
                &got,
                Some(Event::Error { area: Area::Session, request: Some(r), .. }) if *r == request
            ),
            "{got:?}"
        );
        let extra = await_event(&mut rx, Duration::from_millis(200), |evt| {
            matches!(evt, Event::Session(_) | Event::Error { .. })
        })
        .await;
        assert!(extra.is_none(), "{extra:?}");
        assert!(ctx.client().is_none());
        assert_eq!(store::load_all(&ctx).await.unwrap().len(), 1);
    }

    /// Saves `saved` and its store directory, as a login does, whichever account it is.
    async fn seed_account(ctx: &CoreCtx, saved: SavedSession) {
        let user_id = saved.user_id.clone();
        store::save(ctx, &saved, &store::new_passphrase())
            .await
            .unwrap();
        tokio::fs::create_dir_all(store::store_dir(&ctx.config().data_dir, &user_id))
            .await
            .unwrap();
    }

    const OTHER: &str = "@other_monkey:matrix.org";
    const OTHER_DEVICE: &str = "OTHERDEVICE";

    #[tokio::test]
    async fn restore_saved_slot_opens_that_account_not_the_first() {
        let server = bare_server().await;
        mock_whoami(
            &server,
            200,
            json!({ "user_id": OTHER, "device_id": OTHER_DEVICE }),
        )
        .await;
        let dir = tempfile::tempdir().unwrap();
        let config = CoreConfig {
            account: AccountSlot::Saved(OTHER.to_owned()),
            ..test_util::test_config(dir.path())
        };
        let (ctx, mut rx) = ctx_with(config);
        // The first account of the index is USER; the slot asks for OTHER.
        seed_account(&ctx, saved_session(&server.server().uri())).await;
        seed_account(
            &ctx,
            SavedSession {
                user_id: OTHER.to_owned(),
                device_id: OTHER_DEVICE.to_owned(),
                ..saved_session(&server.server().uri())
            },
        )
        .await;
        let request = RequestId::next();

        restore(&ctx, request).await;

        let got = answer(&mut rx).await;
        assert!(
            matches!(
                &got,
                Some(Event::Session(SessionEvt::Restored { request: r, account }))
                    if *r == request && account.user_id.as_str() == OTHER
            ),
            "{got:?}"
        );
        assert_eq!(
            ctx.client()
                .unwrap()
                .user_id()
                .map(|id| id.as_str().to_owned()),
            Some(OTHER.to_owned())
        );
        shut_down(&ctx);
    }

    #[tokio::test]
    async fn fresh_slot_answers_login_required_without_keyring() {
        let dir = tempfile::tempdir().unwrap();
        let secrets = Arc::new(test_util::CountingSecrets::default());
        let base = CoreConfig {
            secrets: secrets.clone() as Arc<dyn SecretStore>,
            ..test_util::test_config(dir.path())
        };
        // A saved account is in the keyring, so a read would have something to find.
        let (seeding, _seed_rx) = ctx_with(base.clone());
        seed(&seeding, "http://127.0.0.1:9").await;
        let reads_before = secrets.gets();
        let (ctx, mut rx) = ctx_with(CoreConfig {
            account: AccountSlot::Fresh,
            ..base
        });
        let request = RequestId::next();

        restore(&ctx, request).await;

        assert_eq!(
            answer(&mut rx).await,
            Some(Event::Session(SessionEvt::LoginRequired { request }))
        );
        assert_eq!(secrets.gets(), reads_before, "the keyring was read");
        assert!(ctx.client().is_none());
    }

    #[tokio::test]
    async fn reauth_uses_slot_account() {
        let server = bare_server().await;
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/login"))
            .and(body_partial_json(json!({ "device_id": OTHER_DEVICE })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "user_id": OTHER,
                "access_token": "new-token",
                "device_id": OTHER_DEVICE,
            })))
            .expect(1)
            .mount(server.server())
            .await;
        let dir = tempfile::tempdir().unwrap();
        let config = CoreConfig {
            account: AccountSlot::Saved(OTHER.to_owned()),
            ..test_util::test_config(dir.path())
        };
        let (ctx, mut rx) = ctx_with(config);
        seed_account(&ctx, saved_session(&server.server().uri())).await;
        seed_account(
            &ctx,
            SavedSession {
                user_id: OTHER.to_owned(),
                device_id: OTHER_DEVICE.to_owned(),
                ..saved_session(&server.server().uri())
            },
        )
        .await;
        let request = RequestId::next();

        SessionHandler::default()
            .handle(
                SessionCmd::ReauthPassword {
                    request,
                    password: Password("secret".to_owned()),
                },
                &ctx,
            )
            .await;

        let got = answer(&mut rx).await;
        assert!(
            matches!(
                &got,
                Some(Event::Session(SessionEvt::LoggedIn { account, .. }))
                    if account.user_id.as_str() == OTHER && account.device_id.as_str() == OTHER_DEVICE
            ),
            "{got:?}"
        );
        shut_down(&ctx);
    }

    #[tokio::test]
    async fn restore_with_missing_store_dir_requires_login() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        // Saved as a login would, but without the store directory.
        store::save(&ctx, &saved_session("http://127.0.0.1:9"), "pass")
            .await
            .unwrap();
        let request = RequestId::next();

        restore(&ctx, request).await;

        assert_eq!(
            answer(&mut rx).await,
            Some(Event::Session(SessionEvt::LoginRequired { request }))
        );
        assert!(ctx.client().is_none());
        assert!(store::load_all(&ctx).await.unwrap().is_empty());
        assert_eq!(ctx.secrets().get(&format!("{USER}/session")).unwrap(), None);
    }
}
