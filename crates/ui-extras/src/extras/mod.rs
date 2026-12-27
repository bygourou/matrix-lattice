//! Native mods (features tab, mod UIs) (W10).
//!
//! The screen never talks to the core. `update` and the events queue [`Command`]s, the app
//! sends what [`State::take_outbox`] returns, and the core's answers come back to
//! [`State::on_event`].

pub mod autocorrect;
pub mod blur_media;
pub mod code_previews;
pub mod custom_commands;
pub mod event_links;
mod events;
pub mod gif_picker;
pub mod hidden_rooms;
pub mod message_logger;
pub mod mods;
pub mod notification_sounds;
pub mod pinned_rooms;
pub mod playback_speed;
pub mod saved_messages;
pub mod sections;
pub mod settings;
pub mod split_long_messages;
pub mod split_messages;
pub mod status;
pub use crate::widgets::streamer;
pub mod subscription_page;
pub mod subscriptions;
pub mod text_mods;
pub mod themes;
mod update;
pub mod upload_mods;

use std::collections::{BTreeSet, HashMap};
use std::time::Instant;

use core_api::extras::{
    ComposerText, DeletedMessage, FolderId, GifProvider, HiddenRoom, LOGGER_DEFAULT_BODY,
    LOGGER_DEFAULT_ENTRIES, LOGGER_LIMIT_MAX, LOGGER_LIMIT_MIN, ModChoice, MuteDuration,
    PinnedRoom, PreloadAggressiveness, RoomListSection, SUBSCRIPTION_DEFAULT_DAYS,
    SUBSCRIPTION_WORD_MAX_CHARS, SavedMessage, Secret, StatusMode, Subscription, SubscriptionMatch,
    SubscriptionWord, TimedMute, TranslateText,
};
use core_api::rooms::RoomListFilter;
use core_api::session::PresenceState;
use core_api::{
    Area, Command, Event, EventId, ExtrasCmd, ExtrasEvt, FeatureId, RequestId, RoomId, SessionEvt,
};
use iced::{Element, Task};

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
    /// Whether the last choices failure was the user notes byte budget.
    choices_error_too_large: bool,
    /// The settings page shown.
    page: SettingsPage,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
    /// Requests of the app waiting for it to act on them.
    intents: Vec<Intent>,
    /// The Autocorrect mod: the checks of the composers, and its settings.
    autocorrect: autocorrect::State,
    /// The Themes mod: the themes of the account, their editor and the applied tokens.
    themes: themes::State,
    /// The Split long messages mod: its settings for the composers.
    split_long_messages: split_long_messages::State,
    /// The Custom commands mod: the commands handed to the composers.
    custom_commands: custom_commands::State,
    /// The playback speed chosen this session (1x -> 1.5x -> 2x -> 0.5x), `None` until the
    /// feature is known or while it is off.
    playback_speed_session: Option<playback_speed::PlaybackSpeed>,
    /// The custom notification sounds of the account: sounds, volume, room overrides.
    sounds: notification_sounds::SoundsState,
    /// The Code link previews mod: its settings page (hosts and tokens).
    code_previews: code_previews::State,
    /// The mods of the table in `mods.rs`, each with its own state.
    mods: mods::Mods,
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
    /// The settings page of a mod of `mods.rs`. Shown when its feature is on.
    Mod(mods::Page),
    /// The Split long messages settings. Shown when the SplitLongMessages feature is on.
    SplitLongMessages,
    /// The custom commands list editor. Shown when the CustomCommands feature is on.
    CustomCommands,
    /// The default playback speed and whether the last speed is remembered. Shown when the
    /// PlaybackSpeed feature is on.
    PlaybackSpeed,
    /// The custom notification sounds: default and mention sounds, volume. Shown when the
    /// CustomNotificationSounds feature is on.
    NotificationSounds,
    /// The code link previews settings: the hosts and their tokens. Shown when the
    /// CodeLinkPreviews feature is on.
    CodePreviews,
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
    /// The dialog of a mod of `mods.rs`.
    Mod(mods::Page),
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
    /// The user submitted the GIF search (Enter or the Search button).
    GifSearchSubmit,
    /// The pause after a typed GIF query ran out (the number is the query's generation).
    GifSearchDue(u64),
    /// The pointer entered (`Some`) or left (`None`) a GIF tile (its serial).
    GifHover(Option<u64>),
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
    /// The user chose a PreloadOnHover aggressiveness level on the Features page.
    SetPreloadAggressiveness(PreloadAggressiveness),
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
    /// A message of the Split long messages mod (its settings page).
    SplitLongMessages(split_long_messages::Message),
    /// A message of the Custom commands mod (its settings page).
    CustomCommands(custom_commands::Message),
    /// The user chose the default playback speed.
    SetPlaybackSpeedDefault(playback_speed::PlaybackSpeed),
    /// The user switched remembering the last playback speed on or off.
    SetPlaybackSpeedRemember(bool),
    /// A message of the custom notification sounds screen or room section.
    NotificationSounds(notification_sounds::Message),
    /// The user switched the "Keep notes on this device only" sub-setting.
    SetUserNotesLocalOnly(bool),
    /// A message of the Code link previews mod (its settings page).
    CodePreviews(code_previews::Message),
    /// A message of a mod of `mods.rs`.
    Mod(mods::Message),
}

/// What the mods ask the app to do (drained by the app after each update).
#[derive(Debug, Clone, PartialEq)]
pub enum Intent {
    /// Shows a folder in the room list, once it is created.
    ShowFolder(FolderId),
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
    /// Opens the message of a reminder, from the list of the reminders: like
    /// [`Intent::JumpToEvent`], and the reminder goes if it fired.
    OpenReminder {
        /// Room holding the message.
        room: RoomId,
        /// The message.
        event: EventId,
    },
    /// Opens the extras dialog (the saved messages button of the space bar).
    OpenOverlay,
    /// A mod asks for its dialog. The extras screen shows it and gives the app
    /// [`Intent::OpenOverlay`].
    OpenModDialog(mods::Page),
    /// Closes the extras dialog, if it is the dialog shown.
    CloseOverlay,
    /// A mod asks for its settings page. The extras screen selects it and gives the app
    /// [`Intent::OpenExtensionsSettings`].
    OpenModSettings(mods::Page),
    /// Opens the user settings on the Extensions tab, on the page selected.
    OpenExtensionsSettings,
    /// Puts a translation in place of a draft, if the composer still holds that draft.
    ReplaceDraft {
        /// The room of the composer.
        room: RoomId,
        /// The thread of the composer, `None` for the main timeline.
        thread: Option<EventId>,
        /// The draft translated.
        old: TranslateText,
        /// Its translation.
        new: TranslateText,
    },
    /// Shows a short message at the bottom of the window.
    Toast(String),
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
    /// The Image editor mod has a picture open: the app shows it over the whole window.
    OpenImageEditor,
    /// The image editor closed: the composer it was opened from takes the keys again.
    CloseImageEditor(autocorrect::ComposerSlot),
    /// The user ended the edits of a picture: the app gives them to its composer.
    ApplyImageEdit {
        /// The composer the picture is in.
        slot: autocorrect::ComposerSlot,
        /// The attachment.
        id: u64,
        /// What to do to the picture, from what it was at first.
        edit: std::sync::Arc<crate::image_edit::Edit>,
    },
    /// The Themes mod opened its editor: the app shows it beside the shell, in place of the dialog
    /// it was opened from.
    OpenThemeEditor,
    /// The theme editor closed.
    CloseThemeEditor,
    /// The theme editor asks for an image: the app opens the file dialog, reads the image on the
    /// blocking pool and answers with `editor::Message::Image` carrying the same `serial`.
    PickThemeEditorImage {
        /// The number of the request.
        serial: u64,
        /// What the image is for.
        image: themes::editor::ImageUse,
    },
    /// The Themes mod asks the app to copy the text of a theme to the clipboard.
    CopyTheme(core_api::extras::ThemeText),
    /// The Themes mod asks the app where to write a theme, and to write it. The answer is
    /// `themes::Message::Exported`, or nothing when the dialog is cancelled.
    ExportTheme {
        /// The ID of the theme.
        id: String,
        /// Its name, the start of the file name.
        name: String,
        /// The text of the file.
        text: core_api::extras::ThemeText,
    },
    /// The Custom commands mod asks the app to copy `text` to the clipboard.
    CopyText(String),
    /// The Custom notification sounds mod asks for a sound file: the app opens the file dialog,
    /// validates the chosen file and gives the result back to the mod.
    PickNotificationSound,
    /// The mod asks to play a sound file (a Play test), at a volume in percent. The app reads the
    /// file and plays it off the UI thread.
    PlayNotificationSound {
        /// The sound file to play.
        path: std::path::PathBuf,
        /// Volume in percent.
        volume: u8,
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
        self.mods.reset();
        self.code_previews.reset();
        self.split_long_messages.reset();
        self.custom_commands.reset();
        self.playback_speed_session = None;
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
        self.choices_error_too_large = false;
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
        self.read_notification_sounds();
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

    /// How eagerly the PreloadOnHover mod preloads: Balanced until the core has answered.
    pub fn preload_aggressiveness(&self) -> PreloadAggressiveness {
        self.choice_value(ModChoice::PreloadOnHoverAggressiveness)
            .and_then(PreloadAggressiveness::from_key)
            .unwrap_or_default()
    }

    /// Whether the preload aggressiveness was read (or changed) since the session started.
    pub fn preload_aggressiveness_loaded(&self) -> bool {
        self.choice_value(ModChoice::PreloadOnHoverAggressiveness)
            .is_some()
    }

    /// Whether the last change of the preload aggressiveness failed.
    pub fn preload_aggressiveness_failed(&self) -> bool {
        self.choices_error
    }

    /// Whether the UserNotes feature is on: private notes are shown on profiles and in the
    /// member list.
    pub fn user_notes_on(&self) -> bool {
        self.is_enabled(FeatureId::UserNotes)
    }

    /// Whether the user wants notes on this device only.
    pub fn user_notes_local_only(&self) -> bool {
        self.choice_value(ModChoice::UserNotesLocalOnly)
            .is_none_or(|value| value == core_api::extras::USER_NOTES_LOCAL)
    }

    /// Whether the local-only choice was read (or changed) since the session started.
    pub fn user_notes_local_only_loaded(&self) -> bool {
        self.choice_value(ModChoice::UserNotesLocalOnly).is_some()
    }

    /// Whether the last change of the local-only choice failed.
    pub fn user_notes_local_only_failed(&self) -> bool {
        self.choices_error
    }

    /// Whether the failed choices change hit the notes byte budget.
    pub fn user_notes_switch_too_large(&self) -> bool {
        self.choices_error_too_large
    }

    /// Whether the CodeLinkPreviews feature is on: cards are shown for code links.
    pub fn code_link_previews_on(&self) -> bool {
        self.is_enabled(FeatureId::CodeLinkPreviews)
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

    /// Whether the features of the mods that keep their own state are on: Autocorrect, Themes,
    /// SplitLongMessages, CustomCommands and CodePreviews. The mods of `mods.rs` keep theirs.
    pub(super) fn mod_features(&self) -> (bool, bool, bool, bool, bool) {
        (
            self.autocorrect_on(),
            self.is_enabled(FeatureId::Themes),
            self.is_enabled(FeatureId::SplitLongMessages),
            self.is_enabled(FeatureId::CustomCommands),
            self.is_enabled(FeatureId::CodeLinkPreviews),
        )
    }

    /// Tells the mods whose feature switched since `before` (see [`State::mod_features`]). Called
    /// wherever the set of features changes, the optimistic toggle included: a mod that is
    /// told only by the core's answer never hears of a switch the toggle already applied, and
    /// stays off (the applied themes, for one, are then ignored until the next start).
    pub(super) fn sync_mod_features(&mut self, before: (bool, bool, bool, bool, bool)) {
        self.mods.sync_features(self.features.as_ref());
        let now = self.mod_features();
        if now.0 != before.0 {
            self.autocorrect.feature_changed(now.0);
        }
        if now.1 != before.1 {
            self.themes.feature_changed(now.1);
        }
        if now.2 != before.2 {
            self.split_long_messages.feature_changed(now.2);
        }
        if now.3 != before.3 {
            self.custom_commands.feature_changed(now.3);
        }
        if now.4 != before.4 {
            self.code_previews.feature_changed(now.4);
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
        self.set_choice(ModChoice::BlurMediaScope, scope.value());
    }

    /// Sets the PreloadOnHover aggressiveness at once and queues the change for the core. Ignored
    /// while the PreloadOnHover feature is off.
    fn set_preload_aggressiveness(&mut self, level: PreloadAggressiveness) {
        if !self.preload_on_hover_on() {
            return;
        }
        self.set_choice(ModChoice::PreloadOnHoverAggressiveness, level.key());
    }

    /// Sets "Keep notes on this device only" at once and queues the choice for the core. Ignored
    /// while the UserNotes feature is off or the choice is not loaded yet.
    fn set_user_notes_local_only(&mut self, local: bool) {
        if !self.user_notes_on() || !self.user_notes_local_only_loaded() {
            return;
        }
        let value = if local {
            core_api::extras::USER_NOTES_LOCAL
        } else {
            core_api::extras::USER_NOTES_SYNCED
        };
        self.set_choice(ModChoice::UserNotesLocalOnly, value);
    }

    /// Stores a mod choice optimistically and queues the change for the core.
    fn set_choice(&mut self, choice: ModChoice, value: &str) {
        self.set_choice_value(choice, value);
        self.choices_error = false;
        self.choices_error_too_large = false;
        self.choices_reverting = false;
        let request = RequestId::next();
        self.choices_pending = Some(request);
        self.choices_latest = Some(request);
        self.outbox.push(Command::Extras(ExtrasCmd::SetChoice {
            request,
            choice,
            value: value.to_owned(),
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
        for page in self.mods.settings_pages() {
            if self.is_enabled(page.feature()) {
                pages.push(SettingsPage::Mod(page));
            }
        }
        if self.is_enabled(FeatureId::SplitLongMessages) {
            pages.push(SettingsPage::SplitLongMessages);
        }
        if self.is_enabled(FeatureId::CustomCommands) {
            pages.push(SettingsPage::CustomCommands);
        }
        if self.is_enabled(FeatureId::PlaybackSpeed) {
            pages.push(SettingsPage::PlaybackSpeed);
        }
        if self.is_enabled(FeatureId::CustomNotificationSounds) {
            pages.push(SettingsPage::NotificationSounds);
        }
        if self.is_enabled(FeatureId::CodeLinkPreviews) {
            pages.push(SettingsPage::CodePreviews);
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

    /// Whether the PreloadOnHover feature is on: resting the pointer on a room opens its
    /// timeline in the background, so clicking it feels instant.
    pub fn preload_on_hover_on(&self) -> bool {
        self.is_enabled(FeatureId::PreloadOnHover)
    }

    /// The text replacement rules the composers apply to the text they send, compiled. Empty while
    /// the TextReplace feature is off.
    pub fn text_rules(&self) -> &[text_mods::CompiledRule] {
        self.mods.text_replace.compiled()
    }

    /// Sets how the mods write the times: on a 12-hour clock or a 24-hour one.
    pub fn set_twelve_hour(&mut self, on: bool) {
        self.mods.message_reminders.set_twelve_hour(on);
    }

    /// The mods of `mods.rs`, for the entries they add to the menus and the bars.
    pub fn mods(&self) -> &mods::Mods {
        &self.mods
    }

    /// The Image editor mod, for the app to close it.
    pub fn image_editor_mut(&mut self) -> &mut mods::image_editor::State {
        &mut self.mods.image_editor
    }

    /// The Translate mod, for the app to tell it what its messages say now.
    pub fn translate_mut(&mut self) -> &mut mods::translate::State {
        &mut self.mods.translate
    }

    /// The settings of the Split long messages mod, or `None` while the feature is off.
    pub fn split_settings(&self) -> Option<core_api::extras::SplitSettings> {
        self.split_long_messages.current()
    }

    /// The custom commands the composers expand, empty while the feature is off.
    pub fn custom_commands(&self) -> &[core_api::extras::CustomCommand] {
        self.custom_commands.commands()
    }

    /// Changes when the custom commands given to the composers change.
    pub fn custom_commands_revision(&self) -> u64 {
        self.custom_commands.revision()
    }

    /// Changes each time the rules given by [`State::text_rules`] change: the app gives them to the
    /// composers again only then.
    pub fn text_rules_revision(&self) -> u64 {
        self.mods.text_replace.revision()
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

    /// The names of the themes in use, in list order.
    pub fn themes_in_use(&self) -> Vec<&str> {
        self.themes.in_use()
    }

    /// Whether the theme editor is open.
    pub fn is_theme_editing(&self) -> bool {
        self.themes.is_editing()
    }

    /// Whether the theme editor is open and saves nothing now.
    pub fn is_theme_editor_idle(&self) -> bool {
        self.themes.is_editor_idle()
    }

    /// The panel of the open theme editor.
    pub fn theme_editor_view<'a>(&self) -> Option<Element<'a, Message>> {
        Some(self.themes.editor_view()?.map(Message::Themes))
    }

    /// Closes the theme editor without saving, if it is open.
    pub fn cancel_theme_editor(&mut self) {
        self.themes.cancel_editor();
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
    ) -> Option<Vec<menu::Item<autocorrect::Choice>>> {
        if !self.autocorrect_on() {
            return None;
        }
        self.autocorrect.popover(slot, id, text)
    }
}

#[cfg(test)]
mod tests;
