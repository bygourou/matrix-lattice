//! Composer area (W6, 6.5a, 6.5b): the reply / edit banner over the W5 composer widget, the
//! attach button and its menu, the emoji button, the W0.7 composer buttons and the send button.
//! Sending queues timeline commands for the open room (a thread's text goes to the thread);
//! what needs the app (clipboard, the file picker, the last editable event) goes out as intents.

mod banner;
mod commands;
mod popups;
mod submit;
pub(crate) mod suggest;
mod update;
mod view;

use view::*;

use std::collections::{HashMap, VecDeque};
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use crate::theme::fonts::text;
use commands::Slash;
use iced::widget::{Column, Id, Row, Space, button as iced_button, container, operation};
use iced::{
    Alignment, Background, Border, Element, Length, Padding, Point, Rectangle, Subscription, Task,
};
use lattice_core::api::extras::ComposerText;
use lattice_core::api::rooms::{Member, RoomSummary};
use lattice_core::api::settings::{SettingLevel, SettingsCmd, SettingsEvt};
use lattice_core::api::timeline::{
    Draft, DraftFile, DraftKind, Emoticon, EventItem, EventKey, ImagePack, MessageKind, TextFormat,
    TextKind, TextMessage, TimelineCmd, TimelineContent, TimelineEvt,
};
use lattice_core::api::{Command, ErrorKind, Event, EventId, MxcUri, RequestId, RoomId, UserId};

use crate::app;
use crate::display_prefs::DisplayPrefs;
use crate::extensions::{ComposerTarget, ExtCtx, Extensions};
use crate::host::{SpellChecker, SpellSuggester};
use crate::screens::extras;
use crate::screens::room::tiles::{Emoji, EmojiMsg};
use crate::t;
use crate::theme;
use crate::widgets::accessible;
use crate::widgets::autocomplete;
use crate::widgets::button;
use crate::widgets::composer::rich::{ActionState, ActionStates};
use crate::widgets::composer::{
    self as editor, Attachment, Decoration, FormatAction, MAX_DECORATIONS, Out, RichAction,
    Severity, Stroke,
};
use crate::widgets::emoji_picker;
use crate::widgets::icon::{self, Icon, IconButtonSize};
use crate::widgets::media::voice_tile::clock;
use crate::widgets::menu::{self, ContextMenuState};
use crate::widgets::tooltip::{self, Position};

/// Longest excerpt of a replied-to message shown in the banner, in characters.
const EXCERPT_CHARS: usize = 120;

/// Prefix of an emote ("/me waves").
const EMOTE_PREFIX: &str = "/me ";

/// The size of the composer icons (send, emoji).
const ICON_SIZE: f32 = 20.0;

/// The diameter of the red dot of the recording bar (logical px).
const RECORDING_DOT: f32 = 8.0;

/// The width of the level meter of the recording bar (logical px). Its bar is as wide as the
/// level times this.
const METER_WIDTH: f32 = 60.0;

/// The height of the level meter of the recording bar (logical px).
const METER_HEIGHT: f32 = 4.0;

/// The width of the border of the composer box (logical px). The banner's left inset adds it to
/// the editor's padding, so the banner text starts where the typed text does.
const BOX_BORDER: f32 = 1.0;

/// Id of the editor of the thread composer (the room composer has `composer.input`).
const THREAD_EDITOR_ID: &str = "thread.composer.input";

/// Id of the emoji search field of the thread composer (the room's is `w5-emoji-search`).
const THREAD_PICKER_ID: &str = "thread.emoji_picker.search";

/// Decoration source of the mention pills: the labels of the users picked in the `@` popup.
const PILLS: &str = "pills";

/// Decoration source of the misspelled words: the words the spell checker returns, underlined.
const SPELLING: &str = "spelling";

/// How many replacements the spelling popover offers for a misspelled word.
const SPELL_SUGGESTIONS: usize = 5;

/// Device setting of the emoji recents: a list of glyphs, most recent first.
const RECENT_KEY: &str = "composer.emoji_recent";

/// Device setting of the emoji skin tone: 0 for the default, 1 to 5 for the tones.
const TONE_KEY: &str = "composer.emoji_tone";

/// How long the text must stay unchanged before its draft is saved: a crash loses at most this
/// much typing.
const DRAFT_DEBOUNCE: Duration = Duration::from_millis(1000);

/// The files of a draft, in bytes in all. A draft over it is saved with its text only (the core
/// caps the same size, see `DraftFile`).
const DRAFT_FILES_MAX_BYTES: usize = 20 * 1024 * 1024;

/// What the recording bar shows while a voice message is recorded. The app pushes it with
/// [`State::set_recording`] at the start and on each status tick.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RecordingView {
    /// The time recorded so far, in milliseconds.
    pub duration_ms: u64,
    /// The input level, from 0 (silence) to 1 (the loudest level), for the meter.
    pub level: f32,
}

/// Screen state.
pub struct State {
    /// The room the composer sends to; `None` while no joined room is open.
    room: Option<RoomId>,
    /// The W5 composer widget.
    editor: editor::State,
    /// What the composer sends: a new message, a reply or an edit.
    mode: Mode,
    /// Whether the room was told that the user is typing.
    typing: bool,
    /// The autocomplete popup: completions of `@`, `#`, `:` and `/`.
    autocomplete: autocomplete::State,
    /// The emoji picker, while it is open.
    picker: Option<emoji_picker::State>,
    /// The id of the search field of the emoji picker this composer opens.
    picker_field: Id,
    /// The attach menu, while it is open (a column panel above the bar).
    attach_open: bool,
    /// The schedule menu, while it is open (a column panel above the bar, beside Send).
    schedule_open: bool,
    /// How many messages the room has scheduled: the banner shows it (set by the app).
    scheduled: usize,
    /// The format bar, while it is shown above the editor. Not saved: it starts hidden.
    show_formatting: bool,
    /// The link dialog of rich mode, while it is open (see [`LinkForm`]).
    link_form: Option<LinkForm>,
    /// The ids of the link dialog's text and URL fields, for the focus.
    link_text_field: Id,
    link_url_field: Id,
    /// The thread the composer writes to (its root), `None` for the main timeline.
    thread: Option<EventId>,
    /// The saved emoji recents, most recent first.
    recent: Vec<String>,
    /// The saved emoji skin tone (0 for the default).
    tone: u8,
    /// The custom emoji of the room's packs: the picker and the `:` suggestions draw them.
    emoji: Emoji,
    /// The image packs the core last listed for the open room.
    packs: Vec<ImagePack>,
    /// The request of the pack listing still awaited: only its answer is kept.
    packs_request: Option<RequestId>,
    /// The custom emoji the text uses, by shortcode, in the order they were used. Sent with the
    /// message while its `:shortcode:` is in the text.
    emoticons: Vec<Emoticon>,
    /// Commands to send to the core, taken by the app after each update.
    outbox: Vec<Command>,
    /// Requests to the app, taken by the app after each update.
    intents: Vec<Intent>,
    /// The account display settings the composer reads (see [`State::set_prefs`]).
    prefs: DisplayPrefs,
    /// The Markdown preference changed and the editor's default format is not set to it yet: an
    /// edit in progress keeps its format, so the change waits for the edit to end.
    format_pending: bool,
    /// The load of the draft of the open room or thread that is awaited. An answer with another
    /// request is stale and ignored.
    draft_request: Option<RequestId>,
    /// The reply a loaded draft was for, until the app takes it (see [`State::take_pending_reply`]).
    pending_reply: Option<EventId>,
    /// Counts the draft saves scheduled so far: a [`Message::DraftTick`] saves only while it is
    /// the current one. Bumped by a change of the text, a switch and a send.
    draft_generation: u64,
    /// The text changed by the widget during the current update: the update schedules the save.
    text_edited: bool,
    /// Why the last send was refused (an unknown command or bad arguments). Shown above the
    /// editor until the text changes; the text stays in the editor.
    command_error: Option<CommandError>,
    /// The next send is sent as typed, even when it starts with an unknown command name.
    send_unparsed: bool,
    /// The mention pills of the text, by the id of their decoration in [`PILLS`].
    pills: HashMap<u64, Pill>,
    /// The id of the next pill's decoration.
    next_pill: u64,
    /// The spell checker of the text, `None` while there is none (see [`State::set_spell_checker`]).
    spell: Option<Arc<SpellChecker>>,
    /// The spell suggester of the misspelled words, `None` while there is none (see
    /// [`State::set_spell_suggester`]).
    spell_suggest: Option<Arc<SpellSuggester>>,
    /// The last check of the text by the spell checker (see [`rescan`]), `None` until one ran.
    spell_scan: Option<SpellScan>,
    /// The popover of replacements for the misspelled word clicked, while it is open.
    spelling_popup: Option<SpellingPopup>,
    /// The popover of an external source (the Autocorrect mod), while it is open: its items are
    /// given by the mod (see [`State::open_external_popover`]).
    external_popup: Option<ExternalPopup>,
    /// Counts the changes of the text: bumped by every edit and every replacement of it (see
    /// [`State::text_revision`]).
    text_revision: u64,
    /// Whether the native speller marks the misspelled words. Off while another source of
    /// spelling marks them (see [`State::set_native_spelling`]).
    native_spelling: bool,
    /// Whether the Clean URLs mod is on (see [`State::set_clean_urls`]).
    clean_urls: bool,
    /// Whether the Anonymise uploads mod is on (see [`State::set_anonymise_uploads`]).
    anonymise_uploads: bool,
    /// The compiled text replacement rules, applied to the text before it is sent (see
    /// [`State::set_text_rules`]). Empty while the mod is off.
    text_rules: Vec<extras::text_mods::CompiledRule>,
    /// The file name of each `SendAttachment` not answered yet, by its request. A refused one
    /// gets a notice naming the file (see [`State::on_event`]).
    attachment_requests: HashMap<RequestId, String>,
    /// The `SendAttachment` commands of the files not sent yet, in the order the composer shows
    /// them. The core prepares each file on its own task, so they are sent one after another: the
    /// next goes out once the one before is queued (see [`State::send_next_attachment`]).
    attachment_waiting: VecDeque<Command>,
    /// The request of the `SendAttachment` sent and not answered yet, if any.
    attachment_in_flight: Option<RequestId>,
    /// Whether the notice that the files of a draft are not kept was shown. Once per composer:
    /// the notice is not repeated on each save.
    draft_files_notified: bool,
    /// The recording bar, while a voice message is recorded (see [`State::set_recording`]). The
    /// text field is not drawn meanwhile.
    recording: Option<RecordingView>,
}

/// The last full result of the spell checker: the text it checked, and the ranges it returned for
/// that text, before the pill filter and the cap of [`MAX_DECORATIONS`].
#[derive(Debug)]
pub(super) struct SpellScan {
    text: String,
    found: Vec<Range<usize>>,
}

/// The misspelled ranges of `text`, as `check` returns them, from the previous scan `prev` of an
/// earlier text. Only the words between the first and the last change are passed to `check`: the
/// text is widened to whitespace on both sides, so no word is cut. The ranges outside those words
/// are kept (moved when the length changed). The result is in text order, as `check` gives it for
/// the whole text, when the checker judges each word on its own.
pub(super) fn rescan(prev: Option<&SpellScan>, text: &str, check: &SpellChecker) -> SpellScan {
    let Some(prev) = prev else {
        return SpellScan {
            text: text.to_owned(),
            found: check(text),
        };
    };
    let old = prev.text.as_str();
    // The bytes before `lo` and after `hi` are the same in both texts.
    let prefix = old
        .bytes()
        .zip(text.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let room = old.len().min(text.len()) - prefix;
    let mut suffix = old
        .bytes()
        .rev()
        .zip(text.bytes().rev())
        .take(room)
        .take_while(|(a, b)| a == b)
        .count();
    while !text.is_char_boundary(text.len() - suffix) || !old.is_char_boundary(old.len() - suffix) {
        suffix -= 1;
    }
    let mut lo = prefix;
    while !text.is_char_boundary(lo) || !old.is_char_boundary(lo) {
        lo -= 1;
    }
    let mut hi = text.len() - suffix;
    while text[..lo]
        .chars()
        .next_back()
        .is_some_and(|c| !c.is_whitespace())
    {
        lo -= 1;
        while !text.is_char_boundary(lo) {
            lo -= 1;
        }
    }
    while text[hi..]
        .chars()
        .next()
        .is_some_and(|c| !c.is_whitespace())
    {
        hi += text[hi..].chars().next().map_or(1, char::len_utf8);
    }
    // The bytes after `hi` are the same in both texts: they end at the same distance from the end.
    let tail = text.len() - hi;
    let old_hi = old.len() - tail;
    let mut found: Vec<Range<usize>> = prev
        .found
        .iter()
        .filter_map(|range| {
            if range.end <= lo {
                Some(range.clone())
            } else if range.start >= old_hi {
                Some(range.start - old_hi + hi..range.end - old_hi + hi)
            } else {
                None
            }
        })
        .collect();
    if lo < hi {
        found.extend(
            check(&text[lo..hi])
                .into_iter()
                .map(|range| range.start + lo..range.end + lo),
        );
    }
    found.sort_by_key(|range| range.start);
    SpellScan {
        text: text.to_owned(),
        found,
    }
}

/// The popover of a click on a misspelled word: the word and its range in the text, and the
/// replacements the suggester gave for it.
#[derive(Debug, Clone, PartialEq)]
struct SpellingPopup {
    /// The bytes of the word in the text when the popover opened.
    range: Range<usize>,
    /// The word at `range` when the popover opened.
    word: String,
    /// The replacements, best first, at most [`SPELL_SUGGESTIONS`].
    suggestions: Vec<String>,
    /// The rectangle of the word, in window coordinates: the popover opens under its left edge.
    anchor: Rectangle,
}

/// The popover of an external source: the items are given by the source, and the popover opens
/// at `anchor`, the rectangle of the decorated text, in window coordinates.
struct ExternalPopup {
    /// The rectangle of the decorated text: the popover opens under its left edge.
    anchor: Rectangle,
    /// The entries of the popover.
    items: Vec<menu::Item<Message>>,
}

/// The link dialog of rich mode (Element's link modal): the URL, and the text when the selection
/// is empty. Open over the composer until saved, removed or cancelled.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LinkForm {
    /// The text of the link, asked for when `show_text`.
    text: String,
    /// The URL of the link.
    url: String,
    /// Whether the selection is already in a link: the dialog edits it, and Remove shows.
    editing: bool,
    /// Whether the dialog asks for the text too (the selection is empty).
    show_text: bool,
}

impl LinkForm {
    /// Save needs a URL, and the text when it is asked for.
    fn can_save(&self) -> bool {
        !self.url.trim().is_empty() && (!self.show_text || !self.text.trim().is_empty())
    }
}

/// A user picked in the `@` popup, shown as a pill: the label is the text the pill covers.
#[derive(Debug, Clone, PartialEq)]
struct Pill {
    user: UserId,
    label: String,
}

/// What the composer sends.
#[derive(Debug, Clone, Default, PartialEq)]
enum Mode {
    /// A new message.
    #[default]
    Normal,
    /// A reply to `event`; the banner shows the sender's name and an excerpt of the message.
    Reply {
        event: EventId,
        sender: String,
        excerpt: String,
    },
    /// An edit of the message `key`.
    Edit { key: EventKey },
}

// The widget's state is not `Debug`: only the room is printed.
impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("composer::State")
            .field("room", &self.room)
            .finish_non_exhaustive()
    }
}

impl Default for State {
    fn default() -> Self {
        Self::with_ids(editor::editor_id(), emoji_picker::field_id())
    }
}

impl State {
    /// The composer of the thread panel. Its editor and its emoji search field have ids of their
    /// own, so that the focus goes to this composer and not to the room's.
    pub fn for_thread() -> Self {
        Self::with_ids(Id::new(THREAD_EDITOR_ID), Id::new(THREAD_PICKER_ID))
    }

    /// A composer with `editor` as the id of its editor and `picker_field` as the id of the
    /// search field of its emoji picker. Nothing is open: no room, the editor disabled.
    fn with_ids(editor: Id, picker_field: Id) -> Self {
        // No room is open yet: the composer takes no input until `set_room` gives one.
        let mut editor = editor::State::with_id(editor);
        editor.set_enabled(false);
        Self {
            room: None,
            editor,
            mode: Mode::default(),
            typing: false,
            autocomplete: autocomplete::State::default(),
            picker: None,
            picker_field,
            attach_open: false,
            schedule_open: false,
            scheduled: 0,
            show_formatting: false,
            link_form: None,
            link_text_field: Id::new("composer.link-text"),
            link_url_field: Id::new("composer.link-url"),
            thread: None,
            recent: Vec::new(),
            tone: 0,
            emoji: Emoji::default(),
            packs: Vec::new(),
            packs_request: None,
            emoticons: Vec::new(),
            outbox: Vec::new(),
            intents: Vec::new(),
            prefs: DisplayPrefs::default(),
            format_pending: false,
            draft_request: None,
            pending_reply: None,
            draft_generation: 0,
            draft_files_notified: false,
            text_edited: false,
            command_error: None,
            send_unparsed: false,
            pills: HashMap::new(),
            next_pill: 0,
            spell: None,
            spell_suggest: None,
            spell_scan: None,
            spelling_popup: None,
            external_popup: None,
            text_revision: 0,
            native_spelling: true,
            clean_urls: false,
            anonymise_uploads: false,
            text_rules: Vec::new(),
            attachment_requests: HashMap::new(),
            attachment_waiting: VecDeque::new(),
            attachment_in_flight: None,
            recording: None,
        }
    }
}

/// Why the composer refused a send: the text stays in the editor.
#[derive(Debug, Clone, PartialEq)]
enum CommandError {
    /// A name that is no command. The text can still be sent as a message.
    Unknown(String),
    /// A command with missing or invalid arguments: the usage line.
    Invalid(String),
    /// The text replacement rules left nothing to send: the text is kept, as typed.
    RulesLeftNothing,
    /// An edit was asked while files are attached: the files would go out with the edit, so the
    /// edit does not start.
    EditWithAttachments,
}

/// Screen messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// A message of the composer widget.
    Editor(editor::Message),
    /// The send button: the same as Enter in the composer.
    Send,
    /// The button under an unknown command: sends the text as a message, as typed.
    SendAsMessage,
    /// The close button of the banner: leaves the reply or the edit.
    CancelMode,
    /// A message of the autocomplete popup (a click on a row).
    Autocomplete(autocomplete::Message),
    /// A message of the emoji picker.
    Picker(emoji_picker::Message),
    /// A message of the custom emoji cache (see [`Emoji::update`]).
    Emoji(EmojiMsg),
    /// The emoji button: opens the picker, or closes it when it is open.
    TogglePicker,
    /// The emoji picker's popover closes: a press outside it, or Escape. The focus does not move
    /// (a press on another field keeps its focus); see [`State::picker_update`] for Escape.
    PickerClose,
    /// The attach button: opens the attach menu, or closes it when it is open.
    ToggleAttachMenu,
    /// The attach menu asks to be opened (`true`) or closed (`false`): by its trigger, or by a
    /// press outside it or Escape.
    AttachMenu(bool),
    /// The schedule button beside Send: opens the schedule menu, or closes it when it is open.
    ToggleScheduleMenu,
    /// The schedule menu asks to be opened (`true`) or closed (`false`), as the attach menu does.
    ScheduleMenu(bool),
    /// "Schedule message" in the schedule menu: closes the menu and asks the app to open the
    /// schedule dialog for the composer's text. The text stays until the message is scheduled.
    ScheduleMessage,
    /// The "N scheduled" banner: asks the app to open the room's scheduled messages.
    OpenScheduled,
    /// "File" in the attach menu: closes the menu and asks the app to pick files.
    PickFiles,
    /// "Poll" in the attach menu: closes the menu and asks the app to open the create poll dialog.
    CreatePoll,
    /// "Location" in the attach menu: closes the menu and asks the app to open the share location
    /// dialog.
    ShareLocation,
    /// "Voice" in the attach menu: closes the menu and asks the app to start a voice recording.
    RecordVoice,
    /// The cancel button of the recording bar: asks the app to stop the recording and drop it.
    CancelRecording,
    /// The send button of the recording bar: asks the app to stop the recording and send it.
    SendRecording,
    /// The formatting button: shows the format bar, or hides it when it is shown.
    ToggleFormatting,
    /// A button of the format bar: applies the format to the selection.
    Format(FormatAction),
    /// The rich text button: switches the composer between Markdown and rich text (session only).
    ToggleRich,
    /// A button of the rich text format bar: applies the action to the selection.
    RichFormat(RichAction),
    /// The link button of the rich text format bar: opens the link dialog, or closes it.
    LinkOpen,
    /// The text field of the link dialog changed.
    LinkText(String),
    /// The URL field of the link dialog changed.
    LinkUrl(String),
    /// Save of the link dialog: links the selection (or the text the dialog gives) and closes it.
    LinkSave,
    /// Remove of the link dialog: removes the link at the selection and closes the dialog.
    LinkRemove,
    /// Cancel of the link dialog: closes it, the text is unchanged.
    LinkCancel,
    /// The debounce of a draft save ran out: saves the draft when `generation` is still the
    /// current one (see [`State::schedule_draft`]).
    DraftTick(u64),
    /// A replacement of the spelling popover was picked: the index in its suggestions.
    SpellingPick(usize),
    /// The spelling popover closes: Escape, a press outside it, a pick, or a right click.
    SpellingClose,
    /// A replacement of the external popover (the Autocorrect mod) was picked: the byte range of
    /// the text it replaces, and the replacement (redacted in `Debug`).
    ReplaceRange {
        range: Range<usize>,
        with: ComposerText,
    },
    /// A message of an external source (the Autocorrect mod), from its popover.
    External(extras::Message),
    /// The external popover closes: Escape, a press outside it, a pick, or a right click.
    ExternalClose,
}

/// What the composer asks the app to do.
#[derive(Debug, Clone)]
pub enum Intent {
    /// Up in an empty composer: the app calls [`State::edit`] with the newest editable event.
    EditLast,
    /// A paste key was pressed: the app looks at the clipboard for an image or a file.
    ReadClipboard,
    /// "File" was picked in the attach menu: the app opens the file dialog and hands the chosen
    /// files to [`State::add_attachment`].
    PickFiles,
    /// "Poll" was picked in the attach menu: the app opens the create poll dialog.
    CreatePoll,
    /// "Location" was picked in the attach menu: the app opens the share location dialog.
    ShareLocation,
    /// "Voice" was picked in the attach menu: the app starts the host recorder. Ignored while a
    /// recording is shown. The app then pushes the status with [`State::set_recording`].
    StartRecording,
    /// The cancel button of the recording bar: the app stops the host recorder and drops what it
    /// recorded. The app then clears the bar with `set_recording(None)`.
    CancelRecording,
    /// The send button of the recording bar: the app stops the host recorder and sends what it
    /// recorded as a voice message (`TimelineCmd::SendVoice`) to the composer's room, as a reply
    /// to the composer's reply target when there is one. The app does this, not the composer.
    /// The app then clears the bar with `set_recording(None)`.
    SendRecording,
    /// `/help` was sent: the app opens the command help dialog.
    ShowHelp,
    /// `/devtools` was sent: the app opens the developer tools dialog of this room.
    ShowDevtools(RoomId),
    /// `/roomavatar` was sent: the app asks for a picture and sets it as the avatar of the room.
    PickRoomAvatar(RoomId),
    /// `/roomavatar <mxc://...>` was sent: the app sets the `mxc://` URL as the avatar of the room.
    SetRoomAvatarUrl { room: RoomId, url: MxcUri },
    /// `/invite <@user:server> [reason]` was sent: the app invites the person to the room, after a
    /// look-up of the profile when the Preferences ask for it.
    Invite {
        room: RoomId,
        user: UserId,
        reason: Option<String>,
    },
    /// "Schedule message" was picked: the app opens the schedule dialog for this message, in this
    /// room. The message is the one the composer sends at once (see `scheduled_message`).
    Schedule {
        /// The room the message goes to.
        room: RoomId,
        /// The message to send.
        message: TextMessage,
    },
    /// The "N scheduled" banner was pressed: the app opens the room's scheduled messages.
    OpenScheduled(RoomId),
    /// A message for the user (an attachment was refused, or cannot be sent in a thread): the
    /// app shows it as a toast.
    Notify(String),
    /// The autocomplete wants the completions of `query` for a user or room trigger: the app
    /// answers with [`State::suggest`].
    Suggest {
        kind: autocomplete::Kind,
        query: String,
    },
    /// A decoration of an external source (not the spelling) was clicked: the app opens its
    /// popover at `anchor` with [`State::open_external_popover`], the items being given by the
    /// source (see `screens::extras::State::autocorrect_popover`).
    DecorationClicked {
        source: &'static str,
        id: u64,
        anchor: Rectangle,
    },
    /// A message of an external source, from its popover or its settings: the app hands it to
    /// the source.
    External(extras::Message),
    /// A message or files were sent from the room composer, and the Scroll to bottom on send
    /// switch is on: the app scrolls the room timeline to its end. Not pushed for a thread.
    Sent,
}

impl State {
    /// Sets the room the composer sends to (the open joined room). Switching rooms clears the
    /// text, the attachments and the reply / edit banner.
    pub fn set_room(&mut self, room: Option<RoomId>) {
        if self.room == room {
            return;
        }
        self.switch(room, None);
    }

    /// Moves the composer to the (room, thread) pair: the draft of the old pair is saved, then the
    /// text, the banner and the popups are cleared, and the draft of the new pair is loaded.
    fn switch(&mut self, room: Option<RoomId>, thread: Option<EventId>) {
        // Told while the old room is still the current one.
        self.stop_typing();
        self.save_draft();
        self.invalidate_draft_ticks();
        self.editor.clear();
        self.text_replaced();
        self.clear_pills();
        self.recheck_spelling();
        self.mode = Mode::Normal;
        self.pending_reply = None;
        self.command_error = None;
        // The popup, the picker and the attach menu belong to the old room's draft.
        self.autocomplete = autocomplete::State::default();
        self.autocomplete
            .set_emoji_suggestions(self.prefs.suggest_emoji);
        self.editor.set_autocomplete(autocomplete::Routing::Closed);
        self.picker = None;
        self.attach_open = false;
        // The custom emoji and the packs belong to the room: they are listed again.
        self.packs = Vec::new();
        self.packs_request = None;
        self.emoticons.clear();
        self.room = room;
        self.thread = thread;
        if self.room.is_some() {
            self.request_packs();
        }
        self.editor.set_enabled(self.room.is_some());
        self.settle_format();
        self.load_draft();
    }

    /// Asks the core for the image packs of the open room (the account's and the room's), and
    /// keeps the request: only its answer is applied.
    fn request_packs(&mut self) {
        let request = RequestId::next();
        self.packs_request = Some(request);
        self.outbox
            .push(Command::Timeline(TimelineCmd::GetImagePacks {
                request,
                room: self.room.clone(),
            }));
    }

    /// Applies the packs the core listed for the open room: the picker and the `:` suggestions
    /// get their custom emoji, and the avatars of the packs are asked to the emoji cache. The
    /// emoticons are asked later, when a view shows them (see [`Self::settle_emoji`]): a pack can
    /// hold more than the cache keeps.
    fn packs_arrived(&mut self, packs: &[ImagePack]) {
        self.packs_request = None;
        self.packs = packs.to_vec();
        let avatars = packs
            .iter()
            .filter_map(|pack| pack.avatar.as_ref())
            .map(|mxc| mxc.as_str().to_owned());
        let commands = self.emoji.want(avatars);
        self.outbox.extend(commands);
        let emoticons: Vec<Emoticon> = packs
            .iter()
            .flat_map(|pack| pack.emoticons.iter().cloned())
            .collect();
        self.emoticons_from_text();
        if let Some(picker) = self.picker.as_mut() {
            picker.set_packs(self.packs.clone());
        }
        self.autocomplete.set_custom_emoji(emoticons);
    }

    /// Sets the custom emoji the text uses, from the packs listed: a restored draft, or a listing
    /// that arrives after the text, finds the emoji already written in it.
    fn emoticons_from_text(&mut self) {
        let text = self.editor.text();
        let used: Vec<Emoticon> = self
            .packs
            .iter()
            .flat_map(|pack| pack.emoticons.iter())
            .filter(|emoticon| text.contains(&format!(":{}:", emoticon.shortcode)))
            .cloned()
            .collect();
        self.emoticons.clear();
        for emoticon in used {
            self.record_emoticon(emoticon);
        }
    }

    /// Brings the custom emoji up to date after a change. The used emoji go with an empty editor,
    /// and the images the open views draw are asked to the emoji cache: the custom rows of the
    /// `:` popup, and the custom entries of the picker (its pack tab or its search).
    fn settle_emoji(&mut self) {
        if self.editor.is_empty() {
            self.emoticons.clear();
        }
        let mut uris: Vec<String> = self
            .picker
            .iter()
            .flat_map(|picker| picker.list().items().iter().flatten())
            .filter_map(|entry| match entry {
                emoji_picker::Entry::Custom(emoticon) => Some(emoticon.mxc.as_str().to_owned()),
                emoji_picker::Entry::Standard(_) => None,
            })
            .collect();
        uris.extend(
            self.autocomplete
                .items()
                .iter()
                .filter_map(|item| item.emoticon.as_ref())
                .map(|emoticon| emoticon.mxc.as_str().to_owned()),
        );
        let commands = self.emoji.want(uris);
        self.outbox.extend(commands);
    }

    /// Records the custom emoji `emoticon` as used by the text: it is sent with the message.
    /// One per shortcode.
    fn record_emoticon(&mut self, emoticon: Emoticon) {
        if self
            .emoticons
            .iter()
            .all(|known| known.shortcode != emoticon.shortcode)
        {
            self.emoticons.push(emoticon);
        }
    }

    /// The recorded custom emoji whose `:shortcode:` is still in `body`, in the order recorded.
    fn emoticons_in(&self, body: &str) -> Vec<Emoticon> {
        self.emoticons
            .iter()
            .filter(|emoticon| body.contains(&format!(":{}:", emoticon.shortcode)))
            .cloned()
            .collect()
    }

    /// Queues the save of the draft of the open (room, thread) pair: its text and its files, as a
    /// new message or as a reply. A new message with neither text nor files clears the stored
    /// draft. An edit saves nothing: its text is not a draft.
    fn save_draft(&mut self) {
        let Some(room) = self.room.clone() else {
            return;
        };
        // In rich mode the draft keeps the plain text and the HTML, so that it reopens as rich text.
        let (text, html) = if self.editor.is_rich() {
            (self.editor.plain_text(), self.editor.rich_html())
        } else {
            (self.editor.text(), None)
        };
        let kind = match &self.mode {
            Mode::Edit { .. } => return,
            Mode::Normal => DraftKind::NewMessage,
            Mode::Reply { event, .. } => DraftKind::Reply(event.clone()),
        };
        let attachments = self.draft_files();
        let draft = match kind {
            DraftKind::NewMessage if text.is_empty() && attachments.is_empty() => None,
            kind => Some(Draft {
                text,
                html,
                kind,
                attachments,
            }),
        };
        self.outbox.push(Command::Timeline(TimelineCmd::SaveDraft {
            room,
            thread: self.thread.clone(),
            draft,
        }));
    }

    /// The files the draft of the open pair keeps: the attachments of the composer. Over
    /// [`DRAFT_FILES_MAX_BYTES`] in all, none are kept (the text is): the user is told once per
    /// composer.
    fn draft_files(&mut self) -> Vec<DraftFile> {
        let attachments = self.editor.attachments();
        let total: usize = attachments.iter().map(Attachment::size).sum();
        if total > DRAFT_FILES_MAX_BYTES {
            if !self.draft_files_notified {
                self.draft_files_notified = true;
                self.intents
                    .push(Intent::Notify(t!("w11-draft-files-too-big")));
            }
            return Vec::new();
        }
        attachments
            .into_iter()
            .map(|attachment| DraftFile {
                name: attachment.name,
                mime: attachment.mime,
                data: attachment.data.to_vec(),
            })
            .collect()
    }

    /// Queues the save of the open draft now, without the debounce. The app calls it before it
    /// quits (see `App::flush_drafts`).
    pub fn save_now(&mut self) {
        self.save_draft();
    }

    /// Makes the draft saves already scheduled stale: they must not save the text of a pair or a
    /// message the composer moved on from.
    fn invalidate_draft_ticks(&mut self) {
        self.draft_generation = self.draft_generation.wrapping_add(1);
    }

    /// Schedules the save of the draft after [`DRAFT_DEBOUNCE`] of unchanged text. The tick
    /// carries a new generation: an earlier tick, or one of a switch or a send, saves nothing.
    fn schedule_draft(&mut self) -> Task<Message> {
        self.invalidate_draft_ticks();
        let generation = self.draft_generation;
        // The sleep is built inside the future so that it only needs a runtime when polled.
        Task::perform(
            async move {
                tokio::time::sleep(DRAFT_DEBOUNCE).await;
                generation
            },
            Message::DraftTick,
        )
    }

    /// Asks the core for the draft of the open (room, thread) pair, and awaits its answer. Without
    /// a room there is nothing to load.
    fn load_draft(&mut self) {
        let Some(room) = self.room.clone() else {
            self.draft_request = None;
            return;
        };
        let request = RequestId::next();
        self.draft_request = Some(request);
        self.outbox.push(Command::Timeline(TimelineCmd::LoadDraft {
            request,
            room,
            thread: self.thread.clone(),
        }));
    }

    /// Takes the reply a loaded draft was for. The app starts it as a reply once that message is
    /// loaded, and drops it otherwise.
    pub fn take_pending_reply(&mut self) -> Option<EventId> {
        self.pending_reply.take()
    }

    /// The reply a loaded draft was for, not taken yet: the app takes it once the message is
    /// loaded (see [`State::take_pending_reply`]).
    pub fn pending_reply(&self) -> Option<&EventId> {
        self.pending_reply.as_ref()
    }

    /// Applies the answer to a draft load. The text and the files fill the composer only while it
    /// still shows that pair, it is empty and no reply or edit is in progress. A reply draft keeps
    /// its reply as pending. Any other answer just ends the wait. The task decodes the thumbnails
    /// of the files restored.
    fn draft_loaded(
        &mut self,
        request: RequestId,
        room: &RoomId,
        thread: &Option<EventId>,
        draft: Option<&Draft>,
    ) -> Task<Message> {
        if self.draft_request != Some(request) {
            return Task::none();
        }
        self.draft_request = None;
        let Some(draft) = draft else {
            return Task::none();
        };
        let shown = self.room.as_ref() == Some(room) && self.thread == *thread;
        if !shown
            || !self.editor.is_empty()
            || !self.editor.attachments().is_empty()
            || self.mode != Mode::Normal
        {
            return Task::none();
        }
        self.clear_pills();
        // The draft decides the mode: a draft with HTML reopens as rich text, any other in plain
        // text (Markdown). Invalid HTML gives the plain text, as a draft without HTML does.
        self.editor.set_rich(draft.html.is_some());
        let restored = match draft.html.as_deref() {
            Some(html) => self.editor.set_rich_html(html).is_ok(),
            None => false,
        };
        if !restored {
            self.editor.set_rich(false);
            self.editor.set_text(&draft.text);
        }
        self.emoticons_from_text();
        self.text_replaced();
        self.recheck_spelling();
        self.answer_autocomplete();
        if let DraftKind::Reply(event) = &draft.kind {
            self.pending_reply = Some(event.clone());
        }
        let tasks = draft
            .attachments
            .iter()
            .map(|file| {
                let attachment =
                    Attachment::new(file.name.as_str(), file.mime.as_str(), file.data.clone());
                self.add_attachment(attachment)
            })
            .collect::<Vec<_>>();
        Task::batch(tasks)
    }

    /// Hands the account display settings to the composer: the Ctrl+Enter send key, the default
    /// format (Markdown or plain text, see [`State::settle_format`]), the emoji suggestions, the
    /// trailing colon after a mention and the typing notices. Turning the typing notices off ends
    /// a notice that is active.
    pub fn set_prefs(&mut self, prefs: DisplayPrefs) {
        let old = std::mem::replace(&mut self.prefs, prefs);
        self.editor.set_ctrl_enter_to_send(prefs.ctrl_enter_to_send);
        self.editor.set_surround_with(prefs.surround_with);
        self.editor.set_auto_replace_emoji(prefs.auto_replace_emoji);
        self.autocomplete.set_emoji_suggestions(prefs.suggest_emoji);
        // Turning the emoji suggestions off may close the popup: the editor must stop routing
        // its keys to it, or Enter would be swallowed.
        self.editor.set_autocomplete(self.autocomplete.routing());
        if prefs.use_markdown != old.use_markdown {
            self.format_pending = true;
        }
        self.settle_format();
        if !prefs.send_typing_notifications {
            self.stop_typing();
        }
    }

    /// The account display settings the composer holds (the app's display prefs tests).
    #[cfg(test)]
    pub fn prefs(&self) -> DisplayPrefs {
        self.prefs
    }

    /// Whether the format bar is shown: the toggle is on, or the Markdown editor has a selection
    /// to format. Rich mode shows its bar only with the toggle.
    fn format_bar_shown(&self) -> bool {
        self.show_formatting || (!self.editor.is_rich() && self.editor.has_selection())
    }

    /// Sets the editor's default format to the Markdown preference, once no edit is in progress:
    /// a change made during an edit applies after it. Only the default changes: the text typed
    /// so far is sent in the format the editor has when the user sends it.
    fn settle_format(&mut self) {
        if !self.format_pending || matches!(self.mode, Mode::Edit { .. }) {
            return;
        }
        self.format_pending = false;
        let format = if self.prefs.use_markdown {
            TextFormat::Markdown
        } else {
            TextFormat::Plain
        };
        self.editor.set_format(format);
    }

    /// Sets the room and the thread the composer writes to: `root` is the thread root, `None`
    /// for the main timeline. Switching rooms clears the thread (see [`State::set_room`]).
    pub fn set_thread(&mut self, room: Option<RoomId>, root: Option<EventId>) {
        if self.room == room && self.thread == root {
            return;
        }
        // Also within the same room: each thread has a draft of its own.
        self.switch(room, root);
    }

    /// Focuses the editor of this composer after a change of it. The editor has its own id (see
    /// [`State::for_thread`]), so the focus lands in the right composer.
    fn focus_editor(&self) -> Task<Message> {
        operation::focus(self.editor.id())
    }

    /// Whether the attach button is shown: only for a new message or a reply, in the main
    /// timeline or a thread. A thread offers polls only (files cannot be sent in a thread yet).
    fn can_attach(&self) -> bool {
        matches!(self.mode, Mode::Normal | Mode::Reply { .. })
    }

    /// The thread the composer writes to (its root), `None` for the main timeline.
    pub fn thread(&self) -> Option<&EventId> {
        self.thread.as_ref()
    }

    /// The room the composer sends to.
    pub fn room(&self) -> Option<&RoomId> {
        self.room.as_ref()
    }

    /// Whether a reply is in progress: its banner shows above the editor.
    pub fn is_replying(&self) -> bool {
        matches!(self.mode, Mode::Reply { .. })
    }

    /// Whether the composer edits an event.
    pub fn is_editing(&self) -> bool {
        matches!(self.mode, Mode::Edit { .. })
    }

    /// The event the reply in progress answers, `None` when no reply is in progress. Unlike
    /// [`State::pending_reply`], it is set while the banner shows, so a voice message sent then
    /// is sent as that reply.
    pub fn reply_target(&self) -> Option<EventId> {
        match &self.mode {
            Mode::Reply { event, .. } => Some(event.clone()),
            _ => None,
        }
    }

    /// Shows the recording bar with `recording` (the app pushes it at the start and on each status
    /// tick), or the text field again with `None` (stopped, cancelled or failed).
    pub fn set_recording(&mut self, recording: Option<RecordingView>) {
        // The emoji picker is hidden while recording: it closes with the recording start, so that
        // Escape finds no popover left behind and cancels the reply as usual.
        if recording.is_some() && self.recording.is_none() {
            self.picker = None;
        }
        self.recording = recording;
    }

    /// Whether a voice message is being recorded: the recording bar shows in place of the field.
    pub fn is_recording(&self) -> bool {
        self.recording.is_some()
    }

    /// Starts a reply to `event`: shows the banner and focuses the editor. Nothing happens for
    /// an event that cannot be replied to, an unsent one, or while no room is open.
    pub fn reply_to(&mut self, event: &EventItem) -> Task<Message> {
        let EventKey::Remote(id) = &event.key else {
            return Task::none();
        };
        if !event.can_reply || self.room.is_none() {
            return Task::none();
        }
        let sender = event
            .sender_name
            .clone()
            .unwrap_or_else(|| event.sender.as_str().to_owned());
        let excerpt = match &event.content {
            TimelineContent::Message(content) => excerpt(&content.body),
            _ => String::new(),
        };
        // Leaving an edit drops its draft, so that it is not sent as the reply.
        self.cancel_mode();
        self.mode = Mode::Reply {
            event: id.clone(),
            sender,
            excerpt,
        };
        self.focus_editor()
    }

    /// Puts `text` before the draft and focuses the editor, as a quote of a message. The draft
    /// keeps its own text after it. The text goes in as plain text, in rich mode too.
    pub fn quote(&mut self, text: &str) -> Task<Message> {
        let draft = format!("{text}{}", self.editor.text());
        self.editor.set_text(&draft);
        self.text_replaced();
        self.recheck_spelling();
        self.answer_autocomplete();
        self.focus_editor()
    }

    /// Starts editing `event`: shows the banner, puts its body in the editor and focuses it.
    /// An emote keeps its `/me ` prefix in the editor. Nothing happens for an event that cannot
    /// be edited, a kind other than a message, while no room is open, or while attachments are
    /// pending (they would go out with the edit).
    pub fn edit(&mut self, event: &EventItem) -> Task<Message> {
        let TimelineContent::Message(content) = &event.content else {
            return Task::none();
        };
        if !event.can_edit || self.room.is_none() {
            return Task::none();
        }
        if !self.editor.attachments().is_empty() {
            self.command_error = Some(CommandError::EditWithAttachments);
            return Task::none();
        }
        self.mode = Mode::Edit {
            key: event.key.clone(),
        };
        self.format_pending = true;
        // An edit has no attach menu: the menu would reappear when the edit ends.
        self.attach_open = false;
        self.command_error = None;
        self.clear_pills();
        // In rich mode a formatted text message is edited as rich text: its HTML fills the editor.
        // An emote keeps its `/me ` prefix, which the HTML does not have, so it takes the path below.
        let rich = match content.formatted_html.as_deref() {
            Some(html) if self.editor.is_rich() && matches!(content.kind, MessageKind::Text) => {
                self.editor.set_rich_html(html).is_ok()
            }
            _ => false,
        };
        if !rich {
            // A message without HTML (or an emote) is edited in the plain text path, whatever the
            // mode of the composer was: the rich mode goes off here.
            self.editor.set_rich(false);
            // The edit is sent in the format of the message it changes: a formatted message stays
            // formatted (Markdown, the editor has no HTML source mode), a plain one stays plain. The
            // default format comes back when the edit ends (see `settle_format`).
            let format = match content.formatted_html {
                Some(_) => TextFormat::Markdown,
                None => TextFormat::Plain,
            };
            self.editor.set_format(format);
            let text = match content.kind {
                MessageKind::Emote => format!("{EMOTE_PREFIX}{}", content.body),
                _ => content.body.clone(),
            };
            self.editor.set_text(&text);
        }
        self.text_replaced();
        self.recheck_spelling();
        self.answer_autocomplete();
        self.focus_editor()
    }

    /// Hands an attachment read from the clipboard or a drop to the widget.
    pub fn add_attachment(&mut self, attachment: Attachment) -> Task<Message> {
        self.update(Message::Editor(editor::Message::AttachmentAdded(
            attachment,
        )))
    }
}

#[cfg(test)]
mod tests;
