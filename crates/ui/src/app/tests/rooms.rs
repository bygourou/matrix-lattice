use super::*;

pub(super) fn room_summary(id: &str, membership: Membership) -> RoomSummary {
    RoomSummary {
        id: RoomId::from(id),
        name: "Design review".to_owned(),
        avatar: None,
        last_message: None,
        timestamp_ms: None,
        unread_count: 0,
        highlight_count: 0,
        marked_unread: false,
        topic: None,
        is_dm: false,
        is_encrypted: true,
        is_favourite: false,
        is_low_priority: false,
        is_space: false,
        member_count: 2,
        membership,
    }
}

/// A timeline item holding one message with the event ID `id`.
pub(super) fn message_item(id: &str) -> TimelineItem {
    use core_api::timeline::{
        EventItem, EventKey, MessageContent, MessageKind, TimelineContent, TimelineItemId,
        TimelineItemKind,
    };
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
            thread_root: None,
            thread_summary: None,
            shield: None,
            can_edit: false,
            can_reply: true,
            redaction_pending: false,
            redaction: None,
        })),
    }
}

pub(super) fn marks_read(commands: &[Command], room: &str) -> bool {
    commands.iter().any(|command| {
        matches!(
            command,
            Command::Timeline(TimelineCmd::MarkRead { room: marked, .. })
                if marked.as_str() == room
        )
    })
}

#[test]
fn timeline_diff_of_the_open_room_reaches_the_room() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let _ = sent(&mut endpoint);
    app.room
        .open(room_summary("!design:lattice.test", Membership::Joined));
    let _ = app.update(Message::TimelineDiff(
        RoomId::from("!design:lattice.test"),
        ListDiff::Reset(vec![message_item("$one")]),
    ));
    assert!(marks_read(&sent(&mut endpoint), "!design:lattice.test"));
}

#[test]
fn stale_timeline_diff_is_ignored_after_switching_rooms() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let _ = sent(&mut endpoint);
    app.room
        .open(room_summary("!old:lattice.test", Membership::Joined));
    app.room
        .open(room_summary("!new:lattice.test", Membership::Joined));
    let _ = app.update(Message::TimelineDiff(
        RoomId::from("!old:lattice.test"),
        ListDiff::Reset(vec![message_item("$old")]),
    ));
    assert!(
        !marks_read(&sent(&mut endpoint), "!old:lattice.test"),
        "the diff of the old room is dropped"
    );

    let _ = app.update(Message::TimelineDiff(
        RoomId::from("!new:lattice.test"),
        ListDiff::Reset(vec![message_item("$new")]),
    ));
    assert!(
        marks_read(&sent(&mut endpoint), "!new:lattice.test"),
        "the diff of the open room is applied"
    );
}

#[test]
fn right_panel_keeps_the_summary_of_a_room_that_left_the_list() {
    let mut app = App::new(None);
    let summary = room_summary("!design:lattice.test", Membership::Joined);
    app.room.open(summary.clone());
    app.right_panel
        .set_room(Some(summary.id.clone()), Some(summary.clone()));
    // The room is not in the room list any more (a kick removed it): the panel keeps its summary.
    app.sync_right_panel();
    let kept = app.right_panel.summary().expect("the kept summary");
    assert_eq!(kept.name, "Design review");
    assert_eq!(kept.member_count, 2);
}

#[test]
fn logout_closes_the_open_room() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let request = restore_request(&mut endpoint);
    let _ = app.update(core_event(Event::Session(SessionEvt::Restored {
        request,
        account: account(),
    })));
    app.room
        .open(room_summary("!design:lattice.test", Membership::Joined));
    app.user_settings.open(None);
    let _ = app.update(core_event(Event::Session(SessionEvt::SoftLogout {
        request: None,
        account: account(),
        oidc: false,
    })));
    assert_eq!(app.screen, Screen::Auth);
    assert!(app.room.current().is_none());
    assert!(!app.user_settings.is_open());
}

#[test]
fn user_settings_do_not_replace_another_dialog() {
    let mut app = App::new(None);
    app.overlay = Some(Overlay::RoomSettings);
    let _ = app.update(Message::Shell(ShellMessage::OpenSettings));
    assert_eq!(app.overlay, Some(Overlay::RoomSettings));
    assert!(!app.user_settings.is_open());
}

#[test]
fn quick_switcher_choice_opens_the_room() {
    let mut app = App::new(None);
    app.screen = Screen::Shell;
    let _ = app.room_list.on_diff(ListDiff::Reset(vec![room_summary(
        "!design:lattice.test",
        Membership::Joined,
    )]));
    let _ = app.quick_switcher_outcome(SwitcherOutcome::OpenRoom(RoomId::from(
        "!design:lattice.test",
    )));
    let _ = app.flush();
    assert_eq!(
        app.room.current().map(RoomId::as_str),
        Some("!design:lattice.test")
    );
}

#[test]
fn new_room_intent_opens_the_create_room_dialog() {
    let mut app = App::new(None);
    app.screen = Screen::Shell;
    let _ = app.room_list_intent(screens::room_list::Intent::NewRoom);
    assert_eq!(app.overlay, Some(Overlay::CreateRoom));
    assert!(app.dialogs.create_room.is_open());
    let _ = app.update(Message::CloseOverlay);
    assert_eq!(app.overlay, None);
    assert!(!app.dialogs.create_room.is_open());
}

#[test]
fn explore_rooms_intent_opens_the_explore_dialog() {
    let mut app = App::new(None);
    app.screen = Screen::Shell;
    let _ = app.room_list_intent(screens::room_list::Intent::ExploreRooms);
    assert_eq!(app.overlay, Some(Overlay::ExploreRooms));
    assert!(app.dialogs.explore_rooms.is_open());
    let _ = app.update(Message::CloseOverlay);
    assert_eq!(app.overlay, None);
    assert!(!app.dialogs.explore_rooms.is_open());
}

#[test]
fn start_chat_intent_opens_the_start_dm_dialog() {
    let mut app = App::new(None);
    app.screen = Screen::Shell;
    let _ = app.room_list_intent(screens::room_list::Intent::StartChat);
    assert_eq!(app.overlay, Some(Overlay::StartDm));
    assert!(app.dialogs.start_dm.is_open());
    let _ = app.update(Message::CloseOverlay);
    assert_eq!(app.overlay, None);
    assert!(!app.dialogs.start_dm.is_open());
}

#[test]
fn created_room_closes_the_create_dialog_and_opens_the_room() {
    let mut app = App::new(None);
    app.screen = Screen::Shell;
    let _ = app.room_list.on_diff(ListDiff::Reset(vec![room_summary(
        "!new:lattice.test",
        Membership::Joined,
    )]));
    let _ = app.room_list_intent(screens::room_list::Intent::NewRoom);
    app.dialogs
        .create_room
        .update(screens::dialogs::create_room::Message::NameChanged(
            "Design review".to_owned(),
        ));
    app.dialogs
        .create_room
        .update(screens::dialogs::create_room::Message::Create);
    let request = app
        .dialogs
        .create_room
        .take_outbox()
        .into_iter()
        .find_map(|cmd| match cmd {
            Command::Rooms(RoomsCmd::CreateRoom { request, .. }) => Some(request),
            _ => None,
        })
        .expect("the dialog asked the room");
    let _ = app.update(core_event(Event::Rooms(RoomsEvt::RoomCreated {
        request,
        room: RoomId::from("!new:lattice.test"),
    })));
    assert_eq!(app.overlay, None);
    assert!(!app.dialogs.create_room.is_open());
    assert_eq!(
        app.room.current().map(RoomId::as_str),
        Some("!new:lattice.test")
    );
}

#[test]
fn direct_message_ready_closes_the_start_chat_dialog_and_opens_the_room() {
    let mut app = App::new(None);
    app.screen = Screen::Shell;
    let _ = app.room_list.on_diff(ListDiff::Reset(vec![room_summary(
        "!dm:lattice.test",
        Membership::Joined,
    )]));
    let _ = app.room_list_intent(screens::room_list::Intent::StartChat);
    let _ = app
        .dialogs
        .start_dm
        .update(screens::dialogs::start_dm::Message::Pick(UserId::from(
            "@ann:lattice.test",
        )));
    let _ = app
        .dialogs
        .start_dm
        .update(screens::dialogs::start_dm::Message::Go);
    let lookup = app
        .dialogs
        .start_dm
        .take_outbox()
        .into_iter()
        .find_map(|cmd| match cmd {
            Command::Rooms(RoomsCmd::GetUserProfile { request, .. }) => Some(request),
            _ => None,
        })
        .expect("the dialog looked the person up");
    app.dialogs
        .start_dm
        .on_event(&Event::Rooms(RoomsEvt::UserProfile {
            request: lookup,
            user: UserId::from("@ann:lattice.test"),
        }));
    let request = app
        .dialogs
        .start_dm
        .take_outbox()
        .into_iter()
        .find_map(|cmd| match cmd {
            Command::Rooms(RoomsCmd::CreateDm { request, .. }) => Some(request),
            _ => None,
        })
        .expect("the dialog asked the direct message");
    let _ = app.update(core_event(Event::Rooms(RoomsEvt::DmReady {
        request,
        room: RoomId::from("!dm:lattice.test"),
        existed: false,
    })));
    assert_eq!(app.overlay, None);
    assert!(!app.dialogs.start_dm.is_open());
    assert_eq!(
        app.room.current().map(RoomId::as_str),
        Some("!dm:lattice.test")
    );
}

#[test]
fn send_message_answer_opens_the_direct_message() {
    let mut app = App::new(None);
    app.screen = Screen::Shell;
    let _ = app.room_list.on_diff(ListDiff::Reset(vec![room_summary(
        "!dm:lattice.test",
        Membership::Joined,
    )]));
    let _ = app
        .right_panel
        .update(screens::right_panel::Message::StartDm(UserId::from(
            "@ann:lattice.test",
        )));
    let request = app
        .right_panel
        .take_outbox()
        .into_iter()
        .find_map(|cmd| match cmd {
            Command::Rooms(RoomsCmd::CreateDm { request, .. }) => Some(request),
            _ => None,
        })
        .expect("the panel asked the direct message");
    let _ = app.update(core_event(Event::Rooms(RoomsEvt::DmReady {
        request,
        room: RoomId::from("!dm:lattice.test"),
        existed: true,
    })));
    assert_eq!(
        app.room.current().map(RoomId::as_str),
        Some("!dm:lattice.test")
    );
}

#[test]
fn right_panel_invite_opens_the_invite_dialog() {
    let mut app = App::new(None);
    app.screen = Screen::Shell;
    let _ = app.right_panel_intent(screens::right_panel::Intent::Invite(RoomId::from(
        "!design:lattice.test",
    )));
    assert_eq!(app.overlay, Some(Overlay::StartDm));
    assert!(app.dialogs.start_dm.is_open());
    assert!(!app.dialogs.start_dm.busy());
}

/// The request of the first command of `sent` that `pick` accepts.
fn request_where(
    sent: Vec<Command>,
    pick: impl Fn(&Command) -> Option<RequestId>,
) -> Option<RequestId> {
    sent.iter().find_map(pick)
}

#[test]
fn leave_and_forget_forgets_the_room_once_it_is_left() {
    let (mut app, mut endpoint) = shell_with_core();
    let room = RoomId::from("!design:lattice.test");
    let _ = app.update(Message::RoomList(screens::room_list::Message::MenuAction(
        room.clone(),
        screens::room_list::RoomAction::Leave,
    )));
    let _ = app.update(Message::RoomList(
        screens::room_list::Message::ToggleLeaveForget(true),
    ));
    let _ = app.update(Message::RoomList(screens::room_list::Message::ConfirmLeave));
    let leave = request_where(sent(&mut endpoint), |cmd| match cmd {
        Command::Rooms(RoomsCmd::Leave { request, .. }) => Some(*request),
        _ => None,
    })
    .expect("the room was left");

    // Not forgotten before the leave is answered.
    assert!(
        !sent(&mut endpoint)
            .iter()
            .any(|cmd| matches!(cmd, Command::Rooms(RoomsCmd::Forget { .. })))
    );

    let _ = app.update(core_event(Event::Rooms(RoomsEvt::ActionDone {
        request: leave,
    })));
    let forget = request_where(sent(&mut endpoint), |cmd| match cmd {
        Command::Rooms(RoomsCmd::Forget {
            request,
            room: forgotten,
        }) => {
            assert_eq!(forgotten, &room);
            Some(*request)
        }
        _ => None,
    })
    .expect("the left room was forgotten");
    let _ = app.update(core_event(Event::Rooms(RoomsEvt::ActionDone {
        request: forget,
    })));
    assert!(app.leave_forgets.is_empty());
    assert!(app.forget_sends.is_empty());
}

#[test]
fn leave_and_forget_closes_the_open_room() {
    let (mut app, mut endpoint) = shell_with_core();
    let room = RoomId::from("!design:lattice.test");
    app.room
        .open(room_summary("!design:lattice.test", Membership::Joined));
    let _ = app.update(Message::RoomList(screens::room_list::Message::MenuAction(
        room.clone(),
        screens::room_list::RoomAction::Leave,
    )));
    let _ = app.update(Message::RoomList(
        screens::room_list::Message::ToggleLeaveForget(true),
    ));
    let _ = app.update(Message::RoomList(screens::room_list::Message::ConfirmLeave));
    let leave = request_where(sent(&mut endpoint), |cmd| match cmd {
        Command::Rooms(RoomsCmd::Leave { request, .. }) => Some(*request),
        _ => None,
    })
    .expect("the room was left");
    let _ = app.update(core_event(Event::Rooms(RoomsEvt::ActionDone {
        request: leave,
    })));
    let forget = request_where(sent(&mut endpoint), |cmd| match cmd {
        Command::Rooms(RoomsCmd::Forget { request, .. }) => Some(*request),
        _ => None,
    })
    .expect("the left room was forgotten");
    assert_eq!(
        app.room.current(),
        None,
        "closed once the leave is answered"
    );

    let _ = app.update(core_event(Event::Rooms(RoomsEvt::ActionDone {
        request: forget,
    })));
    assert_eq!(app.room.current(), None);
}

#[test]
fn leave_closes_the_open_room() {
    let (mut app, mut endpoint) = shell_with_core();
    let room = RoomId::from("!design:lattice.test");
    app.room
        .open(room_summary("!design:lattice.test", Membership::Joined));
    let _ = app.update(Message::RoomList(screens::room_list::Message::MenuAction(
        room.clone(),
        screens::room_list::RoomAction::Leave,
    )));
    let _ = app.update(Message::RoomList(screens::room_list::Message::ConfirmLeave));
    let leave = request_where(sent(&mut endpoint), |cmd| match cmd {
        Command::Rooms(RoomsCmd::Leave { request, .. }) => Some(*request),
        _ => None,
    })
    .expect("the room was left");
    assert_eq!(
        app.room.current(),
        Some(&room),
        "open until the leave is answered"
    );

    let _ = app.update(core_event(Event::Rooms(RoomsEvt::ActionDone {
        request: leave,
    })));
    assert_eq!(app.room.current(), None);
}

#[test]
fn a_leave_from_any_entry_point_closes_the_open_room() {
    // The composer's `/part`, the report dialog and a space leave all queue their leave through
    // `send_queued`, so the close does not depend on which one sent it.
    let (mut app, _endpoint) = shell_with_core();
    let room = RoomId::from("!design:lattice.test");
    app.room
        .open(room_summary("!design:lattice.test", Membership::Joined));
    let request = RequestId::next();
    app.send_queued(Command::Rooms(RoomsCmd::Leave {
        request,
        room: room.clone(),
    }));

    let _ = app.update(core_event(Event::Rooms(RoomsEvt::ActionDone { request })));
    assert_eq!(app.room.current(), None);
}

#[test]
fn leave_closes_the_open_room_when_the_row_leaves_the_list_first() {
    // Live, the sync drops the row of the left room before the leave is answered: the open room
    // must still close once the answer comes.
    let (mut app, mut endpoint) = shell_with_core();
    let room = RoomId::from("!design:lattice.test");
    app.room
        .open(room_summary("!design:lattice.test", Membership::Joined));
    let _ = app.update(Message::RoomList(screens::room_list::Message::MenuAction(
        room.clone(),
        screens::room_list::RoomAction::Leave,
    )));
    let _ = app.update(Message::RoomList(screens::room_list::Message::ConfirmLeave));
    let leave = request_where(sent(&mut endpoint), |cmd| match cmd {
        Command::Rooms(RoomsCmd::Leave { request, .. }) => Some(*request),
        _ => None,
    })
    .expect("the room was left");

    let _ = app.update(room_list_diff(ListDiff::Reset(Vec::new())));
    let _ = app.update(core_event(Event::Rooms(RoomsEvt::ActionDone {
        request: leave,
    })));
    assert_eq!(app.room.current(), None);
}

#[test]
fn leave_closes_the_open_room_when_its_row_leaves_before_any_answer() {
    // The row can leave the list before the leave is answered (or without any answer reaching the
    // view): the open room closes on the removal, the leave being pending.
    let (mut app, mut endpoint) = shell_with_core();
    let room = RoomId::from("!design:lattice.test");
    app.room
        .open(room_summary("!design:lattice.test", Membership::Joined));
    let _ = app.update(Message::RoomList(screens::room_list::Message::MenuAction(
        room.clone(),
        screens::room_list::RoomAction::Leave,
    )));
    let _ = app.update(Message::RoomList(screens::room_list::Message::ConfirmLeave));
    let _ = request_where(sent(&mut endpoint), |cmd| match cmd {
        Command::Rooms(RoomsCmd::Leave { request, .. }) => Some(*request),
        _ => None,
    })
    .expect("the room was left");

    let _ = app.update(room_list_diff(ListDiff::Reset(Vec::new())));
    assert_eq!(app.room.current(), None);
}

#[test]
fn a_failed_leave_keeps_the_open_room() {
    let (mut app, mut endpoint) = shell_with_core();
    let room = RoomId::from("!design:lattice.test");
    app.room
        .open(room_summary("!design:lattice.test", Membership::Joined));
    let _ = app.update(Message::RoomList(screens::room_list::Message::MenuAction(
        room.clone(),
        screens::room_list::RoomAction::Leave,
    )));
    let _ = app.update(Message::RoomList(screens::room_list::Message::ConfirmLeave));
    let leave = request_where(sent(&mut endpoint), |cmd| match cmd {
        Command::Rooms(RoomsCmd::Leave { request, .. }) => Some(*request),
        _ => None,
    })
    .expect("the room was left");

    let _ = app.update(core_event(Event::Error {
        area: core_api::Area::Rooms,
        request: Some(leave),
        kind: core_api::ErrorKind::Forbidden,
    }));
    assert_eq!(app.room.current(), Some(&room));
}

#[test]
fn a_failed_leave_forgets_nothing() {
    let (mut app, mut endpoint) = shell_with_core();
    let _ = app.update(Message::RoomList(screens::room_list::Message::MenuAction(
        RoomId::from("!design:lattice.test"),
        screens::room_list::RoomAction::Leave,
    )));
    let _ = app.update(Message::RoomList(
        screens::room_list::Message::ToggleLeaveForget(true),
    ));
    let _ = app.update(Message::RoomList(screens::room_list::Message::ConfirmLeave));
    let leave = request_where(sent(&mut endpoint), |cmd| match cmd {
        Command::Rooms(RoomsCmd::Leave { request, .. }) => Some(*request),
        _ => None,
    })
    .expect("the room was left");

    let _ = app.update(core_event(Event::Error {
        area: core_api::Area::Rooms,
        request: Some(leave),
        kind: core_api::ErrorKind::Forbidden,
    }));
    assert!(app.leave_forgets.is_empty());
    assert!(
        !sent(&mut endpoint)
            .iter()
            .any(|cmd| matches!(cmd, Command::Rooms(RoomsCmd::Forget { .. })))
    );
}

#[test]
fn invites_sent_close_the_invite_dialog_with_a_toast() {
    let mut app = App::new(None);
    app.screen = Screen::Shell;
    let _ = app.right_panel_intent(screens::right_panel::Intent::Invite(RoomId::from(
        "!design:lattice.test",
    )));
    let _ = app
        .dialogs
        .start_dm
        .update(screens::dialogs::start_dm::Message::QueryChanged(
            "ann".to_owned(),
        ));
    let generation = app.dialogs.start_dm.generation();
    let _ = app
        .dialogs
        .start_dm
        .update(screens::dialogs::start_dm::Message::SearchDue(generation));
    let search = app
        .dialogs
        .start_dm
        .take_outbox()
        .into_iter()
        .find_map(|cmd| match cmd {
            Command::Rooms(RoomsCmd::SearchUsers { request, .. }) => Some(request),
            _ => None,
        })
        .expect("the dialog searched the people");
    let _ = app.update(core_event(Event::Rooms(RoomsEvt::UserSearchResults {
        request: search,
        users: vec![UserHit {
            id: UserId::from("@ann:lattice.test"),
            display_name: Some("Ann".to_owned()),
            avatar: None,
        }],
    })));
    let _ = app
        .dialogs
        .start_dm
        .update(screens::dialogs::start_dm::Message::Pick(UserId::from(
            "@ann:lattice.test",
        )));
    let _ = app
        .dialogs
        .start_dm
        .update(screens::dialogs::start_dm::Message::Go);
    let lookup = app
        .dialogs
        .start_dm
        .take_outbox()
        .into_iter()
        .find_map(|cmd| match cmd {
            Command::Rooms(RoomsCmd::GetUserProfile { request, .. }) => Some(request),
            _ => None,
        })
        .expect("the dialog looked the person up");
    app.dialogs
        .start_dm
        .on_event(&Event::Rooms(RoomsEvt::UserProfile {
            request: lookup,
            user: UserId::from("@ann:lattice.test"),
        }));
    let invite = app
        .dialogs
        .start_dm
        .take_outbox()
        .into_iter()
        .find_map(|cmd| match cmd {
            Command::Rooms(RoomsCmd::InviteUser { request, room, .. }) => {
                assert_eq!(room, RoomId::from("!design:lattice.test"));
                Some(request)
            }
            _ => None,
        })
        .expect("the dialog invited the person");
    let _ = app.update(core_event(Event::Rooms(RoomsEvt::ActionDone {
        request: invite,
    })));
    assert_eq!(app.overlay, None);
    assert!(!app.dialogs.start_dm.is_open());
}

#[test]
fn right_panel_copy_user_id_confirms_with_a_toast() {
    // The clipboard write is an iced task, so only the toast is observable here.
    let mut app = App::new(None);
    app.screen = Screen::Shell;
    let toasts = app.next_toast_id;
    let _ = app.right_panel_intent(screens::right_panel::Intent::CopyUserId(UserId::from(
        "@bob:lattice.test",
    )));
    assert_eq!(app.next_toast_id, toasts + 1, "the copy is confirmed");
    assert_eq!(app.overlay, None, "copying a user ID opens no dialog");
}

#[test]
fn right_panel_verify_starts_the_verification_with_the_user() {
    let mut app = App::new(None);
    app.screen = Screen::Shell;
    let _ = app.right_panel_intent(screens::right_panel::Intent::Verify(UserId::from(
        "@bob:lattice.test",
    )));
    assert_eq!(app.overlay, Some(Overlay::Verification));
    let outbox = app.verification.take_outbox();
    assert!(
        matches!(
            outbox.as_slice(),
            [Command::Crypto(CryptoCmd::RequestVerification {
                user: Some(user),
                ..
            })] if *user == UserId::from("@bob:lattice.test")
        ),
        "{outbox:?}"
    );
}

#[test]
fn joined_room_closes_the_explore_dialog_and_opens_the_room() {
    let mut app = App::new(None);
    app.screen = Screen::Shell;
    let _ = app.room_list_intent(screens::room_list::Intent::ExploreRooms);
    let _ = app
        .dialogs
        .explore_rooms
        .update(screens::dialogs::explore_rooms::Message::Join(
            RoomId::from("!new:lattice.test"),
        ));
    let request = app
        .dialogs
        .explore_rooms
        .take_outbox()
        .into_iter()
        .find_map(|cmd| match cmd {
            Command::Rooms(RoomsCmd::JoinRoom { request, .. }) => Some(request),
            _ => None,
        })
        .expect("the dialog asked the join");
    let _ = app.room_list.on_diff(ListDiff::Reset(vec![room_summary(
        "!new:lattice.test",
        Membership::Joined,
    )]));
    let _ = app.update(core_event(Event::Rooms(RoomsEvt::Joined {
        request,
        room: RoomId::from("!new:lattice.test"),
    })));
    assert_eq!(app.overlay, None);
    assert!(!app.dialogs.explore_rooms.is_open());
    assert_eq!(
        app.room.current().map(RoomId::as_str),
        Some("!new:lattice.test")
    );
}

#[test]
fn ctrl_k_is_ignored_while_another_overlay_is_open() {
    let mut app = App::new(None);
    app.overlay = Some(Overlay::UserSettings);
    let _ = app.update(Message::OpenQuickSwitcher);
    assert_eq!(app.overlay, Some(Overlay::UserSettings));
    assert!(!app.dialogs.quick_switcher.is_open());
}

#[test]
fn verification_open_opens_the_dialog() {
    let mut app = App::new(None);
    let _ = app.verification_intent(screens::verification::Intent::Open);
    assert_eq!(app.overlay, Some(Overlay::Verification));
}

#[test]
fn verification_open_does_not_replace_user_settings() {
    let mut app = App::new(None);
    app.overlay = Some(Overlay::UserSettings);
    let _ = app.verification_intent(screens::verification::Intent::Open);
    assert_eq!(app.overlay, Some(Overlay::UserSettings));
}

#[test]
fn verification_close_closes_only_its_own_dialog() {
    let mut app = App::new(None);
    app.overlay = Some(Overlay::Verification);
    let _ = app.verification_intent(screens::verification::Intent::Close);
    assert_eq!(app.overlay, None);

    app.overlay = Some(Overlay::UserSettings);
    let _ = app.verification_intent(screens::verification::Intent::Close);
    assert_eq!(app.overlay, Some(Overlay::UserSettings));
}

/// A space of the rail, invited or joined.
fn rail_space(id: &str, invited: bool) -> core_api::rooms::SpaceSummary {
    core_api::rooms::SpaceSummary {
        id: RoomId::from(id),
        name: "Club".to_owned(),
        avatar: None,
        topic: None,
        parents: Vec::new(),
        children_count: 0,
        unread_count: 0,
        highlight_count: 0,
        order: None,
        invited,
    }
}

/// An app showing the invite screen of the space `!club:lattice.test`, which both lists hold.
fn app_on_a_space_invite() -> App {
    let mut app = App::new(None);
    app.screen = Screen::Shell;
    let mut invite = room_summary("!club:lattice.test", Membership::Invited);
    invite.is_space = true;
    let _ = app.room_list.on_diff(ListDiff::Reset(vec![invite.clone()]));
    let _ = app.update(Message::SpacesDiff(ListDiff::Reset(vec![rail_space(
        "!club:lattice.test",
        true,
    )])));
    app.room.open(invite);
    app
}

/// The room list no longer holds the space (it is joined or declined).
fn room_list_drops_the_space(app: &mut App) {
    let _ = app.room_list.on_diff(ListDiff::Reset(Vec::new()));
    app.refresh_open_room();
}

#[test]
fn accepted_space_invite_closes_the_invite_and_selects_the_space() {
    let mut app = app_on_a_space_invite();

    // The room list drops the joined space first: the spaces list still says invited, so wait.
    room_list_drops_the_space(&mut app);
    assert_eq!(
        app.room.current().map(RoomId::as_str),
        Some("!club:lattice.test")
    );

    let _ = app.update(Message::SpacesDiff(ListDiff::Reset(vec![rail_space(
        "!club:lattice.test",
        false,
    )])));
    assert!(app.room.current().is_none());
    assert_eq!(
        app.spaces.scope(),
        &core_api::rooms::SpaceScope::Space(RoomId::from("!club:lattice.test"))
    );
}

#[test]
fn accepted_space_invite_closes_when_the_spaces_list_came_first() {
    let mut app = app_on_a_space_invite();

    let _ = app.update(Message::SpacesDiff(ListDiff::Reset(vec![rail_space(
        "!club:lattice.test",
        false,
    )])));
    // The room list still holds it for now.
    assert!(app.room.current().is_some());
    room_list_drops_the_space(&mut app);

    assert!(app.room.current().is_none());
    assert_eq!(
        app.spaces.scope(),
        &core_api::rooms::SpaceScope::Space(RoomId::from("!club:lattice.test"))
    );
}

#[test]
fn declined_space_invite_closes_the_invite_and_keeps_the_home() {
    let mut app = app_on_a_space_invite();

    room_list_drops_the_space(&mut app);
    let _ = app.update(Message::SpacesDiff(ListDiff::Reset(Vec::new())));

    assert!(app.room.current().is_none());
    assert!(matches!(
        app.spaces.scope(),
        core_api::rooms::SpaceScope::Home { .. }
    ));
}

/// An app on the invite screen of the room `!dm:lattice.test`, which the room list holds.
fn app_on_a_room_invite() -> App {
    let mut app = App::new(None);
    app.screen = Screen::Shell;
    let invite = room_summary("!dm:lattice.test", Membership::Invited);
    let _ = app.room_list.on_diff(ListDiff::Reset(vec![invite.clone()]));
    app.room.open(invite);
    app
}

/// Clicks Decline or Accept in the open invite view and returns the request sent.
fn click_invite(app: &mut App, message: screens::room::InviteMessage) -> RequestId {
    let _ = app.room.update(screens::room::Message::Invite(message));
    app.room
        .take_outbox()
        .into_iter()
        .find_map(|command| match command {
            Command::Rooms(RoomsCmd::DeclineInvite { request, .. })
            | Command::Rooms(RoomsCmd::AcceptInvite { request, .. }) => Some(request),
            _ => None,
        })
        .expect("the answer is sent")
}

#[test]
fn declined_room_invite_closes_the_invite_once_the_decline_is_answered() {
    let mut app = app_on_a_room_invite();
    let request = click_invite(&mut app, screens::room::InviteMessage::Decline);
    let _ = app.update(core_event(Event::Rooms(RoomsEvt::ActionDone { request })));

    room_list_drops_the_space(&mut app);

    assert!(app.room.current().is_none());
}

#[test]
fn declined_room_invite_closes_when_the_list_diff_came_before_the_answer() {
    let mut app = app_on_a_room_invite();
    let request = click_invite(&mut app, screens::room::InviteMessage::Decline);

    room_list_drops_the_space(&mut app);
    assert!(app.room.current().is_some());
    let _ = app.update(core_event(Event::Rooms(RoomsEvt::ActionDone { request })));

    assert!(app.room.current().is_none());
}

/// The room list holds the room as joined.
fn room_list_joins_the_room(app: &mut App) {
    let joined = room_summary("!dm:lattice.test", Membership::Joined);
    let _ = app.update(room_list_diff(ListDiff::Reset(vec![joined])));
}

#[test]
fn accepted_room_invite_opens_the_joined_room_answer_first() {
    let mut app = app_on_a_room_invite();
    let request = click_invite(&mut app, screens::room::InviteMessage::Accept);

    let _ = app.update(core_event(Event::Rooms(RoomsEvt::ActionDone { request })));
    assert!(app.room.open_invite().is_some());
    room_list_joins_the_room(&mut app);

    assert_eq!(
        app.room.current().map(RoomId::as_str),
        Some("!dm:lattice.test")
    );
    assert!(app.room.open_invite().is_none());
}

#[test]
fn accepted_room_invite_opens_the_joined_room_list_diff_first() {
    let mut app = app_on_a_room_invite();
    let request = click_invite(&mut app, screens::room::InviteMessage::Accept);

    room_list_joins_the_room(&mut app);
    let _ = app.update(core_event(Event::Rooms(RoomsEvt::ActionDone { request })));

    assert_eq!(
        app.room.current().map(RoomId::as_str),
        Some("!dm:lattice.test")
    );
    assert!(app.room.open_invite().is_none());
}

#[test]
fn accepted_room_invite_stays_open_when_the_filter_drops_the_row() {
    let mut app = app_on_a_room_invite();
    let request = click_invite(&mut app, screens::room::InviteMessage::Accept);

    room_list_drops_the_space(&mut app);
    let _ = app.update(core_event(Event::Rooms(RoomsEvt::ActionDone { request })));

    assert!(app.room.current().is_some());
}

#[test]
fn room_invite_stays_open_when_the_scope_filters_it_out() {
    let mut app = app_on_a_room_invite();

    // The scope changed: the filtered room list no longer holds the invite, nobody answered it.
    room_list_drops_the_space(&mut app);

    assert_eq!(
        app.room.current().map(RoomId::as_str),
        Some("!dm:lattice.test")
    );
}

#[test]
fn quick_switcher_choice_of_a_joined_space_selects_the_space() {
    let mut app = App::new(None);
    app.screen = Screen::Shell;
    let _ = app.update(Message::SpacesDiff(ListDiff::Reset(vec![rail_space(
        "!club:lattice.test",
        false,
    )])));
    let _ = app.quick_switcher_outcome(SwitcherOutcome::OpenRoom(RoomId::from(
        "!club:lattice.test",
    )));
    assert_eq!(
        app.spaces.scope(),
        &core_api::rooms::SpaceScope::Space(RoomId::from("!club:lattice.test"))
    );
}

#[test]
fn quick_switcher_choice_of_an_invited_space_opens_its_invite() {
    let mut app = App::new(None);
    app.screen = Screen::Shell;
    let mut invite = room_summary("!club:lattice.test", Membership::Invited);
    invite.is_space = true;
    let _ = app.room_list.on_diff(ListDiff::Reset(vec![invite]));
    let _ = app.update(Message::SpacesDiff(ListDiff::Reset(vec![rail_space(
        "!club:lattice.test",
        true,
    )])));
    let _ = app.quick_switcher_outcome(SwitcherOutcome::OpenRoom(RoomId::from(
        "!club:lattice.test",
    )));
    let _ = app.flush();
    assert_eq!(
        app.room.open_invite().map(RoomId::as_str),
        Some("!club:lattice.test")
    );
}

/// The Translate mod on, a room open with one message, and its translation shown.
fn app_with_translation() -> (App, core_api::CoreEndpoint) {
    use core_api::extras::{TranslateAddress, TranslateEvt, TranslateText};
    use screens::extras::mods::translate::Message as Translate;

    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    app.screen = Screen::Shell;
    app.room
        .open(room_summary("!design:lattice.test", Membership::Joined));
    let _ = app.update(core_event(Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: vec![FeatureId::Translate],
    })));
    let room = RoomId::from("!design:lattice.test");
    let _ = app.update(Message::TimelineDiff(
        room.clone(),
        ListDiff::Reset(vec![message_item("$one")]),
    ));
    let _ = sent(&mut endpoint);
    let text = TranslateText("Hello".to_owned());
    let click = Translate::Translate(room, EventId::from("$one"), text);
    let _ = app.update(Message::Extras(click.into()));
    let request = translations(&mut endpoint);
    let answer = TranslateEvt::Translation {
        request: request[0],
        text: TranslateText("Bonjour".to_owned()),
        source: None,
        host: TranslateAddress("translate.example.org".to_owned()),
    };
    let _ = app.update(core_event(answer.into()));
    (app, endpoint)
}

/// The requests of the translations sent.
fn translations(endpoint: &mut core_api::CoreEndpoint) -> Vec<RequestId> {
    use core_api::extras::{ModCmd, TranslateCmd};
    sent(endpoint)
        .into_iter()
        .filter_map(|command| match command {
            Command::Extras(ExtrasCmd::Mod(ModCmd::Translate(TranslateCmd::Translate {
                request,
                ..
            }))) => Some(request),
            _ => None,
        })
        .collect()
}

#[test]
fn an_edited_message_loses_its_translation() {
    let (mut app, _endpoint) = app_with_translation();
    let (room, event) = (RoomId::from("!design:lattice.test"), EventId::from("$one"));
    assert!(app.extras.mods().translate.is_shown(&room, &event));
    let mut edited = message_item("$one");
    if let core_api::timeline::TimelineItemKind::Event(event) = &mut edited.kind
        && let TimelineContent::Message(message) = &mut event.content
    {
        message.body = "Goodbye".to_owned();
    }
    let _ = app.update(Message::TimelineDiff(
        room.clone(),
        ListDiff::Set {
            index: 0,
            value: edited,
        },
    ));
    assert!(!app.extras.mods().translate.is_shown(&room, &event));
}

#[test]
fn a_translated_draft_replaces_the_one_it_is_of_only() {
    use core_api::extras::TranslateText;
    let (mut app, _endpoint) = app_with_translation();
    super::composer::type_into_room(&mut app, "Bonjour");
    let replace = |room: &str, old: &str, new: &str| screens::extras::Intent::ReplaceDraft {
        room: RoomId::from(room),
        thread: None,
        old: TranslateText(old.to_owned()),
        new: TranslateText(new.to_owned()),
    };
    let _ = app.extras_intent(replace("!other:lattice.test", "Bonjour", "No"));
    let _ = app.extras_intent(replace("!design:lattice.test", "Bonsoir", "No"));
    assert_eq!(app.composer.text().trim_end(), "Bonjour");
    let old = app.composer.text();
    let _ = app.extras_intent(replace("!design:lattice.test", &old, "Hello"));
    assert_eq!(app.composer.text().trim_end(), "Hello");
}
