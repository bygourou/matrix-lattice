use super::*;

impl State {
    /// The text. In rich mode it is the display text (see [`State::plain_text`]).
    pub fn text(&self) -> String {
        self.content.text()
    }

    /// The plain text: the model's text in rich mode (no list markers, `\n` between blocks),
    /// otherwise [`State::text`].
    pub fn plain_text(&self) -> String {
        match &self.rich {
            Some(rich) => rich.plain_text(),
            None => self.text(),
        }
    }

    /// The byte offset of the caret in the text. The end of the text when the caret cannot be
    /// placed in it.
    pub fn caret_byte(&self) -> usize {
        offset_of(&self.text(), self.content.cursor().position).unwrap_or(self.len)
    }

    /// Tells the composer which keys the autocomplete popup takes (see
    /// [`autocomplete::State::routing`]). The keys it takes are queued for
    /// [`State::take_autocomplete_keys`] instead of their usual meaning (Enter then does not
    /// send). Closing the popup (`Routing::Closed`) drops the queue. Closed by default.
    pub fn set_autocomplete(&mut self, routing: autocomplete::Routing) {
        self.autocomplete = routing;
        if routing == autocomplete::Routing::Closed {
            self.autocomplete_keys.clear();
        }
    }

    /// The keys the popup takes now, as last set by [`State::set_autocomplete`].
    pub fn autocomplete_routing(&self) -> autocomplete::Routing {
        self.autocomplete
    }

    /// The keys the autocomplete popup took since the last call, oldest first. The app drains
    /// it after each [`State::update`], like [`State::take_outbox`], and gives the keys to the
    /// popup. The composer keeps its text: the app applies the choice with
    /// [`autocomplete::apply`]. At most [`MAX_AUTOCOMPLETE_KEYS`] are kept.
    pub fn take_autocomplete_keys(&mut self) -> Vec<autocomplete::Key> {
        std::mem::take(&mut self.autocomplete_keys)
    }

    /// Whether the text is empty.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Whether there is nothing to send in the text: empty, or spaces and line breaks only.
    pub fn is_blank(&self) -> bool {
        self.len == 0 || self.plain_text().trim().is_empty()
    }

    /// Replaces the text, normalised as a paste is (line endings, control characters) and cut at
    /// [`MAX_BYTES`]. Puts the caret at its end and forgets the undo history. The decorations
    /// move as they do for an edit; the app sets them again when it has new ones.
    pub fn set_text(&mut self, text: &str) {
        let normalised = normalise_paste(text);
        let kept = cut(&normalised, MAX_BYTES);
        if self.is_rich() {
            self.reset_rich(kept);
            return;
        }
        self.replace(kept);
        self.history.clear();
    }

    /// Empties the composer: the text, the undo history and the attachments. The format
    /// stays as the user set it, and rich mode stays on (with an empty model).
    pub fn clear(&mut self) {
        self.set_text("");
        self.attachments.clear();
    }

    /// The format of the next sends, unless a `/plain` or `/markdown` prefix overrides it.
    /// Markdown by default.
    pub fn format(&self) -> TextFormat {
        self.format
    }

    /// Sets the format of the next sends.
    pub fn set_format(&mut self, format: TextFormat) {
        self.format = format;
    }

    /// Sets the send key: with `true`, Ctrl/Cmd+Enter sends and plain Enter breaks the line; with
    /// `false`, Enter sends (Ctrl/Cmd+Enter sends too).
    pub fn set_ctrl_enter_to_send(&mut self, ctrl_enter: bool) {
        self.ctrl_enter_to_send = ctrl_enter;
    }

    /// Whether Ctrl/Cmd+Enter is the send key (see [`State::set_ctrl_enter_to_send`]).
    pub fn ctrl_enter_to_send(&self) -> bool {
        self.ctrl_enter_to_send
    }

    /// Sets the Surround with switch: with `true`, a typed `(`, `[`, `{`, `"`, `'`, `` ` ``, `*`,
    /// `_` or `~` wraps the selected text in its pair instead of replacing it, and the wrapped
    /// text stays selected. A caret alone is not affected.
    pub fn set_surround_with(&mut self, surround: bool) {
        self.surround_with = surround;
    }

    /// Sets the Automatically replace emoticons switch: with `true`, a text emoticon (`:)`, `xD`)
    /// that is the whole word before the caret becomes its emoji when a space or a line break is
    /// typed after it. Only in a Markdown composer, and not in rich mode.
    pub fn set_auto_replace_emoji(&mut self, on: bool) {
        self.auto_replace_emoji = on;
    }

    /// The bytes between the anchor and the caret, in order; empty when nothing is selected.
    pub(super) fn selection_range(&self) -> Range<usize> {
        let text = self.text();
        let cursor = self.content.cursor();
        let caret = offset_of(&text, cursor.position).unwrap_or(text.len());
        let anchor = cursor
            .selection
            .and_then(|at| offset_of(&text, at))
            .unwrap_or(caret);
        caret.min(anchor)..caret.max(anchor)
    }

    /// Enables or disables the composer. A disabled composer takes no input and keeps its text.
    ///
    /// The view stops passing editor actions on, and [`State::update`] drops edits, undo, redo,
    /// sends, edit-last, format and attachment changes while disabled. The text is kept.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// Whether the composer takes input.
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Whether some text is selected in the editor.
    pub fn has_selection(&self) -> bool {
        !self.selection_range().is_empty()
    }

    /// The events since the last call, oldest first.
    pub fn take_outbox(&mut self) -> Vec<Out> {
        std::mem::take(&mut self.outbox)
    }

    /// The editor content, for the view.
    pub(super) fn content(&self) -> &Content {
        &self.content
    }
}
