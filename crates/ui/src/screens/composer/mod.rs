//! Composer area (W6, 6.5a, 6.5b): the reply / edit banner over the W5 composer widget, the
//! attach button and its menu, the emoji button, the W0.7 composer buttons and the send button.
//! Sending queues timeline commands for the open room (a thread's text goes to the thread);
//! what needs the app (clipboard, the file picker, the last editable event) goes out as intents.

mod banner;
mod commands;
pub(crate) mod suggest;

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use commands::Slash;
use iced::widget::{Column, Id, Row, Space, button as iced_button, container, operation, text};
use iced::{
    Alignment, Background, Border, Element, Length, Padding, Point, Rectangle, Subscription, Task,
};
use lattice_core::api::extras::ComposerText;
use lattice_core::api::rooms::{Member, RoomSummary};
use lattice_core::api::settings::{SettingLevel, SettingsCmd, SettingsEvt};
use lattice_core::api::timeline::{
    Draft, DraftFile, DraftKind, Emoticon, EventItem, EventKey, ImagePack, MessageKind, TextFormat,
    TextKind, TimelineCmd, TimelineContent, TimelineEvt,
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
    /// The format bar, while it is shown above the editor. Not saved: it starts hidden.
    show_formatting: bool,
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
    /// Whether the notice that the files of a draft are not kept was shown. Once per composer:
    /// the notice is not repeated on each save.
    draft_files_notified: bool,
    /// The recording bar, while a voice message is recorded (see [`State::set_recording`]). The
    /// text field is not drawn meanwhile.
    recording: Option<RecordingView>,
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
            show_formatting: false,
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
            spelling_popup: None,
            external_popup: None,
            text_revision: 0,
            native_spelling: true,
            clean_urls: false,
            anonymise_uploads: false,
            text_rules: Vec::new(),
            attachment_requests: HashMap::new(),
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

    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        // While recording, the text field is not drawn: its keys and its sends do not reach it.
        if self.is_recording()
            && matches!(
                message,
                Message::Editor(_)
                    | Message::Send
                    | Message::SendAsMessage
                    | Message::Format(_)
                    | Message::ToggleRich
                    | Message::RichFormat(_)
            )
        {
            return Task::none();
        }
        let mut task = match message {
            Message::Editor(message) => self.editor.update(message).map(Message::Editor),
            Message::Send => {
                // With rows shown, the send button accepts the chosen row, as Enter does.
                if self.autocomplete.wants_keys() {
                    self.autocomplete
                        .update(autocomplete::Message::Key(autocomplete::Key::Accept));
                    Task::none()
                } else {
                    self.editor
                        .update(editor::Message::Submit)
                        .map(Message::Editor)
                }
            }
            Message::SendAsMessage => {
                self.send_unparsed = true;
                let task = self
                    .editor
                    .update(editor::Message::Submit)
                    .map(Message::Editor);
                self.drain();
                self.send_unparsed = false;
                task
            }
            Message::CancelMode => {
                self.cancel_mode();
                Task::none()
            }
            Message::Autocomplete(message) => {
                self.autocomplete.update(message);
                Task::none()
            }
            Message::Picker(message) => self.picker_update(message),
            Message::Emoji(message) => self.emoji.update(message).map(Message::Emoji),
            Message::TogglePicker => self.toggle_picker(),
            Message::PickerClose => {
                self.picker = None;
                Task::none()
            }
            Message::ToggleAttachMenu => self.toggle_attach_menu(),
            Message::AttachMenu(open) => {
                if open == self.attach_open {
                    Task::none()
                } else {
                    self.toggle_attach_menu()
                }
            }
            Message::PickFiles => {
                self.attach_open = false;
                self.intents.push(Intent::PickFiles);
                Task::none()
            }
            Message::CreatePoll => {
                self.attach_open = false;
                self.intents.push(Intent::CreatePoll);
                Task::none()
            }
            Message::ShareLocation => {
                self.attach_open = false;
                self.intents.push(Intent::ShareLocation);
                Task::none()
            }
            Message::RecordVoice => {
                self.attach_open = false;
                if !self.is_recording() {
                    self.intents.push(Intent::StartRecording);
                }
                Task::none()
            }
            Message::CancelRecording => {
                if self.is_recording() {
                    self.intents.push(Intent::CancelRecording);
                }
                Task::none()
            }
            Message::SendRecording => {
                if self.is_recording() {
                    self.intents.push(Intent::SendRecording);
                }
                Task::none()
            }
            Message::ToggleFormatting => {
                self.show_formatting = !self.show_formatting;
                Task::none()
            }
            Message::Format(action) => {
                self.editor.apply_format(action);
                self.focus_editor()
            }
            Message::ToggleRich => {
                self.editor.set_rich(!self.editor.is_rich());
                // The text is the same in both modes, but a list marker or a block break may move.
                self.text_replaced();
                self.recheck_spelling();
                // The saved draft changes with the mode (its HTML): the save is scheduled as for a
                // text change (see the end of `update`).
                self.text_edited = self.room.is_some();
                self.focus_editor()
            }
            Message::RichFormat(action) => {
                self.editor.apply_rich(action);
                self.focus_editor()
            }
            Message::DraftTick(generation) => {
                if generation == self.draft_generation {
                    self.save_draft();
                }
                Task::none()
            }
            Message::SpellingPick(index) => {
                self.pick_spelling(index);
                Task::none()
            }
            Message::SpellingClose => {
                self.spelling_popup = None;
                Task::none()
            }
            Message::ReplaceRange { range, with } => {
                // A refused range changes nothing: the text, the marks and the popover stay.
                if self.editor.replace_range(range, &with.0) {
                    self.text_replaced();
                    self.external_popup = None;
                }
                Task::none()
            }
            Message::External(message) => {
                self.external_popup = None;
                self.intents.push(Intent::External(message));
                Task::none()
            }
            Message::ExternalClose => {
                self.external_popup = None;
                Task::none()
            }
        };
        self.drain();
        self.settle_emoji();
        self.settle_format();
        if std::mem::take(&mut self.text_edited) {
            task = Task::batch([task, self.schedule_draft()]);
        }
        task
    }

    /// Answers an [`Intent::Suggest`] with the members of the open room (users) or the joined
    /// rooms (rooms) matching `query`. An answer for a query the text moved on from is ignored.
    pub fn suggest(
        &mut self,
        kind: autocomplete::Kind,
        query: String,
        members: &[Member],
        rooms: &[RoomSummary],
    ) {
        let items = match kind {
            autocomplete::Kind::User => suggest::users(&query, members),
            autocomplete::Kind::Room => suggest::rooms(&query, rooms),
            // Emoji are answered by the widget, commands by the composer: nothing to ask.
            autocomplete::Kind::Emoji | autocomplete::Kind::Command => return,
        };
        self.autocomplete
            .set_suggestions(autocomplete::Suggestions { kind, query, items });
        self.editor.set_autocomplete(self.autocomplete.routing());
    }

    /// Asks the core for the saved emoji recents and skin tone. The app calls it on entering the
    /// shell.
    pub fn load_prefs(&mut self) {
        for key in [RECENT_KEY, TONE_KEY] {
            self.outbox.push(Command::Settings(SettingsCmd::Get {
                request: RequestId::next(),
                key: key.to_owned(),
                level: SettingLevel::Device,
            }));
        }
    }

    /// Applies a core event: a draft load (its files decode their thumbnails: the returned task
    /// runs), the saved emoji recents and skin tone.
    pub fn on_event(&mut self, event: &Event) -> Task<Message> {
        let task = match event {
            Event::Timeline(TimelineEvt::Draft {
                request,
                room,
                thread,
                draft,
            }) => self.draft_loaded(*request, room, thread, draft.as_ref()),
            Event::Error {
                request: Some(request),
                ..
            } if self.draft_request == Some(*request) => {
                self.draft_request = None;
                Task::none()
            }
            Event::Timeline(TimelineEvt::ImagePacks { request, packs, .. })
                if self.packs_request.as_ref() == Some(request) =>
            {
                self.packs_arrived(packs);
                Task::none()
            }
            Event::Timeline(TimelineEvt::Queued { request, .. }) => {
                self.attachment_requests.remove(request);
                Task::none()
            }
            Event::Media(evt) => self.emoji.on_evt(evt).map(Message::Emoji),
            Event::Error {
                request: Some(request),
                kind,
                ..
            } => {
                self.emoji.on_error(request);
                if let Some(name) = self.attachment_requests.remove(request) {
                    let reason = match kind {
                        ErrorKind::Other(text) => text.clone(),
                        _ => t!("w11-composer-attachment-refused-generic"),
                    };
                    self.intents.push(Intent::Notify(t!(
                        "w11-composer-attachment-refused",
                        name = name.as_str(),
                        reason = reason.as_str()
                    )));
                }
                Task::none()
            }
            _ => Task::none(),
        };
        if let Event::Settings(
            SettingsEvt::Value {
                key,
                level: SettingLevel::Device,
                value: Some(value),
                ..
            }
            | SettingsEvt::Changed {
                key,
                level: SettingLevel::Device,
                value: Some(value),
            },
        ) = event
        {
            self.restore_setting(key, value);
        }
        self.settle_emoji();
        task
    }

    /// The keyboard of the emoji picker (Escape closes it), while it is open. The app keeps it
    /// in its subscriptions.
    pub fn subscription(&self) -> Subscription<Message> {
        match &self.picker {
            Some(picker) => picker.subscription().map(Message::Picker),
            None => Subscription::none(),
        }
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes what the composer asks the app to do.
    pub fn take_intents(&mut self) -> Vec<Intent> {
        std::mem::take(&mut self.intents)
    }

    /// Renders the composer area, with the W0.7 composer buttons of the room. Empty while no
    /// room is open.
    pub fn view<'a>(&'a self, ext: &'a Extensions, ctx: &ExtCtx<'a>) -> Element<'a, app::Message> {
        let Some(room) = self.room.as_ref() else {
            return Column::new().into();
        };
        let tokens = theme::active();
        let spacing = tokens.space.x2;

        // While recording, the field and what writes to it (the attach menu, the emoji picker,
        // the format bar and the text send) are not offered.
        let recording = self.recording.as_ref();
        let attach = (self.can_attach() && recording.is_none()).then(|| self.attach_button());
        let emoji = editor::toolbar_button(
            Icon::Emoji,
            recording
                .is_none()
                .then(|| app::Message::Composer(Message::TogglePicker)),
            &t!("w6-composer-emoji"),
            Position::Top,
        );
        let emoji = self.emoji_popover(emoji, recording.is_none());
        let formatting_label = if self.show_formatting {
            t!("w11-composer-mode-plain")
        } else {
            t!("w11-composer-mode-rich-text")
        };
        let formatting = editor::toolbar_button(
            Icon::TextFormatting,
            (self.editor.is_enabled() && recording.is_none())
                .then_some(app::Message::Composer(Message::ToggleFormatting)),
            &formatting_label,
            Position::Bottom,
        );
        let rich_toggle = rich_button(
            RichGlyph::Text("Aa"),
            self.editor.is_rich(),
            (self.editor.is_enabled() && recording.is_none())
                .then_some(app::Message::Composer(Message::ToggleRich)),
            &t!("w11-composer-rich-mode-toggle"),
        );
        let input: Element<'_, app::Message> = match recording {
            Some(recording) => self.recording_bar(recording),
            None => {
                let input: Element<'_, Message> =
                    container(editor::view(&self.editor, Arc::clone(&tokens)).map(Message::Editor))
                        .width(Length::Fill)
                        .into();
                let input = self.external_popover(self.spelling_popover(input));
                input.map(app::Message::Composer)
            }
        };
        let can_send = recording.is_none()
            && (!self.editor.is_empty() || !self.editor.attachments().is_empty());
        let send = editor::send_button(
            can_send.then_some(app::Message::Composer(Message::Send)),
            &t!("w6-panel-send-message"),
            Position::Top,
        );

        // The box holds the field, and on its right Element's buttons in its order: format, Aa,
        // emoji, attach, the composer buttons, then send. While recording it holds the recording
        // bar only: the buttons are not offered.
        let contents: Element<'_, app::Message> = match recording {
            Some(_) => input,
            None => {
                let mut tools = Row::new()
                    .spacing(tokens.space.x1_5)
                    .align_y(Alignment::Center)
                    .push(formatting)
                    .push(rich_toggle)
                    .push(emoji);
                if let Some(attach) = attach {
                    tools = tools.push(attach.map(app::Message::Composer));
                }
                if !ext.composer_buttons.is_empty() {
                    let target = ComposerTarget {
                        room: room.clone(),
                        thread: self.thread.clone(),
                        text: self.editor.text(),
                    };
                    for button in ext.composer_buttons.views(ctx, &target) {
                        tools = tools.push(button);
                    }
                }
                let tools = tools.push(send);
                Row::new()
                    .align_y(Alignment::Center)
                    .push(container(input).width(Length::Fill))
                    .push(tools)
                    .into()
            }
        };
        let bar = Column::new()
            .push(editor::rule())
            .push(composer_box(contents));

        let mut stack = Column::new().spacing(spacing);
        if let Some(banner) = banner::view(&self.mode, can_send) {
            stack = stack.push(banner);
        }
        if let Some(error) = self.command_error_view() {
            stack = stack.push(error);
        }
        if self.autocomplete.is_open() && recording.is_none() {
            let popup = autocomplete::view(&self.autocomplete, Arc::clone(&tokens))
                .map(Message::Autocomplete)
                .map(app::Message::Composer);
            stack = stack.push(popup);
        }
        if self.format_bar_shown() {
            // In rich mode the rich bar replaces the Markdown one (`rich_states` is `Some` only then).
            let enabled = self.editor.is_enabled();
            stack = match self.editor.rich_states() {
                Some(states) => stack.push(rich_format_bar(states, enabled)),
                None => stack.push(format_bar(enabled)),
            };
        }
        // The stack is inset like the composer box, so the banner text starts where the typed text
        // does; the rule above the box spans the pane.
        let stack = container(stack).width(Length::Fill).padding(Padding {
            top: 0.0,
            right: tokens.space.x2,
            bottom: 0.0,
            left: tokens.space.x2,
        });
        Column::new().push(stack).push(bar).into()
    }

    /// The recording bar, in place of the text field while a voice message is recorded (Element's
    /// recording tile): a red dot with the accessible name "Recording", the elapsed time, a level
    /// meter, then Cancel and Send.
    fn recording_bar(&self, recording: &RecordingView) -> Element<'_, app::Message> {
        let tokens = theme::active();
        let colors = &tokens.colors;
        let space = tokens.space.x2;
        let dot_colour = colors.icon_critical_primary;
        let dot = accessible::labelled(
            container(Space::new())
                .width(Length::Fixed(RECORDING_DOT))
                .height(Length::Fixed(RECORDING_DOT))
                .style(move |_| container::Style {
                    background: Some(Background::Color(dot_colour)),
                    border: Border {
                        radius: (RECORDING_DOT / 2.0).into(),
                        ..Border::default()
                    },
                    ..container::Style::default()
                }),
            &t!("w10-voice-recording"),
        );
        let time = text(clock(recording.duration_ms))
            .size(tokens.font.size_body_sm)
            .color(colors.text_secondary);

        // The level is clamped: a meter outside 0 to 1 (or not a number) would draw past its track.
        let level = if recording.level.is_finite() {
            recording.level.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let fill_colour = colors.bg_accent_rest;
        let track_colour = colors.bg_subtle_secondary;
        let fill = container(Space::new())
            .width(Length::Fixed(METER_WIDTH * level))
            .height(Length::Fixed(METER_HEIGHT))
            .style(move |_| container::Style {
                background: Some(Background::Color(fill_colour)),
                border: Border {
                    radius: (METER_HEIGHT / 2.0).into(),
                    ..Border::default()
                },
                ..container::Style::default()
            });
        let meter = container(fill)
            .width(Length::Fixed(METER_WIDTH))
            .height(Length::Fixed(METER_HEIGHT))
            .style(move |_| container::Style {
                background: Some(Background::Color(track_colour)),
                border: Border {
                    radius: (METER_HEIGHT / 2.0).into(),
                    ..Border::default()
                },
                ..container::Style::default()
            });

        let cancel = button::tertiary(
            &t!("w10-voice-cancel"),
            Some(app::Message::Composer(Message::CancelRecording)),
        );
        let send = button::primary(
            &t!("w10-voice-send"),
            Some(app::Message::Composer(Message::SendRecording)),
        );
        let row = Row::new()
            .spacing(space)
            .align_y(Alignment::Center)
            .push(dot)
            .push(time)
            .push(meter)
            .push(Space::new().width(Length::Fill))
            .push(cancel)
            .push(send);
        container(row)
            .width(Length::Fill)
            .padding(Padding {
                top: tokens.space.x1,
                right: tokens.space.x1,
                bottom: tokens.space.x1,
                left: tokens.space.x3,
            })
            .into()
    }

    /// The line that says why the last send was refused, above the editor. An unknown command
    /// has a button that sends the text as a message. `None` when nothing was refused.
    fn command_error_view(&self) -> Option<Element<'_, app::Message>> {
        let error = self.command_error.as_ref()?;
        let tokens = theme::active();
        let colors = &tokens.colors;
        let mut line = Row::new()
            .spacing(tokens.space.x2)
            .align_y(Alignment::Center);
        let message = match error {
            CommandError::Unknown(name) => {
                line = line.push(button::tertiary(
                    &t!("w11-composer-send-as-message"),
                    Some(app::Message::Composer(Message::SendAsMessage)),
                ));
                t!("w11-composer-unknown-command", command = name.as_str())
            }
            CommandError::Invalid(usage) => {
                t!("w11-composer-invalid-command", usage = usage.as_str())
            }
            CommandError::RulesLeftNothing => t!("w10-composer-rules-left-nothing"),
            CommandError::EditWithAttachments => t!("w11-composer-edit-attachments"),
        };
        line = line.push(
            text(message)
                .size(tokens.font.size_root)
                .color(colors.text_secondary),
        );
        Some(
            container(line)
                .width(Length::Fill)
                .padding(tokens.space.x2)
                .into(),
        )
    }

    /// The attach button: a round icon button that opens the attach menu above it. It has the
    /// accessible name and tooltip "Attach".
    fn attach_button(&self) -> Element<'_, Message> {
        let label = t!("w6-composer-attach");
        // The trigger's press is replaced by the menu's toggle; `Some` only sets its colour.
        let trigger = icon::round_icon_button(
            Icon::Attachment,
            IconButtonSize::Small,
            Some(Message::ToggleAttachMenu),
        );
        let menu = menu::menu_button(
            trigger,
            menu::Menu::new(self.attach_items()),
            self.attach_open,
            true,
            Message::AttachMenu,
        );
        tooltip::tooltip(accessible::labelled(menu, &label), &label, Position::Top)
    }

    /// The entries of the attach menu: "File", "Poll", "Location" and "Voice". "File" and "Voice"
    /// are enabled in the main timeline only, as files and voice messages cannot be sent in a
    /// thread. A pick closes the menu (the message does).
    fn attach_items(&self) -> Vec<menu::Item<Message>> {
        let action = |label: String, on_select: Option<Message>| menu::Item::Action {
            label,
            icon: None,
            on_select,
            destructive: false,
        };
        vec![
            action(
                t!("w6-composer-attach-file").to_string(),
                self.thread.is_none().then_some(Message::PickFiles),
            ),
            action(
                t!("w6-composer-attach-poll").to_string(),
                Some(Message::CreatePoll),
            ),
            action(
                t!("w6-composer-attach-location").to_string(),
                Some(Message::ShareLocation),
            ),
            action(
                t!("w6-composer-attach-voice").to_string(),
                self.thread.is_none().then_some(Message::RecordVoice),
            ),
        ]
    }

    /// Applies what the widget and the popup did since the last drain: the widget's outputs and
    /// the keys the popup takes, until neither produces anything new (an accepted completion
    /// changes the text, which is then read in turn).
    fn drain(&mut self) {
        loop {
            self.answer_autocomplete();
            let outs = self.editor.take_outbox();
            let keys = self.editor.take_autocomplete_keys();
            if outs.is_empty() && keys.is_empty() {
                break;
            }
            for out in outs {
                self.on_out(out);
            }
            for key in keys {
                self.autocomplete.update(autocomplete::Message::Key(key));
            }
        }
    }

    /// Brings the popup up to date with the composer: applies a chosen completion first (it
    /// changes the text), then reads the trigger under the caret and handles the queries it
    /// raises, and tells the widget which keys the popup takes now.
    fn answer_autocomplete(&mut self) {
        // A choice is the only output before `on_text`, so the text read below is the new one
        // and the completed token raises no query.
        for out in self.autocomplete.take_outbox() {
            self.popup_out(out);
        }
        let text = self.editor.text();
        let caret = self.editor.caret_byte();
        self.autocomplete.on_text(&text, caret);
        for out in self.autocomplete.take_outbox() {
            self.popup_out(out);
        }
        // In rich mode a slash command is not a command (the HTML goes out as it is): no popup.
        let command = self
            .autocomplete
            .trigger()
            .is_some_and(|trigger| trigger.kind == autocomplete::Kind::Command);
        if self.editor.is_rich() && command {
            self.autocomplete
                .update(autocomplete::Message::Key(autocomplete::Key::Dismiss));
        }
        self.editor.set_autocomplete(self.autocomplete.routing());
    }

    /// Handles one output of the popup: a query (commands are answered here, users and rooms
    /// asked of the app) or a chosen completion, applied to the composer.
    fn popup_out(&mut self, out: autocomplete::Out) {
        match out {
            autocomplete::Out::Query {
                kind: autocomplete::Kind::Command,
                query,
            } => {
                let items = suggest::commands(&query);
                self.autocomplete
                    .set_suggestions(autocomplete::Suggestions {
                        kind: autocomplete::Kind::Command,
                        query,
                        items,
                    });
            }
            autocomplete::Out::Query { kind, query } => {
                self.intents.push(Intent::Suggest { kind, query });
            }
            autocomplete::Out::Accepted { trigger, item } => {
                let start = trigger.range.start;
                let applied = autocomplete::apply_with(
                    &mut self.editor,
                    &trigger,
                    &item,
                    self.prefs.insert_trailing_colon,
                );
                if let (true, Some(user)) = (applied, item.mention.as_deref()) {
                    self.add_pill(start..start + item.text.len(), user, &item.text);
                }
                if let (true, Some(emoticon)) = (applied, &item.emoticon) {
                    self.record_emoticon(emoticon.clone());
                }
            }
        }
    }

    /// Marks `range` of the text as the pill of `user`, whose label is `label`. Nothing is marked
    /// when the text at `range` is not `label` (the composer changed it), or when the source is
    /// full: the label then stays plain text.
    fn add_pill(&mut self, range: Range<usize>, user: &str, label: &str) {
        if self.editor.text().get(range.clone()) != Some(label) {
            return;
        }
        let id = self.next_pill;
        self.next_pill = self.next_pill.wrapping_add(1);
        let mut decorations = self.editor.decorations(PILLS).to_vec();
        decorations.push(Decoration {
            id,
            range,
            severity: Severity::Info,
            stroke: Stroke::Chip,
            tooltip: None,
        });
        if self.editor.set_decorations(PILLS, decorations).is_ok() {
            self.pills.insert(
                id,
                Pill {
                    user: UserId::from(user),
                    label: label.to_owned(),
                },
            );
        }
    }

    /// The pills still whole in `text`: the byte range of each one and the pill, in text order.
    /// A pill counts only while its decoration exists and its range still reads its label.
    fn live_pills(&self, text: &str) -> Vec<(Range<usize>, Pill)> {
        let mut found: Vec<(Range<usize>, Pill)> = self
            .editor
            .decorations(PILLS)
            .iter()
            .filter_map(|decoration| {
                let pill = self.pills.get(&decoration.id)?;
                (text.get(decoration.range.clone()) == Some(pill.label.as_str()))
                    .then(|| (decoration.range.clone(), pill.clone()))
            })
            .collect();
        found.sort_by_key(|(range, _)| range.start);
        found
    }

    /// Forgets the pills: their decorations and the map.
    fn clear_pills(&mut self) {
        self.editor.clear_decorations(PILLS);
        self.pills.clear();
    }

    /// Sets the spell checker of the text (see [`crate::host::Host::spell_check`]), or `None` to
    /// underline nothing, then checks the text again.
    pub fn set_spell_checker(&mut self, checker: Option<Arc<SpellChecker>>) {
        self.spell = checker;
        self.recheck_spelling();
    }

    /// Sets the spell suggester of the misspelled words (see
    /// [`crate::host::Host::spell_suggest`]), or `None` to offer no replacement.
    pub fn set_spell_suggester(&mut self, suggester: Option<Arc<SpellSuggester>>) {
        self.spell_suggest = suggester;
    }

    /// Opens the spelling popover for the misspelled word `id` clicked at `anchor`: its replacements
    /// come from the suggester, asked once here. Nothing opens when no decoration has `id`, or
    /// when its range no longer reads as a word of the text.
    fn open_spelling(&mut self, id: u64, anchor: Rectangle) {
        let Some(mark) = self
            .editor
            .decorations(SPELLING)
            .iter()
            .find(|mark| mark.id == id)
        else {
            return;
        };
        let range = mark.range.clone();
        let text = self.editor.text();
        let Some(word) = text.get(range.clone()).map(str::to_owned) else {
            return;
        };
        let suggestions = match &self.spell_suggest {
            Some(suggest) => {
                let mut items = suggest(&word, SPELL_SUGGESTIONS);
                items.truncate(SPELL_SUGGESTIONS);
                items
            }
            None => Vec::new(),
        };
        self.external_popup = None;
        self.spelling_popup = Some(SpellingPopup {
            range,
            word,
            suggestions,
            anchor,
        });
    }

    /// Replaces the misspelled word of the open popover with its suggestion `index`, and keeps the
    /// caret after it. Nothing changes when the text at the range is no longer that word (the
    /// popover only closes). Either way the popover closes.
    fn pick_spelling(&mut self, index: usize) {
        let Some(popup) = self.spelling_popup.take() else {
            return;
        };
        let Some(suggestion) = popup.suggestions.get(index) else {
            return;
        };
        if self.editor.text().get(popup.range.clone()) != Some(popup.word.as_str()) {
            return;
        }
        // The change goes through `text_changed`, which checks the spelling and schedules the save.
        let _ = self.editor.replace_range(popup.range.clone(), suggestion);
    }

    /// The editor's box wrapped as the anchor of the spelling popover: the popover opens under the
    /// misspelled word while there is one. The box is always wrapped, so that its state survives
    /// the popover opening and closing. A right click on the box closes the popover.
    fn spelling_popover<'a>(&'a self, input: Element<'a, Message>) -> Element<'a, Message> {
        let (open_at, items) = match &self.spelling_popup {
            Some(popup) => {
                let anchor = popup.anchor;
                (
                    Some(Point::new(anchor.x, anchor.y + anchor.height)),
                    spelling_items(popup),
                )
            }
            None => (None, Vec::new()),
        };
        let state = ContextMenuState { open_at };
        menu::context_menu(
            input,
            menu::Menu::new(items),
            &state,
            |_| Message::SpellingClose,
            Message::SpellingClose,
        )
    }

    /// The text of the composer.
    pub fn text(&self) -> String {
        self.editor.text()
    }

    /// Turns the Clean URLs mod on or off: the links of the text sent lose their tracking
    /// parameters.
    pub fn set_clean_urls(&mut self, on: bool) {
        self.clean_urls = on;
    }

    /// Gives the compiled text replacement rules of the account (empty while the mod is off). They
    /// are applied to the text of the messages sent, before the Clean URLs mod.
    pub fn set_text_rules(&mut self, rules: Vec<extras::text_mods::CompiledRule>) {
        self.text_rules = rules;
    }

    /// Turns the Anonymise uploads mod on or off: the files sent get a random name and lose the
    /// metadata of their JPEG and PNG images (see [`extras::upload_mods::anonymise`]).
    pub fn set_anonymise_uploads(&mut self, on: bool) {
        self.anonymise_uploads = on;
    }

    /// Turns the native speller on or off. Off while another source of spelling marks the words, so
    /// that the two do not underline the same text twice. Turning it off clears its marks.
    pub fn set_native_spelling(&mut self, on: bool) {
        if self.native_spelling == on {
            return;
        }
        self.native_spelling = on;
        self.recheck_spelling();
    }

    /// Sets the decorations of an external source (the Autocorrect mod) on the text `text`, which
    /// the source checked. They are applied only while the text is still `text`: otherwise the
    /// source is cleared, and the source checks the text again. The decorations then follow the
    /// edits of the text like the others.
    pub fn set_external_decorations(
        &mut self,
        source: &'static str,
        text: &str,
        items: Vec<Decoration>,
    ) {
        if self.editor.text() != text {
            self.editor.clear_decorations(source);
            return;
        }
        if let Err(err) = self.editor.set_decorations(source, items) {
            tracing::debug!(%err, "cannot mark the external decorations");
            self.editor.clear_decorations(source);
        }
    }

    /// Opens the popover of an external source at `anchor`, the rectangle of the decorated text,
    /// with its `items`. The spelling popover closes. Nothing opens without items.
    pub fn open_external_popover(&mut self, anchor: Rectangle, items: Vec<menu::Item<Message>>) {
        self.spelling_popup = None;
        self.external_popup = (!items.is_empty()).then_some(ExternalPopup { anchor, items });
    }

    /// The editor's box wrapped as the anchor of the external popover, while one is open. Without
    /// one the box is returned as it is, so the widget tree is the one of a composer without the
    /// mod.
    fn external_popover<'a>(&'a self, input: Element<'a, Message>) -> Element<'a, Message> {
        let Some(popup) = &self.external_popup else {
            return input;
        };
        let anchor = popup.anchor;
        let state = ContextMenuState {
            open_at: Some(Point::new(anchor.x, anchor.y + anchor.height)),
        };
        menu::context_menu(
            input,
            menu::Menu::new(popup.items.clone()),
            &state,
            |_| Message::ExternalClose,
            Message::ExternalClose,
        )
    }

    /// The number of changes of the text. Every edit, draft load, switch, send, cancel and
    /// replacement bumps it, so a caller that keeps the number it last read knows whether the text
    /// may have changed without reading it.
    pub fn text_revision(&self) -> u64 {
        self.text_revision
    }

    /// The decorations the composer holds for a source.
    pub fn decorations(&self, source: &str) -> &[Decoration] {
        self.editor.decorations(source)
    }

    /// Whether the popover of an external source (the Autocorrect mod's matches) is open.
    pub fn external_popover_open(&self) -> bool {
        self.external_popup.is_some()
    }

    /// Records a replacement of the whole text (a switch, a draft load, an edit, a send, a cancel):
    /// bumps the revision, and clears the marks of the Autocorrect mod, which were for the text
    /// replaced. The mod checks the new text (see [`State::text_revision`]).
    fn text_replaced(&mut self) {
        self.text_revision = self.text_revision.wrapping_add(1);
        self.editor.clear_decorations(extras::autocorrect::SOURCE);
    }

    /// The byte ranges underlined as misspelled, in the order they were set. For tests.
    #[cfg(test)]
    pub fn spelled_ranges(&self) -> Vec<Range<usize>> {
        self.editor
            .decorations(SPELLING)
            .iter()
            .map(|mark| mark.range.clone())
            .collect()
    }

    /// Replaces the text without checking it, as a draft load or an edit does. For tests.
    #[cfg(test)]
    pub fn set_text_unchecked(&mut self, text: &str) {
        self.editor.set_text(text);
    }

    /// Enables the editor without a room, which the view does once a room is open. For tests.
    #[cfg(test)]
    pub fn enable_for_test(&mut self) {
        self.editor.set_enabled(true);
    }

    /// Underlines the misspelled words of the text in [`SPELLING`]. A word under a mention pill is
    /// left alone. Without a checker the source is cleared. The source holds at most
    /// [`MAX_DECORATIONS`]: the first words beyond that stay plain. The spelling popover closes
    /// too: it holds a range of the text, and every change of the text comes here. The external
    /// popover closes as well, for the same reason. Nothing is underlined while the native speller
    /// is off (see [`State::set_native_spelling`]).
    pub fn recheck_spelling(&mut self) {
        self.spelling_popup = None;
        self.external_popup = None;
        let Some(checker) = self.spell.clone().filter(|_| self.native_spelling) else {
            self.editor.clear_decorations(SPELLING);
            return;
        };
        let text = self.editor.text();
        let pills: Vec<Range<usize>> = self
            .editor
            .decorations(PILLS)
            .iter()
            .map(|pill| pill.range.clone())
            .collect();
        let items: Vec<Decoration> = (*checker)(&text)
            .into_iter()
            .filter(|word| {
                !pills
                    .iter()
                    .any(|pill| word.start < pill.end && pill.start < word.end)
            })
            .take(MAX_DECORATIONS)
            .enumerate()
            .map(|(index, range)| Decoration {
                id: index as u64,
                range,
                severity: Severity::Error,
                stroke: Stroke::Squiggly,
                tooltip: None,
            })
            .collect();
        if let Err(err) = self.editor.set_decorations(SPELLING, items) {
            tracing::debug!(%err, "cannot mark the misspelled words");
            self.editor.clear_decorations(SPELLING);
        }
    }

    /// The emoji button as the anchor of the emoji picker: the picker opens as a popover of the
    /// button, at its right edge (above it, as the composer is at the bottom of the window). The
    /// picker is shown only when `shown` is set (not while recording).
    fn emoji_popover<'a>(
        &'a self,
        button: Element<'a, app::Message>,
        shown: bool,
    ) -> Element<'a, app::Message> {
        let picker = self.picker.as_ref().filter(|_| shown);
        let images = |mxc: &str| self.emoji.image(mxc);
        let content: Element<'a, app::Message> = match picker {
            Some(picker) => emoji_picker::view(picker, &images)
                .map(Message::Picker)
                .map(app::Message::Composer),
            None => Space::new().into(),
        };
        menu::popover_end(
            button,
            content,
            picker.is_some(),
            app::Message::Composer(Message::PickerClose),
        )
    }

    /// Opens the emoji picker, as a popover of the emoji button, with the saved recents and tone,
    /// or closes it. Nothing opens while no room is open.
    fn toggle_picker(&mut self) -> Task<Message> {
        if self.picker.take().is_some() {
            return self.focus_editor();
        }
        if self.room.is_none() {
            return Task::none();
        }
        self.attach_open = false;
        let mut picker =
            emoji_picker::State::with_field_id(&self.recent, self.picker_field.clone());
        let _ = picker.update(emoji_picker::Message::Tone(self.tone));
        picker.set_packs(self.packs.clone());
        self.request_packs();
        let focus = picker.focus().map(Message::Picker);
        self.picker = Some(picker);
        focus
    }

    /// Opens the attach menu above the composer, or closes it when it is open. Opening it closes
    /// the emoji picker. Nothing opens while no room is open or where the button is not shown.
    fn toggle_attach_menu(&mut self) -> Task<Message> {
        if self.attach_open {
            self.attach_open = false;
            return self.focus_editor();
        }
        if self.room.is_none() || !self.can_attach() {
            return Task::none();
        }
        self.picker = None;
        self.attach_open = true;
        Task::none()
    }

    /// Applies a message of the open picker. A pick inserts the glyph at the caret and closes the
    /// picker; the recents and a tone change are saved.
    fn picker_update(&mut self, message: emoji_picker::Message) -> Task<Message> {
        let Some(mut picker) = self.picker.take() else {
            // The popover and the picker both hear Escape: when the popover's close came first,
            // the picker is already closed and the focus still returns to the editor.
            return if matches!(message, emoji_picker::Message::Escape) {
                self.focus_editor()
            } else {
                Task::none()
            };
        };
        let tone_chosen = matches!(message, emoji_picker::Message::Tone(_));
        let mut task = picker.update(message).map(Message::Picker);
        let mut closed = false;
        for out in picker.take_outbox() {
            match out {
                emoji_picker::Out::Picked(glyph) => {
                    self.insert_at_caret(&glyph);
                    // The stored recents may have changed while the picker was open: push onto
                    // them, not onto the picker's copy.
                    emoji_picker::recent::push(&mut self.recent, &glyph);
                    let value = serde_json::json!(self.recent);
                    self.save(RECENT_KEY, value);
                    closed = true;
                }
                // A custom emoji goes in as its `:shortcode:`, and is recorded for the send. It is
                // not added to the recents, which keep glyphs.
                emoji_picker::Out::PickedCustom(emoticon) => {
                    self.insert_at_caret(&format!(":{}:", emoticon.shortcode));
                    self.record_emoticon(emoticon);
                    closed = true;
                }
                emoji_picker::Out::Closed => closed = true,
            }
        }
        if tone_chosen {
            self.tone = picker.tone();
            let value = serde_json::json!(self.tone);
            self.save(TONE_KEY, value);
        }
        if closed {
            task = Task::batch([task, self.focus_editor()]);
        } else {
            self.picker = Some(picker);
        }
        task
    }

    /// Inserts `glyph` at the caret of the composer.
    fn insert_at_caret(&mut self, glyph: &str) {
        let caret = self.editor.caret_byte();
        let _ = self.editor.replace_range(caret..caret, glyph);
    }

    /// Applies a saved value of a device setting: the recents or the tone. Other keys, and values
    /// of the wrong type (a recents value that is not a list, a tone out of range), are ignored:
    /// the saved ones stay. An open picker keeps the recents it was opened with; the next pick
    /// goes onto `self.recent`.
    fn restore_setting(&mut self, key: &str, value: &serde_json::Value) {
        match key {
            RECENT_KEY => {
                let Some(items) = value.as_array() else {
                    return;
                };
                let stored: Vec<String> = items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_owned))
                    .collect();
                self.recent = emoji_picker::recent::load(&stored);
            }
            TONE_KEY => {
                let tone = value
                    .as_u64()
                    .and_then(|tone| u8::try_from(tone).ok())
                    .filter(|tone| *tone <= emoji_picker::data::TONES);
                if let Some(tone) = tone {
                    self.tone = tone;
                }
            }
            _ => {}
        }
    }

    /// Saves a device setting.
    fn save(&mut self, key: &str, value: serde_json::Value) {
        self.outbox.push(Command::Settings(SettingsCmd::Set {
            request: RequestId::next(),
            key: key.to_owned(),
            level: SettingLevel::Device,
            value,
        }));
    }

    /// Handles one output of the widget: a send, a typing change, or a request to the app.
    fn on_out(&mut self, out: Out) {
        match out {
            Out::Submit {
                text,
                format,
                attachments,
            } => self.submit(text, format, attachments),
            Out::EditLast => self.intents.push(Intent::EditLast),
            Out::PasteRequested => self.intents.push(Intent::ReadClipboard),
            Out::AttachmentRejected(err) => self.intents.push(Intent::Notify(err.user_message())),
            Out::TextChanged => self.text_changed(),
            Out::DecorationClicked { source, id, anchor } if source == SPELLING => {
                self.open_spelling(id, anchor);
            }
            Out::DecorationClicked { source, id, anchor } => {
                self.intents
                    .push(Intent::DecorationClicked { source, id, anchor });
            }
        }
    }

    /// Sends the message of the composer to the open room (or its thread), as the mode says,
    /// then the attachments, then resets the composer. Nothing is sent without a room.
    fn submit(&mut self, text: String, format: TextFormat, attachments: Vec<Attachment>) {
        let Some(room) = self.room.clone() else {
            return;
        };
        // A line starting with `/` is a command, except in an edit (its text is sent as typed) or
        // when the user sends an unknown command as a message.
        let parsed = match self.mode {
            Mode::Edit { .. } => None,
            _ if self.send_unparsed => None,
            // Rich text is HTML from the model: what it says is sent, never a command.
            _ if format == TextFormat::Html => None,
            _ => commands::parse(&text, &room, format),
        };
        let mut body = text;
        let mut format = format;
        let mut kind = TextKind::Text;
        match parsed {
            None => {}
            Some(Slash::Send {
                body: sent,
                format: sent_format,
                kind: sent_kind,
            }) => {
                body = sent;
                format = sent_format;
                kind = sent_kind;
            }
            // A command runs; the attachments go out as usual, the text is not a message.
            Some(Slash::Run(command)) => {
                self.outbox.push(command);
                body.clear();
            }
            // The app opens the help or the developer tools dialog, asks for the room picture or
            // sets its `mxc://` URL; the text is not a message.
            Some(Slash::Help) => {
                self.intents.push(Intent::ShowHelp);
                body.clear();
            }
            Some(Slash::Devtools) => {
                self.intents.push(Intent::ShowDevtools(room.clone()));
                body.clear();
            }
            Some(Slash::PickRoomAvatar) => {
                self.intents.push(Intent::PickRoomAvatar(room.clone()));
                body.clear();
            }
            Some(Slash::SetRoomAvatarUrl(url)) => {
                self.intents.push(Intent::SetRoomAvatarUrl {
                    room: room.clone(),
                    url,
                });
                body.clear();
            }
            Some(Slash::Invite { user, reason }) => {
                self.intents.push(Intent::Invite {
                    room: room.clone(),
                    user,
                    reason,
                });
                body.clear();
            }
            // Refused: the text and the attachments stay in the composer.
            Some(Slash::Unknown(name)) => {
                self.command_error = Some(CommandError::Unknown(name));
                return;
            }
            Some(Slash::Invalid { usage }) => {
                self.command_error = Some(CommandError::Invalid(usage));
                return;
            }
        }
        // The rules and the URL cleaning follow the format the user typed in, not the markup of the
        // mention pills: they run on the text pieces, before the links are made, so no link is ever
        // rewritten. An edit gets no rule, only the URL cleaning.
        let had_text = !body.is_empty();
        let plain = matches!(kind, TextKind::Text) && format != TextFormat::Html;
        let rules: &[extras::text_mods::CompiledRule] =
            if plain && !matches!(self.mode, Mode::Edit { .. }) {
                &self.text_rules
            } else {
                &[]
            };
        let clean = plain && self.clean_urls;
        if plain {
            let rewrite = |piece: &str| extras::text_mods::outgoing(piece, rules, clean);
            let mut linked = self.link_pills(&body, format, kind, &rewrite);
            // The pieces together stay under the cap: past it, the rules are not applied.
            if linked
                .as_ref()
                .is_some_and(|(text, _)| text.len() > extras::text_mods::MAX_OUTPUT_BYTES)
            {
                let clean_only = |piece: &str| extras::text_mods::outgoing(piece, &[], clean);
                linked = self.link_pills(&body, format, kind, &clean_only);
            }
            match linked {
                Some((linked, linked_format)) => {
                    body = linked;
                    format = linked_format;
                }
                None => body = rewrite(&body),
            }
        }
        // Rules that leave nothing to send keep the text in the editor, as a refused command does.
        if had_text && body.is_empty() && attachments.is_empty() {
            self.command_error = Some(CommandError::RulesLeftNothing);
            return;
        }
        // A reply with no text sends its reply with the first file, so the files answer it.
        let reply_to = match &self.mode {
            Mode::Reply { event, .. } if body.is_empty() => Some(event.clone()),
            _ => None,
        };
        let sends = !body.is_empty() || !attachments.is_empty();
        if !body.is_empty() {
            let emoticons = self.emoticons_in(&body);
            let command = self.message(room.clone(), body, format, kind, emoticons);
            self.outbox.push(Command::Timeline(command));
        }
        if !attachments.is_empty() {
            if self.thread.is_some() {
                self.intents
                    .push(Intent::Notify(t!("w6-composer-thread-no-files")));
            } else {
                self.send_attachments(&room, attachments, reply_to);
            }
        }
        if sends && self.thread.is_none() && self.prefs.scroll_to_bottom_on_send {
            self.intents.push(Intent::Sent);
        }
        // The message replaces the draft it was written in. An edit never had one.
        if !matches!(self.mode, Mode::Edit { .. }) {
            self.outbox.push(Command::Timeline(TimelineCmd::SaveDraft {
                room,
                thread: self.thread.clone(),
                draft: None,
            }));
        }
        // A save still scheduled for the text just sent must not write it back.
        self.invalidate_draft_ticks();
        self.editor.clear();
        self.text_replaced();
        self.clear_pills();
        self.recheck_spelling();
        self.emoticons.clear();
        self.mode = Mode::Normal;
        self.attach_open = false;
        self.command_error = None;
        self.stop_typing();
    }

    /// The body and the format of a message whose mention pills become links, or `None` when the
    /// message is sent as typed. Only a plain text send links: not a command, not an edit, and
    /// only in Markdown or plain format. A Markdown message gets Markdown links; a plain one is
    /// sent as HTML. `body` is the text sent, the end of the editor text without its prefix.
    /// Rich text (HTML) is sent as it is. Each text piece between the pills goes through `rewrite`,
    /// before it is escaped; the links themselves are never passed to it.
    fn link_pills(
        &self,
        body: &str,
        format: TextFormat,
        kind: TextKind,
        rewrite: &dyn Fn(&str) -> String,
    ) -> Option<(String, TextFormat)> {
        if body.is_empty()
            || !matches!(kind, TextKind::Text)
            || matches!(self.mode, Mode::Edit { .. })
            || format == TextFormat::Html
        {
            return None;
        }
        let full = self.editor.text();
        let body_end = full.trim_end().len();
        let body_start = body_end.checked_sub(body.len())?;
        if full.get(body_start..body_end) != Some(body) {
            return None;
        }
        let pills: Vec<(Range<usize>, Pill)> = self
            .live_pills(&full)
            .into_iter()
            .filter(|(range, _)| range.start >= body_start && range.end <= body_end)
            .map(|(range, pill)| (range.start - body_start..range.end - body_start, pill))
            .collect();
        if pills.is_empty() {
            return None;
        }
        let markdown = match format {
            TextFormat::Markdown => true,
            TextFormat::Plain => false,
            _ => return None,
        };
        let mut linked = String::new();
        let mut at = 0;
        for (range, pill) in &pills {
            if range.start < at {
                continue;
            }
            let before = body.get(at..range.start)?;
            let link = if markdown {
                format!(
                    "[{}](https://matrix.to/#/{})",
                    markdown_label(&pill.label),
                    pill.user.as_str()
                )
            } else {
                format!(
                    "<a href=\"https://matrix.to/#/{}\">{}</a>",
                    html_escape(pill.user.as_str()),
                    html_escape(&pill.label)
                )
            };
            if markdown {
                linked.push_str(&rewrite(before));
            } else {
                linked.push_str(&html_text(&rewrite(before)));
            }
            linked.push_str(&link);
            at = range.end;
        }
        let tail = body.get(at..)?;
        if markdown {
            linked.push_str(&rewrite(tail));
            Some((linked, TextFormat::Markdown))
        } else {
            linked.push_str(&html_text(&rewrite(tail)));
            Some((linked, TextFormat::Html))
        }
    }

    /// Queues one `SendAttachment` per file, in order. Only the first one answers `in_reply_to`.
    /// The commands are not logged: their `Debug` prints the bytes.
    fn send_attachments(
        &mut self,
        room: &RoomId,
        attachments: Vec<Attachment>,
        mut in_reply_to: Option<EventId>,
    ) {
        for attachment in attachments {
            let Attachment { name, mime, data } = attachment;
            let bytes = Arc::try_unwrap(data).unwrap_or_else(|arc| (*arc).clone());
            let request = RequestId::next();
            self.attachment_requests.insert(request, name.clone());
            // The error notice names the file as the user picked it, so only the sent name changes.
            let (sent_name, bytes) = if self.anonymise_uploads {
                extras::upload_mods::anonymise(&name, &mime, bytes)
            } else {
                (name, bytes)
            };
            self.outbox
                .push(Command::Timeline(TimelineCmd::SendAttachment {
                    request,
                    room: room.clone(),
                    name: sent_name,
                    mime,
                    bytes,
                    caption: None,
                    in_reply_to: in_reply_to.take(),
                }));
        }
    }

    /// The command that sends `body` in the current mode: an edit, a reply, or a new text. In a
    /// thread, a reply or a new text goes into the thread. An edit has no kind: its text is sent
    /// as typed.
    fn message(
        &self,
        room: RoomId,
        body: String,
        format: TextFormat,
        kind: TextKind,
        emoticons: Vec<Emoticon>,
    ) -> TimelineCmd {
        let request = RequestId::next();
        match (&self.mode, &self.thread) {
            (Mode::Edit { key }, _) => TimelineCmd::Edit {
                request,
                room,
                key: key.clone(),
                body,
                format,
            },
            (Mode::Reply { event, .. }, Some(root)) => TimelineCmd::SendThreadText {
                request,
                room,
                root: root.clone(),
                body,
                format,
                kind,
                in_reply_to: Some(event.clone()),
                emoticons,
            },
            (Mode::Reply { event, .. }, None) => TimelineCmd::Reply {
                request,
                room,
                to: event.clone(),
                body,
                format,
                kind,
            },
            (Mode::Normal, Some(root)) => TimelineCmd::SendThreadText {
                request,
                room,
                root: root.clone(),
                body,
                format,
                kind,
                in_reply_to: None,
                emoticons,
            },
            (Mode::Normal, None) => TimelineCmd::SendText {
                request,
                room,
                body,
                format,
                kind,
                emoticons,
            },
        }
    }

    /// Tells the room the user is typing on each change of a non-empty text (the core keeps
    /// one notice alive and ignores the repeats), and that they stopped when it empties. Nothing
    /// is sent for typing while the typing notifications are off.
    fn text_changed(&mut self) {
        self.text_revision = self.text_revision.wrapping_add(1);
        self.command_error = None;
        self.recheck_spelling();
        if self.room.is_none() {
            return;
        }
        // The draft is saved once the text stops changing (see [`State::schedule_draft`]).
        self.text_edited = true;
        if self.editor.is_empty() {
            self.stop_typing();
        } else if self.prefs.send_typing_notifications {
            self.typing = true;
            self.push_typing(true);
        }
    }

    /// Tells the room the user stopped typing, if it was told they started.
    fn stop_typing(&mut self) {
        if std::mem::take(&mut self.typing) {
            self.push_typing(false);
        }
    }

    fn push_typing(&mut self, typing: bool) {
        if let Some(room) = self.room.clone() {
            self.outbox
                .push(Command::Timeline(TimelineCmd::SetTyping { room, typing }));
        }
    }

    /// Leaves the reply or the edit, for Escape: the editor gets the focus back, since the key
    /// press took it. `None` when the composer writes a new message, or while one of its popovers
    /// is open (Escape closes that first).
    pub fn leave_mode(&mut self) -> Option<Task<Message>> {
        let popover = self.picker.is_some()
            || self.autocomplete.is_open()
            || self.spelling_popup.is_some()
            || self.external_popup.is_some();
        if popover || matches!(self.mode, Mode::Normal) {
            return None;
        }
        self.cancel_mode();
        Some(self.focus_editor())
    }

    /// Leaves the reply or the edit. An edit also drops its text: the draft was the edit.
    fn cancel_mode(&mut self) {
        let editing = matches!(self.mode, Mode::Edit { .. });
        self.mode = Mode::Normal;
        self.command_error = None;
        if editing {
            self.clear_pills();
            self.editor.set_text("");
            self.text_replaced();
            self.recheck_spelling();
            self.stop_typing();
        }
        self.settle_format();
    }
}

/// The label of a Markdown link: the characters Markdown reads as markup (`\`, brackets, emphasis,
/// code and strikethrough marks) are escaped, so that the link text is the label.
fn markdown_label(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    for c in label.chars() {
        if matches!(c, '\\' | '[' | ']' | '*' | '_' | '`' | '~') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// `text` with the characters HTML would read as markup escaped.
fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Plain `text` as HTML: escaped, with each newline as `<br>`.
fn html_text(text: &str) -> String {
    html_escape(text).replace('\n', "<br>")
}

/// The format bar (F14b): one labelled icon button per format, above the editor. Disabled
/// buttons when the composer takes no input.
fn format_bar<'a>(enabled: bool) -> Element<'a, app::Message> {
    let tokens = theme::active();
    let formats = [
        (
            Icon::Bold,
            FormatAction::Bold,
            t!("w11-composer-format-bold"),
        ),
        (
            Icon::Italics,
            FormatAction::Italics,
            t!("w11-composer-format-italics"),
        ),
        (
            Icon::Strikethrough,
            FormatAction::Strikethrough,
            t!("w11-composer-format-strikethrough"),
        ),
        (
            Icon::InlineCode,
            FormatAction::Code,
            t!("w11-composer-format-inline-code"),
        ),
        (
            Icon::Quote,
            FormatAction::Quote,
            t!("w11-composer-format-quote"),
        ),
        (
            Icon::Link,
            FormatAction::Link,
            t!("w11-composer-format-insert-link"),
        ),
    ];
    let buttons = formats.into_iter().map(|(icon, action, label)| {
        icon::icon_button_labelled(
            icon,
            ICON_SIZE,
            enabled.then_some(app::Message::Composer(Message::Format(action))),
            &label,
        )
    });
    Row::with_children(buttons)
        .spacing(tokens.space.x1)
        .align_y(Alignment::Center)
        .into()
}

/// What a rich text toolbar button shows: an icon of the set, or a short text where the set has no
/// icon for the action.
#[derive(Debug, Clone)]
enum RichGlyph {
    Icon(Icon),
    Text(&'static str),
}

/// A button of the rich text toolbar, 28 px square like the round icon buttons. `active` draws it
/// as on: the selection is in its format, or rich mode is on. `press` is `None` when it is
/// disabled.
fn rich_button<'a>(
    glyph: RichGlyph,
    active: bool,
    press: Option<app::Message>,
    label: &str,
) -> Element<'a, app::Message> {
    let tokens = theme::active();
    let colours = &tokens.colors;
    let enabled = press.is_some();
    let colour = if enabled {
        colours.icon_primary
    } else {
        colours.icon_disabled
    };
    let content: Element<'a, app::Message> = match glyph {
        RichGlyph::Icon(icon) => icon::icon(icon, ICON_SIZE, colour),
        RichGlyph::Text(glyph_text) => text(glyph_text)
            .size(tokens.font.size_body_sm)
            .color(colour)
            .into(),
    };
    let hovered = colours.bg_action_tertiary_hovered;
    let selected = colours.bg_action_tertiary_selected;
    let radius = tokens.radius.full;
    let side = IconButtonSize::Small.side();
    let trigger = iced_button(container(content).center(Length::Fill))
        .width(side)
        .height(side)
        .padding(0)
        .on_press_maybe(press)
        .style(move |_: &iced::Theme, status| {
            let background = match status {
                iced_button::Status::Hovered if enabled => Some(Background::Color(hovered)),
                _ if active => Some(Background::Color(selected)),
                _ => None,
            };
            iced_button::Style {
                background,
                text_color: colour,
                border: Border {
                    radius: radius.into(),
                    ..Border::default()
                },
                ..iced_button::Style::default()
            }
        });
    tooltip::tooltip(
        accessible::labelled(trigger, label),
        label,
        Position::Bottom,
    )
}

/// The rich text format bar (F66b): one button per action of the rich model, above the editor.
/// A button is active when the selection is in its format, disabled when the action cannot apply.
fn rich_format_bar<'a>(states: ActionStates, enabled: bool) -> Element<'a, app::Message> {
    let tokens = theme::active();
    let press = |state: ActionState, action: RichAction| {
        (enabled && state != ActionState::Disabled)
            .then(|| app::Message::Composer(Message::RichFormat(action)))
    };
    // Remove links has no state of its own in the model: it always applies (it does nothing
    // without a link).
    let actions = [
        (
            RichGlyph::Icon(Icon::Bold),
            states.bold,
            RichAction::Bold,
            t!("w11-composer-format-bold"),
        ),
        (
            RichGlyph::Icon(Icon::Italics),
            states.italic,
            RichAction::Italic,
            t!("w11-composer-format-italics"),
        ),
        (
            RichGlyph::Icon(Icon::Strikethrough),
            states.strike_through,
            RichAction::Strike,
            t!("w11-composer-format-strikethrough"),
        ),
        (
            RichGlyph::Text("U"),
            states.underline,
            RichAction::Underline,
            t!("w11-composer-format-underline"),
        ),
        (
            RichGlyph::Icon(Icon::InlineCode),
            states.inline_code,
            RichAction::InlineCode,
            t!("w11-composer-format-inline-code"),
        ),
        (
            RichGlyph::Icon(Icon::Quote),
            states.quote,
            RichAction::Quote,
            t!("w11-composer-format-quote"),
        ),
        (
            RichGlyph::Text("{ }"),
            states.code_block,
            RichAction::CodeBlock,
            t!("w11-composer-format-code-block"),
        ),
        (
            RichGlyph::Text("1."),
            states.ordered_list,
            RichAction::OrderedList,
            t!("w11-composer-format-ordered-list"),
        ),
        (
            RichGlyph::Text("•"),
            states.unordered_list,
            RichAction::UnorderedList,
            t!("w11-composer-format-unordered-list"),
        ),
        (
            RichGlyph::Text("→"),
            states.indent,
            RichAction::Indent,
            t!("w11-composer-format-indent"),
        ),
        (
            RichGlyph::Text("←"),
            states.unindent,
            RichAction::Unindent,
            t!("w11-composer-format-unindent"),
        ),
        (
            RichGlyph::Icon(Icon::Link),
            ActionState::Enabled,
            RichAction::RemoveLinks,
            t!("w11-composer-format-remove-links"),
        ),
    ];
    let buttons = actions.into_iter().map(|(glyph, state, action, label)| {
        rich_button(
            glyph,
            state == ActionState::Reversed,
            press(state, action),
            &label,
        )
    });
    Row::with_children(buttons)
        .spacing(tokens.space.x1)
        .align_y(Alignment::Center)
        .into()
}

/// The rows of the spelling popover: one button per replacement, or a line saying there is none.
fn spelling_items(popup: &SpellingPopup) -> Vec<menu::Item<Message>> {
    if popup.suggestions.is_empty() {
        return vec![menu::Item::Header(t!("w11-spell-no-suggestions"))];
    }
    popup
        .suggestions
        .iter()
        .enumerate()
        .map(|(index, suggestion)| menu::Item::Action {
            label: suggestion.clone(),
            icon: None,
            on_select: Some(Message::SpellingPick(index)),
            destructive: false,
        })
        .collect()
}

/// The composer box: one rounded frame, with the field and its buttons inside it, inset from the
/// edges of the pane by the space margin. The frame has no fill of its own: the pane behind it
/// already has one, and a second fill would double a translucent one (glass themes).
fn composer_box<'a>(contents: Element<'a, app::Message>) -> Element<'a, app::Message> {
    let tokens = theme::active();
    let edge = tokens.colors.border_interactive_secondary;
    let radius = tokens.radius.lg;
    let framed = container(contents)
        .width(Length::Fill)
        .padding(Padding {
            top: 0.0,
            right: tokens.space.x1,
            bottom: 0.0,
            left: 0.0,
        })
        .style(move |_| container::Style {
            background: None,
            border: Border {
                color: edge,
                width: BOX_BORDER,
                radius: radius.into(),
            },
            ..container::Style::default()
        });
    container(framed)
        .width(Length::Fill)
        .padding(Padding {
            top: 0.0,
            right: tokens.space.x2,
            bottom: tokens.space.x2,
            left: tokens.space.x2,
        })
        .into()
}

/// The first line of `body`, cut to [`EXCERPT_CHARS`] characters with an ellipsis.
fn excerpt(body: &str) -> String {
    let line = body.trim().lines().next().unwrap_or("");
    if line.chars().count() <= EXCERPT_CHARS {
        line.to_owned()
    } else {
        let cut: String = line.chars().take(EXCERPT_CHARS).collect();
        format!("{cut}…")
    }
}

#[cfg(test)]
mod tests {
    use iced::widget::text_editor::{Action, Edit, Motion};
    use lattice_core::api::Area;
    use lattice_core::api::rooms::{MemberState, RoomsCmd};
    use lattice_core::api::timeline::MessageContent;
    use lattice_core::api::{MediaCmd, UserId};

    use super::*;

    fn room() -> RoomId {
        RoomId::from("!room:example.org")
    }

    /// A composer open on the room.
    fn open() -> State {
        let mut state = State::default();
        state.set_room(Some(room()));
        // The load of the room's draft is not what the tests below look at.
        let _ = state.take_outbox();
        state
    }

    /// A text message `id` from `sender`, editable and replyable when `own`.
    fn event(id: &str, sender: &str, body: &str, own: bool) -> EventItem {
        EventItem {
            key: EventKey::Remote(EventId::from(id)),
            sender: UserId::from(sender),
            sender_name: Some(sender.trim_start_matches('@').to_owned()),
            sender_avatar: None,
            timestamp_ms: 0,
            is_own: own,
            content: TimelineContent::Message(MessageContent {
                body: body.to_owned(),
                formatted_html: None,
                kind: MessageKind::Text,
            }),
            reactions: Vec::new(),
            read_by: Vec::new(),
            send_state: None,
            edited: false,
            in_reply_to: None,
            thread_root: None,
            thread_summary: None,
            shield: None,
            can_edit: own,
            can_reply: true,
            redaction_pending: false,
        }
    }

    /// An own message with a formatted body, as the timeline gives it.
    fn formatted(id: &str, body: &str, html: &str) -> EventItem {
        let mut item = event(id, "@em:example.org", body, true);
        if let TimelineContent::Message(content) = &mut item.content {
            content.formatted_html = Some(html.to_owned());
        }
        item
    }

    /// Types `text` one character at a time, as the keyboard does.
    fn type_text(state: &mut State, text: &str) {
        for c in text.chars() {
            let _ = state.update(Message::Editor(editor::Message::Edit(Action::Edit(
                Edit::Insert(c),
            ))));
        }
    }

    fn send(state: &mut State) {
        let _ = state.update(Message::Send);
    }

    /// The intents taken, without the [`Intent::Sent`] of a send (the scroll to bottom on send
    /// is on by default): the tests below look at the other intents.
    fn other_intents(state: &mut State) -> Vec<Intent> {
        state
            .take_intents()
            .into_iter()
            .filter(|intent| !matches!(intent, Intent::Sent))
            .collect()
    }

    /// The timeline commands in the outbox, typing notices included.
    fn timeline(state: &mut State) -> Vec<TimelineCmd> {
        state
            .take_outbox()
            .into_iter()
            .filter_map(|cmd| match cmd {
                Command::Timeline(cmd) => Some(cmd),
                _ => None,
            })
            .collect()
    }

    /// The timeline commands in the outbox, without the typing notices, the drafts and the
    /// listings of the image packs.
    fn messages(state: &mut State) -> Vec<TimelineCmd> {
        timeline(state)
            .into_iter()
            .filter(|cmd| {
                !matches!(
                    cmd,
                    TimelineCmd::SetTyping { .. }
                        | TimelineCmd::SaveDraft { .. }
                        | TimelineCmd::LoadDraft { .. }
                        | TimelineCmd::GetImagePacks { .. }
                )
            })
            .collect()
    }

    #[test]
    fn submit_sends_text_to_open_room() {
        let mut state = open();
        type_text(&mut state, "hello");
        send(&mut state);
        let cmds = messages(&mut state);
        let [
            TimelineCmd::SendText {
                room: sent_to,
                body,
                format,
                kind,
                ..
            },
        ] = cmds.as_slice()
        else {
            panic!("one text expected: {cmds:?}");
        };
        assert_eq!(sent_to, &room());
        assert_eq!(body, "hello");
        assert_eq!(*format, TextFormat::Markdown);
        assert_eq!(*kind, TextKind::Text);
        assert!(state.editor.is_empty());
    }

    #[test]
    fn submit_cleans_urls_only_when_the_mod_is_on() {
        let sent = |on: bool| {
            let mut state = open();
            state.set_clean_urls(on);
            type_text(&mut state, "see https://example.com/a?utm_source=x&id=1");
            send(&mut state);
            match messages(&mut state).as_slice() {
                [TimelineCmd::SendText { body, .. }] => body.clone(),
                other => panic!("one text expected: {other:?}"),
            }
        };
        assert_eq!(sent(true), "see https://example.com/a?id=1");
        assert_eq!(sent(false), "see https://example.com/a?utm_source=x&id=1");
    }

    /// A plain rule of the Text replace mod, compiled as the app gives it to the composer.
    fn text_rule(pattern: &str, replacement: &str) -> Vec<extras::text_mods::CompiledRule> {
        let rule = lattice_core::api::extras::TextRule {
            id: 1,
            pattern: lattice_core::api::extras::RuleText(pattern.to_owned()),
            replacement: lattice_core::api::extras::RuleText(replacement.to_owned()),
            regex: false,
            enabled: true,
        };
        let (compiled, failures) = extras::text_mods::compile(&[rule]);
        assert!(failures.is_empty(), "{failures:?}");
        compiled
    }

    #[test]
    fn submit_applies_text_rules_before_cleaning_urls() {
        // The rule makes the tracking parameter appear: it is cleaned only if the rules ran first.
        let mut state = open();
        state.set_clean_urls(true);
        state.set_text_rules(text_rule("ref=", "utm_source="));
        type_text(&mut state, "see https://example.com/a?ref=x");
        send(&mut state);
        match messages(&mut state).as_slice() {
            [TimelineCmd::SendText { body, .. }] => assert_eq!(body, "see https://example.com/a"),
            other => panic!("one text expected: {other:?}"),
        }
    }

    #[test]
    fn no_rules_means_the_text_is_sent_as_typed() {
        // The composer applies only the rules it is given. The feature gate is the Text replace
        // mod's: it gives no rule while the feature is off (see its `compiled`).
        let mut state = open();
        state.set_text_rules(text_rule("teh", "the"));
        state.set_text_rules(Vec::new());
        type_text(&mut state, "teh cat");
        send(&mut state);
        match messages(&mut state).as_slice() {
            [TimelineCmd::SendText { body, .. }] => assert_eq!(body, "teh cat"),
            other => panic!("one text expected: {other:?}"),
        }
    }

    #[test]
    fn text_rules_never_rewrite_a_markdown_pill_link() {
        let mut state = open();
        state.set_prefs(DisplayPrefs {
            use_markdown: true,
            ..DisplayPrefs::default()
        });
        state.set_text_rules(text_rule("example.org", "example.com"));
        pick_alice(&mut state, "hi @al");
        type_text(&mut state, "see example.org");
        send(&mut state);
        match messages(&mut state).as_slice() {
            [TimelineCmd::SendText { body, format, .. }] => {
                assert_eq!(
                    body,
                    "hi [Alice](https://matrix.to/#/@alice:example.org) see example.com"
                );
                assert_eq!(*format, TextFormat::Markdown);
            }
            other => panic!("one text expected: {other:?}"),
        }
    }

    #[test]
    fn text_rules_apply_to_a_plain_message_with_a_pill() {
        let mut state = open();
        state.set_prefs(DisplayPrefs {
            use_markdown: false,
            ..DisplayPrefs::default()
        });
        state.set_text_rules(text_rule("teh", "the"));
        pick_alice(&mut state, "hi @al");
        type_text(&mut state, " teh");
        send(&mut state);
        match messages(&mut state).as_slice() {
            [TimelineCmd::SendText { body, format, .. }] => {
                assert!(
                    body.contains("href=\"https://matrix.to/#/@alice:example.org\""),
                    "{body}"
                );
                assert!(body.ends_with(" the"), "{body}");
                assert_eq!(*format, TextFormat::Html);
            }
            other => panic!("one text expected: {other:?}"),
        }
    }

    #[test]
    fn text_rules_do_not_change_an_edit() {
        let mut state = open();
        state.set_text_rules(text_rule("x", "xy"));
        let mine = event("$own", "@em:example.org", "Fine", true);
        let _ = state.edit(&mine);
        state.editor.set_text("xy");
        send(&mut state);
        match messages(&mut state).as_slice() {
            [TimelineCmd::Edit { body, .. }] => assert_eq!(body, "xy"),
            other => panic!("one edit expected: {other:?}"),
        }
    }

    #[test]
    fn rules_that_leave_nothing_keep_the_text_and_send_nothing() {
        let mut state = open();
        state.set_text_rules(text_rule("teh", ""));
        type_text(&mut state, "teh");
        send(&mut state);
        assert!(messages(&mut state).is_empty());
        assert_eq!(state.editor.text(), "teh");
        assert_eq!(state.command_error, Some(CommandError::RulesLeftNothing));
    }

    #[test]
    fn submit_with_attachment_anonymises_when_on() {
        let sent = |on: bool| {
            let mut state = open();
            state.set_anonymise_uploads(on);
            let _ = state.add_attachment(Attachment::new("holiday.txt", "text/plain", vec![1, 2]));
            send(&mut state);
            attachments_sent(&mut state)
        };
        let renamed = sent(true);
        assert_eq!(renamed.len(), 1, "{renamed:?}");
        assert_ne!(renamed[0].0, "holiday.txt");
        assert!(renamed[0].0.ends_with(".txt"), "{renamed:?}");
        assert_eq!(sent(false), vec![("holiday.txt".to_owned(), None)]);
    }

    #[test]
    fn a_send_asks_for_the_scroll_to_bottom_only_when_the_switch_is_on() {
        let mut state = open();
        state.set_prefs(DisplayPrefs {
            scroll_to_bottom_on_send: true,
            ..DisplayPrefs::default()
        });
        type_text(&mut state, "hello");
        send(&mut state);
        assert!(matches!(state.take_intents().as_slice(), [Intent::Sent]));

        state.set_prefs(DisplayPrefs {
            scroll_to_bottom_on_send: false,
            ..DisplayPrefs::default()
        });
        type_text(&mut state, "again");
        send(&mut state);
        assert!(state.take_intents().is_empty());
    }

    #[test]
    fn me_prefix_sends_emote() {
        let mut state = open();
        type_text(&mut state, "/me waves");
        send(&mut state);
        let cmds = messages(&mut state);
        assert!(
            matches!(
                cmds.as_slice(),
                [TimelineCmd::SendText { body, kind: TextKind::Emote, .. }] if body == "waves"
            ),
            "{cmds:?}"
        );
    }

    #[test]
    fn submit_without_room_sends_nothing() {
        let mut state = State::default();
        state.on_out(Out::Submit {
            text: "hi".to_owned(),
            format: TextFormat::Markdown,
            attachments: Vec::new(),
        });
        assert!(state.take_outbox().is_empty());
        assert!(state.take_intents().is_empty());

        // Even with text in the widget (set without the input), a send goes nowhere.
        state.editor.set_text("hi");
        send(&mut state);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn reply_mode_sends_reply_then_resets() {
        let mut state = open();
        let _ = state.reply_to(&event(
            "$alice",
            "@alice:example.org",
            "Hi, how are you?",
            false,
        ));
        assert!(matches!(
            &state.mode,
            Mode::Reply { sender, excerpt, .. } if sender == "alice:example.org" && excerpt == "Hi, how are you?"
        ));
        type_text(&mut state, "fine");
        send(&mut state);
        let cmds = messages(&mut state);
        let [TimelineCmd::Reply { to, body, kind, .. }] = cmds.as_slice() else {
            panic!("one reply expected: {cmds:?}");
        };
        assert_eq!(to, &EventId::from("$alice"));
        assert_eq!(body, "fine");
        assert_eq!(*kind, TextKind::Text);
        assert_eq!(state.mode, Mode::Normal);
        assert!(state.editor.is_empty());
    }

    #[test]
    fn edit_with_pending_attachment_shows_a_notice_and_does_not_start() {
        let mut state = open();
        let _ = state.add_attachment(Attachment::new("a.txt", "text/plain", vec![1]));
        let _ = state.edit(&event("$own", "@em:example.org", "Fine", true));
        assert_eq!(state.mode, Mode::Normal);
        assert_eq!(state.command_error, Some(CommandError::EditWithAttachments));
        assert!(state.command_error_view().is_some());
    }

    #[test]
    fn edit_mode_sends_edit_with_key() {
        let mut state = open();
        let mine = event("$own", "@em:example.org", "Fine", true);
        let _ = state.edit(&mine);
        assert_eq!(state.editor.text(), "Fine");
        state.editor.set_text("Fine, thanks");
        send(&mut state);
        let cmds = messages(&mut state);
        let [
            TimelineCmd::Edit {
                key, body, format, ..
            },
        ] = cmds.as_slice()
        else {
            panic!("one edit expected: {cmds:?}");
        };
        assert_eq!(key, &EventKey::Remote(EventId::from("$own")));
        assert_eq!(body, "Fine, thanks");
        assert_eq!(*format, TextFormat::Plain);
        assert_eq!(state.mode, Mode::Normal);
        assert!(state.editor.is_empty());
    }

    #[test]
    fn edit_of_a_formatted_message_keeps_a_formatted_format() {
        let mut state = open();
        let mine = formatted("$own", "Fine", "<strong>Fine</strong>");
        let _ = state.edit(&mine);
        assert_eq!(state.editor.format(), TextFormat::Markdown);
        state.editor.set_text("Fine, **thanks**");
        send(&mut state);
        let cmds = messages(&mut state);
        assert!(
            matches!(
                cmds.as_slice(),
                [TimelineCmd::Edit {
                    body,
                    format: TextFormat::Markdown,
                    ..
                }] if body == "Fine, **thanks**"
            ),
            "{cmds:?}"
        );
        // The default format is back once the edit is sent.
        assert_eq!(state.editor.format(), TextFormat::Markdown);
    }

    #[test]
    fn edit_of_a_plain_message_stays_plain() {
        let mut state = open();
        let mine = event("$own", "@em:example.org", "Fine", true);
        let _ = state.edit(&mine);
        assert_eq!(state.editor.format(), TextFormat::Plain);
        state.editor.set_text("Fine, *thanks*");
        send(&mut state);
        let cmds = messages(&mut state);
        assert!(
            matches!(
                cmds.as_slice(),
                [TimelineCmd::Edit {
                    body,
                    format: TextFormat::Plain,
                    ..
                }] if body == "Fine, *thanks*"
            ),
            "{cmds:?}"
        );
    }

    #[test]
    fn edit_ignores_non_editable_event() {
        let mut state = open();
        let _ = state.edit(&event("$alice", "@alice:example.org", "Hi", false));
        assert_eq!(state.mode, Mode::Normal);
        assert!(state.editor.is_empty());
        send(&mut state);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn set_room_clears_text_and_banner() {
        let mut state = open();
        let _ = state.reply_to(&event("$alice", "@alice:example.org", "Hi", false));
        type_text(&mut state, "draft");
        let other = RoomId::from("!other:example.org");
        state.set_room(Some(other.clone()));
        assert!(state.editor.is_empty());
        assert_eq!(state.mode, Mode::Normal);
        assert_eq!(state.room(), Some(&other));
        // The typing notice of the old room is stopped there.
        let cmds = timeline(&mut state);
        assert!(
            cmds.iter().any(|cmd| matches!(
                cmd,
                TimelineCmd::SetTyping { room: sent, typing: false } if *sent == room()
            )),
            "{cmds:?}"
        );
    }

    #[test]
    fn typing_on_each_change_then_off_on_send() {
        let mut state = open();
        type_text(&mut state, "ab");
        let typing = timeline(&mut state);
        assert!(
            !typing.is_empty()
                && typing
                    .iter()
                    .all(|cmd| matches!(cmd, TimelineCmd::SetTyping { typing: true, .. })),
            "{typing:?}"
        );
        type_text(&mut state, "c");
        assert!(matches!(
            timeline(&mut state).as_slice(),
            [TimelineCmd::SetTyping { typing: true, .. }]
        ));

        send(&mut state);
        let cmds = timeline(&mut state);
        let stops = cmds
            .iter()
            .filter(|cmd| matches!(cmd, TimelineCmd::SetTyping { typing: false, .. }))
            .count();
        assert_eq!(stops, 1, "{cmds:?}");
        assert!(
            cmds.iter()
                .any(|cmd| matches!(cmd, TimelineCmd::SendText { .. }))
        );
    }

    /// The drafts saved to the core in the outbox, taken: `None` clears the stored draft.
    fn saved(state: &mut State) -> Vec<Option<Draft>> {
        timeline(state)
            .into_iter()
            .filter_map(|cmd| match cmd {
                TimelineCmd::SaveDraft { draft, .. } => Some(draft),
                _ => None,
            })
            .collect()
    }

    /// The draft of a new message `text`, as saved.
    fn new_draft(text: &str) -> Draft {
        Draft {
            text: text.to_owned(),
            html: None,
            kind: DraftKind::NewMessage,
            attachments: Vec::new(),
        }
    }

    #[test]
    fn typing_schedules_draft_save() {
        let mut state = open();
        let before = state.draft_generation;
        type_text(&mut state, "a");
        assert_ne!(state.draft_generation, before, "a change schedules a save");
        assert!(saved(&mut state).is_empty(), "nothing is saved at once");

        let generation = state.draft_generation;
        let _ = state.update(Message::DraftTick(generation));
        assert_eq!(saved(&mut state), vec![Some(new_draft("a"))]);
    }

    #[test]
    fn draft_tick_saves_when_current() {
        let mut state = open();
        type_text(&mut state, "abc");
        let _ = state.take_outbox();
        let generation = state.draft_generation;
        let _ = state.update(Message::DraftTick(generation));
        assert_eq!(saved(&mut state), vec![Some(new_draft("abc"))]);
    }

    #[test]
    fn stale_draft_tick_saves_nothing() {
        let mut state = open();
        type_text(&mut state, "a");
        let first = state.draft_generation;
        type_text(&mut state, "b");
        assert_ne!(state.draft_generation, first);
        let _ = state.update(Message::DraftTick(first));
        assert!(saved(&mut state).is_empty());
    }

    #[test]
    fn draft_tick_after_switch_saves_nothing() {
        let mut state = open();
        type_text(&mut state, "abc");
        let generation = state.draft_generation;
        // The switch saves the draft of the old room itself.
        state.set_room(Some(RoomId::from("!other:example.org")));
        assert_eq!(saved(&mut state), vec![Some(new_draft("abc"))]);
        let _ = state.update(Message::DraftTick(generation));
        assert!(saved(&mut state).is_empty());
    }

    #[test]
    fn draft_tick_after_send_saves_nothing() {
        let mut state = open();
        type_text(&mut state, "abc");
        let generation = state.draft_generation;
        send(&mut state);
        let _ = state.take_outbox();
        let _ = state.update(Message::DraftTick(generation));
        assert!(saved(&mut state).is_empty());
    }

    #[test]
    fn cursor_move_schedules_nothing() {
        let mut state = open();
        type_text(&mut state, "abc");
        let generation = state.draft_generation;
        let _ = state.take_outbox();
        let _ = state.update(Message::Editor(editor::Message::Edit(Action::Move(
            Motion::Left,
        ))));
        assert_eq!(state.draft_generation, generation);
        let _ = state.update(Message::DraftTick(generation));
        assert_eq!(saved(&mut state), vec![Some(new_draft("abc"))]);
    }

    #[test]
    fn edit_mode_tick_saves_nothing() {
        let mut state = open();
        let _ = state.edit(&event("$own", "@em:example.org", "Fine", true));
        let _ = state.take_outbox();
        type_text(&mut state, "!");
        let generation = state.draft_generation;
        let _ = state.update(Message::DraftTick(generation));
        assert!(saved(&mut state).is_empty());
    }

    #[test]
    fn paste_requested_becomes_read_clipboard_intent() {
        let mut state = open();
        let _ = state.update(Message::Editor(editor::Message::PasteRequested));
        assert!(matches!(
            state.take_intents().as_slice(),
            [Intent::ReadClipboard]
        ));
    }

    /// Two small files, `a.txt` then `b.txt`, in the composer.
    fn two_files(state: &mut State) {
        let _ = state.add_attachment(Attachment::new("a.txt", "text/plain", vec![1, 2]));
        let _ = state.add_attachment(Attachment::new("b.txt", "text/plain", vec![3]));
    }

    /// The attachments sent, oldest first: the name and the event answered.
    fn attachments_sent(state: &mut State) -> Vec<(String, Option<EventId>)> {
        messages(state)
            .into_iter()
            .filter_map(|cmd| match cmd {
                TimelineCmd::SendAttachment {
                    name, in_reply_to, ..
                } => Some((name, in_reply_to)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn attachments_are_sent_as_send_attachment() {
        let mut state = open();
        two_files(&mut state);
        send(&mut state);
        let cmds = messages(&mut state);
        assert!(
            matches!(
                cmds.as_slice(),
                [
                    TimelineCmd::SendAttachment { name: first, caption: None, .. },
                    TimelineCmd::SendAttachment { name: second, caption: None, .. },
                ] if first == "a.txt" && second == "b.txt"
            ),
            "{cmds:?}"
        );
        assert!(other_intents(&mut state).is_empty());
        assert!(state.editor.attachments().is_empty());
    }

    #[test]
    fn attachment_replies_only_when_text_empty() {
        // No text in reply mode: the first file answers the message, the others do not.
        let mut state = open();
        let _ = state.reply_to(&event("$alice", "@alice:example.org", "Hi", false));
        two_files(&mut state);
        send(&mut state);
        assert_eq!(
            attachments_sent(&mut state),
            vec![
                ("a.txt".to_owned(), Some(EventId::from("$alice"))),
                ("b.txt".to_owned(), None),
            ]
        );

        // Text in reply mode: the text is the reply, no file answers it.
        let mut state = open();
        let _ = state.reply_to(&event("$alice", "@alice:example.org", "Hi", false));
        type_text(&mut state, "fine");
        two_files(&mut state);
        send(&mut state);
        let cmds = messages(&mut state);
        assert!(
            matches!(
                cmds.as_slice(),
                [TimelineCmd::Reply { body, .. }, TimelineCmd::SendAttachment { .. }, TimelineCmd::SendAttachment { .. }]
                    if body == "fine"
            ),
            "{cmds:?}"
        );
    }

    #[test]
    fn pick_files_menu_entry_queues_intent() {
        let mut state = open();
        let _ = state.update(Message::ToggleAttachMenu);
        assert!(state.attach_open, "the attach button opens the menu");
        let _ = state.update(Message::PickFiles);
        assert!(!state.attach_open, "a pick closes the menu");
        assert!(matches!(
            state.take_intents().as_slice(),
            [Intent::PickFiles]
        ));
    }

    #[test]
    fn poll_menu_entry_queues_create_poll_intent() {
        let mut state = open();
        let _ = state.update(Message::ToggleAttachMenu);
        let _ = state.update(Message::CreatePoll);
        assert!(!state.attach_open, "a pick closes the menu");
        assert!(matches!(
            state.take_intents().as_slice(),
            [Intent::CreatePoll]
        ));
    }

    #[test]
    fn location_menu_entry_queues_share_location_intent() {
        let mut state = open();
        let _ = state.update(Message::ToggleAttachMenu);
        let _ = state.update(Message::ShareLocation);
        assert!(!state.attach_open, "a pick closes the menu");
        assert!(matches!(
            state.take_intents().as_slice(),
            [Intent::ShareLocation]
        ));
    }

    #[test]
    fn location_is_offered_in_a_thread() {
        let mut state = open();
        state.set_thread(Some(room()), Some(EventId::from("$root")));
        let _ = state.update(Message::ToggleAttachMenu);
        let _ = state.update(Message::ShareLocation);
        assert!(
            matches!(state.take_intents().as_slice(), [Intent::ShareLocation]),
            "the location is offered in a thread"
        );
    }

    #[test]
    fn record_voice_asks_to_start_and_closes_menu() {
        let mut state = open();
        let _ = state.update(Message::ToggleAttachMenu);
        let _ = state.update(Message::RecordVoice);
        assert!(!state.attach_open, "a pick closes the menu");
        assert!(matches!(
            state.take_intents().as_slice(),
            [Intent::StartRecording]
        ));
    }

    #[test]
    fn record_voice_ignored_while_recording() {
        let mut state = open();
        state.set_recording(Some(RecordingView {
            duration_ms: 1_000,
            level: 0.2,
        }));
        let _ = state.update(Message::RecordVoice);
        assert!(
            state.take_intents().is_empty(),
            "a recording is not started twice"
        );
    }

    #[test]
    fn cancel_and_send_only_while_recording() {
        let mut state = open();
        let _ = state.update(Message::CancelRecording);
        let _ = state.update(Message::SendRecording);
        assert!(state.take_intents().is_empty(), "nothing to cancel or send");

        state.set_recording(Some(RecordingView {
            duration_ms: 3_000,
            level: 0.5,
        }));
        let _ = state.update(Message::CancelRecording);
        let _ = state.update(Message::SendRecording);
        assert!(matches!(
            state.take_intents().as_slice(),
            [Intent::CancelRecording, Intent::SendRecording]
        ));
        assert!(
            state.is_recording(),
            "the app clears the bar, not the composer"
        );
    }

    #[test]
    fn recording_keys_do_not_reach_the_field() {
        let mut state = open();
        state.set_recording(Some(RecordingView::default()));
        type_text(&mut state, "hi");
        send(&mut state);
        assert_eq!(state.editor.text(), "");
        assert!(messages(&mut state).is_empty(), "nothing is sent meanwhile");

        state.set_recording(None);
        type_text(&mut state, "hi");
        assert_eq!(state.editor.text(), "hi");
    }

    #[test]
    fn set_recording_toggles_is_recording() {
        let mut state = open();
        assert!(!state.is_recording());
        state.set_recording(Some(RecordingView {
            duration_ms: 0,
            level: 0.0,
        }));
        assert!(state.is_recording());
        state.set_recording(None);
        assert!(!state.is_recording());
    }

    #[test]
    fn starting_a_recording_closes_the_emoji_picker() {
        let mut state = open();
        let _ = state.reply_to(&event("$alice", "@alice:example.org", "Hi", false));
        let _ = state.update(Message::TogglePicker);
        assert!(state.picker.is_some());

        state.set_recording(Some(RecordingView {
            duration_ms: 0,
            level: 0.0,
        }));
        assert!(state.picker.is_none(), "no popover is left while recording");
        assert!(
            state.leave_mode().is_some(),
            "Escape cancels the reply, the picker no longer takes it"
        );
        assert_eq!(state.mode, Mode::Normal);
    }

    #[test]
    fn reply_target_follows_the_reply_banner() {
        let mut state = open();
        assert_eq!(state.reply_target(), None);
        let _ = state.reply_to(&event("$alice", "@alice:example.org", "Hi", false));
        assert_eq!(state.reply_target(), Some(EventId::from("$alice")));
        state.cancel_mode();
        assert_eq!(state.reply_target(), None);
    }

    #[test]
    fn opening_the_picker_closes_the_attach_menu() {
        let mut state = open();
        let _ = state.update(Message::ToggleAttachMenu);
        let _ = state.update(Message::TogglePicker);
        assert!(!state.attach_open);
        assert!(state.picker.is_some());
        let _ = state.update(Message::ToggleAttachMenu);
        assert!(state.picker.is_none(), "the menu closes the picker");
        assert!(state.attach_open);
    }

    fn zorb() -> Emoticon {
        Emoticon {
            shortcode: "zorb".to_owned(),
            mxc: MxcUri::from("mxc://h/zorb"),
            body: None,
        }
    }

    fn zorb_pack() -> ImagePack {
        ImagePack {
            id: "user".to_owned(),
            name: "Zorbs".to_owned(),
            avatar: Some(MxcUri::from("mxc://h/avatar")),
            emoticons: vec![zorb()],
        }
    }

    /// The request of the image packs listing in the outbox.
    fn packs_request(state: &mut State) -> RequestId {
        timeline(state)
            .into_iter()
            .find_map(|cmd| match cmd {
                TimelineCmd::GetImagePacks { request, .. } => Some(request),
                _ => None,
            })
            .expect("a pack listing")
    }

    /// Answers the listing `request` of the open room with `packs`.
    fn answer_packs(state: &mut State, request: RequestId, packs: Vec<ImagePack>) {
        let _ = state.on_event(&Event::Timeline(TimelineEvt::ImagePacks {
            request,
            room: Some(room()),
            packs,
        }));
    }

    /// A composer open on the room, whose packs are answered with `zorb_pack`.
    fn open_with_packs() -> State {
        let mut state = State::default();
        state.set_room(Some(room()));
        let request = packs_request(&mut state);
        answer_packs(&mut state, request, vec![zorb_pack()]);
        state
    }

    /// The custom emoji of the text sent last.
    fn sent_emoticons(state: &mut State) -> Vec<Emoticon> {
        messages(state)
            .into_iter()
            .find_map(|cmd| match cmd {
                TimelineCmd::SendText { emoticons, .. }
                | TimelineCmd::SendThreadText { emoticons, .. } => Some(emoticons),
                _ => None,
            })
            .expect("a sent text")
    }

    /// Picks `zorb` in the emoji picker, as the user does.
    fn pick_zorb(state: &mut State) {
        let _ = state.update(Message::TogglePicker);
        let _ = state.update(Message::Picker(emoji_picker::Message::PickCustom(zorb())));
    }

    #[test]
    fn composer_requests_packs_on_room_switch() {
        let mut state = State::default();
        state.set_room(Some(room()));
        assert!(timeline(&mut state).iter().any(|cmd| matches!(
            cmd,
            TimelineCmd::GetImagePacks { room: Some(r), .. } if *r == room()
        )));
    }

    #[test]
    fn composer_ignores_other_pack_answers() {
        let mut state = State::default();
        state.set_room(Some(room()));
        let request = packs_request(&mut state);
        answer_packs(&mut state, RequestId::next(), vec![zorb_pack()]);
        assert!(state.packs.is_empty(), "an answer to another request");
        answer_packs(&mut state, request, vec![zorb_pack()]);
        assert_eq!(state.packs, vec![zorb_pack()]);
    }

    /// The media fetches in the outbox. Drains the outbox.
    fn fetch_count(state: &mut State) -> usize {
        state
            .take_outbox()
            .into_iter()
            .filter(|cmd| matches!(cmd, Command::Media(MediaCmd::Fetch { .. })))
            .count()
    }

    /// Opens the room on a composer, and returns it with the requests of its pack listing and
    /// of its draft load, both queued by the opening.
    fn opened_room() -> (State, RequestId, RequestId) {
        let mut state = State::default();
        state.set_room(Some(room()));
        let commands = state.take_outbox();
        let packs = commands
            .iter()
            .find_map(|cmd| match cmd {
                Command::Timeline(TimelineCmd::GetImagePacks { request, .. }) => Some(*request),
                _ => None,
            })
            .expect("a pack listing");
        let load = commands
            .iter()
            .find_map(|cmd| match cmd {
                Command::Timeline(TimelineCmd::LoadDraft { request, .. }) => Some(*request),
                _ => None,
            })
            .expect("a draft load");
        (state, packs, load)
    }

    #[test]
    fn packs_arrival_asks_only_the_avatars() {
        let mut state = State::default();
        state.set_room(Some(room()));
        let request = packs_request(&mut state);
        answer_packs(&mut state, request, vec![zorb_pack()]);
        assert_eq!(fetch_count(&mut state), 1, "the avatar, not the emoticon");
    }

    #[test]
    fn a_pack_of_300_emoticons_asks_only_the_avatars_on_arrival() {
        let mut state = State::default();
        state.set_room(Some(room()));
        let request = packs_request(&mut state);
        let big = ImagePack {
            id: "big".to_owned(),
            name: "Big".to_owned(),
            avatar: Some(MxcUri::from("mxc://h/big-avatar")),
            emoticons: (0..300)
                .map(|n| Emoticon {
                    shortcode: format!("e{n}"),
                    mxc: MxcUri::from(format!("mxc://h/e{n}")),
                    body: None,
                })
                .collect(),
        };
        answer_packs(&mut state, request, vec![big]);
        assert_eq!(fetch_count(&mut state), 1, "only the avatar is asked");
    }

    #[test]
    fn opening_a_pack_tab_asks_its_emoticons() {
        let mut state = open_with_packs();
        let _ = state.take_outbox();
        let _ = state.update(Message::TogglePicker);
        let _ = state.take_outbox();
        let _ = state.update(Message::Picker(emoji_picker::Message::Select(
            emoji_picker::Category::Pack(0),
        )));
        assert_eq!(fetch_count(&mut state), 1, "the tab shows the emoticon");
    }

    #[test]
    fn the_popup_asks_the_emoticons_it_lists() {
        let mut state = open_with_packs();
        let _ = state.take_outbox();
        type_text(&mut state, ":zo");
        assert_eq!(fetch_count(&mut state), 1, "the popup lists the emoticon");
    }

    #[test]
    fn a_stale_pack_answer_is_ignored_after_switching_back() {
        let mut state = State::default();
        state.set_room(Some(room()));
        let first = packs_request(&mut state);
        state.set_room(Some(RoomId::from("!other:example.org")));
        let second = packs_request(&mut state);
        state.set_room(Some(room()));
        let third = packs_request(&mut state);
        answer_packs(&mut state, first, vec![zorb_pack()]);
        answer_packs(&mut state, second, vec![zorb_pack()]);
        assert!(state.packs.is_empty(), "the answers of the other visits");
        answer_packs(&mut state, third, vec![zorb_pack()]);
        assert_eq!(state.packs, vec![zorb_pack()]);
    }

    #[test]
    fn switching_room_forgets_the_used_emoticons() {
        let mut state = open_with_packs();
        pick_zorb(&mut state);
        assert_eq!(state.emoticons, vec![zorb()]);
        state.set_room(Some(RoomId::from("!other:example.org")));
        assert!(state.emoticons.is_empty());
    }

    #[test]
    fn an_emptied_editor_forgets_the_used_emoticons() {
        let mut state = open_with_packs();
        pick_zorb(&mut state);
        state.set_text_unchecked("");
        state.settle_emoji();
        assert!(state.emoticons.is_empty());
    }

    #[test]
    fn a_restored_draft_records_the_emoticons_it_uses() {
        let (mut state, packs, load) = opened_room();
        answer_packs(&mut state, packs, vec![zorb_pack()]);
        let _ = state.on_event(&draft_answer(
            load,
            &room(),
            None,
            Some(new_message(":zorb: hi")),
        ));
        assert_eq!(state.emoticons, vec![zorb()]);
        send(&mut state);
        assert_eq!(sent_emoticons(&mut state), vec![zorb()]);
    }

    #[test]
    fn packs_arriving_after_a_draft_record_its_emoticons() {
        let (mut state, packs, load) = opened_room();
        let _ = state.on_event(&draft_answer(
            load,
            &room(),
            None,
            Some(new_message(":zorb: hi")),
        ));
        assert!(state.emoticons.is_empty(), "no pack is listed yet");
        answer_packs(&mut state, packs, vec![zorb_pack()]);
        assert_eq!(state.emoticons, vec![zorb()]);
    }

    #[test]
    fn composer_sends_used_emoticons() {
        let mut state = open_with_packs();
        pick_zorb(&mut state);
        assert_eq!(state.text(), ":zorb:");
        send(&mut state);
        assert_eq!(sent_emoticons(&mut state), vec![zorb()]);
    }

    #[test]
    fn composer_drops_emoticon_removed_from_body() {
        let mut state = open_with_packs();
        pick_zorb(&mut state);
        state.set_text_unchecked("no emoji now");
        send(&mut state);
        assert!(sent_emoticons(&mut state).is_empty());
    }

    #[test]
    fn composer_thread_send_carries_emoticons() {
        let mut state = State::default();
        state.set_thread(Some(room()), Some(EventId::from("$root")));
        let request = packs_request(&mut state);
        answer_packs(&mut state, request, vec![zorb_pack()]);
        pick_zorb(&mut state);
        send(&mut state);
        assert_eq!(sent_emoticons(&mut state), vec![zorb()]);
    }

    #[test]
    fn thread_mode_sends_thread_text() {
        let mut state = open();
        state.set_thread(Some(room()), Some(EventId::from("$root")));
        type_text(&mut state, "hi");
        send(&mut state);
        let cmds = messages(&mut state);
        assert!(
            matches!(
                cmds.as_slice(),
                [TimelineCmd::SendThreadText { root, body, in_reply_to: None, .. }]
                    if *root == EventId::from("$root") && body == "hi"
            ),
            "{cmds:?}"
        );
    }

    #[test]
    fn thread_mode_reply_sets_in_reply_to() {
        let mut state = open();
        state.set_thread(Some(room()), Some(EventId::from("$root")));
        let _ = state.reply_to(&event("$inside", "@alice:example.org", "Hi", false));
        type_text(&mut state, "fine");
        send(&mut state);
        let cmds = messages(&mut state);
        assert!(
            matches!(
                cmds.as_slice(),
                [TimelineCmd::SendThreadText { in_reply_to: Some(to), body, .. }]
                    if *to == EventId::from("$inside") && body == "fine"
            ),
            "{cmds:?}"
        );
    }

    #[test]
    fn thread_mode_drops_attachments_with_notice() {
        let mut state = open();
        state.set_thread(Some(room()), Some(EventId::from("$root")));
        two_files(&mut state);
        send(&mut state);
        assert!(messages(&mut state).is_empty());
        let intents = state.take_intents();
        assert!(
            matches!(intents.as_slice(), [Intent::Notify(text)] if *text == t!("w6-composer-thread-no-files")),
            "{intents:?}"
        );
    }

    /// The request of the first attachment sent.
    fn attachment_request(state: &mut State) -> RequestId {
        messages(state)
            .into_iter()
            .find_map(|cmd| match cmd {
                TimelineCmd::SendAttachment { request, .. } => Some(request),
                _ => None,
            })
            .expect("an attachment was sent")
    }

    #[test]
    fn refused_attachment_notifies_with_its_name() {
        let mut state = open();
        let _ = state.add_attachment(Attachment::new("video.mp4", "video/mp4", vec![1, 2]));
        send(&mut state);
        let request = attachment_request(&mut state);
        let _ = state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(request),
            kind: ErrorKind::Other("file too large: 60 MiB, the limit is 50 MiB".to_owned()),
        });
        let intents = other_intents(&mut state);
        assert!(
            matches!(
                intents.as_slice(),
                [Intent::Notify(text)]
                    if text.contains("video.mp4") && text.contains("file too large")
            ),
            "{intents:?}"
        );
    }

    #[test]
    fn queued_attachment_is_forgotten() {
        let mut state = open();
        let _ = state.add_attachment(Attachment::new("notes.txt", "text/plain", vec![1]));
        send(&mut state);
        let request = attachment_request(&mut state);
        let _ = state.on_event(&Event::Timeline(TimelineEvt::Queued {
            request,
            room: room(),
        }));
        let _ = state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(request),
            kind: ErrorKind::Other("late".to_owned()),
        });
        assert!(other_intents(&mut state).is_empty());
    }

    #[test]
    fn set_room_other_room_clears_thread() {
        let mut state = open();
        state.set_thread(Some(room()), Some(EventId::from("$root")));
        assert_eq!(state.thread(), Some(&EventId::from("$root")));
        state.set_room(Some(RoomId::from("!other:example.org")));
        assert!(state.thread().is_none());
    }

    #[test]
    fn cancel_edit_clears_the_text_and_cancel_reply_keeps_it() {
        let mut state = open();
        let _ = state.edit(&event("$own", "@em:example.org", "Fine", true));
        let _ = state.update(Message::CancelMode);
        assert_eq!(state.mode, Mode::Normal);
        assert!(state.editor.is_empty());

        let _ = state.reply_to(&event("$alice", "@alice:example.org", "Hi", false));
        type_text(&mut state, "ok");
        let _ = state.update(Message::CancelMode);
        assert_eq!(state.mode, Mode::Normal);
        assert_eq!(state.editor.text(), "ok");
    }

    #[test]
    fn escape_leaves_the_edit_and_the_reply_like_cancel() {
        let mut state = open();
        let _ = state.edit(&event("$own", "@em:example.org", "Fine", true));
        assert!(state.leave_mode().is_some());
        assert_eq!(state.mode, Mode::Normal);
        assert!(state.editor.is_empty());
        assert!(
            state.leave_mode().is_none(),
            "a new message has nothing to leave"
        );

        let _ = state.reply_to(&event("$alice", "@alice:example.org", "Hi", false));
        type_text(&mut state, "ok");
        assert!(state.leave_mode().is_some());
        assert_eq!(state.mode, Mode::Normal);
        assert_eq!(state.editor.text(), "ok");
    }

    #[test]
    fn reply_after_edit_drops_the_edit_text() {
        let mut state = open();
        let _ = state.edit(&event("$own", "@em:example.org", "Fine", true));
        let _ = state.reply_to(&event("$alice", "@alice:example.org", "Hi", false));
        assert!(state.editor.is_empty());
        type_text(&mut state, "ok");
        send(&mut state);
        let cmds = messages(&mut state);
        assert!(
            matches!(
                cmds.as_slice(),
                [TimelineCmd::Reply { body, .. }] if body == "ok"
            ),
            "{cmds:?}"
        );
    }

    #[test]
    fn quote_prepends_to_an_existing_draft() {
        let mut state = open();
        state.set_text_unchecked("hi");
        let _ = state.quote("> a\n\n");
        assert_eq!(state.text(), "> a\n\nhi");
    }

    #[test]
    fn quote_in_an_empty_composer_gives_the_quote_alone() {
        let mut state = open();
        let _ = state.quote("> a\n> b\n\n");
        assert_eq!(state.text(), "> a\n> b\n\n");
    }

    #[test]
    fn edit_is_refused_while_attachments_are_pending() {
        let mut state = open();
        let _ = state.add_attachment(Attachment::new(
            "notes.bin",
            "application/octet-stream",
            vec![1, 2],
        ));
        let _ = state.edit(&event("$own", "@em:example.org", "Fine", true));
        assert_eq!(state.mode, Mode::Normal);
        assert!(state.editor.is_empty());
        assert_eq!(state.editor.attachments().len(), 1);
    }

    #[test]
    fn edit_of_an_emote_prefills_me() {
        let mut state = open();
        let mut emote = event("$own", "@em:example.org", "waves", true);
        if let TimelineContent::Message(content) = &mut emote.content {
            content.kind = MessageKind::Emote;
        }
        let _ = state.edit(&emote);
        assert_eq!(state.editor.text(), "/me waves");
    }

    const WAVING: &str = "\u{1F44B}";
    const JOY: &str = "\u{1F602}";

    /// The completions the composer asked the app for, oldest first.
    fn asked(state: &mut State) -> Vec<(autocomplete::Kind, String)> {
        state
            .take_intents()
            .into_iter()
            .filter_map(|intent| match intent {
                Intent::Suggest { kind, query } => Some((kind, query)),
                _ => None,
            })
            .collect()
    }

    fn alice() -> Member {
        Member {
            id: UserId::from("@alice:example.org"),
            display_name: Some("Alice".to_owned()),
            avatar: None,
            power_level: 0,
            state: MemberState::Joined,
        }
    }

    #[test]
    fn typing_at_sign_pushes_suggest_intent() {
        let mut state = open();
        type_text(&mut state, "hi @al");
        assert_eq!(
            asked(&mut state).last(),
            Some(&(autocomplete::Kind::User, "al".to_owned()))
        );
    }

    #[test]
    fn accepted_item_replaces_trigger() {
        let mut state = open();
        type_text(&mut state, "hi @al");
        let _ = asked(&mut state);
        state.suggest(autocomplete::Kind::User, "al".to_owned(), &[alice()], &[]);
        let _ = state.update(Message::Autocomplete(autocomplete::Message::Pick(0)));
        assert_eq!(state.editor.text(), "hi Alice ");
        assert!(!state.autocomplete.is_open());
    }

    #[test]
    fn mention_at_start_gets_trailing_colon_when_pref_on() {
        let mut state = open();
        state.set_prefs(DisplayPrefs {
            insert_trailing_colon: true,
            ..DisplayPrefs::default()
        });
        type_text(&mut state, "@al");
        let _ = asked(&mut state);
        state.suggest(autocomplete::Kind::User, "al".to_owned(), &[alice()], &[]);
        let _ = state.update(Message::Autocomplete(autocomplete::Message::Pick(0)));
        assert_eq!(state.editor.text(), "Alice: ");
    }

    #[test]
    fn mention_mid_text_gets_space_only_when_pref_on() {
        let mut state = open();
        state.set_prefs(DisplayPrefs {
            insert_trailing_colon: true,
            ..DisplayPrefs::default()
        });
        type_text(&mut state, "hi @al");
        let _ = asked(&mut state);
        state.suggest(autocomplete::Kind::User, "al".to_owned(), &[alice()], &[]);
        let _ = state.update(Message::Autocomplete(autocomplete::Message::Pick(0)));
        assert_eq!(state.editor.text(), "hi Alice ");
    }

    #[test]
    fn mention_at_start_gets_space_only_when_pref_off() {
        let mut state = open();
        state.set_prefs(DisplayPrefs {
            insert_trailing_colon: false,
            ..DisplayPrefs::default()
        });
        type_text(&mut state, "@al");
        let _ = asked(&mut state);
        state.suggest(autocomplete::Kind::User, "al".to_owned(), &[alice()], &[]);
        let _ = state.update(Message::Autocomplete(autocomplete::Message::Pick(0)));
        assert_eq!(state.editor.text(), "Alice ");
    }

    /// Types `text`, which ends with the trigger `@al`, and picks Alice from the popup.
    fn pick_alice(state: &mut State, text: &str) {
        type_text(state, text);
        let _ = asked(state);
        state.suggest(autocomplete::Kind::User, "al".to_owned(), &[alice()], &[]);
        let _ = state.update(Message::Autocomplete(autocomplete::Message::Pick(0)));
    }

    #[test]
    fn accepting_user_inserts_display_name_pill() {
        let mut state = open();
        pick_alice(&mut state, "hi @al");
        assert_eq!(state.editor.text(), "hi Alice ");
        let pills = state.editor.decorations(PILLS);
        assert_eq!(pills.len(), 1);
        assert_eq!(pills[0].range, 3..8);
        assert!(matches!(pills[0].severity, Severity::Info));
        assert!(matches!(pills[0].stroke, Stroke::Chip));
        assert_eq!(state.pills.len(), 1);
    }

    #[test]
    fn accepting_user_without_name_inserts_id() {
        let mut state = open();
        let bob = Member {
            id: UserId::from("@bob:example.org"),
            display_name: None,
            avatar: None,
            power_level: 0,
            state: MemberState::Joined,
        };
        type_text(&mut state, "hi @bo");
        let _ = asked(&mut state);
        state.suggest(autocomplete::Kind::User, "bo".to_owned(), &[bob], &[]);
        let _ = state.update(Message::Autocomplete(autocomplete::Message::Pick(0)));
        assert_eq!(state.editor.text(), "hi @bob:example.org ");
        let pills = state.editor.decorations(PILLS);
        assert_eq!(pills.len(), 1);
        assert_eq!(pills[0].range, 3..19);
    }

    #[test]
    fn send_markdown_turns_pill_into_link() {
        let mut state = open();
        state.set_prefs(DisplayPrefs {
            use_markdown: true,
            ..DisplayPrefs::default()
        });
        pick_alice(&mut state, "hi @al");
        send(&mut state);
        let cmds = messages(&mut state);
        let [TimelineCmd::SendText { body, format, .. }] = cmds.as_slice() else {
            panic!("{cmds:?}");
        };
        assert_eq!(
            body.as_str(),
            "hi [Alice](https://matrix.to/#/@alice:example.org)"
        );
        assert_eq!(*format, TextFormat::Markdown);
    }

    #[test]
    fn send_plain_turns_pill_into_html_link() {
        let mut state = open();
        state.set_prefs(DisplayPrefs {
            use_markdown: false,
            ..DisplayPrefs::default()
        });
        pick_alice(&mut state, "a <b> @al");
        send(&mut state);
        let cmds = messages(&mut state);
        let [TimelineCmd::SendText { body, format, .. }] = cmds.as_slice() else {
            panic!("{cmds:?}");
        };
        assert_eq!(
            body.as_str(),
            "a &lt;b&gt; <a href=\"https://matrix.to/#/@alice:example.org\">Alice</a>"
        );
        assert_eq!(*format, TextFormat::Html);
    }

    #[test]
    fn send_plain_multi_line_keeps_line_breaks_next_to_pill() {
        let mut state = open();
        state.set_prefs(DisplayPrefs {
            use_markdown: false,
            ..DisplayPrefs::default()
        });
        type_text(&mut state, "a <b>");
        let _ = state.update(Message::Editor(editor::Message::Edit(Action::Edit(
            Edit::Enter,
        ))));
        pick_alice(&mut state, "b @al");
        send(&mut state);
        let cmds = messages(&mut state);
        let [TimelineCmd::SendText { body, format, .. }] = cmds.as_slice() else {
            panic!("{cmds:?}");
        };
        assert_eq!(
            body.as_str(),
            "a &lt;b&gt;<br>b <a href=\"https://matrix.to/#/@alice:example.org\">Alice</a>"
        );
        assert_eq!(*format, TextFormat::Html);
    }

    #[test]
    fn markdown_label_escapes_markup() {
        assert_eq!(markdown_label("Alice"), "Alice");
        assert_eq!(
            markdown_label(r"a*b_c`d~e[f]g\h"),
            r"a\*b\_c\`d\~e\[f\]g\\h"
        );
    }

    #[test]
    fn html_escape_escapes_markup_and_quotes() {
        assert_eq!(
            html_escape(r#"a & <b> "c""#),
            "a &amp; &lt;b&gt; &quot;c&quot;"
        );
        assert_eq!(html_text("x<\ny"), "x&lt;<br>y");
    }

    #[test]
    fn edited_pill_label_sends_plain_text() {
        let mut state = open();
        state.set_prefs(DisplayPrefs {
            use_markdown: true,
            ..DisplayPrefs::default()
        });
        pick_alice(&mut state, "hi @al");
        // The caret goes back into the label, and a letter goes in: "Alice " becomes "AlicXe ".
        for _ in 0..2 {
            let _ = state.update(Message::Editor(editor::Message::Edit(Action::Move(
                Motion::Left,
            ))));
        }
        type_text(&mut state, "X");
        send(&mut state);
        let cmds = messages(&mut state);
        let [TimelineCmd::SendText { body, format, .. }] = cmds.as_slice() else {
            panic!("{cmds:?}");
        };
        assert_eq!(body.as_str(), "hi AlicXe");
        assert_eq!(*format, TextFormat::Markdown);
    }

    #[test]
    fn send_without_pill_unchanged() {
        let mut state = open();
        state.set_prefs(DisplayPrefs {
            use_markdown: true,
            ..DisplayPrefs::default()
        });
        // The ID typed by hand is not a pill.
        type_text(&mut state, "hi @alice:example.org");
        send(&mut state);
        let cmds = messages(&mut state);
        let [TimelineCmd::SendText { body, format, .. }] = cmds.as_slice() else {
            panic!("{cmds:?}");
        };
        assert_eq!(body.as_str(), "hi @alice:example.org");
        assert_eq!(*format, TextFormat::Markdown);
    }

    #[test]
    fn pills_cleared_after_send() {
        let mut state = open();
        pick_alice(&mut state, "hi @al");
        send(&mut state);
        let _ = messages(&mut state);
        assert!(state.pills.is_empty());
        assert!(state.editor.decorations(PILLS).is_empty());
    }

    #[test]
    fn plain_format_when_markdown_off() {
        let mut state = open();
        state.set_prefs(DisplayPrefs {
            use_markdown: false,
            ..DisplayPrefs::default()
        });
        type_text(&mut state, "hi");
        send(&mut state);
        let cmds = messages(&mut state);
        assert!(
            matches!(
                cmds.as_slice(),
                [TimelineCmd::SendText {
                    format: TextFormat::Plain,
                    ..
                }]
            ),
            "{cmds:?}"
        );
    }

    #[test]
    fn no_typing_notice_when_sending_typing_off() {
        let mut state = open();
        state.set_prefs(DisplayPrefs {
            send_typing_notifications: false,
            ..DisplayPrefs::default()
        });
        type_text(&mut state, "ab");
        let cmds = timeline(&mut state);
        assert!(
            !cmds
                .iter()
                .any(|cmd| matches!(cmd, TimelineCmd::SetTyping { typing: true, .. })),
            "{cmds:?}"
        );
    }

    #[test]
    fn typing_stopped_when_pref_turns_off() {
        let mut state = open();
        type_text(&mut state, "ab");
        let _ = timeline(&mut state);
        state.set_prefs(DisplayPrefs {
            send_typing_notifications: false,
            ..DisplayPrefs::default()
        });
        let cmds = timeline(&mut state);
        let stops = cmds
            .iter()
            .filter(|cmd| matches!(cmd, TimelineCmd::SetTyping { typing: false, .. }))
            .count();
        assert_eq!(stops, 1, "{cmds:?}");
        type_text(&mut state, "c");
        assert!(
            !timeline(&mut state)
                .iter()
                .any(|cmd| matches!(cmd, TimelineCmd::SetTyping { typing: true, .. }))
        );
    }

    #[test]
    fn ctrl_enter_pref_reaches_editor() {
        let mut state = open();
        assert!(!state.editor.ctrl_enter_to_send());
        state.set_prefs(DisplayPrefs {
            ctrl_enter_to_send: true,
            ..DisplayPrefs::default()
        });
        assert!(state.editor.ctrl_enter_to_send());
    }

    #[test]
    fn thread_composer_takes_ctrl_enter_pref() {
        let mut thread = State::for_thread();
        thread.set_prefs(DisplayPrefs {
            ctrl_enter_to_send: true,
            ..DisplayPrefs::default()
        });
        assert!(thread.editor.ctrl_enter_to_send());
    }

    #[test]
    fn emoji_pref_off_closes_routing() {
        let mut state = open();
        type_text(&mut state, "hi :smi");
        assert_ne!(
            state.editor.autocomplete_routing(),
            autocomplete::Routing::Closed
        );
        state.set_prefs(DisplayPrefs {
            suggest_emoji: false,
            ..DisplayPrefs::default()
        });
        assert!(!state.autocomplete.is_open());
        assert_eq!(
            state.editor.autocomplete_routing(),
            autocomplete::Routing::Closed
        );
    }

    #[test]
    fn format_pref_waits_for_edit_end() {
        // Cancelled edit: the pref applies once the edit is gone. The message is formatted, so
        // its edit is in Markdown whatever the pref says.
        let mut state = open();
        let mine = formatted("$own", "Fine", "<strong>Fine</strong>");
        let _ = state.edit(&mine);
        state.set_prefs(DisplayPrefs {
            use_markdown: false,
            ..DisplayPrefs::default()
        });
        assert_eq!(state.editor.format(), TextFormat::Markdown);
        let _ = state.update(Message::CancelMode);
        assert_eq!(state.editor.format(), TextFormat::Plain);

        // Sent edit: the edit keeps its format, then the pref applies to the next message.
        let mut state = open();
        let _ = state.edit(&mine);
        state.set_prefs(DisplayPrefs {
            use_markdown: false,
            ..DisplayPrefs::default()
        });
        state.editor.set_text("Fine, thanks");
        send(&mut state);
        let cmds = messages(&mut state);
        assert!(
            matches!(
                cmds.as_slice(),
                [TimelineCmd::Edit {
                    format: TextFormat::Markdown,
                    ..
                }]
            ),
            "{cmds:?}"
        );
        assert_eq!(state.editor.format(), TextFormat::Plain);
        type_text(&mut state, "hi");
        send(&mut state);
        let cmds = messages(&mut state);
        assert!(
            matches!(
                cmds.as_slice(),
                [TimelineCmd::SendText {
                    format: TextFormat::Plain,
                    ..
                }]
            ),
            "{cmds:?}"
        );
    }

    #[test]
    fn mention_after_leading_spaces_gets_trailing_colon() {
        let mut state = open();
        state.set_prefs(DisplayPrefs {
            insert_trailing_colon: true,
            ..DisplayPrefs::default()
        });
        type_text(&mut state, "  @al");
        let _ = asked(&mut state);
        state.suggest(autocomplete::Kind::User, "al".to_owned(), &[alice()], &[]);
        let _ = state.update(Message::Autocomplete(autocomplete::Message::Pick(0)));
        assert_eq!(state.editor.text(), "  Alice: ");
    }

    #[test]
    fn picked_emoji_inserts_and_records_recent() {
        let mut state = open();
        type_text(&mut state, "ab");
        let _ = state.update(Message::Editor(editor::Message::Edit(Action::Move(
            Motion::Left,
        ))));
        let _ = state.update(Message::TogglePicker);
        let (emoji, glyph) = emoji_picker::data::lookup(WAVING).expect("the waving hand");
        let _ = state.update(Message::Picker(emoji_picker::Message::Pick(
            emoji_picker::Cell { emoji, glyph },
        )));
        assert_eq!(state.editor.text(), format!("a{WAVING}b"));
        assert!(state.picker.is_none(), "a pick closes the picker");
        assert_eq!(state.recent, vec![WAVING.to_owned()]);
        let saved = state.take_outbox().iter().any(|cmd| {
            matches!(
                cmd,
                Command::Settings(SettingsCmd::Set { key, .. }) if key == RECENT_KEY
            )
        });
        assert!(saved, "the recents are saved");
    }

    #[test]
    fn prefs_value_event_restores_recent_and_tone() {
        let mut state = State::default();
        state.load_prefs();
        let gets = state
            .take_outbox()
            .iter()
            .filter(|cmd| matches!(cmd, Command::Settings(SettingsCmd::Get { .. })))
            .count();
        assert_eq!(gets, 2);

        let _ = state.on_event(&Event::Settings(SettingsEvt::Value {
            request: RequestId::next(),
            key: RECENT_KEY.to_owned(),
            level: SettingLevel::Device,
            value: Some(serde_json::json!([WAVING, "not an emoji", WAVING])),
        }));
        let _ = state.on_event(&Event::Settings(SettingsEvt::Changed {
            key: TONE_KEY.to_owned(),
            level: SettingLevel::Device,
            value: Some(serde_json::json!(3)),
        }));
        assert_eq!(state.recent, vec![WAVING.to_owned()]);
        assert_eq!(state.tone, 3);

        // A value of the wrong type, or a tone out of range, keeps the saved one.
        for value in [
            serde_json::json!("loud"),
            serde_json::json!(6),
            serde_json::json!(255),
        ] {
            let _ = state.on_event(&Event::Settings(SettingsEvt::Changed {
                key: TONE_KEY.to_owned(),
                level: SettingLevel::Device,
                value: Some(value),
            }));
            assert_eq!(state.tone, 3);
        }

        // A recents value that is not a list keeps the saved recents.
        let _ = state.on_event(&Event::Settings(SettingsEvt::Changed {
            key: RECENT_KEY.to_owned(),
            level: SettingLevel::Device,
            value: Some(serde_json::json!("oops")),
        }));
        assert_eq!(state.recent, vec![WAVING.to_owned()]);
    }

    #[test]
    fn tone_change_saves_the_tone() {
        let mut state = open();
        let _ = state.update(Message::TogglePicker);
        let _ = state.update(Message::Picker(emoji_picker::Message::Tone(2)));
        assert_eq!(state.tone, 2);
        let saved = state.take_outbox().iter().any(|cmd| {
            matches!(
                cmd,
                Command::Settings(SettingsCmd::Set { key, value, .. })
                    if key.as_str() == TONE_KEY && *value == serde_json::json!(2)
            )
        });
        assert!(saved, "the tone is saved");
    }

    #[test]
    fn picked_emoji_after_a_multibyte_char_goes_after_it() {
        let mut state = open();
        type_text(&mut state, "é");
        let _ = state.update(Message::TogglePicker);
        let (emoji, glyph) = emoji_picker::data::lookup(WAVING).expect("the waving hand");
        let _ = state.update(Message::Picker(emoji_picker::Message::Pick(
            emoji_picker::Cell { emoji, glyph },
        )));
        assert_eq!(state.editor.text(), format!("é{WAVING}"));
    }

    #[test]
    fn recents_changed_while_the_picker_is_open_are_kept() {
        let mut state = open();
        type_text(&mut state, "ab");
        let _ = state.update(Message::TogglePicker);
        // Saved recents arrive while the picker is open: the picker keeps its own copy.
        let _ = state.on_event(&Event::Settings(SettingsEvt::Value {
            request: RequestId::next(),
            key: RECENT_KEY.to_owned(),
            level: SettingLevel::Device,
            value: Some(serde_json::json!([JOY])),
        }));
        let (emoji, glyph) = emoji_picker::data::lookup(WAVING).expect("the waving hand");
        let _ = state.update(Message::Picker(emoji_picker::Message::Pick(
            emoji_picker::Cell { emoji, glyph },
        )));
        assert_eq!(state.recent, vec![WAVING.to_owned(), JOY.to_owned()]);
    }

    #[test]
    fn enter_with_rows_accepts_the_row_and_does_not_send() {
        let mut state = open();
        type_text(&mut state, "hi @al");
        let _ = asked(&mut state);
        state.suggest(autocomplete::Kind::User, "al".to_owned(), &[alice()], &[]);
        let _ = state.update(Message::Editor(editor::Message::Autocomplete(
            autocomplete::Key::Accept,
        )));
        assert_eq!(state.editor.text(), "hi Alice ");
        assert!(messages(&mut state).is_empty());
    }

    #[test]
    fn send_with_rows_accepts_the_row_and_does_not_send() {
        let mut state = open();
        type_text(&mut state, "hi @al");
        let _ = asked(&mut state);
        state.suggest(autocomplete::Kind::User, "al".to_owned(), &[alice()], &[]);
        send(&mut state);
        assert_eq!(state.editor.text(), "hi Alice ");
        assert!(messages(&mut state).is_empty());
    }

    #[test]
    fn accepting_a_row_raises_no_suggest_intent() {
        let mut state = open();
        type_text(&mut state, "hi @al");
        let _ = asked(&mut state);
        state.suggest(autocomplete::Kind::User, "al".to_owned(), &[alice()], &[]);
        let _ = state.update(Message::Autocomplete(autocomplete::Message::Pick(0)));
        assert!(asked(&mut state).is_empty());
    }

    #[test]
    fn escape_keeps_the_popup_closed_while_typing_in_the_same_token() {
        let mut state = open();
        type_text(&mut state, "@al");
        assert!(state.autocomplete.is_open());
        let _ = state.update(Message::Editor(editor::Message::Autocomplete(
            autocomplete::Key::Dismiss,
        )));
        assert!(!state.autocomplete.is_open());
        type_text(&mut state, "i");
        assert!(!state.autocomplete.is_open());
    }

    #[test]
    fn set_room_closes_picker() {
        let mut state = open();
        type_text(&mut state, "@al");
        let _ = state.update(Message::TogglePicker);
        assert!(state.picker.is_some());
        state.set_room(Some(RoomId::from("!other:example.org")));
        assert!(state.picker.is_none());
        assert!(!state.autocomplete.is_open());
    }

    #[test]
    fn attach_hidden_in_edit_mode() {
        let mut state = open();
        assert!(state.can_attach());
        let _ = state.reply_to(&event("$alice", "@alice:example.org", "Hi", false));
        assert!(state.can_attach(), "a reply keeps the attach button");
        let _ = state.edit(&event("$own", "@em:example.org", "Fine", true));
        assert!(!state.can_attach());
        let _ = state.update(Message::ToggleAttachMenu);
        assert!(!state.attach_open, "the menu does not open in an edit");
    }

    #[test]
    fn attach_in_thread_mode_offers_polls_only() {
        let mut state = open();
        state.set_thread(Some(room()), Some(EventId::from("$root")));
        assert!(state.can_attach());
        let _ = state.update(Message::ToggleAttachMenu);
        assert!(state.attach_open, "the menu opens in a thread");
        let _ = state.update(Message::CreatePoll);
        let intents = state.take_intents();
        assert!(
            matches!(intents.as_slice(), [Intent::CreatePoll]),
            "the poll is offered in a thread: {intents:?}"
        );
    }

    #[test]
    fn submit_closes_attach_menu() {
        let mut state = open();
        let _ = state.update(Message::ToggleAttachMenu);
        assert!(state.attach_open);
        type_text(&mut state, "hi");
        send(&mut state);
        assert!(!state.attach_open);
    }

    #[test]
    fn composer_default_uses_room_editor_id() {
        assert_eq!(State::default().editor.id(), editor::editor_id());
        assert_eq!(
            State::default().picker_field,
            emoji_picker::field_id(),
            "the room picker keeps its search field id"
        );
    }

    #[test]
    fn thread_composer_has_its_own_editor_id() {
        let thread = State::for_thread();
        assert_eq!(thread.editor.id(), Id::new("thread.composer.input"));
        assert_ne!(thread.editor.id(), State::default().editor.id());
    }

    #[test]
    fn thread_composer_returns_focus_task_after_emoji_pick() {
        let mut state = State::for_thread();
        state.set_thread(Some(room()), Some(EventId::from("$root")));
        let opened = state.update(Message::TogglePicker);
        assert!(
            opened.units() > 0,
            "opening the picker focuses its search field"
        );
        let (emoji, glyph) = emoji_picker::data::lookup(WAVING).expect("the waving hand");
        let picked = state.update(Message::Picker(emoji_picker::Message::Pick(
            emoji_picker::Cell { emoji, glyph },
        )));
        assert!(state.picker.is_none(), "a pick closes the picker");
        assert!(picked.units() > 0, "a pick focuses the thread editor again");
    }

    #[test]
    fn thread_composer_returns_focus_task_after_closing_the_picker() {
        let mut state = State::for_thread();
        state.set_thread(Some(room()), Some(EventId::from("$root")));
        let _ = state.update(Message::TogglePicker);
        let closed = state.update(Message::TogglePicker);
        assert!(state.picker.is_none());
        assert!(
            closed.units() > 0,
            "closing the picker focuses the thread editor"
        );
    }

    #[test]
    fn emoji_button_opens_the_picker_popover() {
        let mut state = open();
        let _ = state.update(Message::TogglePicker);
        assert!(state.picker.is_some(), "the emoji button opens the picker");
        let _ = state.update(Message::TogglePicker);
        assert!(state.picker.is_none(), "a second press closes it");
    }

    #[test]
    fn popover_close_closes_the_picker_without_moving_focus() {
        let mut state = open();
        let _ = state.update(Message::TogglePicker);
        let closed = state.update(Message::PickerClose);
        assert!(state.picker.is_none(), "a press outside closes the picker");
        assert_eq!(
            closed.units(),
            0,
            "a press outside keeps the focus where the press put it"
        );
    }

    #[test]
    fn escape_closes_the_picker_and_returns_focus_to_the_editor() {
        let mut state = open();
        let _ = state.update(Message::TogglePicker);
        let _ = state.update(Message::PickerClose);
        // The picker's own Escape arrives after the popover closed: the editor gets the focus.
        let escaped = state.update(Message::Picker(emoji_picker::Message::Escape));
        assert!(state.picker.is_none());
        assert!(escaped.units() > 0, "Escape focuses the editor again");
    }

    #[test]
    fn popover_close_is_ignored_while_no_picker_is_open() {
        let mut state = open();
        let closed = state.update(Message::PickerClose);
        assert!(state.picker.is_none());
        assert_eq!(closed.units(), 0);
    }

    #[test]
    fn thread_emoji_picker_has_its_own_field_id() {
        let mut state = State::for_thread();
        state.set_thread(Some(room()), Some(EventId::from("$root")));
        let _ = state.update(Message::TogglePicker);
        let picker = state.picker.as_ref().expect("the picker is open");
        assert_eq!(picker.field_id(), Id::new("thread.emoji_picker.search"));
        assert_ne!(picker.field_id(), emoji_picker::field_id());
    }

    #[test]
    fn set_thread_same_thread_keeps_draft() {
        let mut state = open();
        state.set_thread(Some(room()), Some(EventId::from("$root")));
        let _ = state.reply_to(&event("$inside", "@alice:example.org", "Hi", false));
        type_text(&mut state, "draft");
        state.set_thread(Some(room()), Some(EventId::from("$root")));
        assert_eq!(state.editor.text(), "draft");
        assert!(matches!(state.mode, Mode::Reply { .. }), "{:?}", state.mode);
        assert_eq!(state.thread(), Some(&EventId::from("$root")));
    }

    #[test]
    fn entering_a_thread_closes_attach_menu() {
        let mut state = open();
        let _ = state.update(Message::ToggleAttachMenu);
        state.set_thread(Some(room()), Some(EventId::from("$root")));
        state.set_thread(Some(room()), None);
        assert!(
            !state.attach_open,
            "the menu does not come back after a thread"
        );
    }

    #[test]
    fn excerpt_keeps_the_first_line_and_cuts_it() {
        assert_eq!(excerpt("first\nsecond"), "first");
        assert_eq!(excerpt(""), "");
        let long = "x".repeat(EXCERPT_CHARS + 5);
        assert_eq!(excerpt(&long).chars().count(), EXCERPT_CHARS + 1);
    }

    #[test]
    fn formatting_button_toggles_bar() {
        let mut state = open();
        assert!(!state.show_formatting, "the bar starts hidden");
        let _ = state.update(Message::ToggleFormatting);
        assert!(state.show_formatting);
        let _ = state.update(Message::ToggleFormatting);
        assert!(!state.show_formatting);
    }

    /// Selects the `count` characters before the caret.
    fn select_left(state: &mut State, count: usize) {
        for _ in 0..count {
            let _ = state.update(Message::Editor(editor::Message::Edit(Action::Select(
                Motion::Left,
            ))));
        }
    }

    #[test]
    fn format_bar_appears_on_a_selection_in_markdown_mode() {
        let mut state = open();
        type_text(&mut state, "say hello");
        assert!(!state.format_bar_shown(), "no selection, no bar");

        select_left(&mut state, 5);
        assert!(state.format_bar_shown());

        let _ = state.update(Message::Editor(editor::Message::Edit(Action::Move(
            Motion::Right,
        ))));
        assert!(!state.format_bar_shown(), "the bar goes with the selection");
    }

    #[test]
    fn format_bar_on_a_selection_stays_out_of_rich_mode() {
        let mut state = open();
        type_text(&mut state, "say hello");
        state.editor.set_rich(true);
        select_left(&mut state, 5);
        assert!(
            !state.format_bar_shown(),
            "the rich bar only shows with the toggle"
        );

        let _ = state.update(Message::ToggleFormatting);
        assert!(state.format_bar_shown());
    }

    #[test]
    fn formatting_toggle_shows_the_bar_without_a_selection() {
        let mut state = open();
        type_text(&mut state, "say hello");
        let _ = state.update(Message::ToggleFormatting);
        assert!(state.format_bar_shown());
        let _ = state.update(Message::ToggleFormatting);
        assert!(!state.format_bar_shown());
    }

    #[test]
    fn format_message_applies_to_the_selection() {
        let mut state = open();
        type_text(&mut state, "say hello");
        for _ in 0..5 {
            let _ = state.update(Message::Editor(editor::Message::Edit(Action::Select(
                Motion::Left,
            ))));
        }
        let _ = state.update(Message::Format(FormatAction::Bold));
        assert_eq!(state.editor.text(), "say **hello**");
    }

    /// The draft commands in the outbox, saves and loads, typing notices left out.
    fn drafts(state: &mut State) -> Vec<TimelineCmd> {
        timeline(state)
            .into_iter()
            .filter(|cmd| {
                matches!(
                    cmd,
                    TimelineCmd::SaveDraft { .. } | TimelineCmd::LoadDraft { .. }
                )
            })
            .collect()
    }

    /// The request of the draft load queued last. Drains the outbox.
    fn load_request(state: &mut State) -> RequestId {
        timeline(state)
            .iter()
            .rev()
            .find_map(|cmd| match cmd {
                TimelineCmd::LoadDraft { request, .. } => Some(*request),
                _ => None,
            })
            .expect("a draft load was queued")
    }

    /// The answer of the core to the draft load `request` of the room `room`.
    fn draft_answer(
        request: RequestId,
        room: &RoomId,
        thread: Option<EventId>,
        draft: Option<Draft>,
    ) -> Event {
        Event::Timeline(TimelineEvt::Draft {
            request,
            room: room.clone(),
            thread,
            draft,
        })
    }

    fn new_message(text: &str) -> Draft {
        Draft {
            text: text.to_owned(),
            html: None,
            kind: DraftKind::NewMessage,
            attachments: Vec::new(),
        }
    }

    #[test]
    fn switching_room_saves_draft_of_old_room() {
        let mut state = open();
        type_text(&mut state, "hello");
        let _ = timeline(&mut state);
        let other = RoomId::from("!other:example.org");
        state.set_room(Some(other.clone()));
        let cmds = drafts(&mut state);
        assert!(
            cmds.iter().any(|cmd| matches!(
                cmd,
                TimelineCmd::SaveDraft { room: sent, thread: None, draft: Some(draft) }
                    if *sent == room() && *draft == new_message("hello")
            )),
            "{cmds:?}"
        );
    }

    #[test]
    fn switching_room_with_empty_editor_clears_draft() {
        let mut state = open();
        let _ = timeline(&mut state);
        state.set_room(Some(RoomId::from("!other:example.org")));
        let cmds = drafts(&mut state);
        assert!(
            cmds.iter().any(|cmd| matches!(
                cmd,
                TimelineCmd::SaveDraft { room: sent, draft: None, .. } if *sent == room()
            )),
            "{cmds:?}"
        );
    }

    #[test]
    fn opening_room_loads_its_draft() {
        let mut state = State::default();
        state.set_room(Some(room()));
        let cmds = drafts(&mut state);
        assert!(
            matches!(
                cmds.as_slice(),
                [TimelineCmd::LoadDraft { room: sent, thread: None, .. }] if *sent == room()
            ),
            "{cmds:?}"
        );
    }

    #[test]
    fn loaded_draft_fills_empty_editor() {
        let mut state = State::default();
        state.set_room(Some(room()));
        let request = load_request(&mut state);
        let _ = state.on_event(&draft_answer(
            request,
            &room(),
            None,
            Some(new_message("half written")),
        ));
        assert_eq!(state.editor.text(), "half written");
        assert_eq!(state.take_pending_reply(), None);
    }

    /// The draft of the open pair saved last, if any. Drains the outbox.
    fn saved_draft(state: &mut State) -> Option<Draft> {
        state
            .take_outbox()
            .into_iter()
            .filter_map(|cmd| match cmd {
                Command::Timeline(TimelineCmd::SaveDraft { draft, .. }) => Some(draft),
                _ => None,
            })
            .next_back()
            .expect("a draft save was queued")
    }

    /// The notice that the draft files are not kept, among the intents.
    fn too_big_notices(intents: &[Intent]) -> usize {
        let notice = t!("w11-draft-files-too-big");
        intents
            .iter()
            .filter(|intent| matches!(intent, Intent::Notify(text) if *text == notice))
            .count()
    }

    #[test]
    fn save_carries_the_files() {
        let mut state = open();
        type_text(&mut state, "hello");
        let _ = state.add_attachment(Attachment::new("a.txt", "text/plain", vec![1, 2]));
        state.save_now();
        let draft = saved_draft(&mut state).expect("a draft");
        assert_eq!(draft.text, "hello");
        assert_eq!(
            draft.attachments,
            vec![DraftFile {
                name: "a.txt".to_owned(),
                mime: "text/plain".to_owned(),
                data: vec![1, 2],
            }]
        );
    }

    #[test]
    fn files_only_draft_is_kept() {
        let mut state = open();
        let _ = state.add_attachment(Attachment::new("a.txt", "text/plain", vec![1]));
        state.save_now();
        let draft = saved_draft(&mut state).expect("a draft with the file");
        assert!(draft.text.is_empty());
        assert_eq!(draft.kind, DraftKind::NewMessage);
        assert_eq!(draft.attachments.len(), 1);
    }

    #[test]
    fn draft_over_the_files_limit_saves_text_only_and_notifies_once() {
        const HALF: usize = 11 * 1024 * 1024;
        let mut state = open();
        type_text(&mut state, "hello");
        let _ = state.add_attachment(Attachment::new(
            "a.bin",
            "application/octet-stream",
            vec![0; HALF],
        ));
        let _ = state.add_attachment(Attachment::new(
            "b.bin",
            "application/octet-stream",
            vec![0; HALF],
        ));
        state.save_now();
        let draft = saved_draft(&mut state).expect("a draft");
        assert_eq!(draft.text, "hello");
        assert!(draft.attachments.is_empty());
        assert_eq!(too_big_notices(&state.take_intents()), 1);

        // The notice is shown once for this composer, not on each save.
        state.save_now();
        let _ = saved_draft(&mut state);
        assert_eq!(too_big_notices(&state.take_intents()), 0);
    }

    #[test]
    fn draft_over_the_files_limit_without_text_is_cleared() {
        const HALF: usize = 11 * 1024 * 1024;
        let mut state = open();
        let _ = state.add_attachment(Attachment::new(
            "a.bin",
            "application/octet-stream",
            vec![0; HALF],
        ));
        let _ = state.add_attachment(Attachment::new(
            "b.bin",
            "application/octet-stream",
            vec![0; HALF],
        ));
        state.save_now();
        assert_eq!(saved_draft(&mut state), None);
        assert_eq!(too_big_notices(&state.take_intents()), 1);
    }

    #[test]
    fn loaded_draft_restores_the_files() {
        let mut state = State::default();
        state.set_room(Some(room()));
        let request = load_request(&mut state);
        let draft = Draft {
            text: "see attached".to_owned(),
            html: None,
            kind: DraftKind::NewMessage,
            attachments: vec![DraftFile {
                name: "a.txt".to_owned(),
                mime: "text/plain".to_owned(),
                data: vec![1, 2],
            }],
        };
        let _ = state.on_event(&draft_answer(request, &room(), None, Some(draft)));
        assert_eq!(state.editor.text(), "see attached");
        let attachments = state.editor.attachments();
        assert_eq!(attachments.len(), 1);
        assert_eq!(attachments[0].name, "a.txt");
        assert_eq!(attachments[0].mime, "text/plain");
        assert_eq!(attachments[0].data.as_slice(), &[1, 2]);
    }

    #[test]
    fn loaded_draft_ignored_when_user_typed() {
        let mut state = State::default();
        state.set_room(Some(room()));
        let request = load_request(&mut state);
        type_text(&mut state, "mine");
        let _ = state.on_event(&draft_answer(
            request,
            &room(),
            None,
            Some(new_message("stored")),
        ));
        assert_eq!(state.editor.text(), "mine");
    }

    #[test]
    fn loaded_draft_ignored_when_stale_request() {
        let mut state = State::default();
        state.set_room(Some(room()));
        let stale = load_request(&mut state);
        let other = RoomId::from("!other:example.org");
        state.set_room(Some(other.clone()));
        let current = load_request(&mut state);

        let _ = state.on_event(&draft_answer(
            stale,
            &room(),
            None,
            Some(new_message("old room")),
        ));
        assert!(state.editor.is_empty());

        let _ = state.on_event(&draft_answer(
            current,
            &other,
            None,
            Some(new_message("new room")),
        ));
        assert_eq!(state.editor.text(), "new room");
    }

    #[test]
    fn reply_draft_sets_pending_reply() {
        let mut state = State::default();
        state.set_room(Some(room()));
        let request = load_request(&mut state);
        let draft = Draft {
            text: "fine".to_owned(),
            html: None,
            kind: DraftKind::Reply(EventId::from("$alice")),
            attachments: Vec::new(),
        };
        let _ = state.on_event(&draft_answer(request, &room(), None, Some(draft)));
        assert_eq!(state.editor.text(), "fine");
        assert_eq!(state.take_pending_reply(), Some(EventId::from("$alice")));
        assert_eq!(state.take_pending_reply(), None);
    }

    #[test]
    fn edit_mode_saves_no_draft() {
        let mut state = open();
        let _ = state.edit(&event("$own", "@em:example.org", "Fine", true));
        let _ = timeline(&mut state);
        state.set_room(Some(RoomId::from("!other:example.org")));
        let cmds = drafts(&mut state);
        assert!(
            !cmds
                .iter()
                .any(|cmd| matches!(cmd, TimelineCmd::SaveDraft { .. })),
            "{cmds:?}"
        );
    }

    #[test]
    fn send_clears_draft() {
        let mut state = open();
        type_text(&mut state, "hi");
        let _ = timeline(&mut state);
        send(&mut state);
        let cmds = timeline(&mut state);
        assert!(
            cmds.iter().any(|cmd| matches!(
                cmd,
                TimelineCmd::SaveDraft { room: sent, thread: None, draft: None } if *sent == room()
            )),
            "{cmds:?}"
        );
        assert!(
            cmds.iter()
                .any(|cmd| matches!(cmd, TimelineCmd::SendText { .. })),
            "{cmds:?}"
        );
    }

    #[test]
    fn thread_switch_saves_thread_draft() {
        let mut state = open();
        state.set_thread(Some(room()), Some(EventId::from("$root")));
        type_text(&mut state, "in thread");
        let _ = timeline(&mut state);
        state.set_thread(Some(room()), Some(EventId::from("$other")));
        assert!(state.editor.is_empty());
        let cmds = drafts(&mut state);
        assert!(
            cmds.iter().any(|cmd| matches!(
                cmd,
                TimelineCmd::SaveDraft { room: sent, thread: Some(root), draft: Some(draft) }
                    if *sent == room() && *root == EventId::from("$root")
                        && *draft == new_message("in thread")
            )),
            "{cmds:?}"
        );
        assert!(
            cmds.iter().any(|cmd| matches!(
                cmd,
                TimelineCmd::LoadDraft { room: sent, thread: Some(root), .. }
                    if *sent == room() && *root == EventId::from("$other")
            )),
            "{cmds:?}"
        );
    }

    #[test]
    fn unknown_command_shows_error_and_keeps_text() {
        let mut state = open();
        type_text(&mut state, "/frobnicate now");
        send(&mut state);
        assert!(messages(&mut state).is_empty());
        assert_eq!(state.editor.text(), "/frobnicate now");
        assert_eq!(
            state.command_error,
            Some(CommandError::Unknown("frobnicate".to_owned()))
        );
        // Changing the text clears the error.
        type_text(&mut state, "!");
        assert_eq!(state.command_error, None);
    }

    #[test]
    fn send_as_message_sends_unparsed() {
        let mut state = open();
        type_text(&mut state, "/frobnicate now");
        send(&mut state);
        let _ = state.update(Message::SendAsMessage);
        let cmds = messages(&mut state);
        assert!(
            matches!(
                cmds.as_slice(),
                [TimelineCmd::SendText { body, kind: TextKind::Text, .. }]
                    if body == "/frobnicate now"
            ),
            "{cmds:?}"
        );
        assert!(state.editor.is_empty());
        assert_eq!(state.command_error, None);
        assert!(!state.send_unparsed);
    }

    #[test]
    fn invalid_command_shows_usage_and_keeps_text() {
        let mut state = open();
        // "/ban bob": `bob` is no user ID. (A bare "/nick" would first accept the open row.)
        type_text(&mut state, "/ban bob");
        send(&mut state);
        assert!(messages(&mut state).is_empty());
        assert_eq!(state.editor.text(), "/ban bob");
        assert!(matches!(
            state.command_error,
            Some(CommandError::Invalid(_))
        ));
    }

    #[test]
    fn room_command_runs_and_clears() {
        let mut state = open();
        type_text(&mut state, "/topic all hands");
        send(&mut state);
        let outbox = state.take_outbox();
        assert!(
            outbox.iter().any(|cmd| matches!(
                cmd,
                Command::Rooms(RoomsCmd::SetRoomTopic { topic, .. }) if topic == "all hands"
            )),
            "{outbox:?}"
        );
        assert!(
            outbox.iter().any(|cmd| matches!(
                cmd,
                Command::Timeline(TimelineCmd::SaveDraft { draft: None, .. })
            )),
            "{outbox:?}"
        );
        assert!(state.editor.is_empty());
        assert_eq!(state.command_error, None);
    }

    #[test]
    fn roomavatar_queues_pick_room_avatar_intent() {
        let mut state = open();
        // The space closes the command popup, so Enter sends instead of picking a row.
        type_text(&mut state, "/roomavatar ");
        send(&mut state);
        assert!(matches!(
            state.take_intents().as_slice(),
            [Intent::PickRoomAvatar(picked)] if *picked == room()
        ));
        assert!(state.editor.is_empty());
        assert_eq!(state.command_error, None);
    }

    #[test]
    fn roomavatar_with_mxc_queues_set_room_avatar_url_intent() {
        let mut state = open();
        type_text(&mut state, "/roomavatar mxc://example.org/abc");
        send(&mut state);
        assert!(matches!(
            state.take_intents().as_slice(),
            [Intent::SetRoomAvatarUrl { room: sent, url }]
                if *sent == room() && url.as_str() == "mxc://example.org/abc"
        ));
        assert!(state.editor.is_empty());
        assert_eq!(state.command_error, None);
    }

    #[test]
    fn roomavatar_with_a_bad_url_shows_usage_and_keeps_text() {
        let mut state = open();
        type_text(&mut state, "/roomavatar cat.png");
        send(&mut state);
        assert!(state.take_intents().is_empty());
        assert!(!state.editor.is_empty());
        assert!(matches!(
            state.command_error,
            Some(CommandError::Invalid(_))
        ));
    }

    #[test]
    fn help_queues_show_help_intent() {
        let mut state = open();
        // The space closes the command popup, so Enter sends instead of picking a row.
        type_text(&mut state, "/help ");
        send(&mut state);
        assert!(matches!(
            state.take_intents().as_slice(),
            [Intent::ShowHelp]
        ));
        assert!(state.editor.is_empty());
        assert_eq!(state.command_error, None);
    }

    #[test]
    fn edit_mode_does_not_parse() {
        let mut state = open();
        let mine = event("$own", "@em:example.org", "Fine", true);
        let _ = state.edit(&mine);
        state.editor.set_text("/shrug");
        send(&mut state);
        let cmds = messages(&mut state);
        assert!(
            matches!(
                cmds.as_slice(),
                [TimelineCmd::Edit { body, .. }] if body == "/shrug"
            ),
            "{cmds:?}"
        );
    }

    #[test]
    fn rich_toggle_switches_mode() {
        let mut state = open();
        assert!(!state.editor.is_rich());
        let _ = state.update(Message::ToggleRich);
        assert!(state.editor.is_rich());
        let _ = state.update(Message::ToggleRich);
        assert!(!state.editor.is_rich());
    }

    #[test]
    fn rich_format_button_applies_bold() {
        let mut state = open();
        let _ = state.update(Message::ToggleRich);
        type_text(&mut state, "hi");
        let _ = state.update(Message::Editor(editor::Message::Edit(Action::Select(
            Motion::Left,
        ))));
        let _ = state.update(Message::RichFormat(RichAction::Bold));
        let html = state.editor.rich_html().unwrap_or_default();
        assert!(html.contains("<strong>") || html.contains("<b>"), "{html}");
    }

    #[test]
    fn rich_send_emits_html_text_command() {
        let mut state = open();
        let _ = state.update(Message::ToggleRich);
        type_text(&mut state, "hi");
        send(&mut state);
        let cmds = messages(&mut state);
        assert!(
            matches!(
                cmds.as_slice(),
                [TimelineCmd::SendText { body, format: TextFormat::Html, kind: TextKind::Text, .. }]
                    if body.contains("hi")
            ),
            "{cmds:?}"
        );
    }

    #[test]
    fn rich_send_skips_slash_commands() {
        let mut state = open();
        let _ = state.update(Message::ToggleRich);
        type_text(&mut state, "/shrug now");
        send(&mut state);
        let cmds = messages(&mut state);
        assert!(
            matches!(
                cmds.as_slice(),
                [TimelineCmd::SendText { body, format: TextFormat::Html, .. }]
                    if body.contains("/shrug now")
            ),
            "{cmds:?}"
        );
    }

    #[test]
    fn rich_draft_saves_html() {
        let mut state = open();
        let _ = state.update(Message::ToggleRich);
        type_text(&mut state, "hi");
        let _ = timeline(&mut state);
        state.set_room(Some(RoomId::from("!other:example.org")));
        let draft = saved_draft(&mut state).expect("the draft has text");
        assert_eq!(draft.text, "hi");
        assert!(
            draft
                .html
                .as_deref()
                .is_some_and(|html| html.contains("hi")),
            "{draft:?}"
        );
    }

    #[test]
    fn rich_draft_restores_rich_mode() {
        let mut state = State::default();
        state.set_room(Some(room()));
        let request = load_request(&mut state);
        let draft = Draft {
            text: "hi".to_owned(),
            html: Some("<strong>hi</strong>".to_owned()),
            kind: DraftKind::NewMessage,
            attachments: Vec::new(),
        };
        let _ = state.on_event(&draft_answer(request, &room(), None, Some(draft)));
        assert!(state.editor.is_rich());
        assert_eq!(state.editor.text(), "hi");
    }

    #[test]
    fn rich_draft_invalid_html_falls_back_to_text() {
        let mut state = State::default();
        state.set_room(Some(room()));
        let request = load_request(&mut state);
        let draft = Draft {
            text: "hi".to_owned(),
            html: Some("a</span>".to_owned()),
            kind: DraftKind::NewMessage,
            attachments: Vec::new(),
        };
        let _ = state.on_event(&draft_answer(request, &room(), None, Some(draft)));
        assert!(!state.editor.is_rich());
        assert_eq!(state.editor.text(), "hi");
    }

    #[test]
    fn rich_edit_loads_formatted_html() {
        let mut state = open();
        let _ = state.update(Message::ToggleRich);
        let _ = state.edit(&formatted("$own", "hi", "<strong>hi</strong>"));
        assert!(state.editor.is_rich());
        assert_eq!(state.editor.text(), "hi");
        let html = state.editor.rich_html().unwrap_or_default();
        assert!(html.contains("hi"), "{html}");
    }

    #[test]
    fn markdown_default_unchanged() {
        let mut state = open();
        assert!(!state.editor.is_rich());
        type_text(&mut state, "**hi**");
        send(&mut state);
        let cmds = messages(&mut state);
        assert!(
            matches!(
                cmds.as_slice(),
                [TimelineCmd::SendText { body, format: TextFormat::Markdown, .. }]
                    if body == "**hi**"
            ),
            "{cmds:?}"
        );
    }

    #[test]
    fn rich_edit_of_a_plain_message_keeps_its_format() {
        let mut state = open();
        let _ = state.update(Message::ToggleRich);
        let _ = state.edit(&event("$own", "@em:example.org", "Fine", true));
        assert!(!state.editor.is_rich());
        assert_eq!(state.editor.text(), "Fine");
        send(&mut state);
        let cmds = messages(&mut state);
        assert!(
            matches!(
                cmds.as_slice(),
                [TimelineCmd::Edit { body, format: TextFormat::Plain, .. }] if body == "Fine"
            ),
            "{cmds:?}"
        );
    }

    #[test]
    fn markdown_draft_restores_as_markdown_in_a_rich_session() {
        let mut state = State::default();
        let _ = state.update(Message::ToggleRich);
        state.set_room(Some(room()));
        let request = load_request(&mut state);
        let draft = Draft {
            text: "**hi**".to_owned(),
            html: None,
            kind: DraftKind::NewMessage,
            attachments: Vec::new(),
        };
        let _ = state.on_event(&draft_answer(request, &room(), None, Some(draft)));
        assert!(!state.editor.is_rich());
        assert_eq!(state.editor.text(), "**hi**");
    }

    #[test]
    fn invalid_html_draft_restores_as_plain_text_in_a_rich_session() {
        let mut state = State::default();
        let _ = state.update(Message::ToggleRich);
        state.set_room(Some(room()));
        let request = load_request(&mut state);
        let draft = Draft {
            text: "hi".to_owned(),
            html: Some("a</span>".to_owned()),
            kind: DraftKind::NewMessage,
            attachments: Vec::new(),
        };
        let _ = state.on_event(&draft_answer(request, &room(), None, Some(draft)));
        assert!(!state.editor.is_rich());
        assert_eq!(state.editor.text(), "hi");
    }

    /// A checker that marks the words `teh` and `wrold` of any text.
    fn checker() -> Arc<SpellChecker> {
        Arc::new(|text: &str| {
            ["teh", "wrold"]
                .iter()
                .filter_map(|word| text.find(word).map(|at| at..at + word.len()))
                .collect()
        })
    }

    #[test]
    fn spelling_marks_the_words_the_checker_returns() {
        let mut state = open();
        state.set_spell_checker(Some(checker()));
        state.editor.set_text("teh cat wrold");
        state.recheck_spelling();
        assert_eq!(state.spelled_ranges(), vec![0..3, 8..13]);
        let first = &state.editor.decorations(SPELLING)[0];
        assert_eq!(first.severity, Severity::Error);
        assert_eq!(first.stroke, Stroke::Squiggly);
    }

    #[test]
    fn spelling_skips_pills() {
        let mut state = open();
        state.set_spell_checker(Some(checker()));
        state.editor.set_text("hi Bob teh");
        state.add_pill(3..6, "@bob:example.org", "Bob");
        state.set_spell_checker(Some(Arc::new(|_: &str| vec![3..6, 7..10])));
        assert_eq!(state.spelled_ranges(), vec![7..10]);
    }

    #[test]
    fn spelling_cleared_without_checker() {
        let mut state = open();
        state.set_spell_checker(Some(checker()));
        state.editor.set_text("teh");
        state.recheck_spelling();
        assert_eq!(state.spelled_ranges(), vec![0..3]);
        state.set_spell_checker(None);
        assert!(state.spelled_ranges().is_empty());
    }

    /// A composer open on "teh cat", with `checker` underlining "teh" (id 0 in [`SPELLING`]) and
    /// `suggester` offering the replacements of the click.
    fn spelled(suggester: Arc<SpellSuggester>) -> State {
        let mut state = open();
        state.set_spell_checker(Some(checker()));
        state.set_spell_suggester(Some(suggester));
        state.editor.set_text("teh cat");
        state.recheck_spelling();
        state
    }

    /// The window rectangle of a clicked word.
    fn anchor() -> Rectangle {
        Rectangle::new(Point::new(10.0, 20.0), iced::Size::new(30.0, 12.0))
    }

    /// The click on the misspelled word `id` of [`SPELLING`].
    fn click(state: &mut State, source: &'static str, id: u64) {
        state.on_out(Out::DecorationClicked {
            source,
            id,
            anchor: anchor(),
        });
    }

    #[test]
    fn misspelled_click_opens_suggestions() {
        let suggester: Arc<SpellSuggester> = Arc::new(|word: &str, limit: usize| -> Vec<String> {
            (0..limit + 2).map(|i| format!("{word}-{i}")).collect()
        });
        let mut state = spelled(suggester);
        click(&mut state, SPELLING, 0);
        let popup = state.spelling_popup.as_ref().expect("the popover opens");
        assert_eq!(popup.word, "teh");
        assert_eq!(popup.range, 0..3);
        assert_eq!(popup.anchor, anchor());
        assert_eq!(popup.suggestions.len(), SPELL_SUGGESTIONS);
        assert_eq!(popup.suggestions[0], "teh-0");
    }

    #[test]
    fn suggestion_pick_replaces_word() {
        let suggester: Arc<SpellSuggester> =
            Arc::new(|_: &str, _: usize| vec!["the".to_owned(), "ten".to_owned()]);
        let mut state = spelled(suggester);
        click(&mut state, SPELLING, 0);
        let generation = state.draft_generation;
        let _ = state.update(Message::SpellingPick(0));
        assert_eq!(state.editor.text(), "the cat");
        assert_eq!(
            state.editor.caret_byte(),
            3,
            "the caret stays after the word"
        );
        assert!(state.spelling_popup.is_none());
        assert_ne!(
            state.draft_generation, generation,
            "the draft save is scheduled"
        );
    }

    #[test]
    fn no_suggestions_shows_empty_popup() {
        let suggester: Arc<SpellSuggester> = Arc::new(|_: &str, _: usize| Vec::new());
        let mut state = spelled(suggester);
        click(&mut state, SPELLING, 0);
        let popup = state.spelling_popup.as_ref().expect("the popover opens");
        assert!(popup.suggestions.is_empty());
        assert!(
            matches!(
                spelling_items(popup).as_slice(),
                [menu::Item::Header(label)] if *label == t!("w11-spell-no-suggestions")
            ),
            "the popover says that there is no suggestion"
        );
    }

    #[test]
    fn stale_range_pick_only_closes() {
        let suggester: Arc<SpellSuggester> = Arc::new(|_: &str, _: usize| vec!["the".to_owned()]);
        let mut state = spelled(suggester);
        click(&mut state, SPELLING, 0);
        // The text moved on under the open popover: "teh" is no longer at 0..3.
        state.editor.set_text("cat teh");
        let _ = state.update(Message::SpellingPick(0));
        assert_eq!(state.editor.text(), "cat teh");
        assert!(state.spelling_popup.is_none());
    }

    #[test]
    fn text_change_closes_spelling_popup() {
        let suggester: Arc<SpellSuggester> = Arc::new(|_: &str, _: usize| vec!["the".to_owned()]);
        let mut state = spelled(suggester);
        click(&mut state, SPELLING, 0);
        assert!(state.spelling_popup.is_some());
        type_text(&mut state, "x");
        assert!(state.spelling_popup.is_none());
    }

    #[test]
    fn other_decoration_click_opens_nothing() {
        let suggester: Arc<SpellSuggester> = Arc::new(|_: &str, _: usize| vec!["the".to_owned()]);
        let mut state = spelled(suggester);
        click(&mut state, PILLS, 0);
        assert!(state.spelling_popup.is_none());
    }

    /// The source of the Autocorrect mod's decorations.
    const AUTOCORRECT: &str = extras::autocorrect::SOURCE;

    /// An external decoration of the Autocorrect source, a spelling mistake.
    fn external(id: u64, range: Range<usize>) -> crate::widgets::composer::Decoration {
        crate::widgets::composer::Decoration {
            id,
            range,
            severity: crate::widgets::composer::Severity::Error,
            stroke: crate::widgets::composer::Stroke::Squiggly,
            tooltip: None,
        }
    }

    #[test]
    fn external_decorations_apply_only_to_the_checked_text() {
        let mut state = open();
        state.editor.set_text("teh cat");
        state.set_external_decorations(AUTOCORRECT, "teh cat", vec![external(0, 0..3)]);
        assert_eq!(state.editor.decorations(AUTOCORRECT).len(), 1);
        // The text moved on: the source's decorations are cleared, not shown on the wrong text.
        state.set_external_decorations(AUTOCORRECT, "teh dog", vec![external(0, 0..3)]);
        assert!(state.editor.decorations(AUTOCORRECT).is_empty());
    }

    #[test]
    fn turning_the_native_speller_off_keeps_the_external_decorations() {
        let suggester: Arc<SpellSuggester> = Arc::new(|_: &str, _: usize| vec!["the".to_owned()]);
        let mut state = spelled(suggester);
        state.set_external_decorations(AUTOCORRECT, "teh cat", vec![external(0, 4..7)]);
        state.set_native_spelling(false);
        assert!(state.spelled_ranges().is_empty());
        assert_eq!(state.editor.decorations(AUTOCORRECT).len(), 1);
    }

    #[test]
    fn external_popover_needs_items_and_closes_on_a_text_change() {
        let mut state = open();
        state.editor.set_text("teh cat");
        state.open_external_popover(anchor(), Vec::new());
        assert!(state.external_popup.is_none());
        state.open_external_popover(anchor(), vec![menu::Item::Header("Spelling".to_owned())]);
        assert!(state.external_popup.is_some());
        type_text(&mut state, "x");
        assert!(state.external_popup.is_none());
    }

    #[test]
    fn replace_range_replaces_the_text_and_closes_the_external_popover() {
        let mut state = open();
        state.editor.set_text("teh cat");
        state.open_external_popover(anchor(), vec![menu::Item::Header("Spelling".to_owned())]);
        let _ = state.update(Message::ReplaceRange {
            range: 0..3,
            with: ComposerText("the".to_owned()),
        });
        assert_eq!(state.text(), "the cat");
        assert!(state.external_popup.is_none());
    }

    #[test]
    fn external_message_is_handed_to_the_app() {
        let mut state = open();
        let _ = state.update(Message::External(extras::Message::AskClearLog));
        let intents = state.take_intents();
        assert!(
            intents
                .iter()
                .any(|intent| matches!(intent, Intent::External(extras::Message::AskClearLog)))
        );
    }

    #[test]
    fn autocorrect_decoration_click_asks_the_app_for_its_popover() {
        let mut state = open();
        click(&mut state, AUTOCORRECT, 2);
        let intents = state.take_intents();
        assert!(intents.iter().any(|intent| matches!(
            intent,
            Intent::DecorationClicked { source, id: 2, .. } if *source == AUTOCORRECT
        )));
    }

    /// Asserts that the text revision moved since `last` (the change made by `path`), and records it.
    fn revision_moved(state: &State, last: &mut u64, path: &str) {
        assert_ne!(state.text_revision(), *last, "{path} bumps the revision");
        *last = state.text_revision();
    }

    #[test]
    fn text_revision_moves_on_every_path_that_changes_the_text() {
        let mut state = open();
        let mut last = state.text_revision();
        type_text(&mut state, "teh cat");
        revision_moved(&state, &mut last, "typing");
        let _ = state.update(Message::ReplaceRange {
            range: 0..3,
            with: ComposerText("the".to_owned()),
        });
        revision_moved(&state, &mut last, "a replacement");
        let _ = state.edit(&event("$mine", "@me:example.org", "Hi", true));
        revision_moved(&state, &mut last, "an edit");
        let _ = state.update(Message::CancelMode);
        revision_moved(&state, &mut last, "a cancel");
        type_text(&mut state, "draft");
        last = state.text_revision();
        state.set_room(Some(RoomId::from("!other:example.org")));
        revision_moved(&state, &mut last, "a switch");
        type_text(&mut state, "hi");
        last = state.text_revision();
        let _ = state.update(Message::Send);
        revision_moved(&state, &mut last, "a send");
        let request = RequestId::next();
        state.draft_request = Some(request);
        let room = RoomId::from("!other:example.org");
        let _ = state.draft_loaded(request, &room, &None, Some(&new_draft("from draft")));
        revision_moved(&state, &mut last, "a draft load");
    }

    #[test]
    fn a_refused_replace_range_changes_nothing() {
        let mut state = open();
        type_text(&mut state, "teh cat");
        state.set_external_decorations(AUTOCORRECT, "teh cat", vec![external(0, 0..3)]);
        state.open_external_popover(anchor(), vec![menu::Item::Header("Spelling".to_owned())]);
        let revision = state.text_revision();
        // The range runs past the text: the widget refuses it.
        let _ = state.update(Message::ReplaceRange {
            range: 4..99,
            with: ComposerText("x".to_owned()),
        });
        assert_eq!(state.text(), "teh cat");
        assert_eq!(state.text_revision(), revision);
        assert_eq!(state.editor.decorations(AUTOCORRECT).len(), 1);
        assert!(state.external_popup.is_some());
    }

    #[test]
    fn replace_range_clears_the_autocorrect_marks() {
        let mut state = open();
        type_text(&mut state, "teh cat");
        state.set_external_decorations(
            AUTOCORRECT,
            "teh cat",
            vec![external(0, 0..3), external(1, 4..7)],
        );
        let _ = state.update(Message::ReplaceRange {
            range: 0..3,
            with: ComposerText("the".to_owned()),
        });
        assert_eq!(state.text(), "the cat");
        assert!(state.editor.decorations(AUTOCORRECT).is_empty());
    }

    #[test]
    fn a_switch_clears_the_autocorrect_marks_of_the_old_draft() {
        let mut state = open();
        type_text(&mut state, "teh cat");
        state.set_external_decorations(AUTOCORRECT, "teh cat", vec![external(0, 0..3)]);
        state.set_room(Some(RoomId::from("!other:example.org")));
        assert!(state.editor.decorations(AUTOCORRECT).is_empty());
    }

    #[test]
    fn the_replacement_is_redacted_in_debug() {
        let message = Message::ReplaceRange {
            range: 0..3,
            with: ComposerText("secret-word".to_owned()),
        };
        let shown = format!("{message:?}");
        assert!(shown.contains("ReplaceRange"));
        assert!(!shown.contains("secret-word"));
    }
}
