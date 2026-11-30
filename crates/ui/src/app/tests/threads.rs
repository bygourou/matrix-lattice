use super::*;

#[test]
fn thread_reply_draft_restores_banner_when_loaded() {
    let (mut app, mut endpoint) = app_in_thread();
    let _ = app.update(Message::ThreadDiff(
        RoomId::from("!design:lattice.test"),
        EventId::from("$root"),
        ListDiff::Reset(vec![message_item("$r1")]),
    ));
    answer_thread_reply_draft(&mut app, &mut endpoint);
    assert!(app.thread_composer.pending_reply().is_none());

    let _ = app.update(Message::ThreadComposer(screens::composer::Message::Send));
    let commands = sent(&mut endpoint);
    assert!(
        sent_thread_reply(&commands, "fine", "$r1"),
        "the restored banner answers $r1: {commands:?}"
    );
}

#[test]
fn thread_reply_draft_waits_for_thread_events() {
    let (mut app, mut endpoint) = app_in_thread();
    answer_thread_reply_draft(&mut app, &mut endpoint);
    assert_eq!(
        app.thread_composer.pending_reply(),
        Some(&EventId::from("$r1")),
        "the reply waits: the thread has no events yet"
    );

    let _ = app.update(Message::ThreadDiff(
        RoomId::from("!design:lattice.test"),
        EventId::from("$root"),
        ListDiff::Reset(vec![message_item("$r1")]),
    ));
    assert!(app.thread_composer.pending_reply().is_none());
    let _ = app.update(Message::ThreadComposer(screens::composer::Message::Send));
    let commands = sent(&mut endpoint);
    assert!(sent_thread_reply(&commands, "fine", "$r1"), "{commands:?}");
}

#[test]
fn thread_save_media_intent_opens_save_dialog() {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let sink = asked.clone();
    let host = Host {
        save_file: Arc::new(move |title, name| {
            sink.lock().unwrap().push((title, name));
            let none: crate::host::DialogFuture<Option<PathBuf>> = Box::pin(async { None });
            none
        }),
        ..Host::default()
    };
    let mut app = App::with_host(None, host);
    let _ = app.thread_intent(screens::thread::Intent::SaveMedia {
        source: media_ref(),
        name: "notes.pdf".to_owned(),
    });
    assert_eq!(
        asked.lock().unwrap().as_slice(),
        [(t!("w6-app-save-media-title"), "notes.pdf".to_owned())]
    );
}

#[test]
fn thread_jump_choice_runs_the_room_jump() {
    let (mut app, mut endpoint) = app_in_thread();
    let _ = sent(&mut endpoint);
    let _ = app.thread_intent(screens::thread::Intent::JumpByChoice(
        screens::room::jump::Choice::Beginning,
    ));
    let _ = app.flush();
    let room = RoomId::from("!design:lattice.test");
    let jumps = sent(&mut endpoint)
        .into_iter()
        .filter(|command| {
            matches!(
                command,
                Command::Timeline(TimelineCmd::FindEventAt { room: target, timestamp_ms: 0, .. })
                    if *target == room
            )
        })
        .count();
    assert_eq!(jumps, 1);
}

/// A reply of the open thread: an own open poll with no vote, with two answers.
pub(super) fn own_poll_item(id: &str) -> TimelineItem {
    use lattice_core::api::timeline::{Poll, PollAnswer, PollKind, TimelineItemKind};
    let answer = |text: &str| PollAnswer {
        id: text.to_owned(),
        text: text.to_owned(),
        votes: 0,
    };
    let mut item = message_item(id);
    if let TimelineItemKind::Event(event) = &mut item.kind {
        event.is_own = true;
        event.content = TimelineContent::Poll(Poll {
            question: "Lunch?".to_owned(),
            kind: PollKind::Disclosed,
            max_selections: 1,
            answers: vec![answer("pizza"), answer("sushi")],
            total_votes: 0,
            own_votes: Vec::new(),
            ended: false,
            edited: false,
        });
    }
    item
}

#[test]
fn edit_poll_intent_opens_the_edit_dialog_prefilled() {
    let (mut app, mut endpoint) = app_in_thread();
    let _ = sent(&mut endpoint);
    let _ = app
        .thread
        .on_diff(lattice_core::api::ListDiff::Reset(vec![own_poll_item(
            "$poll",
        )]));
    let _ = app.thread_intent(screens::thread::Intent::EditPoll(
        screens::message_dialogs::MessageRef {
            room: RoomId::from("!design:lattice.test"),
            event: EventId::from("$poll"),
            thread: Some(EventId::from("$root")),
        },
    ));
    assert_eq!(app.overlay, Some(Overlay::MessageDialog));
    assert_eq!(app.message_dialogs.title(), t!("w11-poll-edit-title"));
}

#[test]
fn edit_intent_in_thread_puts_the_thread_composer_in_edit_mode() {
    use lattice_core::api::timeline::EventKey;
    let (mut app, mut endpoint) = app_in_thread();
    let _ = sent(&mut endpoint);
    let mut own = message_item("$r1");
    if let lattice_core::api::timeline::TimelineItemKind::Event(event) = &mut own.kind {
        event.is_own = true;
        event.can_edit = true;
    }
    let _ = app
        .thread
        .on_diff(lattice_core::api::ListDiff::Reset(vec![own]));
    let _ = app.thread_intent(screens::thread::Intent::Edit(EventKey::Remote(
        EventId::from("$r1"),
    )));
    assert!(app.thread_composer.is_editing());
    assert!(!app.thread_composer.is_replying());
}

#[test]
fn reply_intent_in_thread_quotes_the_reply_in_thread_composer() {
    use lattice_core::api::timeline::EventKey;
    let (mut app, mut endpoint) = app_in_thread();
    let _ = sent(&mut endpoint);
    let _ = app
        .thread
        .on_diff(lattice_core::api::ListDiff::Reset(vec![message_item(
            "$r1",
        )]));
    let _ = app.thread_intent(screens::thread::Intent::Reply(EventKey::Remote(
        EventId::from("$r1"),
    )));
    assert!(app.thread_composer.is_replying());
    assert!(!app.thread_composer.is_editing());
}

#[test]
fn forward_intent_opens_dialog() {
    let mut app = App::new(None);
    let _ = app.room_list.on_diff(ListDiff::Reset(vec![room_summary(
        "!design:lattice.test",
        Membership::Joined,
    )]));
    let message = screens::message_dialogs::MessageRef {
        room: RoomId::from("!from:lattice.test"),
        event: EventId::from("$msg"),
        thread: None,
    };
    let _ = app.room_intent(screens::room::Intent::Forward(message.clone()));
    assert_eq!(app.overlay, Some(Overlay::MessageDialog));
    assert!(app.message_dialogs.is_open());
    assert_eq!(app.message_dialogs.title(), t!("w11-forward-title"));

    // An intent while the dialog is open does not replace it.
    let _ = app.room_intent(screens::room::Intent::ViewSource(message));
    assert_eq!(app.message_dialogs.title(), t!("w11-forward-title"));

    // The dialog closes with the overlay.
    let _ = app.update(Message::CloseOverlay);
    assert_eq!(app.overlay, None);
    assert!(!app.message_dialogs.is_open());
}

#[test]
fn edit_history_intent_opens_dialog() {
    let mut app = App::new(None);
    let message = screens::message_dialogs::MessageRef {
        room: RoomId::from("!from:lattice.test"),
        event: EventId::from("$msg"),
        thread: None,
    };
    let _ = app.room_intent(screens::room::Intent::EditHistory(message.clone()));
    assert_eq!(app.overlay, Some(Overlay::MessageDialog));
    assert!(app.message_dialogs.is_open());
    assert_eq!(app.message_dialogs.title(), t!("w11-edit-history-title"));

    // An intent while the dialog is open does not replace it.
    let _ = app.room_intent(screens::room::Intent::ViewSource(message));
    assert_eq!(app.message_dialogs.title(), t!("w11-edit-history-title"));
}

#[test]
fn thread_reply_actions_open_the_dialogs_once() {
    let mut app = App::new(None);
    let reply = screens::message_dialogs::MessageRef {
        room: RoomId::from("!from:lattice.test"),
        event: EventId::from("$reply"),
        thread: Some(EventId::from("$root")),
    };
    let _ = app.thread_intent(screens::thread::Intent::ViewSource(reply.clone()));
    assert_eq!(app.overlay, Some(Overlay::MessageDialog));
    assert!(app.message_dialogs.is_open());
    assert_eq!(app.message_dialogs.title(), t!("w11-source-title"));

    // Another intent while the dialog is open does not replace it.
    let _ = app.thread_intent(screens::thread::Intent::Report {
        message: reply,
        sender: UserId::from("@alice:lattice.test"),
    });
    assert_eq!(app.message_dialogs.title(), t!("w11-source-title"));
    assert_eq!(app.overlay, Some(Overlay::MessageDialog));
}

#[test]
fn open_thread_asks_for_its_replies_and_shows_the_panel() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let _ = sent(&mut endpoint);
    app.room
        .open(room_summary("!design:lattice.test", Membership::Joined));
    let _ = app.room_intent(screens::room::Intent::OpenThread(EventId::from("$root")));
    let _ = app.flush();

    let room = RoomId::from("!design:lattice.test");
    let root = EventId::from("$root");
    assert_eq!(app.thread.key(), Some((&room, &root)));
    assert!(
        app.shell.right_panel_open(),
        "the thread takes the right panel's place"
    );
    assert!(
        sent(&mut endpoint)
            .iter()
            .any(|cmd| matches!(cmd, Command::Timeline(TimelineCmd::PaginateThread { .. })))
    );
}

#[test]
fn open_thread_without_an_open_room_does_nothing() {
    let mut app = App::new(None);
    let _ = app.room_intent(screens::room::Intent::OpenThread(EventId::from("$root")));
    assert!(app.thread.key().is_none());
}

#[test]
fn switching_rooms_closes_the_open_thread() {
    let mut app = App::new(None);
    app.room
        .open(room_summary("!old:lattice.test", Membership::Joined));
    let _ = app.room_intent(screens::room::Intent::OpenThread(EventId::from("$root")));
    assert!(app.thread.key().is_some());

    app.room
        .open(room_summary("!new:lattice.test", Membership::Joined));
    let _ = app.flush();
    assert!(app.thread.key().is_none());
}

#[test]
fn close_button_closes_the_thread() {
    let mut app = App::new(None);
    app.room
        .open(room_summary("!design:lattice.test", Membership::Joined));
    let _ = app.room_intent(screens::room::Intent::OpenThread(EventId::from("$root")));
    let _ = app.update(Message::Thread(screens::thread::Message::Close));
    assert!(app.thread.key().is_none());
}

#[test]
fn signing_out_closes_the_open_thread() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let request = restore_request(&mut endpoint);
    let _ = app.update(core_event(Event::Session(SessionEvt::Restored {
        request,
        account: account(),
    })));
    app.room
        .open(room_summary("!design:lattice.test", Membership::Joined));
    let _ = app.room_intent(screens::room::Intent::OpenThread(EventId::from("$root")));
    assert!(app.thread.key().is_some());

    let _ = app.update(core_event(Event::Session(SessionEvt::SoftLogout {
        request: None,
        account: account(),
        oidc: false,
    })));
    assert_eq!(app.screen, Screen::Auth);
    assert!(app.thread.key().is_none());
}

#[test]
fn thread_diff_of_another_thread_is_dropped() {
    let mut app = App::new(None);
    app.room
        .open(room_summary("!design:lattice.test", Membership::Joined));
    let _ = app.room_intent(screens::room::Intent::OpenThread(EventId::from("$root")));
    let room = RoomId::from("!design:lattice.test");

    let _ = app.update(Message::ThreadDiff(
        room.clone(),
        EventId::from("$other"),
        ListDiff::Reset(vec![message_item("$stray")]),
    ));
    assert!(!format!("{:?}", app.thread).contains("$stray"));

    let _ = app.update(Message::ThreadDiff(
        room,
        EventId::from("$root"),
        ListDiff::Reset(vec![message_item("$reply")]),
    ));
    assert!(format!("{:?}", app.thread).contains("$reply"));
}

#[test]
fn thread_composer_follows_the_open_thread() {
    let mut app = App::new(None);
    app.room
        .open(room_summary("!design:lattice.test", Membership::Joined));
    let _ = app.room_intent(screens::room::Intent::OpenThread(EventId::from("$root")));
    let _ = app.flush();
    let root = EventId::from("$root");
    assert_eq!(app.thread_composer.thread(), Some(&root));

    let _ = app.room_intent(screens::room::Intent::OpenThread(EventId::from("$other")));
    let _ = app.flush();
    let other = EventId::from("$other");
    assert_eq!(app.thread_composer.thread(), Some(&other));
}

/// An app with the room open and its thread `$root` open, its draft loads queued. The
/// commands the app sends are read from the returned endpoint.
pub(super) fn app_in_thread() -> (App, lattice_core::api::CoreEndpoint) {
    let (handle, endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    app.room
        .open(room_summary("!design:lattice.test", Membership::Joined));
    let _ = app.room_intent(screens::room::Intent::OpenThread(EventId::from("$root")));
    let _ = app.flush();
    (app, endpoint)
}

/// Answers the thread composer's draft load with a reply draft: "fine", a reply to `$r1`.
pub(super) fn answer_thread_reply_draft(
    app: &mut App,
    endpoint: &mut lattice_core::api::CoreEndpoint,
) {
    use lattice_core::api::timeline::{Draft, DraftKind, TimelineCmd, TimelineEvt};
    let request = sent(endpoint)
        .into_iter()
        .find_map(|cmd| match cmd {
            Command::Timeline(TimelineCmd::LoadDraft {
                request,
                thread: Some(_),
                ..
            }) => Some(request),
            _ => None,
        })
        .expect("the thread's draft load");
    let _ = app.update(core_event(Event::Timeline(TimelineEvt::Draft {
        request,
        room: RoomId::from("!design:lattice.test"),
        thread: Some(EventId::from("$root")),
        draft: Some(Draft {
            text: "fine".to_owned(),
            html: None,
            kind: DraftKind::Reply(EventId::from("$r1")),
            attachments: Vec::new(),
        }),
    })));
}

/// Whether the commands save `text` as the draft of `thread` (`None`: the main timeline).
pub(super) fn saves_draft(commands: &[Command], text: &str, thread: Option<&str>) -> bool {
    use lattice_core::api::timeline::TimelineCmd;
    commands.iter().any(|cmd| {
        matches!(
            cmd,
            Command::Timeline(TimelineCmd::SaveDraft {
                thread: saved_thread,
                draft: Some(draft),
                ..
            }) if draft.text == text && saved_thread.as_ref().map(EventId::as_str) == thread
        )
    })
}

/// Whether the commands send `body` into the thread as a reply to `reply`.
pub(super) fn sent_thread_reply(commands: &[Command], body: &str, reply: &str) -> bool {
    use lattice_core::api::timeline::TimelineCmd;
    commands.iter().any(|cmd| {
        matches!(
            cmd,
            Command::Timeline(TimelineCmd::SendThreadText {
                body: sent_body,
                in_reply_to: Some(to),
                ..
            }) if sent_body == body && to.as_str() == reply
        )
    })
}

#[test]
fn quit_saves_drafts() {
    for close in [false, true] {
        let (mut app, mut endpoint) = app_in_thread();
        app.composer.set_text_unchecked("room draft");
        app.thread_composer.set_text_unchecked("thread draft");
        let _ = sent(&mut endpoint);

        let message = if close {
            Message::WindowEvent(window::Id::unique(), window::Event::CloseRequested)
        } else {
            Message::Host(HostEvent::Quit)
        };
        let _ = app.update(message);
        let commands = sent(&mut endpoint);
        assert!(
            saves_draft(&commands, "room draft", None),
            "close {close}: {commands:?}"
        );
        assert!(
            saves_draft(&commands, "thread draft", Some("$root")),
            "close {close}: {commands:?}"
        );
    }
}
