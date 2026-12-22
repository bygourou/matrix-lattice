//! 2.10a Room settings: general. Name, topic and avatar go through the SDK room methods.
//! The URL preview switch is per-user room account data, so it is private to us.

use matrix_sdk::Room;
use matrix_sdk::ruma::events::RoomAccountDataEventType;
use matrix_sdk::ruma::serde::Raw;
use serde_json::{Value, json};

use super::{RoomsError, report, report_command};
use crate::api::rooms::RoomSettings;
use crate::api::{Event, MxcUri, RequestId, RoomId, RoomsEvt};
use crate::ctx::CoreCtx;

/// Room account data event that holds the URL preview switch (`disable`).
const URL_PREVIEWS_EVENT: &str = "org.matrix.room.preview_urls";

/// Answers `RoomsEvt::RoomSummary` with the live summary of `room`, or `None` when the client
/// does not know it. Local state, except the member lookup for a DM avatar.
pub(super) async fn summary(request: RequestId, room: RoomId, ctx: &CoreCtx) {
    let found = ctx.client().and_then(|client| {
        matrix_sdk::ruma::RoomId::parse(room.as_str())
            .ok()
            .and_then(|id| client.get_room(&id))
    });
    let summary = match found {
        Some(found) => Some(super::room_list::to_vm(&found).await),
        None => None,
    };
    ctx.emit(Event::Rooms(RoomsEvt::RoomSummary {
        request,
        room,
        summary,
    }));
}

/// Answers `RoomsEvt::RoomSettings`.
pub(super) async fn get(request: RequestId, room: RoomId, ctx: &CoreCtx) {
    let outcome = match find(&room, ctx) {
        Ok(room) => settings(&room).await,
        Err(err) => Err(err),
    };
    match outcome {
        Ok(settings) => ctx.emit(Event::Rooms(RoomsEvt::RoomSettings { request, settings })),
        Err(err) => {
            tracing::warn!(error = %err, "reading room settings failed");
            report(request, &err, ctx);
        }
    }
}

/// Renames the room, answered by `ActionDone`.
pub(super) async fn set_name(request: RequestId, room: RoomId, name: String, ctx: &CoreCtx) {
    let outcome = match find(&room, ctx) {
        Ok(room) => room
            .set_name(name)
            .await
            .map(|_| ())
            .map_err(RoomsError::from_sdk),
        Err(err) => Err(err),
    };
    answer_command(request, outcome, ctx);
}

/// Sets the topic.
pub(super) async fn set_topic(request: RequestId, room: RoomId, topic: String, ctx: &CoreCtx) {
    let outcome = match find(&room, ctx) {
        Ok(room) => room
            .set_room_topic(&topic)
            .await
            .map(|_| ())
            .map_err(RoomsError::from_sdk),
        Err(err) => Err(err),
    };
    answer_command(request, outcome, ctx);
}

/// Uploads and sets the avatar.
pub(super) async fn set_avatar(
    request: RequestId,
    room: RoomId,
    mime: String,
    data: Vec<u8>,
    ctx: &CoreCtx,
) {
    let outcome = match find(&room, ctx) {
        Ok(room) => upload_avatar(&room, &mime, data).await,
        Err(err) => Err(err),
    };
    answer(request, outcome, ctx);
}

/// Removes the avatar.
pub(super) async fn remove_avatar(request: RequestId, room: RoomId, ctx: &CoreCtx) {
    let outcome = match find(&room, ctx) {
        Ok(room) => room
            .remove_avatar()
            .await
            .map(|_| ())
            .map_err(RoomsError::from_sdk),
        Err(err) => Err(err),
    };
    answer(request, outcome, ctx);
}

/// Sets the avatar to an existing `mxc://` URL, without uploading anything, answered by
/// `ActionDone`. A malformed URL is refused before any request is sent.
pub(super) async fn set_avatar_url(request: RequestId, room: RoomId, url: MxcUri, ctx: &CoreCtx) {
    let outcome = match parse_mxc(&url) {
        Ok(mxc) => match find(&room, ctx) {
            Ok(room) => room
                .set_avatar_url(mxc, None)
                .await
                .map(|_| ())
                .map_err(RoomsError::from_sdk),
            Err(err) => Err(err),
        },
        Err(err) => Err(err),
    };
    answer(request, outcome, ctx);
}

/// The SDK form of `url`, or `Sdk` with the reason when it is not a valid `mxc://server/id`.
fn parse_mxc(url: &MxcUri) -> Result<&matrix_sdk::ruma::MxcUri, RoomsError> {
    let mxc = <&matrix_sdk::ruma::MxcUri>::from(url.as_str());
    mxc.parts()
        .map_err(|err| RoomsError::Sdk(format!("invalid mxc URL {url}: {err}")))?;
    Ok(mxc)
}

/// Turns URL previews on or off for us, as per-user room account data
/// (`org.matrix.room.preview_urls`, `{"disable": !enabled}`), answered by `ActionDone`.
pub(super) async fn set_url_previews(
    request: RequestId,
    room: RoomId,
    enabled: bool,
    ctx: &CoreCtx,
) {
    let outcome = match find(&room, ctx) {
        Ok(room) => write_url_previews(&room, enabled).await,
        Err(err) => Err(err),
    };
    answer(request, outcome, ctx);
}

/// Builds the settings of a room from its local state and our room account data.
async fn settings(room: &Room) -> Result<RoomSettings, RoomsError> {
    let disabled = room
        .account_data(RoomAccountDataEventType::from(URL_PREVIEWS_EVENT))
        .await
        .map_err(RoomsError::from_sdk)?
        .and_then(|raw| raw.get_field::<Value>("content").ok().flatten())
        // No event, or no boolean `disable`: previews stay on.
        .and_then(|content| content["disable"].as_bool())
        .unwrap_or(false);
    Ok(RoomSettings {
        room: RoomId::from(room.room_id().as_str()),
        name: room.name(),
        topic: room.topic().filter(|topic| !topic.is_empty()),
        avatar: super::room_avatar(room).await,
        url_previews: !disabled,
    })
}

/// Writes our URL preview switch as room account data.
async fn write_url_previews(room: &Room, enabled: bool) -> Result<(), RoomsError> {
    let content = serde_json::value::to_raw_value(&json!({ "disable": !enabled }))
        .map_err(|err| RoomsError::Sdk(err.to_string()))?;
    room.set_account_data_raw(
        RoomAccountDataEventType::from(URL_PREVIEWS_EVENT),
        Raw::from_json(content),
    )
    .await
    .map(|_| ())
    .map_err(RoomsError::from_sdk)
}

/// Uploads the image, then points the room avatar at it.
async fn upload_avatar(room: &Room, mime: &str, data: Vec<u8>) -> Result<(), RoomsError> {
    let mime = mime
        .parse()
        .map_err(|_| RoomsError::Sdk(format!("invalid mime type {mime}")))?;
    room.upload_avatar(&mime, data, None)
        .await
        .map(|_| ())
        .map_err(RoomsError::from_sdk)
}

/// Finds the room in the logged-in client.
pub(super) fn find(room: &RoomId, ctx: &CoreCtx) -> Result<Room, RoomsError> {
    let client = ctx.client().ok_or(RoomsError::NotLoggedIn)?;
    // An ID that does not parse cannot name a known room.
    let id =
        matrix_sdk::ruma::RoomId::parse(room.as_str()).map_err(|_| RoomsError::RoomNotFound)?;
    client.get_room(&id).ok_or(RoomsError::RoomNotFound)
}

/// Emits `ActionDone` on success, or the reported failure.
pub(super) fn answer(request: RequestId, outcome: Result<(), RoomsError>, ctx: &CoreCtx) {
    match outcome {
        Ok(()) => ctx.emit(Event::Rooms(RoomsEvt::ActionDone { request })),
        Err(err) => {
            tracing::warn!(error = %err, "room settings change failed");
            report(request, &err, ctx);
        }
    }
}

/// [`answer`] for a slash command: a server message on a 403 or 404 reaches the toast.
pub(super) fn answer_command(request: RequestId, outcome: Result<(), RoomsError>, ctx: &CoreCtx) {
    match outcome {
        Ok(()) => ctx.emit(Event::Rooms(RoomsEvt::ActionDone { request })),
        Err(err) => {
            tracing::warn!(error = %err, "room command failed");
            report_command(request, &err, ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use matrix_sdk::config::SyncSettings;
    use matrix_sdk::ruma::uint;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{body_json, body_partial_json, method, path, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::{Area, ErrorKind};
    use crate::test_util::{self, await_event};

    const ROOM: &str = "!room:localhost";
    const MISSING: &str = "!missing:localhost";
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

    /// The answer to `request`: `ActionDone` or an error, whichever comes first.
    async fn answer_of(rx: &mut broadcast::Receiver<Event>, request: RequestId) -> Option<Event> {
        await_event(rx, TIMEOUT, |evt| match evt {
            Event::Rooms(RoomsEvt::ActionDone { request: got }) => *got == request,
            Event::Error {
                area: Area::Rooms,
                request: Some(got),
                ..
            } => *got == request,
            _ => false,
        })
        .await
    }

    /// A state event of the joined room, as a sync response carries it.
    fn state_event(kind: &str, content: Value) -> Value {
        json!({
            "type": kind,
            "state_key": "",
            "event_id": format!("${kind}:localhost"),
            "sender": "@alice:localhost",
            "origin_server_ts": 1,
            "content": content,
        })
    }

    /// Mocks one state write of `kind`, answered with `response`.
    async fn mock_state_put(server: &MatrixMockServer, kind: &str, response: ResponseTemplate) {
        let pattern = format!(
            r"^/_matrix/client/v3/rooms/.*/state/{}/?$",
            kind.replace('.', r"\.")
        );
        Mock::given(method("PUT"))
            .and(path_regex(pattern))
            .respond_with(response)
            .expect(1)
            .mount(server.server())
            .await;
    }

    #[tokio::test]
    async fn room_summary_of_a_known_room() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        let request = RequestId::next();

        summary(request, RoomId::from(ROOM), &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::RoomSummary { request: got, .. }) if *got == request)
        })
        .await;
        match got {
            Some(Event::Rooms(RoomsEvt::RoomSummary {
                room,
                summary: Some(summary),
                ..
            })) => {
                assert_eq!(room, RoomId::from(ROOM));
                assert_eq!(summary.id, RoomId::from(ROOM));
                assert_eq!(summary.membership, crate::api::rooms::Membership::Joined);
            }
            other => panic!("expected a room summary, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn room_summary_of_an_unknown_room_is_none() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        let request = RequestId::next();

        summary(request, RoomId::from(MISSING), &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::RoomSummary { request: got, .. }) if *got == request)
        })
        .await;
        assert!(matches!(
            got,
            Some(Event::Rooms(RoomsEvt::RoomSummary { summary: None, .. }))
        ));
    }

    #[tokio::test]
    async fn get_settings_reads_local_state() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": "s1",
                "rooms": { "join": { ROOM: {
                    "state": { "events": [
                        state_event("m.room.name", json!({ "name": "Lattice" })),
                        state_event("m.room.topic", json!({ "topic": "Rust" })),
                    ] },
                    "account_data": { "events": [{
                        "type": "org.matrix.room.preview_urls",
                        "content": { "disable": true },
                    }] },
                    "timeline": { "events": [], "limited": false, "prev_batch": "p" }
                } } }
            })))
            .mount(server.server())
            .await;
        client.sync_once(SyncSettings::default()).await.unwrap();
        let (tx, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), tx);
        ctx.set_client(Some(client));
        let request = RequestId::next();

        get(request, RoomId::from(ROOM), &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::RoomSettings { request: got, .. }) if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Rooms(RoomsEvt::RoomSettings {
                request,
                settings: RoomSettings {
                    room: RoomId::from(ROOM),
                    name: Some("Lattice".to_owned()),
                    topic: Some("Rust".to_owned()),
                    avatar: None,
                    url_previews: false,
                },
            }))
        );
    }

    #[tokio::test]
    async fn get_settings_unknown_room_reports_not_found() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        let request = RequestId::next();

        get(request, RoomId::from(MISSING), &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::NotFound,
            })
        );
    }

    #[tokio::test]
    async fn set_url_previews_writes_account_data() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/user/.*/rooms/.*/account_data/org\.matrix\.room\.preview_urls$",
            ))
            .and(body_json(json!({ "disable": true })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(server.server())
            .await;
        let request = RequestId::next();

        set_url_previews(request, RoomId::from(ROOM), false, &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::ActionDone { request }))
        );
        server.server().verify().await;
    }

    #[tokio::test]
    async fn set_avatar_uploads_then_sets_avatar() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        // The upload first reads the server's media size limit.
        server
            .mock_authenticated_media_config()
            .ok(uint!(10_000_000))
            .mock_once()
            .mount()
            .await;
        Mock::given(method("POST"))
            .and(path_regex(r"^/_matrix/media/(r0|v3)/upload$"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "content_uri": "mxc://localhost/avatar" })),
            )
            .expect(1)
            .mount(server.server())
            .await;
        mock_state_put(
            &server,
            "m.room.avatar",
            ResponseTemplate::new(200).set_body_json(json!({ "event_id": "$a:localhost" })),
        )
        .await;
        let request = RequestId::next();

        set_avatar(
            request,
            RoomId::from(ROOM),
            "image/png".to_owned(),
            vec![1, 2, 3],
            &ctx,
        )
        .await;
        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::ActionDone { request }))
        );
        server.server().verify().await;
    }

    #[tokio::test]
    async fn remove_avatar_clears_avatar_state() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        mock_state_put(
            &server,
            "m.room.avatar",
            ResponseTemplate::new(200).set_body_json(json!({ "event_id": "$a:localhost" })),
        )
        .await;
        let request = RequestId::next();

        remove_avatar(request, RoomId::from(ROOM), &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::ActionDone { request }))
        );
        server.server().verify().await;
    }

    #[tokio::test]
    async fn set_avatar_url_sends_state_event_with_url() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/rooms/.*/state/m\.room\.avatar/?$",
            ))
            .and(body_partial_json(json!({ "url": "mxc://example.org/abc" })))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "event_id": "$a:localhost" })),
            )
            .expect(1)
            .mount(server.server())
            .await;
        let request = RequestId::next();

        set_avatar_url(
            request,
            RoomId::from(ROOM),
            MxcUri::from("mxc://example.org/abc"),
            &ctx,
        )
        .await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::ActionDone { request }))
        );
        server.server().verify().await;
    }

    #[tokio::test]
    async fn set_avatar_url_refuses_invalid_url_before_any_request() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        let request = RequestId::next();

        set_avatar_url(
            request,
            RoomId::from(ROOM),
            MxcUri::from("https://example.org/abc"),
            &ctx,
        )
        .await;

        let Some(Event::Error {
            area: Area::Rooms,
            request: Some(got),
            kind: ErrorKind::Other(_),
        }) = answer_of(&mut rx, request).await
        else {
            panic!("an invalid mxc URL must be refused with ErrorKind::Other");
        };
        assert_eq!(got, request);
        let writes = server
            .server()
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .filter(|req| req.method.as_str() == "PUT")
            .count();
        assert_eq!(writes, 0, "an invalid URL must not reach the server");
    }

    #[tokio::test]
    async fn set_name_sends_state_event() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        let response =
            ResponseTemplate::new(200).set_body_json(json!({ "event_id": "$n:localhost" }));
        mock_state_put(&server, "m.room.name", response).await;
        let request = RequestId::next();

        set_name(request, RoomId::from(ROOM), "Lattice".to_owned(), &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::ActionDone { request }))
        );
        server.server().verify().await;
    }

    #[tokio::test]
    async fn set_name_unknown_room_reports_not_found() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        let request = RequestId::next();

        set_name(request, RoomId::from(MISSING), "Lattice".to_owned(), &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::NotFound,
            })
        );
    }

    #[tokio::test]
    async fn set_name_server_error_is_reported() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        let response = ResponseTemplate::new(500).set_body_json(json!({
            "errcode": "M_UNKNOWN", "error": "boom"
        }));
        mock_state_put(&server, "m.room.name", response).await;
        let request = RequestId::next();

        set_name(request, RoomId::from(ROOM), "Lattice".to_owned(), &ctx).await;

        let got = answer_of(&mut rx, request).await;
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
    }

    #[tokio::test]
    async fn set_topic_sends_state_event() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        let response =
            ResponseTemplate::new(200).set_body_json(json!({ "event_id": "$t:localhost" }));
        mock_state_put(&server, "m.room.topic", response).await;
        let request = RequestId::next();

        set_topic(request, RoomId::from(ROOM), "Rust".to_owned(), &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::ActionDone { request }))
        );
        server.server().verify().await;
    }

    #[tokio::test]
    async fn set_topic_unknown_room_reports_not_found() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        let request = RequestId::next();

        set_topic(request, RoomId::from(MISSING), "Rust".to_owned(), &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::NotFound,
            })
        );
    }

    #[tokio::test]
    async fn set_topic_server_error_is_reported() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        let response = ResponseTemplate::new(500).set_body_json(json!({
            "errcode": "M_UNKNOWN", "error": "boom"
        }));
        mock_state_put(&server, "m.room.topic", response).await;
        let request = RequestId::next();

        set_topic(request, RoomId::from(ROOM), "Rust".to_owned(), &ctx).await;

        let got = answer_of(&mut rx, request).await;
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
    }
}
