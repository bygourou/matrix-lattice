//! Login through the system browser with the homeserver's OIDC provider (MAS). The client is
//! registered dynamically, the authorization page opens in the browser, and the redirect comes
//! back to a loopback listener (see `loopback.rs`). The session is then installed like a password
//! login. The same flow re-logs in a soft-logged-out OAuth account on its saved device and store.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use matrix_sdk::Client;
use matrix_sdk::authentication::oauth::registration::ClientMetadata;
use matrix_sdk::ruma::OwnedDeviceId;
use matrix_sdk::ruma::api::client::discovery::get_authorization_server_metadata::v1::Prompt;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::utils::UrlOrQuery;
use serde_json::json;
use url::Url;

use crate::api::session::Account;
use crate::api::{Area, ErrorKind, Event, RequestId, SessionEvt};
use crate::ctx::CoreCtx;

use super::browser_login::{self, Outcome, PendingLogins};
use super::login;
use super::loopback::LoopbackServer;
use super::restore;
use super::store::{self, SavedSession};
use super::{SessionError, SessionLock};

/// How an OIDC login ended, when it did not fail.
enum Finished {
    LoggedIn(Account),
    Cancelled,
}

/// What a browser login is for.
enum Flow {
    /// A new account on this homeserver. `sign_up` opens the provider's account-creation page.
    New {
        homeserver_url: String,
        sign_up: bool,
    },
    /// The saved OAuth account, logged in again on its own store.
    Reauth,
}

/// The saved account a browser re-login logs in again, with what its store needs.
struct Reauth {
    saved: SavedSession,
    passphrase: String,
    store_dir: PathBuf,
}

/// Handles `SessionCmd::LoginOidc`: answers `LoggedIn`, `LoginCancelled` or an error. Same
/// contract as `login_sso`: the session lock is not held while the user is in the browser, and the
/// flow runs in its own task so a panic still gets the request an error answer.
pub(super) async fn login_oidc(
    request: RequestId,
    homeserver_url: String,
    sign_up: bool,
    ctx: &CoreCtx,
    lock: &SessionLock,
    pending: &PendingLogins,
    timeout: Duration,
) {
    run(
        request,
        Flow::New {
            homeserver_url,
            sign_up,
        },
        ctx,
        lock,
        pending,
        timeout,
    )
    .await;
}

/// Handles `SessionCmd::ReauthOidc`: the same flow, for the saved OAuth account. The account keeps
/// its device and its store. Answers `LoggedIn`, `LoginCancelled` or an error.
pub(super) async fn reauth_oidc(
    request: RequestId,
    ctx: &CoreCtx,
    lock: &SessionLock,
    pending: &PendingLogins,
    timeout: Duration,
) {
    run(request, Flow::Reauth, ctx, lock, pending, timeout).await;
}

/// Runs the flow in its own task and answers `request` with how it ended.
async fn run(
    request: RequestId,
    flow: Flow,
    ctx: &CoreCtx,
    lock: &SessionLock,
    pending: &PendingLogins,
    timeout: Duration,
) {
    let task = tokio::spawn(oidc_login(
        request,
        flow,
        ctx.clone(),
        lock.clone(),
        pending.clone(),
        timeout,
    ));
    let finished = match task.await {
        Ok(finished) => finished,
        Err(err) => {
            tracing::error!(error = %err, "the OIDC login task failed");
            ctx.error(
                Area::Session,
                Some(request),
                ErrorKind::Other(format!("login failed: {err}")),
            );
            return;
        }
    };
    match finished {
        Ok(Finished::LoggedIn(account)) => {
            ctx.emit(Event::Session(SessionEvt::LoggedIn { request, account }));
        }
        Ok(Finished::Cancelled) => {
            ctx.emit(Event::Session(SessionEvt::LoginCancelled { request }));
        }
        Err(err) => {
            tracing::warn!(error = %err, "OIDC login failed");
            ctx.error(Area::Session, Some(request), err.kind());
        }
    }
}

/// The login flow. The session lock is held only for the checks at the start and for the
/// install at the end.
async fn oidc_login(
    request: RequestId,
    flow: Flow,
    ctx: CoreCtx,
    lock: SessionLock,
    pending: PendingLogins,
    timeout: Duration,
) -> Result<Finished, SessionError> {
    let sign_up = matches!(flow, Flow::New { sign_up: true, .. });
    let (homeserver_url, reauth) = {
        let _guard = lock.lock().await;
        if ctx.client().is_some() {
            return Err(SessionError::AlreadyLoggedIn);
        }
        // Before any store is opened: finish the erases a previous logout could not do.
        store::erase_pending(&ctx.config().data_dir).await;
        match flow {
            Flow::New { homeserver_url, .. } => (homeserver_url, None),
            Flow::Reauth => {
                let target = reauth_target(&ctx).await?;
                (target.saved.homeserver_url.clone(), Some(target))
            }
        }
    };

    // Registered before the client is built, so a cancel sent from now on is not lost.
    let (registration, cancelled) = pending.register(request);
    let login_client = store::login_client_builder(
        login::exclude_insecure_devices(&ctx).await,
        ctx.config().proxy.as_deref(),
    )
    .homeserver_url(homeserver_url.as_str())
    .build()
    .await?;

    // A re-login asks the server for the saved device, so the store keeps its keys.
    let device_id = reauth
        .as_ref()
        .map(|target| OwnedDeviceId::from(target.saved.device_id.as_str()));
    // Accepted window: a cancel or the time limit that lands while the token exchange is in
    // flight drops it. If the server already created the device, it stays unrevoked on the server
    // until the user removes it there.
    let authorization = authorize(request, &login_client, &ctx, device_id, sign_up);
    let outcome = browser_login::run_cancellable(request, cancelled, timeout, authorization).await;
    drop(registration);
    match outcome {
        Outcome::Done(result) => result?,
        Outcome::Cancelled => return Ok(Finished::Cancelled),
        Outcome::TimedOut => return Err(SessionError::LoginTimedOut),
    }

    // Taken again only to install. A password login may have won while the browser was open.
    // The decision is made under the lock, the revoke runs after it is released.
    let guard = lock.lock().await;
    if ctx.client().is_some() {
        drop(guard);
        login::revoke(&login_client).await;
        return Err(SessionError::AlreadyLoggedIn);
    }
    let account = match reauth {
        None => login::install_login(&ctx, &login_client, &lock).await?,
        Some(target) => reinstall(&ctx, &login_client, target, &lock).await?,
    };
    Ok(Finished::LoggedIn(account))
}

/// Registers the client, sends the browser to the authorization page and finishes the login with
/// the redirect. On return the login client holds the session. `device_id` asks the server for
/// that device (a re-login), or for a new one. `sign_up` asks the provider to open its
/// account-creation page (OAuth `prompt=create`).
async fn authorize(
    request: RequestId,
    login_client: &Client,
    ctx: &CoreCtx,
    device_id: Option<OwnedDeviceId>,
    sign_up: bool,
) -> Result<(), SessionError> {
    let listener = LoopbackServer::bind().await?;
    let redirect = listener.redirect_uri()?;
    let oauth = login_client.oauth();

    oauth.register_client(&client_metadata(&redirect)?).await?;
    let mut login = oauth.login(redirect, device_id, None, None);
    if sign_up {
        login = login.prompt(vec![Prompt::Create]);
    }
    let authorization = login.build().await?;

    let opener = Arc::clone(ctx.url_opener());
    browser_login::open_browser(ctx, opener, request, authorization.url.to_string()).await;

    let query = listener.wait_for_redirect().await?;
    check_redirect(&query, authorization.state.secret())?;
    oauth.finish_login(UrlOrQuery::Query(query)).await?;
    Ok(())
}

/// The metadata sent when registering the client. Built as JSON so that the redirect and the
/// native application type are exactly what we mean.
fn client_metadata(redirect: &Url) -> Result<Raw<ClientMetadata>, SessionError> {
    let metadata = json!({
        "client_name": brand::APP_NAME,
        "client_uri": brand::APP_URL,
        "application_type": "native",
        "redirect_uris": [redirect.as_str()],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none",
    });
    Ok(Raw::from_json_string(metadata.to_string())?)
}

/// Checks the redirect query of this login. It must carry the state this login sent, and it must
/// not be a refusal by the user or the provider.
fn check_redirect(query: &str, state: &str) -> Result<(), SessionError> {
    let params: Vec<(String, String)> = url::form_urlencoded::parse(query.as_bytes())
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    let param = |name: &str| {
        params
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    };
    if param("state") != Some(state) {
        return Err(SessionError::OidcStateMismatch);
    }
    match param("error") {
        Some(error) => Err(SessionError::OidcDenied(error.to_owned())),
        None => Ok(()),
    }
}

/// The saved account a browser re-login logs in again. It must be an OAuth account, since its
/// device was registered through the browser, and its store must be there.
async fn reauth_target(ctx: &CoreCtx) -> Result<Reauth, SessionError> {
    let Some((saved, passphrase, store_dir)) = restore::slot_saved(ctx).await? else {
        return Err(SessionError::NoSavedAccount);
    };
    if saved.oauth_client_id.is_none() {
        return Err(SessionError::PasswordAccount);
    }
    if !store_dir.is_dir() {
        return Err(SessionError::InvalidSaved(
            "the store of the saved account is missing".to_owned(),
        ));
    }
    Ok(Reauth {
        saved,
        passphrase,
        store_dir,
    })
}

/// Installs a browser re-login on the store of the saved account. The store is opened only now,
/// so the browser wait never touches it. On failure the device is revoked, as for a new login:
/// nothing keeps it.
async fn reinstall(
    ctx: &CoreCtx,
    login_client: &Client,
    target: Reauth,
    lock: &SessionLock,
) -> Result<Account, SessionError> {
    let outcome = reinstall_on_store(ctx, login_client, &target, lock).await;
    // Not revoked when refused for an open account: the re-login reuses the saved device, which the
    // other core of the process is using.
    if outcome
        .as_ref()
        .is_err_and(|err| !matches!(err, SessionError::AccountOpen))
    {
        login::revoke(login_client).await;
    }
    outcome
}

async fn reinstall_on_store(
    ctx: &CoreCtx,
    login_client: &Client,
    target: &Reauth,
    lock: &SessionLock,
) -> Result<Account, SessionError> {
    let saved = &target.saved;
    // Claimed before the store is opened: refused while another core has the account open.
    let claim = login::claim_account(ctx, &saved.user_id)?;
    let renewed = store::saved_from_client(login_client)?;
    // The store holds the keys of the saved device only: another device must not use it.
    if renewed.user_id != saved.user_id || renewed.device_id != saved.device_id {
        return Err(SessionError::DeviceChanged);
    }
    let session = login_client.session().ok_or(SessionError::NotLoggedIn)?;

    let client = store::build_client(
        &saved.homeserver_url,
        &target.store_dir,
        &target.passphrase,
        login::exclude_insecure_devices(ctx).await,
        ctx.config(),
        &saved.user_id,
    )
    .await?;
    // Subscribed before the session is restored, as at app start.
    let changes = client.subscribe_to_session_changes();
    client.restore_session(session).await?;
    // The new token must be saved. If it cannot be, the device is revoked by the caller: the
    // keyring keeps the old token, so the new session would be unreachable.
    store::update_session(ctx, &renewed).await?;
    ctx.set_client(Some(client.clone()));
    super::capabilities::announce(ctx, &client);
    ctx.set_claim(Some(claim));
    restore::watch(ctx, client, changes, lock.clone());
    Ok(login::account_of(&renewed))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use tokio::sync::broadcast;
    use url::Url;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::session::Password;
    use crate::api::{ErrorKind, SessionCmd};
    use crate::ctx::AreaHandler;
    use crate::ports::{PortError, UrlOpener};
    use crate::session::SessionHandler;
    use crate::test_util::{self, RecordingOpener, await_event};

    const TIMEOUT: Duration = Duration::from_secs(5);
    const USER: &str = "@cheeky_monkey:matrix.org";
    const DEVICE: &str = "SAVEDDEVICE";

    /// A browser that cannot be started.
    #[derive(Debug)]
    struct FailingOpener;

    impl UrlOpener for FailingOpener {
        fn open(&self, _url: &Url) -> Result<(), PortError> {
            Err(PortError::Unavailable("no browser".to_owned()))
        }
    }

    /// A context on a fresh temp dir whose browser is `opener`, with its event receiver.
    fn ctx_with_opener(
        dir: &std::path::Path,
        opener: Arc<dyn UrlOpener>,
    ) -> (CoreCtx, broadcast::Receiver<Event>) {
        let mut config = test_util::test_config(dir);
        config.url_opener = opener;
        let (events, rx) = broadcast::channel(64);
        (CoreCtx::new(config, events), rx)
    }

    /// A mock homeserver for the OIDC flow: discovery, registration, token exchange and whoami
    /// with the token of that exchange.
    async fn server_with_oidc() -> MatrixMockServer {
        let server = MatrixMockServer::new().await;
        server.mock_versions().ok().mount().await;
        server.oauth().mock_server_metadata().ok().mount().await;
        server.oauth().mock_registration().ok().mount().await;
        server
            .oauth()
            .mock_token()
            .ok_with_tokens("oauth-access", "oauth-refresh")
            .mount()
            .await;
        server
            .mock_who_am_i()
            .expect_access_token("oauth-access")
            .ok()
            .mount()
            .await;
        server
    }

    /// A mock homeserver that answers the version check and a password login.
    async fn server_with_login() -> MatrixMockServer {
        let server = MatrixMockServer::new().await;
        server.mock_versions().ok().mount().await;
        server.mock_login().ok().mount().await;
        server
    }

    fn oidc_cmd(request: RequestId, server: &MatrixMockServer) -> SessionCmd {
        SessionCmd::LoginOidc {
            request,
            homeserver_url: server.server().uri(),
            sign_up: false,
        }
    }

    fn waiting_for_browser(request: RequestId) -> impl FnMut(&Event) -> bool {
        move |evt| matches!(evt, Event::Session(SessionEvt::LoginWaitingForBrowser { request: r }) if *r == request)
    }

    /// Plays the browser: follows the redirect of the authorization page with `pairs` as its query.
    /// The state of the page is added unless `pairs` gives one.
    async fn finish_in_browser(page: &Url, pairs: &[(&str, &str)]) {
        let redirect = page
            .query_pairs()
            .find(|(key, _)| key == "redirect_uri")
            .map(|(_, value)| value.into_owned())
            .expect("the authorization page names no redirect");
        let mut redirect = Url::parse(&redirect).unwrap();
        {
            let mut query = redirect.query_pairs_mut();
            for (key, value) in pairs {
                query.append_pair(key, value);
            }
            if !pairs.iter().any(|(key, _)| *key == "state") {
                let state = page
                    .query_pairs()
                    .find(|(key, _)| key == "state")
                    .map(|(_, value)| value.into_owned())
                    .expect("the authorization page names no state");
                query.append_pair("state", &state);
            }
        }
        reqwest::get(redirect).await.unwrap();
    }

    fn logged_in(request: RequestId) -> impl FnMut(&Event) -> bool {
        move |evt| matches!(evt, Event::Session(SessionEvt::LoggedIn { request: r, .. }) if *r == request)
    }

    #[tokio::test]
    async fn login_oidc_registers_client_opens_browser_and_logs_in() {
        let server = server_with_oidc().await;
        let dir = tempfile::tempdir().unwrap();
        let opener = Arc::new(RecordingOpener::default());
        let (ctx, mut rx) = ctx_with_opener(dir.path(), opener.clone());
        let request = RequestId::next();
        let handler = SessionHandler::default();

        tokio::join!(handler.handle(oidc_cmd(request, &server), &ctx), async {
            let waiting = await_event(&mut rx, TIMEOUT, waiting_for_browser(request)).await;
            assert!(waiting.is_some(), "no waiting event");
            let opened = opener.opened();
            assert_eq!(opened.len(), 1);
            assert!(
                opened[0].path().ends_with("/oauth2/authorize"),
                "{}",
                opened[0]
            );
            // The registration gave the client an ID, which the page carries.
            assert!(opened[0].query_pairs().any(|(key, _)| key == "client_id"));
            // A sign-in does not ask for the account-creation page.
            assert!(!opened[0].query_pairs().any(|(key, _)| key == "prompt"));
            finish_in_browser(&opened[0], &[("code", "abc")]).await;
        });

        let got = await_event(&mut rx, TIMEOUT, logged_in(request)).await;
        let Some(Event::Session(SessionEvt::LoggedIn { account, .. })) = got else {
            panic!("no LoggedIn event: {got:?}");
        };
        let user = account.user_id.as_str();
        assert!(ctx.client().is_some());
        assert!(
            ctx.secrets()
                .get(&format!("{user}/session"))
                .unwrap()
                .is_some()
        );
        assert!(dir.path().join("data").join("accounts.json").exists());
    }

    /// Runs one browser login on `handler` and waits for its `LoggedIn`.
    async fn oidc_login_once(
        handler: &SessionHandler,
        ctx: &CoreCtx,
        rx: &mut broadcast::Receiver<Event>,
        opener: &RecordingOpener,
        server: &MatrixMockServer,
    ) {
        let request = RequestId::next();
        let seen = opener.opened().len();
        tokio::join!(handler.handle(oidc_cmd(request, server), ctx), async {
            let waiting = await_event(rx, TIMEOUT, waiting_for_browser(request)).await;
            assert!(waiting.is_some(), "no waiting event");
            // The page of this login, not one left by an earlier login.
            let opened = opener.opened();
            assert_eq!(opened.len(), seen + 1);
            finish_in_browser(&opened[seen], &[("code", "abc")]).await;
        });
        let got = await_event(rx, TIMEOUT, logged_in(request)).await;
        assert!(got.is_some(), "no LoggedIn event");
    }

    #[tokio::test]
    async fn login_oidc_again_after_logout_logs_in() {
        let server = server_with_oidc().await;
        let dir = tempfile::tempdir().unwrap();
        let opener = Arc::new(RecordingOpener::default());
        let (ctx, mut rx) = ctx_with_opener(dir.path(), opener.clone());
        let handler = SessionHandler::default();
        oidc_login_once(&handler, &ctx, &mut rx, &opener, &server).await;
        let request = RequestId::next();

        handler.handle(SessionCmd::Logout { request }, &ctx).await;
        let out = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Session(SessionEvt::LoggedOut { .. }))
        })
        .await;
        assert!(out.is_some(), "no LoggedOut event");
        assert!(ctx.client().is_none());

        oidc_login_once(&handler, &ctx, &mut rx, &opener, &server).await;
        assert!(ctx.client().is_some());
    }

    #[tokio::test]
    async fn logout_after_oidc_login_treats_http_revocation_endpoint_as_harmless() {
        // The mock provider is http: the SDK refuses to revoke on it, before any request.
        let server = server_with_oidc().await;
        let dir = tempfile::tempdir().unwrap();
        let opener = Arc::new(RecordingOpener::default());
        let (ctx, mut rx) = ctx_with_opener(dir.path(), opener.clone());
        let handler = SessionHandler::default();
        oidc_login_once(&handler, &ctx, &mut rx, &opener, &server).await;
        let client = ctx.client().expect("signed in");

        let err = client.logout().await.expect_err("http revocation");

        assert!(login::is_insecure_revocation(&err), "{err:?}");
        // The sign-out itself still completes and erases the account.
        handler
            .handle(
                SessionCmd::Logout {
                    request: RequestId::next(),
                },
                &ctx,
            )
            .await;
        assert!(ctx.client().is_none());
        assert!(store::load_all(&ctx).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn login_oidc_sign_up_asks_the_provider_for_account_creation() {
        let server = server_with_oidc().await;
        let dir = tempfile::tempdir().unwrap();
        let opener = Arc::new(RecordingOpener::default());
        let (ctx, mut rx) = ctx_with_opener(dir.path(), opener.clone());
        let request = RequestId::next();
        let handler = SessionHandler::default();
        let cmd = SessionCmd::LoginOidc {
            request,
            homeserver_url: server.server().uri(),
            sign_up: true,
        };

        tokio::join!(handler.handle(cmd, &ctx), async {
            let waiting = await_event(&mut rx, TIMEOUT, waiting_for_browser(request)).await;
            assert!(waiting.is_some(), "no waiting event");
            let opened = opener.opened();
            assert!(
                opened[0]
                    .query_pairs()
                    .any(|(key, value)| key == "prompt" && value == "create"),
                "{}",
                opened[0]
            );
            finish_in_browser(&opened[0], &[("code", "abc")]).await;
        });

        let got = await_event(&mut rx, TIMEOUT, logged_in(request)).await;
        assert!(got.is_some(), "no LoggedIn event");
    }

    #[tokio::test]
    async fn login_oidc_state_mismatch_fails_and_stores_nothing() {
        let server = server_with_oidc().await;
        let dir = tempfile::tempdir().unwrap();
        let opener = Arc::new(RecordingOpener::default());
        let (ctx, mut rx) = ctx_with_opener(dir.path(), opener.clone());
        let request = RequestId::next();
        let handler = SessionHandler::default();

        tokio::join!(handler.handle(oidc_cmd(request, &server), &ctx), async {
            await_event(&mut rx, TIMEOUT, waiting_for_browser(request)).await;
            let opened = opener.opened();
            finish_in_browser(&opened[0], &[("code", "abc"), ("state", "forged")]).await;
        });

        let got = await_event(
            &mut rx,
            TIMEOUT,
            |evt| matches!(evt, Event::Error { request: Some(r), .. } if *r == request),
        )
        .await;
        let Some(Event::Error { kind, .. }) = got else {
            panic!("no error event: {got:?}");
        };
        assert!(matches!(kind, ErrorKind::Other(_)), "{kind:?}");
        assert!(ctx.client().is_none());
        assert!(store::load_all(&ctx).await.unwrap().is_empty());
        assert!(!dir.path().join("data").join("accounts.json").exists());
    }

    #[tokio::test]
    async fn login_oidc_access_denied_maps_to_auth() {
        let server = server_with_oidc().await;
        let dir = tempfile::tempdir().unwrap();
        let opener = Arc::new(RecordingOpener::default());
        let (ctx, mut rx) = ctx_with_opener(dir.path(), opener.clone());
        let request = RequestId::next();
        let handler = SessionHandler::default();

        tokio::join!(handler.handle(oidc_cmd(request, &server), &ctx), async {
            await_event(&mut rx, TIMEOUT, waiting_for_browser(request)).await;
            finish_in_browser(&opener.opened()[0], &[("error", "access_denied")]).await;
        });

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
        assert!(store::load_all(&ctx).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn login_oidc_cancel_emits_login_cancelled_and_stores_nothing() {
        let server = server_with_oidc().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_opener(dir.path(), Arc::new(RecordingOpener::default()));
        let request = RequestId::next();
        let handler = SessionHandler::default();

        tokio::join!(handler.handle(oidc_cmd(request, &server), &ctx), async {
            assert!(
                await_event(&mut rx, TIMEOUT, waiting_for_browser(request))
                    .await
                    .is_some()
            );
            handler
                .handle(SessionCmd::CancelLogin { login: request }, &ctx)
                .await;
        });

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Session(SessionEvt::LoginCancelled { request: r }) if *r == request)
        })
        .await;
        assert!(got.is_some(), "no LoginCancelled event");
        assert!(ctx.client().is_none());
        assert!(store::load_all(&ctx).await.unwrap().is_empty());
        assert!(!dir.path().join("data").join("accounts.json").exists());
        assert!(!handler.pending.cancel(request));
    }

    #[tokio::test]
    async fn login_oidc_times_out_with_error() {
        let server = server_with_oidc().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_opener(dir.path(), Arc::new(RecordingOpener::default()));
        let request = RequestId::next();
        let handler = SessionHandler::default();

        // Nobody plays the browser: the injected time limit is what ends the login.
        login_oidc(
            request,
            server.server().uri(),
            false,
            &ctx,
            &handler.lock,
            &handler.pending,
            Duration::from_millis(1),
        )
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
                kind: ErrorKind::Other("login timed out".to_owned()),
            })
        );
        assert!(ctx.client().is_none());
        assert!(!handler.pending.cancel(request));
        assert!(store::load_all(&ctx).await.unwrap().is_empty());
        assert!(!dir.path().join("data").join("accounts.json").exists());
    }

    #[tokio::test]
    async fn login_oidc_url_open_failure_emits_url_event_and_keeps_waiting() {
        let server = server_with_oidc().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_opener(dir.path(), Arc::new(FailingOpener));
        let request = RequestId::next();
        let handler = SessionHandler::default();

        let ((), (failed, waiting)) = tokio::join!(
            handler.handle(oidc_cmd(request, &server), &ctx),
            async {
                let failed = await_event(&mut rx, TIMEOUT, |evt| {
                    matches!(evt, Event::Session(SessionEvt::LoginBrowserOpenFailed { request: r, .. }) if *r == request)
                })
                .await;
                let waiting = await_event(&mut rx, TIMEOUT, waiting_for_browser(request)).await;
                // The user finishes by hand, with the URL the UI showed.
                let Some(Event::Session(SessionEvt::LoginBrowserOpenFailed { url, .. })) = &failed
                else {
                    panic!("no open-failed event: {failed:?}");
                };
                finish_in_browser(&Url::parse(url).unwrap(), &[("code", "abc")]).await;
                (failed, waiting)
            }
        );

        assert!(failed.is_some());
        assert_eq!(
            waiting,
            Some(Event::Session(SessionEvt::LoginWaitingForBrowser {
                request
            }))
        );
        let got = await_event(&mut rx, TIMEOUT, logged_in(request)).await;
        assert!(got.is_some(), "the login did not finish");
    }

    #[tokio::test]
    async fn login_oidc_rejected_when_already_logged_in() {
        let server = server_with_login().await;
        let dir = tempfile::tempdir().unwrap();
        let opener = Arc::new(RecordingOpener::default());
        let (ctx, mut rx) = ctx_with_opener(dir.path(), opener.clone());
        let handler = SessionHandler::default();
        handler
            .handle(
                SessionCmd::LoginPassword {
                    request: RequestId::next(),
                    homeserver_url: server.server().uri(),
                    username: "joe".to_owned(),
                    password: Password("secret".to_owned()),
                },
                &ctx,
            )
            .await;
        assert!(
            await_event(&mut rx, TIMEOUT, |evt| {
                matches!(evt, Event::Session(SessionEvt::LoggedIn { .. }))
            })
            .await
            .is_some()
        );
        let request = RequestId::next();

        handler.handle(oidc_cmd(request, &server), &ctx).await;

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
        assert!(opener.opened().is_empty());
    }

    /// A mock homeserver for a re-login of [`USER`]: discovery, registration, token exchange, and
    /// whoami answering with the saved user and device.
    async fn server_with_saved_device() -> MatrixMockServer {
        let server = MatrixMockServer::new().await;
        server.mock_versions().ok().mount().await;
        server.oauth().mock_server_metadata().ok().mount().await;
        server.oauth().mock_registration().ok().mount().await;
        server
            .oauth()
            .mock_token()
            .ok_with_tokens("oauth-access", "oauth-refresh")
            .mount()
            .await;
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/account/whoami"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "user_id": USER,
                "device_id": DEVICE,
            })))
            .mount(server.server())
            .await;
        server
    }

    /// Saves an OAuth account of [`USER`] on `ctx`'s store, with its store directory, as a login
    /// does.
    async fn seed_oauth_account(ctx: &CoreCtx, homeserver: &str) {
        let saved = SavedSession {
            user_id: USER.to_owned(),
            device_id: DEVICE.to_owned(),
            homeserver_url: homeserver.to_owned(),
            access_token: "saved-token".to_owned(),
            refresh_token: Some("saved-refresh".to_owned()),
            oauth_client_id: Some("client-id".to_owned()),
        };
        store::save(ctx, &saved, &store::new_passphrase())
            .await
            .unwrap();
        tokio::fs::create_dir_all(store::store_dir(&ctx.config().data_dir, USER))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn reauth_oidc_keeps_device_id_and_store() {
        let server = server_with_saved_device().await;
        let dir = tempfile::tempdir().unwrap();
        let opener = Arc::new(RecordingOpener::default());
        let (ctx, mut rx) = ctx_with_opener(dir.path(), opener.clone());
        seed_oauth_account(&ctx, &server.server().uri()).await;
        // A file of the store stands for the device keys: a re-login must keep it.
        let marker = store::store_dir(&ctx.config().data_dir, USER).join("marker");
        tokio::fs::write(&marker, b"device keys").await.unwrap();
        let (_, passphrase, _) = store::load_all(&ctx).await.unwrap().remove(0);
        let request = RequestId::next();
        let handler = SessionHandler::default();

        tokio::join!(
            handler.handle(SessionCmd::ReauthOidc { request }, &ctx),
            async {
                let waiting = await_event(&mut rx, TIMEOUT, waiting_for_browser(request)).await;
                assert!(waiting.is_some(), "no waiting event");
                let opened = opener.opened();
                // The authorization asks the server for the saved device.
                assert!(
                    opened[0]
                        .query_pairs()
                        .any(|(_, value)| value.contains(DEVICE)),
                    "{}",
                    opened[0]
                );
                finish_in_browser(&opened[0], &[("code", "abc")]).await;
            }
        );

        let got = await_event(&mut rx, TIMEOUT, logged_in(request)).await;
        let Some(Event::Session(SessionEvt::LoggedIn { account, .. })) = got else {
            panic!("no LoggedIn event: {got:?}");
        };
        assert_eq!(account.user_id.as_str(), USER);
        assert_eq!(account.device_id.as_str(), DEVICE);
        assert!(ctx.client().is_some());
        let saved = store::load_all(&ctx).await.unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].1, passphrase, "the store passphrase changed");
        assert!(saved[0].0.oauth_client_id.is_some());
        assert!(marker.exists(), "the store was replaced");
        // The re-login holds the account; stopping the core releases it.
        assert!(ctx.config().shared.claim(USER).is_none());
        ctx.abort_all_tasks();
        assert!(ctx.config().shared.claim(USER).is_some());
        ctx.set_client(None);
    }

    #[tokio::test]
    async fn reauth_oidc_refused_when_account_open_keeps_saved_device() {
        // The refused re-login must not revoke the saved device: no server logout is expected.
        let server = server_with_saved_device().await;
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/logout"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(0)
            .mount(server.server())
            .await;
        let dir = tempfile::tempdir().unwrap();
        let shared = crate::shared::SharedStores::new(&dir.path().join("data"));
        let opener = Arc::new(RecordingOpener::default());
        let config = crate::ports::CoreConfig {
            shared: shared.clone(),
            url_opener: opener.clone(),
            ..test_util::test_config(dir.path())
        };
        let (events, mut rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(config, events);
        seed_oauth_account(&ctx, &server.server().uri()).await;
        let marker = store::store_dir(&ctx.config().data_dir, USER).join("marker");
        tokio::fs::write(&marker, b"device keys").await.unwrap();
        // Another core of the process has the account open.
        let _open_elsewhere = shared.claim(USER).unwrap();
        let request = RequestId::next();
        let handler = SessionHandler::default();

        tokio::join!(
            handler.handle(SessionCmd::ReauthOidc { request }, &ctx),
            async {
                let waiting = await_event(&mut rx, TIMEOUT, waiting_for_browser(request)).await;
                assert!(waiting.is_some(), "no waiting event");
                finish_in_browser(&opener.opened()[0], &[("code", "abc")]).await;
            }
        );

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
                kind: ErrorKind::Other("account already open".to_owned()),
            })
        );
        assert!(ctx.client().is_none());
        assert!(marker.exists(), "the store was touched");
        assert!(store::read_session(&ctx, USER).await.unwrap().is_some());
    }

    #[tokio::test]
    async fn reauth_oidc_cancel_emits_login_cancelled_and_keeps_soft_logout_state() {
        let server = server_with_saved_device().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_opener(dir.path(), Arc::new(RecordingOpener::default()));
        seed_oauth_account(&ctx, &server.server().uri()).await;
        let before = store::read_session(&ctx, USER).await.unwrap().unwrap();
        let request = RequestId::next();
        let handler = SessionHandler::default();

        tokio::join!(
            handler.handle(SessionCmd::ReauthOidc { request }, &ctx),
            async {
                assert!(
                    await_event(&mut rx, TIMEOUT, waiting_for_browser(request))
                        .await
                        .is_some()
                );
                handler
                    .handle(SessionCmd::CancelLogin { login: request }, &ctx)
                    .await;
            }
        );

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Session(SessionEvt::LoginCancelled { request: r }) if *r == request)
        })
        .await;
        assert!(got.is_some(), "no LoginCancelled event");
        // The soft-logged-out state stays: no client, the account and its keyring entry kept.
        assert!(ctx.client().is_none());
        assert_eq!(store::load_all(&ctx).await.unwrap().len(), 1);
        let after = store::read_session(&ctx, USER).await.unwrap().unwrap();
        assert!(after == before, "the saved session changed");
    }

    #[test]
    fn check_redirect_accepts_matching_state() {
        assert!(check_redirect("code=abc&state=xyz", "xyz").is_ok());
    }

    #[test]
    fn check_redirect_rejects_wrong_or_missing_state() {
        assert!(matches!(
            check_redirect("code=abc&state=other", "xyz"),
            Err(SessionError::OidcStateMismatch)
        ));
        assert!(matches!(
            check_redirect("code=abc", "xyz"),
            Err(SessionError::OidcStateMismatch)
        ));
    }
}
