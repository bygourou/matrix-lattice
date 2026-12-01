//! Verification requests (4.4a): incoming and outgoing, self and other users, state tracking.
//! SAS itself is in `sas.rs`.

use std::collections::HashSet;
use std::pin::pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_util::StreamExt;
use matrix_sdk::Client;
use matrix_sdk::encryption::identities::RequestVerificationError;
use matrix_sdk::encryption::verification::VerificationRequestState;
use matrix_sdk::encryption::verification::{Verification, VerificationRequest};
use matrix_sdk::event_handler::EventHandlerHandle;
use matrix_sdk::ruma::events::key::verification::request::ToDeviceKeyVerificationRequestEvent;
use matrix_sdk::ruma::events::room::message::{MessageType, OriginalSyncRoomMessageEvent};
use tokio::task::JoinHandle;

use crate::api::crypto::{CryptoEvt, VerificationFlow, VerificationPhase};
use crate::api::{Area, DeviceId, ErrorKind, Event, RequestId, UserId};
use crate::ctx::CoreCtx;

use super::CryptoError;
use super::{qr, sas, wake};

/// In-room requests older than this are history (replayed by the first sync), not a dialog.
const MAX_REQUEST_AGE: Duration = Duration::from_secs(10 * 60);

/// Running flow trackers (task state of the handler, never a static).
///
/// Ownership: `Flows` owns the follower task (aborted on drop), the registration (the handlers
/// on the current client) and the trackers. The handlers capture `Arc<Trackers>` and `CoreCtx`.
/// `CoreCtx` holds the client, so the cycle client -> handler -> `CoreCtx` -> client is broken
/// only by `Registration::unregister`, which runs on every client change, logout included.
#[derive(Debug, Default)]
pub(super) struct Flows {
    trackers: Arc<Trackers>,
    registration: Arc<Mutex<Option<Registration>>>,
    /// Follows the client changes. One per `Flows`: started by the first `watch`.
    follower: Mutex<Option<JoinHandle<()>>>,
}

impl Drop for Flows {
    fn drop(&mut self) {
        if let Some(follower) = lock(&self.follower).take() {
            follower.abort();
        }
    }
}

/// The flows being followed, so a request seen twice (sync, then our own call) is tracked
/// once. A flow leaves the set when it ends (done or cancelled), and all of them leave it when
/// the client changes.
#[derive(Debug, Default)]
struct Trackers {
    flows: Mutex<HashSet<VerificationFlow>>,
}

impl Trackers {
    /// `true` when the flow was not followed yet.
    fn insert(&self, flow: &VerificationFlow) -> bool {
        lock(&self.flows).insert(flow.clone())
    }

    fn remove(&self, flow: &VerificationFlow) {
        lock(&self.flows).remove(flow);
    }

    fn clear(&self) {
        lock(&self.flows).clear();
    }

    /// The followed flows with `user`.
    fn of_user(&self, user: &str) -> Vec<VerificationFlow> {
        let flows = lock(&self.flows);
        flows.iter().filter(|f| f.user.0 == user).cloned().collect()
    }
}

/// Cancels the flows with `user` that are still alive before a new request goes out. The SDK
/// cancels BOTH requests when a second one with the same user starts while another is open, so
/// a stale one (unanswered, abandoned, or stuck mid-SAS) would kill the new request at once.
/// Ended flows are forgotten.
async fn cancel_stale(client: &Client, trackers: &Trackers, user: &str) {
    for flow in trackers.of_user(user) {
        let Some(request) = request_of(client, &flow).await else {
            trackers.remove(&flow);
            continue;
        };
        if request.is_done() || request.is_cancelled() {
            trackers.remove(&flow);
        } else if let Err(err) = request.cancel().await {
            tracing::warn!(error = %err, "verification: cancelling a stale request failed");
        }
    }
}

/// The handlers registered on one client.
#[derive(Debug)]
struct Registration {
    client: Client,
    handles: Vec<EventHandlerHandle>,
}

impl Registration {
    /// Removes the handlers from their client, which lets the client and `CoreCtx` drop.
    fn unregister(self) {
        let Registration { client, handles } = self;
        for handle in handles {
            client.remove_event_handler(handle);
        }
    }
}

/// Handles `CryptoCmd::WatchVerification`: the incoming handlers follow the current client.
/// Calling it again while the follower runs changes nothing.
pub(super) async fn watch(flows: &Flows, ctx: &CoreCtx) {
    // Subscribed before the client is read: a change from now on reaches the follower.
    let mut changes = ctx.client_changes();
    let current = changes.borrow_and_update().clone();
    if current.is_none() {
        ctx.error(Area::Crypto, None, CryptoError::NoClient.kind());
        return;
    }
    let mut follower = lock(&flows.follower);
    if follower.as_ref().is_some_and(|task| !task.is_finished()) {
        return;
    }
    follow_client(&flows.registration, &flows.trackers, ctx, current);
    let registration = Arc::clone(&flows.registration);
    let trackers = Arc::clone(&flows.trackers);
    let task_ctx = ctx.clone();
    *follower = Some(tokio::spawn(async move {
        while changes.changed().await.is_ok() {
            let current = changes.borrow_and_update().clone();
            follow_client(&registration, &trackers, &task_ctx, current);
        }
    }));
}

/// Handles `CryptoCmd::RequestVerification`: asks `user` (or our own other devices when `None`)
/// to verify, or only `device` of our own user when it is `Some`. Answers `VerificationStarted`.
pub(super) async fn request(
    request: RequestId,
    user: Option<UserId>,
    device: Option<DeviceId>,
    flows: &Flows,
    ctx: &CoreCtx,
) {
    let Some(client) = client_or_report(Some(request), ctx) else {
        return;
    };
    match device {
        Some(device) => request_device(request, user, device, &client, flows, ctx).await,
        None => request_user(request, user, &client, flows, ctx).await,
    }
}

/// Asks one of our own devices to verify. `user` must be `None` or our own id.
async fn request_device(
    request: RequestId,
    user: Option<UserId>,
    device: DeviceId,
    client: &Client,
    flows: &Flows,
    ctx: &CoreCtx,
) {
    let Some(own) = client.user_id().map(ToOwned::to_owned) else {
        return ctx.error(Area::Crypto, Some(request), CryptoError::NoClient.kind());
    };
    if user.is_some_and(|user| user.0.as_str() != own.as_str()) {
        let why = "device verification is only for our own user".to_owned();
        return ctx.error(Area::Crypto, Some(request), ErrorKind::Other(why));
    }
    let device_id = matrix_sdk::ruma::OwnedDeviceId::from(device.0.as_str());
    let device = match client.encryption().get_device(&own, &device_id).await {
        Ok(Some(device)) => device,
        Ok(None) => return ctx.error(Area::Crypto, Some(request), ErrorKind::NotFound),
        Err(err) => {
            tracing::warn!(error = %err, "verification: device store failed");
            return ctx.error(Area::Crypto, Some(request), ErrorKind::Crypto);
        }
    };
    cancel_stale(client, &flows.trackers, own.as_str()).await;
    match device.request_verification().await {
        Ok(sent) => started(request, sent, flows, ctx),
        Err(err) => report(Some(request), ctx, CryptoError::from(err)),
    }
}

/// Asks `user` (or our own other devices when `None`) to verify.
async fn request_user(
    request: RequestId,
    user: Option<UserId>,
    client: &Client,
    flows: &Flows,
    ctx: &CoreCtx,
) {
    let Some(target) = target_user(client, user) else {
        ctx.error(Area::Crypto, Some(request), CryptoError::NoClient.kind());
        return;
    };
    let identity = match client.encryption().get_user_identity(&target).await {
        Ok(Some(identity)) => Some(identity),
        Ok(None) => match client.encryption().request_user_identity(&target).await {
            Ok(identity) => identity,
            Err(err) => return report(Some(request), ctx, CryptoError::from(err)),
        },
        Err(err) => {
            tracing::warn!(error = %err, "verification: identity store failed");
            return ctx.error(Area::Crypto, Some(request), ErrorKind::Crypto);
        }
    };
    let Some(identity) = identity else {
        return ctx.error(Area::Crypto, Some(request), ErrorKind::NotFound);
    };
    cancel_stale(client, &flows.trackers, target.as_str()).await;
    match identity.request_verification().await {
        Ok(sent) => started(request, sent, flows, ctx),
        Err(RequestVerificationError::Sdk(err)) => {
            report(Some(request), ctx, CryptoError::from(err));
        }
        Err(RequestVerificationError::RoomCreation(user)) => {
            tracing::warn!(%user, "verification: no direct room to verify in");
            ctx.error(Area::Crypto, Some(request), ErrorKind::Crypto);
        }
    }
}

/// Tells the UI that `sent` is on its way, and follows it.
fn started(request: RequestId, sent: VerificationRequest, flows: &Flows, ctx: &CoreCtx) {
    ctx.emit(Event::Crypto(CryptoEvt::VerificationStarted {
        request,
        flow: flow_of(&sent),
    }));
    track(ctx, &flows.trackers, sent);
}

/// Handles `CryptoCmd::AcceptVerification`: accepts the request.
pub(super) async fn accept(flow: VerificationFlow, ctx: &CoreCtx) {
    let Some(client) = client_or_report(None, ctx) else {
        return;
    };
    let Some(request) = request_of(&client, &flow).await else {
        return not_found(ctx);
    };
    if let Err(err) = request.accept().await {
        report(None, ctx, CryptoError::from(err));
    }
}

/// Handles `CryptoCmd::CancelVerification`: cancels the request at any stage.
pub(super) async fn cancel(flow: VerificationFlow, ctx: &CoreCtx) {
    let Some(client) = client_or_report(None, ctx) else {
        return;
    };
    let Some(request) = request_of(&client, &flow).await else {
        return not_found(ctx);
    };
    if let Err(err) = request.cancel().await {
        report(None, ctx, CryptoError::from(err));
    }
}

/// Makes the registration match `client`: the old handlers go (and the trackers with them),
/// the new ones are added. Runs on every value of the client channel, so a replaced client
/// with no `None` in between is handled too.
fn follow_client(
    registration: &Mutex<Option<Registration>>,
    trackers: &Arc<Trackers>,
    ctx: &CoreCtx,
    client: Option<Client>,
) {
    trackers.clear();
    let mut slot = lock(registration);
    if let Some(stale) = slot.take() {
        stale.unregister();
    }
    *slot = client.map(|client| register(&client, trackers, ctx));
}

/// The logged-in client, or an error event for `request` (or without one) when there is none.
fn client_or_report(request: Option<RequestId>, ctx: &CoreCtx) -> Option<Client> {
    let client = ctx.client();
    if client.is_none() {
        ctx.error(Area::Crypto, request, CryptoError::NoClient.kind());
    }
    client
}

/// Builds the handlers for incoming to-device and in-room verification requests.
fn register(client: &Client, trackers: &Arc<Trackers>, ctx: &CoreCtx) -> Registration {
    let to_device = client.add_event_handler({
        let trackers = Arc::clone(trackers);
        let ctx = ctx.clone();
        move |ev: ToDeviceKeyVerificationRequestEvent, client: Client| {
            let trackers = Arc::clone(&trackers);
            let ctx = ctx.clone();
            async move { on_to_device(ev, client, trackers, ctx).await }
        }
    });
    let in_room = client.add_event_handler({
        let trackers = Arc::clone(trackers);
        let ctx = ctx.clone();
        move |ev: OriginalSyncRoomMessageEvent, client: Client| {
            let trackers = Arc::clone(&trackers);
            let ctx = ctx.clone();
            async move { on_room(ev, client, trackers, ctx).await }
        }
    });
    Registration {
        client: client.clone(),
        handles: vec![to_device, in_room],
    }
}

/// An incoming to-device verification request. The SDK has stored it before the handlers run.
async fn on_to_device(
    ev: ToDeviceKeyVerificationRequestEvent,
    client: Client,
    trackers: Arc<Trackers>,
    ctx: CoreCtx,
) {
    let flow_id = ev.content.transaction_id.as_str();
    if let Some(request) = client
        .encryption()
        .get_verification_request(&ev.sender, flow_id)
        .await
    {
        track(&ctx, &trackers, request);
    }
}

/// An in-room verification request. Ours are echoes, old ones are history, finished ones are
/// over: none of them opens a dialog.
async fn on_room(
    ev: OriginalSyncRoomMessageEvent,
    client: Client,
    trackers: Arc<Trackers>,
    ctx: CoreCtx,
) {
    let MessageType::VerificationRequest(_) = &ev.content.msgtype else {
        return;
    };
    if !is_recent(u64::from(ev.origin_server_ts.0)) {
        return;
    }
    let Some(request) = client
        .encryption()
        .get_verification_request(&ev.sender, ev.event_id.as_str())
        .await
    else {
        return;
    };
    if request.we_started() || request.is_done() || request.is_cancelled() {
        return;
    }
    track(&ctx, &trackers, request);
}

/// Follows one request: emits `VerificationRequested` and the phases, then hands SAS to
/// `sas.rs`. Does nothing when the flow is already followed.
fn track(ctx: &CoreCtx, trackers: &Arc<Trackers>, request: VerificationRequest) {
    let flow = flow_of(&request);
    if !trackers.insert(&flow) {
        return;
    }
    // Subscribed before the state is read. The stream yields only later changes; a change
    // between the two reads can then show up twice, and `last` drops the repeat.
    let changes = request.changes();
    let state = request.state();
    ctx.emit(Event::Crypto(CryptoEvt::VerificationRequested {
        flow: flow.clone(),
        we_started: request.we_started(),
        self_verification: request.is_self_verification(),
        other_device: other_device(&request, &state),
    }));
    let mut last = None;
    // Whatever the SDK answered on its own to this state leaves now, not at the next poll.
    wake::flush_soon(ctx);
    match follow(ctx, &flow, state, &mut last) {
        Step::Continue => {}
        Step::Over => return trackers.remove(&flow),
        Step::HandedOff => return,
    }
    let mut client_changes = ctx.client_changes();
    let ctx = ctx.clone();
    let trackers = Arc::clone(trackers);
    tokio::spawn(async move {
        let mut changes = pin!(changes);
        loop {
            tokio::select! {
                _ = client_changes.changed() => break,
                state = changes.next() => {
                    let Some(state) = state else { break };
                    wake::flush_soon(&ctx);
                    match follow(&ctx, &flow, state, &mut last) {
                        Step::Continue => {}
                        Step::Over => {
                            trackers.remove(&flow);
                            break;
                        }
                        Step::HandedOff => break,
                    }
                }
            }
        }
    });
}

/// What the tracker does after one request state.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    /// Keep following.
    Continue,
    /// Done or cancelled: stop and forget the flow.
    Over,
    /// SAS took over: stop following the request (the flow stays tracked).
    HandedOff,
}

/// Emits the phase of one request state, unless it is the phase already emitted (`last`).
fn follow(
    ctx: &CoreCtx,
    flow: &VerificationFlow,
    state: VerificationRequestState,
    last: &mut Option<VerificationPhase>,
) -> Step {
    if let VerificationRequestState::Transitioned { verification, .. } = state {
        match verification {
            Verification::SasV1(sas) => sas::track(ctx, flow.clone(), sas),
            Verification::QrV1(qr) => qr::track(ctx, flow.clone(), qr),
            // A method this client does not know: keep following the request.
            _ => return Step::Continue,
        }
        return Step::HandedOff;
    }
    let over = matches!(
        state,
        VerificationRequestState::Done | VerificationRequestState::Cancelled(_)
    );
    if let Some(phase) = phase_from_state(&state)
        && last.as_ref() != Some(&phase)
    {
        ctx.emit(Event::Crypto(CryptoEvt::VerificationState {
            flow: flow.clone(),
            phase: phase.clone(),
        }));
        *last = Some(phase);
    }
    if over { Step::Over } else { Step::Continue }
}

/// The phase a request state shows. `None` for `Transitioned`: the SAS tracker reports it.
fn phase_from_state(state: &VerificationRequestState) -> Option<VerificationPhase> {
    match state {
        VerificationRequestState::Created { .. } => Some(VerificationPhase::Waiting),
        VerificationRequestState::Requested { .. } => Some(VerificationPhase::Requested),
        VerificationRequestState::Ready { .. } => Some(VerificationPhase::Ready),
        VerificationRequestState::Transitioned { .. } => None,
        VerificationRequestState::Done => Some(VerificationPhase::Done),
        VerificationRequestState::Cancelled(info) => {
            Some(cancelled_phase(info.reason(), info.cancelled_by_us()))
        }
    }
}

/// The phase of a cancelled request. Takes the parts of the SDK's `CancelInfo` (its
/// constructor is private to the SDK).
fn cancelled_phase(reason: &str, by_us: bool) -> VerificationPhase {
    VerificationPhase::Cancelled {
        reason: reason.to_owned(),
        by_us,
    }
}

/// The other device of a to-device request, once the SDK knows it.
fn other_device(
    request: &VerificationRequest,
    state: &VerificationRequestState,
) -> Option<DeviceId> {
    if request.room_id().is_some() {
        return None;
    }
    match state {
        VerificationRequestState::Requested {
            other_device_data, ..
        }
        | VerificationRequestState::Ready {
            other_device_data, ..
        } => Some(DeviceId::from(other_device_data.device_id().as_str())),
        _ => None,
    }
}

/// The flow of a request: the other user (our own id for a self-verification) and the flow id.
fn flow_of(request: &VerificationRequest) -> VerificationFlow {
    VerificationFlow {
        user: UserId::from(request.other_user_id().as_str()),
        flow_id: request.flow_id().to_owned(),
    }
}

/// The user a request is for: `user`, or our own user for `None`.
fn target_user(client: &Client, user: Option<UserId>) -> Option<matrix_sdk::ruma::OwnedUserId> {
    match user {
        Some(user) => matrix_sdk::ruma::UserId::parse(&user.0).ok(),
        None => client.user_id().map(ToOwned::to_owned),
    }
}

/// The verification request of `flow`, if the SDK knows it.
async fn request_of(client: &Client, flow: &VerificationFlow) -> Option<VerificationRequest> {
    let user = matrix_sdk::ruma::UserId::parse(&flow.user.0).ok()?;
    client
        .encryption()
        .get_verification_request(&user, &flow.flow_id)
        .await
}

/// Whether a message sent at `sent_ms` (since the Unix epoch) is still a live request.
fn is_recent(sent_ms: u64) -> bool {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let sent = Duration::from_millis(sent_ms);
    now.saturating_sub(sent) <= MAX_REQUEST_AGE
}

/// Tells the UI that the flow is unknown.
fn not_found(ctx: &CoreCtx) {
    ctx.error(Area::Crypto, None, ErrorKind::NotFound);
}

/// Logs a failed command (the error text holds no secret) and tells the UI.
fn report(request: Option<RequestId>, ctx: &CoreCtx, err: CryptoError) {
    tracing::warn!(error = %err, "verification command failed");
    ctx.error(Area::Crypto, request, err.kind());
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::events::key::verification::VerificationMethod;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use wiremock::ResponseTemplate;

    use super::*;
    use crate::Core;
    use crate::api::{Command, CryptoCmd};
    use crate::test_util::{self, await_event};

    use super::super::test_support::{AccountData, ctx_with_client, drain, logged_in};

    fn flow() -> VerificationFlow {
        VerificationFlow {
            user: UserId::from("@alice:localhost"),
            flow_id: "$flow".to_owned(),
        }
    }

    fn auth_error(request: Option<RequestId>) -> Event {
        Event::Error {
            area: Area::Crypto,
            request,
            kind: ErrorKind::Auth,
        }
    }

    #[test]
    fn created_request_waits_for_the_other_side() {
        let state = VerificationRequestState::Created {
            our_methods: vec![VerificationMethod::SasV1],
        };

        assert_eq!(phase_from_state(&state), Some(VerificationPhase::Waiting));
    }

    #[test]
    fn done_request_emits_done_phase() {
        assert_eq!(
            phase_from_state(&VerificationRequestState::Done),
            Some(VerificationPhase::Done)
        );
    }

    #[test]
    fn cancelled_phase_keeps_reason_and_side() {
        assert_eq!(
            cancelled_phase("User declined the request", false),
            VerificationPhase::Cancelled {
                reason: "User declined the request".to_owned(),
                by_us: false,
            }
        );
    }

    #[test]
    fn repeated_phase_is_not_emitted_twice() {
        let ctx_dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_client(ctx_dir.path(), None);
        let mut last = None;

        let first = follow(&ctx, &flow(), VerificationRequestState::Done, &mut last);
        let repeat = follow(&ctx, &flow(), VerificationRequestState::Done, &mut last);

        assert_eq!(first, Step::Over);
        assert_eq!(repeat, Step::Over);
        assert_eq!(
            drain(&mut rx),
            vec![Event::Crypto(CryptoEvt::VerificationState {
                flow: flow(),
                phase: VerificationPhase::Done,
            })]
        );
    }

    #[test]
    fn request_older_than_the_limit_is_not_recent() {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let now = u64::try_from(now).unwrap_or(u64::MAX);
        let an_hour_ago = now.saturating_sub(60 * 60 * 1000);

        assert!(is_recent(now));
        assert!(!is_recent(an_hour_ago));
    }

    #[tokio::test]
    async fn accept_and_cancel_fail_without_client() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_client(dir.path(), None);

        accept(flow(), &ctx).await;
        cancel(flow(), &ctx).await;

        assert_eq!(drain(&mut rx), vec![auth_error(None); 2]);
    }

    #[tokio::test]
    async fn request_fails_without_client_with_its_request_id() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_client(dir.path(), None);
        let flows = Flows::default();
        let id = RequestId::next();

        request(id, None, None, &flows, &ctx).await;

        assert_eq!(drain(&mut rx), vec![auth_error(Some(id))]);
    }

    #[tokio::test]
    async fn watch_fails_without_client() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_client(dir.path(), None);

        watch(&Flows::default(), &ctx).await;

        assert_eq!(drain(&mut rx), vec![auth_error(None)]);
    }

    #[tokio::test]
    async fn watch_command_fails_without_client_through_the_handler() {
        let dir = tempfile::tempdir().unwrap();
        let handle = Core::start(test_util::test_config(dir.path()));
        let mut rx = handle.subscribe();

        handle
            .send(Command::Crypto(CryptoCmd::WatchVerification))
            .unwrap();
        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Error {
                    area: Area::Crypto,
                    request: None,
                    ..
                }
            )
        })
        .await;

        assert_eq!(got, Some(auth_error(None)));
    }

    #[tokio::test]
    async fn accept_and_cancel_report_not_found_for_unknown_flow() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client, _data) = logged_in(AccountData::default()).await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
        let not_found = Event::Error {
            area: Area::Crypto,
            request: None,
            kind: ErrorKind::NotFound,
        };

        accept(flow(), &ctx).await;
        let after_accept = drain(&mut rx);
        cancel(flow(), &ctx).await;
        let after_cancel = drain(&mut rx);

        assert_eq!(after_accept, vec![not_found.clone()]);
        assert_eq!(after_cancel, vec![not_found]);
    }

    #[tokio::test]
    async fn request_for_a_user_without_identity_reports_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client, _data) = logged_in(AccountData::default()).await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
        let flows = Flows::default();
        let id = RequestId::next();

        request(
            id,
            Some(UserId::from("@nobody:localhost")),
            None,
            &flows,
            &ctx,
        )
        .await;

        assert_eq!(
            drain(&mut rx),
            vec![Event::Error {
                area: Area::Crypto,
                request: Some(id),
                kind: ErrorKind::NotFound,
            }]
        );
    }

    #[tokio::test]
    async fn request_for_an_unknown_device_reports_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client, _data) = logged_in(AccountData::default()).await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
        let flows = Flows::default();
        let id = RequestId::next();

        request(id, None, Some(DeviceId::from("NOSUCHDEVICE")), &flows, &ctx).await;

        assert_eq!(
            drain(&mut rx),
            vec![Event::Error {
                area: Area::Crypto,
                request: Some(id),
                kind: ErrorKind::NotFound,
            }]
        );
    }

    #[tokio::test]
    async fn device_request_for_another_user_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client, _data) = logged_in(AccountData::default()).await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
        let flows = Flows::default();
        let id = RequestId::next();

        request(
            id,
            Some(UserId::from("@other:localhost")),
            Some(DeviceId::from("ANYDEVICE")),
            &flows,
            &ctx,
        )
        .await;

        assert_eq!(
            drain(&mut rx),
            vec![Event::Error {
                area: Area::Crypto,
                request: Some(id),
                kind: ErrorKind::Other("device verification is only for our own user".to_owned()),
            }]
        );
    }

    /// The handler count of the registration, if one is held.
    async fn registered_handles(flows: &Flows) -> Option<usize> {
        lock(&flows.registration)
            .as_ref()
            .map(|registration| registration.handles.len())
    }

    /// Waits until the registration has `expected` handles (or none), then checks it.
    async fn assert_registration(flows: &Flows, expected: Option<usize>) {
        for _ in 0..200 {
            if registered_handles(flows).await == expected {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(registered_handles(flows).await, expected);
    }

    #[tokio::test]
    async fn watch_registers_the_handlers_once_per_client() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client, _data) = logged_in(AccountData::default()).await;
        let (ctx, _rx) = ctx_with_client(dir.path(), Some(client));
        let flows = Flows::default();

        watch(&flows, &ctx).await;
        watch(&flows, &ctx).await;

        assert_eq!(registered_handles(&flows).await, Some(2));
    }

    #[tokio::test]
    async fn logout_removes_the_handlers_and_a_new_client_gets_them_again() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client, _data) = logged_in(AccountData::default()).await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client.clone()));
        let flows = Flows::default();
        watch(&flows, &ctx).await;
        assert_registration(&flows, Some(2)).await;

        ctx.set_client(None);
        assert_registration(&flows, None).await;
        watch(&flows, &ctx).await;
        assert_eq!(
            drain(&mut rx),
            vec![auth_error(None)],
            "watch without a client must report it"
        );

        // A client replaced by another one, with no None in between: handlers follow it.
        ctx.set_client(Some(client));
        assert_registration(&flows, Some(2)).await;
    }

    const ALICE: &str = "@alice:example.org";
    const BOB: &str = "@bob:example.org";
    const BOB_DEVICE: &str = "B0B0B0B0B";
    const ROOM: &str = "!room:example.org";

    /// The current time in milliseconds since the Unix epoch, `ago` before now.
    fn ms_ago(ago: Duration) -> u64 {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        u64::try_from(now.saturating_sub(ago).as_millis()).unwrap_or(u64::MAX)
    }

    /// A to-device verification request from `sender`'s device `BOB_DEVICE`.
    fn to_device_request(sender: &str, flow_id: &str, sent_ms: u64) -> Value {
        json!({
            "type": "m.key.verification.request",
            "sender": sender,
            "content": {
                "from_device": BOB_DEVICE,
                "methods": ["m.sas.v1"],
                "timestamp": sent_ms,
                "transaction_id": flow_id,
            }
        })
    }

    /// An in-room verification request sent by `sender` in `ROOM`.
    fn room_request(sender: &str, event_id: &str, sent_ms: u64) -> Value {
        json!({
            "type": "m.room.message",
            "event_id": event_id,
            "room_id": ROOM,
            "sender": sender,
            "origin_server_ts": sent_ms,
            "content": {
                "msgtype": "m.key.verification.request",
                "body": "Verification request",
                "from_device": BOB_DEVICE,
                "methods": ["m.sas.v1"],
                "to": ALICE,
            }
        })
    }

    /// Runs one sync of `client` delivering `to_device` events and `room_events` in `ROOM`.
    /// The handlers run inside `sync_once`, so their events are sent when it returns.
    async fn sync_with(
        server: &MatrixMockServer,
        client: &Client,
        to_device: Vec<Value>,
        room_events: Vec<Value>,
    ) {
        let body = json!({
            "next_batch": "s2",
            "to_device": { "events": to_device },
            "rooms": {
                "join": {
                    ROOM: {
                        "timeline": { "events": room_events, "prev_batch": "t0", "limited": false },
                        "state": { "events": [] }
                    }
                }
            }
        });
        let _scope = server
            .mock_sync()
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount_as_scoped()
            .await;
        client.sync_once(Default::default()).await.unwrap();
    }

    #[tokio::test]
    async fn to_device_request_emits_requested_then_state() {
        let server = MatrixMockServer::new().await;
        server.mock_crypto_endpoints_preset().await;
        let (alice, _bob) = server.set_up_alice_and_bob_for_encryption().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(alice.clone()));
        let flows = Flows::default();
        watch(&flows, &ctx).await;

        sync_with(
            &server,
            &alice,
            vec![to_device_request(BOB, "$txn", ms_ago(Duration::ZERO))],
            vec![],
        )
        .await;

        let flow = VerificationFlow {
            user: UserId::from(BOB),
            flow_id: "$txn".to_owned(),
        };
        assert_eq!(
            drain(&mut rx),
            vec![
                Event::Crypto(CryptoEvt::VerificationRequested {
                    flow: flow.clone(),
                    we_started: false,
                    self_verification: false,
                    other_device: Some(DeviceId::from(BOB_DEVICE)),
                }),
                Event::Crypto(CryptoEvt::VerificationState {
                    flow,
                    phase: VerificationPhase::Requested,
                }),
            ]
        );
    }

    /// The paths of the `sendToDevice` requests the server received so far.
    async fn wake_paths(server: &MatrixMockServer) -> Vec<String> {
        let received = server
            .server()
            .received_requests()
            .await
            .unwrap_or_default();
        received
            .iter()
            .map(|request| request.url.path().to_owned())
            .filter(|path| path.contains("/sendToDevice/"))
            .collect()
    }

    #[tokio::test]
    async fn tracked_request_wakes_the_encryption_sync() {
        let server = MatrixMockServer::new().await;
        server.mock_crypto_endpoints_preset().await;
        let (alice, _bob) = server.set_up_alice_and_bob_for_encryption().await;
        server.mock_send_to_device().ok().mount().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, _rx) = ctx_with_client(dir.path(), Some(alice.clone()));
        let flows = Flows::default();
        watch(&flows, &ctx).await;

        sync_with(
            &server,
            &alice,
            vec![],
            vec![room_request(BOB, "$fresh", ms_ago(Duration::ZERO))],
        )
        .await;

        // The wake-up is sent by a spawned task: poll for it (5 s at most).
        let mut paths = wake_paths(&server).await;
        for _ in 0..500 {
            if !paths.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
            paths = wake_paths(&server).await;
        }
        assert!(
            paths.iter().any(|path| path.contains(".sync_wake/")),
            "no wake-up sent, got {paths:?}"
        );
    }

    #[tokio::test]
    async fn old_in_room_request_emits_nothing() {
        let server = MatrixMockServer::new().await;
        server.mock_crypto_endpoints_preset().await;
        let (alice, _bob) = server.set_up_alice_and_bob_for_encryption().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(alice.clone()));
        let flows = Flows::default();
        watch(&flows, &ctx).await;
        let thirty_minutes = Duration::from_secs(30 * 60);

        sync_with(
            &server,
            &alice,
            vec![],
            vec![room_request(BOB, "$old", ms_ago(thirty_minutes))],
        )
        .await;

        assert_eq!(drain(&mut rx), Vec::<Event>::new());
    }

    #[tokio::test]
    async fn fresh_in_room_request_emits_requested() {
        let server = MatrixMockServer::new().await;
        server.mock_crypto_endpoints_preset().await;
        let (alice, _bob) = server.set_up_alice_and_bob_for_encryption().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(alice.clone()));
        let flows = Flows::default();
        watch(&flows, &ctx).await;

        sync_with(
            &server,
            &alice,
            vec![],
            vec![room_request(BOB, "$fresh", ms_ago(Duration::ZERO))],
        )
        .await;

        let flow = VerificationFlow {
            user: UserId::from(BOB),
            flow_id: "$fresh".to_owned(),
        };
        assert_eq!(
            drain(&mut rx),
            vec![
                Event::Crypto(CryptoEvt::VerificationRequested {
                    flow: flow.clone(),
                    we_started: false,
                    self_verification: false,
                    other_device: None,
                }),
                Event::Crypto(CryptoEvt::VerificationState {
                    flow,
                    phase: VerificationPhase::Requested,
                }),
            ]
        );
    }

    #[tokio::test]
    async fn stale_request_is_cancelled_before_a_new_one_with_the_same_user() {
        let server = MatrixMockServer::new().await;
        server.mock_crypto_endpoints_preset().await;
        let (alice, _bob) = server.set_up_alice_and_bob_for_encryption().await;
        server.mock_send_to_device().ok().mount().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, _rx) = ctx_with_client(dir.path(), Some(alice.clone()));
        let flows = Flows::default();
        watch(&flows, &ctx).await;
        sync_with(
            &server,
            &alice,
            vec![to_device_request(BOB, "$stale", ms_ago(Duration::ZERO))],
            vec![],
        )
        .await;
        let user = matrix_sdk::ruma::UserId::parse(BOB).unwrap();
        let stale = alice
            .encryption()
            .get_verification_request(&user, "$stale")
            .await
            .unwrap();
        assert!(!stale.is_cancelled());

        cancel_stale(&alice, &flows.trackers, BOB).await;

        assert!(stale.is_cancelled());
        // Another user's flows are left alone.
        assert!(flows.trackers.of_user(ALICE).is_empty());
    }

    #[tokio::test]
    async fn cancel_stale_forgets_ended_flows() {
        let server = MatrixMockServer::new().await;
        server.mock_crypto_endpoints_preset().await;
        let (alice, _bob) = server.set_up_alice_and_bob_for_encryption().await;
        let flows = Flows::default();
        let gone = VerificationFlow {
            user: UserId::from(BOB),
            flow_id: "$gone".to_owned(),
        };
        flows.trackers.insert(&gone);

        cancel_stale(&alice, &flows.trackers, BOB).await;

        assert!(flows.trackers.of_user(BOB).is_empty());
    }
}
