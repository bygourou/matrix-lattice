//! Native mods (features tab, mod UIs) (W10).
//!
//! The screen never talks to the core. `update` and the events queue [`Command`]s, the app
//! sends what [`State::take_outbox`] returns, and the core's answers come back to
//! [`State::on_event`].

pub mod autocorrect;
pub mod blur_media;
pub mod event_links;
pub mod gif_picker;
pub mod hidden_rooms;
pub mod message_logger;
pub mod pinned_rooms;
pub mod saved_messages;
pub mod sections;
pub mod settings;
pub mod status;
pub mod streamer;
pub mod subscription_page;
pub mod subscriptions;
pub mod text_mods;
pub mod text_replace;
pub mod themes;
pub mod upload_mods;

use std::collections::{BTreeSet, HashMap};
use std::time::Instant;

use iced::{Element, Task};
use lattice_core::api::extras::{
    ComposerText, DeletedMessage, GifProvider, HiddenRoom, LOGGER_DEFAULT_BODY,
    LOGGER_DEFAULT_ENTRIES, LOGGER_LIMIT_MAX, LOGGER_LIMIT_MIN, ModChoice, MuteDuration,
    PinnedRoom, RoomListSection, SUBSCRIPTION_DEFAULT_DAYS, SUBSCRIPTION_WORD_MAX_CHARS,
    SavedMessage, Secret, StatusMode, Subscription, SubscriptionMatch, SubscriptionWord, TimedMute,
};
use lattice_core::api::rooms::RoomListFilter;
use lattice_core::api::session::PresenceState;
use lattice_core::api::{
    Area, Command, Event, EventId, ExtrasCmd, ExtrasEvt, FeatureId, RequestId, RoomId, SessionEvt,
};

use crate::t;
use crate::widgets::composer::{Attachment, Decoration};
use crate::widgets::media::image;
use crate::widgets::menu;

/// Screen state.
#[derive(Debug, Default)]
pub struct State {
    /// The enabled features, `None` until the core has answered the first read.
    features: Option<BTreeSet<FeatureId>>,
    /// Whether the GhostMode feature is on, as the core last answered (or as toggled since). It is
    /// kept when a refetch fails, so ghost mode never turns off silently.
    ghost_on: bool,
    /// Whether the core has answered the features since the shell was entered (`ghost_on` is then
    /// the stored value).
    ghost_known: bool,
    /// Whether the core has answered the features since the shell was entered: until then the
    /// streamer mode hides the names, so that a slow answer never shows them (see
    /// [`State::streamer_hides`]).
    streamer_known: bool,
    /// The features read queued when the shell was entered, while it awaits its answer.
    features_read: Option<RequestId>,
    /// Whether that read failed: the features stay unread until a later answer.
    features_failed: bool,
    /// The request awaited: the last `SetFeature`, whose failure is shown and reverted, or
    /// the refetch reverting it.
    pending: Option<RequestId>,
    /// Whether `pending` is the refetch queued after a failed change.
    reverting: bool,
    /// Whether the last change failed.
    error: bool,
    /// The hidden rooms, as the core last answered (or as changed since, by an unhide).
    hidden_rooms: Vec<HiddenRoom>,
    /// Whether the last hide, unhide or read of the hidden rooms failed.
    hidden_error: bool,
    /// The hide, unhide and read requests awaiting an answer.
    hidden_pending: Vec<RequestId>,
    /// Whether the core has sent the hidden rooms since the session started.
    hidden_loaded: bool,
    /// The read queued after a failed hide or unhide, to show the stored list again.
    hidden_refetch: Option<RequestId>,
    /// The pinned rooms in pin order, as the core last answered (or as changed since, by an
    /// unpin).
    pinned_rooms: Vec<PinnedRoom>,
    /// The pin, unpin and read requests of the pinned rooms awaiting an answer.
    pinned_pending: Vec<RequestId>,
    /// The last pin, unpin or read of the pinned rooms queued: only its answer replaces the list.
    pinned_latest: Option<RequestId>,
    /// The read queued after a failed pin or unpin, to show the stored list again.
    pinned_refetch: Option<RequestId>,
    /// The timed mutes of the account, as the core last sent them.
    timed_mutes: Vec<TimedMute>,
    /// The mute and unmute requests awaiting an answer.
    timed_mutes_pending: Vec<RequestId>,
    /// The last mute or unmute queued: only its answer replaces the list.
    timed_mutes_latest: Option<RequestId>,
    /// The room list sections hidden by the user, as the core last answered (or as changed
    /// since, by a toggle). `None` until the core has answered the first read.
    hidden_sections: Option<BTreeSet<RoomListSection>>,
    /// The request awaited for the sections: the last `SetRoomListSection`, whose failure is
    /// shown and reverted, or the refetch reverting it.
    sections_pending: Option<RequestId>,
    /// The last change or refetch of the sections sent this session, kept after its answer:
    /// commands run concurrently in the core, so an older answer can arrive after it.
    sections_latest: Option<RequestId>,
    /// Whether `sections_pending` is the refetch queued after a failed change.
    sections_reverting: bool,
    /// Whether the last change of the sections failed.
    sections_error: bool,
    /// The saved messages, newest saved first, as the core last answered (or as changed since,
    /// by a remove).
    saved_messages: Vec<SavedMessage>,
    /// The save, remove and read requests of the saved messages awaiting an answer.
    saved_pending: Vec<RequestId>,
    /// The last save, remove or read of the saved messages queued: only its answer replaces the
    /// list.
    saved_latest: Option<RequestId>,
    /// The read queued after a failed save or remove, to show the stored list again.
    saved_refetch: Option<RequestId>,
    /// Whether the last save, remove or read of the saved messages failed.
    saved_error: bool,
    /// The text of the saved messages search, as typed.
    saved_query: String,
    /// The message subscriptions, in creation order, as the core last answered (or as changed
    /// since, by a remove or a mark seen).
    subscriptions: Vec<Subscription>,
    /// The read, add, remove and mark seen requests of the subscriptions awaiting an answer.
    subscription_pending: Vec<RequestId>,
    /// The last read, add, remove or mark seen of the subscriptions queued: only its answer
    /// replaces the list.
    subscription_latest: Option<RequestId>,
    /// What the request in `subscription_latest` does, so its failure is told apart.
    subscription_latest_op: SubscriptionOp,
    /// The read queued after a failed add, remove or mark seen, to show the stored list again.
    subscription_refetch: Option<RequestId>,
    /// Whether the last read of the subscriptions failed.
    subscription_error: bool,
    /// Whether the last remove of a subscription failed.
    remove_error: bool,
    /// The add awaiting its answer: its answer shows the subscription it added.
    subscription_add: Option<SubscriptionAdd>,
    /// The word of the add page, as typed. Kept as a `SubscriptionWord`, so its `Debug` is
    /// redacted.
    add_word: Option<SubscriptionWord>,
    /// The look-back field of the add page, in days, as typed.
    add_days: String,
    /// The note under the fields of the add page, after a Subscribe.
    add_note: Option<AddNote>,
    /// The matches of the subscription shown in the dialog, newest first, as the core answered.
    subscription_matches: Vec<SubscriptionMatch>,
    /// The last matches read queued, while its answer is awaited: only its answer replaces the
    /// matches.
    matches_latest: Option<RequestId>,
    /// Whether the last matches read of the open subscription failed.
    matches_error: bool,
    /// The deleted messages the logger kept, by event, as the core last answered (or as changed
    /// since, by a live push, a dismiss or a clear).
    deleted: HashMap<EventId, DeletedMessage>,
    /// The dismiss, clear and read requests of the deleted messages awaiting an answer.
    deleted_pending: Vec<RequestId>,
    /// The last dismiss, clear or read of the deleted messages queued: only its answer replaces
    /// the map.
    deleted_latest: Option<RequestId>,
    /// The read queued after a failed dismiss or clear, to show the stored messages again.
    deleted_refetch: Option<RequestId>,
    /// Whether the last dismiss, clear or read of the deleted messages failed.
    deleted_error: bool,
    /// The clear of the message log last queued: its failure is shown apart from the others.
    clear_request: Option<RequestId>,
    /// Whether the last clear of the message log failed.
    clear_failed: bool,
    /// Whether Clear log was chosen: the next Confirm clear empties the log.
    clear_confirming: bool,
    /// The limits of the message log, as the core last answered (the defaults until then).
    logger_limits: LogLimits,
    /// The limits requests (set or read) awaiting an answer.
    limits_pending: Vec<RequestId>,
    /// The last limits request queued: only its answer replaces the limits.
    limits_latest: Option<RequestId>,
    /// The read queued after a failed set of the limits, to show the stored limits again.
    limits_refetch: Option<RequestId>,
    /// Whether the last set or read of the limits failed.
    limits_error: bool,
    /// The max entries field, as typed.
    entries_input: String,
    /// The max body field, as typed.
    body_input: String,
    /// The note under the limit fields, after an apply.
    limit_note: Option<LimitNote>,
    /// The page of the extras dialog shown.
    overlay_page: OverlayPage,
    /// The GIF picker page (10.11a).
    gif: gif_picker::GifState,
    /// The forced presence mode of the account, as the core last answered (or as chosen since).
    status_mode: StatusMode,
    /// The request awaited for the status mode: the last `SetStatusMode`, or the refetch
    /// reverting it.
    status_pending: Option<RequestId>,
    /// The last change or refetch of the status mode sent this session, kept after its answer:
    /// an older answer can arrive after a later one.
    status_latest: Option<RequestId>,
    /// Whether `status_pending` is the refetch queued after a failed change.
    status_reverting: bool,
    /// Whether the last change of the status mode failed.
    status_error: bool,
    /// The mod choices of the account, as the core last answered (or as changed since). Empty
    /// until the first answer.
    choices: Vec<(ModChoice, String)>,
    /// The request awaited for the choices: the last `SetChoice`, or the refetch reverting it.
    choices_pending: Option<RequestId>,
    /// The last change or read of the choices sent this session: only its answer applies.
    choices_latest: Option<RequestId>,
    /// Whether `choices_pending` is the refetch queued after a failed change.
    choices_reverting: bool,
    /// Whether the last change of the choices failed.
    choices_error: bool,
    /// The settings page shown.
    page: SettingsPage,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
    /// Requests of the app waiting for it to act on them.
    intents: Vec<Intent>,
    /// The Autocorrect mod: the checks of the composers, and its settings.
    autocorrect: autocorrect::State,
    /// The Themes mod: the themes of the account, their token editor and the applied tokens.
    themes: themes::State,
    /// The Text replace mod: the rules of the account, compiled for the composers.
    text_replace: text_replace::State,
}

/// The pages of the user settings' Extensions tab. Later mods add pages, shown only when
/// their feature is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SettingsPage {
    /// The list of native mods, with their toggles.
    #[default]
    Features,
    /// Where the images and videos are blurred: everywhere, or except the direct messages. Always
    /// shown; its radio is disabled while the BlurMedia feature is off.
    BlurMedia,
    /// The rooms hidden by the user, with Unhide. Shown when the HideRoom feature is on.
    HiddenRooms,
    /// The room list sections, each with a switch. Shown when the RoomListSections feature is on.
    RoomListSections,
    /// The limits of the message log, and Clear log. Shown when the MessageLogger feature is on.
    MessageLogger,
    /// The message subscriptions, each with Remove. Shown when the MessageSubscriptions feature
    /// is on.
    Subscriptions,
    /// The Autocorrect settings: the server, the language, the key, the rules. Shown when the
    /// Autocorrect feature is on.
    Autocorrect,
    /// The themes of the account: each with its switch and position, the user themes with
    /// their editor, and the import. Shown when the Themes feature is on.
    Themes,
    /// The text replacement rules: each with its switch, its position and its delete, and the add
    /// form. Shown when the TextReplace feature is on.
    TextReplace,
}

/// An add awaiting its answer: the room and the word it was sent for.
#[derive(Clone, Debug)]
pub struct SubscriptionAdd {
    /// The request of the add.
    request: RequestId,
    /// The room the word is followed in.
    room: RoomId,
    /// The word followed.
    word: SubscriptionWord,
}

/// What the add page says after a Subscribe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddNote {
    /// The word is empty or longer than the allowed length: nothing was sent.
    InvalidWord,
    /// The look-back is not a whole number of days in range: nothing was sent.
    InvalidDays,
    /// The core refused the add.
    Failed,
}

/// What a subscriptions request does: its failure is shown, or not, by what it was for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum SubscriptionOp {
    /// The read of the list.
    #[default]
    Read,
    /// The add of a word.
    Add,
    /// The removal of a subscription.
    Remove,
    /// The mark seen of a subscription, when its dialog shows it.
    MarkSeen,
}

/// The limits of the message log: the messages it keeps, and the characters it keeps per body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LogLimits {
    /// The number of messages kept.
    pub max_entries: u32,
    /// The number of characters kept per body.
    pub max_body: u32,
}

impl Default for LogLimits {
    /// The limits when none were set: the core's defaults.
    fn default() -> Self {
        Self {
            max_entries: LOGGER_DEFAULT_ENTRIES,
            max_body: LOGGER_DEFAULT_BODY,
        }
    }
}

/// What the limit fields say after an apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitNote {
    /// A field is not a number: nothing was sent.
    Invalid,
    /// A field was out of range: it was sent clamped to the range.
    Clamped,
}

/// Reads a limit field: the number it holds, clamped to the allowed range, and whether it was
/// clamped. An optional sign and ASCII digits make a number; anything else is `None`. A number
/// too large to read clamps by its sign: a huge positive one to the maximum, a negative one to
/// the minimum.
fn read_limit(input: &str) -> Option<(u32, bool)> {
    let text = input.trim();
    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    if negative {
        return Some((LOGGER_LIMIT_MIN, true));
    }
    // A digit string too long for u128 is above the maximum anyway.
    let value = digits.parse::<u128>().unwrap_or(u128::MAX);
    let limit =
        u32::try_from(value.clamp(u128::from(LOGGER_LIMIT_MIN), u128::from(LOGGER_LIMIT_MAX)))
            .ok()?;
    Some((limit, u128::from(limit) != value))
}

/// The largest look-back a subscription accepts, in days.
const SUBSCRIPTION_MAX_DAYS: u32 = 3650;

/// Reads the word of the add page: trimmed, and from 1 to the allowed number of characters.
fn read_word(input: &str) -> Option<String> {
    let word = input.trim();
    let longest = usize::try_from(SUBSCRIPTION_WORD_MAX_CHARS).ok()?;
    (1..=longest)
        .contains(&word.chars().count())
        .then(|| word.to_owned())
}

/// Reads the look-back field of the add page: a whole number of days, `0` for no limit.
fn read_days(input: &str) -> Option<u32> {
    input
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|days| *days <= SUBSCRIPTION_MAX_DAYS)
}

/// The pages of the extras dialog (`Overlay::Extras`).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum OverlayPage {
    /// The saved messages, opened from the space bar.
    #[default]
    SavedMessages,
    /// The matches of a message subscription, opened from the space bar.
    Subscription(u64),
    /// The form that subscribes to a word in the room, opened from the room's menu.
    AddSubscription(RoomId),
}

/// Screen messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// The user chose a settings page.
    SelectPage(SettingsPage),
    /// The user switched a feature on or off.
    Toggle(FeatureId, bool),
    /// The user chose Hide room in a room menu.
    HideRoom(RoomId),
    /// The user chose Unhide on a hidden room.
    UnhideRoom(RoomId),
    /// The user chose Pin room in a room menu.
    PinRoom(RoomId),
    /// The user chose Unpin room in a room menu.
    UnpinRoom(RoomId),
    /// The user chose a timed mute of a room in a room menu.
    MuteRoom(RoomId, MuteDuration),
    /// The user chose Unmute in a room menu.
    UnmuteRoom(RoomId),
    /// The user clicked a pinned room button of the space bar.
    OpenPinnedRoom(RoomId),
    /// The user switched a room list section on or off (the bool is `visible`).
    ToggleSection(RoomListSection, bool),
    /// The user chose Save message in a message menu.
    SaveMessage(RoomId, EventId),
    /// The user chose Remove from saved messages in a message menu, or Remove on a saved message.
    RemoveSavedMessage(RoomId, EventId),
    /// The user clicked the Saved messages button of the space bar.
    OpenSavedMessages,
    /// The user typed in the saved messages search.
    SavedSearch(String),
    /// The user chose Jump on a saved message.
    JumpToSaved(RoomId, EventId),
    /// The user clicked a subscription button of the space bar (the number is the subscription).
    OpenSubscription(u64),
    /// The user clicked the "+N" button of the space bar: opens the Subscriptions settings page.
    OpenSubscriptionSettings,
    /// The user chose Subscribe to a word in a room menu.
    OpenAddSubscription(RoomId),
    /// The user typed the word of the add page.
    SubscriptionWordInput(SubscriptionWord),
    /// The user typed the look-back of the add page.
    SubscriptionDaysInput(String),
    /// The user chose Subscribe on the add page.
    SubmitSubscription,
    /// The user chose Remove on a subscription of the settings page.
    RemoveSubscription(u64),
    /// The user chose Jump on a match of a subscription.
    JumpToMatch(RoomId, EventId),
    /// The composer asked for the GIF picker of its room (and thread), as a popover of its GIF
    /// button.
    OpenGifPicker(RoomId, Option<EventId>),
    /// The user closed the GIF picker: by its GIF button again, or a click outside it.
    CloseGifPicker,
    /// The user chose a GIF provider in the GIF picker.
    SelectGifProvider(GifProvider),
    /// The user typed in the GIF search.
    GifSearch(String),
    /// The pause after a typed GIF query ran out (the number is the query's generation).
    GifSearchDue(u64),
    /// The user clicked the star of a GIF tile: its GIF joins the favourites, or leaves them
    /// (the number is the tile's serial).
    ToggleGifFavourite(u64),
    /// The user clicked a GIF tile: its full image is downloaded to be attached (the number is the
    /// serial).
    PickGif(u64),
    /// The answer of a preview decode (the number is the preview's serial).
    GifImage(u64, image::Message),
    /// A frame of the clock that moves the animated previews.
    GifFrame(Instant),
    /// The user clicked the gear of a provider: its API key editor opens.
    OpenGifKeys(GifProvider),
    /// The user typed in the API key editor.
    GifKeyInput(Secret),
    /// The user chose Save in the API key editor.
    SaveGifKey,
    /// The user chose Remove key in the API key editor.
    RemoveGifKey,
    /// The user chose Cancel in the API key editor.
    CloseGifKeys,
    /// The user chose a status in the user menu.
    SetStatusMode(StatusMode),
    /// The user chose a scope on the Blur media settings page.
    SetBlurMediaScope(blur_media::BlurScope),
    /// The user chose Dismiss on a deleted message shown in its tile.
    DismissDeleted(EventId),
    /// The user chose Clear log: the next Confirm clear empties the log.
    AskClearLog,
    /// The user chose Confirm clear: the log is emptied.
    ConfirmClearLog,
    /// The user chose Cancel instead of Confirm clear: the log is kept.
    CancelClearLog,
    /// The user typed in the max entries field of the message log.
    LoggerEntriesInput(String),
    /// The user typed in the max body field of the message log.
    LoggerBodyInput(String),
    /// The user applied the limits of the message log (Enter or Apply).
    ApplyLoggerLimits,
    /// A message of the Autocorrect mod (its settings page).
    Autocorrect(autocorrect::Message),
    /// A message of the Themes mod (its settings page).
    Themes(themes::Message),
    /// A message of the Text replace mod (its settings page).
    TextReplace(text_replace::Message),
}

/// What the mods ask the app to do (drained by the app after each update).
#[derive(Debug, Clone, PartialEq)]
pub enum Intent {
    /// Forces the presence (the status and its message), or gives the presence back to the idle
    /// logic with `None`.
    ApplyPresence(Option<(PresenceState, Option<String>)>),
    /// Opens a room (pinned room button).
    OpenRoom(RoomId),
    /// Opens a room scrolled to an event (saved message, subscription match).
    JumpToEvent {
        /// Room holding the event.
        room: RoomId,
        /// Event to show.
        event: EventId,
    },
    /// Opens the extras dialog (the saved messages button of the space bar).
    OpenOverlay,
    /// Opens the user settings on the Extensions tab, where the Subscriptions page is, with the
    /// Subscriptions page selected (the "+N" button of the space bar).
    OpenSubscriptionSettings,
    /// Attaches a downloaded GIF to the composer its picker was opened for, and closes the
    /// picker.
    AttachGif {
        /// The composer the picker was opened for.
        target: gif_picker::GifTarget,
        /// The GIF's image, named after the GIF.
        attachment: Attachment,
    },
    /// Sets the Autocorrect decorations of a composer, for the text they were found in. The app
    /// applies them only while the composer still holds that text. No items clears them.
    Decorations {
        /// The composer to decorate.
        slot: autocorrect::ComposerSlot,
        /// The text the matches were found in.
        text: ComposerText,
        /// The decorations, one per match.
        items: Vec<Decoration>,
    },
    /// The applied themes changed (a switch, a move, an edit, a delete, or the feature): the app
    /// applies the tokens again.
    ThemeChanged,
    /// The Themes mod asks for a theme file: the app opens the file dialog and reads the file.
    PickThemeFile,
    /// The Themes mod asks for an image: the app opens the file dialog, prepares the image on the
    /// blocking pool and gives the result back to the Themes mod. `blurred` is the state of the
    /// blur switch when the dialog was asked for.
    PickThemeImage {
        /// Whether the background is blurred.
        blurred: bool,
    },
}

impl State {
    /// Called when the shell is entered (after login): asks the core for the mods' state.
    pub fn init(&mut self) {
        // A new session: nothing of the previous account's state is kept.
        self.features = None;
        self.reset_ghost();
        self.autocorrect.reset();
        self.themes.init();
        self.text_replace.reset();
        self.pending = None;
        self.reverting = false;
        self.error = false;
        self.hidden_rooms.clear();
        self.hidden_error = false;
        self.hidden_pending.clear();
        self.hidden_loaded = false;
        self.hidden_refetch = None;
        self.pinned_rooms.clear();
        self.pinned_pending.clear();
        self.pinned_latest = None;
        self.pinned_refetch = None;
        self.timed_mutes.clear();
        self.timed_mutes_pending.clear();
        self.timed_mutes_latest = None;
        self.hidden_sections = None;
        self.sections_pending = None;
        self.sections_latest = None;
        self.sections_reverting = false;
        self.sections_error = false;
        self.saved_messages.clear();
        self.saved_pending.clear();
        self.saved_latest = None;
        self.saved_refetch = None;
        self.saved_error = false;
        self.saved_query.clear();
        self.reset_subscriptions();
        self.reset_logger();
        self.overlay_page = OverlayPage::default();
        self.gif = gif_picker::GifState::default();
        self.status_mode = StatusMode::default();
        self.status_pending = None;
        self.status_latest = None;
        self.status_reverting = false;
        self.status_error = false;
        self.choices.clear();
        self.choices_pending = None;
        self.choices_latest = None;
        self.choices_reverting = false;
        self.choices_error = false;
        // The reads are the latest requests: an answer to a change of the previous session can't
        // apply.
        let status_read = RequestId::next();
        self.status_latest = Some(status_read);
        let choices_read = RequestId::next();
        self.choices_latest = Some(choices_read);
        let features_read = RequestId::next();
        self.features_read = Some(features_read);
        self.outbox.push(Command::Extras(ExtrasCmd::GetFeatures {
            request: features_read,
        }));
        self.queue_hidden(|request| ExtrasCmd::GetHiddenRooms { request });
        self.queue_pinned(|request| ExtrasCmd::GetPinnedRooms { request });
        self.outbox
            .push(Command::Extras(ExtrasCmd::GetRoomListSections {
                request: RequestId::next(),
            }));
        self.queue_saved(|request| ExtrasCmd::GetSavedMessages { request });
        self.queue_subscriptions(|request| ExtrasCmd::GetSubscriptions { request });
        self.queue_gif(|request| ExtrasCmd::GetGifSettings { request });
        self.queue_deleted(|request| ExtrasCmd::GetDeletedMessages { request });
        self.queue_limits(|request| ExtrasCmd::GetLoggerLimits { request });
        self.outbox.push(Command::Extras(ExtrasCmd::GetStatusMode {
            request: status_read,
        }));
        self.outbox.push(Command::Extras(ExtrasCmd::GetChoices {
            request: choices_read,
        }));
    }

    /// Whether `feature` is on. False while the features are not loaded.
    pub fn is_enabled(&self, feature: FeatureId) -> bool {
        self.features
            .as_ref()
            .is_some_and(|enabled| enabled.contains(&feature))
    }

    /// The forced presence mode of the account (Automatic until the core has answered).
    pub fn status_mode(&self) -> StatusMode {
        self.status_mode
    }

    /// Whether the last change of the status mode failed.
    pub fn status_failed(&self) -> bool {
        self.status_error
    }

    /// The value of a mod choice as the core last answered (or as changed since), `None` until
    /// the first answer.
    fn choice_value(&self, choice: ModChoice) -> Option<&str> {
        self.choices
            .iter()
            .find(|(stored, _)| *stored == choice)
            .map(|(_, value)| value.as_str())
    }

    /// Sets the value of a mod choice in the state, at once (before the core answers).
    fn set_choice_value(&mut self, choice: ModChoice, value: &str) {
        match self
            .choices
            .iter_mut()
            .find(|(stored, _)| *stored == choice)
        {
            Some((_, stored)) => *stored = value.to_owned(),
            None => self.choices.push((choice, value.to_owned())),
        }
    }

    /// The blur scope of the BlurMedia mod: everywhere until the core has answered.
    pub fn blur_scope(&self) -> blur_media::BlurScope {
        self.choice_value(ModChoice::BlurMediaScope)
            .and_then(blur_media::BlurScope::from_value)
            .unwrap_or_default()
    }

    /// Whether the blur scope was read (or changed) since the session started.
    pub fn blur_scope_loaded(&self) -> bool {
        self.choice_value(ModChoice::BlurMediaScope).is_some()
    }

    /// Whether the last change of the blur scope failed.
    pub fn blur_scope_failed(&self) -> bool {
        self.choices_error
    }

    /// Whether the BlurMedia feature is on.
    pub fn blur_media_on(&self) -> bool {
        self.is_enabled(FeatureId::BlurMedia)
    }

    /// Whether the MessageLinkPreviews feature is on: a message that links to an event of a
    /// joined room shows the quoted message under its body.
    pub fn message_link_previews_on(&self) -> bool {
        self.is_enabled(FeatureId::MessageLinkPreviews)
    }

    /// Whether the pictures and videos of a room are blurred until clicked: the feature is on and
    /// its scope covers the room (`is_dm` tells a direct message).
    pub fn blur_media(&self, is_dm: bool) -> bool {
        self.blur_media_on() && self.blur_scope().blurs(is_dm)
    }

    /// Whether the StreamerMode feature is on: names, avatars and message previews are hidden
    /// outside the open timeline's bodies.
    pub fn streamer_mode_on(&self) -> bool {
        self.is_enabled(FeatureId::StreamerMode)
    }

    /// Whether the GhostMode feature is on: our read receipts are private, our typing
    /// notifications are not sent, and our presence is Offline. The last known value: off until
    /// the core has answered, and kept when a later read fails.
    pub fn ghost_mode_on(&self) -> bool {
        self.ghost_on
    }

    /// Whether the GhostMode feature is not known yet: the features are not answered since the
    /// shell was entered, and the read did not fail for good. The app then hides the activity
    /// (see `App::ghost_hides_activity`).
    pub fn ghost_unknown(&self) -> bool {
        !self.ghost_known && !self.features_failed
    }

    /// Whether the streamer mode hides the names, the avatars and the previews now: the
    /// StreamerMode feature is on, or it is not known yet (the features are not answered since the
    /// shell was entered, and the read did not fail for good). A failed read keeps the last known
    /// value, so a streamer who turned the mode on keeps it hidden.
    pub fn streamer_hides(&self) -> bool {
        self.streamer_mode_on() || (!self.streamer_known && !self.features_failed)
    }

    /// Forgets the GhostMode state of the account: it is unknown again until the features are read.
    /// The streamer mode is then unknown too, so it hides until the features are read.
    fn reset_ghost(&mut self) {
        self.ghost_on = false;
        self.ghost_known = false;
        self.streamer_known = false;
        self.features_read = None;
        self.features_failed = false;
    }

    /// Whether the features are read: the switches of the features are usable only then.
    pub fn features_loaded(&self) -> bool {
        self.features.is_some()
    }

    /// The presence the features force now: Offline while the GhostMode feature is on, else the
    /// status mode while the StatusControl feature is on, else none. The status mode is kept.
    fn applied_presence(&self) -> Option<(PresenceState, Option<String>)> {
        if self.ghost_mode_on() {
            Some((PresenceState::Offline, None))
        } else if self.is_enabled(FeatureId::StatusControl) {
            status::presence_of(self.status_mode)
        } else {
            None
        }
    }

    /// Pushes the presence the features force now, when the StatusControl or the GhostMode feature
    /// was switched on or off since `status_was_on` and `ghost_was_on`.
    fn presence_feature_changed(&mut self, status_was_on: bool, ghost_was_on: bool) {
        if status_was_on != self.is_enabled(FeatureId::StatusControl)
            || ghost_was_on != self.ghost_mode_on()
        {
            self.intents
                .push(Intent::ApplyPresence(self.applied_presence()));
        }
    }

    /// Sets the status mode at once and queues the change for the core, then pushes the presence
    /// it forces. Ignored while the StatusControl feature is off.
    fn set_status_mode(&mut self, mode: StatusMode) {
        if !self.is_enabled(FeatureId::StatusControl) {
            return;
        }
        self.status_mode = mode;
        self.status_error = false;
        self.status_reverting = false;
        let request = RequestId::next();
        self.status_pending = Some(request);
        self.status_latest = Some(request);
        self.outbox
            .push(Command::Extras(ExtrasCmd::SetStatusMode { request, mode }));
        self.intents
            .push(Intent::ApplyPresence(self.applied_presence()));
    }

    /// Sets the blur scope at once and queues the change for the core. Ignored while the
    /// BlurMedia feature is off.
    fn set_blur_scope(&mut self, scope: blur_media::BlurScope) {
        if !self.blur_media_on() {
            return;
        }
        self.set_choice_value(ModChoice::BlurMediaScope, scope.value());
        self.choices_error = false;
        self.choices_reverting = false;
        let request = RequestId::next();
        self.choices_pending = Some(request);
        self.choices_latest = Some(request);
        self.outbox.push(Command::Extras(ExtrasCmd::SetChoice {
            request,
            choice: ModChoice::BlurMediaScope,
            value: scope.value().to_owned(),
        }));
    }

    /// Whether `room` is in the hidden rooms list.
    pub fn is_room_hidden(&self, room: &RoomId) -> bool {
        self.hidden_rooms.iter().any(|hidden| &hidden.room == room)
    }

    /// Whether `room` is in the pinned rooms list.
    pub fn is_room_pinned(&self, room: &RoomId) -> bool {
        self.pinned_rooms.iter().any(|pinned| &pinned.room == room)
    }

    /// The pinned rooms, in pin order.
    pub fn pinned_rooms(&self) -> &[PinnedRoom] {
        &self.pinned_rooms
    }

    /// Whether `room` has a running timed mute.
    pub fn is_timed_muted(&self, room: &RoomId) -> bool {
        self.timed_mutes.iter().any(|mute| &mute.room == room)
    }

    /// Whether the room list section `section` is shown. True while the sections are not loaded.
    pub fn is_section_visible(&self, section: RoomListSection) -> bool {
        self.hidden_sections
            .as_ref()
            .is_none_or(|hidden| !hidden.contains(&section))
    }

    /// The room list filter chips to hide, in [`RoomListSection::ALL`] order: none while the
    /// RoomListSections feature is off or the sections are not loaded. Latest is not a filter.
    pub fn hidden_room_filters(&self) -> Vec<RoomListFilter> {
        if !self.is_enabled(FeatureId::RoomListSections) {
            return Vec::new();
        }
        RoomListSection::ALL
            .into_iter()
            .filter(|section| !self.is_section_visible(*section))
            .filter_map(|section| match section {
                RoomListSection::Unreads => Some(RoomListFilter::Unread),
                RoomListSection::People => Some(RoomListFilter::People),
                RoomListSection::Rooms => Some(RoomListFilter::Rooms),
                RoomListSection::Mentions => Some(RoomListFilter::Mentions),
                RoomListSection::Invites => Some(RoomListFilter::Invites),
                RoomListSection::Latest => None,
            })
            .collect()
    }

    /// Whether the Latest chip is shown: the RoomListSections feature is on and Latest is not
    /// hidden. True while the sections are not loaded (the default).
    pub fn shows_latest_chip(&self) -> bool {
        self.is_enabled(FeatureId::RoomListSections)
            && self.is_section_visible(RoomListSection::Latest)
    }

    /// The settings pages shown: Features and Blur media always, Hidden rooms while the HideRoom
    /// feature is on,
    /// Room list while the RoomListSections feature is on, Message logger while the
    /// MessageLogger feature is on.
    pub fn settings_pages(&self) -> Vec<SettingsPage> {
        let mut pages = vec![SettingsPage::Features, SettingsPage::BlurMedia];
        if self.is_enabled(FeatureId::HideRoom) {
            pages.push(SettingsPage::HiddenRooms);
        }
        if self.is_enabled(FeatureId::RoomListSections) {
            pages.push(SettingsPage::RoomListSections);
        }
        if self.is_enabled(FeatureId::MessageLogger) {
            pages.push(SettingsPage::MessageLogger);
        }
        if self.is_enabled(FeatureId::MessageSubscriptions) {
            pages.push(SettingsPage::Subscriptions);
        }
        if self.is_enabled(FeatureId::Autocorrect) {
            pages.push(SettingsPage::Autocorrect);
        }
        if self.is_enabled(FeatureId::Themes) {
            pages.push(SettingsPage::Themes);
        }
        if self.is_enabled(FeatureId::TextReplace) {
            pages.push(SettingsPage::TextReplace);
        }
        pages
    }

    /// Whether the Autocorrect feature is on.
    pub fn autocorrect_on(&self) -> bool {
        self.is_enabled(FeatureId::Autocorrect)
    }

    /// Whether the CleanUrls feature is on: the links of the messages sent lose their tracking
    /// parameters.
    pub fn clean_urls_on(&self) -> bool {
        self.is_enabled(FeatureId::CleanUrls)
    }

    /// The text replacement rules the composers apply to the text they send, compiled. Empty while
    /// the TextReplace feature is off.
    pub fn text_rules(&self) -> &[text_mods::CompiledRule] {
        self.text_replace.compiled()
    }

    /// Changes each time the rules given by [`State::text_rules`] change: the app gives them to the
    /// composers again only then.
    pub fn text_rules_revision(&self) -> u64 {
        self.text_replace.revision()
    }

    /// Whether the AnonymiseUploads feature is on: the files sent from the composer get a random
    /// name and, for JPEG and PNG images, lose their metadata.
    pub fn anonymise_uploads_on(&self) -> bool {
        self.is_enabled(FeatureId::AnonymiseUploads)
    }

    /// Whether the native spellcheck of the composers is turned off: only while Autocorrect is on,
    /// since it is then the checker of the composers.
    pub fn native_spellcheck_off(&self) -> bool {
        self.autocorrect_on() && self.autocorrect.native_spellcheck_off()
    }

    /// Gives the app's base tokens (its appearance, before the Themes mod) to the Themes mod, which
    /// keeps their stacked result. Called by the app when the appearance changes, and at start.
    pub fn set_theme_base(&mut self, base: &crate::theme::Tokens) {
        self.themes.set_base_tokens(base);
    }

    /// The tokens to show for `base`: the base with the enabled themes stacked over it.
    pub fn themed(&self, base: crate::theme::Tokens) -> crate::theme::Tokens {
        self.themes.themed(base)
    }

    /// The background of the enabled themes, when one is a gradient.
    pub fn theme_background<'a, M: 'a>(&self) -> Option<Element<'a, M>> {
        self.themes.background()
    }

    /// Gives the text of a composer to the Autocorrect check, after a change or a load. Nothing is
    /// sent while the feature is off.
    pub fn composer_text(
        &mut self,
        slot: autocorrect::ComposerSlot,
        text: String,
    ) -> Task<Message> {
        if !self.autocorrect_on() {
            return Task::none();
        }
        self.autocorrect
            .composer_text(slot, text)
            .map(Message::Autocorrect)
    }

    /// Whether the composer `slot` must give its text to the Autocorrect check now: the settings
    /// were read since, and the text was not given yet. Always false while the feature is off.
    pub fn wants_text(&self, slot: autocorrect::ComposerSlot) -> bool {
        self.autocorrect_on() && self.autocorrect.wants_text(slot)
    }

    /// The popover of the match `id` of a composer's Autocorrect decorations, for the text the
    /// composer holds. `None` while the feature is off, or when the text is not the one checked.
    pub fn autocorrect_popover(
        &self,
        slot: autocorrect::ComposerSlot,
        id: u64,
        text: &str,
    ) -> Option<Vec<menu::Item<crate::screens::composer::Message>>> {
        if !self.autocorrect_on() {
            return None;
        }
        self.autocorrect.popover(slot, id, text)
    }

    /// Reads every core event; the mods keep what they need (features, room names, …).
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Extras(ExtrasEvt::HiddenRooms { request, rooms }) => {
                if let Some(request) = request {
                    self.hidden_pending.retain(|pending| pending != request);
                }
                // The error stays until the next hide or unhide: the refetch it queued and the
                // core's own pushes are answered at once.
                self.hidden_rooms = rooms.clone();
                self.hidden_loaded = true;
            }
            Event::Extras(ExtrasEvt::PinnedRooms { request, rooms }) => match request {
                Some(request) => {
                    self.pinned_pending.retain(|pending| pending != request);
                    // An older answer would undo a later pin or unpin still in flight.
                    if self.pinned_latest == Some(*request) {
                        self.pinned_rooms = rooms.clone();
                    }
                }
                // A push could undo an optimistic unpin: the answers in flight bring fresh data.
                // An empty push (logout) always applies: the answers in flight will fail.
                None if self.pinned_pending.is_empty() || rooms.is_empty() => {
                    self.pinned_rooms = rooms.clone()
                }
                None => {}
            },
            // An answer to an older mute or unmute would undo a later one: only the latest
            // request's answer replaces the list. A push (no request) applies when nothing is
            // pending, or when it is the logout's empty list.
            Event::Extras(ExtrasEvt::TimedMutes { request, mutes }) => match request {
                Some(request) => {
                    self.timed_mutes_pending
                        .retain(|pending| pending != request);
                    if self.timed_mutes_latest == Some(*request) {
                        self.timed_mutes = mutes.clone();
                    }
                }
                None if self.timed_mutes_pending.is_empty() || mutes.is_empty() => {
                    self.timed_mutes = mutes.clone()
                }
                None => {}
            },
            Event::Extras(ExtrasEvt::SavedMessages { request, messages }) => match request {
                Some(request) => {
                    self.saved_pending.retain(|pending| pending != request);
                    // An older answer would undo a later save or remove still in flight.
                    if self.saved_latest == Some(*request) {
                        self.saved_messages = messages.clone();
                    }
                }
                // A push could undo an optimistic remove: the answers in flight bring fresh data.
                // An empty push (logout) always applies: the answers in flight will fail.
                None if self.saved_pending.is_empty() || messages.is_empty() => {
                    self.saved_messages = messages.clone()
                }
                None => {}
            },
            // Only the latest request's answer replaces the list. A push waits for the answers in
            // flight, except an empty one (logout), which applies.
            Event::Extras(ExtrasEvt::Subscriptions {
                request,
                subscriptions,
            }) => match request {
                Some(request) => {
                    self.subscription_pending
                        .retain(|pending| pending != request);
                    if self.subscription_latest == Some(*request) {
                        self.subscription_error = false;
                        self.set_subscriptions(subscriptions);
                    }
                    // The answer to the add in flight opens its subscription, even when a later
                    // request is in flight. An add the dialog left is not the add in flight.
                    if let Some(add) = self.subscription_add.take_if(|add| add.request == *request)
                    {
                        self.finish_add(&add, subscriptions);
                    }
                }
                None if self.subscription_pending.is_empty() || subscriptions.is_empty() => {
                    self.set_subscriptions(subscriptions)
                }
                None => {}
            },
            // Only the answer to the latest read of the open subscription's matches applies.
            Event::Extras(ExtrasEvt::SubscriptionMatches {
                request,
                id,
                matches,
            }) if self.matches_latest == Some(*request)
                && self.open_subscription_id() == Some(*id) =>
            {
                self.subscription_matches = matches.clone();
                self.matches_error = false;
                self.matches_latest = None;
            }
            // Same guards as the saved messages: only the latest request's answer replaces the
            // map, and a push waits for the answers in flight. An empty push (logout) applies.
            Event::Extras(ExtrasEvt::DeletedMessages { request, messages }) => match request {
                Some(request) => {
                    self.deleted_pending.retain(|pending| pending != request);
                    if self.deleted_latest == Some(*request) {
                        self.set_deleted(messages);
                    }
                }
                None if self.deleted_pending.is_empty() || messages.is_empty() => {
                    self.set_deleted(messages)
                }
                None => {}
            },
            // A message the logger kept was redacted: it joins the map at once.
            Event::Extras(ExtrasEvt::Deleted { message, .. }) => {
                self.deleted.insert(message.event.clone(), message.clone());
            }
            Event::Extras(ExtrasEvt::LoggerLimits {
                request,
                max_entries,
                max_body,
            }) => {
                let limits = LogLimits {
                    max_entries: *max_entries,
                    max_body: *max_body,
                };
                // Only the stored limits change: the fields keep what the user typed.
                match request {
                    Some(request) => {
                        self.limits_pending.retain(|pending| pending != request);
                        if self.limits_latest == Some(*request) {
                            self.store_limits(limits);
                        }
                    }
                    None if self.limits_pending.is_empty() => self.store_limits(limits),
                    None => {}
                }
            }
            // An answer to an older toggle would undo a later one still in flight. The error
            // stays until the next toggle: the refetch it queued is answered at once. A push
            // (no request) always applies, even while a toggle is in flight: the core's state
            // wins over the optimistic one.
            Event::Extras(ExtrasEvt::Features { request, enabled })
                if request.is_none() || self.pending.is_none() || *request == self.pending =>
            {
                if request.is_some() && *request == self.pending {
                    self.pending = None;
                    self.reverting = false;
                }
                if request.is_some() && *request == self.features_read {
                    self.features_read = None;
                }
                let status_on = self.is_enabled(FeatureId::StatusControl);
                let ghost_on = self.ghost_mode_on();
                let autocorrect_on = self.autocorrect_on();
                let themes_on = self.is_enabled(FeatureId::Themes);
                let text_replace_on = self.is_enabled(FeatureId::TextReplace);
                self.features = Some(enabled.iter().copied().collect());
                self.ghost_on = enabled.contains(&FeatureId::GhostMode);
                self.ghost_known = true;
                self.streamer_known = true;
                self.leave_unavailable_page();
                self.presence_feature_changed(status_on, ghost_on);
                if self.autocorrect_on() != autocorrect_on {
                    self.autocorrect.feature_changed(self.autocorrect_on());
                }
                if self.is_enabled(FeatureId::Themes) != themes_on {
                    self.themes
                        .feature_changed(self.is_enabled(FeatureId::Themes));
                }
                if self.is_enabled(FeatureId::TextReplace) != text_replace_on {
                    self.text_replace
                        .feature_changed(self.is_enabled(FeatureId::TextReplace));
                }
            }
            // Only the latest request's answer applies (the read of the session, then each
            // change), as for the sections and the status mode. A push only applies while no
            // change is in flight. The error stays until the next choice.
            Event::Extras(ExtrasEvt::Choices { request, choices })
                if match request {
                    Some(_) => *request == self.choices_latest,
                    None => self.choices_pending.is_none(),
                } =>
            {
                if request.is_some() && *request == self.choices_pending {
                    self.choices_pending = None;
                    self.choices_reverting = false;
                }
                self.choices = choices.clone();
            }
            Event::Extras(ExtrasEvt::StatusMode { request, mode })
                if match request {
                    Some(_) => *request == self.status_latest,
                    None => self.status_pending.is_none(),
                } =>
            {
                if request.is_some() && *request == self.status_pending {
                    self.status_pending = None;
                    self.status_reverting = false;
                }
                let before = self.applied_presence();
                self.status_mode = *mode;
                if self.applied_presence() != before {
                    self.intents
                        .push(Intent::ApplyPresence(self.applied_presence()));
                }
            }
            // Logout: the next account starts from the automatic mode. Nothing is pushed, and
            // the answers still in flight are ignored (their requests are no longer the latest).
            Event::Session(SessionEvt::LoggedOut { .. }) => {
                self.reset_ghost();
                self.status_mode = StatusMode::Automatic;
                self.status_pending = None;
                self.status_latest = None;
                self.status_reverting = false;
                self.status_error = false;
                self.choices.clear();
                self.choices_pending = None;
                self.choices_latest = None;
                self.choices_reverting = false;
                self.choices_error = false;
                self.gif.clear_download();
                self.reset_subscriptions();
                self.reset_logger();
                self.autocorrect.reset();
                self.themes.reset();
                self.text_replace.reset();
                self.timed_mutes.clear();
                self.timed_mutes_pending.clear();
                self.timed_mutes_latest = None;
            }
            // An answer to an older change would undo a later one, even after the later one
            // was answered: only the latest change's answer (or, before any change, the first
            // read's) applies. A push only applies while no change is in flight. The error
            // stays until the next toggle.
            Event::Extras(ExtrasEvt::RoomListSections {
                request,
                hidden: sections,
            }) if match request {
                Some(_) => self.sections_latest.is_none() || *request == self.sections_latest,
                None => self.sections_pending.is_none(),
            } =>
            {
                if request.is_some() && *request == self.sections_pending {
                    self.sections_pending = None;
                    self.sections_reverting = false;
                }
                self.hidden_sections = Some(sections.iter().copied().collect());
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } if self.hidden_pending.contains(request) => {
                self.hidden_pending.retain(|pending| pending != request);
                self.hidden_error = true;
                // Shows the stored list again (an unhide removed its row at once), once only.
                if self.hidden_refetch != Some(*request) {
                    let refetch = RequestId::next();
                    self.hidden_refetch = Some(refetch);
                    self.hidden_pending.push(refetch);
                    self.outbox.push(Command::Extras(ExtrasCmd::GetHiddenRooms {
                        request: refetch,
                    }));
                }
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } if self.pinned_pending.contains(request) => {
                self.pinned_pending.retain(|pending| pending != request);
                // Only a failed latest change reverts the list; the refetch fails at most once.
                if self.pinned_latest == Some(*request) && self.pinned_refetch != Some(*request) {
                    let refetch =
                        self.queue_pinned(|request| ExtrasCmd::GetPinnedRooms { request });
                    self.pinned_refetch = Some(refetch);
                }
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } if self.timed_mutes_pending.contains(request) => {
                self.timed_mutes_pending
                    .retain(|pending| pending != request);
            }
            // The features read of the shell failed: the GhostMode state stays the last known one.
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } if self.features_read == Some(*request) => {
                self.features_read = None;
                self.features_failed = true;
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } if self.pending == Some(*request) => {
                self.error = true;
                if self.reverting {
                    // The refetch failed too: the switches can't be trusted, show them as
                    // loading until the core pushes the set again.
                    self.features = None;
                    self.pending = None;
                    self.reverting = false;
                    return;
                }
                // Reverts the optimistic change to the stored state.
                let refetch = RequestId::next();
                self.pending = Some(refetch);
                self.reverting = true;
                self.outbox
                    .push(Command::Extras(ExtrasCmd::GetFeatures { request: refetch }));
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } if self.status_pending == Some(*request) => {
                self.status_error = true;
                if self.status_reverting {
                    // The refetch failed too: the mode stays as it was last set.
                    self.status_pending = None;
                    self.status_reverting = false;
                } else {
                    // Reverts the optimistic choice to the stored mode.
                    let refetch = RequestId::next();
                    self.status_pending = Some(refetch);
                    self.status_latest = Some(refetch);
                    self.status_reverting = true;
                    self.outbox.push(Command::Extras(ExtrasCmd::GetStatusMode {
                        request: refetch,
                    }));
                }
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } if self.choices_pending == Some(*request) => {
                self.choices_error = true;
                if self.choices_reverting {
                    // The refetch failed too: the scope stays as it was last set.
                    self.choices_pending = None;
                    self.choices_reverting = false;
                } else {
                    // Reverts the optimistic choice to the stored scope.
                    let refetch = RequestId::next();
                    self.choices_pending = Some(refetch);
                    self.choices_latest = Some(refetch);
                    self.choices_reverting = true;
                    self.outbox
                        .push(Command::Extras(ExtrasCmd::GetChoices { request: refetch }));
                }
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } if self.sections_pending == Some(*request) => {
                self.sections_error = true;
                if self.sections_reverting {
                    // The refetch failed too: the chips can't be trusted, show them as loading
                    // until the core pushes the set again.
                    self.hidden_sections = None;
                    self.sections_pending = None;
                    self.sections_reverting = false;
                    return;
                }
                // Reverts the optimistic change to the stored state.
                let refetch = RequestId::next();
                self.sections_pending = Some(refetch);
                self.sections_latest = Some(refetch);
                self.sections_reverting = true;
                self.outbox
                    .push(Command::Extras(ExtrasCmd::GetRoomListSections {
                        request: refetch,
                    }));
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } if self.saved_pending.contains(request) => {
                self.saved_pending.retain(|pending| pending != request);
                // Only a failed latest change shows the error and reverts the list; the refetch
                // fails at most once.
                if self.saved_latest == Some(*request) {
                    self.saved_error = true;
                    if self.saved_refetch != Some(*request) {
                        let refetch =
                            self.queue_saved(|request| ExtrasCmd::GetSavedMessages { request });
                        self.saved_refetch = Some(refetch);
                    }
                }
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } if self.deleted_pending.contains(request) => {
                self.deleted_pending.retain(|pending| pending != request);
                // Only a failed latest request shows the error; its refetch fails at most once.
                if self.deleted_latest == Some(*request) {
                    if self.clear_request == Some(*request) {
                        self.clear_failed = true;
                    } else {
                        self.deleted_error = true;
                    }
                    if self.deleted_refetch != Some(*request) {
                        let refetch =
                            self.queue_deleted(|request| ExtrasCmd::GetDeletedMessages { request });
                        self.deleted_refetch = Some(refetch);
                    }
                }
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } if self.limits_pending.contains(request) => {
                self.limits_pending.retain(|pending| pending != request);
                // Only a failed latest request shows the error; its refetch fails at most once.
                if self.limits_latest == Some(*request) {
                    self.limits_error = true;
                    if self.limits_refetch != Some(*request) {
                        let refetch =
                            self.queue_limits(|request| ExtrasCmd::GetLoggerLimits { request });
                        self.limits_refetch = Some(refetch);
                    }
                }
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } if self.subscription_pending.contains(request) => {
                self.subscription_pending
                    .retain(|pending| pending != request);
                let adding = self
                    .subscription_add
                    .as_ref()
                    .is_some_and(|add| add.request == *request);
                if adding {
                    self.subscription_add = None;
                    self.add_note = Some(AddNote::Failed);
                }
                // Only a failed latest request shows its error and shows the stored list again;
                // the refetch fails at most once.
                if self.subscription_latest == Some(*request) {
                    match self.subscription_latest_op {
                        SubscriptionOp::Read => self.subscription_error = true,
                        SubscriptionOp::Remove => self.remove_error = true,
                        // The dialog shows no mark seen: the failure is only logged.
                        SubscriptionOp::MarkSeen => {
                            tracing::debug!(?request, "marking the subscription seen failed");
                        }
                        SubscriptionOp::Add => {}
                    }
                    if self.subscription_refetch != Some(*request) {
                        let refetch = self
                            .queue_subscriptions(|request| ExtrasCmd::GetSubscriptions { request });
                        self.subscription_refetch = Some(refetch);
                    }
                }
            }
            // The matches of the open subscription failed to load: the page says so. Only the
            // latest read's failure counts.
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } if self.matches_latest == Some(*request) => {
                self.matches_latest = None;
                self.matches_error = true;
            }
            Event::Extras(ExtrasEvt::GifSettings {
                request,
                provider,
                has_key,
                favourites,
            }) => self.gif_settings(*request, *provider, has_key, favourites),
            Event::Extras(ExtrasEvt::GifResults { request, gifs, .. }) => {
                self.gif_results(*request, gifs)
            }
            Event::Extras(ExtrasEvt::GifPreview { request, bytes, .. }) => {
                self.gif_preview(*request, bytes)
            }
            Event::Extras(ExtrasEvt::AutocorrectSettings { request, settings }) => {
                self.autocorrect.on_settings(*request, settings);
            }
            Event::Extras(ExtrasEvt::AutocorrectMatches { request, matches }) => {
                self.autocorrect.on_matches(*request, matches.clone());
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                kind,
                ..
            } if self.autocorrect.awaits(*request) => self.autocorrect.on_error(*request, kind),
            Event::Extras(ExtrasEvt::Themes { request, themes }) => {
                self.themes.on_list(*request, themes);
            }
            Event::Extras(ExtrasEvt::ThemeText { request, json }) => {
                self.themes.on_text(*request, json);
            }
            Event::Extras(ExtrasEvt::TextRules { request, rules }) => {
                self.text_replace.on_list(*request, rules);
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                kind,
                ..
            } if self.text_replace.awaits(*request) => self.text_replace.on_error(*request, kind),
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                kind,
                ..
            } if self.themes.awaits(*request) => self.themes.on_error(*request, kind),
            Event::Extras(ExtrasEvt::GifFile {
                request,
                name,
                mime,
                bytes,
            }) => {
                if self.gif_awaits(*request)
                    && let Some((target, attachment)) =
                        self.gif_file(*request, name, mime, &bytes.0)
                {
                    self.close_gif_picker();
                    self.intents.push(Intent::AttachGif { target, attachment });
                }
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } if self.gif_awaits(*request) => self.gif_error(*request),
            _ => {}
        }
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        let mut outbox = std::mem::take(&mut self.outbox);
        outbox.append(&mut self.autocorrect.take_outbox());
        outbox.append(&mut self.themes.take_outbox());
        outbox.append(&mut self.text_replace.take_outbox());
        outbox
    }

    /// Takes what the mods ask the app to do.
    pub fn take_intents(&mut self) -> Vec<Intent> {
        let mut intents = std::mem::take(&mut self.intents);
        intents.append(&mut self.themes.take_intents());
        intents.extend(self.autocorrect.take_paints().into_iter().map(|paint| {
            Intent::Decorations {
                slot: paint.slot,
                text: paint.text,
                items: paint.items,
            }
        }));
        intents
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::SelectPage(page) => {
                self.page = page;
                self.clear_confirming = false;
            }
            Message::Toggle(feature, enabled) => self.toggle(feature, enabled),
            Message::HideRoom(room) => self.hide_room(room),
            Message::UnhideRoom(room) => self.unhide_room(room),
            Message::PinRoom(room) => self.pin_room(room),
            Message::UnpinRoom(room) => self.unpin_room(room),
            Message::MuteRoom(room, duration) => self.mute_room(room, duration),
            Message::UnmuteRoom(room) => self.unmute_room(room),
            Message::OpenPinnedRoom(room) => self.intents.push(Intent::OpenRoom(room)),
            Message::ToggleSection(section, visible) => self.toggle_section(section, visible),
            Message::SaveMessage(room, event) => self.save_message(room, event),
            Message::RemoveSavedMessage(room, event) => self.remove_saved_message(room, event),
            Message::OpenSavedMessages => {
                self.overlay_page = OverlayPage::SavedMessages;
                self.intents.push(Intent::OpenOverlay);
            }
            Message::SavedSearch(query) => self.saved_query = query,
            Message::JumpToSaved(room, event) => {
                self.intents.push(Intent::JumpToEvent { room, event })
            }
            Message::OpenSubscription(id) => self.open_subscription(id),
            Message::OpenSubscriptionSettings => {
                self.page = SettingsPage::Subscriptions;
                self.clear_confirming = false;
                self.intents.push(Intent::OpenSubscriptionSettings);
            }
            Message::OpenAddSubscription(room) => self.open_add_subscription(room),
            Message::SubscriptionWordInput(word) => self.add_word = Some(word),
            Message::SubscriptionDaysInput(days) => self.add_days = days,
            Message::SubmitSubscription => self.submit_subscription(),
            Message::RemoveSubscription(id) => self.remove_subscription(id),
            Message::JumpToMatch(room, event) => {
                self.intents.push(Intent::JumpToEvent { room, event })
            }
            Message::OpenGifPicker(room, thread) => self.open_gif_picker(room, thread),
            Message::CloseGifPicker => self.close_gif_picker(),
            Message::SelectGifProvider(provider) => self.select_gif_provider(provider),
            Message::GifSearch(query) => return self.gif_search(query),
            Message::GifSearchDue(generation) => self.gif_search_due(generation),
            Message::ToggleGifFavourite(serial) => self.toggle_gif_favourite(serial),
            Message::PickGif(serial) => self.pick_gif(serial),
            Message::GifImage(serial, message) => self.gif_image(serial, message),
            Message::GifFrame(now) => self.gif_frame(now),
            Message::OpenGifKeys(provider) => self.open_gif_keys(provider),
            Message::GifKeyInput(key) => self.gif_key_input(key),
            Message::SaveGifKey => self.save_gif_key(),
            Message::RemoveGifKey => self.remove_gif_key(),
            Message::CloseGifKeys => self.close_gif_keys(),
            Message::SetStatusMode(mode) => self.set_status_mode(mode),
            Message::SetBlurMediaScope(scope) => self.set_blur_scope(scope),
            Message::DismissDeleted(event) => self.dismiss_deleted(event),
            Message::AskClearLog => self.clear_confirming = true,
            Message::ConfirmClearLog => self.confirm_clear_log(),
            Message::CancelClearLog => self.clear_confirming = false,
            Message::LoggerEntriesInput(input) => self.entries_input = input,
            Message::LoggerBodyInput(input) => self.body_input = input,
            Message::ApplyLoggerLimits => self.apply_logger_limits(),
            Message::Autocorrect(message) => {
                return self.autocorrect.update(message).map(Message::Autocorrect);
            }
            Message::Themes(message) => self.themes.update(message),
            Message::TextReplace(message) => self.text_replace.update(message),
        }
        Task::none()
    }

    /// Queues the save of a message. The core gives the snapshot; the list is refreshed by its
    /// answer.
    fn save_message(&mut self, room: RoomId, event: EventId) {
        self.saved_error = false;
        self.queue_saved(|request| ExtrasCmd::SaveMessage {
            request,
            room,
            event,
        });
    }

    /// Removes the message from the saved list at once and queues the removal.
    fn remove_saved_message(&mut self, room: RoomId, event: EventId) {
        self.saved_messages
            .retain(|saved| saved.room != room || saved.event != event);
        self.saved_error = false;
        self.queue_saved(|request| ExtrasCmd::RemoveSavedMessage {
            request,
            room,
            event,
        });
    }

    /// Whether the message `event` of `room` is in the saved messages list.
    pub fn is_message_saved(&self, room: &RoomId, event: &EventId) -> bool {
        self.saved_messages
            .iter()
            .any(|saved| &saved.room == room && &saved.event == event)
    }

    /// The saved messages the search shows, newest saved first: all of them while the query is
    /// empty, else those whose sender, sender name, room name or body contains it, ignoring case.
    pub fn filtered_saved(&self) -> Vec<&SavedMessage> {
        let query = self.saved_query.trim().to_lowercase();
        self.saved_messages
            .iter()
            .filter(|saved| {
                query.is_empty()
                    || [
                        saved.sender_name.as_str(),
                        saved.sender.as_str(),
                        saved.room_name.as_str(),
                        saved.body.as_str(),
                    ]
                    .iter()
                    .any(|field| field.to_lowercase().contains(&query))
            })
            .collect()
    }

    /// The title of the extras dialog, of the page shown.
    pub fn overlay_title(&self) -> String {
        match &self.overlay_page {
            OverlayPage::SavedMessages => t!("w10-saved-messages"),
            OverlayPage::Subscription(id) => match self.find_subscription(*id) {
                Some(subscription) => t!(
                    "w10-subs-title",
                    word = subscription.word.0.as_str(),
                    room = subscription.room_name.as_str()
                ),
                None => t!("w10-subs-dialog"),
            },
            OverlayPage::AddSubscription(_) => t!("w10-subs-add-title"),
        }
    }

    /// The body of the extras dialog: the page shown.
    pub fn overlay_view(&self) -> Element<'_, Message> {
        match &self.overlay_page {
            OverlayPage::SavedMessages => saved_messages::view(self),
            OverlayPage::Subscription(id) => subscription_page::matches_view(self, *id),
            OverlayPage::AddSubscription(_) => subscription_page::add_view(self),
        }
    }

    /// The subscription `id`, as the core last answered it.
    pub fn find_subscription(&self, id: u64) -> Option<&Subscription> {
        self.subscriptions
            .iter()
            .find(|subscription| subscription.id == id)
    }

    /// The message subscriptions, in creation order.
    pub fn subscriptions(&self) -> &[Subscription] {
        &self.subscriptions
    }

    /// The subscription the dialog shows, when its page is a subscription's.
    fn open_subscription_id(&self) -> Option<u64> {
        match self.overlay_page {
            OverlayPage::Subscription(id) => Some(id),
            _ => None,
        }
    }

    /// The total and the new count of the subscription the dialog shows, when the list holds it.
    fn open_counts(&self) -> Option<(u32, u32)> {
        self.open_subscription_id()
            .and_then(|id| self.find_subscription(id))
            .map(|subscription| (subscription.total, subscription.new))
    }

    /// Queues a subscriptions command with a new request, which becomes the latest one, and
    /// returns that request.
    fn queue_subscriptions(&mut self, command: impl FnOnce(RequestId) -> ExtrasCmd) -> RequestId {
        let request = RequestId::next();
        let command = command(request);
        self.subscription_latest_op = match command {
            ExtrasCmd::AddSubscription { .. } => SubscriptionOp::Add,
            ExtrasCmd::RemoveSubscription { .. } => SubscriptionOp::Remove,
            ExtrasCmd::MarkSubscriptionSeen { .. } => SubscriptionOp::MarkSeen,
            _ => SubscriptionOp::Read,
        };
        self.subscription_pending.push(request);
        self.subscription_latest = Some(request);
        self.outbox.push(Command::Extras(command));
        request
    }

    /// Queues the read of the matches of the subscription `id`. Its answer replaces the matches
    /// only while it is the latest read.
    fn queue_matches(&mut self, id: u64) {
        let request = RequestId::next();
        self.matches_latest = Some(request);
        self.matches_error = false;
        self.outbox
            .push(Command::Extras(ExtrasCmd::GetSubscriptionMatches {
                request,
                id,
            }));
    }

    /// Replaces the subscriptions by `subscriptions`, as the core answered them. When the
    /// subscription the dialog shows got a new total or a new count, its matches are read again;
    /// new messages are marked seen at once, as the dialog shows them.
    fn set_subscriptions(&mut self, subscriptions: &[Subscription]) {
        let before = self.open_counts();
        self.subscriptions = subscriptions.to_vec();
        let after = self.open_counts();
        let (Some(id), Some((_, new))) = (self.open_subscription_id(), after) else {
            return;
        };
        if after != before {
            self.queue_matches(id);
            if new > 0 {
                self.queue_subscriptions(|request| ExtrasCmd::MarkSubscriptionSeen { request, id });
            }
        }
    }

    /// Forgets the subscriptions: the next account starts without them, and no answer in flight
    /// applies.
    fn reset_subscriptions(&mut self) {
        self.subscriptions.clear();
        self.subscription_pending.clear();
        self.subscription_latest = None;
        self.subscription_latest_op = SubscriptionOp::Read;
        self.subscription_refetch = None;
        self.subscription_error = false;
        self.remove_error = false;
        self.reset_subscription_add();
        self.subscription_matches.clear();
        self.matches_latest = None;
        self.matches_error = false;
    }

    /// Clears the add page: no word, the default look-back, no note, no add awaited.
    fn reset_subscription_add(&mut self) {
        self.subscription_add = None;
        self.add_word = None;
        self.add_days = SUBSCRIPTION_DEFAULT_DAYS.to_string();
        self.add_note = None;
    }

    /// Shows the subscription `id` in the dialog, reads its matches and marks it seen.
    fn show_subscription(&mut self, id: u64) {
        self.overlay_page = OverlayPage::Subscription(id);
        self.subscription_matches.clear();
        self.queue_matches(id);
        self.queue_subscriptions(|request| ExtrasCmd::MarkSubscriptionSeen { request, id });
    }

    /// The space bar button of a subscription: opens the dialog on its matches.
    fn open_subscription(&mut self, id: u64) {
        self.show_subscription(id);
        self.intents.push(Intent::OpenOverlay);
    }

    /// The room menu entry: opens the dialog on the add page of `room`.
    fn open_add_subscription(&mut self, room: RoomId) {
        self.reset_subscription_add();
        self.overlay_page = OverlayPage::AddSubscription(room);
        self.intents.push(Intent::OpenOverlay);
    }

    /// Checks the add page's fields and queues the add. A field that does not read sends
    /// nothing and shows which one it is.
    fn submit_subscription(&mut self) {
        let OverlayPage::AddSubscription(room) = &self.overlay_page else {
            return;
        };
        let room = room.clone();
        let Some(word) = self.add_word.as_ref().and_then(|word| read_word(&word.0)) else {
            self.add_note = Some(AddNote::InvalidWord);
            return;
        };
        let Some(days) = read_days(&self.add_days) else {
            self.add_note = Some(AddNote::InvalidDays);
            return;
        };
        self.add_note = None;
        self.subscription_error = false;
        let word = SubscriptionWord(word);
        let request = self.queue_subscriptions(|request| ExtrasCmd::AddSubscription {
            request,
            room: room.clone(),
            word: word.clone(),
            days,
        });
        self.subscription_add = Some(SubscriptionAdd {
            request,
            room,
            word,
        });
    }

    /// Switches the dialog to the subscription the add made: the one of its room with its word,
    /// ignoring case. Its answer holds no such subscription: the page says the add failed. The
    /// dialog is switched only while it still shows the add page of that room: a dialog closed
    /// or moved on since the add keeps its page.
    fn finish_add(&mut self, add: &SubscriptionAdd, subscriptions: &[Subscription]) {
        let word = add.word.0.to_lowercase();
        let added = subscriptions
            .iter()
            .find(|subscription| {
                subscription.room == add.room && subscription.word.0.to_lowercase() == word
            })
            .map(|subscription| subscription.id);
        match added {
            Some(id) => {
                if self.overlay_page == OverlayPage::AddSubscription(add.room.clone()) {
                    self.show_subscription(id);
                }
            }
            None => self.add_note = Some(AddNote::Failed),
        }
    }

    /// Removes the subscription from the list at once and queues the removal.
    fn remove_subscription(&mut self, id: u64) {
        self.subscriptions
            .retain(|subscription| subscription.id != id);
        self.subscription_error = false;
        self.remove_error = false;
        self.queue_subscriptions(|request| ExtrasCmd::RemoveSubscription { request, id });
    }

    /// Forgets the message log: the next account starts from the defaults, and no answer in
    /// flight applies.
    fn reset_logger(&mut self) {
        self.deleted.clear();
        self.deleted_pending.clear();
        self.deleted_latest = None;
        self.deleted_refetch = None;
        self.deleted_error = false;
        self.clear_request = None;
        self.clear_failed = false;
        self.clear_confirming = false;
        self.limits_pending.clear();
        self.limits_latest = None;
        self.limits_refetch = None;
        self.limits_error = false;
        self.limit_note = None;
        self.set_limits(LogLimits::default());
    }

    /// Replaces the deleted messages by `messages`, as the core answered them.
    fn set_deleted(&mut self, messages: &[DeletedMessage]) {
        self.deleted = messages
            .iter()
            .map(|message| (message.event.clone(), message.clone()))
            .collect();
    }

    /// The deleted message `event` of `room`, when the logger kept it and it is not dismissed.
    pub fn deleted_message(&self, room: &RoomId, event: &EventId) -> Option<&DeletedMessage> {
        self.deleted
            .get(event)
            .filter(|message| &message.room == room)
    }

    /// Removes the deleted message from the map at once and queues its dismiss.
    fn dismiss_deleted(&mut self, event: EventId) {
        self.deleted.remove(&event);
        self.deleted_error = false;
        self.queue_deleted(|request| ExtrasCmd::DismissDeleted { request, event });
    }

    /// Empties the map at once and queues the clear, but only once Clear log was chosen.
    fn confirm_clear_log(&mut self) {
        if !self.clear_confirming {
            return;
        }
        self.clear_confirming = false;
        self.deleted.clear();
        self.deleted_error = false;
        self.clear_failed = false;
        let request = self.queue_deleted(|request| ExtrasCmd::ClearMessageLog { request });
        self.clear_request = Some(request);
    }

    /// Stores the limits as the core knows them. The fields are left as they are.
    fn store_limits(&mut self, limits: LogLimits) {
        self.logger_limits = limits;
    }

    /// Stores the limits and shows them in the fields.
    fn set_limits(&mut self, limits: LogLimits) {
        self.store_limits(limits);
        self.entries_input = limits.max_entries.to_string();
        self.body_input = limits.max_body.to_string();
    }

    /// Checks both fields and queues the new limits. A field that is not a number sends
    /// nothing; a number out of range is sent clamped to the allowed range.
    fn apply_logger_limits(&mut self) {
        let (Some((max_entries, entries_clamped)), Some((max_body, body_clamped))) = (
            read_limit(&self.entries_input),
            read_limit(&self.body_input),
        ) else {
            self.limit_note = Some(LimitNote::Invalid);
            return;
        };
        self.limit_note = (entries_clamped || body_clamped).then_some(LimitNote::Clamped);
        self.limits_error = false;
        self.set_limits(LogLimits {
            max_entries,
            max_body,
        });
        self.queue_limits(|request| ExtrasCmd::SetLoggerLimits {
            request,
            max_entries,
            max_body,
        });
    }

    /// Queues a deleted messages command with a new request, which becomes the latest one, and
    /// returns that request.
    fn queue_deleted(&mut self, command: impl FnOnce(RequestId) -> ExtrasCmd) -> RequestId {
        let request = RequestId::next();
        self.deleted_pending.push(request);
        self.deleted_latest = Some(request);
        self.outbox.push(Command::Extras(command(request)));
        request
    }

    /// Queues a logger limits command with a new request, which becomes the latest one, and
    /// returns that request.
    fn queue_limits(&mut self, command: impl FnOnce(RequestId) -> ExtrasCmd) -> RequestId {
        let request = RequestId::next();
        self.limits_pending.push(request);
        self.limits_latest = Some(request);
        self.outbox.push(Command::Extras(command(request)));
        request
    }

    /// Queues the pin of `room`. The core gives the summary; the list is refreshed by its answer.
    fn pin_room(&mut self, room: RoomId) {
        self.queue_pinned(|request| ExtrasCmd::PinRoom { request, room });
    }

    /// Removes `room` from the pinned list at once and queues the unpin.
    fn unpin_room(&mut self, room: RoomId) {
        self.pinned_rooms.retain(|pinned| pinned.room != room);
        self.queue_pinned(|request| ExtrasCmd::UnpinRoom { request, room });
    }

    /// Queues the timed mute of `room`. The core answers with the timed mutes, which replace the
    /// list. Nothing is queued while the feature is off.
    fn mute_room(&mut self, room: RoomId, duration: MuteDuration) {
        if !self.is_enabled(FeatureId::TimedMute) {
            return;
        }
        self.queue_timed_mute(|request| ExtrasCmd::MuteRoom {
            request,
            room,
            duration,
        });
    }

    /// Queues the end of the timed mute of `room`, which restores its mode. Nothing is queued
    /// while the feature is off.
    fn unmute_room(&mut self, room: RoomId) {
        if !self.is_enabled(FeatureId::TimedMute) {
            return;
        }
        self.queue_timed_mute(|request| ExtrasCmd::UnmuteRoom { request, room });
    }

    /// Queues a mute or unmute of a timed mute with a new request, which becomes the latest one.
    fn queue_timed_mute(&mut self, command: impl FnOnce(RequestId) -> ExtrasCmd) {
        let request = RequestId::next();
        self.timed_mutes_pending.push(request);
        self.timed_mutes_latest = Some(request);
        self.outbox.push(Command::Extras(command(request)));
    }

    /// Queues the hide of `room`. The core resolves the name; the list is refreshed by its answer.
    fn hide_room(&mut self, room: RoomId) {
        self.hidden_error = false;
        self.queue_hidden(|request| ExtrasCmd::HideRoom {
            request,
            room,
            name: String::new(),
        });
    }

    /// Removes `room` from the list at once and queues the unhide.
    fn unhide_room(&mut self, room: RoomId) {
        self.hidden_rooms.retain(|hidden| hidden.room != room);
        self.hidden_error = false;
        self.queue_hidden(|request| ExtrasCmd::UnhideRoom { request, room });
    }

    /// Whether the hidden rooms list was received, so an empty list means none.
    pub fn hidden_loaded(&self) -> bool {
        self.hidden_loaded
    }

    /// Goes back to the Features page when the page shown is no longer offered.
    fn leave_unavailable_page(&mut self) {
        if !self.settings_pages().contains(&self.page) {
            self.page = SettingsPage::Features;
            self.clear_confirming = false;
        }
    }

    /// Queues a hidden rooms command with a new request, and awaits its answer.
    fn queue_hidden(&mut self, command: impl FnOnce(RequestId) -> ExtrasCmd) {
        let request = RequestId::next();
        self.hidden_pending.push(request);
        self.outbox.push(Command::Extras(command(request)));
    }

    /// Queues a pinned rooms command with a new request, which becomes the latest one, and
    /// returns that request.
    fn queue_pinned(&mut self, command: impl FnOnce(RequestId) -> ExtrasCmd) -> RequestId {
        let request = RequestId::next();
        self.pinned_pending.push(request);
        self.pinned_latest = Some(request);
        self.outbox.push(Command::Extras(command(request)));
        request
    }

    /// Queues a saved messages command with a new request, which becomes the latest one, and
    /// returns that request.
    fn queue_saved(&mut self, command: impl FnOnce(RequestId) -> ExtrasCmd) -> RequestId {
        let request = RequestId::next();
        self.saved_pending.push(request);
        self.saved_latest = Some(request);
        self.outbox.push(Command::Extras(command(request)));
        request
    }

    /// Applies a switch optimistically and queues the change for the core.
    fn toggle(&mut self, feature: FeatureId, enabled: bool) {
        // The switches are disabled until the set is loaded.
        let status_was_on = self.is_enabled(FeatureId::StatusControl);
        let ghost_was_on = self.ghost_mode_on();
        let Some(set) = self.features.as_mut() else {
            return;
        };
        if enabled {
            set.insert(feature);
        } else {
            set.remove(&feature);
        }
        if feature == FeatureId::GhostMode {
            self.ghost_on = enabled;
        }
        self.error = false;
        self.reverting = false;
        let request = RequestId::next();
        self.pending = Some(request);
        self.outbox.push(Command::Extras(ExtrasCmd::SetFeature {
            request,
            feature,
            enabled,
        }));
        self.leave_unavailable_page();
        self.presence_feature_changed(status_was_on, ghost_was_on);
    }

    /// Applies a section switch optimistically and queues the change for the core. Ignored
    /// while the sections are not loaded.
    fn toggle_section(&mut self, section: RoomListSection, visible: bool) {
        let Some(hidden) = self.hidden_sections.as_mut() else {
            return;
        };
        if visible {
            hidden.remove(&section);
        } else {
            hidden.insert(section);
        }
        self.sections_error = false;
        self.sections_reverting = false;
        let request = RequestId::next();
        self.sections_pending = Some(request);
        self.sections_latest = Some(request);
        self.outbox
            .push(Command::Extras(ExtrasCmd::SetRoomListSection {
                request,
                section,
                visible,
            }));
    }

    /// Renders the screen.
    pub fn view(&self) -> Element<'_, Message> {
        settings::view(self)
    }
}

#[cfg(test)]
mod tests {
    use lattice_core::api::{FeatureId, UserId};

    use super::*;

    /// A state whose features were read, all off. The limit fields show the defaults, as
    /// `init` leaves them.
    fn loaded() -> State {
        let mut state = State::default();
        state.set_limits(LogLimits::default());
        state.on_event(&features(&[]));
        state
    }

    fn features(enabled: &[FeatureId]) -> Event {
        Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: enabled.to_vec(),
        })
    }

    /// The request of the single queued command, which must be a SetFeature.
    fn only_set(state: &mut State) -> (RequestId, FeatureId, bool) {
        match state.take_outbox().as_slice() {
            [
                Command::Extras(ExtrasCmd::SetFeature {
                    request,
                    feature,
                    enabled,
                }),
            ] => (*request, *feature, *enabled),
            other => panic!("expected one SetFeature, got {other:?}"),
        }
    }

    #[test]
    fn init_queues_get_features() {
        let mut state = State::default();
        state.init();
        match state.take_outbox().as_slice() {
            [
                Command::Extras(ExtrasCmd::GetFeatures { .. }),
                Command::Extras(ExtrasCmd::GetHiddenRooms { .. }),
                Command::Extras(ExtrasCmd::GetPinnedRooms { .. }),
                Command::Extras(ExtrasCmd::GetRoomListSections { .. }),
                Command::Extras(ExtrasCmd::GetSavedMessages { .. }),
                Command::Extras(ExtrasCmd::GetSubscriptions { .. }),
                Command::Extras(ExtrasCmd::GetGifSettings { .. }),
                Command::Extras(ExtrasCmd::GetDeletedMessages { .. }),
                Command::Extras(ExtrasCmd::GetLoggerLimits { .. }),
                Command::Extras(ExtrasCmd::GetStatusMode { .. }),
                Command::Extras(ExtrasCmd::GetChoices { .. }),
            ] => {}
            other => panic!(
                "expected GetFeatures, GetHiddenRooms, GetPinnedRooms, GetRoomListSections, \
                 GetSavedMessages, GetSubscriptions, GetGifSettings, GetDeletedMessages, \
                 GetLoggerLimits, GetStatusMode then GetChoices, got {other:?}"
            ),
        }
    }

    #[test]
    fn toggle_updates_set_and_queues_set_feature() {
        let mut state = loaded();
        let _ = state.update(Message::Toggle(FeatureId::PinRooms, true));
        assert!(state.is_enabled(FeatureId::PinRooms));
        let (_, feature, enabled) = only_set(&mut state);
        assert_eq!((feature, enabled), (FeatureId::PinRooms, true));

        let _ = state.update(Message::Toggle(FeatureId::PinRooms, false));
        assert!(!state.is_enabled(FeatureId::PinRooms));
        let (_, feature, enabled) = only_set(&mut state);
        assert_eq!((feature, enabled), (FeatureId::PinRooms, false));
    }

    #[test]
    fn features_event_replaces_set() {
        let mut state = loaded();
        let _ = state.update(Message::Toggle(FeatureId::HideRoom, true));
        state.on_event(&features(&[FeatureId::Themes]));
        assert!(state.is_enabled(FeatureId::Themes));
        assert!(!state.is_enabled(FeatureId::HideRoom));
    }

    #[test]
    fn error_for_pending_request_sets_error_and_refetches() {
        let mut state = loaded();
        let _ = state.update(Message::Toggle(FeatureId::HideRoom, true));
        let (request, _, _) = only_set(&mut state);
        state.on_event(&Event::Error {
            area: Area::Extras,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::Network,
        });
        assert!(state.error);
        let refetch = match state.take_outbox().as_slice() {
            [Command::Extras(ExtrasCmd::GetFeatures { request })] => *request,
            other => panic!("expected one GetFeatures, got {other:?}"),
        };
        // The refetch answer reverts the switch and keeps the error shown.
        state.on_event(&Event::Extras(ExtrasEvt::Features {
            request: Some(refetch),
            enabled: Vec::new(),
        }));
        assert!(!state.is_enabled(FeatureId::HideRoom));
        assert!(state.error);
    }

    #[test]
    fn toggle_before_load_queues_nothing() {
        let mut state = State::default();
        let _ = state.update(Message::Toggle(FeatureId::HideRoom, true));
        assert!(!state.is_enabled(FeatureId::HideRoom));
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn answer_releases_guard_for_later_reads() {
        let mut state = loaded();
        let _ = state.update(Message::Toggle(FeatureId::HideRoom, true));
        let (request, _, _) = only_set(&mut state);
        state.on_event(&Event::Extras(ExtrasEvt::Features {
            request: Some(request),
            enabled: vec![FeatureId::HideRoom],
        }));
        state.on_event(&Event::Extras(ExtrasEvt::Features {
            request: Some(RequestId(u64::MAX)),
            enabled: vec![FeatureId::Themes],
        }));
        assert!(state.is_enabled(FeatureId::Themes));
    }

    #[test]
    fn failed_refetch_shows_switches_as_loading() {
        let mut state = loaded();
        let _ = state.update(Message::Toggle(FeatureId::HideRoom, true));
        let (request, _, _) = only_set(&mut state);
        let error = |request| Event::Error {
            area: Area::Extras,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::Network,
        };
        state.on_event(&error(request));
        let refetch = match state.take_outbox().as_slice() {
            [Command::Extras(ExtrasCmd::GetFeatures { request })] => *request,
            other => panic!("expected one GetFeatures, got {other:?}"),
        };
        state.on_event(&error(refetch));
        assert!(state.error);
        assert!(state.features.is_none());
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn answer_to_older_toggle_is_ignored() {
        let mut state = loaded();
        let _ = state.update(Message::Toggle(FeatureId::HideRoom, true));
        let (first, _, _) = only_set(&mut state);
        let _ = state.update(Message::Toggle(FeatureId::Themes, true));
        let _ = only_set(&mut state);
        state.on_event(&Event::Extras(ExtrasEvt::Features {
            request: Some(first),
            enabled: vec![FeatureId::HideRoom],
        }));
        assert!(state.is_enabled(FeatureId::Themes));
    }

    #[test]
    fn error_for_other_request_is_ignored() {
        let mut state = loaded();
        let _ = state.update(Message::Toggle(FeatureId::HideRoom, true));
        let _ = only_set(&mut state);
        state.on_event(&Event::Error {
            area: Area::Extras,
            request: Some(RequestId(u64::MAX)),
            kind: lattice_core::api::ErrorKind::Network,
        });
        assert!(!state.error);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn is_enabled_false_while_not_loaded() {
        let state = State::default();
        for feature in FeatureId::ALL {
            assert!(!state.is_enabled(feature));
        }
    }

    fn hidden(room: &str, name: &str) -> HiddenRoom {
        HiddenRoom {
            room: RoomId::from(room),
            name: name.to_owned(),
        }
    }

    /// The single queued extras command, a hidden rooms one.
    fn only_hidden(state: &mut State) -> ExtrasCmd {
        match state.take_outbox().as_slice() {
            [Command::Extras(command)] => command.clone(),
            other => panic!("expected one extras command, got {other:?}"),
        }
    }

    #[test]
    fn hide_room_queues_command_with_empty_name() {
        let mut state = loaded();
        let _ = state.update(Message::HideRoom(RoomId::from("!a:example.org")));
        match only_hidden(&mut state) {
            ExtrasCmd::HideRoom { room, name, .. } => {
                assert_eq!(room, RoomId::from("!a:example.org"));
                assert!(name.is_empty());
            }
            other => panic!("expected HideRoom, got {other:?}"),
        }
    }

    #[test]
    fn unhide_removes_optimistically_and_queues() {
        let mut state = loaded();
        state.on_event(&Event::Extras(ExtrasEvt::HiddenRooms {
            request: None,
            rooms: vec![hidden("!a:example.org", "A"), hidden("!b:example.org", "B")],
        }));
        let _ = state.update(Message::UnhideRoom(RoomId::from("!a:example.org")));
        assert!(!state.is_room_hidden(&RoomId::from("!a:example.org")));
        assert!(state.is_room_hidden(&RoomId::from("!b:example.org")));
        match only_hidden(&mut state) {
            ExtrasCmd::UnhideRoom { room, .. } => {
                assert_eq!(room, RoomId::from("!a:example.org"));
            }
            other => panic!("expected UnhideRoom, got {other:?}"),
        }
    }

    #[test]
    fn hidden_rooms_event_replaces_list() {
        let mut state = loaded();
        state.on_event(&Event::Extras(ExtrasEvt::HiddenRooms {
            request: None,
            rooms: vec![hidden("!a:example.org", "A")],
        }));
        state.on_event(&Event::Extras(ExtrasEvt::HiddenRooms {
            request: None,
            rooms: vec![hidden("!b:example.org", "B")],
        }));
        assert!(!state.is_room_hidden(&RoomId::from("!a:example.org")));
        assert!(state.is_room_hidden(&RoomId::from("!b:example.org")));
        assert_eq!(state.hidden_rooms, vec![hidden("!b:example.org", "B")]);
    }

    #[test]
    fn hidden_error_for_pending_request_sets_error() {
        let mut state = loaded();
        let _ = state.update(Message::HideRoom(RoomId::from("!a:example.org")));
        let request = match only_hidden(&mut state) {
            ExtrasCmd::HideRoom { request, .. } => request,
            other => panic!("expected HideRoom, got {other:?}"),
        };
        state.on_event(&Event::Error {
            area: Area::Extras,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::Network,
        });
        assert!(state.hidden_error);
        // The stored list is read again, once; its answer keeps the error shown.
        let refetch = match only_hidden(&mut state) {
            ExtrasCmd::GetHiddenRooms { request } => request,
            other => panic!("expected GetHiddenRooms, got {other:?}"),
        };
        state.on_event(&Event::Extras(ExtrasEvt::HiddenRooms {
            request: Some(refetch),
            rooms: Vec::new(),
        }));
        assert!(state.hidden_error);
        assert!(state.hidden_loaded());
    }

    #[test]
    fn failed_refetch_of_hidden_rooms_is_not_retried() {
        let mut state = loaded();
        let _ = state.update(Message::UnhideRoom(RoomId::from("!a:example.org")));
        let error = |request| Event::Error {
            area: Area::Extras,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::Network,
        };
        let ExtrasCmd::UnhideRoom { request, .. } = only_hidden(&mut state) else {
            panic!("expected UnhideRoom");
        };
        state.on_event(&error(request));
        let ExtrasCmd::GetHiddenRooms { request: refetch } = only_hidden(&mut state) else {
            panic!("expected GetHiddenRooms");
        };
        state.on_event(&error(refetch));
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn turning_hide_room_off_leaves_hidden_rooms_page() {
        let mut state = loaded();
        state.on_event(&features(&[FeatureId::HideRoom]));
        let _ = state.update(Message::SelectPage(SettingsPage::HiddenRooms));
        state.on_event(&features(&[]));
        assert_eq!(state.page, SettingsPage::Features);
    }

    #[test]
    fn init_queues_get_hidden_rooms() {
        let mut state = State::default();
        state.hidden_rooms.push(hidden("!a:example.org", "A"));
        state.init();
        let commands = state.take_outbox();
        assert!(
            commands.iter().any(|command| matches!(
                command,
                Command::Extras(ExtrasCmd::GetHiddenRooms { .. })
            )),
            "{commands:?}"
        );
        assert!(state.hidden_rooms.is_empty());
    }

    #[test]
    fn hidden_rooms_page_only_when_feature_on() {
        let mut state = loaded();
        assert_eq!(
            state.settings_pages(),
            vec![SettingsPage::Features, SettingsPage::BlurMedia]
        );
        state.on_event(&features(&[FeatureId::HideRoom]));
        assert_eq!(
            state.settings_pages(),
            vec![
                SettingsPage::Features,
                SettingsPage::BlurMedia,
                SettingsPage::HiddenRooms
            ]
        );
    }

    fn pinned(room: &str, name: &str) -> PinnedRoom {
        PinnedRoom {
            room: RoomId::from(room),
            name: name.to_owned(),
            avatar: None,
            unread_count: 0,
            highlight_count: 0,
        }
    }

    /// The single queued extras command, a pinned rooms one.
    fn only_pinned(state: &mut State) -> ExtrasCmd {
        match state.take_outbox().as_slice() {
            [Command::Extras(command)] => command.clone(),
            other => panic!("expected one extras command, got {other:?}"),
        }
    }

    fn pinned_event(request: Option<RequestId>, rooms: Vec<PinnedRoom>) -> Event {
        Event::Extras(ExtrasEvt::PinnedRooms { request, rooms })
    }

    #[test]
    fn pin_queues_command_and_answer_fills_list() {
        let mut state = loaded();
        let _ = state.update(Message::PinRoom(RoomId::from("!a:example.org")));
        let request = match only_pinned(&mut state) {
            ExtrasCmd::PinRoom { request, room } => {
                assert_eq!(room, RoomId::from("!a:example.org"));
                request
            }
            other => panic!("expected PinRoom, got {other:?}"),
        };
        assert!(!state.is_room_pinned(&RoomId::from("!a:example.org")));
        state.on_event(&pinned_event(
            Some(request),
            vec![pinned("!a:example.org", "A")],
        ));
        assert!(state.is_room_pinned(&RoomId::from("!a:example.org")));
        assert_eq!(state.pinned_rooms(), [pinned("!a:example.org", "A")]);
    }

    #[test]
    fn unpin_removes_at_once_and_queues() {
        let mut state = loaded();
        state.on_event(&pinned_event(
            None,
            vec![pinned("!a:example.org", "A"), pinned("!b:example.org", "B")],
        ));
        let _ = state.update(Message::UnpinRoom(RoomId::from("!a:example.org")));
        assert!(!state.is_room_pinned(&RoomId::from("!a:example.org")));
        assert!(state.is_room_pinned(&RoomId::from("!b:example.org")));
        match only_pinned(&mut state) {
            ExtrasCmd::UnpinRoom { room, .. } => {
                assert_eq!(room, RoomId::from("!a:example.org"));
            }
            other => panic!("expected UnpinRoom, got {other:?}"),
        }
    }

    fn timed_mutes_event(mutes: Vec<TimedMute>) -> Event {
        Event::Extras(ExtrasEvt::TimedMutes {
            request: None,
            mutes,
        })
    }

    #[test]
    fn mute_queues_nothing_while_the_feature_is_off() {
        let mut state = loaded();
        let _ = state.update(Message::MuteRoom(
            RoomId::from("!a:example.org"),
            MuteDuration::OneHour,
        ));
        let _ = state.update(Message::UnmuteRoom(RoomId::from("!a:example.org")));
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn mute_and_unmute_queue_commands_when_the_feature_is_on() {
        let mut state = loaded();
        state.on_event(&features(&[FeatureId::TimedMute]));
        let _ = state.update(Message::MuteRoom(
            RoomId::from("!a:example.org"),
            MuteDuration::EightHours,
        ));
        match state.take_outbox().as_slice() {
            [Command::Extras(ExtrasCmd::MuteRoom { room, duration, .. })] => {
                assert_eq!(room, &RoomId::from("!a:example.org"));
                assert_eq!(*duration, MuteDuration::EightHours);
            }
            other => panic!("expected MuteRoom, got {other:?}"),
        }
        let _ = state.update(Message::UnmuteRoom(RoomId::from("!a:example.org")));
        match state.take_outbox().as_slice() {
            [Command::Extras(ExtrasCmd::UnmuteRoom { room, .. })] => {
                assert_eq!(room, &RoomId::from("!a:example.org"));
            }
            other => panic!("expected UnmuteRoom, got {other:?}"),
        }
    }

    #[test]
    fn stale_timed_mute_answer_is_ignored() {
        let mut state = loaded();
        let room = RoomId::from("!a:example.org");
        state.on_event(&features(&[FeatureId::TimedMute]));
        let _ = state.update(Message::MuteRoom(room.clone(), MuteDuration::OneHour));
        let muted = match state.take_outbox().as_slice() {
            [Command::Extras(ExtrasCmd::MuteRoom { request, .. })] => *request,
            other => panic!("expected MuteRoom, got {other:?}"),
        };
        let _ = state.update(Message::UnmuteRoom(room.clone()));
        let unmuted = match state.take_outbox().as_slice() {
            [Command::Extras(ExtrasCmd::UnmuteRoom { request, .. })] => *request,
            other => panic!("expected UnmuteRoom, got {other:?}"),
        };
        let muted_list = vec![TimedMute {
            room: room.clone(),
            until_ms: Some(5),
        }];

        // The answer to the mute is older than the unmute still in flight: it must not apply.
        state.on_event(&Event::Extras(ExtrasEvt::TimedMutes {
            request: Some(muted),
            mutes: muted_list.clone(),
        }));
        assert!(!state.is_timed_muted(&room));

        state.on_event(&Event::Extras(ExtrasEvt::TimedMutes {
            request: Some(unmuted),
            mutes: muted_list,
        }));
        assert!(state.is_timed_muted(&room));
    }

    #[test]
    fn timed_mutes_replace_the_list_and_logout_clears_it() {
        let mut state = loaded();
        let room = RoomId::from("!a:example.org");
        state.on_event(&timed_mutes_event(vec![TimedMute {
            room: room.clone(),
            until_ms: Some(5),
        }]));
        assert!(state.is_timed_muted(&room));
        state.on_event(&timed_mutes_event(Vec::new()));
        assert!(!state.is_timed_muted(&room));

        state.on_event(&timed_mutes_event(vec![TimedMute {
            room: room.clone(),
            until_ms: None,
        }]));
        assert!(state.is_timed_muted(&room));
        state.on_event(&Event::Session(SessionEvt::LoggedOut { request: None }));
        assert!(!state.is_timed_muted(&room));
    }

    #[test]
    fn older_pinned_answer_is_ignored_while_later_request_pending() {
        let mut state = loaded();
        let _ = state.update(Message::PinRoom(RoomId::from("!a:example.org")));
        let first = match only_pinned(&mut state) {
            ExtrasCmd::PinRoom { request, .. } => request,
            other => panic!("expected PinRoom, got {other:?}"),
        };
        let _ = state.update(Message::PinRoom(RoomId::from("!b:example.org")));
        let _ = only_pinned(&mut state);
        state.on_event(&pinned_event(
            Some(first),
            vec![pinned("!a:example.org", "A")],
        ));
        assert!(state.pinned_rooms().is_empty());
    }

    #[test]
    fn push_ignored_while_pending_applied_when_idle() {
        let mut state = loaded();
        let _ = state.update(Message::PinRoom(RoomId::from("!a:example.org")));
        let request = match only_pinned(&mut state) {
            ExtrasCmd::PinRoom { request, .. } => request,
            other => panic!("expected PinRoom, got {other:?}"),
        };
        state.on_event(&pinned_event(None, vec![pinned("!b:example.org", "B")]));
        assert!(state.pinned_rooms().is_empty());

        state.on_event(&pinned_event(
            Some(request),
            vec![pinned("!a:example.org", "A")],
        ));
        state.on_event(&pinned_event(None, vec![pinned("!b:example.org", "B")]));
        assert!(state.is_room_pinned(&RoomId::from("!b:example.org")));
        assert!(!state.is_room_pinned(&RoomId::from("!a:example.org")));
    }

    #[test]
    fn empty_push_applies_while_pending() {
        let mut state = loaded();
        state.on_event(&pinned_event(None, vec![pinned("!a:example.org", "A")]));
        let _ = state.update(Message::PinRoom(RoomId::from("!b:example.org")));
        let _ = state.take_outbox();

        // The logout push: the request in flight will fail, the old rooms must go now.
        state.on_event(&pinned_event(None, Vec::new()));

        assert!(state.pinned_rooms().is_empty());
    }

    #[test]
    fn error_on_latest_pin_queues_one_refetch_and_failing_refetch_queues_none() {
        let mut state = loaded();
        let _ = state.update(Message::PinRoom(RoomId::from("!a:example.org")));
        let request = match only_pinned(&mut state) {
            ExtrasCmd::PinRoom { request, .. } => request,
            other => panic!("expected PinRoom, got {other:?}"),
        };
        let error = |request| Event::Error {
            area: Area::Extras,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::Network,
        };
        state.on_event(&error(request));
        let refetch = match only_pinned(&mut state) {
            ExtrasCmd::GetPinnedRooms { request } => request,
            other => panic!("expected GetPinnedRooms, got {other:?}"),
        };
        state.on_event(&error(refetch));
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn open_pinned_room_pushes_open_room_intent() {
        let mut state = loaded();
        let _ = state.update(Message::OpenPinnedRoom(RoomId::from("!a:example.org")));
        assert_eq!(
            state.take_intents(),
            vec![Intent::OpenRoom(RoomId::from("!a:example.org"))]
        );
    }

    fn sections_event(request: Option<RequestId>, hidden: &[RoomListSection]) -> Event {
        Event::Extras(ExtrasEvt::RoomListSections {
            request,
            hidden: hidden.to_vec(),
        })
    }

    /// The single queued extras command, a room list sections one.
    fn only_sections(state: &mut State) -> ExtrasCmd {
        match state.take_outbox().as_slice() {
            [Command::Extras(command)] => command.clone(),
            other => panic!("expected one extras command, got {other:?}"),
        }
    }

    fn section_error(request: RequestId) -> Event {
        Event::Error {
            area: Area::Extras,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::Network,
        }
    }

    #[test]
    fn toggle_off_queues_set_section_and_updates_at_once() {
        let mut state = loaded();
        state.on_event(&sections_event(None, &[]));
        let _ = state.update(Message::ToggleSection(RoomListSection::People, false));
        assert!(!state.is_section_visible(RoomListSection::People));
        match only_sections(&mut state) {
            ExtrasCmd::SetRoomListSection {
                section, visible, ..
            } => assert_eq!((section, visible), (RoomListSection::People, false)),
            other => panic!("expected SetRoomListSection, got {other:?}"),
        }
    }

    #[test]
    fn toggle_before_sections_load_queues_nothing() {
        let mut state = loaded();
        let _ = state.update(Message::ToggleSection(RoomListSection::People, false));
        assert!(state.take_outbox().is_empty());
        assert!(state.is_section_visible(RoomListSection::People));
    }

    #[test]
    fn older_sections_answer_ignored_while_later_toggle_pending() {
        let mut state = loaded();
        state.on_event(&sections_event(None, &[]));
        let _ = state.update(Message::ToggleSection(RoomListSection::People, false));
        let first = match only_sections(&mut state) {
            ExtrasCmd::SetRoomListSection { request, .. } => request,
            other => panic!("expected SetRoomListSection, got {other:?}"),
        };
        let _ = state.update(Message::ToggleSection(RoomListSection::Latest, false));
        let _ = only_sections(&mut state);
        state.on_event(&sections_event(Some(first), &[]));
        assert!(!state.is_section_visible(RoomListSection::People));
        assert!(!state.is_section_visible(RoomListSection::Latest));
    }

    #[test]
    fn older_sections_answer_ignored_after_later_answer() {
        let mut state = loaded();
        state.on_event(&sections_event(None, &[]));
        let _ = state.update(Message::ToggleSection(RoomListSection::People, false));
        let first = match only_sections(&mut state) {
            ExtrasCmd::SetRoomListSection { request, .. } => request,
            other => panic!("expected SetRoomListSection, got {other:?}"),
        };
        let _ = state.update(Message::ToggleSection(RoomListSection::People, true));
        let second = match only_sections(&mut state) {
            ExtrasCmd::SetRoomListSection { request, .. } => request,
            other => panic!("expected SetRoomListSection, got {other:?}"),
        };

        // The core ran the second change first: its answer comes before the first one's.
        state.on_event(&sections_event(Some(second), &[]));
        state.on_event(&sections_event(Some(first), &[RoomListSection::People]));

        assert!(state.is_section_visible(RoomListSection::People));
    }

    #[test]
    fn sections_push_applied_only_when_idle() {
        let mut state = loaded();
        state.on_event(&sections_event(None, &[]));
        let _ = state.update(Message::ToggleSection(RoomListSection::People, false));
        let request = match only_sections(&mut state) {
            ExtrasCmd::SetRoomListSection { request, .. } => request,
            other => panic!("expected SetRoomListSection, got {other:?}"),
        };
        state.on_event(&sections_event(None, &[RoomListSection::Rooms]));
        assert!(!state.is_section_visible(RoomListSection::People));
        assert!(state.is_section_visible(RoomListSection::Rooms));

        state.on_event(&sections_event(Some(request), &[RoomListSection::People]));
        state.on_event(&sections_event(None, &[RoomListSection::Rooms]));
        assert!(state.is_section_visible(RoomListSection::People));
        assert!(!state.is_section_visible(RoomListSection::Rooms));
    }

    #[test]
    fn section_error_reverts_via_one_refetch() {
        let mut state = loaded();
        state.on_event(&sections_event(None, &[]));
        let _ = state.update(Message::ToggleSection(RoomListSection::People, false));
        let request = match only_sections(&mut state) {
            ExtrasCmd::SetRoomListSection { request, .. } => request,
            other => panic!("expected SetRoomListSection, got {other:?}"),
        };
        state.on_event(&section_error(request));
        assert!(state.sections_error);
        let refetch = match only_sections(&mut state) {
            ExtrasCmd::GetRoomListSections { request } => request,
            other => panic!("expected GetRoomListSections, got {other:?}"),
        };
        state.on_event(&sections_event(Some(refetch), &[]));
        assert!(state.is_section_visible(RoomListSection::People));
        assert!(state.sections_error);
    }

    #[test]
    fn failed_sections_refetch_shows_chips_as_loading() {
        let mut state = loaded();
        state.on_event(&sections_event(None, &[]));
        let _ = state.update(Message::ToggleSection(RoomListSection::People, false));
        let request = match only_sections(&mut state) {
            ExtrasCmd::SetRoomListSection { request, .. } => request,
            other => panic!("expected SetRoomListSection, got {other:?}"),
        };
        state.on_event(&section_error(request));
        let refetch = match only_sections(&mut state) {
            ExtrasCmd::GetRoomListSections { request } => request,
            other => panic!("expected GetRoomListSections, got {other:?}"),
        };
        state.on_event(&section_error(refetch));
        assert!(state.sections_error);
        assert!(state.hidden_sections.is_none());
        assert!(state.sections_pending.is_none());
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn sections_error_for_other_request_is_ignored() {
        let mut state = loaded();
        state.on_event(&sections_event(None, &[]));
        let _ = state.update(Message::ToggleSection(RoomListSection::People, false));
        let _ = only_sections(&mut state);
        state.on_event(&section_error(RequestId(u64::MAX)));
        assert!(!state.sections_error);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn room_list_sections_page_only_when_feature_on() {
        let mut state = loaded();
        assert!(
            !state
                .settings_pages()
                .contains(&SettingsPage::RoomListSections)
        );
        state.on_event(&features(&[FeatureId::RoomListSections]));
        assert_eq!(
            state.settings_pages(),
            vec![
                SettingsPage::Features,
                SettingsPage::BlurMedia,
                SettingsPage::RoomListSections
            ]
        );
    }

    #[test]
    fn hidden_room_filters_empty_when_off_and_mapped_when_on() {
        let mut state = loaded();
        state.on_event(&sections_event(
            None,
            &[RoomListSection::People, RoomListSection::Latest],
        ));
        assert!(state.hidden_room_filters().is_empty());
        state.on_event(&features(&[FeatureId::RoomListSections]));
        assert_eq!(state.hidden_room_filters(), vec![RoomListFilter::People]);
    }

    #[test]
    fn shows_latest_chip_needs_feature_on_and_latest_not_hidden() {
        let mut state = loaded();
        assert!(!state.shows_latest_chip());
        state.on_event(&features(&[FeatureId::RoomListSections]));
        assert!(state.shows_latest_chip());
        state.on_event(&sections_event(None, &[RoomListSection::Latest]));
        assert!(!state.shows_latest_chip());
        state.on_event(&sections_event(None, &[]));
        assert!(state.shows_latest_chip());
        state.on_event(&features(&[]));
        assert!(!state.shows_latest_chip());
    }

    fn saved(room: &str, event: &str, sender: &str, room_name: &str, body: &str) -> SavedMessage {
        SavedMessage {
            room: RoomId::from(room),
            event: EventId::from(event),
            room_name: room_name.to_owned(),
            sender: UserId::from("@someone:example.org"),
            sender_name: sender.to_owned(),
            sender_avatar: None,
            ts_ms: 1_700_000_000_000,
            body: body.to_owned(),
            formatted_body: None,
            saved_at_ms: 1_700_000_100_000,
        }
    }

    fn saved_event(request: Option<RequestId>, messages: Vec<SavedMessage>) -> Event {
        Event::Extras(ExtrasEvt::SavedMessages { request, messages })
    }

    /// The single queued extras command, a saved messages one.
    fn only_saved(state: &mut State) -> ExtrasCmd {
        match state.take_outbox().as_slice() {
            [Command::Extras(command)] => command.clone(),
            other => panic!("expected one extras command, got {other:?}"),
        }
    }

    #[test]
    fn save_queues_command_and_answer_fills_list() {
        let mut state = loaded();
        let _ = state.update(Message::SaveMessage(
            RoomId::from("!a:example.org"),
            EventId::from("$one"),
        ));
        let request = match only_saved(&mut state) {
            ExtrasCmd::SaveMessage {
                request,
                room,
                event,
            } => {
                assert_eq!(
                    (room, event),
                    (RoomId::from("!a:example.org"), EventId::from("$one"))
                );
                request
            }
            other => panic!("expected SaveMessage, got {other:?}"),
        };
        assert!(!state.is_message_saved(&RoomId::from("!a:example.org"), &EventId::from("$one")));
        state.on_event(&saved_event(
            Some(request),
            vec![saved("!a:example.org", "$one", "Alice", "A", "Hello")],
        ));
        assert!(state.is_message_saved(&RoomId::from("!a:example.org"), &EventId::from("$one")));
    }

    #[test]
    fn remove_is_optimistic_and_queues_command() {
        let mut state = loaded();
        state.on_event(&saved_event(
            None,
            vec![
                saved("!a:example.org", "$one", "Alice", "A", "Hello"),
                saved("!a:example.org", "$two", "Bob", "A", "World"),
            ],
        ));
        let _ = state.update(Message::RemoveSavedMessage(
            RoomId::from("!a:example.org"),
            EventId::from("$one"),
        ));
        assert!(!state.is_message_saved(&RoomId::from("!a:example.org"), &EventId::from("$one")));
        assert!(state.is_message_saved(&RoomId::from("!a:example.org"), &EventId::from("$two")));
        match only_saved(&mut state) {
            ExtrasCmd::RemoveSavedMessage { room, event, .. } => {
                assert_eq!(
                    (room, event),
                    (RoomId::from("!a:example.org"), EventId::from("$one"))
                );
            }
            other => panic!("expected RemoveSavedMessage, got {other:?}"),
        }
    }

    #[test]
    fn older_saved_answer_is_ignored_while_later_request_pending() {
        let mut state = loaded();
        let _ = state.update(Message::SaveMessage(
            RoomId::from("!a:example.org"),
            EventId::from("$one"),
        ));
        let first = match only_saved(&mut state) {
            ExtrasCmd::SaveMessage { request, .. } => request,
            other => panic!("expected SaveMessage, got {other:?}"),
        };
        let _ = state.update(Message::SaveMessage(
            RoomId::from("!a:example.org"),
            EventId::from("$two"),
        ));
        let _ = only_saved(&mut state);
        state.on_event(&saved_event(
            Some(first),
            vec![saved("!a:example.org", "$one", "Alice", "A", "Hello")],
        ));
        assert!(state.saved_messages.is_empty());
    }

    #[test]
    fn saved_push_ignored_while_pending_applied_when_idle_and_when_empty() {
        let mut state = loaded();
        let _ = state.update(Message::SaveMessage(
            RoomId::from("!a:example.org"),
            EventId::from("$one"),
        ));
        let request = match only_saved(&mut state) {
            ExtrasCmd::SaveMessage { request, .. } => request,
            other => panic!("expected SaveMessage, got {other:?}"),
        };
        state.on_event(&saved_event(
            None,
            vec![saved("!b:example.org", "$b", "Bob", "B", "Pushed")],
        ));
        assert!(state.saved_messages.is_empty());

        state.on_event(&saved_event(
            Some(request),
            vec![saved("!a:example.org", "$one", "Alice", "A", "Hello")],
        ));
        state.on_event(&saved_event(
            None,
            vec![saved("!b:example.org", "$b", "Bob", "B", "Pushed")],
        ));
        assert_eq!(state.saved_messages.len(), 1);
        assert!(state.is_message_saved(&RoomId::from("!b:example.org"), &EventId::from("$b")));
    }

    #[test]
    fn empty_saved_push_applies_while_pending() {
        let mut state = loaded();
        state.on_event(&saved_event(
            None,
            vec![saved("!a:example.org", "$one", "Alice", "A", "Hello")],
        ));
        let _ = state.update(Message::SaveMessage(
            RoomId::from("!a:example.org"),
            EventId::from("$two"),
        ));
        let _ = state.take_outbox();

        // The logout push: the request in flight will fail, the old messages must go now.
        state.on_event(&saved_event(None, Vec::new()));
        assert!(state.saved_messages.is_empty());
    }

    #[test]
    fn error_on_latest_saved_change_queues_one_refetch_and_sets_error() {
        let mut state = loaded();
        let _ = state.update(Message::SaveMessage(
            RoomId::from("!a:example.org"),
            EventId::from("$one"),
        ));
        let request = match only_saved(&mut state) {
            ExtrasCmd::SaveMessage { request, .. } => request,
            other => panic!("expected SaveMessage, got {other:?}"),
        };
        let error = |request| Event::Error {
            area: Area::Extras,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::Network,
        };
        state.on_event(&error(request));
        assert!(state.saved_error);
        let refetch = match only_saved(&mut state) {
            ExtrasCmd::GetSavedMessages { request } => request,
            other => panic!("expected GetSavedMessages, got {other:?}"),
        };
        // A failing refetch queues nothing more.
        state.on_event(&error(refetch));
        assert!(state.saved_error);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn saved_error_cleared_by_next_save() {
        let mut state = loaded();
        let _ = state.update(Message::RemoveSavedMessage(
            RoomId::from("!a:example.org"),
            EventId::from("$one"),
        ));
        let request = match only_saved(&mut state) {
            ExtrasCmd::RemoveSavedMessage { request, .. } => request,
            other => panic!("expected RemoveSavedMessage, got {other:?}"),
        };
        state.on_event(&Event::Error {
            area: Area::Extras,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::Network,
        });
        assert!(state.saved_error);
        let _ = state.update(Message::SaveMessage(
            RoomId::from("!a:example.org"),
            EventId::from("$one"),
        ));
        assert!(!state.saved_error);
    }

    #[test]
    fn filter_matches_sender_room_and_body_ignoring_case() {
        let mut state = loaded();
        state.on_event(&saved_event(
            None,
            vec![
                saved(
                    "!a:example.org",
                    "$one",
                    "Alice",
                    "General",
                    "Lunch at noon",
                ),
                saved("!d:example.org", "$two", "Bob", "Design", "Mockups"),
                saved(
                    "!a:example.org",
                    "$three",
                    "Carol",
                    "General",
                    "Final DESIGN review",
                ),
            ],
        ));
        assert_eq!(state.filtered_saved().len(), 3);

        state.saved_query = "  alice ".to_owned();
        let found: Vec<&str> = state
            .filtered_saved()
            .iter()
            .map(|saved| saved.body.as_str())
            .collect();
        assert_eq!(found, ["Lunch at noon"]);

        state.saved_query = "design".to_owned();
        let found: Vec<&str> = state
            .filtered_saved()
            .iter()
            .map(|saved| saved.body.as_str())
            .collect();
        assert_eq!(found, ["Mockups", "Final DESIGN review"]);

        let _ = state.update(Message::SavedSearch("zzz".to_owned()));
        assert!(state.filtered_saved().is_empty());
    }

    #[test]
    fn open_saved_messages_pushes_open_overlay_intent() {
        let mut state = loaded();
        let _ = state.update(Message::OpenSavedMessages);
        assert_eq!(state.take_intents(), vec![Intent::OpenOverlay]);
    }

    #[test]
    fn more_button_selects_the_subscriptions_page_and_asks_for_the_settings() {
        let mut state = loaded();
        let _ = state.update(Message::OpenSubscriptionSettings);
        assert_eq!(state.page, SettingsPage::Subscriptions);
        assert_eq!(state.take_intents(), vec![Intent::OpenSubscriptionSettings]);
    }

    #[test]
    fn jump_to_saved_pushes_jump_intent() {
        let mut state = loaded();
        let _ = state.update(Message::JumpToSaved(
            RoomId::from("!a:example.org"),
            EventId::from("$one"),
        ));
        assert_eq!(
            state.take_intents(),
            vec![Intent::JumpToEvent {
                room: RoomId::from("!a:example.org"),
                event: EventId::from("$one"),
            }]
        );
    }

    /// A state whose features were read, with the StatusControl feature on.
    fn status_loaded() -> State {
        let mut state = State::default();
        state.on_event(&features(&[FeatureId::StatusControl]));
        state.take_intents();
        state
    }

    /// The single queued extras command, a status mode one.
    fn only_status(state: &mut State) -> ExtrasCmd {
        match state.take_outbox().as_slice() {
            [Command::Extras(command)] => command.clone(),
            other => panic!("expected one extras command, got {other:?}"),
        }
    }

    #[test]
    fn set_status_mode_pushes_presence_and_queues_command() {
        let mut state = status_loaded();
        let _ = state.update(Message::SetStatusMode(StatusMode::Away));
        assert_eq!(state.status_mode(), StatusMode::Away);
        match only_status(&mut state) {
            ExtrasCmd::SetStatusMode { mode, .. } => assert_eq!(mode, StatusMode::Away),
            other => panic!("expected SetStatusMode, got {other:?}"),
        }
        assert_eq!(
            state.take_intents(),
            vec![Intent::ApplyPresence(Some((
                PresenceState::Unavailable,
                None
            )))]
        );
    }

    #[test]
    fn set_status_mode_ignored_while_feature_off() {
        let mut state = loaded();
        let _ = state.update(Message::SetStatusMode(StatusMode::Busy));
        assert_eq!(state.status_mode(), StatusMode::Automatic);
        assert!(state.take_outbox().is_empty());
        assert!(state.take_intents().is_empty());
    }

    #[test]
    fn applied_presence_is_offline_while_ghost() {
        let mut state = status_loaded();
        let _ = state.update(Message::SetStatusMode(StatusMode::Busy));
        let _ = state.take_outbox();
        let _ = state.take_intents();
        state.on_event(&features(&[FeatureId::StatusControl, FeatureId::GhostMode]));
        assert_eq!(
            state.take_intents(),
            vec![Intent::ApplyPresence(Some((PresenceState::Offline, None)))]
        );
        assert_eq!(state.status_mode(), StatusMode::Busy);
    }

    #[test]
    fn ghost_presence_is_offline_without_status_control() {
        let mut state = loaded();
        state.on_event(&features(&[FeatureId::GhostMode]));
        assert_eq!(
            state.applied_presence(),
            Some((PresenceState::Offline, None))
        );
        assert_eq!(state.status_mode(), StatusMode::Automatic);
    }

    #[test]
    fn ghost_toggle_pushes_apply_presence_both_ways() {
        let mut state = loaded();
        let _ = state.update(Message::Toggle(FeatureId::GhostMode, true));
        let (_, feature, enabled) = only_set(&mut state);
        assert_eq!((feature, enabled), (FeatureId::GhostMode, true));
        assert_eq!(
            state.take_intents(),
            vec![Intent::ApplyPresence(Some((PresenceState::Offline, None)))]
        );
        let _ = state.update(Message::Toggle(FeatureId::GhostMode, false));
        let (_, feature, enabled) = only_set(&mut state);
        assert_eq!((feature, enabled), (FeatureId::GhostMode, false));
        assert_eq!(state.take_intents(), vec![Intent::ApplyPresence(None)]);
    }

    #[test]
    fn ghost_stays_on_when_the_features_cannot_be_read() {
        let mut state = loaded();
        state.on_event(&features(&[FeatureId::GhostMode]));
        assert!(state.ghost_mode_on());
        // A change of another feature fails, and so does the refetch that reverts it.
        let _ = state.update(Message::Toggle(FeatureId::HideRoom, true));
        let (request, _, _) = only_set(&mut state);
        state.on_event(&Event::Error {
            area: Area::Extras,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::Network,
        });
        let refetch = match state.take_outbox().as_slice() {
            [Command::Extras(ExtrasCmd::GetFeatures { request })] => *request,
            other => panic!("expected one GetFeatures, got {other:?}"),
        };
        state.on_event(&Event::Error {
            area: Area::Extras,
            request: Some(refetch),
            kind: lattice_core::api::ErrorKind::Network,
        });
        assert!(!state.features_loaded());
        assert!(state.ghost_mode_on(), "the last known value is kept");
    }

    #[test]
    fn ghost_is_unknown_until_the_features_are_read() {
        let mut state = State::default();
        state.init();
        let read = state
            .take_outbox()
            .into_iter()
            .find_map(|command| match command {
                Command::Extras(ExtrasCmd::GetFeatures { request }) => Some(request),
                _ => None,
            })
            .expect("init reads the features");
        assert!(state.ghost_unknown());
        assert!(!state.ghost_mode_on());

        state.on_event(&Event::Extras(ExtrasEvt::Features {
            request: Some(read),
            enabled: vec![FeatureId::GhostMode],
        }));
        assert!(!state.ghost_unknown());
        assert!(state.ghost_mode_on());
    }

    #[test]
    fn ghost_is_off_when_the_read_fails_for_good() {
        let mut state = State::default();
        state.init();
        let read = state
            .take_outbox()
            .into_iter()
            .find_map(|command| match command {
                Command::Extras(ExtrasCmd::GetFeatures { request }) => Some(request),
                _ => None,
            })
            .expect("init reads the features");
        state.on_event(&Event::Error {
            area: Area::Extras,
            request: Some(read),
            kind: lattice_core::api::ErrorKind::Network,
        });
        assert!(!state.ghost_unknown());
        assert!(!state.ghost_mode_on());
    }

    #[test]
    fn login_push_applies_the_stored_mode() {
        let mut state = status_loaded();
        state.on_event(&Event::Extras(ExtrasEvt::StatusMode {
            request: None,
            mode: StatusMode::Online,
        }));
        assert_eq!(state.status_mode(), StatusMode::Online);
        assert_eq!(
            state.take_intents(),
            vec![Intent::ApplyPresence(Some((PresenceState::Online, None)))]
        );
    }

    #[test]
    fn turning_status_control_off_gives_presence_back() {
        let mut state = status_loaded();
        let _ = state.update(Message::SetStatusMode(StatusMode::Offline));
        let _ = state.take_intents();
        state.on_event(&features(&[]));
        assert_eq!(state.take_intents(), vec![Intent::ApplyPresence(None)]);
    }

    #[test]
    fn turning_status_control_on_applies_the_stored_mode() {
        let mut state = loaded();
        state.on_event(&Event::Extras(ExtrasEvt::StatusMode {
            request: None,
            mode: StatusMode::Away,
        }));
        assert!(state.take_intents().is_empty());
        state.on_event(&features(&[FeatureId::StatusControl]));
        assert_eq!(
            state.take_intents(),
            vec![Intent::ApplyPresence(Some((
                PresenceState::Unavailable,
                None
            )))]
        );
    }

    #[test]
    fn answer_to_older_status_change_is_ignored() {
        let mut state = status_loaded();
        let _ = state.update(Message::SetStatusMode(StatusMode::Away));
        let first = match only_status(&mut state) {
            ExtrasCmd::SetStatusMode { request, .. } => request,
            other => panic!("expected SetStatusMode, got {other:?}"),
        };
        let _ = state.update(Message::SetStatusMode(StatusMode::Busy));
        let _ = only_status(&mut state);
        state.on_event(&Event::Extras(ExtrasEvt::StatusMode {
            request: Some(first),
            mode: StatusMode::Online,
        }));
        assert_eq!(state.status_mode(), StatusMode::Busy);
    }

    #[test]
    fn failed_status_change_reverts_via_one_refetch() {
        let mut state = status_loaded();
        let _ = state.update(Message::SetStatusMode(StatusMode::Away));
        let request = match only_status(&mut state) {
            ExtrasCmd::SetStatusMode { request, .. } => request,
            other => panic!("expected SetStatusMode, got {other:?}"),
        };
        state.on_event(&Event::Error {
            area: Area::Extras,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::Network,
        });
        assert!(state.status_failed());
        let refetch = match only_status(&mut state) {
            ExtrasCmd::GetStatusMode { request } => request,
            other => panic!("expected GetStatusMode, got {other:?}"),
        };
        state.on_event(&Event::Extras(ExtrasEvt::StatusMode {
            request: Some(refetch),
            mode: StatusMode::Automatic,
        }));
        assert_eq!(state.status_mode(), StatusMode::Automatic);
        assert!(state.status_failed());
    }

    /// A state whose features were read, with the BlurMedia feature on, and the first choices
    /// read taken into account (the scope read as `scope`).
    fn blur_loaded(scope: &str) -> State {
        let mut state = State::default();
        state.on_event(&features(&[FeatureId::BlurMedia]));
        state.take_intents();
        state.on_event(&Event::Extras(ExtrasEvt::Choices {
            request: None,
            choices: vec![(ModChoice::BlurMediaScope, scope.to_owned())],
        }));
        state
    }

    /// The single queued extras command, a set choice one: its request and value.
    fn only_set_choice(state: &mut State) -> (RequestId, String) {
        match state.take_outbox().as_slice() {
            [
                Command::Extras(ExtrasCmd::SetChoice {
                    request,
                    choice: ModChoice::BlurMediaScope,
                    value,
                }),
            ] => (*request, value.clone()),
            other => panic!("expected one SetChoice, got {other:?}"),
        }
    }

    #[test]
    fn blur_scope_defaults_to_everywhere_until_read() {
        let state = State::default();
        assert_eq!(state.blur_scope(), blur_media::BlurScope::Everywhere);
        assert!(!state.blur_scope_loaded());
        assert!(!state.blur_media(false));
    }

    #[test]
    fn blur_scope_change_queues_set_choice() {
        let mut state = blur_loaded("everywhere");
        let _ = state.update(Message::SetBlurMediaScope(blur_media::BlurScope::NonDm));
        assert_eq!(state.blur_scope(), blur_media::BlurScope::NonDm);
        let (_, value) = only_set_choice(&mut state);
        assert_eq!(value, "non-dm");
    }

    #[test]
    fn blur_scope_change_ignored_while_feature_off() {
        let mut state = State::default();
        state.on_event(&features(&[]));
        state.on_event(&Event::Extras(ExtrasEvt::Choices {
            request: None,
            choices: vec![(ModChoice::BlurMediaScope, "everywhere".to_owned())],
        }));
        let _ = state.update(Message::SetBlurMediaScope(blur_media::BlurScope::NonDm));
        assert_eq!(state.blur_scope(), blur_media::BlurScope::Everywhere);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn blur_flag_follows_scope_and_dm() {
        let mut state = blur_loaded("everywhere");
        assert!(state.blur_media(true));
        assert!(state.blur_media(false));
        state.on_event(&Event::Extras(ExtrasEvt::Choices {
            request: None,
            choices: vec![(ModChoice::BlurMediaScope, "non-dm".to_owned())],
        }));
        assert!(!state.blur_media(true));
        assert!(state.blur_media(false));
        state.on_event(&features(&[]));
        assert!(!state.blur_media(false));
    }

    #[test]
    fn answer_to_older_blur_change_is_ignored() {
        let mut state = blur_loaded("everywhere");
        let _ = state.update(Message::SetBlurMediaScope(blur_media::BlurScope::NonDm));
        let (first, _) = only_set_choice(&mut state);
        let _ = state.update(Message::SetBlurMediaScope(
            blur_media::BlurScope::Everywhere,
        ));
        let _ = only_set_choice(&mut state);
        state.on_event(&Event::Extras(ExtrasEvt::Choices {
            request: Some(first),
            choices: vec![(ModChoice::BlurMediaScope, "non-dm".to_owned())],
        }));
        assert_eq!(state.blur_scope(), blur_media::BlurScope::Everywhere);
    }

    #[test]
    fn failed_blur_change_reverts_via_one_refetch() {
        let mut state = blur_loaded("everywhere");
        let _ = state.update(Message::SetBlurMediaScope(blur_media::BlurScope::NonDm));
        let (request, _) = only_set_choice(&mut state);
        state.on_event(&Event::Error {
            area: Area::Extras,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::Network,
        });
        assert!(state.blur_scope_failed());
        let refetch = match state.take_outbox().as_slice() {
            [Command::Extras(ExtrasCmd::GetChoices { request })] => *request,
            other => panic!("expected one GetChoices, got {other:?}"),
        };
        state.on_event(&Event::Extras(ExtrasEvt::Choices {
            request: Some(refetch),
            choices: vec![(ModChoice::BlurMediaScope, "everywhere".to_owned())],
        }));
        assert_eq!(state.blur_scope(), blur_media::BlurScope::Everywhere);
        assert!(state.blur_scope_failed());
    }

    #[test]
    fn logout_resets_blur_scope() {
        let mut state = blur_loaded("non-dm");
        state.on_event(&Event::Session(SessionEvt::LoggedOut { request: None }));
        assert_eq!(state.blur_scope(), blur_media::BlurScope::Everywhere);
        assert!(!state.blur_scope_loaded());
    }

    #[test]
    fn init_resets_status_mode_to_automatic() {
        let mut state = status_loaded();
        let _ = state.update(Message::SetStatusMode(StatusMode::Busy));
        state.init();
        assert_eq!(state.status_mode(), StatusMode::Automatic);
        assert!(!state.status_failed());
    }

    #[test]
    fn toggling_status_control_off_while_busy_gives_presence_back_once() {
        let mut state = status_loaded();
        let _ = state.update(Message::SetStatusMode(StatusMode::Busy));
        let _ = state.take_outbox();
        let _ = state.take_intents();
        let _ = state.update(Message::Toggle(FeatureId::StatusControl, false));
        assert_eq!(state.take_intents(), vec![Intent::ApplyPresence(None)]);
        state.on_event(&features(&[]));
        assert!(state.take_intents().is_empty());
    }

    #[test]
    fn toggling_status_control_on_applies_the_stored_away_once() {
        let mut state = loaded();
        state.on_event(&Event::Extras(ExtrasEvt::StatusMode {
            request: None,
            mode: StatusMode::Away,
        }));
        assert!(state.take_intents().is_empty());
        let _ = state.update(Message::Toggle(FeatureId::StatusControl, true));
        assert_eq!(
            state.take_intents(),
            vec![Intent::ApplyPresence(Some((
                PresenceState::Unavailable,
                None
            )))]
        );
        state.on_event(&features(&[FeatureId::StatusControl]));
        assert!(state.take_intents().is_empty());
    }

    #[test]
    fn failed_status_control_toggle_restores_presence_once() {
        let mut state = status_loaded();
        let _ = state.update(Message::SetStatusMode(StatusMode::Busy));
        let _ = state.take_outbox();
        let _ = state.take_intents();
        let _ = state.update(Message::Toggle(FeatureId::StatusControl, false));
        let request = match state.take_outbox().as_slice() {
            [Command::Extras(ExtrasCmd::SetFeature { request, .. })] => *request,
            other => panic!("expected SetFeature, got {other:?}"),
        };
        assert_eq!(state.take_intents(), vec![Intent::ApplyPresence(None)]);
        state.on_event(&Event::Error {
            area: Area::Extras,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::Network,
        });
        assert!(state.take_intents().is_empty());
        let refetch = match state.take_outbox().as_slice() {
            [Command::Extras(ExtrasCmd::GetFeatures { request })] => *request,
            other => panic!("expected GetFeatures, got {other:?}"),
        };
        state.on_event(&Event::Extras(ExtrasEvt::Features {
            request: Some(refetch),
            enabled: vec![FeatureId::StatusControl],
        }));
        assert_eq!(
            state.take_intents(),
            vec![Intent::ApplyPresence(Some((
                PresenceState::Unavailable,
                Some("Busy".to_owned())
            )))]
        );
    }

    #[test]
    fn logout_resets_status_and_ignores_the_answers_in_flight() {
        let mut state = status_loaded();
        let _ = state.update(Message::SetStatusMode(StatusMode::Busy));
        let request = match state.take_outbox().as_slice() {
            [Command::Extras(ExtrasCmd::SetStatusMode { request, .. })] => *request,
            other => panic!("expected SetStatusMode, got {other:?}"),
        };
        let _ = state.take_intents();
        state.on_event(&Event::Session(SessionEvt::LoggedOut { request: None }));
        assert_eq!(state.status_mode(), StatusMode::Automatic);
        assert!(state.take_intents().is_empty());

        state.on_event(&Event::Extras(ExtrasEvt::StatusMode {
            request: None,
            mode: StatusMode::Automatic,
        }));
        assert_eq!(state.status_mode(), StatusMode::Automatic);
        assert!(state.take_intents().is_empty());
        assert!(state.take_outbox().is_empty());

        state.on_event(&Event::Extras(ExtrasEvt::StatusMode {
            request: Some(request),
            mode: StatusMode::Busy,
        }));
        assert_eq!(state.status_mode(), StatusMode::Automatic);
        assert!(state.take_intents().is_empty());

        state.on_event(&Event::Error {
            area: Area::Extras,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::Network,
        });
        assert!(state.take_outbox().is_empty());
        assert!(state.take_intents().is_empty());
        assert!(!state.status_failed());
    }

    fn deleted_msg(room: &str, event: &str, body: &str) -> DeletedMessage {
        DeletedMessage {
            room: RoomId::from(room),
            event: EventId::from(event),
            sender: UserId::from("@someone:example.org"),
            body: body.to_owned(),
            formatted_body: None,
            ts_ms: 1_700_000_000_000,
        }
    }

    fn deleted_event(request: Option<RequestId>, messages: Vec<DeletedMessage>) -> Event {
        Event::Extras(ExtrasEvt::DeletedMessages { request, messages })
    }

    fn logger_error(request: RequestId) -> Event {
        Event::Error {
            area: Area::Extras,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::Network,
        }
    }

    /// The single queued extras command.
    fn only_logger(state: &mut State) -> ExtrasCmd {
        match state.take_outbox().as_slice() {
            [Command::Extras(command)] => command.clone(),
            other => panic!("expected one extras command, got {other:?}"),
        }
    }

    /// A loaded state whose message log holds `$a` and `$b` in `!a:example.org`.
    fn logger_loaded() -> State {
        let mut state = loaded();
        state.on_event(&deleted_event(
            None,
            vec![
                deleted_msg("!a:example.org", "$a", "A"),
                deleted_msg("!a:example.org", "$b", "B"),
            ],
        ));
        state
    }

    fn is_deleted(state: &State, event: &str) -> bool {
        state
            .deleted_message(&RoomId::from("!a:example.org"), &EventId::from(event))
            .is_some()
    }

    #[test]
    fn older_deleted_answer_is_ignored_while_later_request_pending() {
        let mut state = logger_loaded();
        let _ = state.update(Message::DismissDeleted(EventId::from("$a")));
        let first = match only_logger(&mut state) {
            ExtrasCmd::DismissDeleted { request, .. } => request,
            other => panic!("expected DismissDeleted, got {other:?}"),
        };
        let _ = state.update(Message::DismissDeleted(EventId::from("$b")));
        let second = match only_logger(&mut state) {
            ExtrasCmd::DismissDeleted { request, .. } => request,
            other => panic!("expected DismissDeleted, got {other:?}"),
        };
        state.on_event(&deleted_event(
            Some(first),
            vec![deleted_msg("!a:example.org", "$b", "B")],
        ));
        assert!(!is_deleted(&state, "$b"));
        state.on_event(&deleted_event(Some(second), vec![]));
        assert!(!is_deleted(&state, "$b"));
    }

    #[test]
    fn deleted_push_ignored_while_pending_applied_when_idle() {
        let mut state = logger_loaded();
        let _ = state.update(Message::DismissDeleted(EventId::from("$a")));
        let request = match only_logger(&mut state) {
            ExtrasCmd::DismissDeleted { request, .. } => request,
            other => panic!("expected DismissDeleted, got {other:?}"),
        };
        state.on_event(&deleted_event(
            None,
            vec![deleted_msg("!a:example.org", "$c", "C")],
        ));
        assert!(!is_deleted(&state, "$c"));
        state.on_event(&deleted_event(
            Some(request),
            vec![deleted_msg("!a:example.org", "$b", "B")],
        ));
        assert!(is_deleted(&state, "$b"));
        state.on_event(&deleted_event(
            None,
            vec![deleted_msg("!a:example.org", "$c", "C")],
        ));
        assert!(is_deleted(&state, "$c"));
        assert!(!is_deleted(&state, "$b"));
    }

    #[test]
    fn empty_deleted_push_applies_while_pending() {
        let mut state = logger_loaded();
        let _ = state.update(Message::DismissDeleted(EventId::from("$a")));
        let _ = state.take_outbox();
        state.on_event(&deleted_event(None, vec![]));
        assert!(!is_deleted(&state, "$b"));
    }

    #[test]
    fn dismiss_is_optimistic_and_queues_command() {
        let mut state = logger_loaded();
        let _ = state.update(Message::DismissDeleted(EventId::from("$a")));
        assert!(!is_deleted(&state, "$a"));
        assert!(is_deleted(&state, "$b"));
        match only_logger(&mut state) {
            ExtrasCmd::DismissDeleted { event, .. } => assert_eq!(event, EventId::from("$a")),
            other => panic!("expected DismissDeleted, got {other:?}"),
        }
    }

    #[test]
    fn error_on_latest_dismiss_queues_one_refetch() {
        let mut state = logger_loaded();
        let _ = state.update(Message::DismissDeleted(EventId::from("$a")));
        let request = match only_logger(&mut state) {
            ExtrasCmd::DismissDeleted { request, .. } => request,
            other => panic!("expected DismissDeleted, got {other:?}"),
        };
        state.on_event(&logger_error(request));
        assert!(state.deleted_error);
        let refetch = match only_logger(&mut state) {
            ExtrasCmd::GetDeletedMessages { request } => request,
            other => panic!("expected GetDeletedMessages, got {other:?}"),
        };
        // A failing refetch queues nothing more.
        state.on_event(&logger_error(refetch));
        assert!(state.deleted_error);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn clear_log_needs_a_second_confirm() {
        let mut state = logger_loaded();
        let _ = state.update(Message::ConfirmClearLog);
        assert!(state.take_outbox().is_empty());
        assert!(is_deleted(&state, "$a"));
        let _ = state.update(Message::AskClearLog);
        let _ = state.update(Message::ConfirmClearLog);
        assert!(matches!(
            only_logger(&mut state),
            ExtrasCmd::ClearMessageLog { .. }
        ));
        assert!(!is_deleted(&state, "$a"));
        assert!(!is_deleted(&state, "$b"));
    }

    #[test]
    fn cancel_clear_log_keeps_the_log_and_closes_the_confirm() {
        let mut state = logger_loaded();
        let _ = state.update(Message::AskClearLog);
        let _ = state.update(Message::CancelClearLog);
        assert!(!state.clear_confirming);
        assert!(state.take_outbox().is_empty());
        assert!(is_deleted(&state, "$a"));

        // The next press asks again instead of clearing.
        let _ = state.update(Message::ConfirmClearLog);
        assert!(state.take_outbox().is_empty());
        assert!(is_deleted(&state, "$a"));
    }

    #[test]
    fn leaving_the_page_cancels_clear_log() {
        let mut state = logger_loaded();
        let _ = state.update(Message::AskClearLog);
        let _ = state.update(Message::SelectPage(SettingsPage::Features));
        let _ = state.update(Message::ConfirmClearLog);
        assert!(state.take_outbox().is_empty());
        assert!(is_deleted(&state, "$a"));
    }

    #[test]
    fn live_deleted_event_joins_the_map() {
        let mut state = loaded();
        state.on_event(&Event::Extras(ExtrasEvt::Deleted {
            request: None,
            message: deleted_msg("!a:example.org", "$a", "A"),
        }));
        assert!(is_deleted(&state, "$a"));
        assert!(
            state
                .deleted_message(&RoomId::from("!other:example.org"), &EventId::from("$a"))
                .is_none()
        );
    }

    #[test]
    fn logout_clears_the_log_and_the_limits() {
        let mut state = logger_loaded();
        let _ = state.update(Message::LoggerEntriesInput("300".to_owned()));
        let _ = state.update(Message::ApplyLoggerLimits);
        let request = match only_logger(&mut state) {
            ExtrasCmd::SetLoggerLimits { request, .. } => request,
            other => panic!("expected SetLoggerLimits, got {other:?}"),
        };
        state.on_event(&Event::Session(SessionEvt::LoggedOut { request: None }));
        assert!(!is_deleted(&state, "$a"));
        assert_eq!(state.logger_limits, LogLimits::default());
        assert_eq!(state.entries_input, "2000");
        assert_eq!(state.body_input, "5000");
        // The answer in flight is no longer the latest.
        state.on_event(&Event::Extras(ExtrasEvt::LoggerLimits {
            request: Some(request),
            max_entries: 300,
            max_body: 5000,
        }));
        assert_eq!(state.logger_limits, LogLimits::default());
    }

    #[test]
    fn limits_are_clamped_and_sent_with_a_note() {
        let mut state = loaded();
        let _ = state.update(Message::LoggerEntriesInput("50".to_owned()));
        let _ = state.update(Message::LoggerBodyInput("99999".to_owned()));
        let _ = state.update(Message::ApplyLoggerLimits);
        assert_eq!(state.limit_note, Some(LimitNote::Clamped));
        match only_logger(&mut state) {
            ExtrasCmd::SetLoggerLimits {
                max_entries,
                max_body,
                ..
            } => assert_eq!(
                (max_entries, max_body),
                (LOGGER_LIMIT_MIN, LOGGER_LIMIT_MAX)
            ),
            other => panic!("expected SetLoggerLimits, got {other:?}"),
        }
        assert_eq!(state.entries_input, "100");
        assert_eq!(state.body_input, "20000");
    }

    #[test]
    fn limits_that_are_not_numbers_send_nothing() {
        let mut state = loaded();
        let _ = state.update(Message::LoggerEntriesInput("many".to_owned()));
        let _ = state.update(Message::ApplyLoggerLimits);
        assert_eq!(state.limit_note, Some(LimitNote::Invalid));
        assert!(state.take_outbox().is_empty());
        assert_eq!(state.logger_limits, LogLimits::default());
    }

    #[test]
    fn older_limits_answer_is_ignored_while_later_request_pending() {
        let mut state = loaded();
        let _ = state.update(Message::LoggerEntriesInput("500".to_owned()));
        let _ = state.update(Message::ApplyLoggerLimits);
        let first = match only_logger(&mut state) {
            ExtrasCmd::SetLoggerLimits { request, .. } => request,
            other => panic!("expected SetLoggerLimits, got {other:?}"),
        };
        let _ = state.update(Message::LoggerEntriesInput("300".to_owned()));
        let _ = state.update(Message::ApplyLoggerLimits);
        let second = match only_logger(&mut state) {
            ExtrasCmd::SetLoggerLimits { request, .. } => request,
            other => panic!("expected SetLoggerLimits, got {other:?}"),
        };
        state.on_event(&Event::Extras(ExtrasEvt::LoggerLimits {
            request: Some(first),
            max_entries: 500,
            max_body: 5000,
        }));
        assert_eq!(state.logger_limits.max_entries, 300);
        state.on_event(&Event::Extras(ExtrasEvt::LoggerLimits {
            request: Some(second),
            max_entries: 350,
            max_body: 5000,
        }));
        assert_eq!(state.logger_limits.max_entries, 350);
    }

    #[test]
    fn error_on_latest_limits_change_queues_one_refetch() {
        let mut state = loaded();
        let _ = state.update(Message::ApplyLoggerLimits);
        let request = match only_logger(&mut state) {
            ExtrasCmd::SetLoggerLimits { request, .. } => request,
            other => panic!("expected SetLoggerLimits, got {other:?}"),
        };
        state.on_event(&logger_error(request));
        assert!(state.limits_error);
        let refetch = match only_logger(&mut state) {
            ExtrasCmd::GetLoggerLimits { request } => request,
            other => panic!("expected GetLoggerLimits, got {other:?}"),
        };
        state.on_event(&logger_error(refetch));
        assert!(state.limits_error);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn limits_push_applies_only_when_idle() {
        let mut state = loaded();
        let _ = state.update(Message::ApplyLoggerLimits);
        let _ = state.take_outbox();
        state.on_event(&Event::Extras(ExtrasEvt::LoggerLimits {
            request: None,
            max_entries: 700,
            max_body: 700,
        }));
        assert_eq!(state.logger_limits, LogLimits::default());
    }

    #[test]
    fn read_limit_clamps_and_rejects_what_is_not_a_number() {
        assert_eq!(read_limit(" 250 "), Some((250, false)));
        assert_eq!(read_limit("20000"), Some((20_000, false)));
        assert_eq!(read_limit("0"), Some((100, true)));
        assert_eq!(read_limit("-3"), Some((100, true)));
        assert_eq!(read_limit("30000"), Some((20_000, true)));
        assert_eq!(read_limit("12a"), None);
        assert_eq!(read_limit(""), None);
    }

    #[test]
    fn read_limit_takes_an_optional_sign_and_ascii_digits_only() {
        assert_eq!(read_limit("+250"), Some((250, false)));
        assert_eq!(read_limit("-0"), Some((LOGGER_LIMIT_MIN, true)));
        assert_eq!(read_limit("+"), None);
        assert_eq!(read_limit("-"), None);
        assert_eq!(read_limit("--5"), None);
        assert_eq!(read_limit("1 000"), None);
        assert_eq!(read_limit("1.5"), None);
        assert_eq!(read_limit("1_000"), None);
        assert_eq!(read_limit("\u{661}\u{662}"), None);
    }

    #[test]
    fn read_limit_clamps_a_number_too_large_to_read_by_its_sign() {
        let forty = "9".repeat(40);
        assert_eq!(read_limit(&forty), Some((LOGGER_LIMIT_MAX, true)));
        assert_eq!(
            read_limit(&format!("+{forty}")),
            Some((LOGGER_LIMIT_MAX, true))
        );
        assert_eq!(
            read_limit(&format!("-{forty}")),
            Some((LOGGER_LIMIT_MIN, true))
        );
    }

    #[test]
    fn typed_fields_survive_the_answer_to_an_apply() {
        let mut state = loaded();
        let _ = state.update(Message::LoggerBodyInput("6000".to_owned()));
        let _ = state.update(Message::ApplyLoggerLimits);
        let request = match only_logger(&mut state) {
            ExtrasCmd::SetLoggerLimits { request, .. } => request,
            other => panic!("expected SetLoggerLimits, got {other:?}"),
        };
        let _ = state.update(Message::LoggerBodyInput("7000".to_owned()));
        state.on_event(&Event::Extras(ExtrasEvt::LoggerLimits {
            request: Some(request),
            max_entries: 2000,
            max_body: 6000,
        }));
        assert_eq!(state.logger_limits.max_body, 6000);
        assert_eq!(state.body_input, "7000");
    }

    #[test]
    fn limits_push_leaves_the_typed_fields_alone() {
        let mut state = loaded();
        let _ = state.update(Message::LoggerEntriesInput("300".to_owned()));
        state.on_event(&Event::Extras(ExtrasEvt::LoggerLimits {
            request: None,
            max_entries: 700,
            max_body: 5000,
        }));
        assert_eq!(state.logger_limits.max_entries, 700);
        assert_eq!(state.entries_input, "300");
    }

    #[test]
    fn failed_clear_shows_its_own_error_and_refetch_restores_the_log() {
        let mut state = logger_loaded();
        let _ = state.update(Message::AskClearLog);
        let _ = state.update(Message::ConfirmClearLog);
        let clear = match only_logger(&mut state) {
            ExtrasCmd::ClearMessageLog { request } => request,
            other => panic!("expected ClearMessageLog, got {other:?}"),
        };
        assert!(!is_deleted(&state, "$a"));
        state.on_event(&logger_error(clear));
        assert!(state.clear_failed);
        assert!(!state.deleted_error);
        let refetch = match only_logger(&mut state) {
            ExtrasCmd::GetDeletedMessages { request } => request,
            other => panic!("expected GetDeletedMessages, got {other:?}"),
        };
        state.on_event(&deleted_event(
            Some(refetch),
            vec![
                deleted_msg("!a:example.org", "$a", "A"),
                deleted_msg("!a:example.org", "$b", "B"),
            ],
        ));
        assert!(is_deleted(&state, "$a"));
        assert!(is_deleted(&state, "$b"));
        assert!(state.clear_failed);
    }

    #[test]
    fn failed_dismiss_shows_the_update_error_and_refetch_restores_the_entry() {
        let mut state = logger_loaded();
        let _ = state.update(Message::DismissDeleted(EventId::from("$a")));
        let request = match only_logger(&mut state) {
            ExtrasCmd::DismissDeleted { request, .. } => request,
            other => panic!("expected DismissDeleted, got {other:?}"),
        };
        state.on_event(&logger_error(request));
        assert!(state.deleted_error);
        assert!(!state.clear_failed);
        let refetch = match only_logger(&mut state) {
            ExtrasCmd::GetDeletedMessages { request } => request,
            other => panic!("expected GetDeletedMessages, got {other:?}"),
        };
        state.on_event(&deleted_event(
            Some(refetch),
            vec![
                deleted_msg("!a:example.org", "$a", "A"),
                deleted_msg("!a:example.org", "$b", "B"),
            ],
        ));
        assert!(is_deleted(&state, "$a"));
    }

    #[test]
    fn live_deleted_while_clear_is_pending_joins_until_the_clear_answer() {
        let mut state = logger_loaded();
        let _ = state.update(Message::AskClearLog);
        let _ = state.update(Message::ConfirmClearLog);
        let clear = match only_logger(&mut state) {
            ExtrasCmd::ClearMessageLog { request } => request,
            other => panic!("expected ClearMessageLog, got {other:?}"),
        };
        state.on_event(&Event::Extras(ExtrasEvt::Deleted {
            request: None,
            message: deleted_msg("!a:example.org", "$c", "C"),
        }));
        assert!(is_deleted(&state, "$c"));
        state.on_event(&deleted_event(Some(clear), vec![]));
        assert!(!is_deleted(&state, "$c"));
    }

    #[test]
    fn closing_the_dialog_cancels_clear_log() {
        let mut state = logger_loaded();
        let _ = state.update(Message::AskClearLog);
        state.overlay_closed();
        let _ = state.update(Message::ConfirmClearLog);
        assert!(state.take_outbox().is_empty());
        assert!(is_deleted(&state, "$a"));
    }

    #[test]
    fn turning_the_logger_off_on_its_page_cancels_clear_log() {
        let mut state = loaded();
        state.on_event(&features(&[FeatureId::MessageLogger]));
        let _ = state.update(Message::SelectPage(SettingsPage::MessageLogger));
        let _ = state.update(Message::AskClearLog);
        state.on_event(&features(&[]));
        assert_eq!(state.page, SettingsPage::Features);
        assert!(!state.clear_confirming);
    }

    #[test]
    fn message_logger_page_only_when_feature_on() {
        let mut state = State::default();
        state.on_event(&features(&[FeatureId::MessageLogger]));
        assert!(
            state
                .settings_pages()
                .contains(&SettingsPage::MessageLogger)
        );
        state.on_event(&features(&[]));
        assert!(
            !state
                .settings_pages()
                .contains(&SettingsPage::MessageLogger)
        );
    }

    fn sub(id: u64, room: &str, word: &str, total: u32, new: u32) -> Subscription {
        Subscription {
            id,
            room: RoomId::from(room),
            room_name: format!("Room {id}"),
            word: SubscriptionWord(word.to_owned()),
            days: 7,
            total,
            new,
        }
    }

    fn subscriptions_event(request: Option<RequestId>, subscriptions: Vec<Subscription>) -> Event {
        Event::Extras(ExtrasEvt::Subscriptions {
            request,
            subscriptions,
        })
    }

    /// A loaded state with the MessageSubscriptions feature on and no subscription yet.
    fn subscriptions_on() -> State {
        let mut state = loaded();
        state.on_event(&features(&[FeatureId::MessageSubscriptions]));
        state
    }

    /// The extras commands queued since the last call.
    fn queued(state: &mut State) -> Vec<ExtrasCmd> {
        state
            .take_outbox()
            .into_iter()
            .filter_map(|command| match command {
                Command::Extras(command) => Some(command),
                _ => None,
            })
            .collect()
    }

    /// The request of the only queued command, which must be a subscriptions one.
    fn only_subscription_request(state: &mut State) -> RequestId {
        match queued(state).as_slice() {
            [command] => request_of(command),
            other => panic!("expected one extras command, got {other:?}"),
        }
    }

    fn request_of(command: &ExtrasCmd) -> RequestId {
        match command {
            ExtrasCmd::GetSubscriptions { request }
            | ExtrasCmd::AddSubscription { request, .. }
            | ExtrasCmd::RemoveSubscription { request, .. }
            | ExtrasCmd::MarkSubscriptionSeen { request, .. }
            | ExtrasCmd::GetSubscriptionMatches { request, .. } => *request,
            other => panic!("expected a subscriptions command, got {other:?}"),
        }
    }

    fn subscription_error(request: RequestId) -> Event {
        Event::Error {
            area: Area::Extras,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::Network,
        }
    }

    #[test]
    fn older_subscriptions_answer_is_ignored_while_later_request_pending() {
        let mut state = subscriptions_on();
        state.on_event(&subscriptions_event(
            None,
            vec![
                sub(1, "!a:example.org", "rust", 1, 0),
                sub(2, "!b:example.org", "go", 1, 0),
            ],
        ));
        let _ = state.update(Message::RemoveSubscription(1));
        let first = only_subscription_request(&mut state);
        let _ = state.update(Message::RemoveSubscription(2));
        let second = only_subscription_request(&mut state);
        state.on_event(&subscriptions_event(
            Some(first),
            vec![
                sub(1, "!a:example.org", "rust", 1, 0),
                sub(2, "!b:example.org", "go", 1, 0),
            ],
        ));
        assert!(state.subscriptions().is_empty());
        state.on_event(&subscriptions_event(Some(second), Vec::new()));
        assert!(state.subscriptions().is_empty());
    }

    #[test]
    fn push_without_request_waits_while_a_request_is_pending() {
        let mut state = subscriptions_on();
        state.on_event(&subscriptions_event(
            None,
            vec![sub(1, "!a:example.org", "rust", 1, 0)],
        ));
        let _ = state.update(Message::RemoveSubscription(1));
        let request = only_subscription_request(&mut state);
        state.on_event(&subscriptions_event(
            None,
            vec![sub(1, "!a:example.org", "rust", 1, 0)],
        ));
        assert!(state.subscriptions().is_empty());
        state.on_event(&subscriptions_event(Some(request), Vec::new()));
        state.on_event(&subscriptions_event(
            None,
            vec![sub(2, "!b:example.org", "go", 1, 0)],
        ));
        assert_eq!(state.subscriptions().len(), 1);
    }

    #[test]
    fn empty_push_applies_while_a_request_is_pending() {
        let mut state = subscriptions_on();
        state.on_event(&subscriptions_event(
            None,
            vec![
                sub(1, "!a:example.org", "rust", 1, 0),
                sub(2, "!b:example.org", "go", 1, 0),
            ],
        ));
        let _ = state.update(Message::RemoveSubscription(1));
        let _ = only_subscription_request(&mut state);
        state.on_event(&subscriptions_event(None, Vec::new()));
        assert!(state.subscriptions().is_empty());
    }

    #[test]
    fn failed_remove_refetches_once_and_the_refetch_restores_the_list() {
        let mut state = subscriptions_on();
        let rows = vec![
            sub(1, "!a:example.org", "rust", 1, 0),
            sub(2, "!b:example.org", "go", 1, 0),
        ];
        state.on_event(&subscriptions_event(None, rows.clone()));
        let _ = state.update(Message::RemoveSubscription(1));
        let remove = only_subscription_request(&mut state);
        assert_eq!(state.subscriptions().len(), 1);
        state.on_event(&subscription_error(remove));
        let refetch = only_subscription_request(&mut state);
        assert!(state.remove_error);
        assert!(!state.subscription_error);
        state.on_event(&subscriptions_event(Some(refetch), rows));
        assert_eq!(state.subscriptions().len(), 2);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn failed_refetch_queues_no_more_requests() {
        let mut state = subscriptions_on();
        state.on_event(&subscriptions_event(
            None,
            vec![sub(1, "!a:example.org", "rust", 1, 0)],
        ));
        let _ = state.update(Message::RemoveSubscription(1));
        let remove = only_subscription_request(&mut state);
        state.on_event(&subscription_error(remove));
        let refetch = only_subscription_request(&mut state);
        state.on_event(&subscription_error(refetch));
        assert!(state.take_outbox().is_empty());
        assert!(state.subscription_error);
    }

    #[test]
    fn remove_is_optimistic_and_queues_one_command() {
        let mut state = subscriptions_on();
        state.on_event(&subscriptions_event(
            None,
            vec![
                sub(1, "!a:example.org", "rust", 1, 0),
                sub(2, "!b:example.org", "go", 1, 0),
            ],
        ));
        let _ = state.update(Message::RemoveSubscription(1));
        assert_eq!(state.subscriptions().len(), 1);
        match queued(&mut state).as_slice() {
            [ExtrasCmd::RemoveSubscription { id: 1, .. }] => {}
            other => panic!("expected RemoveSubscription for 1, got {other:?}"),
        }
    }

    #[test]
    fn click_queues_matches_and_mark_seen_and_opens_the_page() {
        let mut state = subscriptions_on();
        state.on_event(&subscriptions_event(
            None,
            vec![sub(1, "!a:example.org", "rust", 2, 2)],
        ));
        let _ = state.update(Message::OpenSubscription(1));
        assert_eq!(state.overlay_page, OverlayPage::Subscription(1));
        assert_eq!(state.take_intents().len(), 1);
        match queued(&mut state).as_slice() {
            [
                ExtrasCmd::GetSubscriptionMatches { id: 1, .. },
                ExtrasCmd::MarkSubscriptionSeen { id: 1, .. },
            ] => {}
            other => panic!("expected matches then mark seen, got {other:?}"),
        }
    }

    #[test]
    fn older_matches_answer_is_ignored_after_a_newer_read() {
        let mut state = subscriptions_on();
        state.on_event(&subscriptions_event(
            None,
            vec![sub(1, "!a:example.org", "rust", 2, 2)],
        ));
        let _ = state.update(Message::OpenSubscription(1));
        let first = match queued(&mut state).first() {
            Some(ExtrasCmd::GetSubscriptionMatches { request, .. }) => *request,
            other => panic!("expected matches read, got {other:?}"),
        };
        let _ = state.update(Message::OpenSubscription(1));
        let second = match queued(&mut state).first() {
            Some(ExtrasCmd::GetSubscriptionMatches { request, .. }) => *request,
            other => panic!("expected matches read, got {other:?}"),
        };
        let found = SubscriptionMatch {
            event: EventId::from("$event:example.org"),
            room: RoomId::from("!a:example.org"),
            sender: UserId::from("@someone:example.org"),
            sender_name: Some("Someone".to_owned()),
            body: "rust is nice".to_owned(),
            timestamp_ms: 1,
        };
        state.on_event(&Event::Extras(ExtrasEvt::SubscriptionMatches {
            request: first,
            id: 1,
            matches: vec![found.clone()],
        }));
        assert!(state.subscription_matches.is_empty());
        state.on_event(&Event::Extras(ExtrasEvt::SubscriptionMatches {
            request: second,
            id: 1,
            matches: vec![found],
        }));
        assert_eq!(state.subscription_matches.len(), 1);
    }

    #[test]
    fn changed_total_of_the_open_subscription_reads_its_matches_again() {
        let mut state = subscriptions_on();
        state.on_event(&subscriptions_event(
            None,
            vec![sub(1, "!a:example.org", "rust", 2, 2)],
        ));
        let _ = state.update(Message::OpenSubscription(1));
        let mark = match queued(&mut state).last() {
            Some(ExtrasCmd::MarkSubscriptionSeen { request, .. }) => *request,
            other => panic!("expected mark seen last, got {other:?}"),
        };
        state.on_event(&subscriptions_event(
            Some(mark),
            vec![sub(1, "!a:example.org", "rust", 3, 0)],
        ));
        match queued(&mut state).as_slice() {
            [ExtrasCmd::GetSubscriptionMatches { id: 1, .. }] => {}
            other => panic!("expected one matches read, got {other:?}"),
        }
    }

    #[test]
    fn add_validates_the_word_and_the_days_and_sends_nothing_when_invalid() {
        let mut state = subscriptions_on();
        let room = RoomId::from("!a:example.org");
        let _ = state.update(Message::OpenAddSubscription(room.clone()));
        assert_eq!(state.overlay_page, OverlayPage::AddSubscription(room));
        assert_eq!(state.add_days, SUBSCRIPTION_DEFAULT_DAYS.to_string());

        let _ = state.update(Message::SubscriptionWordInput(SubscriptionWord(
            "   ".into(),
        )));
        let _ = state.update(Message::SubmitSubscription);
        assert_eq!(state.add_note, Some(AddNote::InvalidWord));

        let _ = state.update(Message::SubscriptionWordInput(SubscriptionWord(
            "rust".into(),
        )));
        let _ = state.update(Message::SubscriptionDaysInput("3651".into()));
        let _ = state.update(Message::SubmitSubscription);
        assert_eq!(state.add_note, Some(AddNote::InvalidDays));
        assert!(queued(&mut state).is_empty());
    }

    #[test]
    fn valid_add_sends_the_trimmed_word_and_the_days() {
        let mut state = subscriptions_on();
        let room = RoomId::from("!a:example.org");
        let _ = state.update(Message::OpenAddSubscription(room.clone()));
        let _ = state.update(Message::SubscriptionWordInput(SubscriptionWord(
            "  Rust ".into(),
        )));
        let _ = state.update(Message::SubscriptionDaysInput("0".into()));
        let _ = state.update(Message::SubmitSubscription);
        match queued(&mut state).as_slice() {
            [
                ExtrasCmd::AddSubscription {
                    room: sent_room,
                    word,
                    days: 0,
                    ..
                },
            ] => {
                assert_eq!(sent_room, &room);
                assert_eq!(word.0, "Rust");
            }
            other => panic!("expected AddSubscription, got {other:?}"),
        }
    }

    #[test]
    fn add_answer_opens_the_new_subscription() {
        let mut state = subscriptions_on();
        let room = RoomId::from("!a:example.org");
        let _ = state.update(Message::OpenAddSubscription(room.clone()));
        let _ = state.update(Message::SubscriptionWordInput(SubscriptionWord(
            "Rust".into(),
        )));
        let _ = state.update(Message::SubmitSubscription);
        let add = only_subscription_request(&mut state);
        state.on_event(&subscriptions_event(
            Some(add),
            vec![sub(5, "!a:example.org", "rust", 0, 0)],
        ));
        assert_eq!(state.overlay_page, OverlayPage::Subscription(5));
        let kinds: Vec<ExtrasCmd> = queued(&mut state);
        assert!(matches!(
            kinds.as_slice(),
            [
                ExtrasCmd::GetSubscriptionMatches { id: 5, .. },
                ExtrasCmd::MarkSubscriptionSeen { id: 5, .. },
            ]
        ));
    }

    #[test]
    fn add_answer_without_the_word_or_an_error_says_it_failed() {
        let mut state = subscriptions_on();
        let room = RoomId::from("!a:example.org");
        let _ = state.update(Message::OpenAddSubscription(room));
        let _ = state.update(Message::SubscriptionWordInput(SubscriptionWord(
            "Rust".into(),
        )));
        let _ = state.update(Message::SubmitSubscription);
        let add = only_subscription_request(&mut state);
        state.on_event(&subscriptions_event(Some(add), Vec::new()));
        assert_eq!(state.add_note, Some(AddNote::Failed));
        assert!(matches!(
            state.overlay_page,
            OverlayPage::AddSubscription(_)
        ));

        let _ = state.update(Message::SubmitSubscription);
        let add = only_subscription_request(&mut state);
        state.on_event(&subscription_error(add));
        assert_eq!(state.add_note, Some(AddNote::Failed));
        assert!(!state.subscription_error);
    }

    #[test]
    fn subscriptions_page_only_when_feature_on() {
        let mut state = State::default();
        state.on_event(&features(&[FeatureId::MessageSubscriptions]));
        assert!(
            state
                .settings_pages()
                .contains(&SettingsPage::Subscriptions)
        );
        state.on_event(&features(&[]));
        assert!(
            !state
                .settings_pages()
                .contains(&SettingsPage::Subscriptions)
        );
    }

    /// The request of the matches read at the head of the queue.
    fn matches_request(state: &mut State) -> RequestId {
        match queued(state).first() {
            Some(ExtrasCmd::GetSubscriptionMatches { request, .. }) => *request,
            other => panic!("expected matches read, got {other:?}"),
        }
    }

    /// The request of the mark seen at the tail of the queue.
    fn mark_request(state: &mut State) -> RequestId {
        match queued(state).last() {
            Some(ExtrasCmd::MarkSubscriptionSeen { request, .. }) => *request,
            other => panic!("expected mark seen last, got {other:?}"),
        }
    }

    #[test]
    fn add_answer_after_the_dialog_closed_does_not_switch_the_page() {
        let mut state = subscriptions_on();
        let room = RoomId::from("!a:example.org");
        let _ = state.update(Message::OpenAddSubscription(room.clone()));
        let _ = state.update(Message::SubscriptionWordInput(SubscriptionWord(
            "Rust".into(),
        )));
        let _ = state.update(Message::SubmitSubscription);
        let add = only_subscription_request(&mut state);
        state.overlay_closed();
        state.on_event(&subscriptions_event(
            Some(add),
            vec![sub(5, "!a:example.org", "rust", 0, 0)],
        ));
        assert_eq!(state.overlay_page, OverlayPage::AddSubscription(room));
        assert!(state.subscription_add.is_none());
        assert!(queued(&mut state).is_empty());
    }

    #[test]
    fn add_answer_of_an_earlier_submit_does_not_switch_the_page() {
        let mut state = subscriptions_on();
        let room = RoomId::from("!a:example.org");
        let _ = state.update(Message::OpenAddSubscription(room.clone()));
        let _ = state.update(Message::SubscriptionWordInput(SubscriptionWord(
            "rust".into(),
        )));
        let _ = state.update(Message::SubmitSubscription);
        let first = only_subscription_request(&mut state);
        let _ = state.update(Message::SubmitSubscription);
        let second = only_subscription_request(&mut state);
        state.on_event(&subscriptions_event(
            Some(first),
            vec![sub(5, "!a:example.org", "rust", 0, 0)],
        ));
        assert_eq!(state.overlay_page, OverlayPage::AddSubscription(room));
        assert!(state.subscription_add.is_some());
        state.on_event(&subscriptions_event(
            Some(second),
            vec![sub(6, "!a:example.org", "rust", 0, 0)],
        ));
        assert_eq!(state.overlay_page, OverlayPage::Subscription(6));
    }

    #[test]
    fn only_the_latest_matches_read_failure_shows_the_matches_error() {
        let mut state = subscriptions_on();
        state.on_event(&subscriptions_event(
            None,
            vec![sub(1, "!a:example.org", "rust", 2, 2)],
        ));
        let _ = state.update(Message::OpenSubscription(1));
        let first = matches_request(&mut state);
        let _ = state.update(Message::OpenSubscription(1));
        let second = matches_request(&mut state);
        state.on_event(&subscription_error(first));
        assert!(!state.matches_error);
        assert_eq!(state.matches_latest, Some(second));
        state.on_event(&subscription_error(second));
        assert!(state.matches_error);
        assert!(state.matches_latest.is_none());
        assert!(!state.subscription_error);
        assert!(!state.remove_error);
    }

    #[test]
    fn the_matches_are_loading_until_their_answer() {
        let mut state = subscriptions_on();
        state.on_event(&subscriptions_event(
            None,
            vec![sub(1, "!a:example.org", "rust", 2, 2)],
        ));
        let _ = state.update(Message::OpenSubscription(1));
        let request = matches_request(&mut state);
        assert!(state.matches_latest.is_some());
        state.on_event(&Event::Extras(ExtrasEvt::SubscriptionMatches {
            request,
            id: 1,
            matches: Vec::new(),
        }));
        assert!(state.matches_latest.is_none());
        assert!(!state.matches_error);
    }

    #[test]
    fn failed_mark_seen_shows_no_error_and_refetches_the_list_once() {
        let mut state = subscriptions_on();
        state.on_event(&subscriptions_event(
            None,
            vec![sub(1, "!a:example.org", "rust", 2, 2)],
        ));
        let _ = state.update(Message::OpenSubscription(1));
        let mark = mark_request(&mut state);
        state.on_event(&subscription_error(mark));
        assert!(!state.subscription_error);
        assert!(!state.remove_error);
        let _ = only_subscription_request(&mut state);
    }

    #[test]
    fn a_new_count_change_of_the_open_subscription_reads_it_again_and_marks_it_seen() {
        let mut state = subscriptions_on();
        state.on_event(&subscriptions_event(
            None,
            vec![sub(1, "!a:example.org", "rust", 2, 0)],
        ));
        let _ = state.update(Message::OpenSubscription(1));
        let mark = mark_request(&mut state);
        state.on_event(&subscriptions_event(
            Some(mark),
            vec![sub(1, "!a:example.org", "rust", 2, 0)],
        ));
        let _ = queued(&mut state);
        state.on_event(&subscriptions_event(
            None,
            vec![sub(1, "!a:example.org", "rust", 2, 3)],
        ));
        match queued(&mut state).as_slice() {
            [
                ExtrasCmd::GetSubscriptionMatches { id: 1, .. },
                ExtrasCmd::MarkSubscriptionSeen { id: 1, .. },
            ] => {}
            other => panic!("expected matches read then mark seen, got {other:?}"),
        }
    }

    #[test]
    fn logout_forgets_the_subscriptions_and_the_matches_in_flight() {
        let mut state = subscriptions_on();
        state.on_event(&subscriptions_event(
            None,
            vec![sub(1, "!a:example.org", "rust", 2, 2)],
        ));
        let _ = state.update(Message::OpenSubscription(1));
        let request = matches_request(&mut state);
        state.on_event(&Event::Session(SessionEvt::LoggedOut { request: None }));
        assert!(state.subscriptions().is_empty());
        assert!(state.subscription_matches.is_empty());
        assert!(state.subscription_latest.is_none());
        assert!(state.matches_latest.is_none());
        assert!(!state.matches_error);
        assert!(state.subscription_add.is_none());
        state.on_event(&Event::Extras(ExtrasEvt::SubscriptionMatches {
            request,
            id: 1,
            matches: vec![SubscriptionMatch {
                event: EventId::from("$event:example.org"),
                room: RoomId::from("!a:example.org"),
                sender: UserId::from("@someone:example.org"),
                sender_name: None,
                body: "rust".to_owned(),
                timestamp_ms: 1,
            }],
        }));
        assert!(state.subscription_matches.is_empty());
    }

    #[test]
    fn jump_to_match_asks_to_open_the_room_at_the_event() {
        let mut state = subscriptions_on();
        let room = RoomId::from("!a:example.org");
        let event = EventId::from("$event:example.org");
        let _ = state.update(Message::JumpToMatch(room.clone(), event.clone()));
        match state.take_intents().as_slice() {
            [
                Intent::JumpToEvent {
                    room: sent_room,
                    event: sent_event,
                },
            ] => {
                assert_eq!(sent_room, &room);
                assert_eq!(sent_event, &event);
            }
            other => panic!("expected JumpToEvent, got {other:?}"),
        }
    }

    #[test]
    fn the_word_limit_counts_characters_not_bytes() {
        let longest = "a".repeat(100);
        assert_eq!(read_word(&longest), Some(longest.clone()));
        assert_eq!(read_word(&"a".repeat(101)), None);
        // One emoji is one character, however many bytes it takes.
        let crabs = "\u{1F980}".repeat(100);
        assert_eq!(read_word(&crabs), Some(crabs.clone()));
        assert_eq!(read_word(&"\u{1F980}".repeat(101)), None);
        assert_eq!(read_word("   "), None);
        assert_eq!(read_word("  rust  "), Some("rust".to_owned()));
    }

    #[test]
    fn the_look_back_is_a_whole_number_of_days_up_to_the_maximum() {
        assert_eq!(read_days("0"), Some(0));
        assert_eq!(read_days(" 3650 "), Some(3650));
        assert_eq!(read_days("3651"), None);
        assert_eq!(read_days("seven"), None);
        assert_eq!(read_days("7.5"), None);
        assert_eq!(read_days("-1"), None);
        assert_eq!(read_days(""), None);
    }
}
