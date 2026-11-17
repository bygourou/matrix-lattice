//! Locations (F53): sharing a pinned location, in the room or in a thread.

use matrix_sdk::ruma::events::location::AssetType;

use crate::api::timeline::TimelineEvt;
use crate::api::{Area, ErrorKind, Event, EventId, RequestId, RoomId};
use crate::ctx::CoreCtx;

use super::registry::Registry;
use super::{TimelineError, registry};

/// The fields of `TimelineCmd::SendLocation`.
pub(super) struct NewLocation {
    pub request: RequestId,
    pub room: RoomId,
    /// The thread root when the location is in a thread.
    pub thread: Option<EventId>,
    pub latitude: f64,
    pub longitude: f64,
    pub description: Option<String>,
}

/// An invalid request, with the reason to show.
fn invalid(reason: &str) -> ErrorKind {
    ErrorKind::Other(reason.to_owned())
}

/// The `geo:` URI and the fallback text of a location, or the reason it is invalid.
fn location_parts(
    latitude: f64,
    longitude: f64,
    description: Option<&str>,
) -> Result<(String, String), ErrorKind> {
    if !latitude.is_finite() || !(-90.0..=90.0).contains(&latitude) {
        return Err(invalid("a location needs a latitude from -90 to 90"));
    }
    if !longitude.is_finite() || !(-180.0..=180.0).contains(&longitude) {
        return Err(invalid("a location needs a longitude from -180 to 180"));
    }
    let geo_uri = format!("geo:{latitude},{longitude}");
    let body = match description {
        Some(text) => format!("Location {text} at {geo_uri}"),
        None => format!("Location at {geo_uri}"),
    };
    Ok((geo_uri, body))
}

/// Queues the location in `thread`, or in the live timeline of `room`.
async fn queue_location(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
    thread: Option<&EventId>,
    body: String,
    geo_uri: String,
    description: Option<String>,
) -> Result<(), ErrorKind> {
    let timeline = if let Some(root) = thread {
        registry::thread(reg, ctx, room, root)
            .await
            .map_err(|failure| failure.kind())?
    } else {
        // A location always goes to the live timeline, as a message does.
        let (timeline, returned_to_live) = registry::live_for_send(reg, ctx, room)
            .await
            .map_err(|err| err.kind())?;
        if returned_to_live {
            ctx.emit(Event::Timeline(TimelineEvt::ReturnedToLive {
                room: room.clone(),
            }));
        }
        timeline
    };
    // The thread relation, when there is one, is added by the timeline.
    timeline
        .send_location(body, geo_uri, description, None, Some(AssetType::Pin), None)
        .await
        .map(|_| ())
        .map_err(|err| TimelineError::from(err).kind())
}

/// Handles `TimelineCmd::SendLocation`: answers `Queued`, or an error when nothing was queued.
pub(super) async fn send(reg: &Registry, location: NewLocation, ctx: &CoreCtx) {
    let NewLocation {
        request,
        room,
        thread,
        latitude,
        longitude,
        description,
    } = location;
    let description = description
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty());
    let result = match location_parts(latitude, longitude, description.as_deref()) {
        Ok((geo_uri, body)) => {
            queue_location(reg, ctx, &room, thread.as_ref(), body, geo_uri, description).await
        }
        Err(kind) => Err(kind),
    };
    match result {
        Ok(()) => ctx.emit(Event::Timeline(TimelineEvt::Queued { request, room })),
        Err(kind) => ctx.error(Area::Timeline, Some(request), kind),
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::time::Duration;

    use matrix_sdk::Client;
    use matrix_sdk::ruma::events::AnySyncTimelineEvent;
    use matrix_sdk::ruma::serde::Raw;
    use matrix_sdk::ruma::{OwnedUserId, event_id, room_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde::Serialize;
    use serde_json::Value;
    use tokio::sync::broadcast;

    use super::*;
    use crate::test_util::{self, await_event};

    /// Upper bound for any wait in these tests. A passing test never comes close.
    const TIMEOUT: Duration = Duration::from_secs(5);

    const ROOM: &str = "!room:localhost";

    /// A logged-in client that has joined `ROOM`.
    async fn logged_in_room() -> (MatrixMockServer, Client) {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server
            .sync_joined_room(&client, room_id!("!room:localhost"))
            .await;
        (server, client)
    }

    /// A core context holding `client`, with a temporary data directory.
    fn context(client: &Client) -> (tempfile::TempDir, CoreCtx, broadcast::Receiver<Event>) {
        let dir = tempfile::tempdir().unwrap();
        let (events, rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client.clone()));
        (dir, ctx, rx)
    }

    /// The answer to `request` (`Queued`, `Done` or an error), within `TIMEOUT`.
    async fn answer_of(rx: &mut broadcast::Receiver<Event>, request: RequestId) -> Event {
        await_event(rx, TIMEOUT, |evt| match evt {
            Event::Timeline(TimelineEvt::Queued { request: got, .. })
            | Event::Timeline(TimelineEvt::Done { request: got }) => *got == request,
            Event::Error {
                request: Some(got), ..
            } => *got == request,
            _ => false,
        })
        .await
        .expect("the request is answered")
    }

    /// The reason a command was refused: the text of its `ErrorKind::Other`.
    fn refusal(answer: &Event) -> String {
        let Event::Error {
            kind: ErrorKind::Other(reason),
            ..
        } = answer
        else {
            panic!("the command was not refused with a reason: {answer:?}");
        };
        reason.clone()
    }

    /// The event the server received, as JSON, once it arrives within `TIMEOUT`.
    async fn sent_json<F, T, E>(sent: F) -> Value
    where
        F: Future<Output = Result<T, E>>,
        T: Serialize,
        E: std::fmt::Debug,
    {
        let event = tokio::time::timeout(TIMEOUT, sent)
            .await
            .expect("the event is sent in time")
            .expect("the event reached the server");
        serde_json::to_value(&event).expect("the event serialises")
    }

    /// Mounts the room send, and returns what the server receives.
    async fn mount_send(
        server: &MatrixMockServer,
        own: &OwnedUserId,
        sent_id: &matrix_sdk::ruma::EventId,
    ) -> tokio::sync::oneshot::Receiver<Raw<AnySyncTimelineEvent>> {
        // The room is not encrypted: the send queue asks for its encryption state first.
        server.mock_room_state_encryption().plain().mount().await;
        let (sent, mock) = server
            .mock_room_send()
            .ok_with_capture(sent_id.to_owned(), own.clone());
        mock.mount().await;
        sent
    }

    /// A location to share in `ROOM`, in the main timeline.
    fn new_location(request: RequestId, latitude: f64, longitude: f64) -> NewLocation {
        NewLocation {
            request,
            room: RoomId::from(ROOM),
            thread: None,
            latitude,
            longitude,
            description: None,
        }
    }

    #[tokio::test]
    async fn send_location_queues_a_pin_with_its_description() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let own = client.user_id().expect("logged in").to_owned();
        let sent = mount_send(&server, &own, event_id!("$location:localhost")).await;
        let request = RequestId::next();

        send(
            &reg,
            NewLocation {
                description: Some("  Cafe  ".to_owned()),
                ..new_location(request, 48.8566, 2.3522)
            },
            &ctx,
        )
        .await;

        let answer = answer_of(&mut rx, request).await;
        assert!(
            matches!(answer, Event::Timeline(TimelineEvt::Queued { .. })),
            "the location was not queued: {answer:?}"
        );
        let event = sent_json(sent).await;
        assert_eq!(event["type"], "m.room.message");
        let content = &event["content"];
        assert_eq!(content["msgtype"], "m.location");
        assert_eq!(content["geo_uri"], "geo:48.8566,2.3522");
        assert_eq!(content["body"], "Location Cafe at geo:48.8566,2.3522");
        let location = &content["org.matrix.msc3488.location"];
        assert_eq!(location["uri"], "geo:48.8566,2.3522");
        assert_eq!(location["description"], "Cafe");
        assert_eq!(content["org.matrix.msc3488.asset"]["type"], "m.pin");
    }

    #[tokio::test]
    async fn send_location_without_a_description_sends_none() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let own = client.user_id().expect("logged in").to_owned();
        let sent = mount_send(&server, &own, event_id!("$location:localhost")).await;
        let request = RequestId::next();

        send(
            &reg,
            NewLocation {
                description: Some("   ".to_owned()),
                ..new_location(request, -33.5, 151.25)
            },
            &ctx,
        )
        .await;

        let answer = answer_of(&mut rx, request).await;
        assert!(
            matches!(answer, Event::Timeline(TimelineEvt::Queued { .. })),
            "the location was not queued: {answer:?}"
        );
        let event = sent_json(sent).await;
        let content = &event["content"];
        assert_eq!(content["body"], "Location at geo:-33.5,151.25");
        let location = &content["org.matrix.msc3488.location"];
        assert_eq!(location["uri"], "geo:-33.5,151.25");
        assert!(location.get("description").is_none(), "{location}");
    }

    #[tokio::test]
    async fn send_location_rejects_bad_coordinates_before_sending() {
        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let cases: Vec<(f64, f64, &str)> = vec![
            (90.5, 0.0, "a location needs a latitude from -90 to 90"),
            (-91.0, 0.0, "a location needs a latitude from -90 to 90"),
            (f64::NAN, 0.0, "a location needs a latitude from -90 to 90"),
            (0.0, 180.5, "a location needs a longitude from -180 to 180"),
            (
                0.0,
                f64::INFINITY,
                "a location needs a longitude from -180 to 180",
            ),
        ];

        for (latitude, longitude, reason) in cases {
            let request = RequestId::next();
            send(&reg, new_location(request, latitude, longitude), &ctx).await;
            let answer = answer_of(&mut rx, request).await;
            assert_eq!(refusal(&answer), reason);
        }
    }
}
