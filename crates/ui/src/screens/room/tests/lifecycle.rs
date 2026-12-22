use super::*;

pub(super) fn watches_typing(outbox: &[Command], room: &str) -> bool {
    outbox.iter().any(|command| {
        matches!(
            command,
            Command::Timeline(TimelineCmd::WatchTyping { room: watched })
                if watched.as_str() == room
        )
    })
}

#[test]
fn open_joined_room_watches_typing() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    assert!(watches_typing(&state.take_outbox(), "!design:lattice.test"));
}

#[test]
fn open_invite_asks_for_preview() {
    let mut state = State::default();
    state.open(invited("!team:lattice.test"));
    let outbox = state.take_outbox();
    assert!(
        outbox
            .iter()
            .any(|command| matches!(command, Command::Rooms(RoomsCmd::GetInvitePreview { .. }))),
        "{outbox:?}"
    );
}

/// The request of the `GetSuccessor` command in `outbox`, if any.
pub(super) fn successor_request(outbox: &[Command]) -> Option<RequestId> {
    outbox.iter().find_map(|command| match command {
        Command::Rooms(RoomsCmd::GetSuccessor { request, .. }) => Some(*request),
        _ => None,
    })
}

/// The answer to a `GetSuccessor` of `room`, saying `successor` replaced it.
pub(super) fn successor_answer(room: &str, request: RequestId, successor: Option<&str>) -> Event {
    Event::Rooms(RoomsEvt::Successor {
        request,
        room: RoomId::from(room),
        successor: successor.map(|id| RoomSuccessor {
            room: RoomId::from(id),
            reason: None,
        }),
    })
}

/// A timeline item of the tombstone event: the room was replaced.
pub(super) fn tombstone_item(id: &str) -> TimelineItem {
    let mut item = message_item(id);
    if let TimelineItemKind::Event(event) = &mut item.kind {
        event.content = TimelineContent::State(StateChange::Tombstone {
            body: "This room has been replaced".to_owned(),
        });
    }
    item
}

#[test]
fn open_asks_for_the_successor() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let outbox = state.take_outbox();
    assert!(
        outbox.iter().any(|command| matches!(
            command,
            Command::Rooms(RoomsCmd::GetSuccessor { room, .. })
                if room.as_str() == "!design:lattice.test"
        )),
        "{outbox:?}"
    );
}

#[test]
fn successor_answer_sets_the_banner_link() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let request = successor_request(&state.take_outbox()).expect("a GetSuccessor");
    let _ = state.on_event(&successor_answer(
        "!design:lattice.test",
        request,
        Some("!new:lattice.test"),
    ));
    assert_eq!(
        state.successor.as_ref().map(RoomId::as_str),
        Some("!new:lattice.test")
    );
}

#[test]
fn successor_answer_for_another_room_is_ignored() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let request = successor_request(&state.take_outbox()).expect("a GetSuccessor");
    let _ = state.on_event(&successor_answer(
        "!other:lattice.test",
        request,
        Some("!new:lattice.test"),
    ));
    assert!(state.successor.is_none());
}

/// A text message `id` with `body`, from the tests' message item.
pub(super) fn text_item(id: &str, body: &str) -> TimelineItem {
    use lattice_core::api::timeline::{MessageContent, MessageKind};
    let mut item = message_item(id);
    if let TimelineItemKind::Event(event) = &mut item.kind {
        event.content = TimelineContent::Message(MessageContent {
            mentions_room: false,
            body: body.to_owned(),
            formatted_html: None,
            kind: MessageKind::Text,
        });
    }
    item
}

#[test]
fn a_live_message_with_an_effect_starts_it() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let _ = state.on_diff(ListDiff::PushBack(text_item("$party", "well done 🎉")));
    let trigger = state.chat_effect.expect("the effect plays");
    assert_eq!(trigger.kind, effects::Kind::Confetti);
    assert_eq!(trigger.id, 1);
    let _ = state.on_diff(ListDiff::PushBack(text_item("$plain", "hello")));
    assert_eq!(
        state.chat_effect,
        Some(trigger),
        "a plain message changes nothing"
    );
}

#[test]
fn backfill_and_resets_start_no_effect() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let _ = state.on_diff(ListDiff::Reset(vec![text_item("$old", "🎆")]));
    let _ = state.on_diff(ListDiff::Append(vec![text_item("$older", "❄")]));
    let _ = state.on_diff(ListDiff::PushFront(text_item("$oldest", "💝")));
    assert!(state.chat_effect.is_none());
}

#[test]
fn the_setting_off_starts_no_effect() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    state.set_prefs(DisplayPrefs {
        show_chat_effects: false,
        ..DisplayPrefs::default()
    });
    let _ = state.on_diff(ListDiff::PushBack(text_item("$party", "🎉")));
    assert!(state.chat_effect.is_none());
}

#[test]
fn reduced_motion_blocks_the_effect() {
    let diff = ListDiff::PushBack(text_item("$party", "🎉"));
    assert_eq!(
        live_effect(&diff, true, false),
        Some(effects::Kind::Confetti)
    );
    assert_eq!(live_effect(&diff, true, true), None);
    assert_eq!(live_effect(&diff, false, false), None);
}

#[test]
fn thread_replies_start_no_effect() {
    let mut reply = text_item("$reply", "🎉");
    if let TimelineItemKind::Event(event) = &mut reply.kind {
        event.thread_root = Some(EventId::from("$root"));
    }
    assert_eq!(live_effect(&ListDiff::PushBack(reply), true, false), None);
}

#[test]
fn opening_another_room_clears_the_effect() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let _ = state.on_diff(ListDiff::PushBack(text_item("$party", "🎉")));
    assert!(state.chat_effect.is_some());
    state.open(joined("!other:lattice.test"));
    assert!(state.chat_effect.is_none());
}

#[test]
fn tombstone_diff_asks_for_the_successor_again() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    state.take_outbox();
    let _ = state.on_diff(ListDiff::PushBack(message_item("$message")));
    assert!(successor_request(&state.take_outbox()).is_none());
    let _ = state.on_diff(ListDiff::PushBack(tombstone_item("$tombstone")));
    assert!(successor_request(&state.take_outbox()).is_some());
}

/// The request of the `GetPinnedEvents` command in `outbox`, if any.
pub(super) fn pinned_request(outbox: &[Command]) -> Option<RequestId> {
    outbox.iter().find_map(|command| match command {
        Command::Rooms(RoomsCmd::GetPinnedEvents { request, .. }) => Some(*request),
        _ => None,
    })
}

/// The answer to a `GetPinnedEvents` listing the events `ids`.
pub(super) fn pinned_answer(request: RequestId, ids: &[&str]) -> Event {
    Event::Rooms(RoomsEvt::PinnedEvents {
        request,
        events: ids
            .iter()
            .map(|id| PinnedEvent {
                event: EventId::from(*id),
                sender: UserId::from("@alice:lattice.test"),
                body: None,
                timestamp_ms: None,
            })
            .collect(),
    })
}

/// A timeline item of the pinned events state event: the pins of the room changed.
pub(super) fn pins_item(id: &str) -> TimelineItem {
    let mut item = message_item(id);
    if let TimelineItemKind::Event(event) = &mut item.kind {
        event.content = TimelineContent::State(StateChange::PinnedEvents);
    }
    item
}

#[test]
fn open_joined_room_asks_for_its_pinned_events() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let outbox = state.take_outbox();
    assert!(
        outbox.iter().any(|command| matches!(
            command,
            Command::Rooms(RoomsCmd::GetPinnedEvents { room, .. })
                if room.as_str() == "!design:lattice.test"
        )),
        "{outbox:?}"
    );
}

#[test]
fn open_invite_does_not_ask_for_pinned_events() {
    let mut state = State::default();
    state.open(invited("!team:lattice.test"));
    assert!(pinned_request(&state.take_outbox()).is_none());
}

#[test]
fn pinned_answer_marks_the_pinned_events() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let request = pinned_request(&state.take_outbox()).expect("a GetPinnedEvents");
    let _ = state.on_event(&pinned_answer(request, &["$pin"]));
    assert_eq!(state.pinned(), &HashSet::from([EventId::from("$pin")]));
}

#[test]
fn stale_pinned_answer_is_ignored() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let first = pinned_request(&state.take_outbox()).expect("a GetPinnedEvents");
    state.request_pinned(RoomId::from("!design:lattice.test"));
    let second = pinned_request(&state.take_outbox()).expect("a GetPinnedEvents");
    let _ = state.on_event(&pinned_answer(first, &["$old"]));
    assert!(state.pinned().is_empty());
    let _ = state.on_event(&pinned_answer(second, &["$new"]));
    assert_eq!(state.pinned(), &HashSet::from([EventId::from("$new")]));
}

#[test]
fn pinned_events_are_forgotten_when_the_room_changes() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let request = pinned_request(&state.take_outbox()).expect("a GetPinnedEvents");
    let _ = state.on_event(&pinned_answer(request, &["$pin"]));
    state.open(joined("!other:lattice.test"));
    assert!(state.pinned().is_empty());
}

#[test]
fn pin_asks_for_the_pinned_events_again() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    state.take_outbox();
    let _ = state.update(Message::Action(actions::Message::Pin(target("$message"))));
    let outbox = state.take_outbox();
    assert!(
        outbox
            .iter()
            .any(|command| matches!(command, Command::Rooms(RoomsCmd::PinEvent { .. }))),
        "{outbox:?}"
    );
    assert!(pinned_request(&outbox).is_some(), "{outbox:?}");
}

#[test]
fn asking_for_the_pinned_events_is_reported_once_to_the_app() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    state.take_outbox();
    state.request_pinned(RoomId::from("!design:lattice.test"));
    assert_eq!(
        state.take_pins_requested(),
        Some(RoomId::from("!design:lattice.test"))
    );
    assert_eq!(state.take_pins_requested(), None);
}

#[test]
fn pins_state_change_in_a_diff_asks_for_the_pinned_events_again() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    state.take_outbox();
    let _ = state.on_diff(ListDiff::PushBack(message_item("$message")));
    assert!(pinned_request(&state.take_outbox()).is_none());
    let _ = state.on_diff(ListDiff::PushBack(pins_item("$pins")));
    assert!(pinned_request(&state.take_outbox()).is_some());
}

#[test]
fn banner_link_opens_the_successor_permalink() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let request = successor_request(&state.take_outbox()).expect("a GetSuccessor");
    let _ = state.on_event(&successor_answer(
        "!design:lattice.test",
        request,
        Some("!new:lattice.test"),
    ));
    state.take_intents();
    let _ = state.update(Message::OpenSuccessor);
    let intents = state.take_intents();
    assert!(
        intents.contains(&Intent::OpenPermalink(
            "https://matrix.to/#/!new:lattice.test".to_owned()
        )),
        "{intents:?}"
    );
}

#[test]
fn opening_another_room_forgets_the_successor() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let request = successor_request(&state.take_outbox()).expect("a GetSuccessor");
    let _ = state.on_event(&successor_answer(
        "!design:lattice.test",
        request,
        Some("!new:lattice.test"),
    ));
    state.open(joined("!other:lattice.test"));
    assert!(state.successor.is_none());
}

#[test]
fn switching_rooms_closes_previous_timeline() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    state.take_outbox();
    state.open(joined("!other:lattice.test"));
    let outbox = state.take_outbox();
    assert!(
        outbox.iter().any(|command| matches!(
            command,
            Command::Timeline(TimelineCmd::Close { room }) if room.as_str() == "!design:lattice.test"
        )),
        "{outbox:?}"
    );
    assert!(watches_typing(&outbox, "!other:lattice.test"));
    assert_eq!(
        state.current().map(RoomId::as_str),
        Some("!other:lattice.test")
    );
}

#[test]
fn timeline_room_is_none_for_invites() {
    let mut state = State::default();
    state.open(invited("!team:lattice.test"));
    assert!(state.timeline_room().is_none());
    assert_eq!(
        state.current().map(RoomId::as_str),
        Some("!team:lattice.test")
    );
}

#[test]
fn start_edge_queues_pagination() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    state.take_outbox();
    let _ = state.on_diff(ListDiff::Append(Vec::new()));
    let outbox = state.take_outbox();
    assert!(
        outbox.iter().any(|command| matches!(
            command,
            Command::Timeline(TimelineCmd::PaginateBackwards { num_events, .. })
                if *num_events == PAGE
        )),
        "{outbox:?}"
    );
}

#[test]
fn paginated_hit_start_stops_pagination() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    state.take_outbox();
    let _ = state.on_diff(ListDiff::Append(Vec::new()));
    let request = state
        .take_outbox()
        .into_iter()
        .find_map(|command| match command {
            Command::Timeline(TimelineCmd::PaginateBackwards { request, .. }) => Some(request),
            _ => None,
        })
        .expect("a pagination request");
    let _ = state.on_event(&Event::Timeline(TimelineEvt::Paginated {
        request,
        room: RoomId::from("!design:lattice.test"),
        hit_start: true,
    }));
    let _ = state.on_diff(ListDiff::Append(Vec::new()));
    let outbox = state.take_outbox();
    assert!(
        !outbox.iter().any(|command| matches!(
            command,
            Command::Timeline(TimelineCmd::PaginateBackwards { .. })
        )),
        "{outbox:?}"
    );
}

#[test]
fn typing_text_for_one_two_and_many() {
    let names = |list: &[&str]| list.iter().map(|name| name.to_string()).collect::<Vec<_>>();
    assert_eq!(
        typing_text(&names(&["Alice"])).as_deref(),
        Some("Alice is typing…")
    );
    assert_eq!(
        typing_text(&names(&["Alice", "Bob"])).as_deref(),
        Some("Alice and Bob are typing…")
    );
    assert_eq!(typing_text(&[]), None);
}

#[test]
fn typing_many_uses_plural() {
    let names = |list: &[&str]| list.iter().map(|name| name.to_string()).collect::<Vec<_>>();
    assert_eq!(
        typing_text(&names(&["Alice", "Bob", "Carol"])).as_deref(),
        Some("Alice and 2 others are typing…")
    );
    assert_eq!(
        typing_text(&names(&["Alice", "Bob", "Carol", "Dan"])).as_deref(),
        Some("Alice and 3 others are typing…")
    );
    assert_eq!(
        crate::t!("w6-room-typing-many", first = "Alice", count = 1usize),
        "Alice and 1 other are typing…"
    );
}

#[test]
fn set_summary_ignores_other_rooms() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    state.take_outbox();
    state.set_summary(summary("!other:lattice.test", Membership::Left));
    assert!(state.take_outbox().is_empty());
    assert_eq!(
        state.current().map(RoomId::as_str),
        Some("!design:lattice.test")
    );
    assert!(state.timeline_room().is_some());
}

/// The removal answer the core gives for the request `command` carries.
fn removal_answer(command: &Command, banned: bool) -> Event {
    let Command::Rooms(RoomsCmd::GetRemoval { request, room }) = command else {
        panic!("not a removal request: {command:?}");
    };
    Event::Rooms(RoomsEvt::Removal {
        request: *request,
        room: room.clone(),
        removal: Some(lattice_core::api::rooms::Removal {
            banned,
            actor: UserId::from("@spra:lattice.test"),
            actor_name: "spra".to_owned(),
            reason: Some("spam".to_owned()),
        }),
    })
}

#[test]
fn joined_room_dropped_from_the_list_shows_the_removal() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    state.take_outbox();
    // A kick: the room leaves the list, no `Left` summary ever arrives.
    state.on_missing_from_list();
    let outbox = state.take_outbox();
    let [ask] = outbox.as_slice() else {
        panic!("one removal request, got {outbox:?}");
    };
    let _ = state.on_event(&removal_answer(ask, false));
    assert_eq!(
        state.room.as_ref().map(|room| room.membership),
        Some(Membership::Left),
        "the open room is shown as left: the invite screen, no composer"
    );
    assert!(state.timeline_room().is_none());
    assert!(
        state
            .take_outbox()
            .iter()
            .any(|command| matches!(command, Command::Timeline(TimelineCmd::Close { .. })))
    );
}

#[test]
fn a_ban_while_open_shows_banned() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    state.take_outbox();
    state.on_missing_from_list();
    let ask = state.take_outbox().remove(0);
    let _ = state.on_event(&removal_answer(&ask, true));
    assert_eq!(
        state.room.as_ref().map(|room| room.membership),
        Some(Membership::Banned)
    );
}

#[test]
fn room_missing_from_the_list_but_still_joined_stays_open() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    state.take_outbox();
    // A scope or filter change drops the room from the list: the core answers "nobody".
    state.on_missing_from_list();
    let Some(Command::Rooms(RoomsCmd::GetRemoval { request, room })) =
        state.take_outbox().into_iter().next()
    else {
        panic!("a removal request");
    };
    let _ = state.on_event(&Event::Rooms(RoomsEvt::Removal {
        request,
        room,
        removal: None,
    }));
    assert_eq!(
        state.room.as_ref().map(|room| room.membership),
        Some(Membership::Joined)
    );
    assert!(state.timeline_room().is_some());
}

#[test]
fn missing_from_the_list_is_probed_once_until_listed_again() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    state.take_outbox();
    state.on_missing_from_list();
    state.on_missing_from_list();
    assert_eq!(state.take_outbox().len(), 1);
    state.set_summary(joined("!design:lattice.test"));
    state.take_outbox();
    state.on_missing_from_list();
    assert_eq!(state.take_outbox().len(), 1);
}

#[test]
fn invited_to_joined_watches_typing() {
    let mut state = State::default();
    state.open(invited("!team:lattice.test"));
    state.take_outbox();
    state.set_summary(joined("!team:lattice.test"));
    assert!(watches_typing(&state.take_outbox(), "!team:lattice.test"));
    assert!(state.timeline_room().is_some());
}

/// The call view of a room (a 1:1 call too) sits under the room header, never above it.
#[test]
fn call_view_sits_under_the_room_header() {
    use crate::screens::{call, extras};
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let ext = Extensions::default();
    let extras = extras::State::default();
    let call = call::State;
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    let tiles: Element<'_, app::Message> = text("Call tiles").into();
    let mut sim =
        iced_test::simulator(state.view(&ext, &ctx, Column::new().into(), false, Some(tiles)));
    let header = sim
        .find("Design review")
        .expect("the room name is in the header")
        .bounds();
    let tiles = sim
        .find("Call tiles")
        .expect("the call view is shown")
        .bounds();
    assert!(
        header.y + header.height <= tiles.y,
        "header {header:?} must be above the call view {tiles:?}"
    );
}

/// A layout change resizes the timeline rows; a scrolled timeline keeps its reading position
/// (the row at the top and its inset) across the new measurements.
#[test]
fn layout_change_keeps_the_reading_position() {
    use crate::display_prefs::MessageLayout;

    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let items: Vec<TimelineItem> = (0..40)
        .map(|i| text_item(&format!("$e{i}"), &format!("message {i}")))
        .collect();
    let _ = state.on_diff(ListDiff::Reset(items));
    let generation = state.list.generation();
    for index in 0..40 {
        let _ = state.update(Message::Timeline(virtual_list::Message::Measured {
            generation,
            index,
            height: 100.0,
        }));
    }
    let _ = state.list.scroll_to(20);
    let before = state.list.offset();
    assert_eq!(state.list.anchor(), Anchor::Free);

    state.set_prefs(DisplayPrefs {
        layout: MessageLayout::Bubble,
        ..DisplayPrefs::default()
    });
    assert!(
        state.layout_anchor.is_some(),
        "the reading position is kept"
    );

    let generation = state.list.generation();
    for index in 15..30 {
        let _ = state.update(Message::Timeline(virtual_list::Message::Measured {
            generation,
            index,
            height: 60.0,
        }));
    }
    assert_eq!(state.list.anchor(), Anchor::Free);
    let (row, inset) = state.list.top_anchor();
    assert_eq!(row, 20);
    assert!(inset.abs() < 1.0, "inset {inset}");
    assert!(
        state.list.offset() < before,
        "offset followed the shorter rows"
    );
}

/// The scrollable reports its old offset clamped to the shorter content after a layout change;
/// that report must not pin the timeline to the bottom.
#[test]
fn layout_change_ignores_the_old_offset_clamped_to_the_bottom() {
    use crate::display_prefs::MessageLayout;

    let mut sim: iced_test::Simulator<'_, iced::widget::scrollable::Viewport> =
        iced_test::simulator(
            iced::widget::scrollable(
                iced::widget::column![iced::widget::space().height(2000.0)]
                    .width(iced::Length::Fill),
            )
            .width(iced::Length::Fill)
            .height(400.0)
            .on_scroll(|viewport| viewport),
        );
    sim.point_at(iced::Point::new(50.0, 50.0));
    let _ = sim.simulate([iced::Event::Mouse(iced::mouse::Event::WheelScrolled {
        delta: iced::mouse::ScrollDelta::Lines { x: 0.0, y: -100.0 },
    })]);
    let viewport = sim
        .into_messages()
        .last()
        .expect("the scroll reports its viewport");
    let offset = viewport.absolute_offset().y;
    let max = (viewport.content_bounds().height - viewport.bounds().height).max(0.0);
    assert!(
        (offset - max).abs() < 1.0,
        "the dummy scrollable is at the bottom"
    );

    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let items: Vec<TimelineItem> = (0..40)
        .map(|i| text_item(&format!("$e{i}"), &format!("message {i}")))
        .collect();
    let _ = state.on_diff(ListDiff::Reset(items));
    let generation = state.list.generation();
    for index in 0..40 {
        let _ = state.update(Message::Timeline(virtual_list::Message::Measured {
            generation,
            index,
            height: 100.0,
        }));
    }
    let _ = state.list.scroll_to(20);
    state.set_prefs(DisplayPrefs {
        layout: MessageLayout::Bubble,
        ..DisplayPrefs::default()
    });

    let _ = state.update(Message::Timeline(virtual_list::Message::Scrolled(viewport)));

    assert_eq!(state.list.anchor(), Anchor::Free);
    assert_eq!(state.list.offset(), 2000.0);
    assert!(state.layout_anchor.is_some(), "the stale clamp is ignored");
}
