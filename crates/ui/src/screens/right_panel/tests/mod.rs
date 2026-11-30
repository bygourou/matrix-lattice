mod files;
mod ignore;
mod navigation;
mod notifications;
mod paging;
mod people;
mod pinned;
mod threads;

use lattice_core::api::rooms::{Membership, PinnedEvent};
use lattice_core::api::timeline::{FileInfo, MessageKind};
use lattice_core::api::{Area, ErrorKind, MxcUri};

use super::*;

fn room(id: &str) -> RoomSummary {
    RoomSummary {
        id: RoomId::from(id),
        name: "Design review".to_owned(),
        avatar: None,
        last_message: None,
        timestamp_ms: None,
        unread_count: 0,
        highlight_count: 0,
        marked_unread: false,
        is_dm: false,
        is_encrypted: true,
        is_favourite: false,
        is_low_priority: false,
        is_space: false,
        member_count: 2,
        membership: Membership::Joined,
        topic: None,
    }
}

fn member(id: &str, name: Option<&str>, power_level: i64, state: MemberState) -> Member {
    Member {
        id: UserId::from(id),
        display_name: name.map(str::to_owned),
        avatar: None,
        power_level,
        state,
    }
}

/// Alice (admin), Bob (moderator), Carol (no name), and Dave (invited).
fn sample() -> Vec<Member> {
    vec![
        member(
            "@alice:lattice.test",
            Some("Alice"),
            100,
            MemberState::Joined,
        ),
        member("@bob:lattice.test", Some("Bob"), 50, MemberState::Joined),
        member("@carol:lattice.test", None, 0, MemberState::Joined),
        member("@dave:lattice.test", Some("Dave"), 0, MemberState::Invited),
    ]
}

/// A panel with room `!a:lattice.test` and `members`.
fn panel(members: Vec<Member>) -> State {
    let mut state = State::default();
    state.set_room(
        Some(RoomId::from("!a:lattice.test")),
        Some(room("!a:lattice.test")),
    );
    state.on_members(ListDiff::Reset(members));
    state
}

/// The user IDs of the member rows of the people list, in order (section labels skipped).
fn people_ids(state: &State) -> Vec<&str> {
    state
        .people
        .state()
        .items()
        .iter()
        .filter_map(|row| match row {
            crate::screens::right_panel::people::Row::Member(member) => Some(member.id.as_str()),
            crate::screens::right_panel::people::Row::Section(_) => None,
        })
        .collect()
}

fn pinned_event(event: &str, sender: &str, body: Option<&str>) -> PinnedEvent {
    PinnedEvent {
        event: EventId::from(event),
        sender: UserId::from(sender),
        body: body.map(str::to_owned),
        timestamp_ms: Some(1_700_000_000_000),
    }
}

/// The request of the `GetPinnedEvents` in the outbox.
fn pinned_request(state: &mut State) -> RequestId {
    match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::GetPinnedEvents { request, .. })] => *request,
        other => panic!("expected one GetPinnedEvents, got {other:?}"),
    }
}

/// A panel on the pinned page, with two pinned events answered.
fn pinned_panel() -> State {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenPinned);
    let request = pinned_request(&mut state);
    state.on_event(&Event::Rooms(RoomsEvt::PinnedEvents {
        request,
        events: vec![
            pinned_event("$one", "@bob:lattice.test", Some("First")),
            pinned_event("$two", "@carol:lattice.test", None),
        ],
    }));
    state
}

/// The event IDs of the rows of the pinned list, as the list shows them.
fn pinned_row_ids(state: &State) -> Vec<EventId> {
    state
        .pinned
        .state()
        .items()
        .iter()
        .map(|row| row.event.clone())
        .collect()
}

/// A thread root with a body and no replies.
fn thread_root(event: &str, sender: &str, body: &str) -> ThreadRoot {
    ThreadRoot {
        event: EventId::from(event),
        sender: UserId::from(sender),
        body: Some(body.to_owned()),
        redacted: false,
        timestamp_ms: Some(1_700_000_000_000),
        replies: None,
        latest_sender: None,
        latest_body: None,
        latest_event: None,
        latest_timestamp_ms: None,
        unread: false,
    }
}

/// A file message with a source and a name.
fn room_file(event: &str, name: &str) -> RoomFile {
    RoomFile {
        event: EventId::from(event),
        sender: UserId::from("@bob:lattice.test"),
        timestamp_ms: Some(1_700_000_000_000),
        body: name.to_owned(),
        kind: MessageKind::File(FileInfo {
            source: MediaRef {
                uri: MxcUri::from(format!("mxc://example.org/{name}").as_str()),
                source_json: "{}".to_owned(),
            },
            filename: Some(name.to_owned()),
            size: None,
            mimetype: None,
        }),
    }
}

/// The request and the token of the `ListThreads` in the outbox.
fn threads_command(state: &mut State) -> (RequestId, Option<String>) {
    match state.take_outbox().as_slice() {
        [Command::Timeline(TimelineCmd::ListThreads { request, from, .. })] => {
            (*request, from.clone())
        }
        other => panic!("expected one ListThreads, got {other:?}"),
    }
}

/// The request and the token of the `ListFiles` in the outbox.
fn files_command(state: &mut State) -> (RequestId, Option<String>) {
    match state.take_outbox().as_slice() {
        [Command::Timeline(TimelineCmd::ListFiles { request, from, .. })] => {
            (*request, from.clone())
        }
        other => panic!("expected one ListFiles, got {other:?}"),
    }
}

/// Answers a threads request of room `!a:lattice.test`.
fn answer_threads(
    state: &mut State,
    request: RequestId,
    threads: Vec<ThreadRoot>,
    next: Option<&str>,
) {
    state.on_event(&Event::Timeline(TimelineEvt::Threads {
        request,
        room: RoomId::from("!a:lattice.test"),
        threads,
        next: next.map(str::to_owned),
    }));
}

/// Answers a files request of room `!a:lattice.test`.
fn answer_files(state: &mut State, request: RequestId, files: Vec<RoomFile>, next: Option<&str>) {
    state.on_event(&Event::Timeline(TimelineEvt::Files {
        request,
        room: RoomId::from("!a:lattice.test"),
        files,
        next: next.map(str::to_owned),
    }));
}

/// The request and the token of the `ListNotifications` in the outbox.
fn notifications_command(state: &mut State) -> (RequestId, Option<String>) {
    match state.take_outbox().as_slice() {
        [
            Command::Rooms(RoomsCmd::ListNotifications {
                request,
                from,
                only_highlight: false,
            }),
        ] => (*request, from.clone()),
        other => panic!("expected one ListNotifications, got {other:?}"),
    }
}

/// A notification of room `!a:lattice.test`, sent by Bob.
fn notification(event: &str, body: &str, read: bool) -> NotificationEntry {
    NotificationEntry {
        room: RoomId::from("!a:lattice.test"),
        room_name: "Design review".to_owned(),
        event: EventId::from(event),
        sender: UserId::from("@bob:lattice.test"),
        sender_name: "Bob".to_owned(),
        body: body.to_owned(),
        ts: 1_700_000_000_000,
        is_highlight: false,
        read,
    }
}

/// Answers a notifications request.
fn answer_notifications(
    state: &mut State,
    request: RequestId,
    items: Vec<NotificationEntry>,
    next: Option<&str>,
) {
    state.on_event(&Event::Rooms(RoomsEvt::Notifications {
        request,
        items,
        next: next.map(str::to_owned),
    }));
}

/// The request and the token of the `ListNotifications` in the outbox, asking the highlights.
fn mentions_command(state: &mut State) -> (RequestId, Option<String>) {
    match state.take_outbox().as_slice() {
        [
            Command::Rooms(RoomsCmd::ListNotifications {
                request,
                from,
                only_highlight: true,
            }),
        ] => (*request, from.clone()),
        other => panic!("expected one highlight ListNotifications, got {other:?}"),
    }
}

/// A notification of room `!a:lattice.test` that highlights, sent by Bob.
fn highlight(event: &str, body: &str) -> NotificationEntry {
    NotificationEntry {
        is_highlight: true,
        ..notification(event, body, false)
    }
}

/// The filter and the token of the `ListThreads` in the outbox.
fn threads_command_filter(state: &mut State) -> (ThreadFilter, Option<String>) {
    match state.take_outbox().as_slice() {
        [Command::Timeline(TimelineCmd::ListThreads { filter, from, .. })] => {
            (*filter, from.clone())
        }
        other => panic!("expected one ListThreads, got {other:?}"),
    }
}
