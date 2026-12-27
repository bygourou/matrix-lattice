use super::*;

/// The draft commands in the outbox, saves and loads, typing notices left out.
pub(super) fn drafts(state: &mut State) -> Vec<TimelineCmd> {
    timeline(state)
        .into_iter()
        .filter(|cmd| {
            matches!(
                cmd,
                TimelineCmd::SaveDraft { .. } | TimelineCmd::LoadDraft { .. }
            )
        })
        .collect()
}

/// The request of the draft load queued last. Drains the outbox.
pub(super) fn load_request(state: &mut State) -> RequestId {
    timeline(state)
        .iter()
        .rev()
        .find_map(|cmd| match cmd {
            TimelineCmd::LoadDraft { request, .. } => Some(*request),
            _ => None,
        })
        .expect("a draft load was queued")
}

/// The answer of the core to the draft load `request` of the room `room`.
pub(super) fn draft_answer(
    request: RequestId,
    room: &RoomId,
    thread: Option<EventId>,
    draft: Option<Draft>,
) -> Event {
    Event::Timeline(TimelineEvt::Draft {
        request,
        room: room.clone(),
        thread,
        draft,
    })
}

pub(super) fn new_message(text: &str) -> Draft {
    Draft {
        text: text.to_owned(),
        html: None,
        kind: DraftKind::NewMessage,
        attachments: Vec::new(),
    }
}

#[test]
fn switching_room_saves_draft_of_old_room() {
    let mut state = open();
    type_text(&mut state, "hello");
    let _ = timeline(&mut state);
    let other = RoomId::from("!other:example.org");
    state.set_room(Some(other.clone()));
    let cmds = drafts(&mut state);
    assert!(
        cmds.iter().any(|cmd| matches!(
            cmd,
            TimelineCmd::SaveDraft { room: sent, thread: None, draft: Some(draft) }
                if *sent == room() && *draft == new_message("hello")
        )),
        "{cmds:?}"
    );
}

#[test]
fn switching_room_with_empty_editor_clears_draft() {
    let mut state = State::default();
    state.set_room(Some(room()));
    let request = load_request(&mut state);
    let _ = state.on_event(&draft_answer(request, &room(), None, None));
    state.set_room(Some(RoomId::from("!other:example.org")));
    let cmds = drafts(&mut state);
    assert!(
        cmds.iter().any(|cmd| matches!(
            cmd,
            TimelineCmd::SaveDraft { room: sent, draft: None, .. } if *sent == room()
        )),
        "{cmds:?}"
    );
}

#[test]
fn a_room_left_before_its_draft_came_keeps_it() {
    let mut state = State::default();
    state.set_room(Some(room()));
    let _ = timeline(&mut state);
    state.set_room(Some(RoomId::from("!other:example.org")));
    let cmds = drafts(&mut state);
    assert!(
        !cmds
            .iter()
            .any(|cmd| matches!(cmd, TimelineCmd::SaveDraft { .. })),
        "{cmds:?}"
    );
}

#[test]
fn opening_room_loads_its_draft() {
    let mut state = State::default();
    state.set_room(Some(room()));
    let cmds = drafts(&mut state);
    assert!(
        matches!(
            cmds.as_slice(),
            [TimelineCmd::LoadDraft { room: sent, thread: None, .. }] if *sent == room()
        ),
        "{cmds:?}"
    );
}

#[test]
fn loaded_draft_fills_empty_editor() {
    let mut state = State::default();
    state.set_room(Some(room()));
    let request = load_request(&mut state);
    let _ = state.on_event(&draft_answer(
        request,
        &room(),
        None,
        Some(new_message("half written")),
    ));
    assert_eq!(state.editor.text(), "half written");
    assert_eq!(state.take_pending_reply(), None);
}

/// The draft of the open pair saved last, if any. Drains the outbox.
pub(super) fn saved_draft(state: &mut State) -> Option<Draft> {
    state
        .take_outbox()
        .into_iter()
        .filter_map(|cmd| match cmd {
            Command::Timeline(TimelineCmd::SaveDraft { draft, .. }) => Some(draft),
            _ => None,
        })
        .next_back()
        .expect("a draft save was queued")
}

/// The notice that the draft files are not kept, among the intents.
pub(super) fn too_big_notices(intents: &[Intent]) -> usize {
    let notice = t!("w11-draft-files-too-big");
    intents
        .iter()
        .filter(|intent| matches!(intent, Intent::Notify(text) if *text == notice))
        .count()
}

#[test]
fn save_carries_the_files() {
    let mut state = open();
    type_text(&mut state, "hello");
    let _ = state.add_attachment(Attachment::new("a.txt", "text/plain", vec![1, 2]));
    state.save_now();
    let draft = saved_draft(&mut state).expect("a draft");
    assert_eq!(draft.text, "hello");
    assert_eq!(
        draft.attachments,
        vec![DraftFile {
            name: "a.txt".to_owned(),
            mime: "text/plain".to_owned(),
            data: vec![1, 2],
        }]
    );
}

#[test]
fn files_only_draft_is_kept() {
    let mut state = open();
    let _ = state.add_attachment(Attachment::new("a.txt", "text/plain", vec![1]));
    state.save_now();
    let draft = saved_draft(&mut state).expect("a draft with the file");
    assert!(draft.text.is_empty());
    assert_eq!(draft.kind, DraftKind::NewMessage);
    assert_eq!(draft.attachments.len(), 1);
}

#[test]
fn draft_over_the_files_limit_saves_text_only_and_notifies_once() {
    const HALF: usize = 11 * 1024 * 1024;
    let mut state = open();
    type_text(&mut state, "hello");
    let _ = state.add_attachment(Attachment::new(
        "a.bin",
        "application/octet-stream",
        vec![0; HALF],
    ));
    let _ = state.add_attachment(Attachment::new(
        "b.bin",
        "application/octet-stream",
        vec![0; HALF],
    ));
    state.save_now();
    let draft = saved_draft(&mut state).expect("a draft");
    assert_eq!(draft.text, "hello");
    assert!(draft.attachments.is_empty());
    assert_eq!(too_big_notices(&state.take_intents()), 1);

    // The notice is shown once for this composer, not on each save.
    state.save_now();
    let _ = saved_draft(&mut state);
    assert_eq!(too_big_notices(&state.take_intents()), 0);
}

#[test]
fn draft_over_the_files_limit_without_text_is_cleared() {
    const HALF: usize = 11 * 1024 * 1024;
    let mut state = open();
    let _ = state.add_attachment(Attachment::new(
        "a.bin",
        "application/octet-stream",
        vec![0; HALF],
    ));
    let _ = state.add_attachment(Attachment::new(
        "b.bin",
        "application/octet-stream",
        vec![0; HALF],
    ));
    state.save_now();
    assert_eq!(saved_draft(&mut state), None);
    assert_eq!(too_big_notices(&state.take_intents()), 1);
}

#[test]
fn loaded_draft_restores_the_files() {
    let mut state = State::default();
    state.set_room(Some(room()));
    let request = load_request(&mut state);
    let draft = Draft {
        text: "see attached".to_owned(),
        html: None,
        kind: DraftKind::NewMessage,
        attachments: vec![DraftFile {
            name: "a.txt".to_owned(),
            mime: "text/plain".to_owned(),
            data: vec![1, 2],
        }],
    };
    let _ = state.on_event(&draft_answer(request, &room(), None, Some(draft)));
    assert_eq!(state.editor.text(), "see attached");
    let attachments = state.editor.attachments();
    assert_eq!(attachments.len(), 1);
    assert_eq!(attachments[0].name, "a.txt");
    assert_eq!(attachments[0].mime, "text/plain");
    assert_eq!(attachments[0].data.as_slice(), &[1, 2]);
}

#[test]
fn removing_a_file_schedules_the_draft_save() {
    let mut state = open();
    let _ = state.add_attachment(Attachment::new("a.txt", "text/plain", vec![1]));
    let _ = state.take_outbox();
    let before = state.draft_generation;
    let _ = state.update(Message::Editor(editor::Message::RemoveAttachment(0)));
    assert_ne!(state.draft_generation, before, "the removal is a change");
    let generation = state.draft_generation;
    let _ = state.update(Message::DraftTick(generation));
    assert_eq!(
        saved_draft(&mut state),
        None,
        "the stored draft drops the file"
    );
}

#[test]
fn late_draft_does_not_restore_a_removed_file() {
    let mut state = State::default();
    state.set_room(Some(room()));
    let request = load_request(&mut state);
    let _ = state.add_attachment(Attachment::new("a.txt", "text/plain", vec![1]));
    let _ = state.update(Message::Editor(editor::Message::RemoveAttachment(0)));
    assert!(state.editor.attachments().is_empty());
    let draft = Draft {
        text: String::new(),
        html: None,
        kind: DraftKind::NewMessage,
        attachments: vec![DraftFile {
            name: "a.txt".to_owned(),
            mime: "text/plain".to_owned(),
            data: vec![1],
        }],
    };
    let _ = state.on_event(&draft_answer(request, &room(), None, Some(draft)));
    assert!(
        state.editor.attachments().is_empty(),
        "a draft answer that arrives after the user changed the files is ignored"
    );
}

#[test]
fn loaded_draft_ignored_when_user_typed() {
    let mut state = State::default();
    state.set_room(Some(room()));
    let request = load_request(&mut state);
    type_text(&mut state, "mine");
    let _ = state.on_event(&draft_answer(
        request,
        &room(),
        None,
        Some(new_message("stored")),
    ));
    assert_eq!(state.editor.text(), "mine");
}

#[test]
fn loaded_draft_ignored_when_stale_request() {
    let mut state = State::default();
    state.set_room(Some(room()));
    let stale = load_request(&mut state);
    let other = RoomId::from("!other:example.org");
    state.set_room(Some(other.clone()));
    let current = load_request(&mut state);

    let _ = state.on_event(&draft_answer(
        stale,
        &room(),
        None,
        Some(new_message("old room")),
    ));
    assert!(state.editor.is_empty());

    let _ = state.on_event(&draft_answer(
        current,
        &other,
        None,
        Some(new_message("new room")),
    ));
    assert_eq!(state.editor.text(), "new room");
}

#[test]
fn reply_draft_sets_pending_reply() {
    let mut state = State::default();
    state.set_room(Some(room()));
    let request = load_request(&mut state);
    let draft = Draft {
        text: "fine".to_owned(),
        html: None,
        kind: DraftKind::Reply(EventId::from("$alice")),
        attachments: Vec::new(),
    };
    let _ = state.on_event(&draft_answer(request, &room(), None, Some(draft)));
    assert_eq!(state.editor.text(), "fine");
    assert_eq!(state.take_pending_reply(), Some(EventId::from("$alice")));
    assert_eq!(state.take_pending_reply(), None);
}

#[test]
fn edit_mode_saves_no_draft() {
    let mut state = open();
    let _ = state.edit(&event("$own", "@em:example.org", "Fine", true));
    let _ = timeline(&mut state);
    state.set_room(Some(RoomId::from("!other:example.org")));
    let cmds = drafts(&mut state);
    assert!(
        !cmds
            .iter()
            .any(|cmd| matches!(cmd, TimelineCmd::SaveDraft { .. })),
        "{cmds:?}"
    );
}

#[test]
fn send_clears_draft() {
    let mut state = open();
    type_text(&mut state, "hi");
    let _ = timeline(&mut state);
    send(&mut state);
    let cmds = timeline(&mut state);
    assert!(
        cmds.iter().any(|cmd| matches!(
            cmd,
            TimelineCmd::SaveDraft { room: sent, thread: None, draft: None } if *sent == room()
        )),
        "{cmds:?}"
    );
    assert!(
        cmds.iter()
            .any(|cmd| matches!(cmd, TimelineCmd::SendText { .. })),
        "{cmds:?}"
    );
}

#[test]
fn thread_switch_saves_thread_draft() {
    let mut state = open();
    state.set_thread(Some(room()), Some(EventId::from("$root")));
    type_text(&mut state, "in thread");
    let _ = timeline(&mut state);
    state.set_thread(Some(room()), Some(EventId::from("$other")));
    assert!(state.editor.is_empty());
    let cmds = drafts(&mut state);
    assert!(
        cmds.iter().any(|cmd| matches!(
            cmd,
            TimelineCmd::SaveDraft { room: sent, thread: Some(root), draft: Some(draft) }
                if *sent == room() && *root == EventId::from("$root")
                    && *draft == new_message("in thread")
        )),
        "{cmds:?}"
    );
    assert!(
        cmds.iter().any(|cmd| matches!(
            cmd,
            TimelineCmd::LoadDraft { room: sent, thread: Some(root), .. }
                if *sent == room() && *root == EventId::from("$other")
        )),
        "{cmds:?}"
    );
}

#[test]
fn unknown_command_shows_error_and_keeps_text() {
    let mut state = open();
    type_text(&mut state, "/frobnicate now");
    send(&mut state);
    assert!(messages(&mut state).is_empty());
    assert_eq!(state.editor.text(), "/frobnicate now");
    assert_eq!(
        state.command_error,
        Some(CommandError::Unknown("frobnicate".to_owned()))
    );
    // Changing the text clears the error.
    type_text(&mut state, "!");
    assert_eq!(state.command_error, None);
}

#[test]
fn send_as_message_sends_unparsed() {
    let mut state = open();
    type_text(&mut state, "/frobnicate now");
    send(&mut state);
    let _ = state.update(Message::SendAsMessage);
    let cmds = messages(&mut state);
    assert!(
        matches!(
            cmds.as_slice(),
            [TimelineCmd::SendText { body, kind: TextKind::Text, .. }]
                if body == "/frobnicate now"
        ),
        "{cmds:?}"
    );
    assert!(state.editor.is_empty());
    assert_eq!(state.command_error, None);
    assert!(!state.send_unparsed);
}

#[test]
fn invalid_command_shows_usage_and_keeps_text() {
    let mut state = open();
    // "/ban bob": `bob` is no user ID. (A bare "/nick" would first accept the open row.)
    type_text(&mut state, "/ban bob");
    send(&mut state);
    assert!(messages(&mut state).is_empty());
    assert_eq!(state.editor.text(), "/ban bob");
    assert!(matches!(
        state.command_error,
        Some(CommandError::Invalid(_))
    ));
}

#[test]
fn room_command_runs_and_clears() {
    let mut state = open();
    type_text(&mut state, "/topic all hands");
    send(&mut state);
    let outbox = state.take_outbox();
    assert!(
        outbox.iter().any(|cmd| matches!(
            cmd,
            Command::Rooms(RoomsCmd::SetRoomTopic { topic, .. }) if topic == "all hands"
        )),
        "{outbox:?}"
    );
    assert!(
        outbox.iter().any(|cmd| matches!(
            cmd,
            Command::Timeline(TimelineCmd::SaveDraft { draft: None, .. })
        )),
        "{outbox:?}"
    );
    assert!(state.editor.is_empty());
    assert_eq!(state.command_error, None);
}

#[test]
fn roomavatar_queues_pick_room_avatar_intent() {
    let mut state = open();
    // The space closes the command popup, so Enter sends instead of picking a row.
    type_text(&mut state, "/roomavatar ");
    send(&mut state);
    assert!(matches!(
        state.take_intents().as_slice(),
        [Intent::PickRoomAvatar(picked)] if *picked == room()
    ));
    assert!(state.editor.is_empty());
    assert_eq!(state.command_error, None);
}

#[test]
fn roomavatar_with_mxc_queues_set_room_avatar_url_intent() {
    let mut state = open();
    type_text(&mut state, "/roomavatar mxc://example.org/abc");
    send(&mut state);
    assert!(matches!(
        state.take_intents().as_slice(),
        [Intent::SetRoomAvatarUrl { room: sent, url }]
            if *sent == room() && url.as_str() == "mxc://example.org/abc"
    ));
    assert!(state.editor.is_empty());
    assert_eq!(state.command_error, None);
}

#[test]
fn roomavatar_with_a_bad_url_shows_usage_and_keeps_text() {
    let mut state = open();
    type_text(&mut state, "/roomavatar cat.png");
    send(&mut state);
    assert!(state.take_intents().is_empty());
    assert!(!state.editor.is_empty());
    assert!(matches!(
        state.command_error,
        Some(CommandError::Invalid(_))
    ));
}

#[test]
fn help_queues_show_help_intent() {
    let mut state = open();
    // The space closes the command popup, so Enter sends instead of picking a row.
    type_text(&mut state, "/help ");
    send(&mut state);
    assert!(matches!(
        state.take_intents().as_slice(),
        [Intent::ShowHelp]
    ));
    assert!(state.editor.is_empty());
    assert_eq!(state.command_error, None);
}

#[test]
fn edit_mode_does_not_parse() {
    let mut state = open();
    let mine = event("$own", "@em:example.org", "Fine", true);
    let _ = state.edit(&mine);
    state.editor.set_text("/shrug");
    send(&mut state);
    let cmds = messages(&mut state);
    assert!(
        matches!(
            cmds.as_slice(),
            [TimelineCmd::Edit { body, .. }] if body == "/shrug"
        ),
        "{cmds:?}"
    );
}

#[test]
fn rich_toggle_switches_mode() {
    let mut state = open();
    assert!(!state.editor.is_rich());
    let _ = state.update(Message::ToggleRich);
    assert!(state.editor.is_rich());
    let _ = state.update(Message::ToggleRich);
    assert!(!state.editor.is_rich());
}

#[test]
fn rich_format_button_applies_bold() {
    let mut state = open();
    let _ = state.update(Message::ToggleRich);
    type_text(&mut state, "hi");
    let _ = state.update(Message::Editor(editor::Message::Edit(Action::Select(
        Motion::Left,
    ))));
    let _ = state.update(Message::RichFormat(RichAction::Bold));
    let html = state.editor.rich_html().unwrap_or_default();
    assert!(html.contains("<strong>") || html.contains("<b>"), "{html}");
}

#[test]
fn rich_send_emits_html_text_command() {
    let mut state = open();
    let _ = state.update(Message::ToggleRich);
    type_text(&mut state, "hi");
    send(&mut state);
    let cmds = messages(&mut state);
    assert!(
        matches!(
            cmds.as_slice(),
            [TimelineCmd::SendText { body, format: TextFormat::Html, kind: TextKind::Text, .. }]
                if body.contains("hi")
        ),
        "{cmds:?}"
    );
}

#[test]
fn rich_send_runs_slash_commands() {
    let mut state = open();
    let _ = state.update(Message::ToggleRich);
    type_text(&mut state, "/shrug now");
    send(&mut state);
    let cmds = messages(&mut state);
    assert!(
        matches!(
            cmds.as_slice(),
            [TimelineCmd::SendText { body, .. }]
                if body.contains("now") && !body.contains("/shrug")
        ),
        "{cmds:?}"
    );
}

#[test]
fn rich_draft_saves_html() {
    let mut state = open();
    let _ = state.update(Message::ToggleRich);
    type_text(&mut state, "hi");
    let _ = timeline(&mut state);
    state.set_room(Some(RoomId::from("!other:example.org")));
    let draft = saved_draft(&mut state).expect("the draft has text");
    assert_eq!(draft.text, "hi");
    assert!(
        draft
            .html
            .as_deref()
            .is_some_and(|html| html.contains("hi")),
        "{draft:?}"
    );
}

#[test]
fn rich_draft_restores_rich_mode() {
    let mut state = State::default();
    state.set_room(Some(room()));
    let request = load_request(&mut state);
    let draft = Draft {
        text: "hi".to_owned(),
        html: Some("<strong>hi</strong>".to_owned()),
        kind: DraftKind::NewMessage,
        attachments: Vec::new(),
    };
    let _ = state.on_event(&draft_answer(request, &room(), None, Some(draft)));
    assert!(state.editor.is_rich());
    assert_eq!(state.editor.text(), "hi");
}

#[test]
fn rich_draft_invalid_html_falls_back_to_text() {
    let mut state = State::default();
    state.set_room(Some(room()));
    let request = load_request(&mut state);
    let draft = Draft {
        text: "hi".to_owned(),
        html: Some("a</span>".to_owned()),
        kind: DraftKind::NewMessage,
        attachments: Vec::new(),
    };
    let _ = state.on_event(&draft_answer(request, &room(), None, Some(draft)));
    assert!(!state.editor.is_rich());
    assert_eq!(state.editor.text(), "hi");
}

#[test]
fn rich_edit_loads_formatted_html() {
    let mut state = open();
    let _ = state.update(Message::ToggleRich);
    let _ = state.edit(&formatted("$own", "hi", "<strong>hi</strong>"));
    assert!(state.editor.is_rich());
    assert_eq!(state.editor.text(), "hi");
    let html = state.editor.rich_html().unwrap_or_default();
    assert!(html.contains("hi"), "{html}");
}

#[test]
fn markdown_default_unchanged() {
    let mut state = open();
    assert!(!state.editor.is_rich());
    type_text(&mut state, "**hi**");
    send(&mut state);
    let cmds = messages(&mut state);
    assert!(
        matches!(
            cmds.as_slice(),
            [TimelineCmd::SendText { body, format: TextFormat::Markdown, .. }]
                if body == "**hi**"
        ),
        "{cmds:?}"
    );
}

#[test]
fn rich_edit_of_a_plain_message_keeps_its_format() {
    let mut state = open();
    let _ = state.update(Message::ToggleRich);
    let _ = state.edit(&event("$own", "@em:example.org", "Fine", true));
    assert!(!state.editor.is_rich());
    assert_eq!(state.editor.text(), "Fine");
    send(&mut state);
    let cmds = messages(&mut state);
    assert!(
        matches!(
            cmds.as_slice(),
            [TimelineCmd::Edit { body, format: TextFormat::Plain, .. }] if body == "Fine"
        ),
        "{cmds:?}"
    );
}

#[test]
fn markdown_draft_restores_as_markdown_in_a_rich_session() {
    let mut state = State::default();
    let _ = state.update(Message::ToggleRich);
    state.set_room(Some(room()));
    let request = load_request(&mut state);
    let draft = Draft {
        text: "**hi**".to_owned(),
        html: None,
        kind: DraftKind::NewMessage,
        attachments: Vec::new(),
    };
    let _ = state.on_event(&draft_answer(request, &room(), None, Some(draft)));
    assert!(!state.editor.is_rich());
    assert_eq!(state.editor.text(), "**hi**");
}

#[test]
fn invalid_html_draft_restores_as_plain_text_in_a_rich_session() {
    let mut state = State::default();
    let _ = state.update(Message::ToggleRich);
    state.set_room(Some(room()));
    let request = load_request(&mut state);
    let draft = Draft {
        text: "hi".to_owned(),
        html: Some("a</span>".to_owned()),
        kind: DraftKind::NewMessage,
        attachments: Vec::new(),
    };
    let _ = state.on_event(&draft_answer(request, &room(), None, Some(draft)));
    assert!(!state.editor.is_rich());
    assert_eq!(state.editor.text(), "hi");
}

/// The composer of the room, its draft still loading, and the request of that load.
fn loading() -> (State, RequestId) {
    let mut state = State::default();
    state.set_room(Some(room()));
    let request = load_request(&mut state);
    (state, request)
}

#[test]
fn a_reply_started_while_the_draft_loads_gets_its_text() {
    let (mut state, request) = loading();
    let _ = state.reply_to(&event("$alice", "@alice:example.org", "Hi", false));
    let mode = state.mode.clone();
    let stored = Draft {
        kind: DraftKind::Reply(EventId::from("$older")),
        ..new_message("stored")
    };
    let _ = state.on_event(&draft_answer(request, &room(), None, Some(stored)));
    assert_eq!(state.text(), "stored");
    assert_eq!(state.mode, mode);
    assert_eq!(state.take_pending_reply(), None);
}

#[test]
fn a_reply_left_before_the_draft_came_does_not_clear_it() {
    let (mut state, _) = loading();
    let _ = state.reply_to(&event("$alice", "@alice:example.org", "Hi", false));
    state.save_now();
    state.set_room(Some(RoomId::from("!other:example.org")));
    let cmds = drafts(&mut state);
    assert!(
        matches!(cmds.as_slice(), [TimelineCmd::LoadDraft { .. }]),
        "{cmds:?}"
    );
}

#[test]
fn the_draft_comes_back_after_an_edit_started_while_it_loaded() {
    let (mut state, request) = loading();
    let _ = state.edit(&event("$own", "@em:example.org", "Fine", true));
    let stored = Some(new_message("stored"));
    let _ = state.on_event(&draft_answer(request, &room(), None, stored.clone()));
    assert_eq!(state.text(), "Fine");
    type_text(&mut state, "!");
    send(&mut state);
    let cmds = drafts(&mut state);
    let [TimelineCmd::LoadDraft { request, .. }] = cmds.as_slice() else {
        panic!("the draft is only loaded again: {cmds:?}");
    };
    let _ = state.on_event(&draft_answer(*request, &room(), None, stored));
    assert_eq!(state.text(), "stored");
}

#[test]
fn an_edit_puts_the_text_written_aside() {
    let mut state = open();
    type_text(&mut state, "half written");
    let _ = state.edit(&event("$own", "@em:example.org", "Fine", true));
    let draft = saved_draft(&mut state);
    assert_eq!(draft, Some(new_message("half written")));
    let _ = state.update(Message::CancelMode);
    let request = load_request(&mut state);
    let _ = state.on_event(&draft_answer(request, &room(), None, draft));
    assert_eq!(state.text(), "half written");
}
