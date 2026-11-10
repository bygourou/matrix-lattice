//! Presence (W1 1.14): our own state, and the presence of other users. Sync sends our presence on
//! each request but delivers no presence events, so other users are read from the server, polled
//! by one watcher task.

use std::collections::HashMap;
use std::time::Duration;

use matrix_sdk::Client;
use matrix_sdk::ruma::api::client::presence::get_presence;
use matrix_sdk::ruma::presence::PresenceState as SdkPresenceState;
use matrix_sdk::ruma::{OwnedUserId, UserId as SdkUserId};

use crate::api::session::{Presence, PresenceState};
use crate::api::{Area, ErrorKind, Event, RequestId, SessionEvt, UserId};
use crate::ctx::CoreCtx;

use super::SessionError;
use super::account::{answer, running_client};

/// Period of the presence reads of a watch.
const PRESENCE_POLL: Duration = Duration::from_secs(60);

/// Task key of the presence watch: a new watch replaces it.
const WATCH_TASK: &str = "session.presence";

/// Error text for a user ID the server cannot be asked about.
const INVALID_USER: &str = "invalid user id";

/// Handles `SessionCmd::SetPresence`: sets our state and message on the server. Answers
/// `AccountDone`.
pub(super) async fn set_presence(
    request: RequestId,
    state: PresenceState,
    status_msg: Option<String>,
    ctx: &CoreCtx,
) {
    let result: Result<SessionEvt, SessionError> = async {
        let client = running_client(ctx)?;
        client
            .set_presence(sdk_state(state), status_msg, true)
            .await?;
        Ok(SessionEvt::AccountDone { request })
    }
    .await;
    answer(request, result, ctx);
}

/// Handles `SessionCmd::GetPresence`: answers `Presence` with this request.
pub(super) async fn get_presence(request: RequestId, user: UserId, ctx: &CoreCtx) {
    let Some(parsed) = parse_user(&user) else {
        return ctx.error(
            Area::Session,
            Some(request),
            ErrorKind::Other(INVALID_USER.to_owned()),
        );
    };
    let result: Result<SessionEvt, SessionError> = async {
        let client = running_client(ctx)?;
        let presence = read(&client, &parsed).await?;
        Ok(SessionEvt::Presence {
            request: Some(request),
            user,
            presence,
        })
    }
    .await;
    answer(request, result, ctx);
}

/// Handles `SessionCmd::WatchPresence`: replaces the previous watch. An empty list stops it.
pub(super) fn watch(users: Vec<UserId>, ctx: &CoreCtx) {
    watch_with_period(users, ctx, PRESENCE_POLL);
}

/// Starts the watch of `users`, reading them every `period`, or stops the watch when `users` is
/// empty. The first read happens at once.
fn watch_with_period(mut users: Vec<UserId>, ctx: &CoreCtx, period: Duration) {
    if users.is_empty() {
        ctx.abort_task(WATCH_TASK);
        return;
    }
    users.sort();
    users.dedup();
    let task = tokio::spawn(run(ctx.clone(), users, period));
    ctx.replace_task(WATCH_TASK, task.abort_handle());
}

/// Reads the watched users every `period` and emits each change. Ends when the client is cleared or
/// replaced: the UI sends `WatchPresence` again after the next login or restore.
async fn run(ctx: CoreCtx, users: Vec<UserId>, period: Duration) {
    let mut changes = ctx.client_changes();
    let mut last: HashMap<UserId, Presence> = HashMap::new();
    let mut poll = tokio::time::interval(period);
    loop {
        tokio::select! {
            _ = changes.changed() => return,
            _ = poll.tick() => {}
        }
        let Some(client) = ctx.client() else {
            return;
        };
        for user in &users {
            poll_one(&ctx, &client, user, &mut last).await;
        }
    }
}

/// Reads one watched user and emits its presence when it is new or changed. A failed read is
/// logged and skipped: the last emitted presence stays the reference.
async fn poll_one(
    ctx: &CoreCtx,
    client: &Client,
    user: &UserId,
    last: &mut HashMap<UserId, Presence>,
) {
    let Some(parsed) = parse_user(user) else {
        tracing::debug!(user = %user, "presence watch skips an invalid user id");
        return;
    };
    let presence = match read(client, &parsed).await {
        Ok(presence) => presence,
        Err(err) => {
            tracing::debug!(error = %err, "presence read failed");
            return;
        }
    };
    if last
        .get(user)
        .is_some_and(|seen| same_presence(seen, &presence))
    {
        return;
    }
    last.insert(user.clone(), presence.clone());
    ctx.emit(Event::Session(SessionEvt::Presence {
        request: None,
        user: user.clone(),
        presence,
    }));
}

/// Reads the presence of `user` from the server.
async fn read(client: &Client, user: &SdkUserId) -> Result<Presence, SessionError> {
    let response = client
        .send(get_presence::v3::Request::new(user.to_owned()))
        .await?;
    Ok(to_vm(response))
}

/// The user ID as the SDK parses it, `None` when it is not a valid one.
fn parse_user(user: &UserId) -> Option<OwnedUserId> {
    SdkUserId::parse(user.as_str()).ok()
}

/// Whether two reads show the same presence. The idle time is left out: it grows on every read.
fn same_presence(a: &Presence, b: &Presence) -> bool {
    a.state == b.state && a.status_msg == b.status_msg && a.currently_active == b.currently_active
}

/// The view of a presence read. `last_active_ago` becomes milliseconds.
fn to_vm(response: get_presence::v3::Response) -> Presence {
    Presence {
        state: state_of(&response.presence),
        status_msg: response.status_msg,
        last_active_ago_ms: response
            .last_active_ago
            .map(|ago| u64::try_from(ago.as_millis()).unwrap_or(u64::MAX)),
        currently_active: response.currently_active,
    }
}

/// The contract state of an SDK state. Offline and any state this build does not know read as
/// `Offline`.
fn state_of(state: &SdkPresenceState) -> PresenceState {
    match state {
        SdkPresenceState::Online => PresenceState::Online,
        SdkPresenceState::Unavailable => PresenceState::Unavailable,
        _ => PresenceState::Offline,
    }
}

/// The SDK state of a contract state.
fn sdk_state(state: PresenceState) -> SdkPresenceState {
    match state {
        PresenceState::Online => SdkPresenceState::Online,
        PresenceState::Unavailable => SdkPresenceState::Unavailable,
        PresenceState::Offline => SdkPresenceState::Offline,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use wiremock::matchers::{body_partial_json, method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::{Event, SessionCmd};
    use crate::ctx::AreaHandler;
    use crate::session::SessionHandler;
    use crate::session::account::tests::{
        TIMEOUT, answer_to, ctx_in, login, mock_json, server_with_login,
    };
    use crate::test_util::await_event;

    /// The presence endpoint of any user.
    const PRESENCE_STATUS: &str = r"^/_matrix/client/v3/presence/[^/]+/status$";

    /// The user the watch tests read.
    const ALICE: &str = "@alice:example.org";

    /// Whether an event is a presence event, of any request.
    fn is_presence(evt: &Event) -> bool {
        matches!(evt, Event::Session(SessionEvt::Presence { .. }))
    }

    #[tokio::test]
    async fn set_presence_puts_state_and_message() {
        let server = server_with_login().await;
        Mock::given(method("PUT"))
            .and(path_regex(PRESENCE_STATUS))
            .and(body_partial_json(json!({
                "presence": "unavailable",
                "status_msg": "In a meeting"
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(server.server())
            .await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        login(&ctx, &mut rx, &server).await;
        let request = RequestId::next();

        let got = answer_to(
            &ctx,
            &mut rx,
            SessionCmd::SetPresence {
                request,
                state: PresenceState::Unavailable,
                status_msg: Some("In a meeting".to_owned()),
            },
        )
        .await;

        assert_eq!(
            got,
            Some(Event::Session(SessionEvt::AccountDone { request }))
        );
    }

    #[tokio::test]
    async fn get_presence_reads_state_and_message() {
        let server = server_with_login().await;
        mock_json(
            &server,
            "GET",
            r"presence/[^/]*alice[^/]*/status$",
            json!({
                "presence": "online",
                "status_msg": "Coding",
                "last_active_ago": 4200,
                "currently_active": true
            }),
        )
        .await;
        mock_json(
            &server,
            "GET",
            r"presence/[^/]*bob[^/]*/status$",
            json!({"presence": "busy"}),
        )
        .await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        login(&ctx, &mut rx, &server).await;
        let request = RequestId::next();

        let got = answer_to(
            &ctx,
            &mut rx,
            SessionCmd::GetPresence {
                request,
                user: UserId::from(ALICE),
            },
        )
        .await;
        assert_eq!(
            got,
            Some(Event::Session(SessionEvt::Presence {
                request: Some(request),
                user: UserId::from(ALICE),
                presence: Presence {
                    state: PresenceState::Online,
                    status_msg: Some("Coding".to_owned()),
                    last_active_ago_ms: Some(4200),
                    currently_active: Some(true),
                },
            }))
        );

        // A state this build does not know reads as offline.
        let request = RequestId::next();
        let got = answer_to(
            &ctx,
            &mut rx,
            SessionCmd::GetPresence {
                request,
                user: UserId::from("@bob:example.org"),
            },
        )
        .await;
        let Some(Event::Session(SessionEvt::Presence { presence, .. })) = got else {
            panic!("no presence answer: {got:?}");
        };
        assert_eq!(presence.state, PresenceState::Offline);
    }

    #[tokio::test]
    async fn watch_emits_then_only_changes() {
        let server = server_with_login().await;
        // Two reads online, then unavailable for every later read.
        Mock::given(method("GET"))
            .and(path_regex(PRESENCE_STATUS))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "presence": "online",
                "status_msg": "Hi"
            })))
            .up_to_n_times(2)
            .mount(server.server())
            .await;
        mock_json(
            &server,
            "GET",
            PRESENCE_STATUS,
            json!({"presence": "unavailable", "status_msg": "Hi"}),
        )
        .await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        login(&ctx, &mut rx, &server).await;

        watch_with_period(vec![UserId::from(ALICE)], &ctx, Duration::from_millis(10));

        let first = await_event(&mut rx, TIMEOUT, is_presence).await;
        let Some(Event::Session(SessionEvt::Presence {
            request,
            user,
            presence,
        })) = first
        else {
            panic!("no first presence: {first:?}");
        };
        assert_eq!(request, None);
        assert_eq!(user, UserId::from(ALICE));
        assert_eq!(presence.state, PresenceState::Online);
        // The next event is the change: the repeated online read emitted nothing.
        let second = await_event(&mut rx, TIMEOUT, is_presence).await;
        let Some(Event::Session(SessionEvt::Presence { presence, .. })) = second else {
            panic!("no change seen: {second:?}");
        };
        assert_eq!(presence.state, PresenceState::Unavailable);
        ctx.abort_task(WATCH_TASK);
    }

    #[tokio::test]
    async fn empty_watch_stops() {
        let server = server_with_login().await;
        // Online once, unavailable for every later read: a watch still running would emit it.
        Mock::given(method("GET"))
            .and(path_regex(PRESENCE_STATUS))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"presence": "online"})))
            .up_to_n_times(1)
            .mount(server.server())
            .await;
        mock_json(
            &server,
            "GET",
            PRESENCE_STATUS,
            json!({"presence": "unavailable"}),
        )
        .await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        login(&ctx, &mut rx, &server).await;

        watch_with_period(vec![UserId::from(ALICE)], &ctx, Duration::from_millis(50));
        let first = await_event(&mut rx, TIMEOUT, is_presence).await;
        assert!(first.is_some(), "no first presence");

        SessionHandler::default()
            .handle(SessionCmd::WatchPresence { users: Vec::new() }, &ctx)
            .await;

        // Bounded wait for a change that must not come: the watch is stopped.
        let stray = await_event(&mut rx, Duration::from_millis(200), is_presence).await;
        assert_eq!(stray, None);
    }
}
