use std::sync::Arc;
use std::time::Instant;

use super::*;

/// Typing a 2000-character message, one key at a time as the keyboard does, stays fast (C11: a
/// 2000-character message froze the app for minutes; the composer state alone does not).
#[test]
fn typing_2000_chars_is_fast() {
    let mut state = open();
    let text: String = "e2ee-11 "
        .chars()
        .chain(std::iter::repeat('x'))
        .take(2000)
        .collect();
    let start = Instant::now();
    type_text(&mut state, &text);
    let elapsed = start.elapsed();
    assert_eq!(state.editor.text().chars().count(), 2000);
    assert!(
        elapsed.as_secs() < 5,
        "2000 keys took {elapsed:?}: per-key work grows with the text"
    );
}

/// Typing with the spell checker on, then Enter: the whole text is checked on every key, so this
/// is the per-key cost that grows with the message.
#[test]
fn typing_and_sending_2000_chars_with_spelling_is_fast() {
    let mut state = open();
    state.set_spell_checker(Some(Arc::new(|text: &str| {
        // A word scan of the whole text, as a real checker does.
        let mut out = Vec::new();
        let mut start = None;
        for (i, c) in text
            .char_indices()
            .chain(std::iter::once((text.len(), ' ')))
        {
            match (start, c.is_alphabetic()) {
                (None, true) => start = Some(i),
                (Some(s), false) => {
                    out.push(s..i);
                    start = None;
                }
                _ => {}
            }
        }
        out
    })));
    let text: String = "word ".repeat(400);
    let start = Instant::now();
    type_text(&mut state, &text);
    let typed = start.elapsed();
    let start = Instant::now();
    send(&mut state);
    let sent = start.elapsed();
    assert!(typed.as_secs() < 5, "typing took {typed:?}");
    assert!(sent.as_secs() < 2, "send took {sent:?}");
}

/// A long paste is one edit: it must not cost more than typing it.
#[test]
fn paste_2000_chars_is_fast() {
    let mut state = open();
    let text: String = "lorem ipsum dolor ".repeat(120);
    let start = Instant::now();
    let _ = state.update(Message::Editor(editor::Message::Edit(Action::Edit(
        Edit::Paste(Arc::new(text.clone())),
    ))));
    let elapsed = start.elapsed();
    assert_eq!(state.editor.text(), text);
    assert!(elapsed.as_secs() < 2, "paste took {elapsed:?}");
}

/// Rich mode: a message that is one 2000-character word (C11: the rich model took minutes to
/// follow such a word key by key) is typed in budget, and goes out whole.
#[test]
fn typing_a_2000_char_word_in_rich_mode_is_fast() {
    let mut state = open();
    let _ = state.update(Message::ToggleRich);
    let word = "x".repeat(1992);
    let text = format!("e2ee-11 {word}");
    let start = Instant::now();
    type_text(&mut state, &text);
    let typed = start.elapsed();
    assert_eq!(state.editor.text(), text);
    let start = Instant::now();
    send(&mut state);
    let sent = start.elapsed();
    // Wide budget: the regression took minutes, and the machine may be busy.
    assert!(typed.as_secs() < 10, "typing took {typed:?}");
    assert!(sent.as_secs() < 10, "send took {sent:?}");
    let bodies: Vec<String> = messages(&mut state)
        .into_iter()
        .filter_map(|cmd| match cmd {
            TimelineCmd::SendText { body, .. } => Some(body),
            _ => None,
        })
        .collect();
    assert_eq!(bodies.len(), 1, "{bodies:?}");
    assert!(bodies[0].contains(&word), "the whole word is sent");
}
