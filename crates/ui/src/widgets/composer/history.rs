//! Undo and redo for the composer (W5.6a). The stock `text_editor::Content` has none, so the
//! composer keeps snapshots of its text and caret here.
//!
//! The history is generic over the snapshot type and knows nothing of iced, so it is tested
//! on its own. Consecutive typing is one entry: a typing run starts with the snapshot taken
//! before its first character, and it ends at the next edit that is not typing or at
//! [`History::break_run`] (a cursor move, a click, a selection). A new edit clears the redo
//! stack. At most [`CAPACITY`] undo entries are kept; the oldest go first.

use std::collections::VecDeque;

/// Undo entries kept (and redo entries), oldest dropped first.
pub const CAPACITY: usize = 200;

/// The undo and redo stacks of snapshots of type `T`.
#[derive(Debug, Clone)]
pub struct History<T> {
    undo: VecDeque<T>,
    redo: VecDeque<T>,
    /// Whether the last recorded edit was a typed character, so the next one joins its entry.
    typing: bool,
}

impl<T> Default for History<T> {
    fn default() -> Self {
        Self {
            undo: VecDeque::new(),
            redo: VecDeque::new(),
            typing: false,
        }
    }
}

impl<T> History<T> {
    /// Records a typed character. `before` is called only when the character starts a new
    /// entry, so a typing run takes no snapshot after its first character. Clears the redo
    /// stack.
    pub fn record_typing(&mut self, before: impl FnOnce() -> T) {
        self.redo.clear();
        if !self.typing {
            let snapshot = before();
            self.push_undo(snapshot);
        }
        self.typing = true;
    }

    /// Records an edit other than a typed character, which changed the text. `before` is the
    /// snapshot taken before it. Clears the redo stack.
    pub fn record(&mut self, before: T) {
        self.redo.clear();
        self.push_undo(before);
        self.typing = false;
    }

    /// Ends the typing run: the next typed character starts a new entry. Called for every
    /// action that moves the caret or changes the selection.
    pub fn break_run(&mut self) {
        self.typing = false;
    }

    /// Steps back: returns the snapshot to restore, and keeps `current` for redo.
    pub fn undo(&mut self, current: T) -> Option<T> {
        let previous = self.undo.pop_back()?;
        self.push_redo(current);
        self.typing = false;
        Some(previous)
    }

    /// Steps forward again: returns the snapshot to restore, and keeps `current` for undo.
    pub fn redo(&mut self, current: T) -> Option<T> {
        let next = self.redo.pop_back()?;
        self.push_undo(current);
        self.typing = false;
        Some(next)
    }

    /// Forgets everything: used when the text is replaced by the app or sent.
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.typing = false;
    }

    fn push_undo(&mut self, snapshot: T) {
        self.undo.push_back(snapshot);
        if self.undo.len() > CAPACITY {
            self.undo.pop_front();
        }
    }

    fn push_redo(&mut self, snapshot: T) {
        self.redo.push_back(snapshot);
        if self.redo.len() > CAPACITY {
            self.redo.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type H = History<u32>;

    /// Records a typed character whose snapshot would be `before`.
    fn type_char(history: &mut H, before: u32) {
        history.record_typing(|| before);
    }

    #[test]
    fn typing_run_is_one_entry() {
        let mut history = H::default();
        type_char(&mut history, 0);
        type_char(&mut history, 1);
        type_char(&mut history, 2);
        assert_eq!(history.undo(3), Some(0));
        assert_eq!(history.undo(0), None);
    }

    #[test]
    fn the_snapshot_is_taken_only_when_a_run_starts() {
        let mut history = H::default();
        let mut taken = 0;
        for _ in 0..3 {
            history.record_typing(|| {
                taken += 1;
                0
            });
        }
        assert_eq!(taken, 1);
    }

    #[test]
    fn other_edits_are_separate_entries() {
        let mut history = H::default();
        type_char(&mut history, 0);
        history.record(1);
        type_char(&mut history, 2);
        assert_eq!(history.undo(3), Some(2));
        assert_eq!(history.undo(2), Some(1));
        assert_eq!(history.undo(1), Some(0));
        assert_eq!(history.undo(0), None);
    }

    #[test]
    fn break_run_starts_a_new_entry() {
        let mut history = H::default();
        type_char(&mut history, 0);
        history.break_run();
        type_char(&mut history, 1);
        assert_eq!(history.undo(2), Some(1));
        assert_eq!(history.undo(1), Some(0));
    }

    #[test]
    fn undo_then_redo_round_trips() {
        let mut history = H::default();
        history.record(10);
        assert_eq!(history.undo(20), Some(10));
        assert_eq!(history.redo(10), Some(20));
        assert_eq!(history.undo(20), Some(10));
    }

    #[test]
    fn new_edit_clears_redo() {
        let mut history = H::default();
        history.record(10);
        let _ = history.undo(20);
        history.record(10);
        assert_eq!(history.redo(0), None);
    }

    #[test]
    fn typing_after_a_redo_clears_redo_and_starts_a_new_entry() {
        let mut history = H::default();
        history.record(10);
        assert_eq!(history.undo(20), Some(10));
        type_char(&mut history, 10);
        assert_eq!(history.redo(0), None);
        assert_eq!(history.undo(11), Some(10));
    }

    #[test]
    fn typing_after_undo_starts_a_new_entry() {
        let mut history = H::default();
        type_char(&mut history, 0);
        assert_eq!(history.undo(1), Some(0));
        type_char(&mut history, 0);
        assert_eq!(history.undo(1), Some(0));
        assert_eq!(history.undo(0), None);
    }

    #[test]
    fn capacity_drops_the_oldest_entries() {
        let mut history = H::default();
        for n in 0..(CAPACITY as u32 + 50) {
            history.record(n);
        }
        let mut steps = 0;
        while history.undo(0).is_some() {
            steps += 1;
        }
        assert_eq!(steps, CAPACITY);
    }

    #[test]
    fn redo_is_capped_too() {
        let mut history = H::default();
        for n in 0..(CAPACITY as u32 + 50) {
            history.record(n);
        }
        let mut current = 0;
        while let Some(previous) = history.undo(current) {
            current = previous;
        }
        let mut steps = 0;
        let mut current = 0;
        while let Some(next) = history.redo(current) {
            current = next;
            steps += 1;
        }
        assert_eq!(steps, CAPACITY);
    }

    #[test]
    fn clear_forgets_undo_and_redo() {
        let mut history = H::default();
        history.record(0);
        let _ = history.undo(1);
        type_char(&mut history, 0);
        history.clear();
        assert_eq!(history.undo(0), None);
        assert_eq!(history.redo(0), None);
        type_char(&mut history, 5);
        assert_eq!(history.undo(6), Some(5));
    }

    #[test]
    fn empty_history_undoes_nothing() {
        let mut history = H::default();
        assert_eq!(history.undo(1), None);
        assert_eq!(history.redo(1), None);
    }
}
