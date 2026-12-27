use super::*;

fn split_settings(max_chars: u32, show_counter: bool) -> SplitSettings {
    SplitSettings {
        max_chars,
        keep_formatting: true,
        show_counter,
    }
}

#[test]
fn split_sends_parts_in_order_waiting_for_each_local_echo() {
    let mut state = open();
    state.set_split_settings(Some(split_settings(10, false)));
    type_text(&mut state, "one two three four five");
    assert!(state.split_preview > 1);
    send(&mut state);
    let first = match messages(&mut state).as_slice() {
        [TimelineCmd::SendText { request, body, .. }] => (*request, body.clone()),
        other => panic!("one first part expected: {other:?}"),
    };
    assert!(state.splits[0].in_flight.is_some());
    assert!(messages(&mut state).is_empty());
    let _ = state.on_event(&Event::Timeline(TimelineEvt::Queued {
        request: first.0,
        room: room(),
    }));
    let cmds = messages(&mut state);
    assert!(
        matches!(cmds.as_slice(), [TimelineCmd::SendText { body, .. }] if !body.is_empty() && body != &first.1),
        "{cmds:?}"
    );
    assert!(state.editor.is_empty());
}

#[test]
fn split_counter_is_in_the_parts() {
    let mut state = open();
    state.set_split_settings(Some(split_settings(24, true)));
    type_text(
        &mut state,
        "one two three four five six seven eight nine ten",
    );
    send(&mut state);
    let cmds = messages(&mut state);
    let [TimelineCmd::SendText { body, .. }] = cmds.as_slice() else {
        panic!("first part expected");
    };
    let count = extras::split_messages::part_count(
        "one two three four five six seven eight nine ten",
        24,
        true,
    );
    assert!(body.ends_with(&format!("(1/{count})")), "{body}");
    assert!(body.chars().count() <= 24, "{body}");
}

#[test]
fn reply_relation_is_only_on_the_first_part() {
    let mut state = open();
    state.set_split_settings(Some(split_settings(10, false)));
    let _ = state.reply_to(&event("$alice", "@alice:example.org", "Hi", false));
    type_text(&mut state, "one two three four five");
    send(&mut state);
    let (first, second) = {
        let cmds = messages(&mut state);
        let [TimelineCmd::Reply { request, body, .. }] = cmds.as_slice() else {
            panic!("first part should be the reply");
        };
        let first = (*request, body.clone());
        let _ = state.on_event(&Event::Timeline(TimelineEvt::Queued {
            request: first.0,
            room: room(),
        }));
        let cmds = messages(&mut state);
        let [TimelineCmd::SendText { body, .. }] = cmds.as_slice() else {
            panic!("later parts are normal messages");
        };
        (first.1, body.clone())
    };
    assert!(!first.is_empty() && !second.is_empty());
}

#[test]
fn all_parts_stay_in_a_thread() {
    let mut state = open();
    state.set_thread(Some(room()), Some(EventId::from("$root")));
    state.set_split_settings(Some(split_settings(10, false)));
    let _ = state.reply_to(&event("$alice", "@alice:example.org", "Hi", false));
    type_text(&mut state, "one two three four five");
    send(&mut state);
    let cmds = messages(&mut state);
    let [
        TimelineCmd::SendThreadText {
            request,
            root,
            in_reply_to,
            ..
        },
    ] = cmds.as_slice()
    else {
        panic!("first thread part expected");
    };
    assert_eq!(root, &EventId::from("$root"));
    assert_eq!(in_reply_to, &Some(EventId::from("$alice")));
    let request = *request;
    let _ = state.on_event(&Event::Timeline(TimelineEvt::Queued {
        request,
        room: room(),
    }));
    let cmds = messages(&mut state);
    assert!(
        matches!(
            cmds.as_slice(),
            [TimelineCmd::SendThreadText { root, in_reply_to: None, .. }] if root == &EventId::from("$root")
        ),
        "{cmds:?}"
    );
}

#[test]
fn refused_part_stops_and_restores_unsent_text() {
    let mut state = open();
    state.set_split_settings(Some(split_settings(10, false)));
    type_text(&mut state, "one two three four five");
    send(&mut state);
    let cmds = messages(&mut state);
    let [
        TimelineCmd::SendText {
            request,
            body: first,
            ..
        },
    ] = cmds.as_slice()
    else {
        panic!("first part expected");
    };
    let request = *request;
    let first = first.clone();
    let _ = state.on_event(&Event::Error {
        area: Area::Timeline,
        request: Some(request),
        kind: ErrorKind::Other("refused".to_owned()),
    });
    assert!(messages(&mut state).is_empty(), "no further part is sent");
    assert!(state.splits.is_empty());
    let restored = state.editor.text();
    assert!(restored.contains(&first), "{restored:?}");
    assert!(restored.contains("five"), "{restored:?}");
    assert!(
        state
            .take_intents()
            .iter()
            .any(|intent| matches!(intent, Intent::Notify(_))),
        "the user is told"
    );
}

#[test]
fn a_part_timeout_fails_and_restores_unsent_text() {
    let mut state = open();
    state.set_split_settings(Some(split_settings(10, false)));
    type_text(&mut state, "one two three four five");
    send(&mut state);
    let cmds = messages(&mut state);
    let [TimelineCmd::SendText { request, .. }] = cmds.as_slice() else {
        panic!("first part expected");
    };
    let request = *request;
    let _ = state.update(Message::PartTimeout(request));
    assert!(messages(&mut state).is_empty());
    assert!(state.splits.is_empty());
    assert!(
        state.editor.text().contains("five"),
        "{:?}",
        state.editor.text()
    );
    assert!(
        state
            .take_intents()
            .iter()
            .any(|intent| matches!(intent, Intent::Notify(_)))
    );
}

#[test]
fn submit_is_blocked_while_split_parts_are_pending() {
    let mut state = open();
    state.set_split_settings(Some(split_settings(10, false)));
    type_text(&mut state, "one two three four five");
    send(&mut state);
    let _ = messages(&mut state);
    type_text(&mut state, "second");
    send(&mut state);
    assert!(
        messages(&mut state).is_empty(),
        "nothing overtakes the pending parts"
    );
    assert_eq!(state.command_error, Some(CommandError::SplitInProgress));
    assert_eq!(state.editor.text(), "second");
}

#[test]
fn html_bodies_are_split_as_plain_text_and_never_as_broken_html() {
    let mut state = open();
    state.set_split_settings(Some(split_settings(12, false)));
    type_text(&mut state, "/html <b>one two three four five six</b>");
    send(&mut state);
    let mut seen = 0;
    loop {
        let cmds = messages(&mut state);
        let mut answered = Vec::new();
        for cmd in cmds {
            if let TimelineCmd::SendText {
                request,
                body,
                format,
                ..
            } = cmd
            {
                assert_eq!(
                    format,
                    TextFormat::Plain,
                    "HTML falls back to plain: {body:?}"
                );
                assert!(body.chars().count() <= 12, "{body:?}");
                seen += 1;
                answered.push(request);
            }
        }
        if answered.is_empty() {
            break;
        }
        for request in answered {
            let _ = state.on_event(&Event::Timeline(TimelineEvt::Queued {
                request,
                room: room(),
            }));
        }
    }
    assert!(seen > 1);
}

#[test]
fn keeping_formatting_off_downgrades_every_formatted_format() {
    let mut state = open();
    state.set_split_settings(Some(SplitSettings {
        max_chars: 12,
        keep_formatting: false,
        show_counter: false,
    }));
    type_text(&mut state, "/rainbow one two three four five six");
    send(&mut state);
    let cmds = messages(&mut state);
    let [TimelineCmd::SendText { format, .. }] = cmds.as_slice() else {
        panic!("first part expected");
    };
    assert_eq!(*format, TextFormat::Plain);
}

#[test]
fn edits_are_not_split_and_only_hint() {
    let mut state = open();
    state.set_split_settings(Some(split_settings(10, false)));
    let mine = event("$own", "@em:example.org", "Fine", true);
    let _ = state.edit(&mine);
    state.editor.set_text("one two three four five");
    state.text_replaced();
    assert!(state.split_exceeds);
    assert_eq!(state.split_preview, 0);
    send(&mut state);
    let cmds = messages(&mut state);
    assert!(
        matches!(cmds.as_slice(), [TimelineCmd::Edit { body, .. }] if body == "one two three four five"),
        "{cmds:?}"
    );
}

#[test]
fn feature_off_sends_one_message() {
    let mut state = open();
    state.set_split_settings(None);
    type_text(&mut state, "one two three four five");
    send(&mut state);
    let cmds = messages(&mut state);
    assert_eq!(cmds.len(), 1, "{cmds:?}");
    assert!(
        matches!(&cmds[0], TimelineCmd::SendText { body, .. } if body == "one two three four five")
    );
}

fn other() -> RoomId {
    RoomId::from("!other:example.org")
}

fn answer(state: &mut State, request: RequestId, room: RoomId) {
    let _ = state.on_event(&Event::Timeline(TimelineEvt::Queued { request, room }));
}

fn refuse(state: &mut State, request: RequestId) {
    let _ = state.on_event(&Event::Error {
        area: Area::Timeline,
        request: Some(request),
        kind: ErrorKind::Other("refused".to_owned()),
    });
}

/// Sends a text in several parts from `state`, and gives the request of the first.
fn send_split(state: &mut State) -> RequestId {
    state.set_split_settings(Some(split_settings(10, false)));
    type_text(state, "one two three four five");
    send(state);
    let cmds = messages(state);
    let (request, _) = State::timeline_part(cmds.first().expect("a part")).expect("a part");
    request
}

/// Answers every part and file as it comes, and gives them all.
fn send_rest(state: &mut State, first: RequestId) -> Vec<TimelineCmd> {
    let mut sent = Vec::new();
    answer(state, first, room());
    loop {
        let cmds = messages(state);
        if cmds.is_empty() {
            return sent;
        }
        for cmd in cmds {
            let request = match &cmd {
                TimelineCmd::SendAttachment { request, .. } => *request,
                cmd => State::timeline_part(cmd).expect("a part").0,
            };
            answer(state, request, room());
            sent.push(cmd);
        }
    }
}

#[test]
fn a_split_message_goes_out_whole_after_the_room_is_left() {
    let mut state = open();
    let root = EventId::from("$root");
    state.set_thread(Some(room()), Some(root.clone()));
    let _ = state.add_attachment(Attachment::new("a.txt", "text/plain", vec![1]));
    let first = send_split(&mut state);
    state.set_room(Some(other()));
    let sent = send_rest(&mut state, first);
    assert!(sent.len() > 2, "{sent:?}");
    let (file, parts) = sent.split_last().expect("something was sent");
    assert!(
        matches!(file, TimelineCmd::SendAttachment { room: of, thread, name, .. }
            if *of == room() && thread.as_ref() == Some(&root) && name == "a.txt"),
        "{file:?}"
    );
    for part in parts {
        assert!(
            matches!(part, TimelineCmd::SendThreadText { room: of, root: thread, .. }
                if *of == room() && *thread == root),
            "{part:?}"
        );
    }
    assert!(state.splits.is_empty());
    assert!(
        state.editor.is_empty(),
        "nothing of it is in the other room"
    );
}

#[test]
fn a_split_message_does_not_hold_the_other_rooms() {
    let mut state = open();
    let first = send_split(&mut state);
    state.set_room(Some(other()));
    let second = send_split(&mut state);
    assert_eq!(state.splits.len(), 2);
    let rooms = |cmds: Vec<TimelineCmd>| -> Vec<RoomId> {
        cmds.into_iter()
            .map(|cmd| match cmd {
                TimelineCmd::SendText { room, .. } => room,
                other => panic!("a part expected: {other:?}"),
            })
            .collect()
    };
    answer(&mut state, first, room());
    assert_eq!(rooms(messages(&mut state)), [room()]);
    answer(&mut state, second, other());
    assert_eq!(rooms(messages(&mut state)), [other()]);
}

#[test]
fn a_message_that_fails_after_the_room_is_left_goes_to_its_draft() {
    let mut state = open();
    let _ = state.add_attachment(Attachment::new("a.txt", "text/plain", vec![1]));
    let first = send_split(&mut state);
    state.set_room(Some(other()));
    let _ = load_request(&mut state);
    refuse(&mut state, first);
    let load = load_request(&mut state);
    let _ = state.on_event(&draft_answer(
        load,
        &room(),
        None,
        Some(new_message("before")),
    ));
    assert!(state.editor.is_empty(), "the other room is shown");
    let draft = saved_draft(&mut state).expect("the draft of the room");
    assert!(draft.text.starts_with("before\n\none"), "{draft:?}");
    assert!(draft.text.ends_with("five"), "{draft:?}");
    // The file comes back with the room.
    state.set_room(Some(room()));
    let load = load_request(&mut state);
    let _ = state.on_event(&draft_answer(load, &room(), None, Some(draft.clone())));
    assert_eq!(state.editor.text(), draft.text);
    assert_eq!(state.editor.attachments().len(), 1);
    assert!(state.unsent.is_empty());
}

#[test]
fn a_message_that_fails_as_its_room_comes_back_waits_for_the_draft() {
    let mut state = open();
    let first = send_split(&mut state);
    state.set_room(Some(other()));
    state.set_room(Some(room()));
    let load = load_request(&mut state);
    refuse(&mut state, first);
    assert!(state.editor.is_empty());
    let _ = state.on_event(&draft_answer(
        load,
        &room(),
        None,
        Some(new_message("before")),
    ));
    let text = state.editor.text();
    assert!(
        text.starts_with("before\n\none") && text.ends_with("five"),
        "{text:?}"
    );
}

#[test]
fn what_failed_to_go_out_is_not_put_in_an_edit() {
    let mut state = open();
    let first = send_split(&mut state);
    let _ = state.edit(&event("$own", "@em:example.org", "Fine", true));
    refuse(&mut state, first);
    assert_eq!(state.editor.text(), "Fine");
    let _ = state.update(Message::CancelMode);
    assert!(state.editor.text().ends_with("five"));
}

#[test]
fn every_part_and_file_not_answered_is_handed_over_with_the_account() {
    let mut state = open();
    let _ = state.add_attachment(Attachment::new("a.txt", "text/plain", vec![1]));
    let first = send_split(&mut state);
    state.send_all_waiting();
    state.set_room(None);
    let parts = messages(&mut state)
        .iter()
        .filter_map(State::timeline_part)
        .count();
    let unanswered = state.take_unanswered();
    // The first part was sent before.
    assert_eq!(unanswered.len(), parts + 2);
    let refused = Event::Error {
        area: Area::Timeline,
        request: Some(first),
        kind: ErrorKind::Other("no".to_owned()),
    };
    let first = unanswered
        .into_iter()
        .find(|sent| sent.answered_by(&refused));
    let Some(Sent::Text { room: of, text, .. }) = first.map(Unanswered::into_sent) else {
        panic!("the first part");
    };
    assert_eq!(of, room());
    assert!(text.starts_with("one"), "{text}");
    assert!(state.take_unanswered().is_empty());
}

#[test]
fn leaving_the_account_sends_all_that_waits() {
    let mut state = open();
    let _ = state.add_attachment(Attachment::new("a.txt", "text/plain", vec![1]));
    let _ = send_split(&mut state);
    state.send_all_waiting();
    let sent = messages(&mut state);
    assert!(sent.len() > 2, "{sent:?}");
    assert!(matches!(
        sent.last(),
        Some(TimelineCmd::SendAttachment { .. })
    ));
    let _ = state.on_event(&Event::Session(SessionEvt::LoggedOut { request: None }));
    assert!(
        state
            .take_intents()
            .iter()
            .all(|i| matches!(i, Intent::Sent))
    );
}

#[test]
fn two_messages_that_fail_in_a_room_left_both_go_to_its_draft() {
    let mut state = open();
    // Split messages of one room are not sent together: the second is one that waited.
    let first = send_split(&mut state);
    state.set_room(Some(other()));
    refuse(&mut state, first);
    let load = load_request(&mut state);
    state.splits.push(SplitSend {
        room: room(),
        thread: None,
        waiting: VecDeque::new(),
        in_flight: Some(PendingPart {
            request: RequestId::next(),
            body: "second".to_owned(),
        }),
        files: Vec::new(),
        reply_to: None,
    });
    let second = state.splits[0].in_flight.clone().expect("a part").request;
    refuse(&mut state, second);
    assert!(drafts(&mut state).is_empty(), "one load for both");
    let stored = Some(new_message("before"));
    let _ = state.on_event(&draft_answer(load, &room(), None, stored));
    let draft = saved_draft(&mut state).expect("the draft of the room");
    assert!(draft.text.starts_with("before\n\none"), "{draft:?}");
    assert!(draft.text.ends_with("five\n\nsecond"), "{draft:?}");
    assert!(state.unsent.is_empty());
}

#[test]
fn a_text_that_waited_for_an_edit_goes_to_the_draft_with_the_account() {
    let mut state = open();
    let first = send_split(&mut state);
    let _ = state.edit(&event("$own", "@em:example.org", "Fine", true));
    refuse(&mut state, first);
    state.send_all_waiting();
    state.set_room(None);
    let load = load_request(&mut state);
    let texts = state.take_unsent_texts();
    assert!(state.unsent.is_empty());
    let [text] = <[UnsentText; 1]>::try_from(texts).ok().expect("one text");
    let answer = draft_answer(load, &room(), None, Some(new_message("before")));
    assert!(text.awaits(&answer));
    let Some(Command::Timeline(TimelineCmd::SaveDraft {
        room: of,
        draft: Some(draft),
        ..
    })) = text.added_to(&answer)
    else {
        panic!("a save");
    };
    assert_eq!(of, room());
    assert!(draft.text.starts_with("before\n\none"), "{draft:?}");
}

/// Whether the composer asked to tell the user something.
fn told(state: &mut State) -> bool {
    state
        .take_intents()
        .iter()
        .any(|intent| matches!(intent, Intent::Notify(_)))
}

/// Types and sends `text` in one piece, and gives the request.
fn send_whole(state: &mut State, text: &str) -> RequestId {
    type_text(state, text);
    send(state);
    let cmds = messages(state);
    State::timeline_part(cmds.first().expect("a text"))
        .expect("a text")
        .0
}

#[test]
fn a_refused_text_is_back_as_typed_and_told() {
    let mut state = open();
    let request = send_whole(&mut state, "/me waves");
    assert!(state.editor.is_empty());
    refuse(&mut state, request);
    assert_eq!(state.editor.text(), "/me waves");
    assert!(told(&mut state));
}

#[test]
fn a_queued_text_is_forgotten() {
    let mut state = open();
    let request = send_whole(&mut state, "hello");
    answer(&mut state, request, room());
    refuse(&mut state, request);
    assert!(state.editor.is_empty());
    assert!(state.sent_texts.is_empty() && !told(&mut state));
}

#[test]
fn a_text_refused_after_the_room_was_left_goes_to_its_draft() {
    let mut state = open();
    let request = send_whole(&mut state, "hello");
    state.set_room(Some(other()));
    refuse(&mut state, request);
    assert!(state.editor.is_empty(), "never in another room");
    let load = load_request(&mut state);
    let _ = state.on_event(&draft_answer(load, &room(), None, None));
    let draft = saved_draft(&mut state).expect("the draft of the room");
    assert_eq!(draft.text, "hello");
}

#[test]
fn a_refused_edit_is_back_and_told() {
    let mut state = open();
    let _ = state.edit(&event("$own", "@em:example.org", "Fine", true));
    state.editor.set_text("Finer");
    state.text_replaced();
    send(&mut state);
    let cmds = timeline(&mut state);
    let edit = cmds.iter().find_map(|cmd| match cmd {
        TimelineCmd::Edit { request, .. } => Some(*request),
        _ => None,
    });
    // The draft of the room comes back first, and is kept.
    let load = cmds.iter().find_map(|cmd| match cmd {
        TimelineCmd::LoadDraft { request, .. } => Some(*request),
        _ => None,
    });
    refuse(&mut state, edit.expect("an edit"));
    let stored = Some(new_message("before"));
    let answer = draft_answer(load.expect("a load"), &room(), None, stored);
    let _ = state.on_event(&answer);
    assert_eq!(state.editor.text(), "before\n\nFiner");
    assert!(told(&mut state));
}
