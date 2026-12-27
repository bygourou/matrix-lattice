//! Paginating and focusing open timelines, and closing them.

use super::*;

/// Stops the producer of `room`'s list. A live timeline stays open in the cache, one focused on an
/// event does not.
pub(in crate::timeline) fn close(reg: &Registry, ctx: &CoreCtx, request: RequestId, room: &RoomId) {
    ctx.lists().cancel(&ListKey::Timeline(room.clone()));
    reg.unfocus(room, request);
}

/// Handles `TimelineCmd::PaginateBackwards`.
pub(in crate::timeline) async fn paginate(
    reg: &Registry,
    request: RequestId,
    room: RoomId,
    num_events: u16,
    ctx: &CoreCtx,
) {
    match paginate_once(reg, ctx, &room, num_events).await {
        Ok(hit_start) => ctx.emit(Event::Timeline(TimelineEvt::Paginated {
            request,
            room,
            hit_start,
        })),
        Err(failure) => {
            tracing::warn!(error = ?failure, "paginate failed");
            ctx.error(Area::Timeline, Some(request), failure.kind());
        }
    }
}

/// Loads older events of `room`'s timeline. `true` when the start of the room was reached.
pub(in crate::timeline) async fn paginate_once(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
    num_events: u16,
) -> Result<bool, Failure> {
    let timeline = open(reg, ctx, room).await?;
    timeline
        .paginate_backwards(num_events)
        .await
        .map_err(|err| Failure::Timeline(err.into()))
}

/// How many SDK steps one `PaginateThread` may take. A step loads one stored chunk or one
/// `/relations` page: a few in a row can resolve gaps without showing a row.
pub(in crate::timeline) const MAX_THREAD_STEPS: usize = 16;

/// The number of events (rows other than day dividers) `timeline` holds.
pub(in crate::timeline) async fn event_count(timeline: &Timeline) -> usize {
    let items = timeline.items().await;
    items
        .iter()
        .filter(|item| item.as_event().is_some())
        .count()
}

/// Paginates a thread timeline backwards until it gained `num_events` events or its start is
/// reached. `Timeline::paginate_backwards` takes a single step on a thread (one stored chunk or
/// one `/relations` page): a step that only resolves a gap shows nothing and has not reached
/// the start, and one that loads a single page can leave the thread cut. Answering after one
/// step leaves a thread that looks empty or partial, with nothing to ask for the rest. `true`
/// when the start of the thread was reached.
pub(in crate::timeline) async fn paginate_thread_until_rows(
    timeline: &Timeline,
    num_events: u16,
) -> Result<bool, Failure> {
    let before = event_count(timeline).await;
    let wanted = usize::from(num_events.max(1));
    let mut hit_start = false;
    for _ in 0..MAX_THREAD_STEPS {
        hit_start = timeline
            .paginate_backwards(num_events)
            .await
            .map_err(|err| Failure::Timeline(err.into()))?;
        if hit_start || event_count(timeline).await >= before + wanted {
            break;
        }
    }
    Ok(hit_start)
}

/// Handles `TimelineCmd::PaginateThread`. The SDK loads the thread root once the replies
/// are all loaded, so `hit_start` means the start of the thread was reached.
pub(in crate::timeline) async fn paginate_thread(
    reg: &Registry,
    request: RequestId,
    room: RoomId,
    root: EventId,
    num_events: u16,
    ctx: &CoreCtx,
) {
    let result: Result<bool, Failure> = async {
        let timeline = thread(reg, ctx, &room, &root).await?;
        paginate_thread_until_rows(&timeline, num_events).await
    }
    .await;
    match result {
        Ok(hit_start) => ctx.emit(Event::Timeline(TimelineEvt::Paginated {
            request,
            room,
            hit_start,
        })),
        Err(failure) => {
            tracing::warn!(error = ?failure, "thread paginate failed");
            ctx.error(Area::Timeline, Some(request), failure.kind());
        }
    }
}

/// Handles `TimelineCmd::Focus`. `Focused` is sent once the running list, if any, has
/// sent its new `Reset`. The focus commands of one room run one at a time; a request
/// older than the focus already applied to the room is refused and changes nothing.
pub(in crate::timeline) async fn focus(
    reg: &Registry,
    request: RequestId,
    room: RoomId,
    event: Option<EventId>,
    ctx: &CoreCtx,
) {
    let target = match event
        .map(|id| OwnedEventId::try_from(id.as_str()))
        .transpose()
    {
        Ok(target) => target,
        Err(err) => {
            ctx.error(
                Area::Timeline,
                Some(request),
                ErrorKind::Other(format!("invalid event id: {err}")),
            );
            return;
        }
    };
    // Held until the answer below, ack wait included.
    let room_lock = reg.focus_lock(&room);
    let _turn = room_lock.lock().await;
    if reg.superseded(&room, request) {
        ctx.error(
            Area::Timeline,
            Some(request),
            ErrorKind::Other("superseded by a newer focus".into()),
        );
        return;
    }
    // Already at this focus: nothing to build or re-open, and no list reset.
    if reg.cached(&room).is_some() && reg.focus_of(&room) == target {
        reg.record_focus(&room, request);
        ctx.emit(Event::Timeline(TimelineEvt::Focused { request, room }));
        return;
    }
    match set_focus(reg, ctx, &room, target, Some(request)).await {
        Ok(ack) => {
            reg.record_focus(&room, request);
            if let Some(ack) = ack {
                ack.wait().await;
            }
            ctx.emit(Event::Timeline(TimelineEvt::Focused { request, room }));
        }
        Err(failure) => {
            tracing::warn!(error = ?failure, "focus failed");
            ctx.error(Area::Timeline, Some(request), failure.kind());
        }
    }
}

/// Builds `room`'s timeline with the new focus and makes it the open one, unless the room was
/// closed after the command `request`.
pub(super) async fn set_focus(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
    target: Option<OwnedEventId>,
    request: Option<RequestId>,
) -> Result<Option<Ack>, Failure> {
    let client = client(ctx)?;
    let sdk_room = sdk_room(&client, room)?;
    let show_hidden = hidden_events_shown(ctx).await;
    let timeline = build(
        &sdk_room,
        target.clone(),
        reg.utd_hook(ctx, &client),
        show_hidden,
        Arc::clone(ctx.thread_members()),
    )
    .await?;
    reg.replace(room, target, timeline, show_hidden, request)
}
