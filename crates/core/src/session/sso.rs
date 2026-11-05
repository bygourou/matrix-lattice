//! Login through the system browser with an SSO identity provider (`m.login.sso`). The SDK runs a
//! loopback server for the redirect and exchanges the login token it gets; the session is then
//! installed like a password login.

use std::sync::Arc;
use std::time::Duration;

use url::Url;

use crate::api::session::Account;
use crate::api::{Area, ErrorKind, Event, RequestId, SessionEvt};
use crate::ctx::CoreCtx;
use crate::ports::UrlOpener;

use super::browser_login::{self, Outcome, PendingLogins};
use super::login;
use super::store;
use super::{SessionError, SessionLock};

/// How a browser login ended, when it did not fail.
enum Finished {
    LoggedIn(Account),
    Cancelled,
}

/// Handles `SessionCmd::LoginSso`: answers `LoggedIn`, `LoginCancelled` or an error. While the
/// user is in the browser the session lock is not held, so other commands (logout, cancel) run.
/// The flow runs in its own task, so a panic in it still gets the request an error answer.
pub(super) async fn login_sso(
    request: RequestId,
    homeserver_url: String,
    provider_id: Option<String>,
    ctx: &CoreCtx,
    lock: &SessionLock,
    pending: &PendingLogins,
    timeout: Duration,
) {
    let flow = tokio::spawn(sso_login(
        request,
        homeserver_url,
        provider_id,
        ctx.clone(),
        lock.clone(),
        pending.clone(),
        timeout,
    ));
    let finished = match flow.await {
        Ok(finished) => finished,
        Err(err) => {
            tracing::error!(error = %err, "the SSO login task failed");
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
            tracing::warn!(error = %err, "SSO login failed");
            ctx.error(Area::Session, Some(request), err.kind());
        }
    }
}

/// The login flow. The session lock is held only for the checks at the start and for the
/// install at the end.
async fn sso_login(
    request: RequestId,
    homeserver_url: String,
    provider_id: Option<String>,
    ctx: CoreCtx,
    lock: SessionLock,
    pending: PendingLogins,
    timeout: Duration,
) -> Result<Finished, SessionError> {
    {
        let _guard = lock.lock().await;
        if ctx.client().is_some() {
            return Err(SessionError::AlreadyLoggedIn);
        }
        // Before any store is opened: finish the erases a previous logout could not do.
        store::erase_pending(&ctx.config().data_dir).await;
    }

    // Registered before the client is built, so a cancel sent from now on is not lost.
    let (registration, cancelled) = pending.register(request);
    let login_client = store::client_builder(login::exclude_insecure_devices(&ctx).await)
        .homeserver_url(homeserver_url.as_str())
        .build()
        .await?;

    let ctx_ref = &ctx;
    let opener = Arc::clone(ctx.url_opener());
    let builder = login_client
        .matrix_auth()
        .login_sso(move |sso_url: String| async move {
            open_browser(ctx_ref, opener, request, sso_url).await;
            Ok(())
        })
        .initial_device_display_name(brand::APP_NAME)
        .request_refresh_token();
    let builder = match provider_id.as_deref() {
        Some(id) => builder.identity_provider_id(id),
        None => builder,
    };

    // Accepted window: a cancel or the time limit that lands while the final token exchange
    // (POST /login) is in flight drops that request. If the server already created the device,
    // it stays unrevoked on the server until the user removes it there.
    let outcome = browser_login::run_cancellable(request, cancelled, timeout, builder.send()).await;
    drop(registration);
    match outcome {
        Outcome::Done(result) => {
            result.map_err(SessionError::Login)?;
        }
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
    let account = login::install_login(&ctx, &login_client, &lock).await?;
    Ok(Finished::LoggedIn(account))
}

/// Opens the SSO page in the system browser, then tells the UI to wait for the user. When the
/// browser cannot be opened, the URL is sent so the user can copy it, and the login keeps waiting.
async fn open_browser(
    ctx: &CoreCtx,
    opener: Arc<dyn UrlOpener>,
    request: RequestId,
    sso_url: String,
) {
    if !try_open(opener, &sso_url).await {
        ctx.emit(Event::Session(SessionEvt::LoginBrowserOpenFailed {
            request,
            url: sso_url,
        }));
    }
    ctx.emit(Event::Session(SessionEvt::LoginWaitingForBrowser {
        request,
    }));
}

/// Whether the system browser was started on `url`. The opener may block, so it runs on a
/// blocking thread.
async fn try_open(opener: Arc<dyn UrlOpener>, url: &str) -> bool {
    let url = match Url::parse(url) {
        Ok(url) => url,
        Err(err) => {
            tracing::warn!(error = %err, "the SSO URL is not valid");
            return false;
        }
    };
    match tokio::task::spawn_blocking(move || opener.open(&url)).await {
        Ok(Ok(())) => true,
        Ok(Err(err)) => {
            tracing::warn!(error = %err, "opening the browser failed");
            false
        }
        Err(err) => {
            tracing::warn!(error = %err, "opening the browser failed");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::json;
    use tokio::sync::broadcast;
    use url::Url;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::session::Password;
    use crate::api::{ErrorKind, SessionCmd};
    use crate::ctx::AreaHandler;
    use crate::ports::PortError;
    use crate::session::SessionHandler;
    use crate::test_util::{self, RecordingOpener, await_event};

    const TIMEOUT: Duration = Duration::from_secs(5);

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

    /// A mock homeserver that answers the version check and any login.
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

    fn sso_cmd(
        request: RequestId,
        server: &MatrixMockServer,
        provider: Option<&str>,
    ) -> SessionCmd {
        SessionCmd::LoginSso {
            request,
            homeserver_url: server.server().uri(),
            provider_id: provider.map(str::to_owned),
        }
    }

    fn waiting_for_browser(request: RequestId) -> impl FnMut(&Event) -> bool {
        move |evt| matches!(evt, Event::Session(SessionEvt::LoginWaitingForBrowser { request: r }) if *r == request)
    }

    /// Plays the browser: follows the SSO redirect with a login token, as the homeserver does once
    /// the user has signed in. The SDK's loopback server then receives the token.
    async fn finish_in_browser(sso_url: &Url) {
        let redirect = sso_url
            .query_pairs()
            .find(|(key, _)| key == "redirectUrl")
            .map(|(_, value)| value.into_owned())
            .expect("the SSO URL names no redirect");
        let mut redirect = Url::parse(&redirect).unwrap();
        redirect.query_pairs_mut().append_pair("loginToken", "abc");
        reqwest::get(redirect).await.unwrap();
    }

    #[tokio::test]
    async fn login_sso_opens_browser_and_logs_in() {
        let server = server_with_login().await;
        let dir = tempfile::tempdir().unwrap();
        let opener = Arc::new(RecordingOpener::default());
        let (ctx, mut rx) = ctx_with_opener(dir.path(), opener.clone());
        let request = RequestId::next();
        let handler = SessionHandler::default();

        let ((), waiting) = tokio::join!(
            handler.handle(sso_cmd(request, &server, None), &ctx),
            async {
                let waiting = await_event(&mut rx, TIMEOUT, waiting_for_browser(request)).await;
                let opened = opener.opened();
                assert_eq!(opened.len(), 1);
                assert!(
                    opened[0]
                        .path()
                        .ends_with("/_matrix/client/v3/login/sso/redirect")
                );
                finish_in_browser(&opened[0]).await;
                waiting
            }
        );

        assert_eq!(
            waiting,
            Some(Event::Session(SessionEvt::LoginWaitingForBrowser {
                request
            }))
        );
        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Session(SessionEvt::LoggedIn { request: r, .. }) if *r == request)
        })
        .await;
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

    #[tokio::test]
    async fn login_sso_passes_provider_id() {
        let server = server_with_login().await;
        let dir = tempfile::tempdir().unwrap();
        let opener = Arc::new(RecordingOpener::default());
        let (ctx, mut rx) = ctx_with_opener(dir.path(), opener.clone());
        let request = RequestId::next();
        let handler = SessionHandler::default();

        tokio::join!(
            handler.handle(sso_cmd(request, &server, Some("idp-test")), &ctx),
            async {
                await_event(&mut rx, TIMEOUT, waiting_for_browser(request)).await;
                let opened = opener.opened();
                assert!(
                    opened[0].path().ends_with("/login/sso/redirect/idp-test"),
                    "{}",
                    opened[0]
                );
                finish_in_browser(&opened[0]).await;
            }
        );

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Session(SessionEvt::LoggedIn { request: r, .. }) if *r == request)
        })
        .await;
        assert!(got.is_some(), "no LoggedIn event");
    }

    #[tokio::test]
    async fn login_sso_url_open_failure_emits_url_event_and_keeps_waiting() {
        let server = server_with_login().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_opener(dir.path(), Arc::new(FailingOpener));
        let request = RequestId::next();
        let handler = SessionHandler::default();

        let ((), (failed, waiting)) = tokio::join!(
            handler.handle(sso_cmd(request, &server, None), &ctx),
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
                finish_in_browser(&Url::parse(url).unwrap()).await;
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
        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Session(SessionEvt::LoggedIn { request: r, .. }) if *r == request)
        })
        .await;
        assert!(got.is_some(), "the login did not finish");
    }

    #[tokio::test]
    async fn login_sso_cancel_emits_login_cancelled_and_stores_nothing() {
        // No login mock: a login attempt after the cancel would fail the test.
        let server = MatrixMockServer::new().await;
        server.mock_versions().ok().mount().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_opener(dir.path(), Arc::new(RecordingOpener::default()));
        let request = RequestId::next();
        let handler = SessionHandler::default();

        tokio::join!(
            handler.handle(sso_cmd(request, &server, None), &ctx),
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
        assert!(ctx.client().is_none());
        assert!(store::load_all(&ctx).await.unwrap().is_empty());
        assert!(!dir.path().join("data").join("accounts.json").exists());
        assert!(!handler.pending.cancel(request));
    }

    #[tokio::test]
    async fn login_sso_loses_race_to_password_login_and_revokes_its_device() {
        let server = server_with_login().await;
        expect_logout(&server, 1).await;
        let dir = tempfile::tempdir().unwrap();
        let opener = Arc::new(RecordingOpener::default());
        let (ctx, mut rx) = ctx_with_opener(dir.path(), opener.clone());
        let handler = SessionHandler::default();
        let sso = RequestId::next();
        let password = RequestId::next();

        tokio::join!(handler.handle(sso_cmd(sso, &server, None), &ctx), async {
            await_event(&mut rx, TIMEOUT, waiting_for_browser(sso)).await;
            // The password login runs while the SSO login waits in the browser.
            handler
                .handle(
                    SessionCmd::LoginPassword {
                        request: password,
                        homeserver_url: server.server().uri(),
                        username: "joe".to_owned(),
                        password: Password("secret".to_owned()),
                    },
                    &ctx,
                )
                .await;
            finish_in_browser(&opener.opened()[0]).await;
        });

        let got = await_event(
            &mut rx,
            TIMEOUT,
            |evt| matches!(evt, Event::Error { request: Some(r), .. } if *r == sso),
        )
        .await;
        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Session,
                request: Some(sso),
                kind: ErrorKind::Other("already logged in".to_owned()),
            })
        );
        // Only the password login is stored; the SSO device was revoked (expect_logout checks it).
        assert_eq!(store::load_all(&ctx).await.unwrap().len(), 1);
        assert!(ctx.client().is_some());
    }

    #[tokio::test]
    async fn login_sso_times_out_with_error() {
        let server = server_with_login().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_opener(dir.path(), Arc::new(RecordingOpener::default()));
        let request = RequestId::next();
        let handler = SessionHandler::default();

        // Nobody plays the browser: the injected time limit is what ends the login.
        login_sso(
            request,
            server.server().uri(),
            None,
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
    async fn login_sso_rejected_when_already_logged_in() {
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

        handler.handle(sso_cmd(request, &server, None), &ctx).await;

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
}
