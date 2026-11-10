//! 2.16 Pinned events: the room's pinned list with a text preview, and pin/unpin.

use matrix_sdk::ruma::events::room::message::MessageType;
use matrix_sdk::ruma::events::{
    AnySyncMessageLikeEvent, AnySyncTimelineEvent, SyncMessageLikeEvent,
};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{OwnedEventId, OwnedRoomId};
use matrix_sdk::{Room, deserialized_responses::TimelineEvent};
use serde_json::Value;

use crate::api::rooms::{PinnedEvent, RoomsEvt};
use crate::api::{Event, EventId, RequestId, RoomId, UserId};
use crate::ctx::CoreCtx;

use super::state_writes::{array_mut, modify};
use super::{RoomsError, report};

/// The state event that holds the pinned events.
const PINNED: &str = "m.room.pinned_events";

/// Answers `RoomsEvt::PinnedEvents`.
pub(super) async fn list(request: RequestId, room: RoomId, ctx: &CoreCtx) {
    match read_pins(&room, ctx).await {
        Ok(events) => ctx.emit(Event::Rooms(RoomsEvt::PinnedEvents { request, events })),
        Err(err) => {
            tracing::warn!(error = %err, "pinned events read failed");
            report(request, &err, ctx);
        }
    }
}

/// Pins an event. Answers `RoomsEvt::ActionDone`.
pub(super) async fn pin(request: RequestId, room: RoomId, event: EventId, ctx: &CoreCtx) {
    match change_pin(ctx, &room, &event, true).await {
        Ok(()) => ctx.emit(Event::Rooms(RoomsEvt::ActionDone { request })),
        Err(err) => {
            tracing::warn!(error = %err, "pin failed");
            report(request, &err, ctx);
        }
    }
}

/// Unpins an event. Answers `RoomsEvt::ActionDone`.
pub(super) async fn unpin(request: RequestId, room: RoomId, event: EventId, ctx: &CoreCtx) {
    match change_pin(ctx, &room, &event, false).await {
        Ok(()) => ctx.emit(Event::Rooms(RoomsEvt::ActionDone { request })),
        Err(err) => {
            tracing::warn!(error = %err, "unpin failed");
            report(request, &err, ctx);
        }
    }
}

/// The room, if it is known to the logged-in client.
fn find_room(room: &RoomId, ctx: &CoreCtx) -> Result<Room, RoomsError> {
    let client = ctx.client().ok_or(RoomsError::NotLoggedIn)?;
    // An ID that does not parse cannot name a known room.
    let id = OwnedRoomId::try_from(room.as_str()).map_err(|_| RoomsError::RoomNotFound)?;
    client.get_room(&id).ok_or(RoomsError::RoomNotFound)
}

/// The pinned events in the order of the room state. Events that cannot be loaded, or that
/// have no sender, are left out with a warning rather than failing the whole list.
async fn read_pins(room: &RoomId, ctx: &CoreCtx) -> Result<Vec<PinnedEvent>, RoomsError> {
    let room = find_room(room, ctx)?;
    // Without the state in the local store, ask the server for it.
    let ids = match room.pinned_event_ids() {
        Some(ids) => ids,
        None => room
            .load_pinned_events()
            .await
            .map_err(RoomsError::from_sdk)?
            .unwrap_or_default(),
    };

    let mut events = Vec::with_capacity(ids.len());
    for id in ids {
        match room.event(&id, None).await {
            Ok(event) => match preview(&id, &event) {
                Some(pinned) => events.push(pinned),
                None => tracing::warn!(event = %id, "pinned event has no sender, skipped"),
            },
            Err(err) => {
                tracing::warn!(event = %id, error = %err, "pinned event not loadable, skipped")
            }
        }
    }
    Ok(events)
}

/// Pins or unpins by editing the room's `m.room.pinned_events` state event. A pin appends the
/// event; an unpin removes its first entry. Nothing is sent when the list would not change.
async fn change_pin(
    ctx: &CoreCtx,
    room: &RoomId,
    event: &EventId,
    pin: bool,
) -> Result<(), RoomsError> {
    let room = find_room(room, ctx)?;
    let id = OwnedEventId::try_from(event.as_str())
        .map_err(|_| RoomsError::Sdk("invalid event id".to_owned()))?;
    modify(ctx, &room, PINNED, "", |content| {
        // Unpinning from a state without a list changes nothing: no list is created for it.
        if !pin && !content.contains_key("pinned") {
            return Ok(());
        }
        let pinned = array_mut(content, "pinned")?;
        let position = pinned
            .iter()
            .position(|entry| entry.as_str() == Some(id.as_str()));
        match (pin, position) {
            (true, None) => pinned.push(Value::from(id.as_str())),
            (false, Some(index)) => {
                pinned.remove(index);
            }
            _ => {}
        }
        Ok(())
    })
    .await
}

/// The contract's view of a loaded event; `None` when it has no sender.
fn preview(id: &OwnedEventId, event: &TimelineEvent) -> Option<PinnedEvent> {
    let sender = event.sender()?;
    Some(PinnedEvent {
        event: EventId::from(id.as_str()),
        sender: UserId::from(sender.as_str()),
        body: message_body(event.raw()),
        timestamp_ms: event.timestamp_raw().map(|ts| u64::from(ts.0)),
    })
}

/// The body of a plain text message; `None` for any other event, including other message
/// types (images, files, notices, emotes) which have no text preview.
fn message_body(raw: &Raw<AnySyncTimelineEvent>) -> Option<String> {
    match raw.deserialize().ok()? {
        AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomMessage(
            SyncMessageLikeEvent::Original(event),
        )) => match event.content.msgtype {
            MessageType::Text(text) => Some(text.body),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use matrix_sdk::config::SyncSettings;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::{Area, ErrorKind};
    use crate::rooms::state_writes::test_support::{mount_get, mount_stored_delayed};
    use crate::test_util::{self, await_event};

    const ROOM: &str = "!room:localhost";
    const TIMEOUT: Duration = Duration::from_secs(5);

    /// A mock server, a logged-in client synced with `ROOM` and the state events `state`,
    /// and a core context on it.
    struct Harness {
        server: MatrixMockServer,
        ctx: CoreCtx,
        rx: broadcast::Receiver<Event>,
        _dir: tempfile::TempDir,
    }

    async fn harness(state: Vec<Value>) -> Harness {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": "s1",
                "rooms": {
                    "join": {
                        ROOM: {
                            "state": { "events": state },
                            "timeline": { "events": [], "limited": false, "prev_batch": "p" }
                        }
                    }
                },
            })))
            .mount(server.server())
            .await;
        client.sync_once(SyncSettings::default()).await.unwrap();

        let dir = tempfile::tempdir().unwrap();
        let (events, rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client));
        Harness {
            server,
            ctx,
            rx,
            _dir: dir,
        }
    }

    /// The room's pinned state event, pinning `ids`.
    fn pinned_state(ids: &[&str]) -> Value {
        json!({
            "type": "m.room.pinned_events",
            "event_id": "$pins:localhost",
            "sender": "@alice:localhost",
            "origin_server_ts": 1,
            "state_key": "",
            "content": { "pinned": ids },
        })
    }

    #[tokio::test]
    async fn list_returns_loadable_pins_with_a_preview() {
        let mut h = harness(vec![pinned_state(&[
            "$a:localhost",
            "$img:localhost",
            "$gone:localhost",
            "$nosender:localhost",
        ])])
        .await;
        // `$a` is a text message; `$img` is an image, so it has no body; `$gone` is not found
        // and `$nosender` has no sender, so both are left out or skipped.
        Mock::given(method("GET"))
            .and(path_regex(r"/event/(\$|%24)a"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "event_id": "$a:localhost",
                "type": "m.room.message",
                "sender": "@bob:localhost",
                "origin_server_ts": 1000,
                "room_id": ROOM,
                "content": { "msgtype": "m.text", "body": "hello" },
            })))
            .mount(h.server.server())
            .await;
        Mock::given(method("GET"))
            .and(path_regex(r"/event/(\$|%24)img"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "event_id": "$img:localhost",
                "type": "m.room.message",
                "sender": "@bob:localhost",
                "origin_server_ts": 1001,
                "room_id": ROOM,
                "content": { "msgtype": "m.image", "body": "cat.png", "url": "mxc://localhost/cat" },
            })))
            .mount(h.server.server())
            .await;
        Mock::given(method("GET"))
            .and(path_regex(r"/event/(\$|%24)nosender"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "event_id": "$nosender:localhost",
                "type": "m.room.message",
                "origin_server_ts": 1002,
                "room_id": ROOM,
                "content": { "msgtype": "m.text", "body": "anonymous" },
            })))
            .mount(h.server.server())
            .await;
        Mock::given(method("GET"))
            .and(path_regex(r"/event/(\$|%24)gone"))
            .respond_with(ResponseTemplate::new(404).set_body_json(json!({
                "errcode": "M_NOT_FOUND",
                "error": "Event not found",
            })))
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        list(request, RoomId::from(ROOM), &h.ctx).await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::PinnedEvents { request: got, .. }) if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Rooms(RoomsEvt::PinnedEvents {
                request,
                events: vec![
                    PinnedEvent {
                        event: EventId::from("$a:localhost"),
                        sender: UserId::from("@bob:localhost"),
                        body: Some("hello".to_owned()),
                        timestamp_ms: Some(1000),
                    },
                    PinnedEvent {
                        event: EventId::from("$img:localhost"),
                        sender: UserId::from("@bob:localhost"),
                        body: None,
                        timestamp_ms: Some(1001),
                    },
                ],
            }))
        );
    }

    #[tokio::test]
    async fn pins_forbidden_keeps_its_kind() {
        // No pinned state in the local store, so the list asks the server for it.
        let mut h = harness(Vec::new()).await;
        Mock::given(method("GET"))
            .and(path_regex(r"/state/m\.room\.pinned_events/?$"))
            .respond_with(ResponseTemplate::new(403).set_body_json(json!({
                "errcode": "M_FORBIDDEN",
                "error": "not allowed",
            })))
            .expect(1)
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        list(request, RoomId::from(ROOM), &h.ctx).await;

        let got = await_event(
            &mut h.rx,
            TIMEOUT,
            |evt| matches!(evt, Event::Error { request: Some(got), .. } if *got == request),
        )
        .await;
        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::Forbidden,
            })
        );
        h.server.server().verify().await;
    }

    #[test]
    fn message_body_is_text_only() {
        let raw = |msgtype: Value| {
            let event = json!({
                "type": "m.room.message",
                "event_id": "$event:localhost",
                "sender": "@alice:localhost",
                "origin_server_ts": 1,
                "content": msgtype,
            });
            Raw::new(&event)
                .unwrap()
                .cast_unchecked::<AnySyncTimelineEvent>()
        };
        let text = raw(json!({ "msgtype": "m.text", "body": "hello" }));
        assert_eq!(message_body(&text), Some("hello".to_owned()));

        let image =
            raw(json!({ "msgtype": "m.image", "body": "cat.png", "url": "mxc://localhost/cat" }));
        assert_eq!(message_body(&image), None);
        let notice = raw(json!({ "msgtype": "m.notice", "body": "heads up" }));
        assert_eq!(message_body(&notice), None);
        let emote = raw(json!({ "msgtype": "m.emote", "body": "waves" }));
        assert_eq!(message_body(&emote), None);
    }

    #[tokio::test]
    async fn pin_puts_the_pinned_state() {
        let mut h = harness(vec![pinned_state(&[])]).await;
        mount_get(&h.server, PINNED, Some(json!({ "pinned": [] }))).await;
        Mock::given(method("PUT"))
            .and(path_regex(r"/state/m\.room\.pinned_events/?$"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "event_id": "$new:localhost" })),
            )
            .expect(1)
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        pin(
            request,
            RoomId::from(ROOM),
            EventId::from("$a:localhost"),
            &h.ctx,
        )
        .await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        h.server.server().verify().await;
    }

    #[tokio::test]
    async fn unpin_puts_the_pinned_state() {
        let mut h = harness(vec![pinned_state(&["$a:localhost"])]).await;
        mount_get(
            &h.server,
            PINNED,
            Some(json!({ "pinned": ["$a:localhost"] })),
        )
        .await;
        Mock::given(method("PUT"))
            .and(path_regex(r"/state/m\.room\.pinned_events/?$"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "event_id": "$new:localhost" })),
            )
            .expect(1)
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        unpin(
            request,
            RoomId::from(ROOM),
            EventId::from("$a:localhost"),
            &h.ctx,
        )
        .await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        h.server.server().verify().await;
    }

    /// Mounts a PUT of the pinned state that must never be sent.
    async fn forbid_put(server: &MatrixMockServer) {
        Mock::given(method("PUT"))
            .and(path_regex(r"/state/m\.room\.pinned_events/?$"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "event_id": "$new:localhost" })),
            )
            .expect(0)
            .mount(server.server())
            .await;
    }

    /// Mounts the GET of the pinned state, answering `status` with `body`.
    async fn mount_pinned_get(server: &MatrixMockServer, status: u16, body: Value) {
        Mock::given(method("GET"))
            .and(path_regex(r"/state/m\.room\.pinned_events/?$"))
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .mount(server.server())
            .await;
    }

    #[tokio::test]
    async fn pin_already_pinned_sends_no_put() {
        let mut h = harness(vec![pinned_state(&["$a:localhost"])]).await;
        mount_get(
            &h.server,
            PINNED,
            Some(json!({ "pinned": ["$a:localhost"] })),
        )
        .await;
        forbid_put(&h.server).await;
        let request = RequestId::next();

        pin(
            request,
            RoomId::from(ROOM),
            EventId::from("$a:localhost"),
            &h.ctx,
        )
        .await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        h.server.server().verify().await;
    }

    #[tokio::test]
    async fn unpin_absent_sends_no_put() {
        let mut h = harness(vec![pinned_state(&[])]).await;
        mount_get(&h.server, PINNED, Some(json!({}))).await;
        forbid_put(&h.server).await;
        let request = RequestId::next();

        unpin(
            request,
            RoomId::from(ROOM),
            EventId::from("$a:localhost"),
            &h.ctx,
        )
        .await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        h.server.server().verify().await;
    }

    #[tokio::test]
    async fn state_read_failure_answers_error_once() {
        let mut h = harness(vec![pinned_state(&[])]).await;
        mount_pinned_get(
            &h.server,
            403,
            json!({ "errcode": "M_FORBIDDEN", "error": "no access" }),
        )
        .await;
        forbid_put(&h.server).await;
        let request = RequestId::next();

        pin(
            request,
            RoomId::from(ROOM),
            EventId::from("$a:localhost"),
            &h.ctx,
        )
        .await;

        // The command has returned, so every answer it sends is already in the channel.
        let mut answers = Vec::new();
        while let Ok(evt) = h.rx.try_recv() {
            if matches!(&evt, Event::Error { request: Some(got), .. } if *got == request)
                || matches!(&evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
            {
                answers.push(evt);
            }
        }
        assert_eq!(
            answers,
            vec![Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::Forbidden,
            }]
        );
        h.server.server().verify().await;
    }

    #[tokio::test]
    async fn malformed_pinned_answers_error_without_put() {
        let mut h = harness(vec![pinned_state(&[])]).await;
        mount_pinned_get(&h.server, 200, json!({ "pinned": "oops" })).await;
        forbid_put(&h.server).await;
        let request = RequestId::next();

        pin(
            request,
            RoomId::from(ROOM),
            EventId::from("$a:localhost"),
            &h.ctx,
        )
        .await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { area: Area::Rooms, request: Some(got), .. } if *got == request)
        })
        .await;
        assert!(
            matches!(
                got,
                Some(Event::Error {
                    kind: ErrorKind::Other(_),
                    ..
                })
            ),
            "unexpected answer: {got:?}"
        );
        h.server.server().verify().await;
    }

    /// The two pins run at once. Their state GETs answer after a delay, so without the room's
    /// queue both would read the empty list and the second PUT would drop the first pin.
    #[tokio::test]
    async fn concurrent_pins_both_survive() {
        let mut h = harness(vec![pinned_state(&[])]).await;
        let stored = mount_stored_delayed(
            &h.server,
            PINNED,
            Some(json!({ "pinned": [] })),
            Duration::from_millis(100),
        )
        .await;
        let (first, second) = (RequestId::next(), RequestId::next());

        tokio::join!(
            pin(
                first,
                RoomId::from(ROOM),
                EventId::from("$a:localhost"),
                &h.ctx
            ),
            pin(
                second,
                RoomId::from(ROOM),
                EventId::from("$b:localhost"),
                &h.ctx
            ),
        );

        for _ in 0..2 {
            let got = await_event(&mut h.rx, TIMEOUT, |evt| {
                matches!(
                    evt,
                    Event::Rooms(RoomsEvt::ActionDone { .. }) | Event::Error { .. }
                )
            })
            .await;
            assert!(
                matches!(got, Some(Event::Rooms(RoomsEvt::ActionDone { .. }))),
                "unexpected answer: {got:?}"
            );
        }
        let content = stored.content().unwrap_or_default();
        let mut pinned: Vec<&str> = content["pinned"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        pinned.sort_unstable();
        assert_eq!(pinned, ["$a:localhost", "$b:localhost"]);
    }

    #[tokio::test]
    async fn unknown_room_reports_not_found() {
        let mut h = harness(Vec::new()).await;
        let request = RequestId::next();

        list(request, RoomId::from("!missing:localhost"), &h.ctx).await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { area: Area::Rooms, request: Some(got), .. } if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::NotFound,
            })
        );
    }
}
