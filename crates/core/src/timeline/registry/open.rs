//! Opening timelines: the failure type, the client helpers, and building a timeline per room or thread.

use std::time::Instant;

use matrix_sdk::ruma::events::ignored_user_list::IgnoredUserListEventContent;

use super::*;

/// Why a timeline could not be served.
#[derive(Debug)]
pub(in crate::timeline) enum Failure {
    Timeline(TimelineError),
    InvalidRoomId,
    /// The room was closed while its focus was built.
    Superseded,
}

impl From<TimelineError> for Failure {
    fn from(err: TimelineError) -> Self {
        Self::Timeline(err)
    }
}

impl Failure {
    /// The kind the UI shows for this failure.
    pub(in crate::timeline) fn kind(&self) -> ErrorKind {
        match self {
            Self::Timeline(err) => err.kind(),
            Self::InvalidRoomId => ErrorKind::Other("invalid room id".to_owned()),
            Self::Superseded => ErrorKind::Other("superseded: the room was closed".to_owned()),
        }
    }
}

/// The SDK form of the event id `id`: a malformed one is `InvalidEventId`.
pub(in crate::timeline) fn parse_event(id: &EventId) -> Result<OwnedEventId, Failure> {
    OwnedEventId::try_from(id.as_str())
        .map_err(|_| Failure::Timeline(TimelineError::InvalidEventId))
}

/// The logged-in client, or `NotLoggedIn`.
pub(in crate::timeline) fn client(ctx: &CoreCtx) -> Result<Client, TimelineError> {
    ctx.client().ok_or(TimelineError::NotLoggedIn)
}

/// The logged-in user, or `NotLoggedIn`.
pub(in crate::timeline) fn own_user(ctx: &CoreCtx) -> Result<OwnedUserId, TimelineError> {
    client(ctx)?
        .user_id()
        .map(ToOwned::to_owned)
        .ok_or(TimelineError::NotLoggedIn)
}

/// The SDK room of `room`: `InvalidRoomId` when the id is malformed, `RoomNotFound`
/// when the client does not know the room.
pub(in crate::timeline) fn sdk_room(
    client: &Client,
    room: &RoomId,
) -> Result<matrix_sdk::Room, Failure> {
    let id = matrix_sdk::ruma::RoomId::parse(room.as_str()).map_err(|_| Failure::InvalidRoomId)?;
    client
        .get_room(&id)
        .ok_or(Failure::Timeline(TimelineError::RoomNotFound))
}

/// Builds a timeline of `sdk_room`: focused on `target`, or live when `None`. Undecryptable
/// events are reported through `utd` (see `Registry::utd_hook`). `show_hidden` is the
/// "show hidden events" setting (see `hidden_events_shown`).
pub(in crate::timeline) async fn build(
    sdk_room: &matrix_sdk::Room,
    target: Option<OwnedEventId>,
    utd: Arc<UtdHookManager>,
    show_hidden: bool,
    members: Arc<ThreadMembers>,
) -> Result<Arc<Timeline>, TimelineError> {
    let focus = match target {
        Some(target) => TimelineFocus::Event {
            target,
            num_context_events: FOCUS_CONTEXT,
            thread_mode: TimelineEventFocusThreadMode::Automatic {
                hide_threaded_events: true,
            },
        },
        // Thread replies live in the thread view (`ListKey::Thread`); the main timeline shows
        // only their root with its summary, like Element.
        None => TimelineFocus::Live {
            hide_threaded_events: true,
        },
    };
    build_focused(sdk_room, focus, utd, show_hidden, Some(members)).await
}

/// Whether `event_type` is call signalling that the timeline hides, as Element does: the legacy
/// candidates, the answer selection and the renegotiation, and the MatrixRTC membership of a
/// call. They are not content, and each would otherwise show an unsupported line or a "changed the
/// room settings" line.
pub(in crate::timeline) fn hides_call_signalling(event_type: &str) -> bool {
    matches!(
        event_type,
        "m.call.candidates"
            | "m.call.select_answer"
            | "m.call.negotiate"
            | "org.matrix.msc3401.call.member"
            | "org.matrix.msc4143.rtc.member"
    )
}

/// Whether `event_type` is a legacy call outcome the SDK hides by default (an answer, a decline,
/// or an end with or without a timeout). The timeline keeps it so that it shows as a call notice.
/// The answer is kept for the tiles to know the call was taken (they draw no row for it): without
/// it a hangup after a connected call read as a caller's cancel.
pub(in crate::timeline) fn shows_call_outcome(event_type: &str) -> bool {
    matches!(
        event_type,
        "m.call.answer" | "m.call.reject" | "m.call.hangup"
    )
}

/// The users the account ignores: the `m.ignored_user_list` account data, read as the SDK stores
/// it. A timeline reads it when it is built; `Registry::watch_ignored` rebuilds the open ones when
/// it changes. A list that cannot be read hides nobody (logged).
pub(in crate::timeline) async fn ignored_users(client: &Client) -> BTreeSet<OwnedUserId> {
    let raw = match client
        .account()
        .account_data::<IgnoredUserListEventContent>()
        .await
    {
        Ok(Some(raw)) => raw,
        Ok(None) => return BTreeSet::new(),
        Err(err) => {
            tracing::warn!(error = %err, "ignored user list not read: no user is hidden");
            return BTreeSet::new();
        }
    };
    match raw.deserialize() {
        Ok(content) => content.ignored_users.into_keys().collect(),
        Err(err) => {
            tracing::warn!(error = %err, "ignored user list not parsed: no user is hidden");
            BTreeSet::new()
        }
    }
}

/// Builds a timeline of `sdk_room` with the SDK focus `focus`. Undecryptable events are
/// reported through `utd`. With `show_hidden` every event is kept (the SDK default filter
/// is replaced), otherwise the SDK default filter applies. Events of the users the account
/// ignores are dropped, as Element does. With `members` (a room timeline, not a
/// thread) a redacted event that was a thread reply is dropped: the redaction stripped its
/// relation, so the SDK cannot tell, and it belongs to the thread view.
pub(in crate::timeline) async fn build_focused(
    sdk_room: &matrix_sdk::Room,
    focus: TimelineFocus,
    utd: Arc<UtdHookManager>,
    show_hidden: bool,
    members: Option<Arc<ThreadMembers>>,
) -> Result<Arc<Timeline>, TimelineError> {
    let room_id = RoomId::from(sdk_room.room_id().as_str());
    let ignored = Arc::new(ignored_users(&sdk_room.client()).await);
    let in_thread = move |event: &AnySyncTimelineEvent| {
        members.as_ref().is_some_and(|members| {
            event.is_redacted()
                && members
                    .root_of(&room_id, &EventId::from(event.event_id().as_str()))
                    .is_some()
        })
    };
    let builder = sdk_room
        .timeline_builder()
        .with_focus(focus)
        .with_unable_to_decrypt_hook(utd);
    let builder = if show_hidden {
        builder.event_filter(move |event, _rules| {
            !in_thread(event) && !ignored.contains(event.sender())
        })
    } else {
        builder.event_filter(move |event, rules| {
            let event_type = event.event_type().to_string();
            // The SDK drops a stable poll start: it is let through, and `stable_poll` shows it.
            (default_event_filter(event, rules)
                || shows_call_outcome(&event_type)
                || super::super::stable_poll::is_new_start(event))
                && !hides_call_signalling(&event_type)
                && !in_thread(event)
                && !ignored.contains(event.sender())
        })
    };
    let timeline = builder.build().await?;
    Ok(Arc::new(timeline))
}

/// The open timeline of `room`, building it if needed.
pub(in crate::timeline) async fn open(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
) -> Result<Arc<Timeline>, Failure> {
    reg.ensure_watcher(ctx);
    // Read before the client: a logout after this point makes `keep` refuse the result.
    let generation = reg.generation();
    let started = Instant::now();
    let client = client(ctx)?;
    if let Some(timeline) = reg.cached(room) {
        return Ok(timeline);
    }
    // A preload of this room is promoted to a warm timeline instead of building another:
    // no second build, no second first page. One built with another "show hidden events"
    // value is dropped, as a stale warm one is rebuilt.
    if let Some((_, shown)) = reg.peek_preloaded(room) {
        let show_hidden = hidden_events_shown(ctx).await;
        if show_hidden == shown
            && let Some((timeline, _)) = reg.take_preloaded(room)
        {
            let timeline = reg.keep(room, timeline, show_hidden, generation);
            tracing::debug!(
                room = %room,
                elapsed_ms = started.elapsed().as_millis(),
                "timeline open (preloaded)"
            );
            return Ok(timeline);
        }
        if show_hidden != shown {
            reg.take_preloaded(room);
        }
    }
    let sdk_room = sdk_room(&client, room)?;
    let show_hidden = hidden_events_shown(ctx).await;
    let timeline = build(
        &sdk_room,
        reg.focus_of(room),
        reg.utd_hook(ctx, &client),
        show_hidden,
        Arc::clone(ctx.thread_members()),
    )
    .await?;
    let timeline = reg.keep(room, timeline, show_hidden, generation);
    tracing::debug!(
        room = %room,
        elapsed_ms = started.elapsed().as_millis(),
        "timeline open (cold)"
    );
    Ok(timeline)
}

/// The open timeline of thread `root` of `room`, building it if needed. A thread timeline
/// is focused on its root, so it holds the root and the replies the SDK has loaded.
pub(in crate::timeline) async fn open_thread(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
    root: &OwnedEventId,
) -> Result<Arc<Timeline>, Failure> {
    reg.ensure_watcher(ctx);
    let generation = reg.generation();
    let client = client(ctx)?;
    if let Some(timeline) = reg.cached_thread(room, root) {
        return Ok(timeline);
    }
    let sdk_room = sdk_room(&client, room)?;
    let focus = TimelineFocus::Thread {
        thread_id: root.clone(),
    };
    let show_hidden = hidden_events_shown(ctx).await;
    let timeline = build_focused(
        &sdk_room,
        focus,
        reg.utd_hook(ctx, &client),
        show_hidden,
        None,
    )
    .await?;
    Ok(reg.keep_thread(room, root, timeline, show_hidden, generation))
}

/// The open timeline of `source`, building it if needed.
pub(super) async fn open_source(
    reg: &Registry,
    ctx: &CoreCtx,
    source: &Source,
) -> Result<Arc<Timeline>, Failure> {
    match source {
        Source::Room(room) => open(reg, ctx, room).await,
        Source::Thread { room, root } => open_thread(reg, ctx, room, root).await,
    }
}
