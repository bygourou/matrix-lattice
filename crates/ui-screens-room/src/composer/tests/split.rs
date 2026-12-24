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
    assert!(state.part_in_flight.is_some());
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
    assert!(state.part_in_flight.is_none());
    assert!(state.parts_waiting.is_empty());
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
    assert!(state.part_in_flight.is_none());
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
