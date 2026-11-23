//! Login of this device by QR code (MSC4108). The new device either shows a QR code for an existing
//! device to scan (generate), or scans the QR code that an existing device shows (scan). Both run
//! the SDK login, emit progress, and end like the OIDC login: installed, cancelled or failed. The
//! check code senders of the generate flow wait in [`CheckCodes`] until the user types the code.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures_util::{Stream, StreamExt};
use matrix_sdk::authentication::oauth::ClientRegistrationData;
use matrix_sdk::authentication::oauth::qrcode::{
    CheckCodeSender, DeviceAuthorizationOAuthError, GeneratedQrProgress, LoginProgress,
    QRCodeLoginError, QrCodeData, QrProgress, SecureChannelError,
};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::{Client, HttpError};
use serde_json::json;
use tokio::sync::oneshot;

use crate::api::session::{
    QR_LOGIN_INVALID_CODE, QR_LOGIN_UNSUPPORTED, QR_LOGIN_WRONG_CHECK_CODE, QrLoginProgress,
};
use crate::api::{Area, ErrorKind, Event, RequestId, SessionEvt};
use crate::ctx::CoreCtx;

use super::browser_login::{self, Outcome, PendingGuard, PendingLogins};
use super::login;
use super::store;
use super::{SessionError, SessionLock};

/// The answer for a QR login that failed in a way the UI cannot act on. The SDK detail is in the
/// logs only.
const FAILED: &str = "QR login failed";

/// How a QR login ended, when it did not fail.
enum Finished {
    LoggedIn(crate::api::session::Account),
    Cancelled,
}

/// What a QR login does.
enum Flow {
    /// This device shows the QR code, and waits for the other device to scan it.
    Generate { homeserver_url: String },
    /// This device scans the QR code of the other device, read from its bytes.
    Scan {
        homeserver_url: String,
        data: QrCodeData,
    },
}

/// Values waiting for the user, by login: the check code senders of the generate flows. Cheap to
/// clone: the clones share the map.
#[derive(Debug)]
pub(super) struct Waiting<T>(Arc<Mutex<HashMap<RequestId, T>>>);

/// The check code senders of the generate flows waiting for the user, by login.
pub(super) type CheckCodes = Waiting<CheckCodeSender>;

impl<T> Clone for Waiting<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> Default for Waiting<T> {
    fn default() -> Self {
        Self(Arc::default())
    }
}

impl<T> Waiting<T> {
    fn insert(&self, login: RequestId, value: T) {
        self.map().insert(login, value);
    }

    fn take(&self, login: RequestId) -> Option<T> {
        self.map().remove(&login)
    }

    fn remove(&self, login: RequestId) {
        self.map().remove(&login);
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.map().len()
    }

    #[cfg(test)]
    fn is_empty(&self) -> bool {
        self.map().is_empty()
    }

    fn map(&self) -> MutexGuard<'_, HashMap<RequestId, T>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Removes the entry of `login` from `waiting` when dropped, so no flow leaves a sender behind,
/// whether it ends, is cancelled, or panics.
struct WaitingGuard<T> {
    waiting: Waiting<T>,
    login: RequestId,
}

impl<T> Drop for WaitingGuard<T> {
    fn drop(&mut self) {
        self.waiting.remove(self.login);
    }
}

/// Handles `SessionCmd::LoginQrGenerate`: answers `LoggedIn`, `LoginCancelled` or an error, with
/// progress events on the way. Same contract as `login_oidc`: the session lock is not held while
/// the other device is scanning, and the flow runs in its own task.
pub(super) async fn login_qr_generate(
    request: RequestId,
    homeserver_url: String,
    ctx: &CoreCtx,
    lock: &SessionLock,
    pending: &PendingLogins,
    checks: &CheckCodes,
) {
    run(
        request,
        Flow::Generate { homeserver_url },
        ctx,
        lock,
        pending,
        checks,
        browser_login::LOGIN_TIMEOUT,
    )
    .await;
}

/// Handles `SessionCmd::LoginQrScan`: the same answers as `login_qr_generate`. A QR code that
/// cannot be read is answered at once, before any lock or network use.
pub(super) async fn login_qr_scan(
    request: RequestId,
    homeserver_url: String,
    qr: Vec<u8>,
    ctx: &CoreCtx,
    lock: &SessionLock,
    pending: &PendingLogins,
    checks: &CheckCodes,
) {
    let data = match QrCodeData::from_bytes(&qr) {
        Ok(data) => data,
        Err(err) => {
            tracing::warn!(error = %err, "the QR code cannot be read");
            ctx.error(
                Area::Session,
                Some(request),
                QrLoginError::InvalidCode.kind(),
            );
            return;
        }
    };
    run(
        request,
        Flow::Scan {
            homeserver_url,
            data,
        },
        ctx,
        lock,
        pending,
        checks,
        browser_login::LOGIN_TIMEOUT,
    )
    .await;
}

/// Handles `SessionCmd::QrLoginCheckCode`: sends the code typed by the user to the generate flow
/// `login` waiting for it. A code above 99 is ignored and the login keeps waiting. A code for an
/// unknown or finished login is ignored.
pub(super) async fn check_code(login: RequestId, code: u8, checks: &CheckCodes) {
    if !valid_check_code(code) {
        // Not taken: the login keeps waiting for a valid code.
        tracing::warn!(code, "the check code is not two digits");
        return;
    }
    let Some(sender) = checks.take(login) else {
        tracing::debug!(?login, "no QR login waits for a check code");
        return;
    };
    if let Err(err) = sender.send(code).await {
        tracing::warn!(error = %err, "the check code was not delivered");
    }
}

/// Whether `code` can be a check code: the MSC4108 check codes are two digits, 0 to 99.
fn valid_check_code(code: u8) -> bool {
    code <= 99
}

/// Runs the flow in its own task and answers `request` with how it ended.
async fn run(
    request: RequestId,
    flow: Flow,
    ctx: &CoreCtx,
    lock: &SessionLock,
    pending: &PendingLogins,
    checks: &CheckCodes,
    timeout: Duration,
) {
    let task = tokio::spawn(qr_login(
        request,
        flow,
        ctx.clone(),
        lock.clone(),
        pending.clone(),
        checks.clone(),
        timeout,
    ));
    let finished = match task.await {
        Ok(finished) => finished,
        Err(err) => {
            // The panic text stays in the logs: the UI gets a fixed kind.
            tracing::error!(error = %err, "the QR login task failed");
            ctx.error(
                Area::Session,
                Some(request),
                ErrorKind::Other(FAILED.to_owned()),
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
            // The SDK message stays in the logs: the UI gets the kind only.
            tracing::warn!(error = %err, "QR login failed");
            ctx.error(Area::Session, Some(request), err.kind());
        }
    }
}

/// Dispatches the flow to its generate or scan variant.
async fn qr_login(
    request: RequestId,
    flow: Flow,
    ctx: CoreCtx,
    lock: SessionLock,
    pending: PendingLogins,
    checks: CheckCodes,
    timeout: Duration,
) -> Result<Finished, QrLoginError> {
    match flow {
        Flow::Generate { homeserver_url } => {
            generate(
                request,
                &homeserver_url,
                &ctx,
                &lock,
                &pending,
                &checks,
                timeout,
            )
            .await
        }
        Flow::Scan {
            homeserver_url,
            data,
        } => {
            scan(
                request,
                &homeserver_url,
                &data,
                &ctx,
                &lock,
                &pending,
                timeout,
            )
            .await
        }
    }
}

/// The generate flow: this device shows the QR code and waits for the other device to scan it,
/// then for the check code the user types in.
async fn generate(
    request: RequestId,
    homeserver_url: &str,
    ctx: &CoreCtx,
    lock: &SessionLock,
    pending: &PendingLogins,
    checks: &CheckCodes,
    timeout: Duration,
) -> Result<Finished, QrLoginError> {
    let (registration, cancelled, login_client) =
        start(request, homeserver_url, ctx, lock, pending).await?;
    // The SDK does not yield its initial state to a subscriber, so the start is announced here.
    emit_progress(ctx, request, QrLoginProgress::Starting);
    let device = device_registration()?;
    let oauth = login_client.oauth();
    let login = oauth.login_with_qr_code(Some(&device)).generate();
    let progress = Box::pin(login.subscribe_to_progress());
    let shown = Arc::new(AtomicBool::new(false));
    let forwarder = tokio::spawn(forward_generated(
        progress,
        ctx.clone(),
        request,
        checks.clone(),
        Arc::clone(&shown),
    ));
    let waiting = WaitingGuard {
        waiting: checks.clone(),
        login: request,
    };

    let outcome =
        browser_login::run_cancellable(request, cancelled, timeout, async move { login.await })
            .await;
    drop(registration);
    // The progress stream ends with the login, so the forwarder has passed on every step it saw.
    let _ = forwarder.await;
    drop(waiting);
    finish(
        outcome,
        shown.load(Ordering::SeqCst),
        ctx,
        lock,
        &login_client,
    )
    .await
}

/// The scan flow: this device reads the QR code of the other device and shows the check code.
async fn scan(
    request: RequestId,
    homeserver_url: &str,
    data: &QrCodeData,
    ctx: &CoreCtx,
    lock: &SessionLock,
    pending: &PendingLogins,
    timeout: Duration,
) -> Result<Finished, QrLoginError> {
    let (registration, cancelled, login_client) =
        start(request, homeserver_url, ctx, lock, pending).await?;
    emit_progress(ctx, request, QrLoginProgress::Starting);
    let device = device_registration()?;
    let oauth = login_client.oauth();
    let login = oauth.login_with_qr_code(Some(&device)).scan(data);
    let progress = Box::pin(login.subscribe_to_progress());
    let forwarder = tokio::spawn(forward_scan(progress, ctx.clone(), request));

    let outcome =
        browser_login::run_cancellable(request, cancelled, timeout, async move { login.await })
            .await;
    drop(registration);
    // The scanned code exists before the login starts, so a failure here is not a missing feature.
    let _ = forwarder.await;
    finish(outcome, true, ctx, lock, &login_client).await
}

/// Registers the login as pending, checks that no session is active, and builds its client on the
/// homeserver. The registration is taken first, so a cancel sent from now on is not lost, even
/// while this waits for the session lock or the store. The session lock is held only for the check.
async fn start(
    request: RequestId,
    homeserver_url: &str,
    ctx: &CoreCtx,
    lock: &SessionLock,
    pending: &PendingLogins,
) -> Result<(PendingGuard, oneshot::Receiver<()>, Client), SessionError> {
    let (registration, cancelled) = pending.register(request);
    {
        let _guard = lock.lock().await;
        if ctx.client().is_some() {
            return Err(SessionError::AlreadyLoggedIn);
        }
        // Before any store is opened: finish the erases a previous logout could not do.
        store::erase_pending(&ctx.config().data_dir).await;
    }
    let client = store::login_client_builder(
        login::exclude_insecure_devices(ctx).await,
        ctx.config().proxy.as_deref(),
    )
    .homeserver_url(homeserver_url)
    .build()
    .await?;
    Ok((registration, cancelled, client))
}

/// Ends a QR login: the outcome of the SDK login, then the install, as for the OIDC login. Every
/// outcome that does not install the session revokes the device the SDK may have created, since
/// nothing keeps it. `shown` tells whether the flow had its QR code, see
/// [`QrLoginError::from_sdk`].
async fn finish(
    outcome: Outcome<Result<(), QRCodeLoginError>>,
    shown: bool,
    ctx: &CoreCtx,
    lock: &SessionLock,
    login_client: &Client,
) -> Result<Finished, QrLoginError> {
    match outcome {
        Outcome::Done(Ok(())) => {}
        Outcome::Done(Err(err)) => {
            login::revoke(login_client).await;
            return Err(QrLoginError::from_sdk(err, shown));
        }
        Outcome::Cancelled => {
            login::revoke(login_client).await;
            return Ok(Finished::Cancelled);
        }
        Outcome::TimedOut => {
            login::revoke(login_client).await;
            return Err(SessionError::LoginTimedOut.into());
        }
    }
    // Taken again only to install. A password login may have won while the other device was
    // scanning, so the check is made again under the lock.
    let guard = lock.lock().await;
    if ctx.client().is_some() {
        drop(guard);
        login::revoke(login_client).await;
        return Err(SessionError::AlreadyLoggedIn.into());
    }
    let account = login::install_login(ctx, login_client, lock).await?;
    Ok(Finished::LoggedIn(account))
}

/// Forwards the steps of a generate flow to the UI, and keeps the check code sender of the
/// `QrScanned` step for [`check_code`]. Sets `shown` on every step after the start.
///
/// Reliance: the SDK progress is latest-value, so a step can be skipped if the next one arrives
/// before this reads it. Every step after the start is only reached after the QR code was created,
/// so `shown` stays right even when `QrReady` itself is skipped. What is not covered: a failure
/// after `QrReady` that comes with no later step seen here reports as before the code was shown.
/// The UI also relies on the human gate: the other device scans the code only after the user sees
/// it, so the forwarder has read `QrReady` before `QrScanned` arrives.
async fn forward_generated(
    mut progress: impl Stream<Item = LoginProgress<GeneratedQrProgress>> + Unpin,
    ctx: CoreCtx,
    request: RequestId,
    checks: CheckCodes,
    shown: Arc<AtomicBool>,
) {
    while let Some(step) = progress.next().await {
        if !matches!(step, LoginProgress::Starting) {
            shown.store(true, Ordering::SeqCst);
        }
        if let LoginProgress::EstablishingSecureChannel(GeneratedQrProgress::QrScanned(sender)) =
            &step
        {
            checks.insert(request, sender.clone());
        }
        if let Some(step_progress) = generated_progress(&step) {
            emit_progress(&ctx, request, step_progress);
        }
    }
}

/// Forwards the steps of a scan flow to the UI.
async fn forward_scan(
    mut progress: impl Stream<Item = LoginProgress<QrProgress>> + Unpin,
    ctx: CoreCtx,
    request: RequestId,
) {
    while let Some(step) = progress.next().await {
        if let Some(step_progress) = scan_progress(&step) {
            emit_progress(&ctx, request, step_progress);
        }
    }
}

/// Emits one step of a QR login.
fn emit_progress(ctx: &CoreCtx, request: RequestId, progress: QrLoginProgress) {
    ctx.emit(Event::Session(SessionEvt::QrLoginProgress {
        request,
        progress,
    }));
}

/// The UI step of a step of the generate flow. `None` for `Done`, which the login's answer
/// follows. The check code sender of `QrScanned` is kept by the forwarder, not here.
fn generated_progress(progress: &LoginProgress<GeneratedQrProgress>) -> Option<QrLoginProgress> {
    match progress {
        LoginProgress::Starting => Some(QrLoginProgress::Starting),
        LoginProgress::EstablishingSecureChannel(GeneratedQrProgress::QrReady(data)) => {
            Some(QrLoginProgress::QrReady {
                data: data.to_bytes(),
            })
        }
        LoginProgress::EstablishingSecureChannel(GeneratedQrProgress::QrScanned(_)) => {
            Some(QrLoginProgress::QrScanned)
        }
        LoginProgress::WaitingForToken { user_code } => Some(QrLoginProgress::WaitingForApproval {
            user_code: user_code.clone(),
        }),
        LoginProgress::SyncingSecrets => Some(QrLoginProgress::SyncingSecrets),
        LoginProgress::Done => None,
    }
}

/// The UI step of a step of the scan flow. `None` for `Done`, which the login's answer follows.
fn scan_progress(progress: &LoginProgress<QrProgress>) -> Option<QrLoginProgress> {
    match progress {
        LoginProgress::Starting => Some(QrLoginProgress::Starting),
        LoginProgress::EstablishingSecureChannel(QrProgress { check_code }) => {
            Some(QrLoginProgress::ShowCheckCode { code: *check_code })
        }
        LoginProgress::WaitingForToken { user_code } => Some(QrLoginProgress::WaitingForApproval {
            user_code: user_code.clone(),
        }),
        LoginProgress::SyncingSecrets => Some(QrLoginProgress::SyncingSecrets),
        LoginProgress::Done => None,
    }
}

/// The metadata sent when registering this device for the device authorization grant, which QR
/// login uses. Built as JSON like the OIDC metadata, so the grant type and the native application
/// type are exactly what we mean.
fn device_registration() -> Result<ClientRegistrationData, SessionError> {
    let metadata = json!({
        "client_name": brand::APP_NAME,
        "client_uri": brand::APP_URL,
        "application_type": "native",
        "grant_types": ["urn:ietf:params:oauth:grant-type:device_code", "refresh_token"],
        "token_endpoint_auth_method": "none",
    });
    Ok(ClientRegistrationData::new(Raw::from_json_string(
        metadata.to_string(),
    )?))
}

/// A failure of a QR login, and what the UI is told about it.
#[derive(Debug, thiserror::Error)]
pub(super) enum QrLoginError {
    /// The QR code bytes cannot be read, or use a protocol version this client does not support.
    #[error("the QR code cannot be read")]
    InvalidCode,
    /// The homeserver, or its authorization server, does not offer QR login.
    #[error("QR login is not supported by the server")]
    Unsupported,
    /// The check code typed by the user does not match the one on the other device.
    #[error("the check code does not match")]
    WrongCheckCode,
    /// The SDK failed. The message is for the logs only.
    #[error("QR login failed: {0}")]
    Sdk(QRCodeLoginError),
    /// A session step failed: already logged in, the time limit, or the install.
    #[error(transparent)]
    Session(#[from] SessionError),
}

impl QrLoginError {
    /// Classifies a failure of the SDK login. `shown` tells whether the flow already had its QR
    /// code (shown, or read from the other device). Before that, a 404 from the rendezvous endpoint
    /// means the server does not offer MSC4108, so it is reported as unsupported.
    fn from_sdk(err: QRCodeLoginError, shown: bool) -> Self {
        match err {
            QRCodeLoginError::OAuth(
                DeviceAuthorizationOAuthError::NoDeviceAuthorizationEndpoint,
            ) => Self::Unsupported,
            QRCodeLoginError::NotFound if !shown => Self::Unsupported,
            QRCodeLoginError::SecureChannel(SecureChannelError::RendezvousChannel(ref http))
                if !shown && is_not_found(http) =>
            {
                Self::Unsupported
            }
            QRCodeLoginError::SecureChannel(SecureChannelError::InvalidCheckCode) => {
                Self::WrongCheckCode
            }
            QRCodeLoginError::SecureChannel(SecureChannelError::UnsupportedQrCodeType) => {
                Self::InvalidCode
            }
            other => Self::Sdk(other),
        }
    }

    /// The category the UI shows for this failure. The SDK failure is generic: its message is
    /// not sent.
    pub(super) fn kind(&self) -> ErrorKind {
        match self {
            Self::InvalidCode => ErrorKind::Other(QR_LOGIN_INVALID_CODE.to_owned()),
            Self::Unsupported => ErrorKind::Other(QR_LOGIN_UNSUPPORTED.to_owned()),
            Self::WrongCheckCode => ErrorKind::Other(QR_LOGIN_WRONG_CHECK_CODE.to_owned()),
            Self::Sdk(_) => ErrorKind::Other(FAILED.to_owned()),
            Self::Session(err) => err.kind(),
        }
    }
}

/// Whether a request failed with an HTTP 404 from the server. A server that does not know the
/// endpoint answers 404 with a Matrix error body, whatever its `errcode`.
fn is_not_found(err: &HttpError) -> bool {
    err.as_client_api_error()
        .is_some_and(|api| api.status_code.as_u16() == 404)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::SessionCmd;
    use crate::ctx::AreaHandler;
    use crate::session::SessionHandler;
    use crate::test_util::{self, await_event};

    const TIMEOUT: Duration = Duration::from_secs(5);
    /// The MSC4108 rendezvous endpoint, which a server without MSC4108 does not offer.
    const RENDEZVOUS_PATH: &str = "/_matrix/client/unstable/org.matrix.msc4108/rendezvous";
    /// A QR code of the MSC, copied from the SDK's own test vectors.
    const QR_CODE_DATA: &[u8] = &[
        0x4D, 0x41, 0x54, 0x52, 0x49, 0x58, 0x02, 0x03, 0xd8, 0x86, 0x68, 0x6a, 0xb2, 0x19, 0x7b,
        0x78, 0x0e, 0x30, 0x0a, 0x9d, 0x4a, 0x21, 0x47, 0x48, 0x07, 0x00, 0xd7, 0x92, 0x9f, 0x39,
        0xab, 0x31, 0xb9, 0xe5, 0x14, 0x37, 0x02, 0x48, 0xed, 0x6b, 0x00, 0x47, 0x68, 0x74, 0x74,
        0x70, 0x73, 0x3a, 0x2f, 0x2f, 0x72, 0x65, 0x6e, 0x64, 0x65, 0x7a, 0x76, 0x6f, 0x75, 0x73,
        0x2e, 0x6c, 0x61, 0x62, 0x2e, 0x65, 0x6c, 0x65, 0x6d, 0x65, 0x6e, 0x74, 0x2e, 0x64, 0x65,
        0x76, 0x2f, 0x65, 0x38, 0x64, 0x61, 0x36, 0x33, 0x35, 0x35, 0x2d, 0x35, 0x35, 0x30, 0x62,
        0x2d, 0x34, 0x61, 0x33, 0x32, 0x2d, 0x61, 0x31, 0x39, 0x33, 0x2d, 0x31, 0x36, 0x31, 0x39,
        0x64, 0x39, 0x38, 0x33, 0x30, 0x36, 0x36, 0x38,
    ];

    /// A context on a fresh temp dir, with its event receiver.
    fn ctx_on(dir: &std::path::Path) -> (CoreCtx, broadcast::Receiver<Event>) {
        let (events, rx) = broadcast::channel(64);
        (CoreCtx::new(test_util::test_config(dir), events), rx)
    }

    fn error_for(request: RequestId) -> impl FnMut(&Event) -> bool {
        move |evt| matches!(evt, Event::Error { request: Some(r), .. } if *r == request)
    }

    fn starting_for(request: RequestId) -> impl FnMut(&Event) -> bool {
        move |evt| {
            matches!(
                evt,
                Event::Session(SessionEvt::QrLoginProgress {
                    request: r,
                    progress: QrLoginProgress::Starting,
                }) if *r == request
            )
        }
    }

    fn cancelled_for(request: RequestId) -> impl FnMut(&Event) -> bool {
        move |evt| {
            matches!(
                evt,
                Event::Session(SessionEvt::LoginCancelled { request: r }) if *r == request
            )
        }
    }

    #[test]
    fn scan_progress_shows_the_check_code() {
        let step = LoginProgress::EstablishingSecureChannel(QrProgress { check_code: 42 });

        assert_eq!(
            scan_progress(&step),
            Some(QrLoginProgress::ShowCheckCode { code: 42 })
        );
    }

    #[test]
    fn scan_progress_waiting_for_token_carries_the_user_code() {
        let step = LoginProgress::WaitingForToken {
            user_code: "ABCD-EFGH".to_owned(),
        };

        assert_eq!(
            scan_progress(&step),
            Some(QrLoginProgress::WaitingForApproval {
                user_code: "ABCD-EFGH".to_owned(),
            })
        );
    }

    #[test]
    fn scan_progress_done_has_no_step() {
        assert_eq!(scan_progress(&LoginProgress::Done), None);
    }

    #[test]
    fn generated_progress_qr_ready_carries_the_qr_bytes() {
        let qr = QrCodeData::from_bytes(QR_CODE_DATA).unwrap();
        let step = LoginProgress::EstablishingSecureChannel(GeneratedQrProgress::QrReady(qr));

        assert_eq!(
            generated_progress(&step),
            Some(QrLoginProgress::QrReady {
                data: QR_CODE_DATA.to_vec(),
            })
        );
    }

    #[test]
    fn generated_progress_syncing_secrets_and_start_map_to_steps() {
        assert_eq!(
            generated_progress(&LoginProgress::Starting),
            Some(QrLoginProgress::Starting)
        );
        assert_eq!(
            generated_progress(&LoginProgress::SyncingSecrets),
            Some(QrLoginProgress::SyncingSecrets)
        );
        assert_eq!(generated_progress(&LoginProgress::Done), None);
    }

    #[test]
    fn invalid_qr_bytes_are_not_a_qr_code() {
        assert!(QrCodeData::from_bytes(b"not a qr code").is_err());
        assert!(QrCodeData::from_bytes(&[]).is_err());
    }

    #[test]
    fn check_code_above_99_is_not_valid() {
        assert!(valid_check_code(0));
        assert!(valid_check_code(99));
        assert!(!valid_check_code(100));
        assert!(!valid_check_code(255));
    }

    #[test]
    fn waiting_entry_is_taken_once_then_gone() {
        let waiting: Waiting<u8> = Waiting::default();
        let login = RequestId::next();

        waiting.insert(login, 7);
        assert_eq!(waiting.len(), 1);
        assert_eq!(waiting.take(login), Some(7));
        assert_eq!(waiting.take(login), None);
        assert!(waiting.is_empty());
    }

    #[test]
    fn waiting_entry_is_removed_by_remove() {
        let waiting: Waiting<u8> = Waiting::default();
        let login = RequestId::next();

        waiting.insert(login, 8);
        waiting.remove(login);
        assert!(waiting.is_empty());
    }

    #[test]
    fn waiting_guard_removes_its_entry_on_drop() {
        let waiting: Waiting<u8> = Waiting::default();
        let login = RequestId::next();

        waiting.insert(login, 1);
        drop(WaitingGuard {
            waiting: waiting.clone(),
            login,
        });
        assert!(waiting.is_empty());
    }

    #[test]
    fn missing_device_authorization_maps_to_unsupported() {
        let err =
            QRCodeLoginError::OAuth(DeviceAuthorizationOAuthError::NoDeviceAuthorizationEndpoint);

        assert_eq!(
            QrLoginError::from_sdk(err, true).kind(),
            ErrorKind::Other(QR_LOGIN_UNSUPPORTED.to_owned())
        );
    }

    #[test]
    fn rendezvous_not_found_before_the_code_maps_to_unsupported() {
        let kind = QrLoginError::from_sdk(QRCodeLoginError::NotFound, false).kind();

        assert_eq!(kind, ErrorKind::Other(QR_LOGIN_UNSUPPORTED.to_owned()));
    }

    #[test]
    fn rendezvous_not_found_after_the_code_is_generic() {
        let kind = QrLoginError::from_sdk(QRCodeLoginError::NotFound, true).kind();

        assert_eq!(kind, ErrorKind::Other(FAILED.to_owned()));
    }

    #[test]
    fn wrong_check_code_maps_to_its_own_message() {
        let err = QRCodeLoginError::SecureChannel(SecureChannelError::InvalidCheckCode);

        assert_eq!(
            QrLoginError::from_sdk(err, true).kind(),
            ErrorKind::Other(QR_LOGIN_WRONG_CHECK_CODE.to_owned())
        );
    }

    #[test]
    fn sdk_failure_maps_to_generic_kind_without_its_message() {
        let err = QRCodeLoginError::SecureChannel(SecureChannelError::CannotReceiveCheckCode);
        let kind = QrLoginError::from_sdk(err, true).kind();

        assert_eq!(kind, ErrorKind::Other(FAILED.to_owned()));
    }

    #[tokio::test]
    async fn scan_invalid_qr_bytes_answers_invalid_code() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_on(dir.path());
        let request = RequestId::next();
        let handler = SessionHandler::default();

        handler
            .handle(
                SessionCmd::LoginQrScan {
                    request,
                    homeserver_url: "http://127.0.0.1:9".to_owned(),
                    qr: b"not a qr code".to_vec(),
                },
                &ctx,
            )
            .await;

        let got = await_event(&mut rx, TIMEOUT, error_for(request)).await;
        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Session,
                request: Some(request),
                kind: ErrorKind::Other(QR_LOGIN_INVALID_CODE.to_owned()),
            })
        );
        assert!(ctx.client().is_none());
        assert!(!handler.pending.cancel(request));
    }

    #[tokio::test]
    async fn check_code_unknown_login_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_on(dir.path());
        let handler = SessionHandler::default();

        handler
            .handle(
                SessionCmd::QrLoginCheckCode {
                    login: RequestId::next(),
                    code: 123,
                },
                &ctx,
            )
            .await;

        assert!(rx.try_recv().is_err());
        assert!(ctx.client().is_none());
        assert!(handler.qr_checks.is_empty());
    }

    #[tokio::test]
    async fn generate_on_server_without_rendezvous_is_unsupported() {
        let server = MatrixMockServer::new().await;
        server.mock_versions().ok().mount().await;
        // A server without MSC4108 answers its unknown endpoint as a Matrix error.
        Mock::given(method("POST"))
            .and(path(RENDEZVOUS_PATH))
            .respond_with(ResponseTemplate::new(404).set_body_json(json!({
                "errcode": "M_UNRECOGNIZED",
                "error": "Unrecognized request",
            })))
            .mount(server.server())
            .await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_on(dir.path());
        let request = RequestId::next();
        let handler = SessionHandler::default();

        handler
            .handle(
                SessionCmd::LoginQrGenerate {
                    request,
                    homeserver_url: server.server().uri(),
                },
                &ctx,
            )
            .await;

        assert!(
            await_event(&mut rx, TIMEOUT, starting_for(request))
                .await
                .is_some()
        );
        let got = await_event(&mut rx, TIMEOUT, error_for(request)).await;
        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Session,
                request: Some(request),
                kind: ErrorKind::Other(QR_LOGIN_UNSUPPORTED.to_owned()),
            })
        );
        assert!(ctx.client().is_none());
        assert!(!handler.pending.cancel(request));
        assert!(handler.qr_checks.is_empty());
        assert!(store::load_all(&ctx).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn cancel_generate_answers_cancelled_and_leaves_nothing() {
        let server = MatrixMockServer::new().await;
        server.mock_versions().ok().mount().await;
        // The rendezvous answers only long after the test has cancelled the login.
        Mock::given(method("POST"))
            .and(path(RENDEZVOUS_PATH))
            .respond_with(ResponseTemplate::new(404).set_delay(Duration::from_secs(60)))
            .mount(server.server())
            .await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_on(dir.path());
        let request = RequestId::next();
        let handler = SessionHandler::default();

        let login = handler.handle(
            SessionCmd::LoginQrGenerate {
                request,
                homeserver_url: server.server().uri(),
            },
            &ctx,
        );
        // The cancel finds the login once it is registered, which happens at its start.
        let cancel = async {
            while !handler.pending.cancel(request) {
                tokio::task::yield_now().await;
            }
        };
        let joined = tokio::time::timeout(TIMEOUT, async { tokio::join!(login, cancel) }).await;

        assert!(joined.is_ok(), "the login was never registered");
        assert!(
            await_event(&mut rx, TIMEOUT, cancelled_for(request))
                .await
                .is_some()
        );
        assert!(ctx.client().is_none());
        assert!(handler.qr_checks.is_empty());
        assert!(store::load_all(&ctx).await.unwrap().is_empty());
    }
}
