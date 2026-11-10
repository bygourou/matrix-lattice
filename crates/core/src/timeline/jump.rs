//! Jump to date (W11 F34a): the server's first event of a room at or after a date. The raw
//! `timestamp_to_event` request is sent with the forward direction; the server does the search.

use matrix_sdk::ruma::api::Direction;
use matrix_sdk::ruma::api::client::room::get_event_by_timestamp::v1::Request;
use matrix_sdk::ruma::api::error::ErrorKind as MatrixErrorKind;
use matrix_sdk::ruma::events::fully_read::FullyReadEventContent;
use matrix_sdk::ruma::{MilliSecondsSinceUnixEpoch, UInt};

use crate::api::timeline::TimelineEvt;
use crate::api::{Area, Event, EventId, RequestId, RoomId};
use crate::ctx::CoreCtx;

use super::TimelineError;
use super::room_lists::find_room;

/// Answers `TimelineEvt::EventAt`: the first event at or after `timestamp_ms`, or `None` when
/// the server has none. Any other failure answers an `Event::Error` for the request.
pub(super) async fn find_event_at(
    request: RequestId,
    room: RoomId,
    timestamp_ms: u64,
    ctx: &CoreCtx,
) {
    match read(&room, timestamp_ms, ctx).await {
        Ok(event) => ctx.emit(Event::Timeline(TimelineEvt::EventAt {
            request,
            room,
            event,
        })),
        Err(err) => {
            tracing::warn!(error = %err, "jump to date failed");
            ctx.error(Area::Timeline, Some(request), err.kind());
        }
    }
}

/// The event the server finds for the date, or `None` on `M_NOT_FOUND` (no event after the date).
/// An unknown room fails before any request is sent.
async fn read(
    room: &RoomId,
    timestamp_ms: u64,
    ctx: &CoreCtx,
) -> Result<Option<EventId>, TimelineError> {
    let room = find_room(room, ctx)?;
    let ts = UInt::new(timestamp_ms).ok_or(TimelineError::InvalidTimestamp)?;
    let request = Request::new(
        room.room_id().to_owned(),
        MilliSecondsSinceUnixEpoch(ts),
        Direction::Forward,
    );
    match room.client().send(request).await {
        Ok(response) => Ok(Some(EventId::from(response.event_id.as_str()))),
        Err(err) => match err.client_api_error_kind() {
            Some(MatrixErrorKind::NotFound) => Ok(None),
            // A 404 with `M_UNRECOGNIZED` is a server without the endpoint, not a missing event.
            Some(MatrixErrorKind::Unrecognized) => Err(TimelineError::Unrecognized),
            _ => Err(TimelineError::Sdk(err.into())),
        },
    }
}

/// Answers `TimelineEvt::FullyRead`: the event of the room's `m.fully_read` marker, or `None`
/// when the account has none. An unknown room answers an `Event::Error` for the request.
pub(super) async fn fully_read(request: RequestId, room: RoomId, ctx: &CoreCtx) {
    match read_marker(&room, ctx).await {
        Ok(event) => ctx.emit(Event::Timeline(TimelineEvt::FullyRead {
            request,
            room,
            event,
        })),
        Err(err) => {
            tracing::warn!(error = %err, "read marker lookup failed");
            ctx.error(Area::Timeline, Some(request), err.kind());
        }
    }
}

/// The event of the room's read marker. A marker that does not parse counts as absent.
async fn read_marker(room: &RoomId, ctx: &CoreCtx) -> Result<Option<EventId>, TimelineError> {
    let room = find_room(room, ctx)?;
    let Some(raw) = room.account_data_static::<FullyReadEventContent>().await? else {
        return Ok(None);
    };
    match raw.deserialize() {
        Ok(marker) => Ok(Some(EventId::from(marker.content.event_id.as_str()))),
        Err(err) => {
            tracing::warn!(error = %err, "read marker does not parse");
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use matrix_sdk::config::SyncSettings;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path_regex, query_param};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::ErrorKind;
    use crate::test_util::{self, await_event};

    const TIMEOUT: Duration = Duration::from_secs(5);
    const ROOM: &str = "!room:localhost";
    const DATE_MS: u64 = 1_700_000_000_000;
    const TIMESTAMP_PATH: &str = r"/_matrix/client/v1/rooms/.*/timestamp_to_event$";

    /// A mock server, a logged-in client synced with `ROOM`, and a core context on it.
    struct Harness {
        server: MatrixMockServer,
        ctx: CoreCtx,
        rx: broadcast::Receiver<Event>,
        _dir: tempfile::TempDir,
    }

    async fn harness() -> Harness {
        harness_with_account(vec![]).await
    }

    /// Like `harness`, with `account` as the account data of `ROOM` in the first sync.
    async fn harness_with_account(account: Vec<Value>) -> Harness {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path_regex(r"/_matrix/client/v3/sync$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": "s1",
                "rooms": {
                    "join": {
                        ROOM: {
                            "state": { "events": [] },
                            "timeline": { "events": [], "limited": false, "prev_batch": "p" },
                            "account_data": { "events": account }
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

    /// Runs `find_event_at` for `room` and `date` and returns the answer to its request: an
    /// `EventAt` event, or an error for it. None on timeout.
    async fn answer_of(h: &mut Harness, room: &str, date: u64) -> (RequestId, Option<Event>) {
        let request = RequestId::next();
        find_event_at(request, RoomId::from(room), date, &h.ctx).await;
        let got = await_event(&mut h.rx, TIMEOUT, move |evt| match evt {
            Event::Timeline(TimelineEvt::EventAt { request: got, .. }) => *got == request,
            Event::Error {
                area: Area::Timeline,
                request: Some(got),
                ..
            } => *got == request,
            _ => false,
        })
        .await;
        (request, got)
    }

    /// Mounts the `timestamp_to_event` endpoint for the date `DATE_MS` in the forward direction.
    async fn mount_timestamp(server: &MatrixMockServer, response: ResponseTemplate) {
        Mock::given(method("GET"))
            .and(path_regex(TIMESTAMP_PATH))
            .and(query_param("ts", DATE_MS.to_string()))
            .and(query_param("dir", "f"))
            .respond_with(response)
            .expect(1)
            .mount(server.server())
            .await;
    }

    #[tokio::test]
    async fn jump_to_date_finds_the_event_at_or_after_it() {
        let mut h = harness().await;
        mount_timestamp(
            &h.server,
            ResponseTemplate::new(200).set_body_json(json!({
                "event_id": "$found:localhost",
                "origin_server_ts": DATE_MS + 100,
            })),
        )
        .await;

        let (request, got) = answer_of(&mut h, ROOM, DATE_MS).await;

        assert_eq!(
            got,
            Some(Event::Timeline(TimelineEvt::EventAt {
                request,
                room: RoomId::from(ROOM),
                event: Some(EventId::from("$found:localhost")),
            }))
        );
    }

    #[tokio::test]
    async fn jump_to_date_past_the_last_event_is_none() {
        let mut h = harness().await;
        mount_timestamp(
            &h.server,
            ResponseTemplate::new(404).set_body_json(json!({
                "errcode": "M_NOT_FOUND",
                "error": "No event found",
            })),
        )
        .await;

        let (request, got) = answer_of(&mut h, ROOM, DATE_MS).await;

        assert_eq!(
            got,
            Some(Event::Timeline(TimelineEvt::EventAt {
                request,
                room: RoomId::from(ROOM),
                event: None,
            }))
        );
    }

    #[tokio::test]
    async fn jump_to_date_server_error_is_an_error() {
        let mut h = harness().await;
        mount_timestamp(
            &h.server,
            ResponseTemplate::new(500).set_body_json(json!({
                "errcode": "M_UNKNOWN",
                "error": "boom",
            })),
        )
        .await;

        let (request, got) = answer_of(&mut h, ROOM, DATE_MS).await;

        let Some(Event::Error {
            area,
            request: got_request,
            kind,
        }) = got
        else {
            panic!("not an error: {got:?}");
        };
        assert_eq!(area, Area::Timeline);
        assert_eq!(got_request, Some(request));
        assert!(matches!(kind, ErrorKind::Other(_)), "kind: {kind:?}");
    }

    #[tokio::test]
    async fn jump_to_date_unrecognized_endpoint_is_other() {
        let mut h = harness().await;
        mount_timestamp(
            &h.server,
            ResponseTemplate::new(404).set_body_json(json!({
                "errcode": "M_UNRECOGNIZED",
                "error": "Unrecognized request",
            })),
        )
        .await;

        let (request, got) = answer_of(&mut h, ROOM, DATE_MS).await;

        let Some(Event::Error {
            area,
            request: got_request,
            kind,
        }) = got
        else {
            panic!("not an error: {got:?}");
        };
        assert_eq!(area, Area::Timeline);
        assert_eq!(got_request, Some(request));
        assert!(matches!(kind, ErrorKind::Other(_)), "kind: {kind:?}");
    }

    #[tokio::test]
    async fn jump_to_date_unknown_room_is_an_error() {
        let mut h = harness().await;

        let (request, got) = answer_of(&mut h, "!other:localhost", DATE_MS).await;

        let Some(Event::Error {
            area,
            request: got_request,
            kind,
        }) = got
        else {
            panic!("not an error: {got:?}");
        };
        assert_eq!(area, Area::Timeline);
        assert_eq!(got_request, Some(request));
        assert_eq!(kind, ErrorKind::NotFound);
    }

    /// Asks for the read marker of `room` and returns the answer to its request: a
    /// `FullyRead` event, or an error for it. None on timeout.
    async fn marker_answer_of(h: &mut Harness, room: &str) -> (RequestId, Option<Event>) {
        let request = RequestId::next();
        fully_read(request, RoomId::from(room), &h.ctx).await;
        let got = await_event(&mut h.rx, TIMEOUT, move |evt| match evt {
            Event::Timeline(TimelineEvt::FullyRead { request: got, .. }) => *got == request,
            Event::Error {
                area: Area::Timeline,
                request: Some(got),
                ..
            } => *got == request,
            _ => false,
        })
        .await;
        (request, got)
    }

    #[tokio::test]
    async fn fully_read_returns_marker_event() {
        let mut h = harness_with_account(vec![json!({
            "type": "m.fully_read",
            "content": { "event_id": "$read:localhost" },
        })])
        .await;

        let (request, got) = marker_answer_of(&mut h, ROOM).await;

        assert_eq!(
            got,
            Some(Event::Timeline(TimelineEvt::FullyRead {
                request,
                room: RoomId::from(ROOM),
                event: Some(EventId::from("$read:localhost")),
            }))
        );
    }

    #[tokio::test]
    async fn fully_read_none_without_marker() {
        let mut h = harness().await;

        let (request, got) = marker_answer_of(&mut h, ROOM).await;

        assert_eq!(
            got,
            Some(Event::Timeline(TimelineEvt::FullyRead {
                request,
                room: RoomId::from(ROOM),
                event: None,
            }))
        );
    }

    #[tokio::test]
    async fn fully_read_unknown_room_is_error() {
        let mut h = harness().await;

        let (request, got) = marker_answer_of(&mut h, "!other:localhost").await;

        let Some(Event::Error {
            area,
            request: got_request,
            kind,
        }) = got
        else {
            panic!("not an error: {got:?}");
        };
        assert_eq!(area, Area::Timeline);
        assert_eq!(got_request, Some(request));
        assert_eq!(kind, ErrorKind::NotFound);
    }

    #[tokio::test]
    async fn jump_to_date_out_of_range_timestamp_is_an_error() {
        let mut h = harness().await;

        let (_, got) = answer_of(&mut h, ROOM, u64::MAX).await;

        assert!(
            matches!(
                got,
                Some(Event::Error {
                    kind: ErrorKind::Other(_),
                    ..
                })
            ),
            "not an error: {got:?}"
        );
    }
}
