//! 2.13 Room notifications: our notification mode for one room, read and set through the
//! account push rules. `Default` means no per-room rule.

use matrix_sdk::Room;
use matrix_sdk::notification_settings::RoomNotificationMode;
use matrix_sdk::ruma::OwnedRoomId;

use crate::api::rooms::{NotifyMode, RoomsEvt};
use crate::api::{Event, RequestId, RoomId};
use crate::ctx::CoreCtx;

use super::{RoomsError, report};

/// Answers `RoomsEvt::RoomNotificationMode`.
pub(super) async fn get(request: RequestId, room: RoomId, ctx: &CoreCtx) {
    match read_mode(&room, ctx).await {
        Ok(mode) => ctx.emit(Event::Rooms(RoomsEvt::RoomNotificationMode {
            request,
            mode,
        })),
        Err(err) => {
            tracing::warn!(error = %err, "notification mode read failed");
            report(request, &err, ctx);
        }
    }
}

/// Sets the per-room mode; `Default` removes the per-room rule. Answers `RoomsEvt::ActionDone`.
pub(super) async fn set(request: RequestId, room: RoomId, mode: NotifyMode, ctx: &CoreCtx) {
    match write_mode(&room, mode, ctx).await {
        Ok(()) => ctx.emit(Event::Rooms(RoomsEvt::ActionDone { request })),
        Err(err) => {
            tracing::warn!(error = %err, "notification mode change failed");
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

/// The mode in effect: the user-defined one, or `Default` when the room has none.
async fn read_mode(room: &RoomId, ctx: &CoreCtx) -> Result<NotifyMode, RoomsError> {
    let room = find_room(room, ctx)?;
    let settings = room.client().notification_settings().await;
    let mode = settings
        .get_user_defined_room_notification_mode(room.room_id())
        .await;
    Ok(mode.map_or(NotifyMode::Default, from_sdk))
}

async fn write_mode(room: &RoomId, mode: NotifyMode, ctx: &CoreCtx) -> Result<(), RoomsError> {
    let room = find_room(room, ctx)?;
    let settings = room.client().notification_settings().await;
    let id = room.room_id();
    let outcome = match mode {
        NotifyMode::Default => settings.delete_user_defined_room_rules(id).await,
        NotifyMode::AllMessages => {
            settings
                .set_room_notification_mode(id, RoomNotificationMode::AllMessages)
                .await
        }
        NotifyMode::MentionsOnly => {
            settings
                .set_room_notification_mode(id, RoomNotificationMode::MentionsAndKeywordsOnly)
                .await
        }
        NotifyMode::Mute => {
            settings
                .set_room_notification_mode(id, RoomNotificationMode::Mute)
                .await
        }
    };
    outcome.map_err(|err| RoomsError::Sdk(err.to_string()))?;
    // The server echoes the change back only on a later sync, and that echo fills the
    // room cache without a notable update: set the cached mode and broadcast one now,
    // so the badge follows at once (see `rooms::notification_mode`). The mode is
    // re-read from this `settings`, which applied the change locally on success; a
    // fresh one (as `room.user_defined_notification_mode` builds) starts from the sync
    // store, which does not hold the change yet.
    let mode = settings.get_user_defined_room_notification_mode(id).await;
    crate::rooms::notification_mode::set_cached_notification_mode(&room, mode).await;
    Ok(())
}

/// Maps the SDK mode to the contract's. A user-defined mode is never `Default`.
fn from_sdk(mode: RoomNotificationMode) -> NotifyMode {
    match mode {
        RoomNotificationMode::AllMessages => NotifyMode::AllMessages,
        RoomNotificationMode::MentionsAndKeywordsOnly => NotifyMode::MentionsOnly,
        RoomNotificationMode::Mute => NotifyMode::Mute,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use matrix_sdk::config::SyncSettings;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{body_partial_json, method, path, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::ErrorKind;
    use crate::test_util::{self, await_event};

    const ROOM: &str = "!room:localhost";
    const TIMEOUT: Duration = Duration::from_secs(5);

    /// A mock server, a logged-in client synced with `ROOM` and the account data `account`,
    /// and a core context on it.
    struct Harness {
        server: MatrixMockServer,
        ctx: CoreCtx,
        rx: broadcast::Receiver<Event>,
        _dir: tempfile::TempDir,
    }

    async fn harness(account: Vec<Value>) -> Harness {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": "s1",
                "rooms": {
                    "join": {
                        ROOM: {
                            "state": { "events": [] },
                            "timeline": { "events": [], "limited": false, "prev_batch": "p" },
                            "unread_notifications": { "notification_count": 3, "highlight_count": 1 }
                        }
                    }
                },
                "account_data": { "events": account },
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

    /// Account data with a room rule for `ROOM`; `actions` is empty for mentions only, and
    /// holds `notify` for all messages.
    fn room_rule(actions: Value) -> Value {
        json!({
            "type": "m.push_rules",
            "content": { "global": {
                "override": [],
                "content": [],
                "sender": [],
                "underride": [],
                "room": [{ "rule_id": ROOM, "default": false, "enabled": true, "actions": actions }],
            } },
        })
    }

    #[test]
    fn sdk_modes_map_to_contract_modes() {
        assert_eq!(
            from_sdk(RoomNotificationMode::AllMessages),
            NotifyMode::AllMessages
        );
        assert_eq!(
            from_sdk(RoomNotificationMode::MentionsAndKeywordsOnly),
            NotifyMode::MentionsOnly
        );
        assert_eq!(from_sdk(RoomNotificationMode::Mute), NotifyMode::Mute);
    }

    #[tokio::test]
    async fn get_reads_the_room_rule() {
        let mut h = harness(vec![room_rule(json!([]))]).await;
        let request = RequestId::next();

        get(request, RoomId::from(ROOM), &h.ctx).await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::RoomNotificationMode { request: got, .. }) if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Rooms(RoomsEvt::RoomNotificationMode {
                request,
                mode: NotifyMode::MentionsOnly,
            }))
        );
    }

    #[tokio::test]
    async fn get_without_a_rule_is_default() {
        let mut h = harness(Vec::new()).await;
        let request = RequestId::next();

        get(request, RoomId::from(ROOM), &h.ctx).await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::RoomNotificationMode { request: got, .. }) if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Rooms(RoomsEvt::RoomNotificationMode {
                request,
                mode: NotifyMode::Default,
            }))
        );
    }

    #[tokio::test]
    async fn set_all_messages_puts_a_room_rule() {
        let mut h = harness(Vec::new()).await;
        Mock::given(method("PUT"))
            .and(path_regex(r"^/_matrix/client/v3/pushrules/global/room/.*$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        set(request, RoomId::from(ROOM), NotifyMode::AllMessages, &h.ctx).await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        h.server.server().verify().await;
    }

    #[tokio::test]
    async fn set_default_deletes_the_room_rule() {
        let mut h = harness(vec![room_rule(json!(["notify"]))]).await;
        Mock::given(method("DELETE"))
            .and(path_regex(r"^/_matrix/client/v3/pushrules/global/room/.*$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        set(request, RoomId::from(ROOM), NotifyMode::Default, &h.ctx).await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        h.server.server().verify().await;
    }

    /// Account data with a mute rule for `ROOM`: an override rule matching the room that
    /// does not notify.
    fn mute_rule() -> Value {
        json!({
            "type": "m.push_rules",
            "content": { "global": {
                "override": [{
                    "rule_id": ROOM,
                    "default": false,
                    "enabled": true,
                    "conditions": [{ "kind": "event_match", "key": "room_id", "pattern": ROOM }],
                    "actions": [],
                }],
                "content": [],
                "sender": [],
                "underride": [],
                "room": [],
            } },
        })
    }

    #[tokio::test]
    async fn get_reads_a_mute_override() {
        let mut h = harness(vec![mute_rule()]).await;
        let request = RequestId::next();

        get(request, RoomId::from(ROOM), &h.ctx).await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::RoomNotificationMode { request: got, .. }) if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Rooms(RoomsEvt::RoomNotificationMode {
                request,
                mode: NotifyMode::Mute,
            }))
        );
    }

    #[tokio::test]
    async fn set_mentions_only_puts_a_room_rule_without_notify() {
        let mut h = harness(Vec::new()).await;
        Mock::given(method("PUT"))
            .and(path_regex(r"^/_matrix/client/v3/pushrules/global/room/.*$"))
            .and(body_partial_json(json!({ "actions": [] })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        set(
            request,
            RoomId::from(ROOM),
            NotifyMode::MentionsOnly,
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
    async fn set_mute_puts_an_override_rule() {
        let mut h = harness(Vec::new()).await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/pushrules/global/override/.*$",
            ))
            .and(body_partial_json(json!({
                "conditions": [{ "kind": "event_match", "key": "room_id", "pattern": ROOM }],
                "actions": [],
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        set(request, RoomId::from(ROOM), NotifyMode::Mute, &h.ctx).await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        h.server.server().verify().await;
    }

    /// Waits for a room-info notable update of `ROOM` on `updates`, within `TIMEOUT`.
    async fn notable_for_room(
        updates: &mut broadcast::Receiver<matrix_sdk_base::RoomInfoNotableUpdate>,
    ) -> bool {
        tokio::time::timeout(TIMEOUT, async {
            loop {
                match updates.recv().await {
                    Ok(update) if update.room_id.as_str() == ROOM => return true,
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(_) => return false,
                }
            }
        })
        .await
        .is_ok()
    }

    /// Waits for the `ActionDone` answer to `request`.
    async fn action_done(rx: &mut broadcast::Receiver<Event>, request: RequestId) {
        let got = await_event(rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
    }

    /// Setting the mode through this path zeroes the badge of a muted room at once, with
    /// no further sync, and setting it back to the default brings the badge back. Both
    /// changes fill (or clear) the cached mode the badge reads and emit the room-info
    /// notable update the room list feed re-reads the room on: the mock server only
    /// answers the push-rules writes, it sends no sync echo.
    #[tokio::test]
    async fn set_mode_badge_refreshes_without_sync() {
        let mut h = harness(Vec::new()).await;
        for (verb, kind) in [
            ("PUT", "override"),
            ("DELETE", "override"),
            ("DELETE", "room"),
        ] {
            Mock::given(method(verb))
                .and(path_regex(format!(
                    r"^/_matrix/client/v3/pushrules/global/{kind}/.*$"
                )))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
                .mount(h.server.server())
                .await;
        }
        let client = h.ctx.client().unwrap();
        let room = find_room(&RoomId::from(ROOM), &h.ctx).unwrap();
        assert_eq!(crate::rooms::unread_messages(&room), 3);
        assert_eq!(crate::rooms::unread_mentions(&room), 1);
        let mut updates = client.room_info_notable_update_receiver();

        let request = RequestId::next();
        set(request, RoomId::from(ROOM), NotifyMode::Mute, &h.ctx).await;
        action_done(&mut h.rx, request).await;

        assert_eq!(
            room.cached_user_defined_notification_mode(),
            Some(RoomNotificationMode::Mute)
        );
        assert_eq!(crate::rooms::unread_messages(&room), 0);
        assert_eq!(crate::rooms::unread_mentions(&room), 0);
        assert!(
            notable_for_room(&mut updates).await,
            "no notable update on mute"
        );

        let request = RequestId::next();
        set(request, RoomId::from(ROOM), NotifyMode::Default, &h.ctx).await;
        action_done(&mut h.rx, request).await;

        assert_eq!(room.cached_user_defined_notification_mode(), None);
        assert_eq!(crate::rooms::unread_messages(&room), 3);
        assert_eq!(crate::rooms::unread_mentions(&room), 1);
        assert!(
            notable_for_room(&mut updates).await,
            "no notable update on unmute"
        );
    }

    #[tokio::test]
    async fn unknown_room_reports_not_found() {
        let mut h = harness(Vec::new()).await;
        let request = RequestId::next();

        get(request, RoomId::from("!missing:localhost"), &h.ctx).await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { area: crate::api::Area::Rooms, request: Some(got), .. } if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Error {
                area: crate::api::Area::Rooms,
                request: Some(request),
                kind: ErrorKind::NotFound,
            })
        );
    }
}
