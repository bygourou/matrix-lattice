//! 2.14c Spaces: add a room to a space, or move it from the list's space to another. Which spaces
//! a room can go to is decided by our power level for `m.space.child` in each space; a move also
//! needs it in the space it leaves. The writes are the ones of `space_manage`.

use std::collections::HashSet;

use matrix_sdk::Client;
use matrix_sdk::Room;
use matrix_sdk::deserialized_responses::SyncOrStrippedState;
use matrix_sdk::ruma::OwnedRoomId;
use matrix_sdk::ruma::events::space::child::SpaceChildEventContent;
use matrix_sdk::ruma::events::space::parent::SpaceParentEventContent;
use matrix_sdk::ruma::events::{StateEventType, SyncStateEvent};
use serde_json::json;

use super::general::{answer, find};
use super::room_list::to_vm;
use super::space_list::read_summaries;
use super::space_manage::{clear_child, parse_room, route_of, write_child};
use super::space_order::OrderEcho;
use super::{RoomsError, report};
use crate::api::rooms::{RoomSummary, SpaceScope, SpaceSummary};
use crate::api::{Event, RequestId, RoomId, RoomsEvt};
use crate::ctx::CoreCtx;

/// The state event of a parent in the child room.
const SPACE_PARENT: &str = "m.space.parent";

/// Answers `RoomsEvt::SpaceTargets`: the joined spaces `room` can be added to, and the list's
/// space when it is one of them (a move leaves it). A failure is reported as usual.
pub(super) async fn targets(
    request: RequestId,
    room: RoomId,
    scope: SpaceScope,
    echo: &OrderEcho,
    ctx: &CoreCtx,
) {
    match targets_of(&room, &scope, echo, ctx).await {
        Ok((current, spaces)) => ctx.emit(Event::Rooms(RoomsEvt::SpaceTargets {
            request,
            room,
            current,
            spaces,
        })),
        Err(err) => {
            tracing::warn!(error = %err, "reading the spaces of a room failed");
            report(request, &err, ctx);
        }
    }
}

/// The current space (if it is a target) and the targets of `room`.
async fn targets_of(
    room: &RoomId,
    scope: &SpaceScope,
    echo: &OrderEcho,
    ctx: &CoreCtx,
) -> Result<(Option<RoomId>, Vec<SpaceSummary>), RoomsError> {
    let child = find(room, ctx)?;
    let spaces = editable_spaces(&child.client(), room, echo).await;
    let current = match scope {
        SpaceScope::Space(id) if spaces.iter().any(|space| space.id == *id) => Some(id.clone()),
        _ => None,
    };
    Ok((current, spaces))
}

/// The joined spaces, other than `room` itself, where we may send `m.space.child`.
async fn editable_spaces(client: &Client, room: &RoomId, echo: &OrderEcho) -> Vec<SpaceSummary> {
    let mut editable = Vec::new();
    for summary in read_summaries(client, echo).await {
        if summary.id == *room {
            continue;
        }
        let Ok(id) = parse_room(&summary.id) else {
            continue;
        };
        let Some(space) = client.get_room(&id) else {
            continue;
        };
        if can_send(&space, StateEventType::SpaceChild).await {
            editable.push(summary);
        }
    }
    editable
}

/// Answers `RoomsEvt::SpaceCandidates`: the joined rooms that are not children of `space` yet.
/// Only a space we may edit has candidates; a failure is reported as usual.
pub(super) async fn candidates(request: RequestId, space: RoomId, ctx: &CoreCtx) {
    match candidates_of(&space, ctx).await {
        Ok(rooms) => ctx.emit(Event::Rooms(RoomsEvt::SpaceCandidates {
            request,
            space,
            rooms,
        })),
        Err(err) => {
            tracing::warn!(error = %err, "reading the rooms to add to a space failed");
            report(request, &err, ctx);
        }
    }
}

/// The joined rooms of the client, the space itself and its children left out.
async fn candidates_of(space: &RoomId, ctx: &CoreCtx) -> Result<Vec<RoomSummary>, RoomsError> {
    let space_room = find(space, ctx)?;
    if !can_send(&space_room, StateEventType::SpaceChild).await {
        return Err(RoomsError::NotEditable);
    }
    let children = children_of(&space_room).await?;
    let mut rooms = Vec::new();
    for room in space_room.client().joined_rooms() {
        if room.room_id() == space_room.room_id() || children.contains(room.room_id()) {
            continue;
        }
        rooms.push(to_vm(&room).await);
    }
    Ok(rooms)
}

/// The rooms that are children of `space`. A removed child has empty content, which does not
/// deserialize, so it is not one.
async fn children_of(space: &Room) -> Result<HashSet<OwnedRoomId>, RoomsError> {
    let events = space
        .get_state_events_static::<SpaceChildEventContent>()
        .await
        .map_err(RoomsError::from_sdk)?;
    Ok(events
        .iter()
        .filter_map(|event| match event.deserialize() {
            Ok(SyncOrStrippedState::Sync(SyncStateEvent::Original(e))) => Some(e.state_key),
            Ok(SyncOrStrippedState::Stripped(e)) => Some(e.state_key),
            Ok(SyncOrStrippedState::Sync(SyncStateEvent::Redacted(_))) | Err(_) => None,
        })
        .collect())
}

/// Adds `room` to `to`, and removes it from `from` when given; answered by `ActionDone`.
pub(super) async fn move_to(
    request: RequestId,
    room: RoomId,
    to: RoomId,
    from: Option<RoomId>,
    ctx: &CoreCtx,
) {
    let outcome = move_room(&room, &to, from.as_ref(), ctx).await;
    answer(request, outcome, ctx);
}

/// Writes the move. Everything is checked before the first write: the rooms exist, and we may
/// edit `to` and `from`. Then `room` gets `m.space.child` in `to` and, when allowed,
/// `m.space.parent`; then it is cleared from `from` (with its parent event there).
async fn move_room(
    room: &RoomId,
    to: &RoomId,
    from: Option<&RoomId>,
    ctx: &CoreCtx,
) -> Result<(), RoomsError> {
    // Moving a room into the space it is already in is an add: removing it would undo that.
    let from = from.filter(|id| *id != to);
    let child = find(room, ctx)?;
    let target = find(to, ctx)?;
    let source = from.map(|id| find(id, ctx)).transpose()?;
    if room == to {
        return Err(RoomsError::InvalidContent(
            "a room cannot be added to itself".to_owned(),
        ));
    }
    if !can_send(&target, StateEventType::SpaceChild).await {
        return Err(RoomsError::NotEditable);
    }
    if let Some(source) = &source
        && !can_send(source, StateEventType::SpaceChild).await
    {
        return Err(RoomsError::NotEditable);
    }
    let to_id = parse_room(to)?;
    write_child(&target, room, false).await?;
    let may_set_parent = can_send(&child, StateEventType::SpaceParent).await;
    if may_set_parent {
        let via = route_of(&target, &to_id).await;
        child
            .send_state_event_for_key(&to_id, SpaceParentEventContent::new(via))
            .await
            .map_err(RoomsError::from_sdk)?;
    }
    if let (Some(source), Some(from)) = (source, from) {
        clear_child(&source, room).await?;
        if may_set_parent {
            child
                .send_state_event_raw(SPACE_PARENT, parse_room(from)?.as_str(), json!({}))
                .await
                .map_err(RoomsError::from_sdk)?;
        }
    }
    Ok(())
}

/// Whether we may send the state event `event` in `room`: our level reaches its required level.
pub(super) async fn can_send(room: &Room, event: StateEventType) -> bool {
    room.power_levels()
        .await
        .is_ok_and(|levels| levels.user_can_send_state(room.own_user_id(), event))
}

#[cfg(test)]
mod tests;
