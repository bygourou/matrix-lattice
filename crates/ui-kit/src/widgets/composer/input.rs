use super::*;

impl State {
    /// Replaces the bytes `range` of the text with `with`, as one undoable edit: the caret ends
    /// after the new text, and the decorations move with it. A decoration that covers replaced
    /// text is dropped (its text is gone), even when the source is at [`MAX_DECORATIONS`]:
    /// removing text never fails. `with` is normalised and cut at the cap as a paste is. Returns
    /// `false`, and changes nothing, when the range is not on character boundaries inside the
    /// text, when it is empty and `with` is empty, or when the composer is disabled.
    pub fn replace_range(&mut self, range: Range<usize>, with: &str) -> bool {
        if !self.enabled {
            return false;
        }
        let before = snapshot_of(&self.content);
        let text = &before.text;
        let valid = range.start <= range.end
            && range.end <= text.len()
            && text.is_char_boundary(range.start)
            && text.is_char_boundary(range.end);
        if !valid || (range.is_empty() && with.is_empty()) {
            return false;
        }
        let kept = text.len() - range.len();
        let with = cut(&normalise_paste(with), MAX_BYTES.saturating_sub(kept)).to_owned();

        self.history.break_run();
        self.content.move_to(Cursor {
            position: position_of(text, range.end),
            selection: Some(position_of(text, range.start)),
        });
        if with.is_empty() {
            self.content.perform(Action::Edit(Edit::Delete));
        } else {
            self.content
                .perform(Action::Edit(Edit::Paste(Arc::new(with))));
        }
        let after = self.content.text();
        self.len = after.len();
        if after != before.text {
            if self.is_rich() {
                self.rich_commit(&before.text);
            } else {
                // The change is known exactly here: a comparison of the texts could not tell
                // which of several identical bytes was replaced.
                if !self.decorations.is_empty() {
                    self.decorations.remap(Change {
                        start: range.start,
                        removed: range.len(),
                        inserted: after.len().saturating_sub(kept),
                    });
                }
                self.history.record(before);
            }
            self.outbox.push(Out::TextChanged);
        }
        true
    }

    /// Applies a Markdown format to the selection (the format bar), as one undoable edit. With
    /// no selection the markers go in and the caret goes between them. The new text is
    /// selected, or the caret placed for the markers (see [`format`]). Does nothing while the
    /// composer is disabled.
    pub fn apply_format(&mut self, action: FormatAction) {
        if self.is_rich() {
            // Markdown markers would be literal text in the rich model: the same keys apply the
            // rich action. A link needs its URL, which the link dialog asks for.
            let rich = match action {
                FormatAction::Bold => RichAction::Bold,
                FormatAction::Italics => RichAction::Italic,
                FormatAction::Strikethrough => RichAction::Strike,
                FormatAction::Code => RichAction::InlineCode,
                FormatAction::Quote => RichAction::Quote,
                FormatAction::Link => return,
            };
            self.apply_rich(rich);
            return;
        }
        let text = self.text();
        let edit = format::plan(&text, self.selection_range(), action);
        if !self.replace_range(edit.range.clone(), &edit.with) {
            return;
        }
        // `replace_range` put the caret after the new text: move it to `select`.
        let text = self.text();
        let start = edit.range.start + edit.select.start;
        let end = edit.range.start + edit.select.end;
        if end <= text.len() && text.is_char_boundary(start) && text.is_char_boundary(end) {
            self.content.move_to(Cursor {
                position: position_of(&text, end),
                selection: (start != end).then(|| position_of(&text, start)),
            });
        }
    }

    /// Applies a message. Returns the task the app must run: the thumbnail decode of an added
    /// image. Every other message returns [`Task::none`].
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Edit(action) => self.edit(action),
            Message::Undo => self.step(Step::Undo),
            Message::Redo => self.step(Step::Redo),
            Message::Format(action) => self.apply_format(action),
            Message::Submit => self.submit(),
            Message::EditLast => {
                if self.enabled {
                    self.history.break_run();
                    self.outbox.push(Out::EditLast);
                }
            }
            Message::PasteRequested => {
                if self.enabled {
                    self.outbox.push(Out::PasteRequested);
                }
            }
            Message::AttachmentAdded(attachment) => return self.attach(attachment),
            Message::ThumbnailReady {
                id,
                generation,
                thumbnail,
            } => self.set_thumbnail(id, generation, thumbnail),
            Message::RemoveAttachment(index) => {
                if self.enabled {
                    self.remove_attachment(index);
                }
            }
            Message::ClearAttachments => {
                if self.enabled {
                    self.clear_attachments();
                }
            }
            Message::EditAttachment(id) => {
                if self.enabled && self.image_editing && self.edit_source(id).is_some() {
                    self.outbox.push(Out::EditAttachment(id));
                }
            }
            Message::EditReady(ticket, result) => self.edit_ready(ticket, result),
            Message::DecorationClicked { source, id, anchor } => {
                if self.enabled {
                    self.outbox
                        .push(Out::DecorationClicked { source, id, anchor });
                }
            }
            Message::Autocomplete(key) => {
                if self.enabled && self.autocomplete.takes(key) {
                    self.autocomplete_keys.push(key);
                    if self.autocomplete_keys.len() > MAX_AUTOCOMPLETE_KEYS {
                        self.autocomplete_keys.remove(0);
                    }
                }
            }
        }
        Task::none()
    }

    /// Replaces the content with `text` and the caret at its end; the length follows.
    pub(super) fn replace(&mut self, text: &str) {
        let old = self.text_if_decorated();
        self.content = Content::with_text(text);
        self.content.perform(Action::Move(Motion::DocumentEnd));
        self.len = text.len();
        if let Some(old) = old {
            self.remap_decorations(&old, text);
        }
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
                self.select_in_rich();
                return;
            }
        };
        let selected = self.content.selection().map_or(0, |s| s.len());
        let Some(edit) = self.fit(edit, selected) else {
            self.history.break_run();
            return;
        };
        if self.is_rich() {
            // The model keeps its own undo history: the snapshot history is not used.
            self.rich_edit(edit);
            return;
        }
        if let (Edit::Insert(' ') | Edit::Enter, 0) = (&edit, selected) {
            self.replace_emoticon_before_caret();
        }
        if let Edit::Insert(c) = &edit
            && selected > 0
            && self.surround_selection(*c)
        {
            return;
        }

        if let (Edit::Insert(c), 0) = (&edit, selected) {
            // A typed character always changes the text: no comparison. The text is copied
            // only when decorations exist, before and after, so that they can follow it.
            let bytes = c.len_utf8();
            self.history.record_typing(|| snapshot_of(&self.content));
            let old = self.text_if_decorated();
            let cursor = self.content.cursor();
            self.content.perform(Action::Edit(edit.clone()));
            self.len += bytes;
            self.follow_decorations(old, cursor, &edit);
            self.outbox.push(Out::TextChanged);
            return;
        }

        let before = snapshot_of(&self.content);
        let cursor = self.content.cursor();
        self.content.perform(Action::Edit(edit.clone()));
        let after = self.content.text();
        self.len = after.len();
        if after != before.text {
            self.remap_for_edit(&before.text, cursor, &edit, &after);
            self.history.record(before);
            self.outbox.push(Out::TextChanged);
        } else {
            self.history.break_run();
        }
    }

    /// With the Automatically replace emoticons switch on, a text emoticon that is the word before
    /// the caret becomes its emoji, as one undoable edit. The word starts at the text's start or
    /// after a whitespace, so `a:)` is left alone. Returns `false`, and changes nothing, when the
    /// switch is off, the composer is rich or not Markdown, or the word is no emoticon.
    fn replace_emoticon_before_caret(&mut self) -> bool {
        if !self.auto_replace_emoji || self.is_rich() || self.format != TextFormat::Markdown {
            return false;
        }
        let text = self.text();
        let caret = self.caret_byte();
        let start = text[..caret]
            .char_indices()
            .rev()
            .find(|(_, c)| c.is_whitespace())
            .map_or(0, |(at, c)| at + c.len_utf8());
        let Some(glyph) = data::by_emoticon(&text[start..caret]) else {
            return false;
        };
        self.replace_range(start..caret, glyph)
    }

    /// Wraps the selection in the pair of `open` when the Surround with switch is on and `open`
    /// has a pair (see [`surround_close`]). The wrapped text, markers included, is one undoable
    /// edit, and the text inside the markers stays selected. Returns `false`, and changes
    /// nothing, otherwise (the typed character then replaces the selection as usual).
    fn surround_selection(&mut self, open: char) -> bool {
        let Some(close) = surround_close(open) else {
            return false;
        };
        if !self.surround_with || self.len + open.len_utf8() + close.len_utf8() > MAX_BYTES {
            return false;
        }
        let range = self.selection_range();
        let text = self.text();
        let Some(inner) = text.get(range.clone()) else {
            return false;
        };
        let wrapped = format!("{open}{inner}{close}");
        if !self.replace_range(range.clone(), &wrapped) {
            return false;
        }
        let start = range.start + open.len_utf8();
        let end = start + range.len();
        let text = self.text();
        if end <= text.len() && text.is_char_boundary(start) && text.is_char_boundary(end) {
            self.content.move_to(Cursor {
                position: position_of(&text, end),
                selection: (start != end).then(|| position_of(&text, start)),
            });
        }
        true
    }

    /// The edit as it may be applied under [`MAX_BYTES`], given `selected` bytes selected
    /// (they are replaced), or `None` when nothing fits.
    fn fit(&self, edit: Edit, selected: usize) -> Option<Edit> {
        let kept = self.len.saturating_sub(selected);
        let room = MAX_BYTES.saturating_sub(kept);
        match edit {
            Edit::Insert(c) => (c.len_utf8() <= room).then_some(Edit::Insert(c)),
            Edit::Paste(text) => {
                let normalised = normalise_paste(&text);
                let cut = cut(&normalised, room);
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
        if self.is_rich() {
            self.rich_step(step);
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
        if self.is_rich() {
            self.submit_rich();
            return;
        }
        let text = self.text();
        let (format, body) = split_format(&text, self.format);
        if body.is_empty() && self.attachments.is_empty() {
            return;
        }
        let body = body.to_owned();
        if self.refuse_failed_edit() {
            return;
        }
        self.outbox.push(Out::Submit {
            text: body,
            format,
            attachments: self.attachments(),
        });
    }
}
