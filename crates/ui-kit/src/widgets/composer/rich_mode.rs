use super::*;

impl State {
    /// Sets the style ranges of the text, replacing the previous ones. The ranges are byte
    /// ranges of the text, on character boundaries; the editor draws them (see
    /// [`rich::Style`]). They are not part of the undo history and do not follow the edits: the
    /// caller sets them again after a change.
    pub fn set_styles(&mut self, styles: Vec<rich::Style>) {
        self.styles = styles;
    }

    /// The style ranges, as last set by [`State::set_styles`].
    pub fn styles(&self) -> &[rich::Style] {
        &self.styles
    }

    /// Whether the composer is in rich mode (see [`State::set_rich`]).
    pub fn is_rich(&self) -> bool {
        self.rich.is_some()
    }

    /// The text and format a send would send, for scheduling it: the `/plain` and `/markdown`
    /// prefixes apply, as they do on send; rich text is its HTML. `None` with attachments, or when
    /// the text is blank.
    pub fn scheduled_text(&self) -> Option<(TextFormat, String)> {
        if !self.attachments.is_empty() {
            return None;
        }
        if self.is_rich() {
            let html = self.rich_html()?;
            return (!self.plain_text().trim().is_empty()).then_some((TextFormat::Html, html));
        }
        let text = self.text();
        let (format, body) = split_format(&text, self.format);
        (!body.is_empty()).then(|| (format, body.to_owned()))
    }

    /// Whether [`State::scheduled_text`] gives a message in rich mode, without building its HTML:
    /// no attachments and a text that is not blank. The HTML of a long word costs seconds (the
    /// model catches up with it), and the view asks this on every frame.
    pub fn rich_text_to_schedule(&self) -> bool {
        self.is_rich() && self.attachments.is_empty() && !self.plain_text().trim().is_empty()
    }

    /// Switches rich mode on or off. On, the model is built from the text (`sync_text` from
    /// empty), so the text becomes the display text of the model. Off, the editor gets the plain
    /// text of the model, the styles are cleared and the undo history restarts from that text.
    /// Neither switch is an undo step, and neither emits [`Out::TextChanged`]. Setting the mode
    /// it is already in does nothing.
    pub fn set_rich(&mut self, on: bool) {
        if on == self.is_rich() {
            return;
        }
        if on {
            let text = self.text();
            self.reset_rich(&text);
        } else {
            let plain = self.plain_text();
            self.rich = None;
            self.set_styles(Vec::new());
            self.set_text(&plain);
        }
    }

    /// Applies a rich-text action to the editor selection, in rich mode. Does nothing outside
    /// rich mode or while the composer is disabled.
    pub fn apply_rich(&mut self, action: RichAction) {
        if !self.enabled || !self.is_rich() {
            return;
        }
        let before = self.text();
        let selection = self.selection_range();
        if let Some(rich) = self.rich.as_mut() {
            rich.select(selection.start, selection.end);
            match action {
                RichAction::Bold => rich.bold(),
                RichAction::Italic => rich.italic(),
                RichAction::Strike => rich.strike_through(),
                RichAction::Underline => rich.underline(),
                RichAction::InlineCode => rich.inline_code(),
                RichAction::Quote => rich.quote(),
                RichAction::CodeBlock => rich.code_block(),
                RichAction::OrderedList => rich.ordered_list(),
                RichAction::UnorderedList => rich.unordered_list(),
                RichAction::Indent => rich.indent(),
                RichAction::Unindent => rich.unindent(),
                RichAction::Link(url) => rich.set_link(&url),
                RichAction::LinkWithText { url, text } => rich.set_link_with_text(&url, &text),
                RichAction::RemoveLinks => rich.remove_links(),
            }
        }
        self.history.break_run();
        if self.refresh_rich(&before) {
            self.outbox.push(Out::TextChanged);
        }
    }

    /// The toolbar state of every rich action at the selection, or `None` outside rich mode.
    pub fn rich_states(&self) -> Option<rich::ActionStates> {
        self.rich.as_ref().map(|rich| rich.action_states())
    }

    /// Replaces the content with HTML and switches to rich mode. On invalid HTML nothing
    /// changes and the error is returned. The undo history restarts; no undo step is made.
    pub fn set_rich_html(&mut self, html: &str) -> Result<(), rich::RichError> {
        let model = rich::RichModel::from_html(html)?;
        let old = self.text();
        let synced = synced_of(&model);
        self.rich = Some(model);
        self.history.clear();
        self.show_display(&old, synced);
        Ok(())
    }

    /// The text as HTML, in rich mode: `None` when it is empty or the composer is not in rich
    /// mode.
    pub fn rich_html(&self) -> Option<String> {
        self.rich.as_ref().and_then(|rich| rich.message_html())
    }

    /// Whether the message mentions the room: the rich `@room` pill, or `@room` typed in the
    /// text (plain or rich; see [`mentions_room_text`]). Like Element, the power to notify the
    /// room is not checked here: the server decides what `m.mentions.room` is worth.
    pub fn mentions_room(&self) -> bool {
        match &self.rich {
            Some(rich) => rich.mentions().has_at_room || mentions_room_text(&rich.plain_text()),
            None => mentions_room_text(&self.text()),
        }
    }

    /// Rebuilds the model from `text` (normalised and cut already) and shows its display text.
    pub(super) fn reset_rich(&mut self, text: &str) {
        let old = self.text();
        let mut model = rich::RichModel::new();
        let synced = model.sync_text("", text);
        self.rich = Some(model);
        self.history.clear();
        self.show_display(&old, synced);
    }

    /// Puts the display state of the model in the editor, after an edit or a model change. `old`
    /// is the editor text before it. Returns whether the text changed, and moves the decorations
    /// across the change.
    fn show_display(&mut self, old: &str, synced: rich::Synced) -> bool {
        let changed = synced.text != old;
        if changed {
            self.remap_decorations(old, &synced.text);
        }
        // The editor may hold a text the model does not (a typed no-break space is a space in the
        // model): the editor takes the display text whenever they differ, whatever `old` was.
        if synced.text != self.content.text() {
            self.content = Content::with_text(&synced.text);
            self.len = synced.text.len();
        }
        let caret = if synced.text.is_char_boundary(synced.caret) {
            synced.caret
        } else {
            synced.text.len()
        };
        self.content.move_to(Cursor {
            position: position_of(&synced.text, caret),
            selection: None,
        });
        self.set_styles(synced.styles);
        self.show_rich_pills(synced.pills);
        changed
    }

    /// Draws the mention pills of rich mode as chips, at the ranges the model gives. An empty or
    /// too long list clears them: the pills then show as text.
    fn show_rich_pills(&mut self, pills: Vec<Range<usize>>) {
        let items: Vec<Decoration> = pills
            .into_iter()
            .enumerate()
            .map(|(id, range)| Decoration {
                id: id as u64,
                range,
                severity: Severity::Info,
                stroke: Stroke::Chip,
                tooltip: None,
            })
            .collect();
        let text = self.text();
        if self.decorations.set(RICH_PILLS, items, &text).is_err() {
            self.decorations.clear(RICH_PILLS);
        }
    }

    /// Turns the text `range` into a mention pill linking to `url` and showing `label`, in rich
    /// mode. It is one model edit, so the pill is deleted as one unit. Returns `false`, and
    /// changes nothing, when the composer is not in rich mode or disabled, the range is not in the
    /// text, or the model refuses the mention (inside a link or a code block).
    pub fn insert_mention(&mut self, range: Range<usize>, url: &str, label: &str) -> bool {
        self.insert_pill(range, |rich, start, end| {
            rich.insert_mention(start, end, url, label)
        })
    }

    /// Turns the text `range` into the at-room pill (`@room`), in rich mode. The same rules as
    /// [`Self::insert_mention`] apply: it is one model edit, and it returns `false` when nothing
    /// changed.
    pub fn insert_at_room(&mut self, range: Range<usize>) -> bool {
        self.insert_pill(range, |rich, start, end| rich.insert_at_room(start, end))
    }

    /// Runs `insert` on the rich model for `range`, when the composer is in rich mode and the
    /// range is valid, then refreshes the text. Returns whether the model changed the text.
    fn insert_pill(
        &mut self,
        range: Range<usize>,
        insert: impl FnOnce(&mut rich::RichModel, usize, usize) -> bool,
    ) -> bool {
        if !self.enabled || !self.is_rich() {
            return false;
        }
        let before = self.text();
        let valid = range.start <= range.end
            && range.end <= before.len()
            && before.is_char_boundary(range.start)
            && before.is_char_boundary(range.end);
        if !valid {
            return false;
        }
        let inserted = match self.rich.as_mut() {
            Some(rich) => insert(rich, range.start, range.end),
            None => false,
        };
        if !inserted {
            return false;
        }
        self.history.break_run();
        self.refresh_rich(&before);
        self.outbox.push(Out::TextChanged);
        true
    }

    /// Whether Tab (indent) and Shift+Tab (unindent) act on the list at the caret, in rich mode:
    /// `(indent, unindent)`. Both are false outside rich mode, where Tab keeps moving the focus.
    pub fn rich_list_keys(&self) -> (bool, bool) {
        match self.rich_states() {
            Some(states) => (
                states.indent != rich::ActionState::Disabled,
                states.unindent != rich::ActionState::Disabled,
            ),
            None => (false, false),
        }
    }

    /// What the link button does at the selection, in rich mode; `None` outside it.
    pub fn rich_link_state(&self) -> Option<rich::LinkState> {
        self.rich.as_ref().map(|rich| rich.link_state())
    }

    /// Syncs the model with the editor after an edit that changed the editor text from `old`,
    /// then shows the display text. Returns whether the text changed.
    pub(super) fn rich_commit(&mut self, old: &str) -> bool {
        let new = self.content.text();
        let synced = match self.rich.as_mut() {
            Some(rich) => rich.sync_text(old, &new),
            None => return false,
        };
        self.show_display(old, synced)
    }

    /// Shows the model's state after a change made on the model alone (format, undo, redo).
    /// Returns whether the text changed.
    fn refresh_rich(&mut self, old: &str) -> bool {
        let synced = match self.rich.as_ref() {
            Some(rich) => synced_of(rich),
            None => return false,
        };
        self.show_display(old, synced)
    }

    /// Gives the editor selection to the model, so that rich actions apply to it.
    pub(super) fn select_in_rich(&mut self) {
        let selection = self.selection_range();
        if let Some(rich) = self.rich.as_mut() {
            rich.select(selection.start, selection.end);
        }
    }

    /// Applies an edit made in rich mode: the editor performs it, then the model follows.
    pub(super) fn rich_edit(&mut self, edit: Edit) {
        match edit {
            Edit::Indent => self.apply_rich(RichAction::Indent),
            Edit::Unindent => self.apply_rich(RichAction::Unindent),
            edit => {
                let before = self.text();
                self.content.perform(Action::Edit(edit));
                if self.rich_commit(&before) {
                    self.outbox.push(Out::TextChanged);
                }
            }
        }
    }

    /// Undo or redo in rich mode: the model does it, and the editor shows the result.
    pub(super) fn rich_step(&mut self, step: Step) {
        let before = self.text();
        if let Some(rich) = self.rich.as_mut() {
            match step {
                Step::Undo => rich.undo(),
                Step::Redo => rich.redo(),
            }
        }
        self.history.break_run();
        if self.refresh_rich(&before) {
            self.outbox.push(Out::TextChanged);
        }
    }

    /// Sends the model's HTML in rich mode. Like the Markdown path, the composer keeps its text
    /// and attachments: the app calls [`State::clear`] once the send went through.
    pub(super) fn submit_rich(&mut self) {
        // Spaces and line breaks only are nothing to send, as in the Markdown path (which trims).
        let blank = self.plain_text().trim().is_empty();
        if (blank && self.attachments.is_empty()) || self.refuse_failed_edit() {
            return;
        }
        let body = if blank {
            String::new()
        } else {
            self.rich_html().unwrap_or_default()
        };
        self.outbox.push(Out::Submit {
            text: body,
            format: TextFormat::Html,
            attachments: self.attachments(),
        });
    }
}

/// Whether `text` has `@room` as a word: at the start or after whitespace or an opening bracket
/// or quote, and followed by the end, whitespace, or punctuation that does not join a word. So
/// `@room!` and `@room.` count, while `@roomy`, `@room.org` and `a@room` do not.
pub fn mentions_room_text(text: &str) -> bool {
    const TOKEN: &str = "@room";
    text.match_indices(TOKEN).any(|(at, _)| {
        let before_ok = text[..at]
            .chars()
            .next_back()
            .is_none_or(|c| c.is_whitespace() || "([{\"'".contains(c));
        let rest = &text[at + TOKEN.len()..];
        let after_ok = match rest.chars().next() {
            None => true,
            Some(c) if c.is_whitespace() => true,
            Some(c) if ".,!?;:)]}\"'".contains(c) => {
                !rest[c.len_utf8()..].starts_with(char::is_alphanumeric)
            }
            Some(_) => false,
        };
        before_ok && after_ok
    })
}

#[cfg(test)]
mod tests {
    use super::mentions_room_text;

    #[test]
    fn at_room_word_is_matched() {
        assert!(mentions_room_text("@room"));
        assert!(mentions_room_text("hi @room"));
        assert!(mentions_room_text("@room hello"));
        assert!(mentions_room_text("hi @room!"));
        assert!(mentions_room_text("(@room)"));
        assert!(mentions_room_text("end @room."));
    }

    #[test]
    fn at_room_inside_a_word_is_not_matched() {
        assert!(!mentions_room_text(""));
        assert!(!mentions_room_text("hi"));
        assert!(!mentions_room_text("@roomy"));
        assert!(!mentions_room_text("@room.org"));
        assert!(!mentions_room_text("mail a@room"));
        assert!(!mentions_room_text("@ROOM"));
    }
}
