//! Composer (W5.6a, W5.6b): the multi-line box where a message is written. It grows from one
//! line to about eight, then scrolls. Enter sends, Shift+Enter breaks the line, Ctrl/Cmd+Z and
//! Ctrl+Shift+Z (or Ctrl+Y) undo and redo, and Up in an empty composer asks to edit the last
//! message.
//!
//! The text is Markdown by default; the Preferences switch it to plain text (see
//! [`State::set_format`]). A message can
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
//! Decorations (spelling marks and the like) are set per source with
//! [`State::set_decorations`]: they are drawn under the text and a left click on one sends
//! [`Out::DecorationClicked`]. They follow the text across edits and undo, and [`State::replace_range`]
//! replaces a range (one undo step). At most [`MAX_DECORATIONS`] per source.
//!
//! Limits: the text is capped at [`MAX_BYTES`] (set_text and paste are cut at the cap, typing
//! is refused past it). Undo is the composer's own; the stock editor has none. An IME commit
//! arrives as a paste, so it is subject to the cap and to undo as one step. While an IME
//! preedit is open, Enter belongs to the IME and neither sends nor breaks the line (the editor
//! is a fork of the stock one, see `editor.rs`, which exposes the preedit). Accessibility is
//! not covered here (5.13). The IME candidate window is placed by the editor, and fcitx5 and
//! IBus were not tested. Attachments are capped by [`MAX_ATTACHMENTS`], by
//! [`MAX_ATTACHMENT_BYTES`] each and by [`MAX_TOTAL_BYTES`] in all. Pasted text and set text
//! are normalised: line endings become `\n` and control characters other than tab and newline
//! are dropped.
//!
//! Cost: typing copies no text, except once when a typing run starts (its undo snapshot). While
//! decorations exist, every typed character copies the text before and after, to move them.
//! Other edits (deletions, newlines, pastes, undo) copy the text before and after, because
//! the undo entry needs it.
//!
//! Decorations are not part of the undo history: undo and redo move the decorations that are
//! there, but do not bring back the ones that [`State::set_decorations`] replaced or the cap
//! dropped, nor those an edit deleted. An image attachment's thumbnail is decoded once, on the blocking
//! pool, after it is added (see `attachments.rs`).

mod attachments;
mod decorations;
mod editor;
mod format;
mod history;
mod keys;
pub mod rich;
mod view;

pub use format::FormatAction;

use std::ops::Range;
use std::sync::Arc;

use iced::widget::Id;
use iced::widget::image::Handle;
use iced::widget::text_editor::{Action, Cursor, Edit, Motion, Position};
use iced::{Rectangle, Task};
use lattice_core::api::timeline::TextFormat;

pub use attachments::{
    AttachError, Attachment, AttachmentKind, MAX_ATTACHMENT_BYTES, MAX_ATTACHMENTS, MAX_TOTAL_BYTES,
};
pub use decorations::{CAP as MAX_DECORATIONS, Decoration, DecorationError, Severity, Stroke};
pub use view::{attachment_remove_id, rule, send_button, toolbar_button, view};

use attachments::{Chip, thumbnail_task, validate};
use decorations::{Change, Decorations, change_between};
use editor::Content;
use history::History;

use crate::widgets::autocomplete;
use crate::widgets::emoji_picker::data;

/// Largest text the composer holds, in bytes. `set_text` and pastes past it are cut at a
/// character boundary; typing past it is refused.
pub const MAX_BYTES: usize = 64 * 1024;

/// The id of the room composer's editor, for tests and focus. [`State::new`] uses it; a screen
/// with a second composer gives its editor another one (see [`State::with_id`]).
pub fn editor_id() -> Id {
    Id::new("composer.input")
}

/// The decoration source of the mention pills of rich mode. The model says where they are; they
/// are set again after each change of the model (see [`State::insert_mention`]).
pub const RICH_PILLS: &str = "rich-pills";

/// A rich-text action of the format bar, applied to the selection in rich mode (see
/// [`State::apply_rich`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RichAction {
    Bold,
    Italic,
    Strike,
    Underline,
    InlineCode,
    Quote,
    CodeBlock,
    OrderedList,
    UnorderedList,
    Indent,
    Unindent,
    /// Links the selection to this URL.
    Link(String),
    /// Replaces the selection by `text`, then links it to `url` (the link dialog with no selection).
    LinkWithText {
        url: String,
        text: String,
    },
    RemoveLinks,
}

/// The composer's state: the text, its undo history, the attachments and the outbox.
pub struct State {
    /// The id of the editor widget: [`editor_id`] unless the screen gave another one.
    id: Id,
    content: Content,
    /// The length of the text in bytes, kept without reading the whole text on each key.
    len: usize,
    history: History<Snapshot>,
    decorations: Decorations,
    /// The style ranges of the text, drawn by the editor (see [`State::set_styles`]).
    styles: Vec<rich::Style>,
    /// The rich-text model, when the composer is in rich mode (see [`State::set_rich`]). The
    /// editor then holds its display text, and every edit is applied to the model too.
    rich: Option<rich::RichModel>,
    attachments: Vec<Chip>,
    /// The id the next attachment gets. Ids are not reused, so a late thumbnail answer cannot
    /// reach another attachment.
    next_id: u64,
    format: TextFormat,
    outbox: Vec<Out>,
    enabled: bool,
    /// The keys the popup takes now (see [`State::set_autocomplete`]).
    autocomplete: autocomplete::Routing,
    /// The keys the popup took, oldest first, at most [`MAX_AUTOCOMPLETE_KEYS`]. Read with
    /// [`State::take_autocomplete_keys`].
    autocomplete_keys: Vec<autocomplete::Key>,
    /// Whether Ctrl/Cmd+Enter is the send key and plain Enter breaks the line (see
    /// [`State::set_ctrl_enter_to_send`]).
    ctrl_enter_to_send: bool,
    /// Whether a typed bracket, quote or markup character wraps the selection (see
    /// [`State::set_surround_with`]).
    surround_with: bool,
    /// Whether a text emoticon before the caret (`:)`) becomes its emoji when a space or a line
    /// break is typed after it (see [`State::set_auto_replace_emoji`]).
    auto_replace_emoji: bool,
}

/// The most keys the autocomplete queue keeps. The app drains the queue after each update, so
/// a longer queue means it is not drained: the oldest keys are dropped.
const MAX_AUTOCOMPLETE_KEYS: usize = 16;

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
    /// Apply a Markdown format to the selection (Ctrl/Cmd+B, Ctrl/Cmd+I). Same as the format bar
    /// button; see [`State::apply_format`].
    Format(FormatAction),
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
    /// Remove every attachment (the Cancel button of the attachments).
    ClearAttachments,
    /// A left click on a decoration (no drag). Sent by the editor; see [`Out::DecorationClicked`].
    DecorationClicked {
        source: &'static str,
        id: u64,
        anchor: Rectangle,
    },
    /// A key the autocomplete popup takes (see [`State::set_autocomplete`]). Sent by the editor;
    /// see [`State::take_autocomplete_keys`].
    Autocomplete(autocomplete::Key),
}

/// What the user did, for the app to act on. Read with [`State::take_outbox`].
#[derive(Debug, Clone, PartialEq)]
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
    /// The user clicked a decoration (a left click that did not drag). `anchor` is its
    /// rectangle in window coordinates: the segment of the text it covers, on its line. A popover
    /// opens at its bottom-left corner (`anchor.position() + Vector::new(0.0, anchor.height)`).
    DecorationClicked {
        source: &'static str,
        id: u64,
        anchor: Rectangle,
    },
}

impl Default for State {
    fn default() -> Self {
        Self::new()
    }
}

impl State {
    /// An empty, enabled composer, with the room composer's editor id ([`editor_id`]).
    pub fn new() -> Self {
        Self::with_id(editor_id())
    }

    /// An empty, enabled composer whose editor has `id`, so that two composers on screen have
    /// their own focus targets. Otherwise like [`State::new`].
    pub fn with_id(id: Id) -> Self {
        Self {
            id,
            content: Content::new(),
            len: 0,
            history: History::default(),
            decorations: Decorations::default(),
            styles: Vec::new(),
            rich: None,
            attachments: Vec::new(),
            next_id: 0,
            format: TextFormat::Markdown,
            outbox: Vec::new(),
            enabled: true,
            autocomplete: autocomplete::Routing::Closed,
            autocomplete_keys: Vec::new(),
            ctrl_enter_to_send: false,
            surround_with: false,
            auto_replace_emoji: false,
        }
    }

    /// The id of the editor widget (a clone): the target of the focus operations.
    pub fn id(&self) -> Id {
        self.id.clone()
    }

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

    /// Removes every attachment. The text stays.
    pub fn clear_attachments(&mut self) {
        self.attachments.clear();
    }

    /// Sets the decorations of `source`, replacing its previous ones; an empty list clears it.
    /// The ranges are byte ranges of the text, on character boundaries and inside the text, with
    /// ids unique within the source, at most [`MAX_DECORATIONS`] per source. On error nothing
    /// changes. Decorations of other sources are kept. The replaced decorations are not kept in
    /// the undo history: undo does not bring them back.
    pub fn set_decorations(
        &mut self,
        source: &'static str,
        items: Vec<Decoration>,
    ) -> Result<(), DecorationError> {
        let text = self.text();
        self.decorations.set(source, items, &text)
    }

    /// Removes the decorations of `source`.
    pub fn clear_decorations(&mut self, source: &'static str) {
        self.decorations.clear(source);
    }

    /// The decorations of `source`, in the order they were set.
    pub fn decorations(&self, source: &str) -> &[Decoration] {
        self.decorations.of(source)
    }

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

    /// Rebuilds the model from `text` (normalised and cut already) and shows its display text.
    fn reset_rich(&mut self, text: &str) {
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
            Some(rich) => rich.insert_mention(range.start, range.end, url, label),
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
    fn rich_commit(&mut self, old: &str) -> bool {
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
    fn select_in_rich(&mut self) {
        let selection = self.selection_range();
        if let Some(rich) = self.rich.as_mut() {
            rich.select(selection.start, selection.end);
        }
    }

    /// Applies an edit made in rich mode: the editor performs it, then the model follows.
    fn rich_edit(&mut self, edit: Edit) {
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
    fn rich_step(&mut self, step: Step) {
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
    fn submit_rich(&mut self) {
        // Spaces and line breaks only are nothing to send, as in the Markdown path (which trims).
        let blank = self.plain_text().trim().is_empty();
        if blank && self.attachments.is_empty() {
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

    /// The bytes between the anchor and the caret, in order; empty when nothing is selected.
    fn selection_range(&self) -> Range<usize> {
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
            Message::ThumbnailReady { id, thumbnail } => self.set_thumbnail(id, thumbnail),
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

    /// The editor content, for the view.
    pub(super) fn content(&self) -> &Content {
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
        let old = self.text_if_decorated();
        self.content = Content::with_text(text);
        self.content.perform(Action::Move(Motion::DocumentEnd));
        self.len = text.len();
        if let Some(old) = old {
            self.remap_decorations(&old, text);
        }
    }

    /// The text, when decorations exist and must follow the next change; `None` otherwise, so
    /// typing copies nothing.
    fn text_if_decorated(&self) -> Option<String> {
        (!self.decorations.is_empty()).then(|| self.text())
    }

    /// Moves the decorations across the edit made at `cursor`, from `old` to the text now.
    fn follow_decorations(&mut self, old: Option<String>, cursor: Cursor, edit: &Edit) {
        if let Some(old) = old {
            let new = self.text();
            self.remap_for_edit(&old, cursor, edit, &new);
        }
    }

    /// Moves the decorations across an edit made at `cursor`, from `old` to `new`. The change is
    /// taken from the edit; the texts are compared only when the edit does not explain them.
    fn remap_for_edit(&mut self, old: &str, cursor: Cursor, edit: &Edit, new: &str) {
        if !self.decorations.is_empty() {
            let change =
                exact_change(old, cursor, edit, new).unwrap_or_else(|| change_between(old, new));
            self.decorations.remap(change);
        }
    }

    /// Moves the decorations across the one change from `old` to `new`, found by comparing the
    /// texts. Used where no edit is known: undo, redo and set_text.
    fn remap_decorations(&mut self, old: &str, new: &str) {
        if !self.decorations.is_empty() {
            self.decorations.remap(change_between(old, new));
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
        self.outbox.push(Out::Submit {
            text: body.to_owned(),
            format,
            attachments: self.attachments(),
        });
    }
}

/// The display state of a model: its text, styles, caret and pills, as a [`rich::Synced`].
fn synced_of(model: &rich::RichModel) -> rich::Synced {
    let (text, styles) = model.display();
    rich::Synced {
        text,
        styles,
        caret: model.caret(),
        pills: model.pills(),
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
fn snapshot_of(content: &Content) -> Snapshot {
    Snapshot {
        text: content.text(),
        cursor: content.cursor(),
    }
}

/// The editor position (line, and column in bytes) of byte `offset` of `text`.
/// The change an edit made to `before`, from the place it acted on: `cursor` is the cursor
/// before the edit, and `after` the text after it. `None` when the effect is not known from the
/// edit (indent, unindent) or when `after` is not `before` with that change, so the caller
/// compares the texts instead.
fn exact_change(before: &str, cursor: Cursor, edit: &Edit, after: &str) -> Option<Change> {
    let caret = offset_of(before, cursor.position)?;
    let (lo, hi) = match cursor.selection {
        Some(anchor) => {
            let anchor = offset_of(before, anchor)?;
            (anchor.min(caret), anchor.max(caret))
        }
        None => (caret, caret),
    };
    let selected = lo != hi;
    let (start, end, inserted) = match edit {
        Edit::Insert(c) => (lo, hi, c.to_string()),
        Edit::Paste(text) => (lo, hi, text.to_string()),
        Edit::Enter => (lo, hi, "\n".to_owned()),
        Edit::Backspace if selected => (lo, hi, String::new()),
        Edit::Backspace => {
            let previous = before.get(..caret)?.chars().next_back()?;
            (caret - previous.len_utf8(), caret, String::new())
        }
        Edit::Delete if selected => (lo, hi, String::new()),
        Edit::Delete => {
            let next = before.get(caret..)?.chars().next()?;
            (caret, caret + next.len_utf8(), String::new())
        }
        Edit::Indent | Edit::Unindent => return None,
    };
    let head = before.get(..start)?;
    let tail = before.get(end..)?;
    let inserted_at = head.len()..head.len() + inserted.len();
    let matches = after.starts_with(head)
        && after.get(inserted_at.clone()) == Some(inserted.as_str())
        && after.get(inserted_at.end..) == Some(tail);
    matches.then_some(Change {
        start,
        removed: end - start,
        inserted: inserted.len(),
    })
}

/// The character closing the pair of `open` for the Surround with switch: the bracket of a
/// bracket, the same character for a quote or a markup marker. `None` when `open` has no pair.
fn surround_close(open: char) -> Option<char> {
    match open {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        '"' | '\'' | '`' | '*' | '_' | '~' => Some(open),
        _ => None,
    }
}

/// The byte offset of `at` in `text`: lines end at `\n`, and the column counts bytes.
fn offset_of(text: &str, at: Position) -> Option<usize> {
    let mut line_start = 0;
    for _ in 0..at.line {
        line_start += text.get(line_start..)?.find('\n')? + 1;
    }
    let offset = line_start + at.column;
    text.is_char_boundary(offset).then_some(offset)
}

fn position_of(text: &str, offset: usize) -> Position {
    let before = &text[..offset];
    let line = before.matches('\n').count();
    let line_start = before.rfind('\n').map_or(0, |at| at + 1);
    Position {
        line,
        column: offset - line_start,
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
    fn markdown_is_the_default_and_the_preference_sets_the_format() {
        let mut state = State::new();
        assert_eq!(state.format(), TextFormat::Markdown);
        state.set_text("hi");
        let _ = state.update(Message::Submit);
        assert_eq!(
            state.take_outbox(),
            vec![submitted("hi", TextFormat::Markdown)]
        );
        state.set_format(TextFormat::Plain);
        state.set_text("hi");
        let _ = state.update(Message::Submit);
        assert_eq!(
            state.take_outbox(),
            vec![submitted("hi", TextFormat::Plain)]
        );
        state.set_format(TextFormat::Markdown);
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
    fn markdown_prefix_overrides_the_plain_format() {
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
    fn clear_attachments_message_removes_all_and_keeps_text() {
        let mut state = State::new();
        let _ = state
            .add_attachment(png_attachment("a.png"))
            .expect("added");
        let _ = state
            .add_attachment(png_attachment("b.png"))
            .expect("added");
        state.set_text("hello");
        let _ = state.update(Message::ClearAttachments);
        assert!(state.attachments().is_empty());
        assert_eq!(state.text(), "hello");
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
    fn disabled_takes_no_attachments_and_no_paste_input() {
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

    fn spelling(id: u64, range: Range<usize>) -> Decoration {
        Decoration {
            id,
            range,
            severity: Severity::Error,
            stroke: Stroke::Squiggly,
            tooltip: None,
        }
    }

    #[test]
    fn decorations_are_set_checked_and_cleared_per_source() {
        let mut state = State::new();
        state.set_text("hello");
        assert_eq!(
            state.set_decorations("spell", vec![spelling(1, 3..9)]),
            Err(DecorationError::OutOfText { id: 1 })
        );
        assert!(state.decorations("spell").is_empty());
        state
            .set_decorations("spell", vec![spelling(1, 0..2)])
            .expect("valid");
        assert_eq!(state.decorations("spell").len(), 1);
        state.clear_decorations("spell");
        assert!(state.decorations("spell").is_empty());
    }

    #[test]
    fn typing_moves_the_decorations_after_the_caret() {
        let mut state = State::new();
        state.set_text("abc def");
        state
            .set_decorations("spell", vec![spelling(1, 4..7)])
            .expect("valid");
        // The caret is at the end: typing there leaves the range alone.
        typed(&mut state, "!");
        assert_eq!(state.decorations("spell")[0].range, 4..7);
        // Typing at the start shifts it by the inserted bytes.
        motion(&mut state, Motion::DocumentStart);
        typed(&mut state, "xx");
        assert_eq!(state.text(), "xxabc def!");
        assert_eq!(state.decorations("spell")[0].range, 6..9);
    }

    #[test]
    fn typing_inside_a_range_keeps_it_covering_the_text() {
        let mut state = State::new();
        state.set_text("abcdef");
        state
            .set_decorations("spell", vec![spelling(1, 1..5)])
            .expect("valid");
        motion(&mut state, Motion::DocumentStart);
        motion(&mut state, Motion::Right);
        motion(&mut state, Motion::Right);
        typed(&mut state, "Z");
        assert_eq!(state.text(), "abZcdef");
        assert_eq!(state.decorations("spell")[0].range, 1..6);
    }

    #[test]
    fn deleting_the_decorated_text_drops_the_decoration() {
        let mut state = State::new();
        state.set_text("abcdef");
        state
            .set_decorations("spell", vec![spelling(1, 2..4)])
            .expect("valid");
        let _ = state.update(Message::Edit(Action::Select(Motion::DocumentStart)));
        let _ = state.update(Message::Edit(Action::Edit(Edit::Delete)));
        assert_eq!(state.text(), "");
        assert!(state.decorations("spell").is_empty());
    }

    #[test]
    fn undo_moves_the_decorations_back() {
        let mut state = State::new();
        state.set_text("abc");
        state
            .set_decorations("spell", vec![spelling(1, 1..3)])
            .expect("valid");
        motion(&mut state, Motion::DocumentStart);
        paste(&mut state, "xx");
        assert_eq!(state.decorations("spell")[0].range, 3..5);
        let _ = state.update(Message::Undo);
        assert_eq!(state.text(), "abc");
        assert_eq!(state.decorations("spell")[0].range, 1..3);
    }

    #[test]
    fn replace_range_replaces_the_text_and_moves_the_decorations() {
        let mut state = State::new();
        state.set_text("teh cat sat");
        state
            .set_decorations("spell", vec![spelling(1, 0..3), spelling(2, 8..11)])
            .expect("valid");
        assert!(state.replace_range(0..3, "the"));
        assert_eq!(state.text(), "the cat sat");
        // The decorated word was replaced, so its decoration is gone; the other one stays put.
        assert_eq!(state.decorations("spell").len(), 1);
        assert_eq!(state.decorations("spell")[0].id, 2);
        assert_eq!(state.decorations("spell")[0].range, 8..11);
        assert!(state.take_outbox().contains(&Out::TextChanged));
    }

    #[test]
    fn replace_range_with_a_longer_text_moves_the_later_decorations() {
        let mut state = State::new();
        state.set_text("a bad b");
        state
            .set_decorations("spell", vec![spelling(1, 2..5), spelling(2, 6..7)])
            .expect("valid");
        assert!(state.replace_range(2..5, "good"));
        assert_eq!(state.text(), "a good b");
        // The replaced word loses its decoration; the later one moves by the difference.
        assert_eq!(state.decorations("spell").len(), 1);
        assert_eq!(state.decorations("spell")[0].id, 2);
        assert_eq!(state.decorations("spell")[0].range, 7..8);
    }

    #[test]
    fn replace_range_is_one_undo_step() {
        let mut state = State::new();
        state.set_text("one two");
        assert!(state.replace_range(4..7, "2"));
        let _ = state.update(Message::Undo);
        assert_eq!(state.text(), "one two");
    }

    #[test]
    fn replace_range_refuses_what_is_not_text() {
        let mut state = State::new();
        state.set_text("é!");
        assert!(!state.replace_range(1..2, "x"), "inside a character");
        assert!(!state.replace_range(0..9, "x"), "past the end");
        let (start, end) = (2, 1);
        assert!(!state.replace_range(start..end, "x"), "reversed");
        assert!(!state.replace_range(1..1, ""), "nothing to do");
        assert_eq!(state.text(), "é!");
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn replace_range_is_refused_while_disabled() {
        let mut state = State::new();
        state.set_text("abc");
        state.set_enabled(false);
        assert!(!state.replace_range(0..1, "x"));
        assert_eq!(state.text(), "abc");
    }

    #[test]
    fn replace_range_with_empty_text_deletes() {
        let mut state = State::new();
        state.set_text("a-b");
        assert!(state.replace_range(1..2, ""));
        assert_eq!(state.text(), "ab");
        assert_eq!(state.len, 2);
    }

    #[test]
    fn replace_range_with_empty_text_at_the_cap_drops_only_the_covered_decorations() {
        let mut state = State::new();
        state.set_text(&"x".repeat(1000));
        // The source is full: decoration i covers the byte 2i, the odd bytes are plain.
        let items = (0..MAX_DECORATIONS)
            .map(|i| spelling(i as u64 + 1, 2 * i..2 * i + 1))
            .collect();
        state
            .set_decorations("spell", items)
            .expect("500 is the cap");

        // Deleting byte 0 removes decoration 1, the only one it covers: removing text never
        // fails, even at the cap.
        assert!(state.replace_range(0..1, ""));
        let left = state.decorations("spell");
        assert_eq!(left.len(), MAX_DECORATIONS - 1);
        assert_eq!(left[0].id, 2);
        assert_eq!(left[0].range, 1..2);

        // A replacement of plain text moves every decoration and drops none.
        assert!(state.replace_range(0..1, "yy"));
        assert_eq!(state.decorations("spell").len(), MAX_DECORATIONS - 1);
        assert_eq!(state.decorations("spell")[0].range, 2..3);
    }

    /// A composer with `text` and the decorations `items` (id and range), all in "spell".
    fn decorated_with(text: &str, items: &[(u64, Range<usize>)]) -> State {
        let mut state = State::new();
        state.set_text(text);
        let items = items
            .iter()
            .map(|(id, range)| spelling(*id, range.clone()))
            .collect();
        state.set_decorations("spell", items).expect("valid");
        state
    }

    /// The (id, range) of every decoration of "spell", in order.
    fn ranges(state: &State) -> Vec<(u64, Range<usize>)> {
        state
            .decorations("spell")
            .iter()
            .map(|item| (item.id, item.range.clone()))
            .collect()
    }

    /// Puts the caret at byte `offset` of an ASCII text, from the start.
    fn caret_at_ascii(state: &mut State, offset: usize) {
        motion(state, Motion::DocumentStart);
        for _ in 0..offset {
            motion(state, Motion::Right);
        }
    }

    /// "ab" before the edit, "hello" and the repeated "ll" on it, "world" after.
    fn repeated_letters() -> State {
        decorated_with(
            "ab hello world",
            &[(1, 0..2), (2, 3..8), (3, 5..7), (4, 9..14)],
        )
    }

    #[test]
    fn typing_inside_a_repeated_letter_moves_each_decoration_exactly() {
        let mut state = repeated_letters();
        caret_at_ascii(&mut state, 5);
        typed(&mut state, "l");
        assert_eq!(state.text(), "ab helllo world");
        // The inserted "l" is at 5: the decoration of "ll" moves past it, the others follow
        // the text they cover. A comparison of the texts would have put it at 7.
        assert_eq!(
            ranges(&state),
            vec![(1, 0..2), (2, 3..9), (3, 6..8), (4, 10..15)]
        );
    }

    #[test]
    fn typing_over_a_selection_drops_the_decoration_it_replaces() {
        let mut state = repeated_letters();
        caret_at_ascii(&mut state, 5);
        let _ = state.update(Message::Edit(Action::Select(Motion::Right)));
        let _ = state.update(Message::Edit(Action::Select(Motion::Right)));
        typed(&mut state, "X");
        assert_eq!(state.text(), "ab heXo world");
        // The selected "ll" is replaced, so its decoration goes; "hello" and "world" follow.
        assert_eq!(ranges(&state), vec![(1, 0..2), (2, 3..7), (4, 8..13)]);
    }

    #[test]
    fn typed_bracket_wraps_the_selection_when_surround_is_on() {
        let mut state = State::new();
        state.set_surround_with(true);
        typed(&mut state, "hello world");
        select_line(&mut state, 0, 5);
        typed(&mut state, "(");
        assert_eq!(state.text(), "(hello) world");
        // The wrapped text stays selected, between the markers.
        assert_eq!(state.selection_range(), 1..6);
        // The wrap is one undo step.
        let _ = state.update(Message::Undo);
        assert_eq!(state.text(), "hello world");
    }

    #[test]
    fn typed_markup_character_wraps_the_selection_with_the_same_character() {
        let mut state = State::new();
        state.set_surround_with(true);
        typed(&mut state, "hello world");
        select_line(&mut state, 6, 11);
        typed(&mut state, "*");
        assert_eq!(state.text(), "hello *world*");
        assert_eq!(state.selection_range(), 7..12);
    }

    #[test]
    fn typed_character_replaces_the_selection_when_surround_is_off() {
        let mut state = State::new();
        state.set_surround_with(false);
        typed(&mut state, "hello world");
        select_line(&mut state, 0, 5);
        typed(&mut state, "(");
        assert_eq!(state.text(), "( world");
    }

    #[test]
    fn a_typed_emoticon_becomes_its_emoji_after_a_space_when_on() {
        let mut state = State::new();
        state.set_auto_replace_emoji(true);
        typed(&mut state, ":) ");
        assert_eq!(state.text(), "\u{1F642} ");
        assert_eq!(state.caret_byte(), "\u{1F642} ".len());
    }

    #[test]
    fn a_typed_emoticon_becomes_its_emoji_before_a_line_break_when_on() {
        let mut state = State::new();
        state.set_auto_replace_emoji(true);
        typed(&mut state, ":)");
        let _ = state.update(Message::Edit(Action::Edit(Edit::Enter)));
        assert_eq!(state.text(), "\u{1F642}\n");
    }

    #[test]
    fn a_typed_emoticon_is_kept_when_the_switch_is_off() {
        let mut state = State::new();
        state.set_auto_replace_emoji(false);
        typed(&mut state, ":) ");
        assert_eq!(state.text(), ":) ");
    }

    #[test]
    fn an_emoticon_inside_a_word_is_kept() {
        let mut state = State::new();
        state.set_auto_replace_emoji(true);
        typed(&mut state, "a:) ");
        assert_eq!(state.text(), "a:) ");
    }

    #[test]
    fn an_emoticon_after_a_space_is_replaced() {
        let mut state = State::new();
        state.set_auto_replace_emoji(true);
        typed(&mut state, "hi :) ");
        assert_eq!(state.text(), "hi \u{1F642} ");
    }

    #[test]
    fn a_caret_alone_does_not_surround_even_when_on() {
        let mut state = State::new();
        state.set_surround_with(true);
        typed(&mut state, "hello");
        select_line(&mut state, 0, 0);
        typed(&mut state, "(");
        assert_eq!(state.text(), "(hello");
    }

    #[test]
    fn backspace_in_a_run_of_letters_moves_each_decoration_exactly() {
        // "x aaa y": "x" before, "aa" and the middle "a" on the edit, "y" after.
        let mut state = decorated_with("x aaa y", &[(1, 0..1), (2, 2..4), (3, 3..4), (4, 6..7)]);
        caret_at_ascii(&mut state, 4);
        let _ = state.update(Message::Edit(Action::Edit(Edit::Backspace)));
        assert_eq!(state.text(), "x aa y");
        // The deleted byte is the middle "a" (3..4), which drops; "aa" shrinks; "y" moves.
        assert_eq!(ranges(&state), vec![(1, 0..1), (2, 2..3), (4, 5..6)]);
    }

    #[test]
    fn offsets_count_lines_and_bytes() {
        assert_eq!(
            offset_of("ab\ncé\nd", Position { line: 1, column: 3 }),
            Some(6)
        );
        assert_eq!(offset_of("ab", Position { line: 1, column: 0 }), None);
    }

    #[test]
    fn a_decoration_click_is_forwarded_as_an_out() {
        let mut state = State::new();
        let anchor = Rectangle::new(iced::Point::new(1.0, 2.0), iced::Size::new(3.0, 4.0));
        let _ = state.update(Message::DecorationClicked {
            source: "spell",
            id: 9,
            anchor,
        });
        assert_eq!(
            state.take_outbox(),
            vec![Out::DecorationClicked {
                source: "spell",
                id: 9,
                anchor,
            }]
        );
    }

    #[test]
    fn position_of_counts_lines_and_bytes() {
        // "é" is two bytes: the byte after it is the third byte of line 1.
        assert_eq!(position_of("ab\ncé\nd", 6), Position { line: 1, column: 3 });
        assert_eq!(position_of("ab", 0), Position { line: 0, column: 0 });
    }

    #[test]
    fn the_caret_byte_follows_the_caret() {
        let mut state = State::new();
        state.set_text("hé @al");
        assert_eq!(state.caret_byte(), 7);
        motion(&mut state, Motion::Left);
        assert_eq!(state.caret_byte(), 6);
        motion(&mut state, Motion::DocumentStart);
        assert_eq!(state.caret_byte(), 0);
    }

    #[test]
    fn the_caret_byte_counts_bytes_across_lines() {
        let mut state = State::new();
        state.set_text("ab\ncé");
        assert_eq!(state.caret_byte(), "ab\ncé".len());
    }

    #[test]
    fn escape_while_the_popup_is_open_keeps_the_text() {
        let mut state = State::new();
        state.set_text("hi @al");
        state.set_autocomplete(autocomplete::Routing::EscapeOnly);
        let _ = state.update(Message::Autocomplete(autocomplete::Key::Dismiss));
        assert_eq!(
            state.take_autocomplete_keys(),
            vec![autocomplete::Key::Dismiss]
        );
        assert_eq!(state.text(), "hi @al");
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn autocomplete_keys_are_queued_only_while_enabled() {
        let mut state = State::new();
        state.set_autocomplete(autocomplete::Routing::Navigation);
        let _ = state.update(Message::Autocomplete(autocomplete::Key::Accept));
        assert_eq!(
            state.take_autocomplete_keys(),
            vec![autocomplete::Key::Accept]
        );
        assert!(state.take_autocomplete_keys().is_empty());
        state.set_enabled(false);
        let _ = state.update(Message::Autocomplete(autocomplete::Key::Accept));
        assert!(state.take_autocomplete_keys().is_empty());
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn a_key_the_popup_does_not_take_is_not_queued() {
        let mut state = State::new();
        state.set_autocomplete(autocomplete::Routing::EscapeOnly);
        let _ = state.update(Message::Autocomplete(autocomplete::Key::Accept));
        assert!(state.take_autocomplete_keys().is_empty());
    }

    #[test]
    fn a_closed_popup_queues_nothing() {
        let mut state = State::new();
        let _ = state.update(Message::Autocomplete(autocomplete::Key::Dismiss));
        assert!(state.take_autocomplete_keys().is_empty());
    }

    #[test]
    fn closing_the_popup_drops_the_queued_keys() {
        let mut state = State::new();
        state.set_autocomplete(autocomplete::Routing::Navigation);
        let _ = state.update(Message::Autocomplete(autocomplete::Key::Down));
        state.set_autocomplete(autocomplete::Routing::Closed);
        assert!(state.take_autocomplete_keys().is_empty());
    }

    #[test]
    fn the_queue_keeps_the_newest_keys_only() {
        let mut state = State::new();
        state.set_autocomplete(autocomplete::Routing::Navigation);
        let _ = state.update(Message::Autocomplete(autocomplete::Key::Dismiss));
        let _ = state.update(Message::Autocomplete(autocomplete::Key::Up));
        for _ in 0..MAX_AUTOCOMPLETE_KEYS - 1 {
            let _ = state.update(Message::Autocomplete(autocomplete::Key::Accept));
        }
        let keys = state.take_autocomplete_keys();
        assert_eq!(keys.len(), MAX_AUTOCOMPLETE_KEYS);
        assert_eq!(
            keys.first(),
            Some(&autocomplete::Key::Up),
            "the oldest is dropped"
        );
        assert_eq!(keys.last(), Some(&autocomplete::Key::Accept));
    }

    /// Selects `start..end` of the first line of the editor (columns in bytes).
    fn select_line(state: &mut State, start: usize, end: usize) {
        state.content.move_to(Cursor {
            position: Position {
                line: 0,
                column: end,
            },
            selection: Some(Position {
                line: 0,
                column: start,
            }),
        });
    }

    #[test]
    fn typing_in_rich_mode_keeps_model_in_step() {
        let mut state = State::new();
        state.set_rich(true);
        typed(&mut state, "hé");
        assert_eq!(state.text(), "hé");
        assert_eq!(state.plain_text(), "hé");
        assert!(state.rich_html().is_some());
        assert_eq!(state.caret_byte(), "hé".len());
    }

    #[test]
    fn format_message_wraps_the_selection_in_markdown() {
        let mut state = State::new();
        typed(&mut state, "hello");
        select_line(&mut state, 0, 5);
        assert!(state.has_selection());
        let _ = state.update(Message::Format(FormatAction::Bold));
        assert_eq!(state.text(), "**hello**");
    }

    #[test]
    fn has_selection_is_false_without_a_selection() {
        let mut state = State::new();
        typed(&mut state, "hello");
        assert!(!state.has_selection());
    }

    #[test]
    fn bold_toggle_styles_selection() {
        let mut state = State::new();
        state.set_rich(true);
        typed(&mut state, "hello");
        select_line(&mut state, 0, 5);
        state.apply_rich(RichAction::Bold);
        assert_eq!(state.text(), "hello");
        assert!(
            state
                .styles()
                .iter()
                .any(|s| s.kind == rich::StyleKind::Bold && s.start == 0 && s.end == 5),
            "styles: {:?}",
            state.styles()
        );
        assert_eq!(
            state.rich_states().map(|s| s.bold),
            Some(rich::ActionState::Reversed)
        );
    }

    #[test]
    fn undo_redo_use_model_in_rich_mode() {
        let mut state = State::new();
        state.set_rich(true);
        paste(&mut state, "abc");
        assert_eq!(state.text(), "abc");
        let _ = state.update(Message::Undo);
        assert_eq!(state.text(), "");
        let _ = state.update(Message::Redo);
        assert_eq!(state.text(), "abc");
        assert_eq!(state.plain_text(), "abc");
    }

    #[test]
    fn submit_rich_sends_html_format() {
        let mut state = State::new();
        state.set_rich(true);
        typed(&mut state, "hi");
        let html = state.rich_html().expect("HTML of a non-empty model");
        let _ = state.update(Message::Submit);
        let outbox = state.take_outbox();
        assert_eq!(
            outbox.last(),
            Some(&Out::Submit {
                text: html,
                format: TextFormat::Html,
                attachments: Vec::new(),
            })
        );
        assert_eq!(
            state.text(),
            "hi",
            "the app clears the composer after the send"
        );
        assert!(state.is_rich());
        state.clear();
        assert_eq!(state.text(), "");
        assert!(state.is_rich());
    }

    #[test]
    fn set_rich_off_keeps_plain_text() {
        let mut state = State::new();
        state.set_rich(true);
        typed(&mut state, "ab");
        select_line(&mut state, 0, 2);
        state.apply_rich(RichAction::Bold);
        state.set_rich(false);
        assert!(!state.is_rich());
        assert_eq!(state.text(), "ab");
        assert!(state.styles().is_empty());
        let _ = state.update(Message::Undo);
        assert_eq!(state.text(), "ab", "the mode switch is not an undo step");
    }

    #[test]
    fn set_rich_html_invalid_keeps_state() {
        let mut state = State::new();
        typed(&mut state, "x");
        assert!(state.set_rich_html("a</span>").is_err());
        assert!(!state.is_rich());
        assert_eq!(state.text(), "x");
        assert!(state.rich_html().is_none());
    }

    #[test]
    fn rich_list_toggle_emits_text_changed() {
        let mut state = State::new();
        state.set_rich(true);
        typed(&mut state, "a");
        let _ = state.take_outbox();
        state.apply_rich(RichAction::OrderedList);
        assert!(state.take_outbox().contains(&Out::TextChanged));
    }

    #[test]
    fn rich_nbsp_replacing_a_space_keeps_the_editor_in_step() {
        let mut state = State::new();
        state.set_rich(true);
        typed(&mut state, "a b");
        let _ = state.take_outbox();
        // The model stores a no-break space as a space: the editor must show the space again.
        assert!(state.replace_range(1..2, "\u{a0}"));
        assert_eq!(state.text(), "a b");
    }

    /// Types `text` at the caret of the composer, as a paste does.
    fn rich_type(state: &mut State, text: &str) {
        let _ = state.update(Message::Edit(Action::Edit(Edit::Paste(Arc::new(
            text.to_owned(),
        )))));
    }

    #[test]
    fn rich_enter_continues_a_list_and_an_empty_item_leaves_it() {
        let mut state = State::new();
        state.set_rich(true);
        rich_type(&mut state, "one");
        state.apply_rich(RichAction::UnorderedList);
        let _ = state.update(Message::Edit(Action::Edit(Edit::Enter)));
        rich_type(&mut state, "two");
        assert_eq!(state.text(), "• one\n• two");
        // Enter on the empty item: it leaves the list, so no marker is left on the new line.
        let _ = state.update(Message::Edit(Action::Edit(Edit::Enter)));
        let _ = state.update(Message::Edit(Action::Edit(Edit::Enter)));
        let html = state.rich_html().expect("not empty");
        assert_eq!(html.matches("<li>").count(), 2, "{html}");
        assert!(!state.text().ends_with("• "), "{:?}", state.text());
    }

    #[test]
    fn rich_tab_indents_a_list_item_and_shift_tab_outdents_it() {
        let mut state = State::new();
        state.set_rich(true);
        rich_type(&mut state, "one");
        state.apply_rich(RichAction::UnorderedList);
        let _ = state.update(Message::Edit(Action::Edit(Edit::Enter)));
        rich_type(&mut state, "two");
        // A top-level item cannot be outdented: Shift+Tab then keeps the focus.
        assert_eq!(state.rich_list_keys(), (true, false));
        let _ = state.update(Message::Edit(Action::Edit(Edit::Indent)));
        assert_eq!(state.text(), "• one\n  • two");
        // Nothing comes before "two" at its level, so it cannot be indented again.
        assert_eq!(state.rich_list_keys(), (false, true));
        let _ = state.update(Message::Edit(Action::Edit(Edit::Unindent)));
        assert_eq!(state.text(), "• one\n• two");
    }

    #[test]
    fn rich_tab_keeps_the_focus_outside_a_list() {
        let mut state = State::new();
        state.set_rich(true);
        rich_type(&mut state, "plain");
        assert_eq!(state.rich_list_keys(), (false, false));
        state.set_rich(false);
        assert_eq!(state.rich_list_keys(), (false, false));
    }

    #[test]
    fn rich_format_keys_apply_the_rich_actions() {
        let mut state = State::new();
        state.set_rich(true);
        rich_type(&mut state, "hello");
        select_line(&mut state, 0, 5);
        let _ = state.update(Message::Format(FormatAction::Bold));
        assert!(
            state
                .rich_html()
                .expect("not empty")
                .contains("<strong>hello</strong>")
        );
        select_line(&mut state, 0, 5);
        let _ = state.update(Message::Format(FormatAction::Code));
        assert!(state.rich_html().expect("not empty").contains("<code>"));
    }

    #[test]
    fn rich_mention_is_one_pill_deleted_as_one_unit() {
        let mut state = State::new();
        state.set_rich(true);
        state.set_text("hi @al");
        let url = "https://matrix.to/#/@alice:example.org";
        assert!(state.insert_mention(3..6, url, "@alice"));
        assert_eq!(state.text(), "hi @alice ");
        assert_eq!(state.decorations(RICH_PILLS).len(), 1);
        assert_eq!(state.decorations(RICH_PILLS)[0].range, 3..9);
        // The space after the pill goes first, then one backspace inside the pill takes all of it.
        let _ = state.update(Message::Edit(Action::Edit(Edit::Backspace)));
        assert_eq!(state.text(), "hi @alice");
        let _ = state.update(Message::Edit(Action::Edit(Edit::Backspace)));
        assert_eq!(state.text(), "hi ");
        assert!(state.decorations(RICH_PILLS).is_empty());
        assert!(!state.rich_html().unwrap_or_default().contains("matrix.to"));
    }

    #[test]
    fn rich_mention_needs_rich_mode_and_a_model_that_accepts_it() {
        let mut state = State::new();
        state.set_text("hi @al");
        assert!(!state.insert_mention(3..6, "https://matrix.to/#/@alice:example.org", "@alice"));
        assert_eq!(state.text(), "hi @al");
    }

    #[test]
    fn rich_html_of_a_sent_message_reopens_as_the_same_html() {
        let html = "<ul><li>one</li></ul><p><a href=\"https://matrix.to/#/@alice:example.org\">Alice</a> <a href=\"https://example.org/\">docs</a></p>";
        let mut state = State::new();
        state.set_rich_html(html).expect("valid html");
        let sent = state.rich_html().expect("not empty");
        assert!(sent.contains("<a href=\"https://matrix.to/#/@alice:example.org\">Alice</a>"));
        assert_eq!(state.decorations(RICH_PILLS).len(), 1, "the pill is drawn");
        // The message opened for edit (or as a draft) is the message that was sent.
        let mut again = State::new();
        again.set_rich_html(&sent).expect("valid html");
        assert_eq!(again.rich_html().as_deref(), Some(sent.as_str()));
        assert_eq!(again.text(), state.text());
    }

    #[test]
    fn rich_blank_submit_sends_nothing() {
        let mut state = State::new();
        state.set_rich(true);
        state.set_text(" \n\t ");
        let _ = state.update(Message::Submit);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn enter_in_list_makes_new_item() {
        let mut state = State::new();
        state.set_rich(true);
        state.apply_rich(RichAction::UnorderedList);
        typed(&mut state, "a");
        let _ = state.update(Message::Edit(Action::Edit(Edit::Enter)));
        typed(&mut state, "b");
        // The model ends a list item with a newline in its plain text.
        assert_eq!(state.plain_text().trim_end(), "a\nb");
        assert_eq!(state.text().lines().count(), 2);
        assert!(
            state
                .text()
                .lines()
                .nth(1)
                .is_some_and(|l| l.ends_with('b'))
        );
    }

    #[test]
    fn clear_keeps_rich_mode() {
        let mut state = State::new();
        state.set_rich(true);
        typed(&mut state, "abc");
        state.clear();
        assert!(state.is_rich());
        assert_eq!(state.text(), "");
        assert_eq!(state.plain_text(), "");
        assert!(state.rich_html().is_none());
    }
}
