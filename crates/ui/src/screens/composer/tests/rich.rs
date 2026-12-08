//! Rich mode of the composer (W16.5): a user picked in the `@` popup is a pill of the rich model
//! and is sent as a link; the link dialog (Element's link modal) inserts, edits and removes links.

use iced::widget::text_editor::{Action, Edit, Motion};

use super::mentions::{alice, pick_alice};
use super::*;
use crate::widgets::composer::{RICH_PILLS, RichAction};

/// A rich composer open on the room.
fn rich() -> State {
    let mut state = open();
    let _ = state.update(Message::ToggleRich);
    state
}

/// Extends the selection `count` characters to the left, as shift+Left does.
fn select_left(state: &mut State, count: usize) {
    for _ in 0..count {
        let _ = state.update(Message::Editor(editor::Message::Edit(Action::Select(
            Motion::Left,
        ))));
    }
}

fn backspace(state: &mut State) {
    let _ = state.update(Message::Editor(editor::Message::Edit(Action::Edit(
        Edit::Backspace,
    ))));
}

#[test]
fn at_room_row_in_rich_mode_is_a_pill_that_sends_mentions_room() {
    let mut state = rich();
    type_text(&mut state, "hi @");
    let _ = asked(&mut state);
    state.suggest(autocomplete::Kind::User, String::new(), &[alice()], &[]);
    let _ = state.update(Message::Autocomplete(autocomplete::Message::Pick(0)));
    assert!(
        state.pills.is_empty(),
        "the at-room pill is not a user pill"
    );
    send(&mut state);
    let cmds = messages(&mut state);
    let [TimelineCmd::SendText { mentions_room, .. }] = cmds.as_slice() else {
        panic!("{cmds:?}");
    };
    assert!(*mentions_room, "{cmds:?}");
}

#[test]
fn rich_at_room_pick_inserts_a_pill() {
    let mut state = rich();
    type_text(&mut state, "q6-9 ping @");
    let _ = asked(&mut state);
    state.suggest(autocomplete::Kind::User, String::new(), &[alice()], &[]);
    let _ = state.update(Message::Autocomplete(autocomplete::Message::Pick(0)));
    assert_eq!(state.editor.text(), "q6-9 ping @room ");
    let pills = state.editor.decorations(RICH_PILLS);
    assert_eq!(pills.len(), 1, "{:?}", state.editor.text());
    assert_eq!(pills[0].range, 10..15);
}

#[test]
fn at_room_pill_sends_m_mentions_room() {
    let mut state = open();
    state.editor.set_rich_html("<p>@room hello</p>").unwrap();
    send(&mut state);
    let cmds = messages(&mut state);
    let [TimelineCmd::SendText { mentions_room, .. }] = cmds.as_slice() else {
        panic!("{cmds:?}");
    };
    assert!(*mentions_room, "{cmds:?}");
}

#[test]
fn typed_at_room_in_plain_text_sets_mentions_room() {
    let mut state = open();
    type_text(&mut state, "hi @room");
    send(&mut state);
    let cmds = messages(&mut state);
    let [
        TimelineCmd::SendText {
            mentions_room,
            body,
            ..
        },
    ] = cmds.as_slice()
    else {
        panic!("{cmds:?}");
    };
    assert_eq!(body, "hi @room");
    assert!(*mentions_room, "{cmds:?}");
}

#[test]
fn typed_at_room_in_rich_text_sets_mentions_room() {
    let mut state = rich();
    type_text(&mut state, "hi @room");
    send(&mut state);
    let cmds = messages(&mut state);
    let [TimelineCmd::SendText { mentions_room, .. }] = cmds.as_slice() else {
        panic!("{cmds:?}");
    };
    assert!(*mentions_room, "{cmds:?}");
}

#[test]
fn at_room_inside_a_word_sends_no_mentions_room() {
    let mut state = open();
    type_text(&mut state, "mail a@room.org");
    send(&mut state);
    let cmds = messages(&mut state);
    let [TimelineCmd::SendText { mentions_room, .. }] = cmds.as_slice() else {
        panic!("{cmds:?}");
    };
    assert!(!*mentions_room, "{cmds:?}");
}

#[test]
fn rich_pick_inserts_a_pill_and_sends_it_as_a_link() {
    let mut state = rich();
    pick_alice(&mut state, "hi @al");
    assert_eq!(state.editor.text(), "hi Alice ");
    let pills = state.editor.decorations(RICH_PILLS);
    assert_eq!(pills.len(), 1);
    assert_eq!(pills[0].range, 3..8);
    send(&mut state);
    let cmds = messages(&mut state);
    let [TimelineCmd::SendText { body, format, .. }] = cmds.as_slice() else {
        panic!("{cmds:?}");
    };
    assert_eq!(*format, TextFormat::Html);
    assert!(
        body.contains("<a href=\"https://matrix.to/#/@alice:example.org\">Alice</a>"),
        "{body}"
    );
}

#[test]
fn rich_pill_is_deleted_as_one_unit() {
    let mut state = rich();
    pick_alice(&mut state, "hi @al");
    // The space after the pill goes first; one more backspace takes the whole pill.
    backspace(&mut state);
    assert_eq!(state.editor.text(), "hi Alice");
    backspace(&mut state);
    assert_eq!(state.editor.text(), "hi ");
    assert!(state.editor.decorations(RICH_PILLS).is_empty());
    assert!(
        !state
            .editor
            .rich_html()
            .unwrap_or_default()
            .contains("matrix.to")
    );
}

#[test]
fn link_dialog_links_the_selection() {
    let mut state = rich();
    type_text(&mut state, "see docs");
    select_left(&mut state, 4);
    let _ = state.update(Message::LinkOpen);
    let form = state.link_form.clone().expect("the dialog opens");
    assert!(!form.show_text && !form.editing, "{form:?}");
    let _ = state.update(Message::LinkUrl("https://example.org".to_owned()));
    let _ = state.update(Message::LinkSave);
    assert!(state.link_form.is_none());
    assert_eq!(
        state.editor.rich_html().as_deref(),
        Some("see <a href=\"https://example.org\">docs</a>")
    );
}

#[test]
fn link_dialog_asks_for_the_text_without_a_selection() {
    let mut state = rich();
    type_text(&mut state, "see ");
    let _ = state.update(Message::LinkOpen);
    assert!(state.link_form.as_ref().is_some_and(|form| form.show_text));
    let _ = state.update(Message::LinkSave);
    assert!(state.link_form.is_some(), "an incomplete dialog stays open");
    let _ = state.update(Message::LinkText("docs".to_owned()));
    let _ = state.update(Message::LinkUrl("https://example.org".to_owned()));
    let _ = state.update(Message::LinkSave);
    assert!(state.link_form.is_none());
    assert!(
        state
            .editor
            .rich_html()
            .unwrap_or_default()
            .ends_with("see <a href=\"https://example.org\">docs</a>"),
    );
}

#[test]
fn link_dialog_edits_then_removes_a_link() {
    let mut state = rich();
    type_text(&mut state, "docs");
    select_left(&mut state, 4);
    let _ = state.update(Message::LinkOpen);
    let _ = state.update(Message::LinkUrl("https://example.org".to_owned()));
    let _ = state.update(Message::LinkSave);
    // The selection is still the link: the dialog edits it and offers Remove.
    let _ = state.update(Message::LinkOpen);
    let form = state
        .link_form
        .clone()
        .expect("the dialog opens on the link");
    assert!(form.editing);
    assert_eq!(form.url, "https://example.org");
    let _ = state.update(Message::LinkUrl("https://example.com".to_owned()));
    let _ = state.update(Message::LinkSave);
    assert_eq!(
        state.editor.rich_html().as_deref(),
        Some("<a href=\"https://example.com\">docs</a>")
    );
    let _ = state.update(Message::LinkOpen);
    let _ = state.update(Message::LinkRemove);
    assert!(state.link_form.is_none());
    assert_eq!(state.editor.rich_html().as_deref(), Some("docs"));
}

#[test]
fn link_dialog_cancel_changes_nothing() {
    let mut state = rich();
    type_text(&mut state, "docs");
    select_left(&mut state, 4);
    let _ = state.update(Message::LinkOpen);
    let _ = state.update(Message::LinkCancel);
    assert!(state.link_form.is_none());
    assert_eq!(state.editor.rich_html().as_deref(), Some("docs"));
}

#[test]
fn link_dialog_does_not_open_in_a_code_block() {
    let mut state = rich();
    type_text(&mut state, "code");
    let _ = state.update(Message::RichFormat(RichAction::CodeBlock));
    let _ = state.update(Message::LinkOpen);
    assert!(state.link_form.is_none());
}
