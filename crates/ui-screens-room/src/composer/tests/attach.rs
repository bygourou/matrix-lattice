use super::*;

/// The drafts saved to the core in the outbox, taken: `None` clears the stored draft.
pub(super) fn saved(state: &mut State) -> Vec<Option<Draft>> {
    timeline(state)
        .into_iter()
        .filter_map(|cmd| match cmd {
            TimelineCmd::SaveDraft { draft, .. } => Some(draft),
            _ => None,
        })
        .collect()
}

/// The draft of a new message `text`, as saved.
pub(super) fn new_draft(text: &str) -> Draft {
    Draft {
        text: text.to_owned(),
        html: None,
        kind: DraftKind::NewMessage,
        attachments: Vec::new(),
    }
}

#[test]
fn typing_schedules_draft_save() {
    let mut state = open();
    let before = state.draft_generation;
    type_text(&mut state, "a");
    assert_ne!(state.draft_generation, before, "a change schedules a save");
    assert!(saved(&mut state).is_empty(), "nothing is saved at once");

    let generation = state.draft_generation;
    let _ = state.update(Message::DraftTick(generation));
    assert_eq!(saved(&mut state), vec![Some(new_draft("a"))]);
}

#[test]
fn draft_tick_saves_when_current() {
    let mut state = open();
    type_text(&mut state, "abc");
    let _ = state.take_outbox();
    let generation = state.draft_generation;
    let _ = state.update(Message::DraftTick(generation));
    assert_eq!(saved(&mut state), vec![Some(new_draft("abc"))]);
}

#[test]
fn stale_draft_tick_saves_nothing() {
    let mut state = open();
    type_text(&mut state, "a");
    let first = state.draft_generation;
    type_text(&mut state, "b");
    assert_ne!(state.draft_generation, first);
    let _ = state.update(Message::DraftTick(first));
    assert!(saved(&mut state).is_empty());
}

#[test]
fn draft_tick_after_switch_saves_nothing() {
    let mut state = open();
    type_text(&mut state, "abc");
    let generation = state.draft_generation;
    // The switch saves the draft of the old room itself.
    state.set_room(Some(RoomId::from("!other:example.org")));
    assert_eq!(saved(&mut state), vec![Some(new_draft("abc"))]);
    let _ = state.update(Message::DraftTick(generation));
    assert!(saved(&mut state).is_empty());
}

#[test]
fn draft_tick_after_send_saves_nothing() {
    let mut state = open();
    type_text(&mut state, "abc");
    let generation = state.draft_generation;
    send(&mut state);
    let _ = state.take_outbox();
    let _ = state.update(Message::DraftTick(generation));
    assert!(saved(&mut state).is_empty());
}

#[test]
fn cursor_move_schedules_nothing() {
    let mut state = open();
    type_text(&mut state, "abc");
    let generation = state.draft_generation;
    let _ = state.take_outbox();
    let _ = state.update(Message::Editor(editor::Message::Edit(Action::Move(
        Motion::Left,
    ))));
    assert_eq!(state.draft_generation, generation);
    let _ = state.update(Message::DraftTick(generation));
    assert_eq!(saved(&mut state), vec![Some(new_draft("abc"))]);
}

#[test]
fn edit_mode_tick_saves_nothing() {
    let mut state = open();
    let _ = state.edit(&event("$own", "@em:example.org", "Fine", true));
    let _ = state.take_outbox();
    type_text(&mut state, "!");
    let generation = state.draft_generation;
    let _ = state.update(Message::DraftTick(generation));
    assert!(saved(&mut state).is_empty());
}

#[test]
fn paste_requested_becomes_read_clipboard_intent() {
    let mut state = open();
    let _ = state.update(Message::Editor(editor::Message::PasteRequested));
    assert!(matches!(
        state.take_intents().as_slice(),
        [Intent::ReadClipboard]
    ));
}

/// Two small files, `a.txt` then `b.txt`, in the composer.
pub(super) fn two_files(state: &mut State) {
    let _ = state.add_attachment(Attachment::new("a.txt", "text/plain", vec![1, 2]));
    let _ = state.add_attachment(Attachment::new("b.txt", "text/plain", vec![3]));
}

/// The attachments sent, oldest first: the name and the event answered. Each one is answered
/// `Queued` as the core does, which lets the next one go out.
pub(super) fn attachments_sent(state: &mut State) -> Vec<(String, Option<EventId>)> {
    let mut sent = Vec::new();
    loop {
        let mut answered = Vec::new();
        for cmd in messages(state) {
            if let TimelineCmd::SendAttachment {
                request,
                name,
                in_reply_to,
                ..
            } = cmd
            {
                sent.push((name, in_reply_to));
                answered.push(request);
            }
        }
        if answered.is_empty() {
            return sent;
        }
        for request in answered {
            let _ = state.on_event(&Event::Timeline(TimelineEvt::Queued {
                request,
                room: room(),
            }));
        }
    }
}

#[test]
fn attachments_are_sent_as_send_attachment() {
    let mut state = open();
    two_files(&mut state);
    send(&mut state);
    let cmds = messages(&mut state);
    assert!(
        matches!(
            cmds.as_slice(),
            [TimelineCmd::SendAttachment { name, caption: None, .. }] if name == "a.txt"
        ),
        "{cmds:?}"
    );
    assert!(other_intents(&mut state).is_empty());
    assert!(state.editor.attachments().is_empty());
}

#[test]
fn each_file_waits_for_the_one_before_it_to_be_queued() {
    let mut state = open();
    two_files(&mut state);
    send(&mut state);
    let first = match messages(&mut state).as_slice() {
        [TimelineCmd::SendAttachment { request, name, .. }] if name == "a.txt" => *request,
        other => panic!("only the first file goes out at once: {other:?}"),
    };
    // Nothing more while the first one is not queued.
    assert!(messages(&mut state).is_empty());
    let _ = state.on_event(&Event::Timeline(TimelineEvt::Queued {
        request: first,
        room: room(),
    }));
    assert!(matches!(
        messages(&mut state).as_slice(),
        [TimelineCmd::SendAttachment { name, .. }] if name == "b.txt"
    ));
}

#[test]
fn a_refused_file_does_not_hold_up_the_next() {
    let mut state = open();
    two_files(&mut state);
    send(&mut state);
    let first = match messages(&mut state).as_slice() {
        [TimelineCmd::SendAttachment { request, .. }] => *request,
        other => panic!("{other:?}"),
    };
    let _ = state.on_event(&Event::Error {
        area: Area::Timeline,
        request: Some(first),
        kind: ErrorKind::Other("too big".to_owned()),
    });
    assert!(matches!(
        messages(&mut state).as_slice(),
        [TimelineCmd::SendAttachment { name, .. }] if name == "b.txt"
    ));
}

#[test]
fn attachment_replies_only_when_text_empty() {
    // No text in reply mode: the first file answers the message, the others do not.
    let mut state = open();
    let _ = state.reply_to(&event("$alice", "@alice:example.org", "Hi", false));
    two_files(&mut state);
    send(&mut state);
    assert_eq!(
        attachments_sent(&mut state),
        vec![
            ("a.txt".to_owned(), Some(EventId::from("$alice"))),
            ("b.txt".to_owned(), None),
        ]
    );

    // Text in reply mode: the text is the reply, no file answers it.
    let mut state = open();
    let _ = state.reply_to(&event("$alice", "@alice:example.org", "Hi", false));
    type_text(&mut state, "fine");
    two_files(&mut state);
    send(&mut state);
    let cmds = messages(&mut state);
    assert!(
        matches!(
            cmds.as_slice(),
            [TimelineCmd::Reply { body, .. }, TimelineCmd::SendAttachment { name, .. }]
                if body == "fine" && name == "a.txt"
        ),
        "{cmds:?}"
    );
}

#[test]
fn pick_files_menu_entry_queues_intent() {
    let mut state = open();
    let _ = state.update(Message::ToggleAttachMenu);
    assert!(state.attach_open, "the attach button opens the menu");
    let _ = state.update(Message::PickFiles);
    assert!(!state.attach_open, "a pick closes the menu");
    assert!(matches!(
        state.take_intents().as_slice(),
        [Intent::PickFiles]
    ));
}

#[test]
fn poll_menu_entry_queues_create_poll_intent() {
    let mut state = open();
    let _ = state.update(Message::ToggleAttachMenu);
    let _ = state.update(Message::CreatePoll);
    assert!(!state.attach_open, "a pick closes the menu");
    assert!(matches!(
        state.take_intents().as_slice(),
        [Intent::CreatePoll]
    ));
}

#[test]
fn location_menu_entry_queues_share_location_intent() {
    let mut state = open();
    let _ = state.update(Message::ToggleAttachMenu);
    let _ = state.update(Message::ShareLocation);
    assert!(!state.attach_open, "a pick closes the menu");
    assert!(matches!(
        state.take_intents().as_slice(),
        [Intent::ShareLocation]
    ));
}

#[test]
fn location_is_offered_in_a_thread() {
    let mut state = open();
    state.set_thread(Some(room()), Some(EventId::from("$root")));
    let _ = state.update(Message::ToggleAttachMenu);
    let _ = state.update(Message::ShareLocation);
    assert!(
        matches!(state.take_intents().as_slice(), [Intent::ShareLocation]),
        "the location is offered in a thread"
    );
}

#[test]
fn record_voice_asks_to_start_and_closes_menu() {
    let mut state = open();
    let _ = state.update(Message::ToggleAttachMenu);
    let _ = state.update(Message::RecordVoice);
    assert!(!state.attach_open, "a pick closes the menu");
    assert!(matches!(
        state.take_intents().as_slice(),
        [Intent::StartRecording]
    ));
}

#[test]
fn record_voice_ignored_while_recording() {
    let mut state = open();
    state.set_recording(Some(RecordingView {
        duration_ms: 1_000,
        level: 0.2,
        stopped: false,
    }));
    let _ = state.update(Message::RecordVoice);
    assert!(
        state.take_intents().is_empty(),
        "a recording is not started twice"
    );
}

#[test]
fn cancel_and_send_only_while_recording() {
    let mut state = open();
    let _ = state.update(Message::CancelRecording);
    let _ = state.update(Message::SendRecording);
    assert!(state.take_intents().is_empty(), "nothing to cancel or send");

    state.set_recording(Some(RecordingView {
        duration_ms: 3_000,
        level: 0.5,
        stopped: false,
    }));
    let _ = state.update(Message::CancelRecording);
    let _ = state.update(Message::SendRecording);
    assert!(matches!(
        state.take_intents().as_slice(),
        [Intent::CancelRecording, Intent::SendRecording]
    ));
    assert!(
        state.is_recording(),
        "the app clears the bar, not the composer"
    );
}

#[test]
fn recording_keys_do_not_reach_the_field() {
    let mut state = open();
    state.set_recording(Some(RecordingView::default()));
    type_text(&mut state, "hi");
    send(&mut state);
    assert_eq!(state.editor.text(), "");
    assert!(messages(&mut state).is_empty(), "nothing is sent meanwhile");

    state.set_recording(None);
    type_text(&mut state, "hi");
    assert_eq!(state.editor.text(), "hi");
}

#[test]
fn set_recording_toggles_is_recording() {
    let mut state = open();
    assert!(!state.is_recording());
    state.set_recording(Some(RecordingView {
        duration_ms: 0,
        level: 0.0,
        stopped: false,
    }));
    assert!(state.is_recording());
    state.set_recording(None);
    assert!(!state.is_recording());
}

#[test]
fn starting_a_recording_closes_the_emoji_picker() {
    let mut state = open();
    let _ = state.reply_to(&event("$alice", "@alice:example.org", "Hi", false));
    let _ = state.update(Message::TogglePicker);
    assert!(state.picker.is_some());

    state.set_recording(Some(RecordingView {
        duration_ms: 0,
        level: 0.0,
        stopped: false,
    }));
    assert!(state.picker.is_none(), "no popover is left while recording");
    assert!(
        state.leave_mode().is_some(),
        "Escape cancels the reply, the picker no longer takes it"
    );
    assert_eq!(state.mode, Mode::Normal);
}

#[test]
fn reply_target_follows_the_reply_banner() {
    let mut state = open();
    assert_eq!(state.reply_target(), None);
    let _ = state.reply_to(&event("$alice", "@alice:example.org", "Hi", false));
    assert_eq!(state.reply_target(), Some(EventId::from("$alice")));
    state.cancel_mode();
    assert_eq!(state.reply_target(), None);
}

#[test]
fn opening_the_picker_closes_the_attach_menu() {
    let mut state = open();
    let _ = state.update(Message::ToggleAttachMenu);
    let _ = state.update(Message::TogglePicker);
    assert!(!state.attach_open);
    assert!(state.picker.is_some());
    let _ = state.update(Message::ToggleAttachMenu);
    assert!(state.picker.is_none(), "the menu closes the picker");
    assert!(state.attach_open);
}

#[test]
fn escape_drops_the_attachments_and_keeps_the_text() {
    let mut state = open();
    type_text(&mut state, "keep me");
    two_files(&mut state);
    let _ = state.take_outbox();
    assert!(state.leave_mode().is_some(), "Escape leaves the files");
    assert!(state.editor.attachments().is_empty());
    assert_eq!(state.editor.text(), "keep me");
    assert!(state.leave_mode().is_none(), "nothing left to leave");
}
