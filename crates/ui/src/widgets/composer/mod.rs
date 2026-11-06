//! Composer (W5.6a, W5.6b): the multi-line box where a message is written. It grows from one
//! line to about eight, then scrolls. Enter sends, Shift+Enter breaks the line, Ctrl/Cmd+Z and
//! Ctrl+Shift+Z (or Ctrl+Y) undo and redo, and Up in an empty composer asks to edit the last
//! message.
//!
//! The text is Markdown by default; a format toggle switches it to plain text. A message can
//! start with `/plain ` or `/markdown ` (lower case, at the very start) to pick the format for
//! that one send only. Files and images are attachments (see [`Attachment`]); the app reads
//! them and hands them over with [`Message::AttachmentAdded`]. Ctrl/Cmd+V, Ctrl+Shift+V and
//! Shift+Insert paste text through the editor, from iced's window clipboard, and also send
//! [`Out::PasteRequested`] so the app can look at the clipboard for an image or a file. The
//! composer has no OS clipboard access of its own.
//!
//! [`State`] owns the text, its undo history and the attachments. The app sends [`Message`]s
//! to it with [`State::update`], which returns the [`Task`] the app must run (the thumbnail
//! decode of an added image). It reads what the user did with [`State::take_outbox`], and sets
//! the text with [`State::set_text`] or [`State::clear`] (those two do not emit
//! [`Out::TextChanged`]). [`view`] draws it from the active tokens.
//!
//! Limits: the text is capped at [`MAX_BYTES`] (set_text and paste are cut at the cap, typing
//! is refused past it). Undo is the composer's own; the stock editor has none. An IME commit
//! arrives as a paste, so it is subject to the cap and to undo as one step. Known gap: Enter
//! pressed while an IME preedit is open sends the message, because the stock editor keeps the
//! preedit private and it cannot be checked from a key binding (5.6c, fork). Accessibility is
//! not covered here (5.13). The IME candidate window is placed by the editor, and fcitx5 and
//! IBus were not tested. Attachments are capped by [`MAX_ATTACHMENTS`], by
//! [`MAX_ATTACHMENT_BYTES`] each and by [`MAX_TOTAL_BYTES`] in all. Pasted text and set text
//! are normalised: line endings become `\n` and control characters other than tab and newline
//! are dropped.
//!
//! Cost: typing copies no text, except once when a typing run starts (its undo snapshot).
//! Other edits (deletions, newlines, pastes, undo) copy the text before and after, because
//! the undo entry needs it. An image attachment's thumbnail is decoded once, on the blocking
//! pool, after it is added (see `attachments.rs`).

mod attachments;
mod history;
mod keys;
mod view;

use std::sync::Arc;

use iced::Task;
use iced::widget::Id;
use iced::widget::image::Handle;
use iced::widget::text_editor::{self, Action, Cursor, Edit, Motion};
use lattice_core::api::timeline::TextFormat;

pub use attachments::{
    AttachError, Attachment, AttachmentKind, MAX_ATTACHMENT_BYTES, MAX_ATTACHMENTS, MAX_TOTAL_BYTES,
};
pub use view::{attachment_remove_id, format_toggle_id, view};

use attachments::{Chip, thumbnail_task, validate};
use history::History;

/// Largest text the composer holds, in bytes. `set_text` and pastes past it are cut at a
/// character boundary; typing past it is refused.
pub const MAX_BYTES: usize = 64 * 1024;

/// The id of the editor, for tests and focus.
pub fn editor_id() -> Id {
    Id::new("composer.input")
}

/// The composer's state: the text, its undo history, the attachments and the outbox.
pub struct State {
    content: text_editor::Content,
    /// The length of the text in bytes, kept without reading the whole text on each key.
    len: usize,
    history: History<Snapshot>,
    attachments: Vec<Chip>,
    /// The id the next attachment gets. Ids are not reused, so a late thumbnail answer cannot
    /// reach another attachment.
    next_id: u64,
    format: TextFormat,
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
    /// Send the text, if it is not blank or an attachment is there.
    Submit,
    /// Ask the app to edit the last message sent (Up in an empty composer).
    EditLast,
    /// Ctrl/Cmd+V, Ctrl+Shift+V or Shift+Insert: the text was pasted if the clipboard had text;
    /// the app reads the clipboard and sends [`Message::AttachmentAdded`] for an image or a file.
    PasteRequested,
    /// The app read an attachment (from the clipboard or a file dialog): add it.
    AttachmentAdded(Attachment),
    /// The thumbnail of attachment `id` is decoded, or failed (`None`). Sent by the task that
    /// [`State::add_attachment`] returns; ignored if the attachment was removed meanwhile.
    ThumbnailReady { id: u64, thumbnail: Option<Handle> },
    /// Remove the attachment at this index (its × button).
    RemoveAttachment(usize),
    /// Switch between Markdown and plain text for the next sends.
    ToggleFormat,
}

/// What the user did, for the app to act on. Read with [`State::take_outbox`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Out {
    /// A message to send: the text without its format prefix and trimmed (empty when only the
    /// attachments are sent), its format, and the attachments. The composer keeps the text and
    /// the attachments: the app calls [`State::clear`] once the send went through.
    Submit {
        text: String,
        format: TextFormat,
        attachments: Vec<Attachment>,
    },
    /// The user asked to edit the last message.
    EditLast,
    /// The text changed by typing, pasting, deleting or undo/redo.
    TextChanged,
    /// The user pressed a paste key. The text part was already applied; the app should look at
    /// the clipboard for an image or a file.
    PasteRequested,
    /// An attachment was refused. The app shows [`AttachError::user_message`].
    AttachmentRejected(AttachError),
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
            attachments: Vec::new(),
            next_id: 0,
            format: TextFormat::Markdown,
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

    /// Replaces the text, normalised as a paste is (line endings, control characters) and cut at
    /// [`MAX_BYTES`]. Puts the caret at its end and forgets the undo history.
    pub fn set_text(&mut self, text: &str) {
        let normalised = normalise_paste(text);
        self.replace(cut(&normalised, MAX_BYTES));
        self.history.clear();
    }

    /// Empties the composer: the text, the undo history and the attachments. The format
    /// stays as the user set it.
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

    /// The attachments, oldest first. Cloning them shares the bytes.
    pub fn attachments(&self) -> Vec<Attachment> {
        self.attachments
            .iter()
            .map(|chip| chip.attachment.clone())
            .collect()
    }

    /// Adds an attachment. For an image in the limit, the returned [`Task`] decodes its
    /// thumbnail on the blocking pool and answers with [`Message::ThumbnailReady`]: the app
    /// runs it (by returning it from its update). Until then the chip shows a generic icon.
    /// Other attachments return [`Task::none`].
    ///
    /// Errors: [`AttachError::Disabled`] while disabled; empty; larger than
    /// [`MAX_ATTACHMENT_BYTES`]; the message already has [`MAX_ATTACHMENTS`]; the total would
    /// pass [`MAX_TOTAL_BYTES`]. The same file added twice is kept twice and sent twice.
    pub fn add_attachment(&mut self, attachment: Attachment) -> Result<Task<Message>, AttachError> {
        self.check(&attachment)?;
        let id = self.next_id();
        let task = thumbnail_task(id, &attachment);
        self.attachments.push(Chip::new(id, attachment));
        Ok(task)
    }

    /// Adds an attachment with its thumbnail already decoded, with no task. For fixtures and
    /// previews, which have no runtime to run the decode. The app uses
    /// [`State::add_attachment`].
    ///
    /// Errors: the same as [`State::add_attachment`].
    pub fn with_thumbnail(
        &mut self,
        attachment: Attachment,
        thumbnail: Handle,
    ) -> Result<(), AttachError> {
        self.check(&attachment)?;
        let id = self.next_id();
        let mut chip = Chip::new(id, attachment);
        chip.thumbnail = Some(thumbnail);
        self.attachments.push(chip);
        Ok(())
    }

    /// Removes the attachment at `index` and returns it, or `None` when there is none there.
    pub fn remove_attachment(&mut self, index: usize) -> Option<Attachment> {
        (index < self.attachments.len()).then(|| self.attachments.remove(index).attachment)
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

    /// The events since the last call, oldest first.
    pub fn take_outbox(&mut self) -> Vec<Out> {
        std::mem::take(&mut self.outbox)
    }

    /// Applies a message. Returns the task the app must run: the thumbnail decode of an added
    /// image. Every other message returns [`Task::none`].
    pub fn update(&mut self, message: Message) -> Task<Message> {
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
            Message::PasteRequested => {
                if self.enabled {
                    self.outbox.push(Out::PasteRequested);
                }
            }
            Message::AttachmentAdded(attachment) => return self.attach(attachment),
            Message::ThumbnailReady { id, thumbnail } => self.set_thumbnail(id, thumbnail),
            Message::RemoveAttachment(index) => {
                if self.enabled {
                    self.remove_attachment(index);
                }
            }
            Message::ToggleFormat => {
                if self.enabled {
                    self.format = match self.format {
                        TextFormat::Plain => TextFormat::Markdown,
                        TextFormat::Markdown => TextFormat::Plain,
                    };
                }
            }
        }
        Task::none()
    }

    /// The editor content, for the view.
    pub(super) fn content(&self) -> &text_editor::Content {
        &self.content
    }

    /// Adds an attachment that came in as a message. A refusal is logged and reported to the
    /// app through the outbox.
    fn attach(&mut self, attachment: Attachment) -> Task<Message> {
        match self.add_attachment(attachment) {
            Ok(task) => task,
            Err(err) => {
                tracing::warn!(%err, "attachment refused");
                self.outbox.push(Out::AttachmentRejected(err));
                Task::none()
            }
        }
    }

    /// Gives the decoded thumbnail to attachment `id`. An id that is gone is ignored.
    fn set_thumbnail(&mut self, id: u64, thumbnail: Option<Handle>) {
        if let Some(chip) = self.attachments.iter_mut().find(|chip| chip.id == id) {
            chip.thumbnail = thumbnail;
        }
    }

    /// Whether `attachment` can be added now, and why not.
    fn check(&self, attachment: &Attachment) -> Result<(), AttachError> {
        if !self.enabled {
            return Err(AttachError::Disabled);
        }
        if self.attachments.len() >= MAX_ATTACHMENTS {
            return Err(AttachError::TooMany {
                max: MAX_ATTACHMENTS,
            });
        }
        validate(attachment)?;
        let total = self
            .attachments
            .iter()
            .fold(attachment.size(), |sum, chip| {
                sum.saturating_add(chip.attachment.size())
            });
        if total > MAX_TOTAL_BYTES {
            return Err(AttachError::TotalTooLarge {
                max: MAX_TOTAL_BYTES,
            });
        }
        Ok(())
    }

    fn next_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        id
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
        let (format, body) = split_format(&text, self.format);
        if body.is_empty() && self.attachments.is_empty() {
            return;
        }
        self.outbox.push(Out::Submit {
            text: body.to_owned(),
            format,
            attachments: self.attachments(),
        });
    }
}

/// The format of a message and its text. A `/plain` or `/markdown` prefix at the very start of
/// the text, in lower case and followed by whitespace or by nothing, picks the format for this
/// send and is removed; the rest is trimmed, so a prefix with nothing after it leaves an empty
/// body. Any other text keeps `default`, trimmed: `/me`, `/plainly`, `/PLAIN x` and a space
/// before the prefix all stay literal.
fn split_format(text: &str, default: TextFormat) -> (TextFormat, &str) {
    const COMMANDS: [(&str, TextFormat); 2] = [
        ("/plain", TextFormat::Plain),
        ("/markdown", TextFormat::Markdown),
    ];
    for (command, format) in COMMANDS {
        let Some(rest) = text.strip_prefix(command) else {
            continue;
        };
        if rest.is_empty() || rest.starts_with(char::is_whitespace) {
            return (format, rest.trim());
        }
    }
    (default, text.trim())
}

/// Pasted or set text as the composer keeps it: line endings become `\n`, and control
/// characters other than tab and newline are dropped. Format controls (bidi marks and the
/// like) are not control characters for this purpose and are kept.
fn normalise_paste(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|&c| c == '\n' || c == '\t' || !c.is_control())
        .collect()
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
            let _ = state.update(Message::Edit(Action::Edit(Edit::Insert(c))));
        }
    }

    fn motion(state: &mut State, motion: Motion) {
        let _ = state.update(Message::Edit(Action::Move(motion)));
    }

    fn paste(state: &mut State, text: &str) {
        let _ = state.update(Message::Edit(Action::Edit(Edit::Paste(Arc::new(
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
    fn set_text_normalises_like_a_paste() {
        let mut state = State::new();
        state.set_text("a\r\nb\rc\u{7}d\u{0}\te");
        assert_eq!(state.text(), "a\nb\ncd\te");
        assert_eq!(state.len, state.text().len());
    }

    #[test]
    fn set_text_keeps_bidi_format_controls() {
        let mut state = State::new();
        state.set_text("\u{202e}abc\u{200f}");
        assert_eq!(state.text(), "\u{202e}abc\u{200f}");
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
        let _ = state.update(Message::Edit(Action::Edit(Edit::Backspace)));
        assert_eq!(state.len, state.text().len());
        let _ = state.update(Message::Undo);
        assert_eq!(state.len, state.text().len());
        let _ = state.update(Message::Redo);
        assert_eq!(state.len, state.text().len());
    }

    #[test]
    fn typing_then_undo_undoes_the_whole_run() {
        let mut state = State::new();
        typed(&mut state, "abc");
        assert_eq!(state.text(), "abc");
        let _ = state.update(Message::Undo);
        assert_eq!(state.text(), "");
        let _ = state.update(Message::Redo);
        assert_eq!(state.text(), "abc");
    }

    #[test]
    fn a_paste_is_one_undo_step() {
        let mut state = State::new();
        typed(&mut state, "ab");
        paste(&mut state, "cd");
        assert_eq!(state.text(), "abcd");
        let _ = state.update(Message::Undo);
        assert_eq!(state.text(), "ab");
        let _ = state.update(Message::Redo);
        assert_eq!(state.text(), "abcd");
    }

    #[test]
    fn a_caret_move_splits_the_typing_run() {
        let mut state = State::new();
        typed(&mut state, "abc");
        motion(&mut state, Motion::Left);
        typed(&mut state, "x");
        assert_eq!(state.text(), "abxc");
        let _ = state.update(Message::Undo);
        assert_eq!(state.text(), "abc");
        let _ = state.update(Message::Undo);
        assert_eq!(state.text(), "");
    }

    #[test]
    fn undo_restores_the_caret() {
        let mut state = State::new();
        typed(&mut state, "abc");
        motion(&mut state, Motion::Left);
        typed(&mut state, "x");
        let _ = state.update(Message::Undo);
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
        let _ = state.update(Message::Undo);
        let _ = state.update(Message::Redo);
        typed(&mut state, "y");
        assert_eq!(state.text(), "abxyc");
    }

    #[test]
    fn a_new_edit_clears_redo() {
        let mut state = State::new();
        typed(&mut state, "a");
        let _ = state.update(Message::Undo);
        typed(&mut state, "b");
        let _ = state.update(Message::Redo);
        assert_eq!(state.text(), "b");
    }

    #[test]
    fn undo_and_redo_emit_text_changed() {
        let mut state = State::new();
        typed(&mut state, "a");
        state.take_outbox();
        let _ = state.update(Message::Undo);
        assert_eq!(state.take_outbox(), vec![Out::TextChanged]);
    }

    #[test]
    fn undo_with_nothing_to_undo_emits_nothing() {
        let mut state = State::new();
        let _ = state.update(Message::Undo);
        let _ = state.update(Message::Redo);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn set_text_forgets_the_history() {
        let mut state = State::new();
        typed(&mut state, "a");
        state.set_text("b");
        let _ = state.update(Message::Undo);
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
        let _ = state.update(Message::Edit(Action::Edit(Edit::Backspace)));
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

    fn submitted(text: &str, format: TextFormat) -> Out {
        Out::Submit {
            text: text.into(),
            format,
            attachments: Vec::new(),
        }
    }

    fn png_attachment(name: &str) -> Attachment {
        Attachment::new(name, "image/png", attachments::png_bytes(4, 4))
    }

    /// What a send of `text` produces, from an empty composer in Markdown.
    fn sent(text: &str) -> Vec<Out> {
        let mut state = State::new();
        state.set_text(text);
        let _ = state.update(Message::Submit);
        state.take_outbox()
    }

    #[test]
    fn submit_sends_the_trimmed_text() {
        let mut state = State::new();
        state.set_text("  hi there \n");
        let _ = state.update(Message::Submit);
        assert_eq!(
            state.take_outbox(),
            vec![submitted("hi there", TextFormat::Markdown)]
        );
        assert_eq!(state.text(), "  hi there \n");
    }

    #[test]
    fn markdown_is_the_default_and_the_toggle_switches_it() {
        let mut state = State::new();
        assert_eq!(state.format(), TextFormat::Markdown);
        let _ = state.update(Message::ToggleFormat);
        assert_eq!(state.format(), TextFormat::Plain);
        state.set_text("hi");
        let _ = state.update(Message::Submit);
        assert_eq!(
            state.take_outbox(),
            vec![submitted("hi", TextFormat::Plain)]
        );
        let _ = state.update(Message::ToggleFormat);
        assert_eq!(state.format(), TextFormat::Markdown);
    }

    #[test]
    fn plain_prefix_sends_plain_for_one_send_only() {
        let mut state = State::new();
        state.set_text("/plain *not bold*");
        let _ = state.update(Message::Submit);
        assert_eq!(
            state.take_outbox(),
            vec![submitted("*not bold*", TextFormat::Plain)]
        );
        assert_eq!(state.format(), TextFormat::Markdown);
        state.set_text("next");
        let _ = state.update(Message::Submit);
        assert_eq!(
            state.take_outbox(),
            vec![submitted("next", TextFormat::Markdown)]
        );
    }

    #[test]
    fn markdown_prefix_overrides_the_plain_toggle() {
        let mut state = State::new();
        state.set_format(TextFormat::Plain);
        state.set_text("/markdown **bold**");
        let _ = state.update(Message::Submit);
        assert_eq!(
            state.take_outbox(),
            vec![submitted("**bold**", TextFormat::Markdown)]
        );
        assert_eq!(state.format(), TextFormat::Plain);
    }

    #[test]
    fn a_prefix_is_literal_without_whitespace_in_lower_case_at_the_start() {
        for (text, literal) in [
            ("/plainly hi", "/plainly hi"),
            ("/me waves", "/me waves"),
            ("/plainfoo", "/plainfoo"),
            ("/PLAIN x", "/PLAIN x"),
            (" /plain x", "/plain x"),
            ("/Markdown x", "/Markdown x"),
        ] {
            assert_eq!(
                sent(text),
                vec![submitted(literal, TextFormat::Markdown)],
                "{text:?}"
            );
        }
    }

    #[test]
    fn a_dangling_prefix_sends_nothing_and_keeps_the_composer() {
        for text in [
            "/plain",
            "/plain   ",
            "/plain\u{a0}",
            "/markdown\n",
            "/markdown",
        ] {
            let mut state = State::new();
            state.set_text(text);
            let _ = state.update(Message::Submit);
            assert!(state.take_outbox().is_empty(), "{text:?}");
            assert_eq!(state.text(), text, "{text:?}");
        }
    }

    #[test]
    fn a_dangling_prefix_with_an_attachment_sends_an_empty_body() {
        let mut state = State::new();
        let _ = state
            .add_attachment(png_attachment("a.png"))
            .expect("added");
        state.set_text("/plain   ");
        let _ = state.update(Message::Submit);
        assert_eq!(
            state.take_outbox(),
            vec![Out::Submit {
                text: String::new(),
                format: TextFormat::Plain,
                attachments: vec![png_attachment("a.png")],
            }]
        );
    }

    #[test]
    fn a_prefix_may_be_followed_by_a_line_break() {
        let mut state = State::new();
        state.set_text("/plain\nline");
        let _ = state.update(Message::Submit);
        assert_eq!(
            state.take_outbox(),
            vec![submitted("line", TextFormat::Plain)]
        );
    }

    #[test]
    fn an_attachment_alone_is_a_send() {
        let mut state = State::new();
        let _ = state
            .add_attachment(png_attachment("a.png"))
            .expect("added");
        let _ = state.update(Message::Submit);
        assert_eq!(
            state.take_outbox(),
            vec![Out::Submit {
                text: String::new(),
                format: TextFormat::Markdown,
                attachments: vec![png_attachment("a.png")],
            }]
        );
        // The composer keeps the attachment until the app clears it.
        assert_eq!(state.attachments().len(), 1);
        state.clear();
        assert!(state.attachments().is_empty());
    }

    #[test]
    fn at_most_ten_attachments_and_no_empty_ones() {
        let mut state = State::new();
        for i in 0..MAX_ATTACHMENTS {
            let _ = state
                .add_attachment(png_attachment(&format!("{i}.png")))
                .expect("added");
        }
        assert_eq!(
            state.add_attachment(png_attachment("extra.png")).err(),
            Some(AttachError::TooMany {
                max: MAX_ATTACHMENTS
            })
        );
        assert_eq!(state.attachments().len(), MAX_ATTACHMENTS);

        let mut state = State::new();
        let empty = Attachment::new("e", "text/plain", Vec::new());
        assert!(matches!(
            state.add_attachment(empty),
            Err(AttachError::Empty { .. })
        ));
        assert!(state.attachments().is_empty());
    }

    #[test]
    fn duplicates_are_kept_and_sent_twice() {
        let mut state = State::new();
        let _ = state
            .add_attachment(png_attachment("a.png"))
            .expect("added");
        let _ = state
            .add_attachment(png_attachment("a.png"))
            .expect("added");
        assert_eq!(state.attachments().len(), 2);
        let _ = state.update(Message::Submit);
        let out = state.take_outbox();
        let Some(Out::Submit { attachments, .. }) = out.first() else {
            panic!("a submit was expected: {out:?}");
        };
        assert_eq!(attachments.len(), 2);
    }

    #[test]
    fn the_total_of_the_attachments_is_capped() {
        let shared = Arc::new(vec![0; MAX_ATTACHMENT_BYTES]);
        let big = |name: &str| Attachment {
            name: name.to_owned(),
            mime: "application/octet-stream".to_owned(),
            data: Arc::clone(&shared),
        };
        let mut state = State::new();
        let _ = state.add_attachment(big("a")).expect("added");
        let _ = state.add_attachment(big("b")).expect("added");
        // Two of 100 MiB make exactly the total; one more byte does not fit.
        let one_byte = Attachment::new("c", "application/octet-stream", vec![1]);
        assert_eq!(
            state.add_attachment(one_byte).err(),
            Some(AttachError::TotalTooLarge {
                max: MAX_TOTAL_BYTES
            })
        );
        assert_eq!(state.attachments().len(), 2);
    }

    #[test]
    fn remove_attachment_returns_it_by_index() {
        let mut state = State::new();
        let _ = state
            .add_attachment(png_attachment("a.png"))
            .expect("added");
        let _ = state
            .add_attachment(png_attachment("b.png"))
            .expect("added");
        assert_eq!(
            state.remove_attachment(0).map(|a| a.name),
            Some("a.png".to_owned())
        );
        assert_eq!(state.remove_attachment(5), None);
        assert_eq!(state.attachments().len(), 1);
    }

    #[test]
    fn attachment_messages_add_and_remove_while_enabled() {
        let mut state = State::new();
        let _ = state.update(Message::AttachmentAdded(png_attachment("a.png")));
        assert_eq!(state.attachments().len(), 1);
        let _ = state.update(Message::RemoveAttachment(0));
        assert!(state.attachments().is_empty());
    }

    #[test]
    fn a_refused_attachment_is_reported_to_the_app() {
        let mut state = State::new();
        let empty = Attachment::new("e.txt", "text/plain", Vec::new());
        let _ = state.update(Message::AttachmentAdded(empty.clone()));
        assert_eq!(
            state.take_outbox(),
            vec![Out::AttachmentRejected(AttachError::Empty {
                name: "e.txt".to_owned()
            })]
        );
        assert!(state.attachments().is_empty());
    }

    #[test]
    fn disabled_takes_no_attachments_and_no_format_or_paste_input() {
        let mut state = State::new();
        state.set_enabled(false);
        assert_eq!(
            state.add_attachment(png_attachment("a.png")).err(),
            Some(AttachError::Disabled)
        );
        let _ = state.update(Message::AttachmentAdded(png_attachment("a.png")));
        assert_eq!(
            state.take_outbox(),
            vec![Out::AttachmentRejected(AttachError::Disabled)]
        );
        assert!(state.attachments().is_empty());
        let _ = state.update(Message::ToggleFormat);
        assert_eq!(state.format(), TextFormat::Markdown);
        let _ = state.update(Message::PasteRequested);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn a_thumbnail_arrives_by_message_and_is_not_decoded_on_add() {
        let mut state = State::new();
        let attachment = png_attachment("a.png");
        let data = Arc::clone(&attachment.data);
        let _ = state.add_attachment(attachment).expect("added");
        let id = state.attachments.first().map(|chip| chip.id);
        assert!(state.attachments[0].thumbnail.is_none());
        let Some(id) = id else {
            panic!("the attachment was added");
        };
        let _ = state.update(Message::ThumbnailReady {
            id,
            thumbnail: attachments::thumbnail(data.as_slice()),
        });
        assert!(state.attachments[0].thumbnail.is_some());
    }

    #[test]
    fn a_thumbnail_for_a_removed_attachment_is_ignored() {
        let mut state = State::new();
        let _ = state
            .add_attachment(png_attachment("a.png"))
            .expect("added");
        let _ = state
            .add_attachment(png_attachment("b.png"))
            .expect("added");
        let first = state.attachments[0].id;
        let second = state.attachments[1].id;
        let _ = state.update(Message::RemoveAttachment(0));
        let ready = Handle::from_rgba(1, 1, vec![0, 0, 0, 0]);
        let _ = state.update(Message::ThumbnailReady {
            id: first,
            thumbnail: Some(ready.clone()),
        });
        assert_eq!(state.attachments().len(), 1);
        assert!(state.attachments[0].thumbnail.is_none());
        let _ = state.update(Message::ThumbnailReady {
            id: second,
            thumbnail: Some(ready),
        });
        assert!(state.attachments[0].thumbnail.is_some());
    }

    #[test]
    fn a_ready_thumbnail_is_added_without_a_task() {
        let mut state = State::new();
        let ready = Handle::from_rgba(1, 1, vec![0, 0, 0, 0]);
        state
            .with_thumbnail(png_attachment("a.png"), ready)
            .expect("added");
        assert!(state.attachments[0].thumbnail.is_some());
    }

    #[test]
    fn paste_request_is_forwarded_to_the_app() {
        let mut state = State::new();
        let _ = state.update(Message::PasteRequested);
        assert_eq!(state.take_outbox(), vec![Out::PasteRequested]);
    }

    #[test]
    fn pasted_text_is_normalised() {
        let mut state = State::new();
        paste(&mut state, "a\r\nb\rc\u{7}d\te\u{0}");
        assert_eq!(state.text(), "a\nb\ncd\te");
        assert_eq!(state.len, state.text().len());
    }

    #[test]
    fn a_paste_of_only_control_characters_changes_nothing() {
        let mut state = State::new();
        paste(&mut state, "\u{7}\u{1b}");
        assert!(state.is_empty());
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn normalise_paste_keeps_newlines_and_tabs() {
        assert_eq!(normalise_paste("x\r\n\ty\n"), "x\n\ty\n");
        assert_eq!(normalise_paste("\u{200b}é"), "\u{200b}é");
    }

    #[test]
    fn submit_blank_sends_nothing() {
        let mut state = State::new();
        state.set_text(" \n\t ");
        let _ = state.update(Message::Submit);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn submit_ends_the_typing_run() {
        let mut state = State::new();
        typed(&mut state, "ab");
        let _ = state.update(Message::Submit);
        typed(&mut state, "c");
        let _ = state.update(Message::Undo);
        assert_eq!(state.text(), "ab");
    }

    #[test]
    fn edit_last_is_forwarded() {
        let mut state = State::new();
        let _ = state.update(Message::EditLast);
        assert_eq!(state.take_outbox(), vec![Out::EditLast]);
    }

    #[test]
    fn edit_last_ends_the_typing_run() {
        let mut state = State::new();
        typed(&mut state, "ab");
        let _ = state.update(Message::EditLast);
        typed(&mut state, "c");
        let _ = state.update(Message::Undo);
        assert_eq!(state.text(), "ab");
    }

    #[test]
    fn disabled_takes_no_input() {
        let mut state = State::new();
        state.set_text("kept");
        state.set_enabled(false);
        typed(&mut state, "x");
        let _ = state.update(Message::Undo);
        let _ = state.update(Message::Submit);
        let _ = state.update(Message::EditLast);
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
