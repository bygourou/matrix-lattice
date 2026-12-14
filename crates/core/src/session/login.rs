//! Password login and logout. Login stores the session (see `store.rs`), logout erases it.

use std::time::Duration;

use matrix_sdk::authentication::oauth::OAuthError;
use matrix_sdk::authentication::oauth::error::OAuthTokenRevocationError;
use matrix_sdk::{AuthSession, Client};

use crate::api::session::{Account, Password};
use crate::api::{Area, DeviceId, Event, RequestId, SessionEvt, UserId};
use crate::ctx::CoreCtx;
use crate::ports::AccountSlot;
use crate::shared::AccountClaim;

use super::SessionError;
use super::SessionLock;
use super::store::{self, SavedSession};

/// How long the server gets to revoke a session before logout goes on without it.
const SERVER_LOGOUT_TIMEOUT: Duration = Duration::from_secs(10);

/// Handles `SessionCmd::LoginPassword`: answers `LoggedIn` or an error.
pub(super) async fn login_password(
    request: RequestId,
    homeserver_url: String,
    username: String,
    password: Password,
    ctx: &CoreCtx,
    lock: &SessionLock,
) {
    match password_login(&homeserver_url, &username, &password, ctx, lock).await {
        Ok(account) => ctx.emit(Event::Session(SessionEvt::LoggedIn { request, account })),
        Err(err) => {
            tracing::warn!(error = %err, "login failed");
            ctx.error(Area::Session, Some(request), err.kind());
        }
    }
}

/// Logs in, persists the session and installs the client in the ctx.
async fn password_login(
    homeserver_url: &str,
    username: &str,
    password: &Password,
    ctx: &CoreCtx,
    lock: &SessionLock,
) -> Result<Account, SessionError> {
    if ctx.client().is_some() {
        return Err(SessionError::AlreadyLoggedIn);
    }
    // Before any store is opened: finish the erases a previous logout could not do.
    store::erase_pending(&ctx.config().data_dir).await;
    // The store directory is named after the user ID, which the server only reveals in the
    // login answer. So log in on a throwaway in-memory client, then restore the same session
    // (same device, no second login) on the persistent client of that account.
    let login_client = store::login_client_builder(
        exclude_insecure_devices(ctx).await,
        ctx.config().proxy.as_deref(),
    )
    .homeserver_url(homeserver_url)
    .build()
    .await?;
    login_client
        .matrix_auth()
        .login_username(username, &password.0)
        .initial_device_display_name(brand::APP_NAME)
        .request_refresh_token()
        .send()
        .await
        .map_err(SessionError::Login)?;

    install_login(ctx, &login_client, lock).await
}

/// Stores the session of a login made on `login_client` and installs the persistent client in the
/// ctx, then starts its session watcher. The caller holds the session lock. On failure the device
/// is revoked, since nothing keeps it.
pub(super) async fn install_login(
    ctx: &CoreCtx,
    login_client: &Client,
    lock: &SessionLock,
) -> Result<Account, SessionError> {
    match store_session(ctx, login_client).await {
        Ok((client, account)) => {
            let changes = client.subscribe_to_session_changes();
            ctx.set_client(Some(client.clone()));
            super::capabilities::announce(ctx, &client);
            super::restore::watch(ctx, client, changes, lock.clone());
            Ok(account)
        }
        Err(err) => {
            // The device was created by this login and nothing keeps it: revoke it.
            revoke(login_client).await;
            Err(err)
        }
    }
}

/// Claims `user_id` for this core before its store is opened or erased. Refused with
/// [`SessionError::AlreadyLoggedIn`] while this core runs a client, which keeps its own claim.
/// Otherwise the core's own claim is dropped first (a soft logout keeps it, and the core may log in
/// to its account again). Refused with [`SessionError::AccountOpen`] when another core of the
/// process has the account open.
pub(super) fn claim_account(ctx: &CoreCtx, user_id: &str) -> Result<AccountClaim, SessionError> {
    if ctx.client().is_some() {
        return Err(SessionError::AlreadyLoggedIn);
    }
    ctx.set_claim(None);
    ctx.config()
        .shared
        .claim(user_id)
        .ok_or(SessionError::AccountOpen)
}

/// Saves the session of a fresh login and opens the persistent client of the account.
/// On failure, what was saved for the account is erased again.
async fn store_session(
    ctx: &CoreCtx,
    login_client: &Client,
) -> Result<(Client, Account), SessionError> {
    let saved = store::saved_from_client(login_client)?;
    let session = login_client.session().ok_or(SessionError::NotLoggedIn)?;

    // Claimed before the erase: if the account is open in another core, this login is refused
    // (the new device is revoked by `install_login`) and its store stays as it is.
    let claim = claim_account(ctx, &saved.user_id)?;
    // A login always creates a new device, so any store left for this account is stale.
    store::erase(ctx, &saved.user_id).await?;
    let passphrase = store::new_passphrase();
    match open_and_save(ctx, &saved, &passphrase, session).await {
        Ok(client) => {
            // The store is live now: a marker left by an earlier logout must never erase it.
            let dir = store::store_dir(&ctx.config().data_dir, &saved.user_id);
            if let Err(err) = store::forget_pending_erase(&ctx.config().data_dir, &dir).await {
                tracing::warn!(error = %err, "updating the pending-erase marker failed");
            }
            ctx.set_claim(Some(claim));
            Ok((client, account_of(&saved)))
        }
        Err(err) => {
            erase_or_warn(ctx, &saved.user_id).await;
            Err(err)
        }
    }
}

/// Opens the persistent store of the account, restores the session in it and saves it.
async fn open_and_save(
    ctx: &CoreCtx,
    saved: &SavedSession,
    passphrase: &str,
    session: AuthSession,
) -> Result<Client, SessionError> {
    let store_dir = store::store_dir(&ctx.config().data_dir, &saved.user_id);
    let client = store::build_client(
        &saved.homeserver_url,
        &store_dir,
        passphrase,
        exclude_insecure_devices(ctx).await,
        ctx.config(),
        &saved.user_id,
    )
    .await?;
    client.restore_session(session).await?;
    store::save(ctx, saved, passphrase).await?;
    Ok(client)
}

/// The "exclude insecure devices" setting, read at client build time (`false` by default).
pub(super) async fn exclude_insecure_devices(ctx: &CoreCtx) -> bool {
    crate::settings::device_bool(ctx, crate::api::settings::EXCLUDE_INSECURE_DEVICES, false).await
}

/// The view-model of a saved session.
pub(super) fn account_of(saved: &SavedSession) -> Account {
    Account {
        user_id: UserId::from(saved.user_id.as_str()),
        device_id: DeviceId::from(saved.device_id.as_str()),
        homeserver_url: saved.homeserver_url.clone(),
    }
}

/// Handles `SessionCmd::Logout`. Answers `LoggedOut` even when nobody was logged in.
pub(super) async fn logout(request: RequestId, ctx: &CoreCtx) {
    logout_with_backoff(request, ctx, store::ERASE_BACKOFF).await;
}

/// [`logout`] with the retry schedule of the local erase given, so tests can skip the waits.
async fn logout_with_backoff(request: RequestId, ctx: &CoreCtx, backoff: &[Duration]) {
    match ctx.client() {
        Some(client) => logout_client(client, ctx, backoff).await,
        None => erase_saved_accounts(ctx, backoff).await,
    }
    // The account is erased (or was never open here): the core no longer holds it.
    ctx.set_claim(None);
    ctx.emit(Event::Session(SessionEvt::LoggedOut {
        request: Some(request),
    }));
}

/// Ends the running session: stops the list producers, drops the app's client, revokes the
/// session on the server (a failure is only logged), drops our own client so the store is no
/// longer open, then erases the local data. Windows releases file handles late, so the erase
/// comes last and retries (see `store::erase_at_logout`). Runs under the session lock, which
/// keeps the session watcher from applying a change in the middle of it.
async fn logout_client(client: Client, ctx: &CoreCtx, backoff: &[Duration]) {
    detach(ctx);
    revoke(&client).await;
    erase_client(client, ctx, backoff).await;
}

/// Stops the list producers and the session watcher, and drops the app's client, so nothing
/// keeps the store of the session open. The caller holds the session lock.
pub(super) fn detach(ctx: &CoreCtx) {
    ctx.lists().reset();
    super::restore::stop_watch(ctx);
    super::capabilities::cancel(ctx);
    ctx.set_client(None);
}

/// Drops `client` and erases the local data of its account. A client without a user ID cannot
/// name its store, so every saved account is erased instead.
pub(super) async fn erase_client(client: Client, ctx: &CoreCtx, backoff: &[Duration]) {
    let user_id = client.user_id().map(|id| id.to_string());
    drop(client);
    match user_id {
        Some(user_id) => erase_at_logout_or_warn(ctx, &user_id, backoff).await,
        None => {
            tracing::warn!("logged-in client has no user ID, erasing every saved account");
            erase_saved_accounts(ctx, backoff).await;
        }
    }
}

/// Without a running client, erases the account of the core's slot: its own for `Saved`, nothing
/// for `Fresh`, every account of the index for `FirstSaved`. An account open in another core of the
/// process is skipped: its store is in use.
async fn erase_saved_accounts(ctx: &CoreCtx, backoff: &[Duration]) {
    // A claim kept over a soft logout would refuse the core's own account: it is released first.
    ctx.set_claim(None);
    match &ctx.config().account {
        AccountSlot::Saved(user_id) => erase_claimed_or_skip(ctx, user_id, backoff).await,
        AccountSlot::Fresh => {}
        AccountSlot::FirstSaved => match store::saved_user_ids(ctx).await {
            Ok(user_ids) => {
                for user_id in user_ids {
                    erase_claimed_or_skip(ctx, &user_id, backoff).await;
                }
            }
            Err(err) => tracing::warn!(error = %err, "reading the saved accounts failed"),
        },
    }
}

/// Erases the local data of `user_id` at logout, while claimed by this core. Skipped with a warning
/// when another core of the process has the account open.
async fn erase_claimed_or_skip(ctx: &CoreCtx, user_id: &str, backoff: &[Duration]) {
    let Some(_claim) = ctx.config().shared.claim(user_id) else {
        tracing::warn!(user = %user_id, "account open in another core, its local data is kept");
        return;
    };
    erase_at_logout_or_warn(ctx, user_id, backoff).await;
}

/// Erases the local data of `user_id` after a failed login, logging a failure instead of returning it.
async fn erase_or_warn(ctx: &CoreCtx, user_id: &str) {
    if let Err(err) = store::erase(ctx, user_id).await {
        tracing::warn!(error = %err, "erasing the local session failed");
    }
}

/// Erases the local data of `user_id` at logout, logging a failure instead of returning it.
async fn erase_at_logout_or_warn(ctx: &CoreCtx, user_id: &str, backoff: &[Duration]) {
    if let Err(err) = store::erase_at_logout(ctx, user_id, backoff).await {
        tracing::warn!(error = %err, "erasing the local session failed");
    }
}

/// Whether a failed OAuth logout was refused locally because the provider's revocation endpoint is
/// plain http (a local test server): the SDK never sends the request then, so nothing can be done
/// about it and it is no fault of the session.
pub(super) fn is_insecure_revocation(err: &matrix_sdk::Error) -> bool {
    matches!(
        err,
        matrix_sdk::Error::OAuth(oauth)
            if matches!(**oauth, OAuthError::Logout(OAuthTokenRevocationError::Url(_)))
    )
}

/// Logs a client out on the server, giving up after [`SERVER_LOGOUT_TIMEOUT`]. Failures are logged
/// (at debug level when the provider's revocation endpoint is http, see [`is_insecure_revocation`]).
pub(super) async fn revoke(client: &Client) {
    match tokio::time::timeout(SERVER_LOGOUT_TIMEOUT, client.logout()).await {
        Ok(Ok(())) => {}
        Ok(Err(err)) if is_insecure_revocation(&err) => {
            tracing::debug!(error = %err, "server logout skipped: the revocation endpoint is not https");
        }
        Ok(Err(err)) => tracing::warn!(error = %err, "server logout failed"),
        Err(_) => tracing::warn!("server logout timed out"),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::json;
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::Core;
    use crate::api::{Command, ErrorKind, Event, ListKey, SessionCmd};
    use crate::ctx::AreaHandler;
    use crate::ports::{AccountSlot, CoreConfig, SecretStore};
    use crate::session::SessionHandler;
    use crate::shared::SharedStores;
    use crate::test_util::{self, await_event};

    const TIMEOUT: Duration = Duration::from_secs(5);

    /// A context on a fresh temp data dir, with its event receiver.
    fn ctx_in(dir: &std::path::Path) -> (CoreCtx, broadcast::Receiver<Event>) {
        let (events, rx) = broadcast::channel(64);
        (CoreCtx::new(test_util::test_config(dir), events), rx)
    }

    /// A mock homeserver that answers the version check and a successful password login.
    async fn server_with_login() -> MatrixMockServer {
        let server = MatrixMockServer::new().await;
        server.mock_versions().ok().mount().await;
        server.mock_login().ok().mount().await;
        server
    }

    /// Expects exactly `times` server logouts.
    async fn expect_logout(server: &MatrixMockServer, times: u64) {
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/logout"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(times)
            .mount(server.server())
            .await;
    }

    fn login_cmd(request: RequestId, server: &MatrixMockServer, password: &str) -> SessionCmd {
        SessionCmd::LoginPassword {
            request,
            homeserver_url: server.server().uri(),
            username: "joe".to_owned(),
            password: Password(password.to_owned()),
        }
    }

    /// Logs in through the handler and returns the account of the `LoggedIn` answer.
    async fn login(
        ctx: &CoreCtx,
        rx: &mut broadcast::Receiver<Event>,
        server: &MatrixMockServer,
    ) -> Account {
        let request = RequestId::next();
        SessionHandler::default()
            .handle(login_cmd(request, server, "secret"), ctx)
            .await;
        let got = await_event(rx, TIMEOUT, |evt| {
            matches!(evt, Event::Session(SessionEvt::LoggedIn { request: r, .. }) if *r == request)
                || matches!(evt, Event::Error { request: Some(r), .. } if *r == request)
        })
        .await;
        let Some(Event::Session(SessionEvt::LoggedIn { account, .. })) = got else {
            panic!("no LoggedIn event: {got:?}");
        };
        account
    }

    #[tokio::test]
    async fn login_password_stores_session_and_emits_logged_in() {
        let server = server_with_login().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());

        let account = login(&ctx, &mut rx, &server).await;

        let user = account.user_id.as_str();
        assert!(ctx.client().is_some());
        assert!(
            ctx.secrets()
                .get(&format!("{user}/session"))
                .unwrap()
                .is_some()
        );
        assert!(
            ctx.secrets()
                .get(&format!("{user}/store-passphrase"))
                .unwrap()
                .is_some()
        );
        assert!(dir.path().join("data").join("accounts.json").exists());
        assert!(store::store_dir(&ctx.config().data_dir, user).is_dir());
        assert_eq!(
            account.homeserver_url.trim_end_matches('/'),
            server.server().uri()
        );
        assert!(!account.device_id.as_str().is_empty());
    }

    #[tokio::test]
    async fn login_password_fails_with_auth_on_wrong_password() {
        let server = MatrixMockServer::new().await;
        server.mock_versions().ok().mount().await;
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/login"))
            .respond_with(ResponseTemplate::new(403).set_body_json(json!({
                "errcode": "M_FORBIDDEN",
                "error": "Invalid username or password"
            })))
            .mount(server.server())
            .await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        let request = RequestId::next();

        SessionHandler::default()
            .handle(login_cmd(request, &server, "wrong"), &ctx)
            .await;
        let got = await_event(
            &mut rx,
            TIMEOUT,
            |evt| matches!(evt, Event::Error { request: Some(r), .. } if *r == request),
        )
        .await;

        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Session,
                request: Some(request),
                kind: ErrorKind::Auth,
            })
        );
        assert!(ctx.client().is_none());
        assert!(!dir.path().join("data").join("accounts.json").exists());
        assert!(!dir.path().join("data").join("accounts").exists());
    }

    #[tokio::test]
    async fn failed_save_erases_keyring_index_and_store_and_revokes_the_device() {
        let server = server_with_login().await;
        expect_logout(&server, 1).await;
        let dir = tempfile::tempdir().unwrap();
        // A directory where the index temporary file goes makes the index write fail, after
        // the keyring entries and the store were written.
        tokio::fs::create_dir_all(dir.path().join("data").join("accounts.json.tmp"))
            .await
            .unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        let request = RequestId::next();

        SessionHandler::default()
            .handle(login_cmd(request, &server, "secret"), &ctx)
            .await;
        let got = await_event(
            &mut rx,
            TIMEOUT,
            |evt| matches!(evt, Event::Error { request: Some(r), .. } if *r == request),
        )
        .await;

        assert!(got.is_some());
        assert!(ctx.client().is_none());
        let data = dir.path().join("data");
        assert!(!data.join("accounts.json").exists());
        assert!(!store::store_dir(&data, "@cheeky_monkey:matrix.org").exists());
        assert!(
            ctx.secrets()
                .get("@cheeky_monkey:matrix.org/session")
                .unwrap()
                .is_none()
        );
        assert!(
            ctx.secrets()
                .get("@cheeky_monkey:matrix.org/store-passphrase")
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn login_rejected_when_already_logged_in() {
        let server = server_with_login().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        let first = login(&ctx, &mut rx, &server).await;
        let request = RequestId::next();

        SessionHandler::default()
            .handle(login_cmd(request, &server, "secret"), &ctx)
            .await;
        let got = await_event(
            &mut rx,
            TIMEOUT,
            |evt| matches!(evt, Event::Error { request: Some(r), .. } if *r == request),
        )
        .await;

        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Session,
                request: Some(request),
                kind: ErrorKind::Other("already logged in".to_owned()),
            })
        );
        // The first session is untouched.
        let user = first.user_id.as_str();
        assert!(
            ctx.secrets()
                .get(&format!("{user}/session"))
                .unwrap()
                .is_some()
        );
        assert!(ctx.client().is_some());
    }

    #[tokio::test]
    async fn concurrent_logins_yield_one_logged_in_and_one_error() {
        let server = server_with_login().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        let handler = SessionHandler::default();

        tokio::join!(
            handler.handle(login_cmd(RequestId::next(), &server, "secret"), &ctx),
            handler.handle(login_cmd(RequestId::next(), &server, "secret"), &ctx),
        );

        let mut events = Vec::new();
        while let Ok(evt) = rx.try_recv() {
            events.push(evt);
        }
        let logged_in = events
            .iter()
            .filter(|evt| matches!(evt, Event::Session(SessionEvt::LoggedIn { .. })))
            .count();
        let errors = events
            .iter()
            .filter(|evt| matches!(evt, Event::Error { .. }))
            .count();
        assert_eq!((logged_in, errors), (1, 1), "{events:?}");
    }

    #[tokio::test]
    async fn logout_erases_keyring_index_and_store() {
        let server = server_with_login().await;
        expect_logout(&server, 1).await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        let account = login(&ctx, &mut rx, &server).await;
        let request = RequestId::next();

        SessionHandler::default()
            .handle(SessionCmd::Logout { request }, &ctx)
            .await;
        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Session(SessionEvt::LoggedOut { request: Some(r) }) if *r == request)
        })
        .await;

        assert!(got.is_some());
        let user = account.user_id.as_str();
        assert!(ctx.client().is_none());
        assert_eq!(ctx.secrets().get(&format!("{user}/session")).unwrap(), None);
        assert_eq!(
            ctx.secrets()
                .get(&format!("{user}/store-passphrase"))
                .unwrap(),
            None
        );
        assert!(store::load_all(&ctx).await.unwrap().is_empty());
        assert!(!store::store_dir(&ctx.config().data_dir, user).exists());
    }

    #[tokio::test]
    async fn logout_stops_list_producers() {
        let server = server_with_login().await;
        expect_logout(&server, 1).await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        login(&ctx, &mut rx, &server).await;
        ctx.lists()
            .spawn(ListKey::RoomList, std::future::pending::<()>());
        assert!(ctx.lists().is_active(&ListKey::RoomList));
        let request = RequestId::next();

        SessionHandler::default()
            .handle(SessionCmd::Logout { request }, &ctx)
            .await;

        assert!(!ctx.lists().is_active(&ListKey::RoomList));
        // The registry stays open after logout: a later login can subscribe again.
        ctx.lists()
            .spawn(ListKey::RoomList, std::future::pending::<()>());
        assert!(ctx.lists().is_active(&ListKey::RoomList));
    }

    #[tokio::test]
    async fn logout_without_client_erases_only_own_account() {
        const ALICE: &str = "@alice:example.org";
        let dir = tempfile::tempdir().unwrap();
        let config = CoreConfig {
            account: AccountSlot::Saved(ALICE.to_owned()),
            ..test_util::test_config(dir.path())
        };
        let (events, mut rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(config, events);
        for user_id in [ALICE, "@bob:example.org"] {
            let saved = store::SavedSession {
                user_id: user_id.to_owned(),
                device_id: user_id.to_owned(),
                homeserver_url: "https://example.org/".to_owned(),
                access_token: "a".to_owned(),
                refresh_token: None,
                oauth_client_id: None,
            };
            store::save(&ctx, &saved, "pass").await.unwrap();
        }
        let request = RequestId::next();

        SessionHandler::default()
            .handle(SessionCmd::Logout { request }, &ctx)
            .await;
        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Session(SessionEvt::LoggedOut { .. }))
        })
        .await;

        assert!(got.is_some());
        let left = store::load_all(&ctx).await.unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].0.user_id, "@bob:example.org");
        assert_eq!(
            ctx.secrets().get(&format!("{ALICE}/session")).unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn logout_without_client_erases_saved_accounts() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        let alice = store::SavedSession {
            user_id: "@alice:example.org".to_owned(),
            device_id: "ALICE".to_owned(),
            homeserver_url: "https://example.org/".to_owned(),
            access_token: "a".to_owned(),
            refresh_token: None,
            oauth_client_id: None,
        };
        store::save(&ctx, &alice, "pass").await.unwrap();
        let request = RequestId::next();

        SessionHandler::default()
            .handle(SessionCmd::Logout { request }, &ctx)
            .await;
        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Session(SessionEvt::LoggedOut { .. }))
        })
        .await;

        assert!(got.is_some());
        assert!(store::load_all(&ctx).await.unwrap().is_empty());
        assert_eq!(
            ctx.secrets().get("@alice:example.org/session").unwrap(),
            None
        );
        assert!(!store::store_dir(&ctx.config().data_dir, "@alice:example.org").exists());
    }

    #[tokio::test]
    async fn logout_when_logged_out_still_emits_logged_out() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        let request = RequestId::next();

        SessionHandler::default()
            .handle(SessionCmd::Logout { request }, &ctx)
            .await;
        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Session(SessionEvt::LoggedOut { .. }))
        })
        .await;

        assert_eq!(
            got,
            Some(Event::Session(SessionEvt::LoggedOut {
                request: Some(request)
            }))
        );
    }

    #[tokio::test]
    async fn login_password_command_emits_logged_in_through_core() {
        let server = server_with_login().await;
        let dir = tempfile::tempdir().unwrap();
        let config = test_util::test_config(dir.path());
        let secrets: Arc<dyn SecretStore> = Arc::clone(&config.secrets);
        let handle = Core::start(config);
        let mut rx = handle.subscribe();
        let request = RequestId::next();

        handle
            .send(Command::Session(login_cmd(request, &server, "secret")))
            .unwrap();
        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Session(SessionEvt::LoggedIn { request: r, .. }) if *r == request)
        })
        .await;

        let Some(Event::Session(SessionEvt::LoggedIn { account, .. })) = got else {
            panic!("no LoggedIn event: {got:?}");
        };
        let key = format!("{}/session", account.user_id.as_str());
        assert!(secrets.get(&key).unwrap().is_some());
    }

    #[tokio::test]
    async fn login_succeeds_with_exclude_insecure_devices_on() {
        let server = server_with_login().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        let key = crate::api::settings::EXCLUDE_INSECURE_DEVICES;
        let settings = ctx.settings().await.unwrap();
        settings
            .set(
                &crate::api::settings::SettingLevel::Device,
                key,
                json!(true),
            )
            .unwrap();
        assert!(crate::settings::device_bool(&ctx, key, false).await);

        let account = login(&ctx, &mut rx, &server).await;

        assert!(ctx.client().is_some());
        assert!(!account.device_id.as_str().is_empty());
    }

    #[tokio::test]
    async fn login_runs_erase_pending_first() {
        let server = server_with_login().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        let data = ctx.config().data_dir.clone();
        let stale = store::store_dir(&data, "@someone:example.org");
        tokio::fs::create_dir_all(&stale).await.unwrap();
        tokio::fs::write(stale.join("state.db"), b"keys")
            .await
            .unwrap();
        let marker = serde_json::to_vec(&vec![stale.clone()]).unwrap();
        tokio::fs::write(data.join("pending_erase.json"), marker)
            .await
            .unwrap();

        login(&ctx, &mut rx, &server).await;

        assert!(!stale.exists());
        assert!(!data.join("pending_erase.json").exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn logout_records_pending_erase_when_dir_cannot_be_removed() {
        let server = server_with_login().await;
        expect_logout(&server, 1).await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        let account = login(&ctx, &mut rx, &server).await;
        let user = account.user_id.as_str();
        let data = ctx.config().data_dir.clone();
        let store_dir = store::store_dir(&data, user);
        // A read-only subdirectory makes the recursive removal fail, as an open handle does on Windows.
        let locked = store::tests::lock_dir(&store_dir);
        let request = RequestId::next();

        logout_with_backoff(request, &ctx, &[]).await;
        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Session(SessionEvt::LoggedOut { request: Some(r) }) if *r == request)
        })
        .await;

        assert!(got.is_some());
        assert!(ctx.client().is_none());
        assert_eq!(ctx.secrets().get(&format!("{user}/session")).unwrap(), None);
        assert!(store::load_all(&ctx).await.unwrap().is_empty());
        assert!(store_dir.exists());
        let pending: Vec<std::path::PathBuf> = serde_json::from_slice(
            &tokio::fs::read(data.join("pending_erase.json"))
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(pending, vec![store_dir.clone()]);
        store::tests::unlock_dir(&locked);
    }

    /// A core context on the process stores `shared`, under `dir`, with its event receiver.
    fn ctx_on(
        dir: &std::path::Path,
        shared: &SharedStores,
    ) -> (CoreCtx, broadcast::Receiver<Event>) {
        let (events, rx) = broadcast::channel(64);
        let config = CoreConfig {
            shared: shared.clone(),
            ..test_util::test_config(dir)
        };
        (CoreCtx::new(config, events), rx)
    }

    #[tokio::test]
    async fn login_of_open_account_is_refused_and_store_untouched() {
        let server = server_with_login().await;
        // Only the refused login's new device is revoked.
        expect_logout(&server, 1).await;
        let dir = tempfile::tempdir().unwrap();
        let shared = SharedStores::new(&dir.path().join("data"));
        let (first, mut first_rx) = ctx_on(dir.path(), &shared);
        let account = login(&first, &mut first_rx, &server).await;
        let user = account.user_id.as_str().to_owned();
        let data = first.config().data_dir.clone();
        let session_before = first.secrets().get(&format!("{user}/session")).unwrap();
        let index_before = tokio::fs::read(data.join("accounts.json")).await.unwrap();

        let (second, mut second_rx) = ctx_on(dir.path(), &shared);
        let request = RequestId::next();
        SessionHandler::default()
            .handle(login_cmd(request, &server, "secret"), &second)
            .await;
        let got = await_event(
            &mut second_rx,
            TIMEOUT,
            |evt| matches!(evt, Event::Error { request: Some(r), .. } if *r == request),
        )
        .await;

        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Session,
                request: Some(request),
                kind: ErrorKind::Other("account already open".to_owned()),
            })
        );
        assert!(second.client().is_none());
        assert!(first.client().is_some());
        assert_eq!(
            first.secrets().get(&format!("{user}/session")).unwrap(),
            session_before
        );
        assert_eq!(
            tokio::fs::read(data.join("accounts.json")).await.unwrap(),
            index_before
        );
        assert!(store::store_dir(&data, &user).is_dir());
    }

    #[tokio::test]
    async fn logout_without_client_skips_account_open_elsewhere() {
        const ALICE: &str = "@alice:example.org";
        let dir = tempfile::tempdir().unwrap();
        let shared = SharedStores::new(&dir.path().join("data"));
        let config = CoreConfig {
            shared: shared.clone(),
            ..test_util::test_config(dir.path())
        };
        let (events, mut rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(config, events);
        for user_id in [ALICE, "@bob:example.org"] {
            let saved = store::SavedSession {
                user_id: user_id.to_owned(),
                device_id: user_id.to_owned(),
                homeserver_url: "https://example.org/".to_owned(),
                access_token: "a".to_owned(),
                refresh_token: None,
                oauth_client_id: None,
            };
            store::save(&ctx, &saved, "pass").await.unwrap();
        }
        // Alice is open in another core of the process.
        let _open_elsewhere = shared.claim(ALICE).unwrap();

        SessionHandler::default()
            .handle(
                SessionCmd::Logout {
                    request: RequestId::next(),
                },
                &ctx,
            )
            .await;
        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Session(SessionEvt::LoggedOut { .. }))
        })
        .await;

        assert!(got.is_some());
        let left = store::load_all(&ctx).await.unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].0.user_id, ALICE);
        assert!(
            ctx.secrets()
                .get(&format!("{ALICE}/session"))
                .unwrap()
                .is_some()
        );
    }

    #[tokio::test]
    async fn claim_account_refused_by_running_client_keeps_claim() {
        let server = server_with_login().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        let user = login(&ctx, &mut rx, &server)
            .await
            .user_id
            .as_str()
            .to_owned();
        let shared = ctx.config().shared.clone();

        assert!(matches!(
            claim_account(&ctx, &user),
            Err(SessionError::AlreadyLoggedIn)
        ));
        // The running client's claim was not dropped.
        assert!(shared.claim(&user).is_none());
    }

    #[tokio::test]
    async fn claim_released_on_logout() {
        // The refused login's device, then the logout of the first core.
        let server = server_with_login().await;
        expect_logout(&server, 2).await;
        let dir = tempfile::tempdir().unwrap();
        let shared = SharedStores::new(&dir.path().join("data"));
        let (first, mut first_rx) = ctx_on(dir.path(), &shared);
        login(&first, &mut first_rx, &server).await;
        let (second, mut second_rx) = ctx_on(dir.path(), &shared);
        let refused = RequestId::next();
        SessionHandler::default()
            .handle(login_cmd(refused, &server, "secret"), &second)
            .await;
        let got = await_event(
            &mut second_rx,
            TIMEOUT,
            |evt| matches!(evt, Event::Error { request: Some(r), .. } if *r == refused),
        )
        .await;
        assert!(got.is_some());

        let request = RequestId::next();
        SessionHandler::default()
            .handle(SessionCmd::Logout { request }, &first)
            .await;
        let got = await_event(&mut first_rx, TIMEOUT, |evt| {
            matches!(evt, Event::Session(SessionEvt::LoggedOut { request: Some(r) }) if *r == request)
        })
        .await;
        assert!(got.is_some());

        login(&second, &mut second_rx, &server).await;
        assert!(second.client().is_some());
    }
}
