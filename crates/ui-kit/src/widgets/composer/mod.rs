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

mod attach;
mod attachments;
mod config;
mod decorations;
mod editor;
mod edits;
mod format;
mod history;
mod input;
mod keys;
pub mod rich;
mod rich_mode;
mod view;

pub use format::FormatAction;

use std::ops::Range;
use std::sync::Arc;

use core_api::timeline::TextFormat;
use iced::widget::Id;
use iced::widget::image::Handle;
use iced::widget::text_editor::{Action, Cursor, Edit, Motion, Position};
use iced::{Rectangle, Task};

pub use attachments::{
    AttachError, Attachment, AttachmentKind, EditTicket, MAX_ATTACHMENT_BYTES, MAX_ATTACHMENTS,
    MAX_TOTAL_BYTES,
};
pub use decorations::{CAP as MAX_DECORATIONS, Decoration, DecorationError, Severity, Stroke};
pub use view::{attachment_remove_id, rule, send_button, toolbar_button, view};

pub use attach::HeldAttachment;
use attachments::{Chip, NAME_MAX_CHARS, display_name, thumbnail_task, validate};
use decorations::{Change, Decorations, change_between};
use editor::Content;
pub use edits::EditSource;
use history::History;

use crate::image_edit::codec::{Refusal, Rendered};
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
    /// Whether the pictures have an Edit button (the Image editor mod is on).
    image_editing: bool,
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
    /// The thumbnail of the file `generation` of attachment `id` is decoded, or failed (`None`).
    /// Sent by the task that [`State::add_attachment`] or [`State::apply_edit`] returns; ignored
    /// if the attachment is gone or its file changed meanwhile.
    ThumbnailReady {
        id: u64,
        generation: u64,
        thumbnail: Option<Handle>,
    },
    /// Remove the attachment at this index (its × button).
    RemoveAttachment(usize),
    /// Remove every attachment (the Cancel button of the attachments).
    ClearAttachments,
    /// Open the image editor on the attachment `id` (its Edit button).
    EditAttachment(u64),
    /// The edited picture of a ticket is ready, or could not be made. Sent by the task that
    /// [`State::apply_edit`] returns.
    EditReady(EditTicket, Result<Box<Rendered>, Refusal>),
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
    /// The user asked to edit the picture `id`: the app opens the image editor with
    /// [`State::edit_source`].
    EditAttachment(u64),
    /// An edited picture is ready, or could not be made (`None`), but the message it was in has
    /// been submitted already: the files waiting for this ticket are sent or given up.
    EditDone(EditTicket, Option<Attachment>),
    /// The attachments changed without the user: an edit is ready. The draft is saved again.
    AttachmentsChanged,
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
            image_editing: false,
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
mod tests;
