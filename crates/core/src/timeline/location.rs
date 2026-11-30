//! Locations (F53): sharing a pinned location, in the room or in a thread. Live locations
//! (MSC3489): starting and stopping a share, and sending its position beacons.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use matrix_sdk::config::RequestConfig;
use matrix_sdk::ruma::OwnedEventId;
use matrix_sdk::ruma::events::beacon::BeaconEventContent;
use matrix_sdk::ruma::events::beacon_info::BeaconInfoEventContent;
use matrix_sdk::ruma::events::location::AssetType;
use matrix_sdk::{BeaconError, Room};

use crate::api::timeline::{LiveLocationError, TimelineEvt};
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

/// The shortest live share, in milliseconds (1 minute).
const MIN_SHARE_MS: u64 = 60_000;
/// The longest live share, in milliseconds (8 hours).
const MAX_SHARE_MS: u64 = 8 * 3_600_000;

/// A share duration kept within 1 minute and 8 hours.
fn clamp_duration(duration_ms: u64) -> u64 {
    duration_ms.clamp(MIN_SHARE_MS, MAX_SHARE_MS)
}

/// The description trimmed, or `None` when it is blank.
fn clean_description(description: Option<String>) -> Option<String> {
    description
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

/// Whether the latitude and longitude are in range. NaN and infinities are out of every range.
fn position_is_valid(latitude: f64, longitude: f64) -> bool {
    (-90.0..=90.0).contains(&latitude) && (-180.0..=180.0).contains(&longitude)
}

/// The `geo:` URI of a beacon, as Element Web builds it (`geo:lat,lon;u=accuracy`): the numbers
/// keep the full precision of the device, nothing is rounded. `;u=` carries the accuracy in
/// metres when it is known. An accuracy that is not finite or is negative is dropped. `InvalidPosition` when the
/// latitude or longitude is out of range.
fn beacon_geo_uri(
    latitude: f64,
    longitude: f64,
    accuracy_m: Option<f64>,
) -> Result<String, LiveLocationError> {
    if !position_is_valid(latitude, longitude) {
        return Err(LiveLocationError::InvalidPosition);
    }
    let accuracy = accuracy_m.filter(|metres| metres.is_finite() && *metres >= 0.0);
    Ok(match accuracy {
        Some(metres) => format!("geo:{latitude},{longitude};u={metres}"),
        None => format!("geo:{latitude},{longitude}"),
    })
}

/// Whether the SDK refused because no share is running. `NotFound` is the same thing: there is
/// no beacon information to update.
fn is_not_live(err: &BeaconError) -> bool {
    matches!(err, BeaconError::NotLive | BeaconError::NotFound)
}

/// The answer to a beacon send: `NotLive` when no share runs, otherwise the failure text.
fn beacon_answer(result: Result<(), BeaconError>) -> Result<(), LiveLocationError> {
    match result {
        Ok(()) => Ok(()),
        Err(err) if is_not_live(&err) => Err(LiveLocationError::NotLive),
        Err(err) => Err(failed(err)),
    }
}

/// The answer to a stop: stopping when nothing is shared is success.
fn stop_answer(result: Result<(), BeaconError>) -> Result<(), LiveLocationError> {
    match result {
        Ok(()) => Ok(()),
        Err(err) if is_not_live(&err) => Ok(()),
        Err(err) => Err(failed(err)),
    }
}

/// The failure of an SDK call, as the answer carries it: the error text only, never the request.
fn failed(err: impl std::fmt::Display) -> LiveLocationError {
    LiveLocationError::Failed(err.to_string())
}

/// The SDK room of `room`, or why it is not available.
fn live_room(ctx: &CoreCtx, room: &RoomId) -> Result<matrix_sdk::Room, LiveLocationError> {
    let client = ctx
        .client()
        .ok_or_else(|| LiveLocationError::Failed(TimelineError::NotLoggedIn.to_string()))?;
    let id = matrix_sdk::ruma::RoomId::parse(room.as_str())
        .map_err(|_| LiveLocationError::RoomNotFound)?;
    client.get_room(&id).ok_or(LiveLocationError::RoomNotFound)
}

/// A live share this core started: the `beacon_info` event the beacons relate to, and its
/// content (start time and timeout), which the stop reuses.
///
/// The SDK reads the user's own `beacon_info` from its store, which only a sync fills. A beacon
/// or a stop right after the start would find nothing and be refused as not live, so the core
/// keeps what the start answered with.
#[derive(Debug, Clone)]
struct Started {
    event_id: OwnedEventId,
    content: BeaconInfoEventContent,
}

/// The live shares this core started, one per room. A share started in an earlier run is not
/// here: the SDK finds its `beacon_info` in its store (it was synced long ago).
#[derive(Debug, Default)]
pub(super) struct LiveShares {
    started: Mutex<HashMap<String, Started>>,
}

impl LiveShares {
    /// The share started in `room`, if this core started one.
    fn get(&self, room: &RoomId) -> Option<Started> {
        let started = self.started.lock().unwrap_or_else(PoisonError::into_inner);
        started.get(room.as_str()).cloned()
    }

    /// Keeps `share` as the share of `room`.
    fn set(&self, room: &RoomId, share: Started) {
        let mut started = self.started.lock().unwrap_or_else(PoisonError::into_inner);
        started.insert(room.as_str().to_owned(), share);
    }

    /// Forgets the share of `room`, and returns it.
    fn take(&self, room: &RoomId) -> Option<Started> {
        let mut started = self.started.lock().unwrap_or_else(PoisonError::into_inner);
        started.remove(room.as_str())
    }
}

/// Starts the user's live share in `room`, for a clamped duration.
async fn start_share(
    shares: &LiveShares,
    ctx: &CoreCtx,
    room: &RoomId,
    duration_ms: u64,
    description: Option<String>,
) -> Result<(), LiveLocationError> {
    let sdk_room = live_room(ctx, room)?;
    let content = BeaconInfoEventContent::new(
        clean_description(description),
        Duration::from_millis(clamp_duration(duration_ms)),
        true,
        None,
    );
    let response = sdk_room
        .send_state_event_for_key(sdk_room.own_user_id(), content.clone())
        .await
        .map_err(failed)?;
    shares.set(
        room,
        Started {
            event_id: response.event_id,
            content,
        },
    );
    Ok(())
}

/// Sends a beacon for the share `started`, or `NotLive` once it is stopped or past its timeout.
async fn send_started_beacon(
    sdk_room: &Room,
    started: &Started,
    geo_uri: String,
) -> Result<(), LiveLocationError> {
    if !started.content.is_live() {
        return Err(LiveLocationError::NotLive);
    }
    let content = BeaconEventContent::new(started.event_id.clone(), geo_uri, None);
    sdk_room
        .send(content)
        .with_request_config(RequestConfig::new().retry_limit(6))
        .await
        .map(|_| ())
        .map_err(failed)
}

/// Sends one beacon of the user's live share in `room`, after checking the position.
async fn beacon(
    shares: &LiveShares,
    ctx: &CoreCtx,
    room: &RoomId,
    latitude: f64,
    longitude: f64,
    accuracy_m: Option<f64>,
) -> Result<(), LiveLocationError> {
    let geo_uri = beacon_geo_uri(latitude, longitude, accuracy_m)?;
    let sdk_room = live_room(ctx, room)?;
    match shares.get(room) {
        Some(started) => {
            let answer = send_started_beacon(&sdk_room, &started, geo_uri).await;
            if answer == Err(LiveLocationError::NotLive) {
                shares.take(room);
            }
            answer
        }
        // A share of an earlier run: its `beacon_info` is in the store.
        None => beacon_answer(sdk_room.send_location_beacon(geo_uri).await.map(|_| ())),
    }
}

/// Stops the user's live share in `room`: a new `beacon_info` with `live: false`. Stopping when
/// nothing is shared is success. A failed send keeps the share, so the stop can be tried again.
async fn stop_share(
    shares: &LiveShares,
    ctx: &CoreCtx,
    room: &RoomId,
) -> Result<(), LiveLocationError> {
    let sdk_room = live_room(ctx, room)?;
    let Some(started) = shares.take(room) else {
        return stop_answer(sdk_room.stop_live_location_share().await.map(|_| ()));
    };
    let mut content = started.content.clone();
    content.stop();
    match sdk_room
        .send_state_event_for_key(sdk_room.own_user_id(), content)
        .await
    {
        Ok(_) => Ok(()),
        Err(err) => {
            shares.set(room, started);
            Err(failed(err))
        }
    }
}

/// Handles `TimelineCmd::StartLiveLocation`: answers `LiveLocationAnswer`.
pub(super) async fn start_live(
    shares: &LiveShares,
    request: RequestId,
    room: RoomId,
    duration_ms: u64,
    description: Option<String>,
    ctx: &CoreCtx,
) {
    let result = start_share(shares, ctx, &room, duration_ms, description).await;
    ctx.emit(Event::Timeline(TimelineEvt::LiveLocationAnswer {
        request,
        result,
    }));
}

/// Handles `TimelineCmd::StopLiveLocation`: answers `LiveLocationAnswer`.
pub(super) async fn stop_live(
    shares: &LiveShares,
    request: RequestId,
    room: RoomId,
    ctx: &CoreCtx,
) {
    let result = stop_share(shares, ctx, &room).await;
    ctx.emit(Event::Timeline(TimelineEvt::LiveLocationAnswer {
        request,
        result,
    }));
}

/// Handles `TimelineCmd::SendBeacon`: answers `LiveLocationAnswer`.
pub(super) async fn send_beacon(
    shares: &LiveShares,
    request: RequestId,
    room: RoomId,
    latitude: f64,
    longitude: f64,
    accuracy_m: Option<f64>,
    ctx: &CoreCtx,
) {
    let result = beacon(shares, ctx, &room, latitude, longitude, accuracy_m).await;
    ctx.emit(Event::Timeline(TimelineEvt::LiveLocationAnswer {
        request,
        result,
    }));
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
    async fn send_location_keeps_full_precision_in_every_field() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let own = client.user_id().expect("logged in").to_owned();
        let sent = mount_send(&server, &own, event_id!("$location:localhost")).await;
        let request = RequestId::next();

        send(
            &reg,
            new_location(request, 48.85661412345678, -2.35222187654321),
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
        let uri = "geo:48.85661412345678,-2.35222187654321";
        assert_eq!(content["geo_uri"], uri);
        assert_eq!(content["org.matrix.msc3488.location"]["uri"], uri);
        assert_eq!(content["body"], format!("Location at {uri}"));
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

    /// Mounts the state send of the `beacon_info` and the room send of a beacon: the capture of
    /// the beacon the server receives. The state event is not synced back into the client.
    async fn mount_share(
        server: &MatrixMockServer,
        own: &OwnedUserId,
    ) -> tokio::sync::oneshot::Receiver<Raw<AnySyncTimelineEvent>> {
        server
            .mock_room_send_state()
            .ok(event_id!("$info:localhost"))
            .mount()
            .await;
        mount_send(server, own, event_id!("$beacon:localhost")).await
    }

    #[tokio::test]
    async fn beacon_right_after_start_reaches_the_server_before_the_state_syncs() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, _rx) = context(&client);
        let own = client.user_id().expect("logged in").to_owned();
        let sent = mount_share(&server, &own).await;
        let room = RoomId::from(ROOM);
        let shares = LiveShares::default();

        start_share(&shares, &ctx, &room, 600_000, None)
            .await
            .expect("the share starts");
        // No sync ran: the client does not know its own `beacon_info` yet.
        beacon(&shares, &ctx, &room, 48.8566, 2.3522, None)
            .await
            .expect("the first beacon is accepted");

        let event = sent_json(sent).await;
        assert_eq!(event["type"], "org.matrix.msc3672.beacon");
        assert_eq!(
            event["content"]["m.relates_to"]["event_id"],
            "$info:localhost"
        );
        assert_eq!(event["content"]["m.relates_to"]["rel_type"], "m.reference");
    }

    #[tokio::test]
    async fn beacon_without_a_share_is_not_live() {
        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, _rx) = context(&client);
        let answer = beacon(
            &LiveShares::default(),
            &ctx,
            &RoomId::from(ROOM),
            1.0,
            2.0,
            None,
        )
        .await;
        assert_eq!(answer, Err(LiveLocationError::NotLive));
    }

    /// The bodies of the state events the server received, oldest first.
    async fn state_bodies(server: &MatrixMockServer) -> Vec<Value> {
        server
            .server()
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .filter(|request| request.url.path().contains("/state/"))
            .filter_map(|request| serde_json::from_slice(&request.body).ok())
            .collect()
    }

    #[tokio::test]
    async fn stop_right_after_start_sends_beacon_info_with_live_false() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, _rx) = context(&client);
        server
            .mock_room_send_state()
            .ok(event_id!("$info:localhost"))
            .mount()
            .await;
        let room = RoomId::from(ROOM);
        let shares = LiveShares::default();

        start_share(&shares, &ctx, &room, 600_000, Some("Walk".to_owned()))
            .await
            .expect("the share starts");
        // No sync ran: the stop works from what the share sent, not from the client's store.
        assert_eq!(stop_share(&shares, &ctx, &room).await, Ok(()));

        let bodies = state_bodies(&server).await;
        assert_eq!(bodies.len(), 2, "{bodies:?}");
        assert_eq!(bodies[0]["live"], true);
        assert_eq!(bodies[1]["live"], false);
        assert_eq!(bodies[1]["description"], "Walk");
        assert_eq!(bodies[1]["timeout"], 600_000);
        assert_eq!(
            bodies[1]["org.matrix.msc3488.ts"], bodies[0]["org.matrix.msc3488.ts"],
            "the stop keeps the start time"
        );
        // Stopping again is success and sends nothing; no beacon goes out any more.
        assert_eq!(stop_share(&shares, &ctx, &room).await, Ok(()));
        assert_eq!(state_bodies(&server).await.len(), 2);
        assert_eq!(
            beacon(&shares, &ctx, &room, 1.0, 2.0, None).await,
            Err(LiveLocationError::NotLive)
        );
    }

    #[test]
    fn clamp_duration_raises_a_short_share_to_one_minute() {
        assert_eq!(clamp_duration(5_000), 60_000);
        assert_eq!(clamp_duration(0), 60_000);
    }

    #[test]
    fn clamp_duration_caps_a_long_share_at_eight_hours() {
        assert_eq!(clamp_duration(9 * 3_600_000), 8 * 3_600_000);
        assert_eq!(clamp_duration(u64::MAX), 8 * 3_600_000);
    }

    #[test]
    fn clamp_duration_keeps_a_share_within_the_bounds() {
        assert_eq!(clamp_duration(1_800_000), 1_800_000);
        assert_eq!(clamp_duration(MIN_SHARE_MS), MIN_SHARE_MS);
        assert_eq!(clamp_duration(MAX_SHARE_MS), MAX_SHARE_MS);
    }

    #[test]
    fn clean_description_trims_and_drops_a_blank_one() {
        assert_eq!(
            clean_description(Some("  Walk home  ".to_owned())),
            Some("Walk home".to_owned())
        );
        assert_eq!(clean_description(Some("   ".to_owned())), None);
        assert_eq!(clean_description(None), None);
    }

    #[test]
    fn beacon_geo_uri_keeps_full_precision_without_accuracy() {
        assert_eq!(
            beacon_geo_uri(48.856614, 2.352222, None),
            Ok("geo:48.856614,2.352222".to_owned())
        );
        assert_eq!(
            beacon_geo_uri(48.85661400123, -2.35222199877, None),
            Ok("geo:48.85661400123,-2.35222199877".to_owned())
        );
        assert_eq!(beacon_geo_uri(10.0, 20.0, None), Ok("geo:10,20".to_owned()));
    }

    #[test]
    fn beacon_geo_uri_adds_the_unrounded_accuracy_when_known() {
        assert_eq!(
            beacon_geo_uri(48.8566, 2.3522, Some(12.7)),
            Ok("geo:48.8566,2.3522;u=12.7".to_owned())
        );
        assert_eq!(
            beacon_geo_uri(48.8566, 2.3522, Some(13.0)),
            Ok("geo:48.8566,2.3522;u=13".to_owned())
        );
    }

    #[test]
    fn beacon_geo_uri_drops_an_accuracy_that_is_not_a_valid_length() {
        for accuracy in [-1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                beacon_geo_uri(10.0, 20.0, Some(accuracy)),
                Ok("geo:10,20".to_owned()),
                "accuracy {accuracy}"
            );
        }
    }

    #[test]
    fn beacon_geo_uri_accepts_the_range_edges() {
        assert!(beacon_geo_uri(90.0, 180.0, None).is_ok());
        assert!(beacon_geo_uri(-90.0, -180.0, None).is_ok());
    }

    #[test]
    fn beacon_geo_uri_rejects_a_position_out_of_range() {
        let cases = [
            (90.5, 0.0),
            (-90.1, 0.0),
            (f64::NAN, 0.0),
            (f64::INFINITY, 0.0),
            (0.0, 180.5),
            (0.0, -180.1),
            (0.0, f64::NAN),
            (0.0, f64::NEG_INFINITY),
        ];
        for (latitude, longitude) in cases {
            assert_eq!(
                beacon_geo_uri(latitude, longitude, Some(5.0)),
                Err(LiveLocationError::InvalidPosition),
                "position {latitude}, {longitude}"
            );
        }
    }

    #[test]
    fn beacon_answer_reports_not_live_when_no_share_runs() {
        assert_eq!(
            beacon_answer(Err(BeaconError::NotLive)),
            Err(LiveLocationError::NotLive)
        );
        assert_eq!(
            beacon_answer(Err(BeaconError::NotFound)),
            Err(LiveLocationError::NotLive)
        );
    }

    #[test]
    fn beacon_answer_reports_other_failures_as_failed() {
        let answer = beacon_answer(Err(BeaconError::Stripped));
        assert!(
            matches!(answer, Err(LiveLocationError::Failed(_))),
            "{answer:?}"
        );
        assert_eq!(beacon_answer(Ok(())), Ok(()));
    }

    #[test]
    fn stop_answer_is_ok_when_nothing_is_shared() {
        assert_eq!(stop_answer(Err(BeaconError::NotLive)), Ok(()));
        assert_eq!(stop_answer(Err(BeaconError::NotFound)), Ok(()));
        assert_eq!(stop_answer(Ok(())), Ok(()));
    }

    #[test]
    fn stop_answer_reports_other_failures_as_failed() {
        let answer = stop_answer(Err(BeaconError::Stripped));
        assert!(
            matches!(answer, Err(LiveLocationError::Failed(_))),
            "{answer:?}"
        );
    }
}
