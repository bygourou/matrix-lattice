use super::*;

#[test]
fn submit_sends_text_to_open_room() {
    let mut state = open();
    type_text(&mut state, "hello");
    send(&mut state);
    let cmds = messages(&mut state);
    let [
        TimelineCmd::SendText {
            room: sent_to,
            body,
            format,
            kind,
            ..
        },
    ] = cmds.as_slice()
    else {
        panic!("one text expected: {cmds:?}");
    };
    assert_eq!(sent_to, &room());
    assert_eq!(body, "hello");
    assert_eq!(*format, TextFormat::Markdown);
    assert_eq!(*kind, TextKind::Text);
    assert!(state.editor.is_empty());
}

#[test]
fn submit_cleans_urls_only_when_the_mod_is_on() {
    let sent = |on: bool| {
        let mut state = open();
        state.set_clean_urls(on);
        type_text(&mut state, "see https://example.com/a?utm_source=x&id=1");
        send(&mut state);
        match messages(&mut state).as_slice() {
            [TimelineCmd::SendText { body, .. }] => body.clone(),
            other => panic!("one text expected: {other:?}"),
        }
    };
    assert_eq!(sent(true), "see https://example.com/a?id=1");
    assert_eq!(sent(false), "see https://example.com/a?utm_source=x&id=1");
}

/// A plain rule of the Text replace mod, compiled as the app gives it to the composer.
pub(super) fn text_rule(pattern: &str, replacement: &str) -> Vec<extras::text_mods::CompiledRule> {
    let rule = lattice_core::api::extras::TextRule {
        id: 1,
        pattern: lattice_core::api::extras::RuleText(pattern.to_owned()),
        replacement: lattice_core::api::extras::RuleText(replacement.to_owned()),
        regex: false,
        enabled: true,
    };
    let (compiled, failures) = extras::text_mods::compile(&[rule]);
    assert!(failures.is_empty(), "{failures:?}");
    compiled
}

#[test]
fn submit_applies_text_rules_before_cleaning_urls() {
    // The rule makes the tracking parameter appear: it is cleaned only if the rules ran first.
    let mut state = open();
    state.set_clean_urls(true);
    state.set_text_rules(text_rule("ref=", "utm_source="));
    type_text(&mut state, "see https://example.com/a?ref=x");
    send(&mut state);
    match messages(&mut state).as_slice() {
        [TimelineCmd::SendText { body, .. }] => assert_eq!(body, "see https://example.com/a"),
        other => panic!("one text expected: {other:?}"),
    }
}

#[test]
fn no_rules_means_the_text_is_sent_as_typed() {
    // The composer applies only the rules it is given. The feature gate is the Text replace
    // mod's: it gives no rule while the feature is off (see its `compiled`).
    let mut state = open();
    state.set_text_rules(text_rule("teh", "the"));
    state.set_text_rules(Vec::new());
    type_text(&mut state, "teh cat");
    send(&mut state);
    match messages(&mut state).as_slice() {
        [TimelineCmd::SendText { body, .. }] => assert_eq!(body, "teh cat"),
        other => panic!("one text expected: {other:?}"),
    }
}

#[test]
fn text_rules_never_rewrite_a_markdown_pill_link() {
    let mut state = open();
    state.set_prefs(DisplayPrefs {
        use_markdown: true,
        ..DisplayPrefs::default()
    });
    state.set_text_rules(text_rule("example.org", "example.com"));
    pick_alice(&mut state, "hi @al");
    type_text(&mut state, "see example.org");
    send(&mut state);
    match messages(&mut state).as_slice() {
        [TimelineCmd::SendText { body, format, .. }] => {
            assert_eq!(
                body,
                "hi [Alice](https://matrix.to/#/@alice:example.org) see example.com"
            );
            assert_eq!(*format, TextFormat::Markdown);
        }
        other => panic!("one text expected: {other:?}"),
    }
}

#[test]
fn text_rules_apply_to_a_plain_message_with_a_pill() {
    let mut state = open();
    state.set_prefs(DisplayPrefs {
        use_markdown: false,
        ..DisplayPrefs::default()
    });
    state.set_text_rules(text_rule("teh", "the"));
    pick_alice(&mut state, "hi @al");
    type_text(&mut state, " teh");
    send(&mut state);
    match messages(&mut state).as_slice() {
        [TimelineCmd::SendText { body, format, .. }] => {
            assert!(
                body.contains("href=\"https://matrix.to/#/@alice:example.org\""),
                "{body}"
            );
            assert!(body.ends_with(" the"), "{body}");
            assert_eq!(*format, TextFormat::Html);
        }
        other => panic!("one text expected: {other:?}"),
    }
}

#[test]
fn text_rules_do_not_change_an_edit() {
    let mut state = open();
    state.set_text_rules(text_rule("x", "xy"));
    let mine = event("$own", "@em:example.org", "Fine", true);
    let _ = state.edit(&mine);
    state.editor.set_text("xy");
    send(&mut state);
    match messages(&mut state).as_slice() {
        [TimelineCmd::Edit { body, .. }] => assert_eq!(body, "xy"),
        other => panic!("one edit expected: {other:?}"),
    }
}

#[test]
fn rules_that_leave_nothing_keep_the_text_and_send_nothing() {
    let mut state = open();
    state.set_text_rules(text_rule("teh", ""));
    type_text(&mut state, "teh");
    send(&mut state);
    assert!(messages(&mut state).is_empty());
    assert_eq!(state.editor.text(), "teh");
    assert_eq!(state.command_error, Some(CommandError::RulesLeftNothing));
}

#[test]
fn submit_with_attachment_anonymises_when_on() {
    let sent = |on: bool| {
        let mut state = open();
        state.set_anonymise_uploads(on);
        let _ = state.add_attachment(Attachment::new("holiday.txt", "text/plain", vec![1, 2]));
        send(&mut state);
        attachments_sent(&mut state)
    };
    let renamed = sent(true);
    assert_eq!(renamed.len(), 1, "{renamed:?}");
    assert_ne!(renamed[0].0, "holiday.txt");
    assert!(renamed[0].0.ends_with(".txt"), "{renamed:?}");
    assert_eq!(sent(false), vec![("holiday.txt".to_owned(), None)]);
}

#[test]
fn a_send_asks_for_the_scroll_to_bottom_only_when_the_switch_is_on() {
    let mut state = open();
    state.set_prefs(DisplayPrefs {
        scroll_to_bottom_on_send: true,
        ..DisplayPrefs::default()
    });
    type_text(&mut state, "hello");
    send(&mut state);
    assert!(matches!(state.take_intents().as_slice(), [Intent::Sent]));

    state.set_prefs(DisplayPrefs {
        scroll_to_bottom_on_send: false,
        ..DisplayPrefs::default()
    });
    type_text(&mut state, "again");
    send(&mut state);
    assert!(state.take_intents().is_empty());
}

#[test]
fn me_prefix_sends_emote() {
    let mut state = open();
    type_text(&mut state, "/me waves");
    send(&mut state);
    let cmds = messages(&mut state);
    assert!(
        matches!(
            cmds.as_slice(),
            [TimelineCmd::SendText { body, kind: TextKind::Emote, .. }] if body == "waves"
        ),
        "{cmds:?}"
    );
}

#[test]
fn submit_without_room_sends_nothing() {
    let mut state = State::default();
    state.on_out(Out::Submit {
        text: "hi".to_owned(),
        format: TextFormat::Markdown,
        attachments: Vec::new(),
    });
    assert!(state.take_outbox().is_empty());
    assert!(state.take_intents().is_empty());

    // Even with text in the widget (set without the input), a send goes nowhere.
    state.editor.set_text("hi");
    send(&mut state);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn reply_mode_sends_reply_then_resets() {
    let mut state = open();
    let _ = state.reply_to(&event(
        "$alice",
        "@alice:example.org",
        "Hi, how are you?",
        false,
    ));
    assert!(matches!(
        &state.mode,
        Mode::Reply { sender, excerpt, .. } if sender == "alice:example.org" && excerpt == "Hi, how are you?"
    ));
    type_text(&mut state, "fine");
    send(&mut state);
    let cmds = messages(&mut state);
    let [TimelineCmd::Reply { to, body, kind, .. }] = cmds.as_slice() else {
        panic!("one reply expected: {cmds:?}");
    };
    assert_eq!(to, &EventId::from("$alice"));
    assert_eq!(body, "fine");
    assert_eq!(*kind, TextKind::Text);
    assert_eq!(state.mode, Mode::Normal);
    assert!(state.editor.is_empty());
}

#[test]
fn edit_with_pending_attachment_shows_a_notice_and_does_not_start() {
    let mut state = open();
    let _ = state.add_attachment(Attachment::new("a.txt", "text/plain", vec![1]));
    let _ = state.edit(&event("$own", "@em:example.org", "Fine", true));
    assert_eq!(state.mode, Mode::Normal);
    assert_eq!(state.command_error, Some(CommandError::EditWithAttachments));
    assert!(state.command_error_view().is_some());
}

#[test]
fn edit_mode_sends_edit_with_key() {
    let mut state = open();
    let mine = event("$own", "@em:example.org", "Fine", true);
    let _ = state.edit(&mine);
    assert_eq!(state.editor.text(), "Fine");
    state.editor.set_text("Fine, thanks");
    send(&mut state);
    let cmds = messages(&mut state);
    let [
        TimelineCmd::Edit {
            key, body, format, ..
        },
    ] = cmds.as_slice()
    else {
        panic!("one edit expected: {cmds:?}");
    };
    assert_eq!(key, &EventKey::Remote(EventId::from("$own")));
    assert_eq!(body, "Fine, thanks");
    assert_eq!(*format, TextFormat::Plain);
    assert_eq!(state.mode, Mode::Normal);
    assert!(state.editor.is_empty());
}

#[test]
fn edit_of_a_formatted_message_keeps_a_formatted_format() {
    let mut state = open();
    let mine = formatted("$own", "Fine", "<strong>Fine</strong>");
    let _ = state.edit(&mine);
    assert_eq!(state.editor.format(), TextFormat::Markdown);
    state.editor.set_text("Fine, **thanks**");
    send(&mut state);
    let cmds = messages(&mut state);
    assert!(
        matches!(
            cmds.as_slice(),
            [TimelineCmd::Edit {
                body,
                format: TextFormat::Markdown,
                ..
            }] if body == "Fine, **thanks**"
        ),
        "{cmds:?}"
    );
    // The default format is back once the edit is sent.
    assert_eq!(state.editor.format(), TextFormat::Markdown);
}

#[test]
fn edit_of_a_plain_message_stays_plain() {
    let mut state = open();
    let mine = event("$own", "@em:example.org", "Fine", true);
    let _ = state.edit(&mine);
    assert_eq!(state.editor.format(), TextFormat::Plain);
    state.editor.set_text("Fine, *thanks*");
    send(&mut state);
    let cmds = messages(&mut state);
    assert!(
        matches!(
            cmds.as_slice(),
            [TimelineCmd::Edit {
                body,
                format: TextFormat::Plain,
                ..
            }] if body == "Fine, *thanks*"
        ),
        "{cmds:?}"
    );
}

#[test]
fn edit_ignores_non_editable_event() {
    let mut state = open();
    let _ = state.edit(&event("$alice", "@alice:example.org", "Hi", false));
    assert_eq!(state.mode, Mode::Normal);
    assert!(state.editor.is_empty());
    send(&mut state);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn set_room_clears_text_and_banner() {
    let mut state = open();
    let _ = state.reply_to(&event("$alice", "@alice:example.org", "Hi", false));
    type_text(&mut state, "draft");
    let other = RoomId::from("!other:example.org");
    state.set_room(Some(other.clone()));
    assert!(state.editor.is_empty());
    assert_eq!(state.mode, Mode::Normal);
    assert_eq!(state.room(), Some(&other));
    // The typing notice of the old room is stopped there.
    let cmds = timeline(&mut state);
    assert!(
        cmds.iter().any(|cmd| matches!(
            cmd,
            TimelineCmd::SetTyping { room: sent, typing: false } if *sent == room()
        )),
        "{cmds:?}"
    );
}

#[test]
fn typing_on_each_change_then_off_on_send() {
    let mut state = open();
    type_text(&mut state, "ab");
    let typing = timeline(&mut state);
    assert!(
        !typing.is_empty()
            && typing
                .iter()
                .all(|cmd| matches!(cmd, TimelineCmd::SetTyping { typing: true, .. })),
        "{typing:?}"
    );
    type_text(&mut state, "c");
    assert!(matches!(
        timeline(&mut state).as_slice(),
        [TimelineCmd::SetTyping { typing: true, .. }]
    ));

    send(&mut state);
    let cmds = timeline(&mut state);
    let stops = cmds
        .iter()
        .filter(|cmd| matches!(cmd, TimelineCmd::SetTyping { typing: false, .. }))
        .count();
    assert_eq!(stops, 1, "{cmds:?}");
    assert!(
        cmds.iter()
            .any(|cmd| matches!(cmd, TimelineCmd::SendText { .. }))
    );
}

/// Spaces and line breaks are nothing to send: the send button stays off, Enter sends nothing and
/// keeps the text, and any other character enables the button.
#[test]
fn whitespace_only_text_disables_send_and_keeps_the_text() {
    let mut state = open();
    type_text(&mut state, "  \n ");
    assert!(!crate::screens::composer::view::send_enabled(
        &state.editor,
        false
    ));
    send(&mut state);
    assert!(messages(&mut state).is_empty());
    assert_eq!(state.editor.text(), "  \n ");

    type_text(&mut state, "x");
    assert!(crate::screens::composer::view::send_enabled(
        &state.editor,
        false
    ));
}
