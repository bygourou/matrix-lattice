//! 2.4 Room actions: favourite, low priority, read/unread, leave, forget.

use matrix_sdk::Room;
use matrix_sdk::ruma::api::client::receipt::create_receipt::v3::ReceiptType;
use matrix_sdk::ruma::events::receipt::ReceiptThread;

use crate::api::{Event, RequestId, RoomId, RoomsEvt};
use crate::ctx::CoreCtx;

use super::{RoomsError, report};

/// Sets or clears the favourite tag.
pub(super) async fn set_favourite(request: RequestId, room: RoomId, value: bool, ctx: &CoreCtx) {
    let outcome = match find(&room, ctx) {
        Ok(room) => room
            .set_is_favourite(value, None)
            .await
            .map_err(RoomsError::from_sdk),
        Err(err) => Err(err),
    };
    answer(request, outcome, ctx);
}

/// Sets or clears the low-priority tag.
pub(super) async fn set_low_priority(request: RequestId, room: RoomId, value: bool, ctx: &CoreCtx) {
    let outcome = match find(&room, ctx) {
        Ok(room) => room
            .set_is_low_priority(value, None)
            .await
            .map_err(RoomsError::from_sdk),
        Err(err) => Err(err),
    };
    answer(request, outcome, ctx);
}

/// Marks a room read or unread.
pub(super) async fn set_unread(request: RequestId, room: RoomId, unread: bool, ctx: &CoreCtx) {
    let outcome = match find(&room, ctx) {
        Ok(room) if unread => room
            .set_unread_flag(true)
            .await
            .map_err(RoomsError::from_sdk),
        Ok(room) => {
            let setting = crate::api::settings::SEND_READ_RECEIPTS;
            let public = crate::settings::account_bool(ctx, setting.key, setting.default).await;
            mark_read(&room, public).await
        }
        Err(err) => Err(err),
    };
    answer(request, outcome, ctx);
}

/// Leaves a room.
pub(super) async fn leave(request: RequestId, room: RoomId, ctx: &CoreCtx) {
    let outcome = match find(&room, ctx) {
        Ok(room) => room.leave().await.map_err(RoomsError::from_sdk),
        Err(err) => Err(err),
    };
    answer(request, outcome, ctx);
}

/// Forgets a room.
pub(super) async fn forget(request: RequestId, room: RoomId, ctx: &CoreCtx) {
    let outcome = match find(&room, ctx) {
        Ok(room) => room.forget().await.map_err(RoomsError::from_sdk),
        Err(err) => Err(err),
    };
    answer(request, outcome, ctx);
}

/// Finds the room in the logged-in client.
fn find(room: &RoomId, ctx: &CoreCtx) -> Result<Room, RoomsError> {
    let client = ctx.client().ok_or(RoomsError::NotLoggedIn)?;
    // An ID that does not parse cannot name a known room.
    let id =
        matrix_sdk::ruma::RoomId::parse(room.as_str()).map_err(|_| RoomsError::RoomNotFound)?;
    client.get_room(&id).ok_or(RoomsError::RoomNotFound)
}

/// Marks a room read: a read receipt on the latest event (public, or private when the user turned
/// public receipts off), which the SDK also uses to clear the unread flag. Without a known latest
/// event, only the flag is cleared.
async fn mark_read(room: &Room, public: bool) -> Result<(), RoomsError> {
    let receipt = if public {
        ReceiptType::Read
    } else {
        ReceiptType::ReadPrivate
    };
    match room.latest_event().event_id() {
        Some(event) => room
            .send_single_receipt(receipt, ReceiptThread::Unthreaded, event)
            .await
            .map_err(RoomsError::from_sdk),
        None => room
            .set_unread_flag(false)
            .await
            .map_err(RoomsError::from_sdk),
    }
}

/// Emits `ActionDone` on success, or the reported failure.
fn answer(request: RequestId, outcome: Result<(), RoomsError>, ctx: &CoreCtx) {
    match outcome {
        Ok(()) => ctx.emit(Event::Rooms(RoomsEvt::ActionDone { request })),
        Err(err) => {
            tracing::warn!(error = %err, "room action failed");
            report(request, &err, ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use matrix_sdk::config::SyncSettings;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::json;
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::{Area, ErrorKind};
    use crate::test_util::{self, await_event};

    const ROOM: &str = "!room:localhost";
    const TIMEOUT: Duration = Duration::from_secs(5);

    /// A context whose client is logged in and has joined `ROOM`.
    async fn joined_ctx(
        server: &MatrixMockServer,
        dir: &Path,
    ) -> (CoreCtx, broadcast::Receiver<Event>) {
        let client = server.client_builder().build().await;
        let room_id = matrix_sdk::ruma::RoomId::parse(ROOM).unwrap();
        server.sync_joined_room(&client, &room_id).await;
        let (tx, rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir), tx);
        ctx.set_client(Some(client));
        (ctx, rx)
    }

    #[tokio::test]
    async fn favourite_sets_tag() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/user/.*/rooms/.*/tags/m\.favourite$",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(server.server())
            .await;
        let request = RequestId::next();

        set_favourite(request, RoomId::from(ROOM), true, &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        server.server().verify().await;
    }

    #[tokio::test]
    async fn leave_emits_action_done() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        let room_id = matrix_sdk::ruma::RoomId::parse(ROOM).unwrap();
        server.mock_room_leave().ok(&room_id).mount().await;
        let request = RequestId::next();

        leave(request, RoomId::from(ROOM), &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
    }

    #[tokio::test]
    async fn unknown_room_reports_not_found() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let (tx, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), tx);
        ctx.set_client(Some(client));
        let request = RequestId::next();

        set_favourite(request, RoomId::from("!missing:localhost"), true, &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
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

    #[tokio::test]
    async fn no_client_reports_auth() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), tx);
        let request = RequestId::next();

        set_favourite(request, RoomId::from(ROOM), true, &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { area: Area::Rooms, request: Some(got), .. } if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::Auth,
            })
        );
    }

    #[tokio::test]
    async fn low_priority_sets_tag() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/user/.*/rooms/.*/tags/m\.lowpriority$",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(server.server())
            .await;
        let request = RequestId::next();

        set_low_priority(request, RoomId::from(ROOM), true, &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        server.server().verify().await;
    }

    #[tokio::test]
    async fn set_unread_true_sets_flag() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/user/.*/rooms/.*/account_data/m\.marked_unread$",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(server.server())
            .await;
        let request = RequestId::next();

        set_unread(request, RoomId::from(ROOM), true, &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        server.server().verify().await;
    }

    #[tokio::test]
    async fn set_unread_false_sends_receipt() {
        mark_read_sends(true, ReceiptType::Read).await;
    }

    #[tokio::test]
    async fn set_unread_false_sends_private_receipt_when_public_off() {
        mark_read_sends(false, ReceiptType::ReadPrivate).await;
    }

    /// Marks a room read with the account setting "send read receipts" at `public` and checks the
    /// receipt sent is `expected`.
    async fn mark_read_sends(public: bool, expected: ReceiptType) {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        // A joined room whose last message is `$last:localhost`: the receipt goes on it.
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": "s1",
                "rooms": { "join": { ROOM: {
                    "state": { "events": [] },
                    "timeline": {
                        "limited": false,
                        "prev_batch": "p",
                        "events": [{
                            "type": "m.room.message",
                            "event_id": "$last:localhost",
                            "sender": "@alice:localhost",
                            "origin_server_ts": 1,
                            "content": { "msgtype": "m.text", "body": "hi" }
                        }]
                    }
                } } }
            })))
            .mount(server.server())
            .await;
        // The SDK computes latest events lazily, in a background task, for rooms
        // it listens to and only once the event cache is subscribed. Wait until
        // the room reports one, so the receipt path is taken.
        let room_id = matrix_sdk::ruma::RoomId::parse(ROOM).unwrap();
        client.event_cache().subscribe().unwrap();
        let mut updates = client.room_info_notable_update_receiver();
        client.sync_once(SyncSettings::default()).await.unwrap();
        client
            .latest_events()
            .await
            .listen_to_room(&room_id)
            .await
            .unwrap();
        let has_latest = || {
            client
                .get_room(&room_id)
                .is_some_and(|room| room.latest_event().event_id().is_some())
        };
        let _ = tokio::time::timeout(TIMEOUT, async {
            loop {
                if has_latest() {
                    return;
                }
                match updates.recv().await {
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => return,
                }
            }
        })
        .await;
        assert!(has_latest(), "latest event was never computed");
        let (tx, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), tx);
        ctx.set_client(Some(client));
        let store = ctx.settings().await.expect("settings store opens");
        store
            .set(
                &crate::api::settings::SettingLevel::Account,
                crate::api::settings::SEND_READ_RECEIPTS.key,
                json!(public),
            )
            .expect("setting is written");
        server
            .mock_send_receipt(expected)
            .ok()
            .mock_once()
            .mount()
            .await;
        let request = RequestId::next();

        set_unread(request, RoomId::from(ROOM), false, &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        server.verify().await;
    }

    #[tokio::test]
    async fn forget_emits_action_done() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": "s1",
                "rooms": { "leave": { ROOM: {
                    "state": { "events": [] },
                    "timeline": { "events": [], "limited": false, "prev_batch": "p" }
                } } }
            })))
            .mount(server.server())
            .await;
        client.sync_once(SyncSettings::default()).await.unwrap();
        let (tx, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), tx);
        ctx.set_client(Some(client));
        server.mock_room_forget().ok().mock_once().mount().await;
        let request = RequestId::next();

        forget(request, RoomId::from(ROOM), &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        server.verify().await;
    }
}
