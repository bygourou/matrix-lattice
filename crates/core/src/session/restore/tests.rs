use std::sync::Arc;
use std::time::Duration;

use matrix_sdk::test_utils::mocks::MatrixMockServer;
use serde_json::{Value, json};
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, ResponseTemplate};

use super::*;
use crate::api::rooms::SyncStatus;
use crate::api::{ErrorKind, RequestId, RoomsEvt, SessionCmd};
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
    // The capability probe announces itself in the background and may come first: skip it.
    await_event(rx, TIMEOUT, |evt| {
        matches!(evt, Event::Session(_) | Event::Error { .. })
            && !matches!(evt, Event::Session(SessionEvt::Capabilities { .. }))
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
    // The UI then says that the user was signed out.
    assert_eq!(
        answer(&mut rx).await,
        Some(Event::Session(SessionEvt::LoggedOut { request: None }))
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

/// Restores a session that has a refresh token, whose `whoami` answers 200 once (the restore),
/// then `status`/`body`; the refresh succeeds, as MAS does when only the access token is revoked.
async fn restored_then_rejected(
    ctx: &CoreCtx,
    rx: &mut broadcast::Receiver<Event>,
    status: u16,
    body: Value,
) -> MatrixMockServer {
    let server = bare_server().await;
    Mock::given(method("GET"))
        .and(path("/_matrix/client/v3/account/whoami"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "user_id": USER,
            "device_id": DEVICE,
        })))
        .up_to_n_times(1)
        .mount(server.server())
        .await;
    mock_whoami(&server, status, body).await;
    Mock::given(method("POST"))
        .and(path("/_matrix/client/v3/refresh"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": "new-token",
            "refresh_token": "new-refresh",
        })))
        .mount(server.server())
        .await;
    seed_saved(
        ctx,
        SavedSession {
            refresh_token: Some("old-refresh".to_owned()),
            ..saved_session(&server.server().uri())
        },
    )
    .await;
    restore(ctx, RequestId::next()).await;
    answer(rx).await;
    assert!(ctx.client().is_some(), "not restored");
    server
}

#[tokio::test]
async fn degraded_sync_with_token_rejected_after_refresh_signs_out() {
    // The refresh works, the retried request is rejected again: the SDK broadcasts nothing.
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
    let _server = restored_then_rejected(&ctx, &mut rx, 401, unknown_token_body(false)).await;

    ctx.emit(Event::Rooms(RoomsEvt::SyncState(SyncStatus::Offline)));

    let got = await_event(&mut rx, TIMEOUT, |evt| {
        matches!(evt, Event::Session(SessionEvt::LoggedOut { request: None }))
    })
    .await;
    assert!(got.is_some(), "no LoggedOut event");
    assert!(ctx.client().is_none());
    assert_eq!(store::load_all(&ctx).await.unwrap().len(), 0);
}

#[tokio::test]
async fn degraded_sync_with_soft_logout_after_refresh_offers_sign_in() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
    let _server = restored_then_rejected(&ctx, &mut rx, 401, unknown_token_body(true)).await;

    ctx.emit(Event::Rooms(RoomsEvt::SyncState(SyncStatus::Error {
        message: "401".to_owned(),
        retry_in_ms: None,
    })));

    let got = await_event(&mut rx, TIMEOUT, |evt| {
        matches!(
            evt,
            Event::Session(SessionEvt::SoftLogout { request: None, .. })
        )
    })
    .await;
    assert!(got.is_some(), "no SoftLogout event");
    assert!(ctx.client().is_none());
    assert_eq!(store::load_all(&ctx).await.unwrap().len(), 1);
}

#[tokio::test]
async fn degraded_sync_with_server_error_keeps_the_session() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
    let _server = restored_then_rejected(
        &ctx,
        &mut rx,
        503,
        json!({ "errcode": "M_UNKNOWN", "error": "down" }),
    )
    .await;

    ctx.emit(Event::Rooms(RoomsEvt::SyncState(SyncStatus::Offline)));

    // No soft logout on a degraded sync. Other session events (the capabilities
    // announcement of the restore) may well land here and do not count.
    let got = await_event(&mut rx, Duration::from_millis(500), |evt| {
        matches!(evt, Event::Session(SessionEvt::SoftLogout { .. }))
    })
    .await;
    assert!(got.is_none(), "{got:?}");
    assert!(ctx.client().is_some());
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

    run(
        ctx.clone(),
        client,
        changes,
        ctx.subscribe_events(),
        SessionLock::default(),
    )
    .await;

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
