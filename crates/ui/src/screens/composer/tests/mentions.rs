use super::*;

pub(super) const WAVING: &str = "\u{1F44B}";
pub(super) const JOY: &str = "\u{1F602}";

/// The completions the composer asked the app for, oldest first.
pub(super) fn asked(state: &mut State) -> Vec<(autocomplete::Kind, String)> {
    state
        .take_intents()
        .into_iter()
        .filter_map(|intent| match intent {
            Intent::Suggest { kind, query } => Some((kind, query)),
            _ => None,
        })
        .collect()
}

pub(super) fn alice() -> Member {
    Member {
        id: UserId::from("@alice:example.org"),
        display_name: Some("Alice".to_owned()),
        avatar: None,
        power_level: 0,
        state: MemberState::Joined,
    }
}

#[test]
fn typing_at_sign_pushes_suggest_intent() {
    let mut state = open();
    type_text(&mut state, "hi @al");
    assert_eq!(
        asked(&mut state).last(),
        Some(&(autocomplete::Kind::User, "al".to_owned()))
    );
}

#[test]
fn accepted_item_replaces_trigger() {
    let mut state = open();
    type_text(&mut state, "hi @al");
    let _ = asked(&mut state);
    state.suggest(autocomplete::Kind::User, "al".to_owned(), &[alice()], &[]);
    let _ = state.update(Message::Autocomplete(autocomplete::Message::Pick(0)));
    assert_eq!(state.editor.text(), "hi Alice ");
    assert!(!state.autocomplete.is_open());
}

#[test]
fn at_room_row_leads_the_list_and_inserts_at_room_text() {
    let mut state = open();
    type_text(&mut state, "hi @");
    let _ = asked(&mut state);
    state.suggest(autocomplete::Kind::User, String::new(), &[alice()], &[]);
    let _ = state.update(Message::Autocomplete(autocomplete::Message::Pick(0)));
    assert_eq!(state.editor.text(), "hi @room ");
    assert!(state.pills.is_empty());
}

#[test]
fn picked_at_room_is_chipped_in_plain_mode() {
    let mut state = open();
    type_text(&mut state, "q6-9 ping @");
    let _ = asked(&mut state);
    state.suggest(autocomplete::Kind::User, String::new(), &[alice()], &[]);
    let _ = state.update(Message::Autocomplete(autocomplete::Message::Pick(0)));
    assert_eq!(state.editor.text(), "q6-9 ping @room ");
    let chips = state.editor.decorations(PILLS);
    assert_eq!(chips.len(), 1, "{:?}", state.editor.text());
    assert_eq!(chips[0].range, 10..15);
    assert!(state.pills.is_empty());
}

#[test]
fn at_room_row_is_offered_for_a_prefix_of_room_only() {
    let mut state = open();
    type_text(&mut state, "hi @ro");
    let _ = asked(&mut state);
    state.suggest(autocomplete::Kind::User, "ro".to_owned(), &[alice()], &[]);
    let _ = state.update(Message::Autocomplete(autocomplete::Message::Pick(0)));
    assert_eq!(state.editor.text(), "hi @room ");

    let mut state = open();
    type_text(&mut state, "hi @zz");
    let _ = asked(&mut state);
    state.suggest(autocomplete::Kind::User, "zz".to_owned(), &[alice()], &[]);
    let _ = state.update(Message::Autocomplete(autocomplete::Message::Pick(0)));
    assert_eq!(state.editor.text(), "hi @zz");
}

#[test]
fn mention_at_start_gets_trailing_colon_when_pref_on() {
    let mut state = open();
    state.set_prefs(DisplayPrefs {
        insert_trailing_colon: true,
        ..DisplayPrefs::default()
    });
    type_text(&mut state, "@al");
    let _ = asked(&mut state);
    state.suggest(autocomplete::Kind::User, "al".to_owned(), &[alice()], &[]);
    let _ = state.update(Message::Autocomplete(autocomplete::Message::Pick(0)));
    assert_eq!(state.editor.text(), "Alice: ");
}

#[test]
fn mention_mid_text_gets_space_only_when_pref_on() {
    let mut state = open();
    state.set_prefs(DisplayPrefs {
        insert_trailing_colon: true,
        ..DisplayPrefs::default()
    });
    type_text(&mut state, "hi @al");
    let _ = asked(&mut state);
    state.suggest(autocomplete::Kind::User, "al".to_owned(), &[alice()], &[]);
    let _ = state.update(Message::Autocomplete(autocomplete::Message::Pick(0)));
    assert_eq!(state.editor.text(), "hi Alice ");
}

#[test]
fn mention_at_start_gets_space_only_when_pref_off() {
    let mut state = open();
    state.set_prefs(DisplayPrefs {
        insert_trailing_colon: false,
        ..DisplayPrefs::default()
    });
    type_text(&mut state, "@al");
    let _ = asked(&mut state);
    state.suggest(autocomplete::Kind::User, "al".to_owned(), &[alice()], &[]);
    let _ = state.update(Message::Autocomplete(autocomplete::Message::Pick(0)));
    assert_eq!(state.editor.text(), "Alice ");
}

/// Types `text`, which ends with the trigger `@al`, and picks Alice from the popup.
pub(super) fn pick_alice(state: &mut State, text: &str) {
    type_text(state, text);
    let _ = asked(state);
    state.suggest(autocomplete::Kind::User, "al".to_owned(), &[alice()], &[]);
    let _ = state.update(Message::Autocomplete(autocomplete::Message::Pick(0)));
}

#[test]
fn accepting_user_inserts_display_name_pill() {
    let mut state = open();
    pick_alice(&mut state, "hi @al");
    assert_eq!(state.editor.text(), "hi Alice ");
    let pills = state.editor.decorations(PILLS);
    assert_eq!(pills.len(), 1);
    assert_eq!(pills[0].range, 3..8);
    assert!(matches!(pills[0].severity, Severity::Info));
    assert!(matches!(pills[0].stroke, Stroke::Chip));
    assert_eq!(state.pills.len(), 1);
}

fn general_room() -> RoomSummary {
    RoomSummary {
        id: RoomId::from("!general:example.org"),
        name: "General".to_owned(),
        avatar: None,
        last_message: None,
        timestamp_ms: None,
        unread_count: 0,
        highlight_count: 0,
        marked_unread: false,
        is_dm: false,
        is_encrypted: false,
        is_favourite: false,
        is_low_priority: false,
        is_space: false,
        member_count: 2,
        membership: lattice_core::api::rooms::Membership::Joined,
        topic: None,
    }
}

#[test]
fn accepting_room_inserts_its_name_as_a_pill_to_the_room_id() {
    let mut state = open();
    type_text(&mut state, "see #gen");
    let _ = asked(&mut state);
    state.suggest(
        autocomplete::Kind::Room,
        "gen".to_owned(),
        &[],
        &[general_room()],
    );
    let _ = state.update(Message::Autocomplete(autocomplete::Message::Pick(0)));
    assert_eq!(state.editor.text(), "see General ");
    let pills = state.editor.decorations(PILLS);
    assert_eq!(pills.len(), 1, "the room is a pill");
    assert_eq!(pills[0].range, 4..11);
    let linked: Vec<&str> = state
        .pills
        .values()
        .map(|pill| pill.user.as_str())
        .collect();
    assert_eq!(linked, ["!general:example.org"]);
}

#[test]
fn accepting_user_without_name_inserts_id() {
    let mut state = open();
    let bob = Member {
        id: UserId::from("@bob:example.org"),
        display_name: None,
        avatar: None,
        power_level: 0,
        state: MemberState::Joined,
    };
    type_text(&mut state, "hi @bo");
    let _ = asked(&mut state);
    state.suggest(autocomplete::Kind::User, "bo".to_owned(), &[bob], &[]);
    let _ = state.update(Message::Autocomplete(autocomplete::Message::Pick(0)));
    assert_eq!(state.editor.text(), "hi @bob:example.org ");
    let pills = state.editor.decorations(PILLS);
    assert_eq!(pills.len(), 1);
    assert_eq!(pills[0].range, 3..19);
}

#[test]
fn send_markdown_turns_pill_into_link() {
    let mut state = open();
    state.set_prefs(DisplayPrefs {
        use_markdown: true,
        ..DisplayPrefs::default()
    });
    pick_alice(&mut state, "hi @al");
    send(&mut state);
    let cmds = messages(&mut state);
    let [TimelineCmd::SendText { body, format, .. }] = cmds.as_slice() else {
        panic!("{cmds:?}");
    };
    assert_eq!(
        body.as_str(),
        "hi [Alice](https://matrix.to/#/@alice:example.org)"
    );
    assert_eq!(*format, TextFormat::Markdown);
}

#[test]
fn send_plain_turns_pill_into_html_link() {
    let mut state = open();
    state.set_prefs(DisplayPrefs {
        use_markdown: false,
        ..DisplayPrefs::default()
    });
    pick_alice(&mut state, "a <b> @al");
    send(&mut state);
    let cmds = messages(&mut state);
    let [TimelineCmd::SendText { body, format, .. }] = cmds.as_slice() else {
        panic!("{cmds:?}");
    };
    assert_eq!(
        body.as_str(),
        "a &lt;b&gt; <a href=\"https://matrix.to/#/@alice:example.org\">Alice</a>"
    );
    assert_eq!(*format, TextFormat::Html);
}

#[test]
fn send_plain_multi_line_keeps_line_breaks_next_to_pill() {
    let mut state = open();
    state.set_prefs(DisplayPrefs {
        use_markdown: false,
        ..DisplayPrefs::default()
    });
    type_text(&mut state, "a <b>");
    let _ = state.update(Message::Editor(editor::Message::Edit(Action::Edit(
        Edit::Enter,
    ))));
    pick_alice(&mut state, "b @al");
    send(&mut state);
    let cmds = messages(&mut state);
    let [TimelineCmd::SendText { body, format, .. }] = cmds.as_slice() else {
        panic!("{cmds:?}");
    };
    assert_eq!(
        body.as_str(),
        "a &lt;b&gt;<br>b <a href=\"https://matrix.to/#/@alice:example.org\">Alice</a>"
    );
    assert_eq!(*format, TextFormat::Html);
}

#[test]
fn markdown_label_escapes_markup() {
    assert_eq!(markdown_label("Alice"), "Alice");
    assert_eq!(
        markdown_label(r"a*b_c`d~e[f]g\h"),
        r"a\*b\_c\`d\~e\[f\]g\\h"
    );
}

#[test]
fn html_escape_escapes_markup_and_quotes() {
    assert_eq!(
        html_escape(r#"a & <b> "c""#),
        "a &amp; &lt;b&gt; &quot;c&quot;"
    );
    assert_eq!(html_text("x<\ny"), "x&lt;<br>y");
}

#[test]
fn edited_pill_label_sends_plain_text() {
    let mut state = open();
    state.set_prefs(DisplayPrefs {
        use_markdown: true,
        ..DisplayPrefs::default()
    });
    pick_alice(&mut state, "hi @al");
    // The caret goes back into the label, and a letter goes in: "Alice " becomes "AlicXe ".
    for _ in 0..2 {
        let _ = state.update(Message::Editor(editor::Message::Edit(Action::Move(
            Motion::Left,
        ))));
    }
    type_text(&mut state, "X");
    send(&mut state);
    let cmds = messages(&mut state);
    let [TimelineCmd::SendText { body, format, .. }] = cmds.as_slice() else {
        panic!("{cmds:?}");
    };
    assert_eq!(body.as_str(), "hi AlicXe");
    assert_eq!(*format, TextFormat::Markdown);
}

#[test]
fn send_without_pill_unchanged() {
    let mut state = open();
    state.set_prefs(DisplayPrefs {
        use_markdown: true,
        ..DisplayPrefs::default()
    });
    // The ID typed by hand is not a pill.
    type_text(&mut state, "hi @alice:example.org");
    send(&mut state);
    let cmds = messages(&mut state);
    let [TimelineCmd::SendText { body, format, .. }] = cmds.as_slice() else {
        panic!("{cmds:?}");
    };
    assert_eq!(body.as_str(), "hi @alice:example.org");
    assert_eq!(*format, TextFormat::Markdown);
}

#[test]
fn pills_cleared_after_send() {
    let mut state = open();
    pick_alice(&mut state, "hi @al");
    send(&mut state);
    let _ = messages(&mut state);
    assert!(state.pills.is_empty());
    assert!(state.editor.decorations(PILLS).is_empty());
}

#[test]
fn plain_format_when_markdown_off() {
    let mut state = open();
    state.set_prefs(DisplayPrefs {
        use_markdown: false,
        ..DisplayPrefs::default()
    });
    type_text(&mut state, "hi");
    send(&mut state);
    let cmds = messages(&mut state);
    assert!(
        matches!(
            cmds.as_slice(),
            [TimelineCmd::SendText {
                format: TextFormat::Plain,
                ..
            }]
        ),
        "{cmds:?}"
    );
}

#[test]
fn no_typing_notice_when_sending_typing_off() {
    let mut state = open();
    state.set_prefs(DisplayPrefs {
        send_typing_notifications: false,
        ..DisplayPrefs::default()
    });
    type_text(&mut state, "ab");
    let cmds = timeline(&mut state);
    assert!(
        !cmds
            .iter()
            .any(|cmd| matches!(cmd, TimelineCmd::SetTyping { typing: true, .. })),
        "{cmds:?}"
    );
}

#[test]
fn typing_stopped_when_pref_turns_off() {
    let mut state = open();
    type_text(&mut state, "ab");
    let _ = timeline(&mut state);
    state.set_prefs(DisplayPrefs {
        send_typing_notifications: false,
        ..DisplayPrefs::default()
    });
    let cmds = timeline(&mut state);
    let stops = cmds
        .iter()
        .filter(|cmd| matches!(cmd, TimelineCmd::SetTyping { typing: false, .. }))
        .count();
    assert_eq!(stops, 1, "{cmds:?}");
    type_text(&mut state, "c");
    assert!(
        !timeline(&mut state)
            .iter()
            .any(|cmd| matches!(cmd, TimelineCmd::SetTyping { typing: true, .. }))
    );
}

#[test]
fn ctrl_enter_pref_reaches_editor() {
    let mut state = open();
    assert!(!state.editor.ctrl_enter_to_send());
    state.set_prefs(DisplayPrefs {
        ctrl_enter_to_send: true,
        ..DisplayPrefs::default()
    });
    assert!(state.editor.ctrl_enter_to_send());
}

#[test]
fn thread_composer_takes_ctrl_enter_pref() {
    let mut thread = State::for_thread();
    thread.set_prefs(DisplayPrefs {
        ctrl_enter_to_send: true,
        ..DisplayPrefs::default()
    });
    assert!(thread.editor.ctrl_enter_to_send());
}

#[test]
fn emoji_pref_off_closes_routing() {
    let mut state = open();
    type_text(&mut state, "hi :smi");
    assert_ne!(
        state.editor.autocomplete_routing(),
        autocomplete::Routing::Closed
    );
    state.set_prefs(DisplayPrefs {
        suggest_emoji: false,
        ..DisplayPrefs::default()
    });
    assert!(!state.autocomplete.is_open());
    assert_eq!(
        state.editor.autocomplete_routing(),
        autocomplete::Routing::Closed
    );
}

#[test]
fn format_pref_waits_for_edit_end() {
    // Cancelled edit: the pref applies once the edit is gone. The message is formatted, so
    // its edit is in Markdown whatever the pref says.
    let mut state = open();
    let mine = formatted("$own", "Fine", "<strong>Fine</strong>");
    let _ = state.edit(&mine);
    state.set_prefs(DisplayPrefs {
        use_markdown: false,
        ..DisplayPrefs::default()
    });
    assert_eq!(state.editor.format(), TextFormat::Markdown);
    let _ = state.update(Message::CancelMode);
    assert_eq!(state.editor.format(), TextFormat::Plain);

    // Sent edit: the edit keeps its format, then the pref applies to the next message.
    let mut state = open();
    let _ = state.edit(&mine);
    state.set_prefs(DisplayPrefs {
        use_markdown: false,
        ..DisplayPrefs::default()
    });
    state.editor.set_text("Fine, thanks");
    send(&mut state);
    let cmds = messages(&mut state);
    assert!(
        matches!(
            cmds.as_slice(),
            [TimelineCmd::Edit {
                format: TextFormat::Markdown,
                ..
            }]
        ),
        "{cmds:?}"
    );
    assert_eq!(state.editor.format(), TextFormat::Plain);
    type_text(&mut state, "hi");
    send(&mut state);
    let cmds = messages(&mut state);
    assert!(
        matches!(
            cmds.as_slice(),
            [TimelineCmd::SendText {
                format: TextFormat::Plain,
                ..
            }]
        ),
        "{cmds:?}"
    );
}

#[test]
fn mention_after_leading_spaces_gets_trailing_colon() {
    let mut state = open();
    state.set_prefs(DisplayPrefs {
        insert_trailing_colon: true,
        ..DisplayPrefs::default()
    });
    type_text(&mut state, "  @al");
    let _ = asked(&mut state);
    state.suggest(autocomplete::Kind::User, "al".to_owned(), &[alice()], &[]);
    let _ = state.update(Message::Autocomplete(autocomplete::Message::Pick(0)));
    assert_eq!(state.editor.text(), "  Alice: ");
}

#[test]
fn picked_emoji_inserts_and_records_recent() {
    let mut state = open();
    type_text(&mut state, "ab");
    let _ = state.update(Message::Editor(editor::Message::Edit(Action::Move(
        Motion::Left,
    ))));
    let _ = state.update(Message::TogglePicker);
    let (emoji, glyph) = emoji_picker::data::lookup(WAVING).expect("the waving hand");
    let _ = state.update(Message::Picker(emoji_picker::Message::Pick(
        emoji_picker::Cell { emoji, glyph },
    )));
    assert_eq!(state.editor.text(), format!("a{WAVING}b"));
    assert!(state.picker.is_none(), "a pick closes the picker");
    assert_eq!(state.recent, vec![WAVING.to_owned()]);
    let saved = state.take_outbox().iter().any(|cmd| {
        matches!(
            cmd,
            Command::Settings(SettingsCmd::Set { key, .. }) if key == RECENT_KEY
        )
    });
    assert!(saved, "the recents are saved");
}

#[test]
fn prefs_value_event_restores_recent_and_tone() {
    let mut state = State::default();
    state.load_prefs();
    let gets = state
        .take_outbox()
        .iter()
        .filter(|cmd| matches!(cmd, Command::Settings(SettingsCmd::Get { .. })))
        .count();
    assert_eq!(gets, 2);

    let _ = state.on_event(&Event::Settings(SettingsEvt::Value {
        request: RequestId::next(),
        key: RECENT_KEY.to_owned(),
        level: SettingLevel::Device,
        value: Some(serde_json::json!([WAVING, "not an emoji", WAVING])),
    }));
    let _ = state.on_event(&Event::Settings(SettingsEvt::Changed {
        key: TONE_KEY.to_owned(),
        level: SettingLevel::Device,
        value: Some(serde_json::json!(3)),
    }));
    assert_eq!(state.recent, vec![WAVING.to_owned()]);
    assert_eq!(state.tone, 3);

    // A value of the wrong type, or a tone out of range, keeps the saved one.
    for value in [
        serde_json::json!("loud"),
        serde_json::json!(6),
        serde_json::json!(255),
    ] {
        let _ = state.on_event(&Event::Settings(SettingsEvt::Changed {
            key: TONE_KEY.to_owned(),
            level: SettingLevel::Device,
            value: Some(value),
        }));
        assert_eq!(state.tone, 3);
    }

    // A recents value that is not a list keeps the saved recents.
    let _ = state.on_event(&Event::Settings(SettingsEvt::Changed {
        key: RECENT_KEY.to_owned(),
        level: SettingLevel::Device,
        value: Some(serde_json::json!("oops")),
    }));
    assert_eq!(state.recent, vec![WAVING.to_owned()]);
}

#[test]
fn tone_change_saves_the_tone() {
    let mut state = open();
    let _ = state.update(Message::TogglePicker);
    let _ = state.update(Message::Picker(emoji_picker::Message::Tone(2)));
    assert_eq!(state.tone, 2);
    let saved = state.take_outbox().iter().any(|cmd| {
        matches!(
            cmd,
            Command::Settings(SettingsCmd::Set { key, value, .. })
                if key.as_str() == TONE_KEY && *value == serde_json::json!(2)
        )
    });
    assert!(saved, "the tone is saved");
}

#[test]
fn picked_emoji_after_a_multibyte_char_goes_after_it() {
    let mut state = open();
    type_text(&mut state, "é");
    let _ = state.update(Message::TogglePicker);
    let (emoji, glyph) = emoji_picker::data::lookup(WAVING).expect("the waving hand");
    let _ = state.update(Message::Picker(emoji_picker::Message::Pick(
        emoji_picker::Cell { emoji, glyph },
    )));
    assert_eq!(state.editor.text(), format!("é{WAVING}"));
}

#[test]
fn recents_changed_while_the_picker_is_open_are_kept() {
    let mut state = open();
    type_text(&mut state, "ab");
    let _ = state.update(Message::TogglePicker);
    // Saved recents arrive while the picker is open: the picker keeps its own copy.
    let _ = state.on_event(&Event::Settings(SettingsEvt::Value {
        request: RequestId::next(),
        key: RECENT_KEY.to_owned(),
        level: SettingLevel::Device,
        value: Some(serde_json::json!([JOY])),
    }));
    let (emoji, glyph) = emoji_picker::data::lookup(WAVING).expect("the waving hand");
    let _ = state.update(Message::Picker(emoji_picker::Message::Pick(
        emoji_picker::Cell { emoji, glyph },
    )));
    assert_eq!(state.recent, vec![WAVING.to_owned(), JOY.to_owned()]);
}

#[test]
fn enter_with_rows_accepts_the_row_and_does_not_send() {
    let mut state = open();
    type_text(&mut state, "hi @al");
    let _ = asked(&mut state);
    state.suggest(autocomplete::Kind::User, "al".to_owned(), &[alice()], &[]);
    let _ = state.update(Message::Editor(editor::Message::Autocomplete(
        autocomplete::Key::Accept,
    )));
    assert_eq!(state.editor.text(), "hi Alice ");
    assert!(messages(&mut state).is_empty());
}

#[test]
fn send_with_rows_accepts_the_row_and_does_not_send() {
    let mut state = open();
    type_text(&mut state, "hi @al");
    let _ = asked(&mut state);
    state.suggest(autocomplete::Kind::User, "al".to_owned(), &[alice()], &[]);
    send(&mut state);
    assert_eq!(state.editor.text(), "hi Alice ");
    assert!(messages(&mut state).is_empty());
}

#[test]
fn accepting_a_row_raises_no_suggest_intent() {
    let mut state = open();
    type_text(&mut state, "hi @al");
    let _ = asked(&mut state);
    state.suggest(autocomplete::Kind::User, "al".to_owned(), &[alice()], &[]);
    let _ = state.update(Message::Autocomplete(autocomplete::Message::Pick(0)));
    assert!(asked(&mut state).is_empty());
}

#[test]
fn escape_keeps_the_popup_closed_while_typing_in_the_same_token() {
    let mut state = open();
    type_text(&mut state, "@al");
    assert!(state.autocomplete.is_open());
    let _ = state.update(Message::Editor(editor::Message::Autocomplete(
        autocomplete::Key::Dismiss,
    )));
    assert!(!state.autocomplete.is_open());
    type_text(&mut state, "i");
    assert!(!state.autocomplete.is_open());
}

#[test]
fn set_room_closes_picker() {
    let mut state = open();
    type_text(&mut state, "@al");
    let _ = state.update(Message::TogglePicker);
    assert!(state.picker.is_some());
    state.set_room(Some(RoomId::from("!other:example.org")));
    assert!(state.picker.is_none());
    assert!(!state.autocomplete.is_open());
}

#[test]
fn attach_hidden_in_edit_mode() {
    let mut state = open();
    assert!(state.can_attach());
    let _ = state.reply_to(&event("$alice", "@alice:example.org", "Hi", false));
    assert!(state.can_attach(), "a reply keeps the attach button");
    let _ = state.edit(&event("$own", "@em:example.org", "Fine", true));
    assert!(!state.can_attach());
    let _ = state.update(Message::ToggleAttachMenu);
    assert!(!state.attach_open, "the menu does not open in an edit");
}

#[test]
fn attach_in_thread_mode_offers_polls_only() {
    let mut state = open();
    state.set_thread(Some(room()), Some(EventId::from("$root")));
    assert!(state.can_attach());
    let _ = state.update(Message::ToggleAttachMenu);
    assert!(state.attach_open, "the menu opens in a thread");
    let _ = state.update(Message::CreatePoll);
    let intents = state.take_intents();
    assert!(
        matches!(intents.as_slice(), [Intent::CreatePoll]),
        "the poll is offered in a thread: {intents:?}"
    );
}

#[test]
fn submit_closes_attach_menu() {
    let mut state = open();
    let _ = state.update(Message::ToggleAttachMenu);
    assert!(state.attach_open);
    type_text(&mut state, "hi");
    send(&mut state);
    assert!(!state.attach_open);
}

#[test]
fn composer_default_uses_room_editor_id() {
    assert_eq!(State::default().editor.id(), editor::editor_id());
    assert_eq!(
        State::default().picker_field,
        emoji_picker::field_id(),
        "the room picker keeps its search field id"
    );
}

#[test]
fn thread_composer_has_its_own_editor_id() {
    let thread = State::for_thread();
    assert_eq!(thread.editor.id(), Id::new("thread.composer.input"));
    assert_ne!(thread.editor.id(), State::default().editor.id());
}

#[test]
fn thread_composer_returns_focus_task_after_emoji_pick() {
    let mut state = State::for_thread();
    state.set_thread(Some(room()), Some(EventId::from("$root")));
    let opened = state.update(Message::TogglePicker);
    assert!(
        opened.units() > 0,
        "opening the picker focuses its search field"
    );
    let (emoji, glyph) = emoji_picker::data::lookup(WAVING).expect("the waving hand");
    let picked = state.update(Message::Picker(emoji_picker::Message::Pick(
        emoji_picker::Cell { emoji, glyph },
    )));
    assert!(state.picker.is_none(), "a pick closes the picker");
    assert!(picked.units() > 0, "a pick focuses the thread editor again");
}

#[test]
fn thread_composer_returns_focus_task_after_closing_the_picker() {
    let mut state = State::for_thread();
    state.set_thread(Some(room()), Some(EventId::from("$root")));
    let _ = state.update(Message::TogglePicker);
    let closed = state.update(Message::TogglePicker);
    assert!(state.picker.is_none());
    assert!(
        closed.units() > 0,
        "closing the picker focuses the thread editor"
    );
}

#[test]
fn emoji_button_opens_the_picker_popover() {
    let mut state = open();
    let _ = state.update(Message::TogglePicker);
    assert!(state.picker.is_some(), "the emoji button opens the picker");
    let _ = state.update(Message::TogglePicker);
    assert!(state.picker.is_none(), "a second press closes it");
}

#[test]
fn popover_close_closes_the_picker_without_moving_focus() {
    let mut state = open();
    let _ = state.update(Message::TogglePicker);
    let closed = state.update(Message::PickerClose);
    assert!(state.picker.is_none(), "a press outside closes the picker");
    assert_eq!(
        closed.units(),
        0,
        "a press outside keeps the focus where the press put it"
    );
}

#[test]
fn escape_closes_the_picker_and_returns_focus_to_the_editor() {
    let mut state = open();
    let _ = state.update(Message::TogglePicker);
    let _ = state.update(Message::PickerClose);
    // The picker's own Escape arrives after the popover closed: the editor gets the focus.
    let escaped = state.update(Message::Picker(emoji_picker::Message::Escape));
    assert!(state.picker.is_none());
    assert!(escaped.units() > 0, "Escape focuses the editor again");
}

#[test]
fn popover_close_is_ignored_while_no_picker_is_open() {
    let mut state = open();
    let closed = state.update(Message::PickerClose);
    assert!(state.picker.is_none());
    assert_eq!(closed.units(), 0);
}

#[test]
fn thread_emoji_picker_has_its_own_field_id() {
    let mut state = State::for_thread();
    state.set_thread(Some(room()), Some(EventId::from("$root")));
    let _ = state.update(Message::TogglePicker);
    let picker = state.picker.as_ref().expect("the picker is open");
    assert_eq!(picker.field_id(), Id::new("thread.emoji_picker.search"));
    assert_ne!(picker.field_id(), emoji_picker::field_id());
}

#[test]
fn set_thread_same_thread_keeps_draft() {
    let mut state = open();
    state.set_thread(Some(room()), Some(EventId::from("$root")));
    let _ = state.reply_to(&event("$inside", "@alice:example.org", "Hi", false));
    type_text(&mut state, "draft");
    state.set_thread(Some(room()), Some(EventId::from("$root")));
    assert_eq!(state.editor.text(), "draft");
    assert!(matches!(state.mode, Mode::Reply { .. }), "{:?}", state.mode);
    assert_eq!(state.thread(), Some(&EventId::from("$root")));
}

#[test]
fn entering_a_thread_closes_attach_menu() {
    let mut state = open();
    let _ = state.update(Message::ToggleAttachMenu);
    state.set_thread(Some(room()), Some(EventId::from("$root")));
    state.set_thread(Some(room()), None);
    assert!(
        !state.attach_open,
        "the menu does not come back after a thread"
    );
}

#[test]
fn excerpt_keeps_the_first_line_and_cuts_it() {
    assert_eq!(excerpt("first\nsecond"), "first");
    assert_eq!(excerpt(""), "");
    let long = "x".repeat(EXCERPT_CHARS + 5);
    assert_eq!(excerpt(&long).chars().count(), EXCERPT_CHARS + 1);
}

#[test]
fn formatting_button_toggles_bar() {
    let mut state = open();
    assert!(!state.show_formatting, "the bar starts hidden");
    let _ = state.update(Message::ToggleFormatting);
    assert!(state.show_formatting);
    let _ = state.update(Message::ToggleFormatting);
    assert!(!state.show_formatting);
}

/// Selects the `count` characters before the caret.
pub(super) fn select_left(state: &mut State, count: usize) {
    for _ in 0..count {
        let _ = state.update(Message::Editor(editor::Message::Edit(Action::Select(
            Motion::Left,
        ))));
    }
}

#[test]
fn format_bar_appears_on_a_selection_in_markdown_mode() {
    let mut state = open();
    type_text(&mut state, "say hello");
    assert!(!state.format_bar_shown(), "no selection, no bar");

    select_left(&mut state, 5);
    assert!(state.format_bar_shown());

    let _ = state.update(Message::Editor(editor::Message::Edit(Action::Move(
        Motion::Right,
    ))));
    assert!(!state.format_bar_shown(), "the bar goes with the selection");
}

#[test]
fn format_bar_on_a_selection_stays_out_of_rich_mode() {
    let mut state = open();
    type_text(&mut state, "say hello");
    state.editor.set_rich(true);
    select_left(&mut state, 5);
    assert!(
        !state.format_bar_shown(),
        "the rich bar only shows with the toggle"
    );

    let _ = state.update(Message::ToggleFormatting);
    assert!(state.format_bar_shown());
}

#[test]
fn formatting_toggle_shows_the_bar_without_a_selection() {
    let mut state = open();
    type_text(&mut state, "say hello");
    let _ = state.update(Message::ToggleFormatting);
    assert!(state.format_bar_shown());
    let _ = state.update(Message::ToggleFormatting);
    assert!(!state.format_bar_shown());
}

#[test]
fn format_message_applies_to_the_selection() {
    let mut state = open();
    type_text(&mut state, "say hello");
    for _ in 0..5 {
        let _ = state.update(Message::Editor(editor::Message::Edit(Action::Select(
            Motion::Left,
        ))));
    }
    let _ = state.update(Message::Format(FormatAction::Bold));
    assert_eq!(state.editor.text(), "say **hello**");
}

/// The live case: default prefs, Markdown composer, a member named "bob" picked at the start of
/// the message. The message goes out with the user as a link, not as plain "bob:".
#[test]
fn plain_pick_at_start_sends_the_user_as_a_link() {
    let mut state = open();
    let bob = Member {
        id: UserId::from("@bob:localhost"),
        display_name: Some("bob".to_owned()),
        avatar: None,
        power_level: 0,
        state: MemberState::Joined,
    };
    type_text(&mut state, "@bo");
    let _ = asked(&mut state);
    state.suggest(autocomplete::Kind::User, "bo".to_owned(), &[bob], &[]);
    let _ = state.update(Message::Autocomplete(autocomplete::Message::Pick(0)));
    assert_eq!(
        state.editor.decorations(PILLS).len(),
        1,
        "the pick makes a pill"
    );
    type_text(&mut state, "hi");
    send(&mut state);
    let cmds = messages(&mut state);
    let [TimelineCmd::SendText { body, format, .. }] = cmds.as_slice() else {
        panic!("{cmds:?}");
    };
    assert_eq!(
        body.as_str(),
        "[bob](https://matrix.to/#/@bob:localhost): hi"
    );
    assert_eq!(*format, TextFormat::Markdown);
}
