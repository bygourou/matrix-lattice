//! Watching the call of a room (8.1b): the room call is sent when watching starts, then each time it
//! changes. It changes when a membership event of the room syncs, or when a membership ends (the
//! earliest expiry). The watcher waits for either, and sends only what changed.

use std::sync::Arc;
use std::time::Duration;

use matrix_sdk::Room;
use matrix_sdk::event_handler::EventHandlerDropGuard;
use matrix_sdk::ruma::events::AnySyncStateEvent;
use matrix_sdk::ruma::serde::Raw;
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use tracing::warn;

use crate::api::calls::RoomCallVm;
use crate::api::{CallsEvt, Event, RoomId};
use crate::ctx::CoreCtx;

use super::membership::{MEMBER_EVENT_TYPE, next_expiry, read_state, room_call};

/// How long the watcher waits before it reads the call again after a failed read.
const READ_RETRY_MS: u64 = 5_000;

/// A watch of one room call. Dropping it stops the watcher and removes its event handler.
pub(crate) struct Watch {
    task: JoinHandle<()>,
    _handler: EventHandlerDropGuard,
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Starts watching the call of `room` for the device `me` (user, device). `clock` gives the time in
/// milliseconds since the Unix epoch, so expiry can be tested under a paused clock. The handler is
/// in place before the first read, so no membership event falls between the read and the handler.
pub(crate) fn start<C>(ctx: &CoreCtx, room: Room, me: (String, String), clock: C) -> Watch
where
    C: Fn() -> u64 + Send + 'static,
{
    let changed = Arc::new(Notify::new());
    let signal = Arc::clone(&changed);
    let handle = room.client().add_room_event_handler(
        room.room_id(),
        move |event: Raw<AnySyncStateEvent>| {
            let signal = Arc::clone(&signal);
            async move {
                if is_member_event(&event) {
                    signal.notify_one();
                }
            }
        },
    );
    let handler = room.client().event_handler_drop_guard(handle);
    let task = tokio::spawn(watch_room(ctx.clone(), room, me, changed, clock));
    Watch {
        task,
        _handler: handler,
    }
}

/// Whether a synced state event is a membership of a room call. The handler sees every state
/// event, so the type is checked here.
fn is_member_event(event: &Raw<AnySyncStateEvent>) -> bool {
    matches!(event.get_field::<String>("type"), Ok(Some(kind)) if kind == MEMBER_EVENT_TYPE)
}

/// The watcher loop: reads the call, sends it when it differs from the last one sent, then waits
/// for a membership event or for the earliest expiry, whichever comes first. A failed read is
/// retried after [`READ_RETRY_MS`], or sooner when a membership event syncs.
async fn watch_room<C>(
    ctx: CoreCtx,
    room: Room,
    me: (String, String),
    changed: Arc<Notify>,
    clock: C,
) where
    C: Fn() -> u64,
{
    let room_id = RoomId::from(room.room_id().as_str());
    let mut last: Option<Option<RoomCallVm>> = None;
    loop {
        let now = clock();
        let next = match read_state(&room).await {
            Ok(members) => {
                let call = room_call(&members, now, (me.0.as_str(), me.1.as_str()));
                if last.as_ref() != Some(&call) {
                    ctx.emit(Event::Calls(CallsEvt::RoomCall {
                        room: room_id.clone(),
                        call: call.clone(),
                    }));
                    last = Some(call);
                }
                next_expiry(&members, now)
            }
            Err(err) => {
                warn!("cannot read the call of a room: {err}");
                Some(now + READ_RETRY_MS)
            }
        };
        match next {
            Some(end) => {
                let wait = Duration::from_millis(end.saturating_sub(now));
                tokio::select! {
                    _ = changed.notified() => {}
                    _ = tokio::time::sleep(wait) => {}
                }
            }
            None => changed.notified().await,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;

    use super::*;
    use crate::api::calls::CallIntent;
    use crate::api::{CallsCmd, Event};
    use crate::calls::CallsHandler;
    use crate::calls::membership::{join_content, now_ms};
    use crate::calls::test_support::{
        ROOM, SERVICE, joined_room_with_state, member_event, serve_sync,
    };
    use crate::ctx::AreaHandler;
    use crate::test_util::{await_event, test_config};

    const BOB: &str = "@bob:localhost";
    const ALICE: &str = "@alice:localhost";

    /// A membership of `user` from `device` created now, so it is live for four hours.
    fn live_content(user: &str, device: &str, created_ts: u64) -> Value {
        let mut content = join_content(user, device, SERVICE, None, ROOM, &CallIntent::Video);
        content["created_ts"] = json!(created_ts);
        content
    }

    /// The state key of a membership of `user` from `device`.
    fn key(user: &str, device: &str) -> String {
        format!("_{user}_{device}_m.call")
    }

    /// Waits for a room call with `pred` true, and returns it.
    async fn next_call(
        events: &mut broadcast::Receiver<Event>,
        pred: impl Fn(&RoomCallVm) -> bool,
    ) -> RoomCallVm {
        let event = await_event(events, Duration::from_secs(5), |event| {
            matches!(event, Event::Calls(CallsEvt::RoomCall { call: Some(call), .. }) if pred(call))
        })
        .await
        .expect("a room call with the expected members");
        match event {
            Event::Calls(CallsEvt::RoomCall {
                call: Some(call), ..
            }) => call,
            other => panic!("unexpected event {other:?}"),
        }
    }

    /// The (user, device) of each member of `call`, in the order of the call.
    fn devices(call: &RoomCallVm) -> Vec<(String, String)> {
        call.members
            .iter()
            .map(|member| {
                (
                    member.user.as_str().to_owned(),
                    member.device.as_str().to_owned(),
                )
            })
            .collect()
    }

    /// The (user, device) pair of a member, as [`devices`] lists it.
    fn pair(user: &str, device: &str) -> (String, String) {
        (user.to_owned(), device.to_owned())
    }

    #[tokio::test]
    async fn watch_room_emits_members_and_updates_on_new_member_event() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = CoreCtx::new(test_config(dir.path()), broadcast::Sender::new(16));
        let mut events = ctx.subscribe_events();
        let server = MatrixMockServer::new().await;
        let bob = member_event(
            "$bob",
            BOB,
            &key(BOB, "LAPTOP"),
            live_content(BOB, "LAPTOP", now_ms()),
        );
        let (client, _room) = joined_room_with_state(&server, vec![bob]).await;
        ctx.set_client(Some(client.clone()));
        let handler = CallsHandler::default();
        handler
            .handle(
                CallsCmd::WatchRoom {
                    room: RoomId::from(ROOM),
                },
                &ctx,
            )
            .await;
        let first = next_call(&mut events, |call| call.members.len() == 1).await;
        assert_eq!(devices(&first), vec![pair(BOB, "LAPTOP")]);
        assert!(!first.joined_by_me);

        let alice = member_event(
            "$alice",
            ALICE,
            &key(ALICE, "PHONE"),
            live_content(ALICE, "PHONE", now_ms()),
        );
        let sync = json!({
            "next_batch": "s2",
            "rooms": {"join": {ROOM: {
                "state": {"events": [alice]},
                "timeline": {"events": [], "limited": false, "prev_batch": "p1"},
            }}},
        });
        serve_sync(&server, &client, sync).await;

        let second = next_call(&mut events, |call| call.members.len() == 2).await;
        assert!(devices(&second).contains(&pair(ALICE, "PHONE")));
        assert!(devices(&second).contains(&pair(BOB, "LAPTOP")));
    }

    #[tokio::test]
    async fn watch_room_drops_expired_member() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = CoreCtx::new(test_config(dir.path()), broadcast::Sender::new(16));
        let mut events = ctx.subscribe_events();
        let server = MatrixMockServer::new().await;
        let bob = member_event(
            "$bob",
            BOB,
            &key(BOB, "LAPTOP"),
            live_content(BOB, "LAPTOP", now_ms()),
        );
        // Created ten seconds ago with a one second lifetime: expired before the watch starts.
        let mut stale = live_content(ALICE, "PHONE", now_ms() - 10_000);
        stale["expires"] = json!(1000);
        let alice = member_event("$alice", ALICE, &key(ALICE, "PHONE"), stale);
        let (client, _room) = joined_room_with_state(&server, vec![bob, alice]).await;
        ctx.set_client(Some(client));
        // The handler owns the watch: it must outlive the call, or the watch is dropped at once.
        let handler = CallsHandler::default();
        handler
            .handle(
                CallsCmd::WatchRoom {
                    room: RoomId::from(ROOM),
                },
                &ctx,
            )
            .await;

        let call = next_call(&mut events, |_| true).await;

        assert_eq!(devices(&call), vec![pair(BOB, "LAPTOP")]);
    }

    #[tokio::test]
    async fn watch_room_reemits_when_a_member_expires() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = CoreCtx::new(test_config(dir.path()), broadcast::Sender::new(16));
        let mut events = ctx.subscribe_events();
        let server = MatrixMockServer::new().await;
        let base = now_ms();
        // Live for two seconds from `base`, so it expires while the watch runs.
        let mut short = live_content(ALICE, "PHONE", base);
        short["expires"] = json!(2000);
        let alice = member_event("$alice", ALICE, &key(ALICE, "PHONE"), short);
        let (_client, room) = joined_room_with_state(&server, vec![alice]).await;
        // From here on the clock is the paused tokio clock, offset to `base`.
        tokio::time::pause();
        let started = tokio::time::Instant::now();
        let clock = move || base + started.elapsed().as_millis() as u64;
        let _watch = start(&ctx, room, (BOB.to_owned(), "LAPTOP".to_owned()), clock);

        let live = next_call(&mut events, |call| call.members.len() == 1).await;
        assert_eq!(devices(&live), vec![pair(ALICE, "PHONE")]);

        tokio::time::advance(Duration::from_millis(2_000)).await;

        let expired = await_event(&mut events, Duration::from_secs(5), |event| {
            matches!(event, Event::Calls(CallsEvt::RoomCall { call: None, .. }))
        })
        .await;
        assert!(expired.is_some(), "the call is emptied when alice expires");
    }
}
