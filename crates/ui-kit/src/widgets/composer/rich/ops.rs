//! The user's operations on the model: inline and block formatting, links, mentions, undo and the
//! toolbar state (`action_states`). Each one catches up the lagging text first (see `LONG_WORD`).

use super::*;

impl RichModel {
    pub fn bold(&mut self) {
        self.catch_up();
        self.model.bold();
        self.refresh();
    }

    pub fn italic(&mut self) {
        self.catch_up();
        self.model.italic();
        self.refresh();
    }

    pub fn strike_through(&mut self) {
        self.catch_up();
        self.model.strike_through();
        self.refresh();
    }

    pub fn underline(&mut self) {
        self.catch_up();
        self.model.underline();
        self.refresh();
    }

    pub fn inline_code(&mut self) {
        self.catch_up();
        self.model.inline_code();
        self.refresh();
    }

    pub fn quote(&mut self) {
        self.catch_up();
        self.model.quote();
        self.refresh();
    }

    pub fn code_block(&mut self) {
        self.catch_up();
        self.model.code_block();
        self.refresh();
    }

    pub fn ordered_list(&mut self) {
        self.catch_up();
        self.model.ordered_list();
        self.refresh();
    }

    pub fn unordered_list(&mut self) {
        self.catch_up();
        self.model.unordered_list();
        self.refresh();
    }

    pub fn indent(&mut self) {
        self.catch_up();
        self.model.indent();
        self.refresh();
    }

    pub fn unindent(&mut self) {
        self.catch_up();
        self.model.unindent();
        self.refresh();
    }

    /// Links the selection to `url` (a scheme is added when missing).
    pub fn set_link(&mut self, url: &str) {
        self.catch_up();
        self.model.set_link(url.to_string(), Vec::new());
        self.refresh();
    }

    /// Links the selection to `url`, replacing the selection by `text` first (the link dialog
    /// with no selection).
    pub fn set_link_with_text(&mut self, url: &str, text: &str) {
        self.catch_up();
        self.model
            .set_link_with_text(url.to_string(), text.to_string(), Vec::new());
        self.refresh();
    }

    /// What the link button does at the selection.
    pub fn link_state(&self) -> LinkState {
        // The toolbar greys the link button where links cannot be made: the dialog does not open.
        if self.action_states().link == ActionState::Disabled {
            return LinkState::Disabled;
        }
        match self.model.get_link_action() {
            LinkAction::CreateWithText => LinkState::CreateWithText,
            LinkAction::Create => LinkState::Create,
            LinkAction::Edit(url) => LinkState::Edit(url),
            LinkAction::Disabled => LinkState::Disabled,
        }
    }

    /// Replaces the display text `start..end` by a mention pill: a link to `url` showing `label`,
    /// as one model edit. Returns `false`, and changes no text, when the model refuses it (inside
    /// a link or a code block, or an invalid matrix URI).
    pub fn insert_mention(&mut self, start: usize, end: usize, url: &str, label: &str) -> bool {
        self.catch_up();
        let before = self.cache.text.clone();
        self.select(start, end);
        self.model
            .insert_mention(url.to_string(), label.to_string(), Vec::new());
        self.refresh();
        self.cache.text != before
    }

    /// Replaces the display text `start..end` by the at-room pill (`@room`), as one model edit.
    /// Returns `false`, and changes no text, when the model refuses it (inside a link or a code
    /// block).
    pub fn insert_at_room(&mut self, start: usize, end: usize) -> bool {
        self.catch_up();
        let before = self.cache.text.clone();
        self.select(start, end);
        self.model.insert_at_room_mention(Vec::new());
        self.refresh();
        self.cache.text != before
    }

    /// The display ranges of the mention pills, in text order.
    pub fn pills(&self) -> Vec<Range<usize>> {
        self.cache.pills()
    }

    pub fn remove_links(&mut self) {
        self.catch_up();
        self.model.remove_links();
        self.refresh();
    }

    pub fn undo(&mut self) {
        self.catch_up();
        self.model.undo();
        self.refresh();
    }

    pub fn redo(&mut self) {
        self.catch_up();
        self.model.redo();
        self.refresh();
    }

    /// The state of every toolbar action at the current selection.
    pub fn action_states(&self) -> ActionStates {
        let states = self.model.action_states();
        let get = |action: ComposerAction| convert_state(states.get(&action));
        ActionStates {
            bold: get(ComposerAction::Bold),
            italic: get(ComposerAction::Italic),
            strike_through: get(ComposerAction::StrikeThrough),
            underline: get(ComposerAction::Underline),
            inline_code: get(ComposerAction::InlineCode),
            quote: get(ComposerAction::Quote),
            code_block: get(ComposerAction::CodeBlock),
            ordered_list: get(ComposerAction::OrderedList),
            unordered_list: get(ComposerAction::UnorderedList),
            indent: get(ComposerAction::Indent),
            unindent: get(ComposerAction::Unindent),
            link: get(ComposerAction::Link),
            undo: get(ComposerAction::Undo),
            redo: get(ComposerAction::Redo),
        }
    }
}
