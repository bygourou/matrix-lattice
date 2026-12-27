//! Reading open timelines: the thread and live timelines, the current one, and item lookups.

use super::*;

/// The timeline of thread `root` of `room`, built or cached and marked most recent. Used
/// to send into the thread and to paginate it.
pub(in crate::timeline) async fn thread(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
    root: &EventId,
) -> Result<Arc<Timeline>, Failure> {
    let root = parse_event(root)?;
    open_thread(reg, ctx, room, &root).await
}

/// The timeline of `room` to send into: always the live one. A room focused on an event
/// is first returned to live, and the list waits until it sent the new `Reset`. The flag
/// tells whether that happened.
pub(in crate::timeline) async fn live_for_send(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
) -> Result<(Arc<Timeline>, bool), TimelineError> {
    live(reg, ctx, room).await.map_err(to_error)
}

/// The timeline `room` is shown with: the focused one, or the live one when no focus is
/// set. Built if needed, and marked most recent.
pub(in crate::timeline) async fn current(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
) -> Result<Arc<Timeline>, TimelineError> {
    open(reg, ctx, room).await.map_err(to_error)
}

/// The timeline that holds the item `target` of `room`, for the commands that act on one
/// event (edit, redact, reactions). The main timeline holds the items of the room, but not
/// the thread replies (`hide_threaded_events`): those are in the open thread timelines. So
/// this is the main timeline when it has the item, else the first open thread timeline that
/// has it. When none has it, the main timeline is returned, and the SDK reports the error.
pub(in crate::timeline) async fn timeline_of_item(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
    target: &TimelineEventItemId,
) -> Result<Arc<Timeline>, TimelineError> {
    let main = current(reg, ctx, room).await?;
    if has_item(&main, target).await {
        return Ok(main);
    }
    for thread in reg.open_threads(room) {
        if has_item(&thread, target).await {
            return Ok(thread);
        }
    }
    Ok(main)
}

/// Whether `timeline` holds the event item `target`, local echoes included.
pub(in crate::timeline) async fn has_item(
    timeline: &Timeline,
    target: &TimelineEventItemId,
) -> bool {
    match target {
        // The SDK looks the event up by id, from the end: no scan of the whole timeline.
        TimelineEventItemId::EventId(event) => timeline.item_by_event_id(event).await.is_some(),
        TimelineEventItemId::TransactionId(_) => timeline
            .items()
            .await
            .iter()
            .filter_map(|item| item.as_event())
            .any(|event| event.identifier() == *target),
    }
}

/// The live timeline of `room`, whatever its focus. Without a focus it is the open one,
/// so it is cached and marked recent. With a focus the open timeline is the focused one:
/// a fresh live timeline is built and not stored, so the room keeps one open timeline and
/// one list producer. Used by commands that only need the live state (mark read).
pub(in crate::timeline) async fn live_peek(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
) -> Result<Arc<Timeline>, TimelineError> {
    if reg.focus_of(room).is_none() {
        return current(reg, ctx, room).await;
    }
    reg.ensure_watcher(ctx);
    let client = client(ctx)?;
    let sdk_room = sdk_room(&client, room).map_err(to_error)?;
    let show_hidden = hidden_events_shown(ctx).await;
    let members = Arc::clone(ctx.thread_members());
    build(
        &sdk_room,
        None,
        reg.utd_hook(ctx, &client),
        show_hidden,
        members,
    )
    .await
}

/// The error a caller sees. A malformed room id is reported as an unknown room.
pub(in crate::timeline) fn to_error(failure: Failure) -> TimelineError {
    match failure {
        Failure::Timeline(err) => err,
        Failure::InvalidRoomId | Failure::Superseded => TimelineError::RoomNotFound,
    }
}

pub(in crate::timeline) async fn live(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
) -> Result<(Arc<Timeline>, bool), Failure> {
    if reg.focus_of(room).is_none() {
        return Ok((open(reg, ctx, room).await?, false));
    }
    reg.ensure_watcher(ctx);
    // Held as the focus command holds it, ack wait included, so a rebuild cannot restore
    // the old focus over this one.
    let room_lock = reg.focus_lock(room);
    let _turn = room_lock.lock().await;
    if let Some(ack) = set_focus(reg, ctx, room, None, None).await? {
        ack.wait().await;
    }
    Ok((open(reg, ctx, room).await?, true))
}

/// Serves `ListKey::Timeline(room)` and `ListKey::Thread`: snapshot as a `Reset`, then
/// every diff.
pub(in crate::timeline) async fn subscribe(reg: &Registry, sub: ListSubscription, ctx: &CoreCtx) {
    let source = match &sub.key {
        ListKey::Timeline(room) => Source::Room(room.clone()),
        ListKey::Thread { room, root } => match OwnedEventId::try_from(root.as_str()) {
            Ok(root) => Source::Thread {
                room: room.clone(),
                root,
            },
            Err(_) => {
                ctx.error(Area::Timeline, None, TimelineError::InvalidEventId.kind());
                return;
            }
        },
        other => {
            tracing::warn!(key = ?other, "timeline area asked for another list");
            return;
        }
    };
    let sink = match sub.into_sink::<TimelineItem>() {
        Ok(sink) => sink,
        Err(sub) => {
            tracing::warn!(key = ?sub.key, "timeline subscription with the wrong item type");
            return;
        }
    };
    ctx.lists().spawn(
        source.key(),
        produce(reg.clone(), ctx.clone(), source, sink),
    );
}
