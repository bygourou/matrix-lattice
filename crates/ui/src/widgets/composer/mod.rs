//! Composer (W5.6a): the multi-line box where a message is written. It grows from one line to
//! about eight, then scrolls. Enter sends, Shift+Enter breaks the line, Ctrl/Cmd+Z and
//! Ctrl+Shift+Z (or Ctrl+Y) undo and redo, and Up in an empty composer asks to edit the last
//! message.
//!
//! [`State`] owns the text and its undo history. The app sends [`Message`]s to it with
//! [`State::update`], reads what the user did with [`State::take_outbox`], and sets the text
//! with [`State::set_text`] or [`State::clear`] (those two do not emit [`Out::TextChanged`]).
//! [`view`] draws it from the active tokens.
//!
//! Limits: the text is capped at [`MAX_BYTES`] (set_text and paste are cut at the cap, typing
//! is refused past it). Undo is the composer's own; the stock editor has none. An IME commit
//! arrives as a paste, so it is subject to the cap and to undo as one step. Known gap: Enter
//! pressed while an IME preedit is open sends the message, because the stock editor keeps the
//! preedit private and it cannot be checked from a key binding (5.6c, fork). Accessibility is
//! not covered here (5.13). The IME candidate window is placed by the editor, and fcitx5 and
//! IBus were not tested.
//!
//! Cost: typing copies no text, except once when a typing run starts (its undo snapshot).
//! Other edits (deletions, newlines, pastes, undo) copy the text before and after, because
//! the undo entry needs it.

mod history;
mod keys;
mod view;

use std::sync::Arc;

use iced::widget::Id;
use iced::widget::text_editor::{self, Action, Cursor, Edit, Motion};

pub use view::view;

use history::History;

/// Largest text the composer holds, in bytes. `set_text` and pastes past it are cut at a
/// character boundary; typing past it is refused.
pub const MAX_BYTES: usize = 64 * 1024;

/// The id of the editor, for tests and focus.
pub fn editor_id() -> Id {
    Id::new("composer.input")
}

/// The composer's state: the text, its undo history and the outbox.
pub struct State {
    content: text_editor::Content,
    /// The length of the text in bytes, kept without reading the whole text on each key.
    len: usize,
    history: History<Snapshot>,
    outbox: Vec<Out>,
    enabled: bool,
}

/// The text and the caret, as undo needs them.
#[derive(Debug, Clone)]
struct Snapshot {
    text: String,
    cursor: Cursor,
}

/// Input to [`State::update`]. The view produces the edits and the key bindings.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    /// An editor action: a motion, a selection, a click or an edit.
    Edit(Action),
    /// Undo the last change.
    Undo,
    /// Redo the last undone change.
    Redo,
    /// Send the text, if it is not blank.
    Submit,
    /// Ask the app to edit the last message sent (Up in an empty composer).
    EditLast,
}

/// What the user did, for the app to act on. Read with [`State::take_outbox`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Out {
    /// The trimmed text, to send. The composer keeps the text: the app calls
    /// [`State::clear`] once the send went through.
    Submit(String),
    /// The user asked to edit the last message.
    EditLast,
    /// The text changed by typing, pasting, deleting or undo/redo.
    TextChanged,
}

impl Default for State {
    fn default() -> Self {
        Self::new()
    }
}

impl State {
    /// An empty, enabled composer.
    pub fn new() -> Self {
        Self {
            content: text_editor::Content::new(),
            len: 0,
            history: History::default(),
            outbox: Vec::new(),
            enabled: true,
        }
    }

    /// The text.
    pub fn text(&self) -> String {
        self.content.text()
    }

    /// Whether the text is empty.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Replaces the text (cut at [`MAX_BYTES`]), puts the caret at its end and forgets the
    /// undo history.
    pub fn set_text(&mut self, text: &str) {
        self.replace(cut(text, MAX_BYTES));
        self.history.clear();
    }

    /// Empties the composer and forgets the undo history.
    pub fn clear(&mut self) {
        self.set_text("");
    }

    /// Enables or disables the composer. A disabled composer takes no input and keeps its text.
    ///
    /// The view stops listening to the editor, so it stops taking input. A focus it already
    /// held is not released here, and I did not check in the iced 0.14 source whether the
    /// editor drops it. The app should not rely on focus to keep input out: [`State::update`]
    /// drops edits, undo, redo, sends and edit-last while disabled either way.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// Whether the composer takes input.
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// The events since the last call, oldest first.
    pub fn take_outbox(&mut self) -> Vec<Out> {
        std::mem::take(&mut self.outbox)
    }

    /// Applies a message.
    pub fn update(&mut self, message: Message) {
        match message {
            Message::Edit(action) => self.edit(action),
            Message::Undo => self.step(Step::Undo),
            Message::Redo => self.step(Step::Redo),
            Message::Submit => self.submit(),
            Message::EditLast => {
                if self.enabled {
                    self.history.break_run();
                    self.outbox.push(Out::EditLast);
                }
            }
        }
    }

    /// The editor content, for the view.
    pub(super) fn content(&self) -> &text_editor::Content {
        &self.content
    }

    /// Replaces the content with `text` and the caret at its end; the length follows.
    fn replace(&mut self, text: &str) {
        self.content = text_editor::Content::with_text(text);
        self.content.perform(Action::Move(Motion::DocumentEnd));
        self.len = text.len();
    }

    fn edit(&mut self, action: Action) {
        if !self.enabled {
            return;
        }
        let edit = match action {
            Action::Edit(edit) => edit,
            other => {
                // Motions, selections and clicks end a typing run.
                self.history.break_run();
                self.content.perform(other);
                return;
            }
        };
        let selected = self.content.selection().map_or(0, |s| s.len());
        let Some(edit) = self.fit(edit, selected) else {
            self.history.break_run();
            return;
        };

        if let (Edit::Insert(c), 0) = (&edit, selected) {
            // A typed character always changes the text: no comparison, no copy.
            let bytes = c.len_utf8();
            self.history.record_typing(|| snapshot_of(&self.content));
            self.content.perform(Action::Edit(edit));
            self.len += bytes;
            self.outbox.push(Out::TextChanged);
            return;
        }

        let before = snapshot_of(&self.content);
        self.content.perform(Action::Edit(edit));
        let after = self.content.text();
        self.len = after.len();
        if after != before.text {
            self.history.record(before);
            self.outbox.push(Out::TextChanged);
        } else {
            self.history.break_run();
        }
    }

    /// The edit as it may be applied under [`MAX_BYTES`], given `selected` bytes selected
    /// (they are replaced), or `None` when nothing fits.
    fn fit(&self, edit: Edit, selected: usize) -> Option<Edit> {
        let kept = self.len.saturating_sub(selected);
        let room = MAX_BYTES.saturating_sub(kept);
        match edit {
            Edit::Insert(c) => (c.len_utf8() <= room).then_some(Edit::Insert(c)),
            Edit::Paste(text) => {
                let cut = cut(&text, room);
                (!cut.is_empty()).then(|| Edit::Paste(Arc::new(cut.to_owned())))
            }
            Edit::Enter => (room >= 1).then_some(Edit::Enter),
            other => Some(other),
        }
    }

    fn step(&mut self, step: Step) {
        if !self.enabled {
            return;
        }
        let before = self.text();
        let current = snapshot_of(&self.content);
        let restored = match step {
            Step::Undo => self.history.undo(current),
            Step::Redo => self.history.redo(current),
        };
        let Some(snapshot) = restored else {
            return;
        };
        self.replace(&snapshot.text);
        self.content.move_to(snapshot.cursor);
        if self.text() != before {
            self.outbox.push(Out::TextChanged);
        }
    }

    fn submit(&mut self) {
        if !self.enabled {
            return;
        }
        self.history.break_run();
        let text = self.text();
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            self.outbox.push(Out::Submit(trimmed.to_owned()));
        }
    }
}

/// The text and caret of `content`, for an undo entry.
fn snapshot_of(content: &text_editor::Content) -> Snapshot {
    Snapshot {
        text: content.text(),
        cursor: content.cursor(),
    }
}

/// Which way [`State::step`] goes.
#[derive(Debug, Clone, Copy)]
enum Step {
    Undo,
    Redo,
}

/// The longest prefix of `text` that is at most `max` bytes and ends on a character boundary.
fn cut(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(state: &mut State, text: &str) {
        for c in text.chars() {
            state.update(Message::Edit(Action::Edit(Edit::Insert(c))));
        }
    }

    fn motion(state: &mut State, motion: Motion) {
        state.update(Message::Edit(Action::Move(motion)));
    }

    fn paste(state: &mut State, text: &str) {
        state.update(Message::Edit(Action::Edit(Edit::Paste(Arc::new(
            text.to_owned(),
        )))));
    }

    #[test]
    fn set_text_is_capped() {
        let mut state = State::new();
        state.set_text(&"a".repeat(MAX_BYTES + 10));
        assert_eq!(state.text().len(), MAX_BYTES);
    }

    #[test]
    fn set_text_cuts_on_a_character_boundary() {
        let mut state = State::new();
        state.set_text(&"é".repeat(MAX_BYTES));
        let text = state.text();
        assert!(text.len() <= MAX_BYTES);
        assert!(text.len() >= MAX_BYTES - 1);
        assert!(text.chars().all(|c| c == 'é'));
    }

    #[test]
    fn set_text_cut_drops_a_split_three_byte_character() {
        let mut state = State::new();
        state.set_text(&format!("{}日", "a".repeat(MAX_BYTES - 1)));
        assert_eq!(state.text(), "a".repeat(MAX_BYTES - 1));
        assert_eq!(state.len, MAX_BYTES - 1);
    }

    #[test]
    fn set_text_puts_the_caret_at_the_end() {
        let mut state = State::new();
        state.set_text("abc");
        typed(&mut state, "d");
        assert_eq!(state.text(), "abcd");
    }

    #[test]
    fn paste_is_cut_at_the_cap() {
        let mut state = State::new();
        state.set_text(&"a".repeat(MAX_BYTES - 2));
        paste(&mut state, "bbbbb");
        assert_eq!(state.text().len(), MAX_BYTES);
        assert!(state.text().ends_with("bb"));
        assert!(!state.text().contains("bbb"));
    }

    #[test]
    fn paste_that_splits_a_character_keeps_the_whole_characters() {
        let mut state = State::new();
        state.set_text(&"a".repeat(MAX_BYTES - 2));
        paste(&mut state, "日本");
        // Two bytes of room: no whole three-byte character fits.
        assert_eq!(state.len, MAX_BYTES - 2);
        assert_eq!(state.text().len(), MAX_BYTES - 2);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn typing_past_the_cap_is_refused() {
        let mut state = State::new();
        state.set_text(&"a".repeat(MAX_BYTES));
        typed(&mut state, "z");
        assert_eq!(state.text().len(), MAX_BYTES);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn a_three_byte_character_is_refused_with_two_bytes_of_room() {
        let mut state = State::new();
        state.set_text(&"a".repeat(MAX_BYTES - 2));
        typed(&mut state, "日");
        assert_eq!(state.len, MAX_BYTES - 2);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn the_length_follows_typing_deletion_and_undo() {
        let mut state = State::new();
        typed(&mut state, "héllo");
        assert_eq!(state.len, state.text().len());
        state.update(Message::Edit(Action::Edit(Edit::Backspace)));
        assert_eq!(state.len, state.text().len());
        state.update(Message::Undo);
        assert_eq!(state.len, state.text().len());
        state.update(Message::Redo);
        assert_eq!(state.len, state.text().len());
    }

    #[test]
    fn typing_then_undo_undoes_the_whole_run() {
        let mut state = State::new();
        typed(&mut state, "abc");
        assert_eq!(state.text(), "abc");
        state.update(Message::Undo);
        assert_eq!(state.text(), "");
        state.update(Message::Redo);
        assert_eq!(state.text(), "abc");
    }

    #[test]
    fn a_caret_move_splits_the_typing_run() {
        let mut state = State::new();
        typed(&mut state, "abc");
        motion(&mut state, Motion::Left);
        typed(&mut state, "x");
        assert_eq!(state.text(), "abxc");
        state.update(Message::Undo);
        assert_eq!(state.text(), "abc");
        state.update(Message::Undo);
        assert_eq!(state.text(), "");
    }

    #[test]
    fn undo_restores_the_caret() {
        let mut state = State::new();
        typed(&mut state, "abc");
        motion(&mut state, Motion::Left);
        typed(&mut state, "x");
        state.update(Message::Undo);
        // The caret is back between "b" and "c", where "x" was typed.
        typed(&mut state, "y");
        assert_eq!(state.text(), "abyc");
    }

    #[test]
    fn redo_restores_the_caret_too() {
        let mut state = State::new();
        typed(&mut state, "abc");
        motion(&mut state, Motion::Left);
        typed(&mut state, "x");
        state.update(Message::Undo);
        state.update(Message::Redo);
        typed(&mut state, "y");
        assert_eq!(state.text(), "abxyc");
    }

    #[test]
    fn a_new_edit_clears_redo() {
        let mut state = State::new();
        typed(&mut state, "a");
        state.update(Message::Undo);
        typed(&mut state, "b");
        state.update(Message::Redo);
        assert_eq!(state.text(), "b");
    }

    #[test]
    fn undo_and_redo_emit_text_changed() {
        let mut state = State::new();
        typed(&mut state, "a");
        state.take_outbox();
        state.update(Message::Undo);
        assert_eq!(state.take_outbox(), vec![Out::TextChanged]);
    }

    #[test]
    fn undo_with_nothing_to_undo_emits_nothing() {
        let mut state = State::new();
        state.update(Message::Undo);
        state.update(Message::Redo);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn set_text_forgets_the_history() {
        let mut state = State::new();
        typed(&mut state, "a");
        state.set_text("b");
        state.update(Message::Undo);
        assert_eq!(state.text(), "b");
    }

    #[test]
    fn edits_emit_text_changed_and_motions_do_not() {
        let mut state = State::new();
        typed(&mut state, "a");
        assert_eq!(state.take_outbox(), vec![Out::TextChanged]);
        motion(&mut state, Motion::Left);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn a_backspace_at_the_start_changes_nothing() {
        let mut state = State::new();
        state.update(Message::Edit(Action::Edit(Edit::Backspace)));
        assert!(state.take_outbox().is_empty());
        assert!(state.is_empty());
    }

    #[test]
    fn set_text_and_clear_emit_nothing() {
        let mut state = State::new();
        state.set_text("draft");
        state.clear();
        assert!(state.take_outbox().is_empty());
        assert!(state.is_empty());
    }

    #[test]
    fn submit_sends_the_trimmed_text() {
        let mut state = State::new();
        state.set_text("  hi there \n");
        state.update(Message::Submit);
        assert_eq!(state.take_outbox(), vec![Out::Submit("hi there".into())]);
        assert_eq!(state.text(), "  hi there \n");
    }

    #[test]
    fn submit_blank_sends_nothing() {
        let mut state = State::new();
        state.set_text(" \n\t ");
        state.update(Message::Submit);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn submit_ends_the_typing_run() {
        let mut state = State::new();
        typed(&mut state, "ab");
        state.update(Message::Submit);
        typed(&mut state, "c");
        state.update(Message::Undo);
        assert_eq!(state.text(), "ab");
    }

    #[test]
    fn edit_last_is_forwarded() {
        let mut state = State::new();
        state.update(Message::EditLast);
        assert_eq!(state.take_outbox(), vec![Out::EditLast]);
    }

    #[test]
    fn edit_last_ends_the_typing_run() {
        let mut state = State::new();
        typed(&mut state, "ab");
        state.update(Message::EditLast);
        typed(&mut state, "c");
        state.update(Message::Undo);
        assert_eq!(state.text(), "ab");
    }

    #[test]
    fn disabled_takes_no_input() {
        let mut state = State::new();
        state.set_text("kept");
        state.set_enabled(false);
        typed(&mut state, "x");
        state.update(Message::Undo);
        state.update(Message::Submit);
        state.update(Message::EditLast);
        assert_eq!(state.text(), "kept");
        assert!(state.take_outbox().is_empty());
        assert!(!state.is_enabled());
    }

    #[test]
    fn cut_keeps_whole_characters() {
        assert_eq!(cut("abc", 10), "abc");
        assert_eq!(cut("abc", 2), "ab");
        assert_eq!(cut("éé", 3), "é");
        assert_eq!(cut("éé", 1), "");
        assert_eq!(cut("日本", 4), "日");
    }
}
