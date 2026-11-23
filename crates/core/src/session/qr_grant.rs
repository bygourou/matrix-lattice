//! Granting a login to a new device by QR code (MSC4108). This device is logged in and logs a new
//! device in: either it shows a QR code for the new device to scan (generate), or it scans the QR
//! code the new device shows (scan). Both run the SDK grant, emit progress, and end like the QR
//! login of this device: done, cancelled or failed. The steps the user answers wait in [`Waiting`]:
//! the check code senders of the generate flow, and the continuation senders of the approval step.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures_util::{Stream, StreamExt};
use matrix_sdk::authentication::oauth::qrcode::{
    CheckCodeSender, ContinuationMessageSender, GeneratedQrProgress, GrantLoginProgress,
    QRCodeGrantLoginError, QrCodeData, QrProgress, SecureChannelError,
};
use matrix_sdk::{Client, HttpError};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use crate::api::session::{
    QR_GRANT_NEEDS_CROSS_SIGNING, QR_LOGIN_INVALID_CODE, QR_LOGIN_UNSUPPORTED,
    QR_LOGIN_WRONG_CHECK_CODE, QrGrantProgress,
};
use crate::api::{Area, ErrorKind, Event, RequestId, SessionEvt};
use crate::ctx::CoreCtx;

use super::browser_login::{LOGIN_TIMEOUT, Outcome, PendingLogins};
use super::{SessionError, SessionLock};

/// The answer for a QR grant that failed in a way the UI cannot act on. The SDK detail is in the
/// logs only.
const FAILED: &str = "QR login failed";

/// How long a grant that is cancelled, or timed out, while its approval waits is given to end on
/// its own, after it is told to cancel. The SDK then tells the new device it was cancelled.
const WIND_DOWN: Duration = Duration::from_secs(2);

/// How a QR grant ended, when it did not fail.
enum Finished {
    Granted,
    Cancelled,
}

/// What a QR grant does.
enum Flow {
    /// This device shows the QR code, and waits for the new device to scan it.
    Generate,
    /// This device scans the QR code of the new device, read from its bytes.
    Scan { data: QrCodeData },
}

/// What the user answers during a grant, by grant request: the check code senders of the generate
/// flows, and the continuation senders of the approval steps. It also lists the grants in flight,
/// so a logout can cancel them. Cheap to clone: the clones share the registry.
#[derive(Clone, Debug, Default)]
pub(super) struct Waiting(Arc<Mutex<Steps>>);

/// The entries of [`Waiting`].
#[derive(Debug, Default)]
struct Steps {
    checks: HashMap<RequestId, CheckCodeSender>,
    continuations: HashMap<RequestId, ContinuationMessageSender>,
    /// The grants started and not yet answered.
    running: HashSet<RequestId>,
}

impl Waiting {
    fn insert_check(&self, grant: RequestId, sender: CheckCodeSender) {
        self.steps().checks.insert(grant, sender);
    }

    fn take_check(&self, grant: RequestId) -> Option<CheckCodeSender> {
        self.steps().checks.remove(&grant)
    }

    fn insert_continuation(&self, grant: RequestId, sender: ContinuationMessageSender) {
        self.steps().continuations.insert(grant, sender);
    }

    fn take_continuation(&self, grant: RequestId) -> Option<ContinuationMessageSender> {
        self.steps().continuations.remove(&grant)
    }

    /// Records that `grant` runs, until [`Waiting::stop`].
    fn start(&self, grant: RequestId) {
        self.steps().running.insert(grant);
    }

    /// Records that `grant` has been answered.
    fn stop(&self, grant: RequestId) {
        self.steps().running.remove(&grant);
    }

    /// The grants that run now.
    fn running(&self) -> Vec<RequestId> {
        self.steps().running.iter().copied().collect()
    }

    /// Forgets the senders `grant` waits on.
    fn remove(&self, grant: RequestId) {
        let mut steps = self.steps();
        steps.checks.remove(&grant);
        steps.continuations.remove(&grant);
    }

    #[cfg(test)]
    fn is_empty(&self) -> bool {
        let steps = self.steps();
        steps.checks.is_empty() && steps.continuations.is_empty() && steps.running.is_empty()
    }

    fn steps(&self) -> MutexGuard<'_, Steps> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Owns the forwarder of a grant. Dropping it aborts the forwarder and removes the senders of
/// `grant` from `waiting`, so no grant leaves a sender behind, whether it ends, is cancelled, or
/// panics.
struct WaitingGuard {
    waiting: Waiting,
    grant: RequestId,
    forwarder: JoinHandle<()>,
}

impl WaitingGuard {
    /// Waits until the forwarder has passed on every step it saw.
    async fn settle(&mut self) {
        let _ = (&mut self.forwarder).await;
    }
}

impl Drop for WaitingGuard {
    fn drop(&mut self) {
        self.forwarder.abort();
        self.waiting.remove(self.grant);
    }
}

/// Cancels every grant in flight, as a logout does. Each grant ends as cancelled, and its SDK
/// future, which holds a client, is dropped.
pub(super) fn cancel_all(waiting: &Waiting, pending: &PendingLogins) {
    for grant in waiting.running() {
        pending.cancel(grant);
    }
}

/// Handles `SessionCmd::GrantQrGenerate`: answers `QrGrantDone`, `LoginCancelled` or an error,
/// with progress events on the way. The session lock is not taken: a grant adds a device to the
/// account, it does not change this session.
pub(super) async fn grant_qr_generate(
    request: RequestId,
    ctx: &CoreCtx,
    lock: &SessionLock,
    pending: &PendingLogins,
    waiting: &Waiting,
) {
    run(
        request,
        Flow::Generate,
        ctx,
        lock,
        pending,
        waiting,
        LOGIN_TIMEOUT,
    )
    .await;
}

/// Handles `SessionCmd::GrantQrScan`: the same answers as `grant_qr_generate`. A QR code that
/// cannot be read is answered at once, before any network use.
pub(super) async fn grant_qr_scan(
    request: RequestId,
    qr: Vec<u8>,
    ctx: &CoreCtx,
    lock: &SessionLock,
    pending: &PendingLogins,
    waiting: &Waiting,
) {
    let data = match QrCodeData::from_bytes(&qr) {
        Ok(data) => data,
        Err(err) => {
            tracing::warn!(error = %err, "the QR code cannot be read");
            ctx.error(
                Area::Session,
                Some(request),
                QrGrantError::InvalidCode.kind(),
            );
            return;
        }
    };
    run(
        request,
        Flow::Scan { data },
        ctx,
        lock,
        pending,
        waiting,
        LOGIN_TIMEOUT,
    )
    .await;
}

/// Handles `SessionCmd::GrantQrCheckCode`: sends the code typed by the user to the generate grant
/// waiting for it. A code above 99 is ignored and the grant keeps waiting. A code for an unknown or
/// finished grant is ignored.
pub(super) async fn check_code(grant: RequestId, code: u8, waiting: &Waiting) {
    if !valid_check_code(code) {
        // Not taken: the grant keeps waiting for a valid code.
        tracing::warn!(code, "the check code is not two digits");
        return;
    }
    let Some(sender) = waiting.take_check(grant) else {
        tracing::debug!(?grant, "no QR grant waits for a check code");
        return;
    };
    if let Err(err) = sender.send(code).await {
        tracing::warn!(error = %err, "the check code was not delivered");
    }
}

/// Handles `SessionCmd::GrantQrContinue`: confirms to the grant waiting for the approval page to
/// be open, so it goes on. Nothing waits for it: a no-op.
pub(super) async fn continue_grant(grant: RequestId, waiting: &Waiting) {
    let Some(sender) = waiting.take_continuation(grant) else {
        tracing::debug!(?grant, "no QR grant waits for the approval");
        return;
    };
    if let Err(err) = sender.confirm().await {
        tracing::warn!(error = %err, "the approval was not confirmed");
    }
}

/// Whether `code` can be a check code: the MSC4108 check codes are two digits, 0 to 99.
fn valid_check_code(code: u8) -> bool {
    code <= 99
}

/// Runs the grant in its own task and answers `request` with how it ended.
///
/// The session lock is taken only to read the client and to register the grant, and again to
/// answer it: a logout holds it while it cancels the grants and ends the session. So a grant
/// either starts before a logout, and is cancelled by it, or finds no client; and a grant that
/// ends after a logout is not answered as done.
async fn run(
    request: RequestId,
    flow: Flow,
    ctx: &CoreCtx,
    lock: &SessionLock,
    pending: &PendingLogins,
    waiting: &Waiting,
    timeout: Duration,
) {
    // Registered before waiting for the lock, so a cancel sent from now on is not lost, even
    // while the grant waits for the session lock.
    let (registration, mut cancelled) = pending.register(request);
    let started = {
        let _guard = lock.lock().await;
        ctx.client().inspect(|_| waiting.start(request))
    };
    let Some(client) = started else {
        if cancelled.try_recv().is_ok() {
            // Cancelled while waiting for the lock: the grant never started, and the cancel is
            // answered as such.
            ctx.emit(Event::Session(SessionEvt::LoginCancelled { request }));
            return;
        }
        tracing::warn!("a QR grant needs a logged-in device");
        ctx.error(Area::Session, Some(request), SessionError::NoClient.kind());
        return;
    };
    let task = tokio::spawn(dispatch(
        request,
        flow,
        client,
        ctx.clone(),
        waiting.clone(),
        cancelled,
        timeout,
    ));
    let joined = task.await;
    waiting.stop(request);
    drop(registration);
    let finished = match joined {
        Ok(finished) => finished,
        Err(err) => {
            // The panic text stays in the logs: the UI gets a fixed kind.
            tracing::error!(error = %err, "the QR grant task failed");
            ctx.error(
                Area::Session,
                Some(request),
                ErrorKind::Other(FAILED.to_owned()),
            );
            return;
        }
    };
    match finished {
        Ok(Finished::Granted) => {
            let _guard = lock.lock().await;
            if ctx.client().is_some() {
                ctx.emit(Event::Session(SessionEvt::QrGrantDone { request }));
            } else {
                // Logged out while the grant ended: nothing is granted from this session any more.
                ctx.emit(Event::Session(SessionEvt::LoginCancelled { request }));
            }
        }
        Ok(Finished::Cancelled) => {
            ctx.emit(Event::Session(SessionEvt::LoginCancelled { request }));
        }
        Err(err) => {
            // The SDK message stays in the logs: the UI gets the kind only.
            tracing::warn!(error = %err, "QR grant failed");
            ctx.error(Area::Session, Some(request), err.kind());
        }
    }
}

/// Dispatches the grant to its generate or scan variant.
async fn dispatch(
    request: RequestId,
    flow: Flow,
    client: Client,
    ctx: CoreCtx,
    waiting: Waiting,
    cancelled: tokio::sync::oneshot::Receiver<()>,
    timeout: Duration,
) -> Result<Finished, QrGrantError> {
    match flow {
        Flow::Generate => generate(request, &client, &ctx, &waiting, cancelled, timeout).await,
        Flow::Scan { data } => {
            scan(request, &client, &data, &ctx, &waiting, cancelled, timeout).await
        }
    }
}

/// The generate flow: this device shows the QR code, the new device scans it, the user types the
/// check code, the user approves the login in the browser, then the secrets are sent.
async fn generate(
    request: RequestId,
    client: &Client,
    ctx: &CoreCtx,
    waiting: &Waiting,
    cancelled: tokio::sync::oneshot::Receiver<()>,
    timeout: Duration,
) -> Result<Finished, QrGrantError> {
    // The SDK does not yield its initial state to a subscriber, so the start is announced here.
    emit_progress(ctx, request, QrGrantProgress::Starting);
    let oauth = client.oauth();
    let grant = oauth.grant_login_with_qr_code().generate();
    let progress = Box::pin(grant.subscribe_to_progress());
    let shown = Arc::new(AtomicBool::new(false));
    let forwarder = tokio::spawn(forward_generated(
        progress,
        ctx.clone(),
        request,
        waiting.clone(),
        Arc::clone(&shown),
    ));
    let mut guard = WaitingGuard {
        waiting: waiting.clone(),
        grant: request,
        forwarder,
    };

    let mut login = Box::pin(async move { grant.await });
    let outcome = drive(request, cancelled, timeout, waiting, &mut login).await;
    // The progress stream ends with the grant, so the forwarder has passed on every step it saw
    // once the grant is dropped.
    drop(login);
    guard.settle().await;
    drop(guard);
    finish(outcome, shown.load(Ordering::SeqCst))
}

/// The scan flow: this device reads the QR code of the new device and shows the check code, then
/// the user approves the login in the browser, then the secrets are sent.
async fn scan(
    request: RequestId,
    client: &Client,
    data: &QrCodeData,
    ctx: &CoreCtx,
    waiting: &Waiting,
    cancelled: tokio::sync::oneshot::Receiver<()>,
    timeout: Duration,
) -> Result<Finished, QrGrantError> {
    emit_progress(ctx, request, QrGrantProgress::Starting);
    let oauth = client.oauth();
    let grant = oauth.grant_login_with_qr_code().scan(data);
    let progress = Box::pin(grant.subscribe_to_progress());
    let forwarder = tokio::spawn(forward_scanned(
        progress,
        ctx.clone(),
        request,
        waiting.clone(),
    ));
    let mut guard = WaitingGuard {
        waiting: waiting.clone(),
        grant: request,
        forwarder,
    };

    let mut login = Box::pin(async move { grant.await });
    let outcome = drive(request, cancelled, timeout, waiting, &mut login).await;
    drop(login);
    guard.settle().await;
    drop(guard);
    // The scanned code exists before the grant starts, so a failure here is not a missing feature.
    finish(outcome, true)
}

/// Runs the SDK grant `login` until it finishes, the grant is cancelled, or `timeout` passes.
///
/// A cancel or a timeout while the approval waits is sent to the grant through its continuation
/// sender, and the grant is given [`WIND_DOWN`] to end, so the new device is told it was cancelled.
/// The caller drops `login` afterwards, whatever happened.
async fn drive<T>(
    request: RequestId,
    mut cancelled: oneshot::Receiver<()>,
    timeout: Duration,
    waiting: &Waiting,
    login: &mut (impl Future<Output = T> + Unpin),
) -> Outcome<T> {
    let outcome = tokio::select! {
        // Only a real cancel counts: a dropped sender (the registration is gone) must not cancel.
        Ok(()) = &mut cancelled => {
            tracing::info!(?request, "QR grant cancelled");
            Outcome::Cancelled
        }
        done = tokio::time::timeout(timeout, &mut *login) => match done {
            Ok(value) => return Outcome::Done(value),
            Err(_) => {
                tracing::warn!(?request, "QR grant timed out");
                Outcome::TimedOut
            }
        },
    };
    wind_down(request, waiting, login).await;
    outcome
}

/// Tells a grant that waits for its approval to cancel, and waits up to [`WIND_DOWN`] for it to
/// end. A grant that does not wait for an approval has nothing to tell: it is just dropped.
async fn wind_down<T>(
    request: RequestId,
    waiting: &Waiting,
    login: &mut (impl Future<Output = T> + Unpin),
) {
    let Some(sender) = waiting.take_continuation(request) else {
        return;
    };
    if let Err(err) = sender.cancel().await {
        tracing::warn!(error = %err, "the cancel was not delivered to the QR grant");
    }
    if tokio::time::timeout(WIND_DOWN, login).await.is_err() {
        tracing::warn!(?request, "the QR grant did not end after its cancel");
    }
}

/// Ends a grant: its outcome as an answer. A cancelled or timed-out grant has had its SDK future
/// dropped; the new device hears of the cancel from the SDK when the approval was waiting.
fn finish(
    outcome: Outcome<Result<(), QRCodeGrantLoginError>>,
    shown: bool,
) -> Result<Finished, QrGrantError> {
    match outcome {
        Outcome::Done(Ok(())) => Ok(Finished::Granted),
        Outcome::Done(Err(err)) => Err(QrGrantError::from_sdk(err, shown)),
        Outcome::Cancelled => Ok(Finished::Cancelled),
        Outcome::TimedOut => Err(SessionError::LoginTimedOut.into()),
    }
}

/// Forwards the steps of a generate grant to the UI, and keeps the senders the user answers with
/// (check code, approval) in `waiting` before their step is shown. Sets `shown` on every step
/// after the start.
///
/// Reliance: the SDK progress is latest-value, so a step can be skipped if the next one arrives
/// before this reads it. Every step after the start comes after the QR code was created, so `shown`
/// stays right even when `QrReady` itself is skipped. The UI also relies on the human gate: the new
/// device scans the code only after the user sees it, and the check code is only asked after it.
async fn forward_generated(
    mut progress: impl Stream<Item = GrantLoginProgress<GeneratedQrProgress>> + Unpin,
    ctx: CoreCtx,
    request: RequestId,
    waiting: Waiting,
    shown: Arc<AtomicBool>,
) {
    while let Some(step) = progress.next().await {
        if !matches!(step, GrantLoginProgress::Starting) {
            shown.store(true, Ordering::SeqCst);
        }
        if let GrantLoginProgress::EstablishingSecureChannel(GeneratedQrProgress::QrScanned(
            sender,
        )) = &step
        {
            waiting.insert_check(request, sender.clone());
        }
        keep_continuation(&step, &waiting, request);
        if let Some(step_progress) = generated_progress(&step) {
            emit_progress(&ctx, request, step_progress);
        }
    }
}

/// Forwards the steps of a scan grant to the UI, and keeps the approval sender in `waiting`.
async fn forward_scanned(
    mut progress: impl Stream<Item = GrantLoginProgress<QrProgress>> + Unpin,
    ctx: CoreCtx,
    request: RequestId,
    waiting: Waiting,
) {
    while let Some(step) = progress.next().await {
        keep_continuation(&step, &waiting, request);
        if let Some(step_progress) = scanned_progress(&step) {
            emit_progress(&ctx, request, step_progress);
        }
    }
}

/// Keeps the continuation sender of the approval step, so [`continue_grant`] can reach it. Kept
/// before the step is shown, so the UI never answers before the sender is there.
fn keep_continuation<Q>(step: &GrantLoginProgress<Q>, waiting: &Waiting, request: RequestId) {
    if let GrantLoginProgress::WaitingForAuth {
        continuation_sender,
        ..
    } = step
    {
        waiting.insert_continuation(request, continuation_sender.clone());
    }
}

/// Emits one step of a QR grant.
fn emit_progress(ctx: &CoreCtx, request: RequestId, progress: QrGrantProgress) {
    ctx.emit(Event::Session(SessionEvt::QrGrantProgress {
        request,
        progress,
    }));
}

/// The UI step of a step of the generate flow. `None` for `Done`, which the grant's answer follows.
/// The check code sender of `QrScanned` and the continuation sender are kept by the forwarder.
fn generated_progress(step: &GrantLoginProgress<GeneratedQrProgress>) -> Option<QrGrantProgress> {
    match step {
        GrantLoginProgress::Starting => Some(QrGrantProgress::Starting),
        GrantLoginProgress::EstablishingSecureChannel(GeneratedQrProgress::QrReady(data)) => {
            Some(QrGrantProgress::QrReady {
                data: data.to_bytes(),
            })
        }
        GrantLoginProgress::EstablishingSecureChannel(GeneratedQrProgress::QrScanned(_)) => {
            Some(QrGrantProgress::QrScanned)
        }
        GrantLoginProgress::WaitingForAuth {
            verification_uri, ..
        } => Some(QrGrantProgress::WaitingForAuth {
            uri: verification_uri.to_string(),
        }),
        GrantLoginProgress::SyncingSecrets => Some(QrGrantProgress::SyncingSecrets),
        GrantLoginProgress::Done => None,
    }
}

/// The UI step of a step of the scan flow. `None` for `Done`, which the grant's answer follows.
fn scanned_progress(step: &GrantLoginProgress<QrProgress>) -> Option<QrGrantProgress> {
    match step {
        GrantLoginProgress::Starting => Some(QrGrantProgress::Starting),
        GrantLoginProgress::EstablishingSecureChannel(QrProgress { check_code }) => {
            Some(QrGrantProgress::ShowCheckCode { code: *check_code })
        }
        GrantLoginProgress::WaitingForAuth {
            verification_uri, ..
        } => Some(QrGrantProgress::WaitingForAuth {
            uri: verification_uri.to_string(),
        }),
        GrantLoginProgress::SyncingSecrets => Some(QrGrantProgress::SyncingSecrets),
        GrantLoginProgress::Done => None,
    }
}

/// A failure of a QR grant, and what the UI is told about it.
#[derive(Debug, thiserror::Error)]
pub(super) enum QrGrantError {
    /// The QR code bytes cannot be read, or use a protocol version this client does not support.
    #[error("the QR code cannot be read")]
    InvalidCode,
    /// The homeserver does not offer QR login (no MSC4108 rendezvous).
    #[error("QR login is not supported by the server")]
    Unsupported,
    /// The check code typed by the user does not match the one on the other device.
    #[error("the check code does not match")]
    WrongCheckCode,
    /// This device has no cross-signing keys, or no secrets backup, to hand over to the new device.
    #[error("this device has no cross-signing keys or secrets backup to share")]
    NeedsCrossSigning,
    /// The SDK failed. The message is for the logs only.
    #[error("QR grant failed: {0}")]
    Sdk(QRCodeGrantLoginError),
    /// A session step failed: no session, the time limit.
    #[error(transparent)]
    Session(#[from] SessionError),
}

impl QrGrantError {
    /// Classifies a failure of the SDK grant. `shown` tells whether the flow already had its QR
    /// code (shown, or read from the new device). Before that, a 404 from the rendezvous endpoint
    /// means the server does not offer MSC4108, so it is reported as unsupported.
    fn from_sdk(err: QRCodeGrantLoginError, shown: bool) -> Self {
        match err {
            QRCodeGrantLoginError::NotFound if !shown => Self::Unsupported,
            QRCodeGrantLoginError::SecureChannel(SecureChannelError::RendezvousChannel(
                ref http,
            )) if !shown && is_not_found(http) => Self::Unsupported,
            QRCodeGrantLoginError::InvalidCheckCode
            | QRCodeGrantLoginError::SecureChannel(SecureChannelError::InvalidCheckCode) => {
                Self::WrongCheckCode
            }
            QRCodeGrantLoginError::SecureChannel(SecureChannelError::UnsupportedQrCodeType) => {
                Self::InvalidCode
            }
            QRCodeGrantLoginError::MissingSecretsBackup(_) => Self::NeedsCrossSigning,
            other => Self::Sdk(other),
        }
    }

    /// The category the UI shows for this failure. The SDK failure is generic: its message is
    /// not sent.
    fn kind(&self) -> ErrorKind {
        match self {
            Self::InvalidCode => ErrorKind::Other(QR_LOGIN_INVALID_CODE.to_owned()),
            Self::Unsupported => ErrorKind::Other(QR_LOGIN_UNSUPPORTED.to_owned()),
            Self::WrongCheckCode => ErrorKind::Other(QR_LOGIN_WRONG_CHECK_CODE.to_owned()),
            Self::NeedsCrossSigning => ErrorKind::Other(QR_GRANT_NEEDS_CROSS_SIGNING.to_owned()),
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

    use matrix_sdk::authentication::oauth::qrcode::QrCodeData;
    use tokio::sync::broadcast;

    use super::*;
    use crate::api::SessionCmd;
    use crate::ctx::AreaHandler;
    use crate::session::SessionHandler;
    use crate::test_util::{self, await_event};

    const TIMEOUT: Duration = Duration::from_secs(5);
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

    #[test]
    fn scanned_progress_shows_the_check_code() {
        let step = GrantLoginProgress::EstablishingSecureChannel(QrProgress { check_code: 42 });

        assert_eq!(
            scanned_progress(&step),
            Some(QrGrantProgress::ShowCheckCode { code: 42 })
        );
    }

    #[test]
    fn generated_progress_qr_ready_carries_the_qr_bytes() {
        let qr = QrCodeData::from_bytes(QR_CODE_DATA).unwrap();
        let step = GrantLoginProgress::EstablishingSecureChannel(GeneratedQrProgress::QrReady(qr));

        assert_eq!(
            generated_progress(&step),
            Some(QrGrantProgress::QrReady {
                data: QR_CODE_DATA.to_vec(),
            })
        );
    }

    #[test]
    fn start_and_secrets_steps_map_to_ui_steps_and_done_has_none() {
        assert_eq!(
            generated_progress(&GrantLoginProgress::Starting),
            Some(QrGrantProgress::Starting)
        );
        assert_eq!(
            generated_progress(&GrantLoginProgress::SyncingSecrets),
            Some(QrGrantProgress::SyncingSecrets)
        );
        assert_eq!(generated_progress(&GrantLoginProgress::Done), None);
        assert_eq!(scanned_progress(&GrantLoginProgress::Done), None);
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
    fn missing_sdk_check_code_maps_to_wrong_code() {
        let err = QRCodeGrantLoginError::SecureChannel(SecureChannelError::InvalidCheckCode);

        assert_eq!(
            QrGrantError::from_sdk(err, true).kind(),
            ErrorKind::Other(QR_LOGIN_WRONG_CHECK_CODE.to_owned())
        );
    }

    #[test]
    fn rendezvous_not_found_before_the_code_maps_to_unsupported() {
        let kind = QrGrantError::from_sdk(QRCodeGrantLoginError::NotFound, false).kind();

        assert_eq!(kind, ErrorKind::Other(QR_LOGIN_UNSUPPORTED.to_owned()));
    }

    #[test]
    fn missing_secrets_backup_maps_to_cross_signing_kind() {
        let err = QRCodeGrantLoginError::MissingSecretsBackup(None);

        assert_eq!(
            QrGrantError::from_sdk(err, true).kind(),
            ErrorKind::Other(QR_GRANT_NEEDS_CROSS_SIGNING.to_owned())
        );
    }

    #[test]
    fn sdk_failure_maps_to_generic_kind_without_its_message() {
        let err = QRCodeGrantLoginError::DeviceIDAlreadyInUse;
        let kind = QrGrantError::from_sdk(err, true).kind();

        assert_eq!(kind, ErrorKind::Other(FAILED.to_owned()));
    }

    #[tokio::test]
    async fn grant_without_session_answers_auth_error() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_on(dir.path());
        let request = RequestId::next();
        let handler = SessionHandler::default();

        handler
            .handle(SessionCmd::GrantQrGenerate { request }, &ctx)
            .await;

        let got = await_event(&mut rx, TIMEOUT, error_for(request)).await;
        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Session,
                request: Some(request),
                kind: SessionError::NoClient.kind(),
            })
        );
        assert!(!handler.pending.cancel(request));
        assert!(handler.qr_grants.is_empty());
    }

    #[tokio::test]
    async fn grant_scan_invalid_qr_bytes_answers_invalid_code() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_on(dir.path());
        let request = RequestId::next();
        let handler = SessionHandler::default();

        handler
            .handle(
                SessionCmd::GrantQrScan {
                    request,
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
        assert!(!handler.pending.cancel(request));
    }

    #[tokio::test]
    async fn cancelled_grant_ends_as_cancelled_and_leaves_nothing_waiting() {
        let pending = PendingLogins::default();
        let waiting = Waiting::default();
        let request = RequestId::next();
        let (_registration, cancelled) = pending.register(request);
        waiting.start(request);

        cancel_all(&waiting, &pending);
        // The SDK future never ends on its own: only the cancel ends the grant.
        let mut login = Box::pin(std::future::pending::<()>());
        let outcome = drive(request, cancelled, TIMEOUT, &waiting, &mut login).await;
        waiting.stop(request);

        assert!(matches!(outcome, Outcome::Cancelled));
        assert!(waiting.is_empty());
    }

    #[tokio::test]
    async fn cancel_right_after_the_command_is_not_lost() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_on(dir.path());
        let handler = Arc::new(SessionHandler::default());
        let request = RequestId::next();
        // The session lock is held, so the grant registers, then waits for the lock.
        let held = handler.lock.lock().await;
        let task = {
            let handler = Arc::clone(&handler);
            let ctx = ctx.clone();
            tokio::spawn(async move {
                handler
                    .handle(SessionCmd::GrantQrGenerate { request }, &ctx)
                    .await;
            })
        };
        tokio::task::yield_now().await;

        handler
            .handle(SessionCmd::CancelLogin { login: request }, &ctx)
            .await;
        drop(held);

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(
                evt,
                Event::Session(SessionEvt::LoginCancelled { request: r }) if *r == request
            )
        })
        .await;
        assert!(got.is_some(), "the cancel was lost");
        assert!(task.await.is_ok());
        assert!(handler.qr_grants.is_empty());
    }

    #[tokio::test]
    async fn cancel_all_cancels_each_running_grant() {
        let pending = PendingLogins::default();
        let waiting = Waiting::default();
        let grant = RequestId::next();
        let (_registration, mut cancelled) = pending.register(grant);
        waiting.start(grant);

        cancel_all(&waiting, &pending);

        assert!(cancelled.try_recv().is_ok());
        assert!(!pending.cancel(grant));
    }

    #[tokio::test]
    async fn waiting_guard_aborts_the_forwarder_and_forgets_the_grant() {
        let waiting = Waiting::default();
        let request = RequestId::next();
        let (dropped, dropped_rx) = oneshot::channel::<()>();
        // The forwarder owns `dropped`: it is dropped only when the task is aborted or ends.
        let forwarder = tokio::spawn(async move {
            let _dropped = dropped;
            std::future::pending::<()>().await;
        });
        let guard = WaitingGuard {
            waiting: waiting.clone(),
            grant: request,
            forwarder,
        };

        drop(guard);

        assert!(matches!(
            tokio::time::timeout(TIMEOUT, dropped_rx).await,
            Ok(Err(_))
        ));
        assert!(waiting.is_empty());
    }

    #[tokio::test]
    async fn grant_check_code_unknown_grant_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_on(dir.path());
        let handler = SessionHandler::default();

        handler
            .handle(
                SessionCmd::GrantQrCheckCode {
                    login: RequestId::next(),
                    code: 123,
                },
                &ctx,
            )
            .await;
        handler
            .handle(
                SessionCmd::GrantQrContinue {
                    login: RequestId::next(),
                },
                &ctx,
            )
            .await;

        assert!(rx.try_recv().is_err());
        assert!(handler.qr_grants.is_empty());
    }
}
