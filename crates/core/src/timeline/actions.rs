//! Message actions: view source, forward, report (F15).

use matrix_sdk::RoomState;
use matrix_sdk::ruma::OwnedEventId;
use matrix_sdk::ruma::api::client::room::get_room_event;
use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::serde::Raw;
use serde_json::Value;

use crate::api::timeline::TimelineEvt;
use crate::api::{Area, ErrorKind, Event, EventId, RequestId, RoomId};
use crate::ctx::CoreCtx;

use super::TimelineError;
use super::registry::{self, Registry};

/// The message types a forward may carry. Anything else (reactions, membership, calls…)
/// is refused.
const FORWARDABLE: [&str; 3] = ["m.room.message", "m.sticker", "m.poll.start"];

/// What the open timeline knows of an event.
struct Known {
    /// The event as the client shows it (the decrypted one in an E2EE room). `None` for a
    /// local echo, and for a redacted event: the SDK drops its JSON.
    original: Option<Raw<AnySyncTimelineEvent>>,
    /// The latest edit of the event, when it was edited.
    latest_edit: Option<Raw<AnySyncTimelineEvent>>,
    /// The event was redacted.
    redacted: bool,
    /// The event was decrypted: the server stores it encrypted.
    encrypted: bool,
}

/// The JSON the source dialog shows for an event, both indented.
#[derive(Debug, Default, PartialEq, Eq)]
struct Sources {
    /// The event as the server stores it: the encrypted one for an encrypted event.
    original: Option<String>,
    /// The event as the client shows it; `Some` only for an encrypted event.
    decrypted: Option<String>,
}

/// Handles `TimelineCmd::GetEventSource`: answers `EventSource`, with `None` when the event
/// is not in the open timeline (or, for a thread reply, in the thread) or has no JSON yet.
pub(super) async fn event_source(
    reg: &Registry,
    request: RequestId,
    room: RoomId,
    thread: Option<EventId>,
    event: EventId,
    ctx: &CoreCtx,
) {
    match source_of(reg, ctx, &room, thread.as_ref(), &event).await {
        Ok(Sources {
            original,
            decrypted,
        }) => ctx.emit(Event::Timeline(TimelineEvt::EventSource {
            request,
            json: original,
            decrypted,
        })),
        Err(kind) => reject(ctx, request, kind),
    }
}

/// Handles `TimelineCmd::Forward`: answers `Forwarded`, or an error when the copy is not sent.
pub(super) async fn forward(
    reg: &Registry,
    request: RequestId,
    room: RoomId,
    thread: Option<EventId>,
    event: EventId,
    to: RoomId,
    ctx: &CoreCtx,
) {
    match forward_of(reg, ctx, &room, thread.as_ref(), &event, &to).await {
        Ok(()) => ctx.emit(Event::Timeline(TimelineEvt::Forwarded { request, to })),
        Err(kind) => reject(ctx, request, kind),
    }
}

/// Handles `TimelineCmd::Report`: answers `Reported`, or the error of the server.
pub(super) async fn report(
    request: RequestId,
    room: RoomId,
    event: EventId,
    reason: String,
    ctx: &CoreCtx,
) {
    match report_of(ctx, &room, &event, reason).await {
        Ok(()) => ctx.emit(Event::Timeline(TimelineEvt::Reported { request })),
        Err(kind) => reject(ctx, request, kind),
    }
}

/// The JSON to show for `event`: nothing when the timeline has no JSON for it. An encrypted
/// event shows the server's copy (fetched; `None` when the fetch fails) and the decrypted one.
async fn source_of(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
    thread: Option<&EventId>,
    event: &EventId,
) -> Result<Sources, ErrorKind> {
    let event = parse_event(event)?;
    let Some(Known {
        original: Some(shown),
        encrypted,
        ..
    }) = known_event(reg, ctx, room, thread, &event).await?
    else {
        return Ok(Sources::default());
    };
    let shown = pretty(&shown)?;
    let stored = if encrypted {
        fetch_stored(ctx, room, &event).await
    } else {
        None
    };
    Ok(sources(encrypted, shown, stored))
}

/// The pair of JSON the source dialog shows: an unencrypted event has only its JSON; an
/// encrypted one has the stored JSON (`stored`) and the decrypted JSON (`shown`).
fn sources(encrypted: bool, shown: String, stored: Option<String>) -> Sources {
    if encrypted {
        Sources {
            original: stored,
            decrypted: Some(shown),
        }
    } else {
        Sources {
            original: Some(shown),
            decrypted: None,
        }
    }
}

/// The event as the server stores it, pretty-printed, from `get_room_event`. `None` when the
/// request fails: the source dialog then shows the decrypted JSON alone.
async fn fetch_stored(ctx: &CoreCtx, room: &RoomId, event: &OwnedEventId) -> Option<String> {
    let client = ctx.client()?;
    let room_id = matrix_sdk::ruma::RoomId::parse(room.as_str()).ok()?;
    let request = get_room_event::v3::Request::new(room_id, event.clone());
    let response = match client.send(request).await {
        Ok(response) => response,
        Err(err) => {
            tracing::warn!(error = %err, "the stored event could not be fetched");
            return None;
        }
    };
    let value: Value = response.event.deserialize_as().ok()?;
    serde_json::to_string_pretty(&value).ok()
}

/// Sends the type and content of `event` to `to`. An event the timeline does not hold is
/// not found; `to` must be a room the user has joined.
async fn forward_of(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
    thread: Option<&EventId>,
    event: &EventId,
    to: &RoomId,
) -> Result<(), ErrorKind> {
    let event = parse_event(event)?;
    let known = known_event(reg, ctx, room, thread, &event)
        .await?
        .ok_or(ErrorKind::NotFound)?;
    let (event_type, content) = forwarded(&known)?;
    let target = known_room(ctx, to)?;
    if target.state() != RoomState::Joined {
        return Err(ErrorKind::Forbidden);
    }
    target
        .send_raw(event_type.as_str(), content)
        .await
        .map(|_| ())
        .map_err(|err| TimelineError::Sdk(err).kind())
}

/// Reports `event` of `room` with `reason`.
async fn report_of(
    ctx: &CoreCtx,
    room: &RoomId,
    event: &EventId,
    reason: String,
) -> Result<(), ErrorKind> {
    let event = parse_event(event)?;
    let room = known_room(ctx, room)?;
    room.report_content(event, Some(reason))
        .await
        .map(|_| ())
        .map_err(|err| TimelineError::Sdk(err).kind())
}

/// What the timeline of `room` knows of `event`: the thread `thread` when it is a thread
/// reply, else the main timeline. `None` when the timeline is not open or the item is not
/// there. The main timeline is only read when open; a thread timeline is opened by
/// `registry::thread` when it is not (the thread view that offers the action has it open).
async fn known_event(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
    thread: Option<&EventId>,
    event: &OwnedEventId,
) -> Result<Option<Known>, ErrorKind> {
    let timeline = match thread {
        Some(root) => registry::thread(reg, ctx, room, root)
            .await
            .map_err(|failure| failure.kind())?,
        None => match reg.cached(room) {
            Some(timeline) => timeline,
            None => return Ok(None),
        },
    };
    let Some(item) = timeline.item_by_event_id(event).await else {
        return Ok(None);
    };
    Ok(Some(Known {
        original: item.original_json().cloned(),
        latest_edit: item.latest_edit_json().cloned(),
        redacted: item.content().is_redacted(),
        encrypted: item.encryption_info().is_some(),
    }))
}

/// The type and content to forward. Refused: undecryptable events (`Crypto`), state events,
/// redacted events, events without JSON, and types outside `FORWARDABLE`. An edited message
/// goes on with its latest text, and never with `m.relates_to`: a forward is a new message.
fn forwarded(known: &Known) -> Result<(String, Value), ErrorKind> {
    let refuse = || ErrorKind::Other("cannot forward this event".to_owned());
    let Some(original) = &known.original else {
        return Err(refuse());
    };
    if known.redacted {
        return Err(refuse());
    }
    let value = json_value(original)?;
    let event_type = value
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| ErrorKind::Other("event without type".to_owned()))?;
    if event_type == "m.room.encrypted" {
        return Err(ErrorKind::Crypto);
    }
    let refused = value.get("state_key").is_some()
        || value.pointer("/unsigned/redacted_because").is_some()
        || !FORWARDABLE.contains(&event_type);
    if refused {
        return Err(refuse());
    }
    let edited = match &known.latest_edit {
        Some(edit) => json_value(edit)?.pointer("/content/m.new_content").cloned(),
        None => None,
    };
    let content = edited
        .or_else(|| value.get("content").cloned())
        .ok_or_else(|| ErrorKind::Other("event without content".to_owned()))?;
    let Value::Object(mut content) = content else {
        return Err(ErrorKind::Other("event without content".to_owned()));
    };
    content.remove("m.relates_to");
    Ok((event_type.to_owned(), Value::Object(content)))
}

/// `raw` as a JSON value.
fn json_value(raw: &Raw<AnySyncTimelineEvent>) -> Result<Value, ErrorKind> {
    raw.deserialize_as()
        .map_err(|err| ErrorKind::Other(err.to_string()))
}

/// `raw` as indented JSON.
fn pretty(raw: &Raw<AnySyncTimelineEvent>) -> Result<String, ErrorKind> {
    let value = json_value(raw)?;
    serde_json::to_string_pretty(&value).map_err(|err| ErrorKind::Other(err.to_string()))
}

/// The SDK form of `id`, or the error to report for a malformed one.
fn parse_event(id: &EventId) -> Result<OwnedEventId, ErrorKind> {
    registry::parse_event(id).map_err(|failure| failure.kind())
}

/// The SDK room of `room`: `RoomNotFound` when the client does not know it.
fn known_room(ctx: &CoreCtx, room: &RoomId) -> Result<matrix_sdk::Room, ErrorKind> {
    let client = ctx
        .client()
        .ok_or_else(|| TimelineError::NotLoggedIn.kind())?;
    let id = matrix_sdk::ruma::RoomId::parse(room.as_str())
        .map_err(|_| TimelineError::RoomNotFound.kind())?;
    client
        .get_room(&id)
        .ok_or_else(|| TimelineError::RoomNotFound.kind())
}

/// Answers a command that failed, with the kind the UI shows for it.
fn reject(ctx: &CoreCtx, request: RequestId, kind: ErrorKind) {
    tracing::warn!(?kind, "timeline action failed");
    ctx.error(Area::Timeline, Some(request), kind);
}

#[cfg(test)]
mod tests;
