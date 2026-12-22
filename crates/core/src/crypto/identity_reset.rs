//! Identity reset (4.2b): UIA password step or OAuth browser step, with cancel.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use matrix_sdk::Client;
use matrix_sdk::encryption::CrossSigningResetAuthType;
use matrix_sdk::encryption::recovery::{IdentityResetHandle, RecoveryError};
use matrix_sdk::ruma::api::client::uiaa::{AuthData, Password};
use matrix_sdk::ruma::api::error::ErrorKind as MatrixErrorKind;
use tokio::sync::watch;
use tokio::task::AbortHandle;
use url::Url;

use crate::api::crypto::{CryptoEvt, SecretString};
use crate::api::{Area, ErrorKind, Event, RequestId};
use crate::ctx::CoreCtx;

use super::CryptoError;
use super::status::{Nudge, after_trust_change};

/// Pending resets, per request (task state of the handler, never a static).
/// Cheap to clone: the browser-polling task keeps a clone to remove its entry when it ends.
#[derive(Debug, Default, Clone)]
pub(super) struct Pending(Arc<Mutex<HashMap<RequestId, Reset>>>);

/// One reset waiting for the user.
#[derive(Debug)]
struct Reset {
    handle: Arc<IdentityResetHandle>,
    step: Step,
}

/// What the reset waits for.
#[derive(Debug)]
enum Step {
    /// The server wants the password. `session` is the UIA session to send back.
    Password { session: Option<String> },
    /// The approval page is open. The polling task ends on approval, error, timeout or
    /// cancel; `poll` is `None` only between the insert and the spawn.
    Browser { poll: Option<AbortHandle> },
}

/// Handles `CryptoCmd::ResetIdentity`.
pub(super) async fn start(request: RequestId, pending: &Pending, nudge: &Nudge, ctx: &CoreCtx) {
    // Subscribed before the client is read: any later change (logout, new client) ends the reset.
    let mut changes = ctx.client_changes();
    drop(changes.borrow_and_update());
    let Some(client) = client_or_report(request, ctx) else {
        return;
    };
    let handle = match client.encryption().recovery().reset_identity().await {
        Ok(Some(handle)) => Arc::new(handle),
        Ok(None) => {
            after_trust_change(&client, nudge).await;
            ctx.emit(Event::Crypto(CryptoEvt::IdentityResetDone { request }));
            return;
        }
        Err(err) => {
            report(request, ctx, CryptoError::from(err));
            return;
        }
    };
    let auth_type = handle.auth_type().clone();
    match auth_type {
        CrossSigningResetAuthType::Uiaa(info) => {
            pending.insert(
                request,
                Reset {
                    handle,
                    step: Step::Password {
                        session: Some(info.session().to_owned()),
                    },
                },
            );
            ctx.emit(Event::Crypto(CryptoEvt::IdentityResetNeedsPassword {
                request,
            }));
            // The handle belongs to the old client: forget it when the client changes.
            let pending = pending.clone();
            tokio::spawn(async move {
                client_changed(changes).await;
                pending.remove(request);
            });
        }
        CrossSigningResetAuthType::OAuth(info) => {
            start_browser(
                request,
                handle,
                &info.approval_url,
                changes,
                pending,
                nudge,
                ctx,
            )
            .await;
        }
    }
}

/// Opens the approval page and waits for it in a task, so the handler returns at once.
async fn start_browser(
    request: RequestId,
    handle: Arc<IdentityResetHandle>,
    url: &Url,
    changes: watch::Receiver<Option<Client>>,
    pending: &Pending,
    nudge: &Nudge,
    ctx: &CoreCtx,
) {
    if let Err(err) = ctx.url_opener().open(url) {
        tracing::warn!(error = %err, "could not open the identity reset approval page");
        ctx.error(
            Area::Crypto,
            Some(request),
            ErrorKind::Other("could not open the approval page".to_owned()),
        );
        handle.cancel().await;
        return;
    }
    pending.insert(
        request,
        Reset {
            handle: handle.clone(),
            step: Step::Browser { poll: None },
        },
    );
    ctx.emit(Event::Crypto(CryptoEvt::IdentityResetNeedsBrowser {
        request,
    }));
    let poll = spawn_poll(
        request,
        handle,
        changes,
        pending.clone(),
        nudge.clone(),
        ctx.clone(),
    );
    if !pending.attach_poll(request, poll.clone()) {
        // Cancelled while the task was being spawned: nothing must keep polling.
        poll.abort();
    }
}

/// Waits for the approval, then completes the reset and forgets the request. Stops early on
/// logout, and then forgets the request without a word.
fn spawn_poll(
    request: RequestId,
    handle: Arc<IdentityResetHandle>,
    changes: watch::Receiver<Option<Client>>,
    pending: Pending,
    nudge: Nudge,
    ctx: CoreCtx,
) -> AbortHandle {
    tokio::spawn(async move {
        // matrix-sdk 0.20 wants the OAuth session back (it used to poll with no auth at all).
        let auth = match handle.auth_type() {
            CrossSigningResetAuthType::OAuth(info) => info.as_auth_data(),
            CrossSigningResetAuthType::Uiaa(info) => AuthData::FallbackAcknowledgement(
                matrix_sdk::ruma::api::client::uiaa::FallbackAcknowledgement::new(
                    info.session().to_owned(),
                ),
            ),
        };
        let outcome = tokio::select! {
            outcome = handle.reset(auth) => outcome,
            () = client_changed(changes) => {
                pending.remove(request);
                return;
            }
        };
        if !pending.remove(request) {
            // Cancelled while the server answered: the request is over, stay silent.
            return;
        }
        match outcome {
            Ok(()) => {
                if let Some(client) = ctx.client() {
                    after_trust_change(&client, &nudge).await;
                }
                ctx.emit(Event::Crypto(CryptoEvt::IdentityResetDone { request }));
            }
            Err(err) => report(request, &ctx, CryptoError::from(err)),
        }
    })
    .abort_handle()
}

/// Resolves when the client is cleared or replaced since `changes` was last marked seen.
async fn client_changed(mut changes: watch::Receiver<Option<Client>>) {
    // An error means the channel closed (core gone): the reset is over too.
    let _ = changes.changed().await;
}

/// Handles `CryptoCmd::ResetIdentityPassword`.
pub(super) async fn password(
    request: RequestId,
    password: SecretString,
    pending: &Pending,
    nudge: &Nudge,
    ctx: &CoreCtx,
) {
    let Some((handle, session)) = pending.password_target(request) else {
        ctx.error(Area::Crypto, Some(request), no_pending());
        return;
    };
    let Some(client) = client_or_report(request, ctx) else {
        return;
    };
    let Some(user_id) = client.user_id() else {
        report(request, ctx, CryptoError::NoClient);
        return;
    };
    let mut auth = Password::new(user_id.to_owned().into(), password.expose().to_owned());
    auth.session = session;
    match handle.reset(AuthData::Password(auth)).await {
        Ok(()) => {
            if pending.remove(request) {
                after_trust_change(&client, nudge).await;
                ctx.emit(Event::Crypto(CryptoEvt::IdentityResetDone { request }));
            }
        }
        Err(err) => {
            tracing::warn!(error = %err, "identity reset with password failed");
            if !pending.is_pending(request) {
                // Cancelled while the password was checked: stay silent.
                return;
            }
            // The handle stays pending: the UI can send the password again.
            let kind = if is_wrong_password(&err) {
                ErrorKind::Auth
            } else {
                CryptoError::from(err).kind()
            };
            ctx.error(Area::Crypto, Some(request), kind);
        }
    }
}

/// Handles `CryptoCmd::CancelIdentityReset`. An unknown request is a no-op.
pub(super) async fn cancel(request: RequestId, pending: &Pending, ctx: &CoreCtx) {
    if let Some(Reset { handle, step }) = pending.take(request) {
        if let Step::Browser { poll: Some(poll) } = step {
            poll.abort();
        }
        handle.cancel().await;
    }
    ctx.emit(Event::Crypto(CryptoEvt::IdentityResetCancelled { request }));
}

impl Pending {
    fn lock(&self) -> MutexGuard<'_, HashMap<RequestId, Reset>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn insert(&self, request: RequestId, reset: Reset) {
        self.lock().insert(request, reset);
    }

    fn take(&self, request: RequestId) -> Option<Reset> {
        self.lock().remove(&request)
    }

    /// Forgets the request. `true` only when this call removed it: a cancelled request is
    /// already gone, and its late results must stay silent.
    fn remove(&self, request: RequestId) -> bool {
        self.lock().remove(&request).is_some()
    }

    fn is_pending(&self, request: RequestId) -> bool {
        self.lock().contains_key(&request)
    }

    /// The handle and UIA session of a reset waiting for the password.
    fn password_target(
        &self,
        request: RequestId,
    ) -> Option<(Arc<IdentityResetHandle>, Option<String>)> {
        match self.lock().get(&request) {
            Some(Reset {
                handle,
                step: Step::Password { session },
            }) => Some((handle.clone(), session.clone())),
            _ => None,
        }
    }

    /// Records the polling task of a browser reset. `false` when the request is gone.
    fn attach_poll(&self, request: RequestId, poll: AbortHandle) -> bool {
        match self.lock().get_mut(&request) {
            Some(Reset {
                step: Step::Browser { poll: slot },
                ..
            }) => {
                *slot = Some(poll);
                true
            }
            _ => false,
        }
    }
}

/// The logged-in client, or an error event for `request` when there is none.
fn client_or_report(request: RequestId, ctx: &CoreCtx) -> Option<Client> {
    let client = ctx.client();
    if client.is_none() {
        ctx.error(Area::Crypto, Some(request), CryptoError::NoClient.kind());
    }
    client
}

/// Logs a failed reset (the error text never holds the password) and tells the UI.
fn report(request: RequestId, ctx: &CoreCtx, err: CryptoError) {
    tracing::warn!(error = %err, "identity reset failed");
    ctx.error(Area::Crypto, Some(request), err.kind());
}

/// The server refused the password: a UIA error body, or `M_FORBIDDEN`.
fn is_wrong_password(err: &RecoveryError) -> bool {
    let RecoveryError::Sdk(err) = err else {
        return false;
    };
    err.as_uiaa_response()
        .is_some_and(|info| info.auth_error.is_some())
        || matches!(
            err.client_api_error_kind(),
            Some(MatrixErrorKind::Forbidden)
        )
}

fn no_pending() -> ErrorKind {
    ErrorKind::Other("no pending identity reset".to_owned())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use serde_json::{Value, json};
    use wiremock::matchers::{method, path, path_regex};
    use wiremock::{Mock, Request, Respond, ResponseTemplate};

    use super::*;
    use crate::Core;
    use crate::api::{Command, CryptoCmd};
    use crate::test_util::{self, RecordingOpener, await_event};

    use super::super::test_support::{ctx_with_client, ctx_with_opener, drain};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;

    const PASSWORD: &str = "correct horse";
    const APPROVAL: &str = "https://auth.example.org/approve";

    /// Refuses the first upload with a password challenge. A retry with `auth` is accepted
    /// when its password is `password`, refused otherwise. Every body is recorded.
    struct PasswordGate {
        password: &'static str,
        bodies: Arc<Mutex<Vec<Value>>>,
    }

    impl Respond for PasswordGate {
        fn respond(&self, request: &Request) -> ResponseTemplate {
            let body: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
            let auth = body.get("auth").cloned();
            self.bodies
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(body);
            match auth {
                None => password_challenge(None),
                Some(auth) if auth["password"] == self.password => {
                    ResponseTemplate::new(200).set_body_json(json!({}))
                }
                Some(_) => password_challenge(Some("Invalid password")),
            }
        }
    }

    fn password_challenge(error: Option<&str>) -> ResponseTemplate {
        let mut body = json!({
            "session": "s",
            "flows": [{"stages": ["m.login.password"]}],
            "params": {},
        });
        if let Some(error) = error {
            body["errcode"] = json!("M_FORBIDDEN");
            body["error"] = json!(error);
        }
        ResponseTemplate::new(401).set_body_json(body)
    }

    /// Refuses every upload with an OAuth approval challenge until `approved` is set, then
    /// accepts them: the user approved in the browser.
    struct OAuthChallenge {
        approved: Arc<AtomicBool>,
    }

    impl Respond for OAuthChallenge {
        fn respond(&self, _: &Request) -> ResponseTemplate {
            if self.approved.load(Ordering::SeqCst) {
                return ResponseTemplate::new(200).set_body_json(json!({}));
            }
            ResponseTemplate::new(401).set_body_json(json!({
                "session": "s",
                "flows": [{"stages": ["m.oauth"]}],
                "params": {"m.oauth": {"url": APPROVAL}},
            }))
        }
    }

    /// A logged-in client whose device signing upload is answered by `uploads`. Only the
    /// mocks a reset needs are mounted; account data is accepted and not stored.
    async fn client_answering_uploads(
        uploads: impl Respond + 'static,
    ) -> (MatrixMockServer, Client) {
        let server = MatrixMockServer::new().await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/user/[^/]+/account_data/[^/]+$",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .mount(server.server())
            .await;
        Mock::given(method("GET"))
            .and(path_regex(
                r"^/_matrix/client/v3/user/[^/]+/account_data/[^/]+$",
            ))
            .respond_with(ResponseTemplate::new(404).set_body_json(json!({
                "errcode": "M_NOT_FOUND",
                "error": "Account data not found"
            })))
            .mount(server.server())
            .await;
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/keys/device_signing/upload"))
            .respond_with(uploads)
            .mount(server.server())
            .await;
        server.mock_upload_keys().ok().mount().await;
        server.mock_query_keys().ok().mount().await;
        server
            .mock_upload_cross_signing_signatures()
            .ok()
            .mount()
            .await;
        server.mock_add_room_keys_version().ok().mount().await;
        server.mock_delete_room_keys_version().ok().mount().await;
        server.mock_room_keys_version().none().mount().await;
        let client = server.client_builder().build().await;
        (server, client)
    }

    fn cancelled(request: RequestId) -> Event {
        Event::Crypto(CryptoEvt::IdentityResetCancelled { request })
    }

    fn done(request: RequestId) -> Event {
        Event::Crypto(CryptoEvt::IdentityResetDone { request })
    }

    #[tokio::test]
    async fn reset_fails_without_client() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_client(dir.path(), None);
        let request = RequestId::next();

        start(request, &Pending::default(), &Nudge::default(), &ctx).await;

        assert_eq!(
            drain(&mut rx),
            vec![Event::Error {
                area: Area::Crypto,
                request: Some(request),
                kind: ErrorKind::Auth,
            }]
        );
    }

    #[tokio::test]
    async fn cancel_unknown_request_emits_cancelled() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_client(dir.path(), None);
        let request = RequestId::next();

        cancel(request, &Pending::default(), &ctx).await;

        assert_eq!(drain(&mut rx), vec![cancelled(request)]);
    }

    #[tokio::test]
    async fn password_without_pending_reports_error() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_client(dir.path(), None);
        let request = RequestId::next();

        password(
            request,
            SecretString::from(PASSWORD),
            &Pending::default(),
            &Nudge::default(),
            &ctx,
        )
        .await;

        assert_eq!(
            drain(&mut rx),
            vec![Event::Error {
                area: Area::Crypto,
                request: Some(request),
                kind: ErrorKind::Other("no pending identity reset".to_owned()),
            }]
        );
    }

    #[tokio::test]
    async fn reset_completes_without_auth_when_the_server_accepts() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client) =
            client_answering_uploads(ResponseTemplate::new(200).set_body_json(json!({}))).await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
        let request = RequestId::next();

        start(request, &Pending::default(), &Nudge::default(), &ctx).await;

        assert_eq!(drain(&mut rx), vec![done(request)]);
    }

    #[tokio::test]
    async fn reset_asks_password_on_uia() {
        let dir = tempfile::tempdir().unwrap();
        let bodies = Arc::default();
        let (_server, client) = client_answering_uploads(PasswordGate {
            password: PASSWORD,
            bodies,
        })
        .await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
        let request = RequestId::next();

        start(request, &Pending::default(), &Nudge::default(), &ctx).await;

        assert_eq!(
            drain(&mut rx),
            vec![Event::Crypto(CryptoEvt::IdentityResetNeedsPassword {
                request
            })]
        );
    }

    #[tokio::test]
    async fn reset_completes_after_password() {
        let dir = tempfile::tempdir().unwrap();
        let bodies = Arc::default();
        let (_server, client) = client_answering_uploads(PasswordGate {
            password: PASSWORD,
            bodies: Arc::clone(&bodies),
        })
        .await;
        let user_id = client
            .user_id()
            .map(|id| id.to_string())
            .unwrap_or_default();
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
        let pending = Pending::default();
        let request = RequestId::next();
        start(request, &pending, &Nudge::default(), &ctx).await;
        drain(&mut rx);

        password(
            request,
            SecretString::from(PASSWORD),
            &pending,
            &Nudge::default(),
            &ctx,
        )
        .await;

        assert_eq!(drain(&mut rx), vec![done(request)]);
        let sent = bodies
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let auth = sent
            .last()
            .and_then(|body| body.get("auth"))
            .cloned()
            .unwrap_or(Value::Null);
        assert_eq!(auth["type"], "m.login.password");
        assert_eq!(auth["session"], "s");
        assert_eq!(auth["identifier"]["user"], user_id);
    }

    #[tokio::test]
    async fn password_refused_keeps_the_reset_pending() {
        let dir = tempfile::tempdir().unwrap();
        let bodies = Arc::default();
        let (_server, client) = client_answering_uploads(PasswordGate {
            password: PASSWORD,
            bodies,
        })
        .await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
        let pending = Pending::default();
        let request = RequestId::next();
        start(request, &pending, &Nudge::default(), &ctx).await;
        drain(&mut rx);

        password(
            request,
            SecretString::from("wrong"),
            &pending,
            &Nudge::default(),
            &ctx,
        )
        .await;
        assert_eq!(
            drain(&mut rx),
            vec![Event::Error {
                area: Area::Crypto,
                request: Some(request),
                kind: ErrorKind::Auth,
            }]
        );

        password(
            request,
            SecretString::from(PASSWORD),
            &pending,
            &Nudge::default(),
            &ctx,
        )
        .await;
        assert_eq!(drain(&mut rx), vec![done(request)]);
    }

    #[tokio::test]
    async fn reset_opens_browser_for_oauth_and_cancel_ends_it() {
        let dir = tempfile::tempdir().unwrap();
        let approved = Arc::new(AtomicBool::new(false));
        let (_server, client) = client_answering_uploads(OAuthChallenge {
            approved: Arc::clone(&approved),
        })
        .await;
        let opener = Arc::new(RecordingOpener::default());
        let (ctx, mut rx) = ctx_with_opener(dir.path(), Some(client), Arc::clone(&opener));
        let pending = Pending::default();
        let request = RequestId::next();

        start(request, &pending, &Nudge::default(), &ctx).await;

        assert_eq!(
            drain(&mut rx),
            vec![Event::Crypto(CryptoEvt::IdentityResetNeedsBrowser {
                request
            })]
        );
        assert_eq!(opener.opened(), vec![Url::parse(APPROVAL).unwrap()]);

        cancel(request, &pending, &ctx).await;

        assert_eq!(drain(&mut rx), vec![cancelled(request)]);
    }

    #[tokio::test]
    async fn oauth_approval_completes_the_reset() {
        let dir = tempfile::tempdir().unwrap();
        let approved = Arc::new(AtomicBool::new(false));
        let (_server, client) = client_answering_uploads(OAuthChallenge {
            approved: Arc::clone(&approved),
        })
        .await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
        let pending = Pending::default();
        let request = RequestId::next();
        start(request, &pending, &Nudge::default(), &ctx).await;
        drain(&mut rx);

        approved.store(true, Ordering::SeqCst);

        let got = await_event(&mut rx, Duration::from_secs(10), |evt| {
            *evt == done(request)
        })
        .await;
        assert_eq!(got, Some(done(request)));
        assert!(!pending.is_pending(request));
    }

    #[tokio::test]
    async fn cancel_stops_the_browser_poll_before_approval() {
        let dir = tempfile::tempdir().unwrap();
        let approved = Arc::new(AtomicBool::new(false));
        let (_server, client) = client_answering_uploads(OAuthChallenge {
            approved: Arc::clone(&approved),
        })
        .await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
        let pending = Pending::default();
        let request = RequestId::next();
        start(request, &pending, &Nudge::default(), &ctx).await;
        drain(&mut rx);

        cancel(request, &pending, &ctx).await;
        assert_eq!(drain(&mut rx), vec![cancelled(request)]);
        // The approval arrives after the cancel: it must not complete the reset.
        approved.store(true, Ordering::SeqCst);

        let late = await_event(&mut rx, Duration::from_secs(2), |evt| *evt == done(request)).await;
        assert_eq!(late, None);
        assert!(!pending.is_pending(request));
    }

    #[tokio::test]
    async fn logout_stops_the_browser_poll_and_forgets_the_reset() {
        let dir = tempfile::tempdir().unwrap();
        let approved = Arc::new(AtomicBool::new(false));
        let (_server, client) = client_answering_uploads(OAuthChallenge {
            approved: Arc::clone(&approved),
        })
        .await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
        let pending = Pending::default();
        let request = RequestId::next();
        start(request, &pending, &Nudge::default(), &ctx).await;
        drain(&mut rx);

        ctx.set_client(None);
        approved.store(true, Ordering::SeqCst);

        let late = await_event(&mut rx, Duration::from_secs(2), |evt| *evt == done(request)).await;
        assert_eq!(late, None);
        assert!(!pending.is_pending(request));
    }

    #[tokio::test]
    async fn replacing_the_client_forgets_a_reset_waiting_for_the_password() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client) = client_answering_uploads(PasswordGate {
            password: PASSWORD,
            bodies: Arc::default(),
        })
        .await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client.clone()));
        let pending = Pending::default();
        let request = RequestId::next();
        start(request, &pending, &Nudge::default(), &ctx).await;
        drain(&mut rx);
        assert!(pending.is_pending(request));

        ctx.set_client(Some(client));
        tokio::task::yield_now().await;

        assert!(!pending.is_pending(request));
    }

    #[tokio::test]
    async fn fails_fast_without_client_through_the_handler() {
        let dir = tempfile::tempdir().unwrap();
        let handle = Core::start(test_util::test_config(dir.path()));
        let mut rx = handle.subscribe();
        let request = RequestId::next();

        handle
            .send(Command::Crypto(CryptoCmd::ResetIdentity { request }))
            .unwrap();
        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Error { area: Area::Crypto, request: Some(got), .. } if *got == request)
        })
        .await;

        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Crypto,
                request: Some(request),
                kind: ErrorKind::Auth,
            })
        );
    }
}
