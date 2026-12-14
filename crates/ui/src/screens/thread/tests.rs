use super::*;
use crate::screens::{call, extras};
use lattice_core::api::timeline::{
    FileInfo, MessageContent, MessageKind, TimelineContent, TimelineItemId,
};
use lattice_core::api::{Area, ErrorKind, MxcUri, UserId};

fn thread_room() -> RoomId {
    RoomId::from("!design:lattice.test")
}

fn root(id: &str) -> EventId {
    EventId::from(id)
}

/// A reply of the thread, with the event ID `id`.
fn reply(id: &str) -> TimelineItem {
    TimelineItem {
        id: TimelineItemId(id.to_owned()),
        kind: TimelineItemKind::Event(Box::new(EventItem {
            key: EventKey::Remote(EventId::from(id)),
            sender: UserId::from("@alice:lattice.test"),
            sender_name: Some("Alice".to_owned()),
            sender_avatar: None,
            timestamp_ms: 0,
            is_own: false,
            content: TimelineContent::Message(MessageContent {
                mentions_room: false,
                body: "Hello".to_owned(),
                formatted_html: None,
                kind: MessageKind::Text,
            }),
            reactions: Vec::new(),
            read_by: Vec::new(),
            send_state: None,
            edited: false,
            in_reply_to: None,
            thread_root: Some(root("$root")),
            thread_summary: None,
            shield: None,
            can_edit: false,
            can_reply: true,
            redaction_pending: false,
            redaction: None,
        })),
    }
}

/// The request of the thread pagination in the outbox. Takes the outbox.
fn paginate_request(state: &mut State) -> RequestId {
    state
        .take_outbox()
        .into_iter()
        .find_map(|command| match command {
            Command::Timeline(TimelineCmd::PaginateThread { request, .. }) => Some(request),
            _ => None,
        })
        .expect("a thread pagination request")
}

fn paginate_count(outbox: &[Command]) -> usize {
    outbox
        .iter()
        .filter(|command| {
            matches!(
                command,
                Command::Timeline(TimelineCmd::PaginateThread { .. })
            )
        })
        .count()
}

#[test]
fn open_queues_paginate_once() {
    let mut state = State::default();
    state.open(thread_room(), root("$root"));
    let outbox = state.take_outbox();
    assert_eq!(paginate_count(&outbox), 1, "{outbox:?}");
    assert!(
        outbox.iter().any(|command| matches!(
            command,
            Command::Timeline(TimelineCmd::PaginateThread { num_events, .. })
                if *num_events == PAGE_SIZE
        )),
        "{outbox:?}"
    );
}

#[test]
fn open_same_thread_twice_is_noop() {
    let mut state = State::default();
    state.open(thread_room(), root("$root"));
    state.take_outbox();
    state.open(thread_room(), root("$root"));
    assert!(state.take_outbox().is_empty());
    assert_eq!(
        state
            .key()
            .map(|(room, root)| (room.as_str(), root.as_str())),
        Some(("!design:lattice.test", "$root"))
    );
}

#[test]
fn open_other_thread_resets() {
    let mut state = State::default();
    state.open(thread_room(), root("$first"));
    state.take_outbox();
    let _ = state.on_diff(ListDiff::Reset(vec![reply("$r1")]));
    state.open(thread_room(), root("$second"));
    assert!(state.list.items().is_empty());
    let outbox = state.take_outbox();
    assert_eq!(paginate_count(&outbox), 1, "{outbox:?}");
    assert!(
        outbox.iter().any(|command| matches!(
            command,
            Command::Timeline(TimelineCmd::PaginateThread { root, .. })
                if root.as_str() == "$second"
        )),
        "{outbox:?}"
    );
    assert_eq!(state.key().map(|(_, root)| root.as_str()), Some("$second"));
}

#[test]
fn diff_fills_list_when_open() {
    let mut state = State::default();
    state.open(thread_room(), root("$root"));
    state.take_outbox();
    let _ = state.on_diff(ListDiff::Reset(vec![reply("$r1"), reply("$r2")]));
    assert_eq!(state.list.items().len(), 2);
}

#[test]
fn diff_ignored_when_closed() {
    let mut state = State::default();
    let _ = state.on_diff(ListDiff::Reset(vec![reply("$r1")]));
    assert!(state.list.items().is_empty());
    assert!(state.take_outbox().is_empty());
}

#[test]
fn paginated_answer_clears_request() {
    let mut state = State::default();
    state.open(thread_room(), root("$root"));
    let request = paginate_request(&mut state);
    let _ = state.on_event(&Event::Timeline(TimelineEvt::Paginated {
        request,
        room: thread_room(),
        hit_start: false,
    }));
    assert!(state.paginate.is_none());
    assert!(!state.failed);
    assert!(state.key().is_some());
}

#[test]
fn error_answer_sets_failed() {
    let mut state = State::default();
    state.open(thread_room(), root("$root"));
    let request = paginate_request(&mut state);
    let _ = state.on_event(&Event::Error {
        area: Area::Timeline,
        request: Some(request),
        kind: ErrorKind::Network,
    });
    assert!(state.paginate.is_none());
    assert!(state.failed);
}

#[test]
fn close_queues_intent() {
    let mut state = State::default();
    state.open(thread_room(), root("$root"));
    state.take_outbox();
    let _ = state.update(Message::Close);
    assert_eq!(state.take_intents(), vec![Intent::Close]);
}

#[test]
fn close_resets_state() {
    let mut state = State::default();
    state.open(thread_room(), root("$root"));
    let _ = state.on_diff(ListDiff::Reset(vec![reply("$r1")]));
    state.close();
    assert!(state.key().is_none());
    assert!(state.room.is_none());
    assert!(state.root.is_none());
    assert!(state.list.items().is_empty());
    assert!(state.paginate.is_none());
    assert!(!state.failed);
    let _ = state.on_diff(ListDiff::Reset(vec![reply("$r2")]));
    assert!(state.list.items().is_empty());
}

#[test]
fn remap_routes_tile_messages_to_thread() {
    let id = TimelineItemId("$r1".to_owned());
    let mapped = remap(app::Message::Room(room::Message::Tile(
        tiles::Message::ToggleGroup(id),
    )));
    assert!(
        matches!(
            mapped,
            app::Message::Thread(Message::Tile(tiles::Message::ToggleGroup(_)))
        ),
        "{mapped:?}"
    );
    let close = remap(app::Message::Thread(Message::Close));
    assert!(
        matches!(close, app::Message::Thread(Message::Close)),
        "{close:?}"
    );
}

/// A file reply of the thread with the event ID `id`, named `filename`.
fn file_reply(id: &str, filename: &str) -> TimelineItem {
    let mut row = reply(id);
    if let TimelineItemKind::Event(event) = &mut row.kind {
        event.content = TimelineContent::Message(MessageContent {
            mentions_room: false,
            body: filename.to_owned(),
            formatted_html: None,
            kind: MessageKind::File(FileInfo {
                source: MediaRef {
                    uri: MxcUri::from("mxc://example.org/notes"),
                    source_json: "{}".to_owned(),
                },
                filename: Some(filename.to_owned()),
                size: None,
                mimetype: None,
            }),
        });
    }
    row
}

/// A picture reply of `id`, from alice, with a declared size of 640 by 480.
fn image_reply(id: &str) -> TimelineItem {
    let mut row = reply(id);
    if let TimelineItemKind::Event(event) = &mut row.kind {
        event.content = TimelineContent::Message(MessageContent {
            mentions_room: false,
            body: "photo.png".to_owned(),
            formatted_html: None,
            kind: MessageKind::Image(lattice_core::api::timeline::ImageInfo {
                source: MediaRef {
                    uri: MxcUri::from("mxc://example.org/photo"),
                    source_json: "{}".to_owned(),
                },
                thumbnail: None,
                width: Some(640),
                height: Some(480),
                blurhash: None,
                mimetype: None,
            }),
        });
    }
    row
}

#[test]
fn thread_image_click_queues_open_image() {
    let mut state = State::default();
    state.open(thread_room(), root("$root"));
    state.take_outbox();
    let _ = state.on_diff(ListDiff::Reset(vec![image_reply("$photo")]));
    let _ = state.update(Message::Tile(tiles::Message::OpenImage(EventKey::Remote(
        EventId::from("$photo"),
    ))));
    let intents = state.take_intents();
    assert!(
        intents.iter().any(|intent| matches!(
            intent,
            Intent::OpenImage(picture)
                if picture.source.uri.as_str() == "mxc://example.org/photo"
                    && picture.name == "photo.png"
                    && picture.declared == Some((640, 480))
        )),
        "{intents:?}"
    );
}

#[test]
fn reply_quote_click_asks_for_a_jump() {
    let mut state = State::default();
    state.open(thread_room(), root("$root"));
    state.take_outbox();
    let _ = state.update(Message::Tile(tiles::Message::Decoration(
        tiles::decorations::Message::JumpTo(EventId::from("$quoted")),
    )));
    assert_eq!(
        state.take_intents(),
        vec![Intent::JumpTo(EventId::from("$quoted"))]
    );
}

#[test]
fn thread_day_separator_offers_the_jump_menu() {
    let mut state = State::default();
    state.open(thread_room(), root("$root"));
    state.take_outbox();
    let _ = state.update(Message::Tile(tiles::Message::DayMenu(Some(86_400_000))));
    assert_eq!(state.tiles.day_menu(), Some(86_400_000));
}

#[test]
fn thread_jump_choice_asks_the_app_for_the_room_jump() {
    let mut state = State::default();
    state.open(thread_room(), root("$root"));
    state.take_outbox();
    let _ = state.update(Message::Tile(tiles::Message::DayMenu(Some(86_400_000))));
    let _ = state.update(Message::Tile(tiles::Message::Jump(
        room::jump::Choice::Beginning,
    )));
    assert_eq!(state.tiles.day_menu(), None, "the menu closes on a choice");
    assert_eq!(
        state.take_intents(),
        vec![Intent::JumpByChoice(room::jump::Choice::Beginning)]
    );
}

#[test]
fn thread_download_queues_save_media() {
    let mut state = State::default();
    state.open(thread_room(), root("$root"));
    state.take_outbox();
    let _ = state.on_diff(ListDiff::Reset(vec![file_reply("$file", "notes.pdf")]));
    let _ = state.update(Message::Tile(tiles::Message::Download(EventKey::Remote(
        EventId::from("$file"),
    ))));
    let intents = state.take_intents();
    assert!(
        intents.iter().any(|intent| matches!(
            intent,
            Intent::SaveMedia { source, name }
                if source.uri.as_str() == "mxc://example.org/notes" && name == "notes.pdf"
        )),
        "{intents:?}"
    );
}

#[test]
fn paginated_empty_thread_shows_empty_state() {
    let mut state = State::default();
    state.open(thread_room(), root("$root"));
    let request = paginate_request(&mut state);
    let _ = state.on_event(&Event::Timeline(TimelineEvt::Paginated {
        request,
        room: thread_room(),
        hit_start: true,
    }));
    assert!(state.list.items().is_empty());
    assert_eq!(state.empty_notice().as_deref(), Some("No replies yet."));
}

/// The target of a tile action on the reply `id` of the thread room.
fn reply_target(id: &str) -> room::actions::Target {
    room::actions::Target {
        room: thread_room(),
        key: EventKey::Remote(EventId::from(id)),
    }
}

#[test]
fn reply_actions_queue_intents_carrying_the_root() {
    let mut state = State::default();
    state.open(thread_room(), root("$root"));
    state.take_outbox();
    let _ = state.update(Message::Action(room::actions::Message::Forward(
        reply_target("$r1"),
    )));
    let _ = state.update(Message::Action(room::actions::Message::ViewSource(
        reply_target("$r1"),
    )));
    let _ = state.update(Message::Action(room::actions::Message::Report {
        target: reply_target("$r1"),
        sender: UserId::from("@alice:lattice.test"),
    }));
    let message = MessageRef {
        room: thread_room(),
        event: EventId::from("$r1"),
        thread: Some(root("$root")),
    };
    assert_eq!(
        state.take_intents(),
        vec![
            Intent::Forward(message.clone()),
            Intent::ViewSource(message.clone()),
            Intent::Report {
                message,
                sender: UserId::from("@alice:lattice.test"),
            },
        ]
    );
}

#[test]
fn edited_marker_in_thread_queues_edit_history_with_the_root() {
    let mut state = State::default();
    state.open(thread_room(), root("$root"));
    state.take_outbox();
    let _ = state.update(Message::Tile(tiles::Message::Decoration(
        tiles::decorations::Message::EditHistory(EventId::from("$r1")),
    )));
    assert_eq!(
        state.take_intents(),
        vec![Intent::EditHistory(MessageRef {
            room: thread_room(),
            event: EventId::from("$r1"),
            thread: Some(root("$root")),
        })]
    );
}

/// The power levels of `room` for a user at `own_level`, redacting from `redact`.
fn permissions_event(request: RequestId, own_level: i64, redact: i64) -> Event {
    Event::Rooms(RoomsEvt::Permissions {
        request,
        permissions: lattice_core::api::rooms::Permissions {
            room: thread_room(),
            defaults: lattice_core::api::rooms::PowerDefaults {
                users_default: 0,
                events_default: 0,
                state_default: 50,
                ban: 50,
                kick: 50,
                invite: 0,
                redact,
            },
            events: Vec::new(),
            users: Vec::new(),
            own_level,
        },
    })
}

#[test]
fn opening_a_thread_asks_for_our_power_levels_and_applies_them() {
    let mut state = State::default();
    state.open(thread_room(), root("$root"));
    let request = state
        .take_outbox()
        .into_iter()
        .find_map(|command| match command {
            Command::Rooms(RoomsCmd::GetPermissions { request, .. }) => Some(request),
            _ => None,
        })
        .expect("a GetPermissions command");
    assert!(
        !state.actions.can_redact(),
        "no moderation before the answer"
    );
    let _ = state.on_event(&permissions_event(request, 50, 50));
    assert!(
        state.actions.can_redact(),
        "a moderator may remove others' replies"
    );
    // A newer open of the thread asks again; a plain member gets no Remove on others.
    state.open(thread_room(), root("$second"));
    let request = state
        .take_outbox()
        .into_iter()
        .find_map(|command| match command {
            Command::Rooms(RoomsCmd::GetPermissions { request, .. }) => Some(request),
            _ => None,
        })
        .expect("a GetPermissions command");
    let _ = state.on_event(&permissions_event(request, 0, 50));
    assert!(!state.actions.can_redact());
}

#[test]
fn remove_on_a_reply_asks_first_then_redacts_it() {
    let mut state = State::default();
    state.open(thread_room(), root("$root"));
    state.take_outbox();
    let _ = state.update(Message::Action(room::actions::Message::AskRemove(
        reply_target("$r1"),
    )));
    assert!(state.actions.overlay().is_some(), "the confirmation opens");
    assert!(
        state.take_outbox().is_empty(),
        "nothing is removed before the confirmation"
    );
    let _ = state.update(Message::Action(room::actions::Message::ConfirmRemove));
    let redacted: Vec<EventKey> = state
        .take_outbox()
        .into_iter()
        .filter_map(|command| match command {
            Command::Timeline(TimelineCmd::Redact { key, .. }) => Some(key),
            _ => None,
        })
        .collect();
    assert_eq!(redacted, vec![EventKey::Remote(EventId::from("$r1"))]);
    assert!(state.actions.overlay().is_none(), "the confirmation closes");
}

#[test]
fn reopened_thread_carries_its_own_root() {
    let mut state = State::default();
    state.open(thread_room(), root("$root"));
    let _ = state.update(Message::Action(room::actions::Message::OpenMenu {
        target: reply_target("$r1"),
        at: iced::Point::new(1.0, 2.0),
    }));
    state.close();
    state.open(thread_room(), root("$second"));
    let _ = state.update(Message::Action(room::actions::Message::Forward(
        reply_target("$r2"),
    )));
    let intents = state.take_intents();
    assert_eq!(
        intents,
        vec![Intent::Forward(MessageRef {
            room: thread_room(),
            event: EventId::from("$r2"),
            thread: Some(root("$second")),
        })]
    );
}

#[test]
fn event_finds_loaded_reply() {
    let mut state = State::default();
    state.open(thread_room(), root("$root"));
    state.take_outbox();
    let _ = state.on_diff(ListDiff::Reset(vec![reply("$r1")]));
    assert!(
        state
            .event(&EventKey::Remote(EventId::from("$r1")))
            .is_some()
    );
    assert!(
        state
            .event(&EventKey::Remote(EventId::from("$missing")))
            .is_none()
    );
}

/// Display preferences with only the read receipts switch set.
fn receipts(send_read_receipts: bool) -> DisplayPrefs {
    DisplayPrefs {
        send_read_receipts,
        ..DisplayPrefs::default()
    }
}

/// The read marks in the outbox, as (root, event, private). Takes nothing from the outbox.
fn read_marks(outbox: &[Command]) -> Vec<(EventId, EventId, bool)> {
    outbox
        .iter()
        .filter_map(|command| match command {
            Command::Timeline(TimelineCmd::MarkThreadRead {
                root,
                event,
                private,
                ..
            }) => Some((root.clone(), event.clone(), *private)),
            _ => None,
        })
        .collect()
}

#[test]
fn thread_marks_newest_remote_reply_read() {
    let mut state = State::default();
    state.set_prefs(receipts(true));
    state.open(thread_room(), root("$root"));
    state.take_outbox();

    let _ = state.on_diff(ListDiff::Reset(vec![reply("$r1"), reply("$r2")]));

    assert_eq!(
        read_marks(&state.take_outbox()),
        vec![(root("$root"), root("$r2"), false)]
    );
}

#[test]
fn thread_mark_read_private_when_receipts_off() {
    let mut state = State::default();
    state.set_prefs(receipts(false));
    state.open(thread_room(), root("$root"));
    state.take_outbox();

    let _ = state.on_diff(ListDiff::Reset(vec![reply("$r1")]));

    assert_eq!(
        read_marks(&state.take_outbox()),
        vec![(root("$root"), root("$r1"), true)]
    );
}

#[test]
fn thread_mark_read_skips_local_echo() {
    let mut state = State::default();
    state.set_prefs(receipts(true));
    state.open(thread_room(), root("$root"));
    state.take_outbox();
    let mut echo = reply("$local");
    if let TimelineItemKind::Event(event) = &mut echo.kind {
        event.key = EventKey::Local("txn-1".to_owned());
    }

    let _ = state.on_diff(ListDiff::Reset(vec![reply("$r1"), echo]));

    assert_eq!(
        read_marks(&state.take_outbox()),
        vec![(root("$root"), root("$r1"), false)]
    );
}

#[test]
fn thread_mark_read_skips_root() {
    let mut state = State::default();
    state.set_prefs(receipts(true));
    state.open(thread_room(), root("$root"));
    state.take_outbox();

    let _ = state.on_diff(ListDiff::Reset(vec![reply("$root")]));
    assert!(read_marks(&state.take_outbox()).is_empty());

    let _ = state.on_diff(ListDiff::Append(vec![reply("$r1")]));
    assert_eq!(
        read_marks(&state.take_outbox()),
        vec![(root("$root"), root("$r1"), false)]
    );
}

#[test]
fn thread_mark_read_not_repeated_for_same_event() {
    let mut state = State::default();
    state.set_prefs(receipts(true));
    state.open(thread_room(), root("$root"));
    state.take_outbox();
    let _ = state.on_diff(ListDiff::Reset(vec![reply("$r1")]));
    state.take_outbox();

    let _ = state.on_diff(ListDiff::Append(Vec::new()));
    assert!(read_marks(&state.take_outbox()).is_empty());

    let _ = state.on_diff(ListDiff::Append(vec![reply("$r2")]));
    assert_eq!(
        read_marks(&state.take_outbox()),
        vec![(root("$root"), root("$r2"), false)]
    );
}

#[test]
fn remap_routes_tile_actions_to_thread() {
    let mapped = remap(app::Message::Room(room::Message::Action(
        room::actions::Message::Forward(reply_target("$r1")),
    )));
    assert!(
        matches!(
            mapped,
            app::Message::Thread(Message::Action(room::actions::Message::Forward(_)))
        ),
        "{mapped:?}"
    );
}

/// The image packs listing in `outbox`, if any.
fn packs_listing(outbox: &[Command]) -> Option<RequestId> {
    outbox.iter().find_map(|command| match command {
        Command::Timeline(TimelineCmd::GetImagePacks { request, .. }) => Some(*request),
        _ => None,
    })
}

/// The toggles of a reaction on the reply `$r1` in `outbox`: the reaction keys, in order.
fn toggled_on_r1(outbox: &[Command]) -> Vec<String> {
    outbox
        .iter()
        .filter_map(|command| match command {
            Command::Timeline(TimelineCmd::ToggleReaction {
                room,
                key,
                reaction,
                ..
            }) if *room == thread_room() && *key == EventKey::Remote(root("$r1")) => {
                Some(reaction.clone())
            }
            _ => None,
        })
        .collect()
}

/// The thread `$root` open with its reply `$r1`, and the reaction picker opened on `$r1`
/// from its React button. Returns the request of its packs listing.
fn open_thread_picker(state: &mut State) -> RequestId {
    state.open(thread_room(), root("$root"));
    let _ = state.on_diff(ListDiff::Reset(vec![reply("$r1")]));
    let _ = state.take_outbox();
    let _ = state.update(Message::Action(room::actions::Message::ReactMore(
        reply_target("$r1"),
    )));
    packs_listing(&state.take_outbox()).expect("a packs listing")
}

#[test]
fn react_more_on_a_reply_opens_its_picker() {
    let mut state = State::default();
    let _ = open_thread_picker(&mut state);
    assert_eq!(
        state.reaction_picker.as_ref().map(|(target, _)| target),
        Some(&reply_target("$r1"))
    );
}

#[test]
fn picking_glyph_in_thread_toggles_the_reply_reaction() {
    let mut state = State::default();
    let _ = open_thread_picker(&mut state);
    let (emoji, glyph) = emoji_picker::data::lookup("👍").expect("the thumbs up");
    let cell = emoji_picker::Cell { emoji, glyph };
    let _ = state.update(Message::ReactionPicker(emoji_picker::Message::Pick(cell)));
    assert_eq!(toggled_on_r1(&state.take_outbox()), [glyph.to_owned()]);
    assert!(state.reaction_picker.is_none());
}

#[test]
fn react_more_again_closes_the_thread_picker() {
    let mut state = State::default();
    let _ = open_thread_picker(&mut state);
    let _ = state.update(Message::Action(room::actions::Message::ReactMore(
        reply_target("$r1"),
    )));
    assert!(state.reaction_picker.is_none());
}

#[test]
fn packs_answer_reaches_the_thread_picker() {
    let mut state = State::default();
    let request = open_thread_picker(&mut state);
    let zorb = lattice_core::api::timeline::Emoticon {
        shortcode: "zorb".to_owned(),
        mxc: lattice_core::api::MxcUri::from("mxc://h/zorb"),
        body: None,
    };
    let _ = state.on_event(&Event::Timeline(TimelineEvt::ImagePacks {
        request,
        room: Some(thread_room()),
        packs: vec![ImagePack {
            id: "room/zorbs".to_owned(),
            name: "Zorbs".to_owned(),
            avatar: None,
            emoticons: vec![zorb],
        }],
    }));
    let packs = state
        .reaction_picker
        .as_ref()
        .map(|(_, picker)| picker.packs().len());
    assert_eq!(packs, Some(1));
    assert!(state.packs_request.is_none());
}

#[test]
fn reply_and_edit_actions_queue_thread_intents_with_the_key() {
    let mut state = State::default();
    state.open(thread_room(), root("$root"));
    let _ = state.take_outbox();
    state
        .actions
        .update(room::actions::Message::Edit(reply_target("$r1")));
    state
        .actions
        .update(room::actions::Message::Reply(reply_target("$r1")));
    assert_eq!(
        state.take_intents(),
        vec![
            Intent::Edit(EventKey::Remote(root("$r1"))),
            Intent::Reply(EventKey::Remote(root("$r1"))),
        ]
    );
}

/// Whether the hover bar of the reply `$r1` is in the thread view, with `popup` open over the
/// timeline panes. The reply itself must be in the view (checked), so an absent bar is not an
/// empty thread.
fn bar_in_thread_view(state: &State, popup: bool) -> bool {
    let ext = Extensions::default();
    let extras = extras::State::default();
    let call = call::State;
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    let mut sim = iced_test::simulator(state.view(&ext, &ctx, Column::new().into(), popup));
    assert!(sim.find("Hello").is_ok(), "the reply is in the view");
    // The React buttons of the bar are the quick reactions' glyphs.
    sim.find("👍").is_ok()
}

#[test]
fn open_popup_leaves_thread_replies_without_a_bar() {
    let mut state = State::default();
    state.open(thread_room(), root("$root"));
    let _ = state.take_outbox();
    let _ = state.on_diff(ListDiff::Reset(vec![reply("$r1")]));
    assert!(!bar_in_thread_view(&state, true));
}

#[test]
fn reply_with_its_picker_open_keeps_its_bar_under_a_popup() {
    let mut state = State::default();
    let _ = open_thread_picker(&mut state);
    assert!(bar_in_thread_view(&state, true));
}
