use super::mentions::select_left;
use super::*;

/// A plain-mode composer with `text` typed and its last `count` characters selected.
fn selected(text: &str, count: usize) -> State {
    let mut state = open();
    type_text(&mut state, text);
    select_left(&mut state, count);
    state
}

#[test]
fn plain_strikethrough_sends_markdown_that_renders_struck() {
    // The format bar writes GFM strikethrough (`~~`), which core parses to `<del>` in the
    // formatted body. A raw `<del>` marker would be escaped: core shows typed HTML as text.
    let mut state = selected("gone", 4);
    let _ = state.update(Message::Format(FormatAction::Strikethrough));
    assert_eq!(state.editor.text(), "~~gone~~");

    send(&mut state);
    let cmds = messages(&mut state);
    let [TimelineCmd::SendText { body, format, .. }] = cmds.as_slice() else {
        panic!("one text expected: {cmds:?}");
    };
    assert_eq!(body, "~~gone~~");
    assert_eq!(*format, TextFormat::Markdown);
}

#[test]
fn plain_strikethrough_toggles_off_on_the_marked_text() {
    let mut state = selected("~~gone~~", 8);
    let _ = state.update(Message::Format(FormatAction::Strikethrough));
    assert_eq!(state.editor.text(), "gone");
}

#[test]
fn no_plain_button_writes_a_raw_html_tag() {
    // Every button of the plain format bar: the Markdown it writes must not be a tag, since the
    // body is Markdown and core shows typed HTML as text.
    for action in [
        FormatAction::Bold,
        FormatAction::Italics,
        FormatAction::Strikethrough,
        FormatAction::Code,
        FormatAction::Quote,
        FormatAction::Link,
    ] {
        let mut state = selected("word", 4);
        let _ = state.update(Message::Format(action));
        let text = state.editor.text();
        assert!(!text.contains('<'), "{action:?} wrote a tag: {text:?}");
    }
}
