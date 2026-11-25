//! Extras contract: native mods, off by default (W10). Owned by one workstream; append-only.

use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::{EventId, MxcUri, RequestId, RoomId, UserId};

/// A native mod of the extras. Each one is off by default and persisted per account.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum FeatureId {
    /// Hide a room from the room list.
    HideRoom,
    /// Pin rooms as buttons in the space bar.
    PinRooms,
    /// Show or hide room list sections, plus a Latest section.
    RoomListSections,
    /// Force the presence (Online, Away, Busy, Offline) from the own avatar.
    StatusControl,
    /// Show and set an emoji + text user status (MSC4426).
    UserStatus,
    /// Keep message text locally and show deleted messages.
    MessageLogger,
    /// Save messages locally.
    SaveMessage,
    /// Gather messages containing a word from a room.
    MessageSubscriptions,
    /// Insert GIFs in the composer.
    GifPicker,
    /// LanguageTool spelling and grammar checks in the composer.
    Autocorrect,
    /// Custom themes (token overrides).
    Themes,
    /// Remove tracking parameters from the links of the text messages sent.
    CleanUrls,
    /// Send the files under a random name, without the metadata of the JPEG and PNG images.
    AnonymiseUploads,
    /// Show the images and videos of the timeline blurred until they are clicked.
    BlurMedia,
    /// Hide the activity: read receipts sent as private, no typing notifications, presence Offline.
    GhostMode,
    /// Hide the names, avatars and message previews outside the open timeline, so the screen can
    /// be shared.
    StreamerMode,
    /// Mute a room for one hour, eight hours or a day: its notifications come back on when the time
    /// is up.
    TimedMute,
    /// Replace the text of the messages sent with the account's rules (plain text or regular
    /// expression), just before they are sent.
    TextReplace,
    /// Show the quoted message under a message that links to an event of a joined room.
    MessageLinkPreviews,
}

impl FeatureId {
    /// Every feature, in the order the UI lists them.
    pub const ALL: [FeatureId; 19] = [
        FeatureId::HideRoom,
        FeatureId::PinRooms,
        FeatureId::RoomListSections,
        FeatureId::StatusControl,
        FeatureId::UserStatus,
        FeatureId::MessageLogger,
        FeatureId::SaveMessage,
        FeatureId::MessageSubscriptions,
        FeatureId::GifPicker,
        FeatureId::Autocorrect,
        FeatureId::Themes,
        FeatureId::CleanUrls,
        FeatureId::AnonymiseUploads,
        FeatureId::BlurMedia,
        FeatureId::GhostMode,
        FeatureId::StreamerMode,
        FeatureId::TimedMute,
        FeatureId::TextReplace,
        FeatureId::MessageLinkPreviews,
    ];

    /// The stable key of the feature, as stored on disk.
    pub fn key(self) -> &'static str {
        match self {
            Self::HideRoom => "hide-room",
            Self::PinRooms => "pin-rooms",
            Self::RoomListSections => "room-list-sections",
            Self::StatusControl => "status-control",
            Self::UserStatus => "user-status",
            Self::MessageLogger => "message-logger",
            Self::SaveMessage => "save-message",
            Self::MessageSubscriptions => "message-subscriptions",
            Self::GifPicker => "gif-picker",
            Self::Autocorrect => "autocorrect",
            Self::Themes => "themes",
            Self::CleanUrls => "clean-urls",
            Self::AnonymiseUploads => "anonymise-uploads",
            Self::BlurMedia => "blur-media",
            Self::GhostMode => "ghost-mode",
            Self::StreamerMode => "streamer-mode",
            Self::TimedMute => "timed-mute",
            Self::TextReplace => "text-replace",
            Self::MessageLinkPreviews => "message-link-previews",
        }
    }

    /// The feature with this key, `None` for an unknown key.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|feature| feature.key() == key)
    }
}

/// A secret the user typed (an API key, a password). Its `Debug` prints `<redacted>`, so a logged
/// command never shows it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(pub String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<redacted>")
    }
}

/// A word of a message subscription. Its `Debug` prints `<redacted>`, so a logged command or
/// event never shows the word the account follows.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SubscriptionWord(pub String);

impl std::fmt::Debug for SubscriptionWord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<redacted>")
    }
}

/// Commands for the extras area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ExtrasCmd {
    /// Health check: the area handler answers [`ExtrasEvt::Pong`] with the same request.
    Ping {
        /// Echoed back in the answer.
        request: RequestId,
    },
    /// Reads the enabled features of the logged-in account: answered with [`ExtrasEvt::Features`].
    GetFeatures {
        /// Correlates the answer.
        request: RequestId,
    },
    /// Enables or disables one feature: answered with [`ExtrasEvt::Features`] (the set after the change).
    SetFeature {
        /// Correlates the answer.
        request: RequestId,
        /// The feature to change.
        feature: FeatureId,
        /// The new state.
        enabled: bool,
    },
    /// Hides a room by ID, whether the HideRoom feature is on or not: answered with
    /// [`ExtrasEvt::HiddenRooms`] (the set after the change).
    HideRoom {
        /// Correlates the answer.
        request: RequestId,
        /// The room to hide.
        room: RoomId,
        /// The room name as known now, kept for the settings list; empty = the core looks
        /// it up (display name, else the room ID).
        name: String,
    },
    /// Unhides a room by ID (no-op if it is not hidden): answered with [`ExtrasEvt::HiddenRooms`].
    UnhideRoom {
        /// Correlates the answer.
        request: RequestId,
        /// The room to show again.
        room: RoomId,
    },
    /// Reads the hidden rooms of the logged-in account: answered with [`ExtrasEvt::HiddenRooms`].
    GetHiddenRooms {
        /// Correlates the answer.
        request: RequestId,
    },
    /// Pins a room, whether the PinRooms feature is on or not: appended at the end of the pin
    /// order, a no-op when already pinned (it keeps its place). Answered with
    /// [`ExtrasEvt::PinnedRooms`].
    PinRoom {
        /// Correlates the answer.
        request: RequestId,
        /// The room to pin.
        room: RoomId,
    },
    /// Unpins a room (no-op if it is not pinned): answered with [`ExtrasEvt::PinnedRooms`].
    UnpinRoom {
        /// Correlates the answer.
        request: RequestId,
        /// The room to unpin.
        room: RoomId,
    },
    /// Reads the pinned rooms of the logged-in account: answered with [`ExtrasEvt::PinnedRooms`].
    GetPinnedRooms {
        /// Correlates the answer.
        request: RequestId,
    },
    /// Reads the hidden room list sections of the logged-in account: answered with
    /// [`ExtrasEvt::RoomListSections`].
    GetRoomListSections {
        /// Correlates the answer.
        request: RequestId,
    },
    /// Hides or shows one room list section, whether the RoomListSections feature is on or not:
    /// answered with [`ExtrasEvt::RoomListSections`] (the set after the change).
    SetRoomListSection {
        /// Correlates the answer.
        request: RequestId,
        /// The chip to hide or show.
        section: RoomListSection,
        /// `true` to show the chip, `false` to hide it.
        visible: bool,
    },
    /// Saves a message locally, with a snapshot of its text and sender. Saving it again refreshes
    /// the snapshot and moves it to the top: answered with [`ExtrasEvt::SavedMessages`].
    SaveMessage {
        /// Correlates the answer.
        request: RequestId,
        /// The room of the message.
        room: RoomId,
        /// The message to save.
        event: EventId,
    },
    /// Removes a saved message (no-op if it is not saved): answered with [`ExtrasEvt::SavedMessages`].
    RemoveSavedMessage {
        /// Correlates the answer.
        request: RequestId,
        /// The room of the message.
        room: RoomId,
        /// The message to remove.
        event: EventId,
    },
    /// Reads the saved messages of the logged-in account: answered with [`ExtrasEvt::SavedMessages`].
    GetSavedMessages {
        /// Correlates the answer.
        request: RequestId,
    },
    /// Reads the GIF settings of the logged-in account (provider, keys present, favourites):
    /// answered with [`ExtrasEvt::GifSettings`].
    GetGifSettings {
        /// Correlates the answer.
        request: RequestId,
    },
    /// Remembers the GIF provider of the account: answered with [`ExtrasEvt::GifSettings`].
    SetGifProvider {
        /// Correlates the answer.
        request: RequestId,
        /// The provider to use from now on.
        provider: GifProvider,
    },
    /// Stores the API key of a provider in the keyring. `None` or an empty key deletes it:
    /// answered with [`ExtrasEvt::GifSettings`]. Keys never leave the core.
    SetGifKey {
        /// Correlates the answer.
        request: RequestId,
        /// The provider the key belongs to.
        provider: GifProvider,
        /// The new key, `None` (or empty) to delete the stored one.
        key: Option<Secret>,
    },
    /// Adds a GIF to the favourites. Adding it again moves it to the top: answered with
    /// [`ExtrasEvt::GifSettings`].
    AddGifFavourite {
        /// Correlates the answer.
        request: RequestId,
        /// The GIF to keep.
        gif: Gif,
    },
    /// Removes a GIF from the favourites (no-op if it is not one): answered with
    /// [`ExtrasEvt::GifSettings`].
    RemoveGifFavourite {
        /// Correlates the answer.
        request: RequestId,
        /// The provider of the GIF.
        provider: GifProvider,
        /// The provider's ID of the GIF.
        id: String,
    },
    /// Searches GIFs with a provider, with the API key of the logged-in account: answered with
    /// [`ExtrasEvt::GifResults`], or with an error when the query is blank or the key is missing.
    SearchGifs {
        /// Correlates the answer.
        request: RequestId,
        /// The provider to search.
        provider: GifProvider,
        /// The search text, trimmed by the core; it must not be blank.
        query: String,
    },
    /// Downloads the bytes of a GIF preview or full image (`https://` only, size capped): answered
    /// with [`ExtrasEvt::GifPreview`].
    FetchGifPreview {
        /// Correlates the answer.
        request: RequestId,
        /// The `https://` URL of the image, as given by a search result.
        url: String,
    },
    /// Downloads the full image of a GIF of a search result, to send it: answered with
    /// [`ExtrasEvt::GifFile`]. Needs the GIF picker on; the image is at most 20 MiB.
    DownloadGif {
        /// Correlates the answer.
        request: RequestId,
        /// The GIF to download, as the search gave it.
        gif: Gif,
    },
    /// Reads the forced presence mode of the logged-in account: answered with
    /// [`ExtrasEvt::StatusMode`].
    GetStatusMode {
        /// Correlates the answer.
        request: RequestId,
    },
    /// Stores the forced presence mode of the account, whether the StatusControl feature is on or
    /// not: answered with [`ExtrasEvt::StatusMode`].
    SetStatusMode {
        /// Correlates the answer.
        request: RequestId,
        /// The mode to force from now on.
        mode: StatusMode,
    },
    /// Reads the choices of the enabled mods of the logged-in account: answered with
    /// [`ExtrasEvt::Choices`].
    GetChoices {
        /// Correlates the answer.
        request: RequestId,
    },
    /// Stores the value of a choice of the account, whether its feature is on or not: answered
    /// with [`ExtrasEvt::Choices`]. A value the choice does not allow is refused with an error.
    SetChoice {
        /// Correlates the answer.
        request: RequestId,
        /// The choice to change.
        choice: ModChoice,
        /// The new value, one of [`ModChoice::values`].
        value: String,
    },
    /// Reads the deleted messages the logger kept (deleted, not dismissed), newest first: answered
    /// with [`ExtrasEvt::DeletedMessages`].
    GetDeletedMessages {
        /// Correlates the answer.
        request: RequestId,
    },
    /// Dismisses a deleted message: it is no longer shown as deleted, and it is not shown again if
    /// it is redacted again. Answered with [`ExtrasEvt::DeletedMessages`] (the list after the change).
    DismissDeleted {
        /// Correlates the answer.
        request: RequestId,
        /// The redacted message to dismiss.
        event: EventId,
    },
    /// Deletes every message of the message log. Answered with an empty [`ExtrasEvt::DeletedMessages`].
    ClearMessageLog {
        /// Correlates the answer.
        request: RequestId,
    },
    /// Reads the limits of the message log: answered with [`ExtrasEvt::LoggerLimits`].
    GetLoggerLimits {
        /// Correlates the answer.
        request: RequestId,
    },
    /// Sets the limits of the message log, clamped by the core to the allowed range. Lowering
    /// `max_entries` drops the oldest entries at once. Answered with [`ExtrasEvt::LoggerLimits`]
    /// (the values after the clamp).
    SetLoggerLimits {
        /// Correlates the answer.
        request: RequestId,
        /// The number of messages kept.
        max_entries: u32,
        /// The number of characters kept per body.
        max_body: u32,
    },
    /// Reads the message subscriptions of the account: answered with [`ExtrasEvt::Subscriptions`].
    /// Empty while the MessageSubscriptions feature is off.
    GetSubscriptions {
        /// Correlates the answer.
        request: RequestId,
    },
    /// Subscribes to a word in a joined room: the messages of the room that contain it (case
    /// insensitive) are kept as matches. The messages of the last `days` days are looked up at
    /// once (`0` means no limit). A word already subscribed in the room is not added again: the
    /// answer is the list as it is. Answered with [`ExtrasEvt::Subscriptions`] (the list after the
    /// change).
    AddSubscription {
        /// Correlates the answer.
        request: RequestId,
        /// The room to follow. It must be a joined room of the account.
        room: RoomId,
        /// The word, at most [`SUBSCRIPTION_WORD_MAX_CHARS`] characters once trimmed.
        word: SubscriptionWord,
        /// The look-back, in days: `0` means no limit.
        days: u32,
    },
    /// Removes a subscription and its matches. Answered with [`ExtrasEvt::Subscriptions`].
    RemoveSubscription {
        /// Correlates the answer.
        request: RequestId,
        /// The subscription to remove.
        id: u64,
    },
    /// Marks the matches of a subscription as seen: from now on, only the matches that arrive later
    /// count as new. Answered with [`ExtrasEvt::Subscriptions`].
    MarkSubscriptionSeen {
        /// Correlates the answer.
        request: RequestId,
        /// The subscription.
        id: u64,
    },
    /// Reads the matches of a subscription, newest first: answered with
    /// [`ExtrasEvt::SubscriptionMatches`].
    GetSubscriptionMatches {
        /// Correlates the answer.
        request: RequestId,
        /// The subscription.
        id: u64,
    },
    /// Reads the settings of the Autocorrect feature: answered with
    /// [`ExtrasEvt::AutocorrectSettings`]. When the keyring cannot be read, `has_api_key` is false.
    GetAutocorrectSettings {
        /// Correlates the answer.
        request: RequestId,
    },
    /// Stores the settings of the Autocorrect feature. The values are checked first (see the
    /// fields); the API key is set by [`ExtrasCmd::SetAutocorrectApiKey`]. Answered with
    /// [`ExtrasEvt::AutocorrectSettings`].
    SetAutocorrectSettings {
        /// Correlates the answer.
        request: RequestId,
        /// The LanguageTool server, `http://` only for a loopback host, `https://` otherwise.
        server_url: ServerUrl,
        /// A language code (`en-US`, `fr`) or `auto`; empty means `auto`.
        language: String,
        /// The user name sent with the checks; empty sends none.
        username: Username,
        /// Whether the native spellcheck of the composer is turned off while Autocorrect is on.
        native_spellcheck_off: bool,
    },
    /// Stores the LanguageTool API key in the keyring, or deletes it when the key is missing or
    /// blank. Answered with [`ExtrasEvt::AutocorrectSettings`] (which only says whether a key is
    /// stored).
    SetAutocorrectApiKey {
        /// Correlates the answer.
        request: RequestId,
        /// The key, or `None` to delete the stored one.
        key: Option<Secret>,
    },
    /// Checks composer text with the LanguageTool server: answered with
    /// [`ExtrasEvt::AutocorrectMatches`]. Refused with a `FeatureOff` error while Autocorrect is off
    /// for the account; a text too short or too long is answered with no match and not sent. If
    /// the account changes while the check runs, the answer is an `Other` error saying
    /// "account changed", and no match is given.
    CheckText {
        /// Correlates the answer.
        request: RequestId,
        /// The text to check.
        text: ComposerText,
    },
    /// Ignores a match for a rule: the same rule on the same text is not reported again.
    /// Answered with [`ExtrasEvt::AutocorrectSettings`].
    IgnoreAutocorrectMatch {
        /// Correlates the answer.
        request: RequestId,
        /// The rule ID of the match.
        rule: String,
        /// The matched text, as it is in the composer.
        text: ComposerText,
    },
    /// Turns a disabled rule back on. Answered with [`ExtrasEvt::AutocorrectSettings`].
    EnableAutocorrectRule {
        /// Correlates the answer.
        request: RequestId,
        /// The rule ID.
        rule: String,
    },
    /// Turns a rule off: its matches are never reported. Answered with
    /// [`ExtrasEvt::AutocorrectSettings`].
    DisableAutocorrectRule {
        /// Correlates the answer.
        request: RequestId,
        /// The rule ID.
        rule: String,
    },
    /// Removes every ignored match. Answered with [`ExtrasEvt::AutocorrectSettings`].
    ClearAutocorrectIgnored {
        /// Correlates the answer.
        request: RequestId,
    },
    /// Reads the themes of the account, in list order: answered with [`ExtrasEvt::Themes`]. The
    /// bundled themes are listed too; they are added on the first read.
    GetThemes {
        /// Correlates the answer.
        request: RequestId,
    },
    /// Adds a theme after the others, disabled: answered with [`ExtrasEvt::Themes`]. The name is
    /// trimmed and must be 1 to [`THEME_NAME_MAX_CHARS`] characters; the text is at most
    /// [`THEME_MAX_BYTES`] bytes. Its content is not checked here: the UI parses it.
    AddTheme {
        /// Correlates the answer.
        request: RequestId,
        /// The name the user sees.
        name: String,
        /// The theme text.
        json: ThemeText,
    },
    /// Applies or stops applying a theme: answered with [`ExtrasEvt::Themes`]. Allowed for a
    /// bundled theme too.
    SetThemeEnabled {
        /// Correlates the answer.
        request: RequestId,
        /// The theme ID.
        id: String,
        /// The new state.
        enabled: bool,
    },
    /// Moves a theme to a position of the list (0 is the first; a position past the end puts the
    /// theme last): answered with [`ExtrasEvt::Themes`]. Allowed for a bundled theme too.
    MoveTheme {
        /// Correlates the answer.
        request: RequestId,
        /// The theme ID.
        id: String,
        /// The new position.
        position: u32,
    },
    /// Renames a user theme: answered with [`ExtrasEvt::Themes`]. A bundled theme is refused.
    RenameTheme {
        /// Correlates the answer.
        request: RequestId,
        /// The theme ID.
        id: String,
        /// The new name, checked as in [`ExtrasCmd::AddTheme`].
        name: String,
    },
    /// Replaces the text of a user theme: answered with [`ExtrasEvt::Themes`]. A bundled theme is
    /// refused.
    UpdateThemeJson {
        /// Correlates the answer.
        request: RequestId,
        /// The theme ID.
        id: String,
        /// The new theme text, checked as in [`ExtrasCmd::AddTheme`].
        json: ThemeText,
    },
    /// Deletes a user theme: answered with [`ExtrasEvt::Themes`]. A bundled theme is refused.
    DeleteTheme {
        /// Correlates the answer.
        request: RequestId,
        /// The theme ID.
        id: String,
    },
    /// Fetches a theme file over `https://`: answered with [`ExtrasEvt::ThemeText`]. Nothing is
    /// stored; the UI adds the text with [`ExtrasCmd::AddTheme`]. Refused with `FeatureOff` while
    /// the Themes feature is off for the account, and no request is sent then.
    FetchThemeUrl {
        /// Correlates the answer.
        request: RequestId,
        /// The URL of the file.
        url: ThemeUrl,
    },
    /// Sets or removes the background image of a user theme: answered with
    /// [`ExtrasEvt::Themes`], whose [`StoredTheme::background`] gives the file. `None` removes
    /// it. A bundled theme is refused. The image is at most [`THEME_IMAGE_MAX_BYTES`] bytes and
    /// must start with the signature of its format; it is not decoded.
    SetThemeBackground {
        /// Correlates the answer.
        request: RequestId,
        /// The theme ID.
        id: String,
        /// The new image, or `None` to remove the background.
        image: Option<ThemeImage>,
    },
    /// Mutes a room for a duration. Refused with `FeatureOff` unless the TimedMute feature is on.
    /// The notification mode the room had is kept to restore it when the time is up. Muting again
    /// keeps that first mode and changes the end. Answered with [`ExtrasEvt::TimedMutes`].
    MuteRoom {
        /// Correlates the answer.
        request: RequestId,
        /// The room to mute.
        room: RoomId,
        /// How long the room stays muted.
        duration: MuteDuration,
    },
    /// Ends a timed mute: the notification mode the room had before is restored. Does nothing when
    /// the room has no timed mute. Answered with [`ExtrasEvt::TimedMutes`].
    UnmuteRoom {
        /// Correlates the answer.
        request: RequestId,
        /// The room to unmute.
        room: RoomId,
    },
    /// Reads the text replacement rules of the account, in list order: answered with
    /// [`ExtrasEvt::TextRules`]. The rules are kept whether the TextReplace feature is on or not.
    GetTextRules {
        /// Correlates the answer.
        request: RequestId,
    },
    /// Adds a rule at the end of the list. Answered with [`ExtrasEvt::TextRules`] (the list after
    /// the change). `FeatureOff` while the TextReplace feature is off; the pattern is 1 to
    /// [`TEXT_RULE_PATTERN_MAX_CHARS`] characters, the replacement at most
    /// [`TEXT_RULE_REPLACEMENT_MAX_CHARS`], and an account keeps at most [`TEXT_RULES_MAX`] rules.
    AddTextRule {
        /// Correlates the answer.
        request: RequestId,
        /// The text to find, or the regular expression.
        pattern: RuleText,
        /// The text put in place of each match.
        replacement: RuleText,
        /// Whether the pattern is a regular expression.
        regex: bool,
    },
    /// Changes a rule, keeping its place. Answered with [`ExtrasEvt::TextRules`]. The limits of
    /// [`ExtrasCmd::AddTextRule`] apply, and the feature must be on.
    UpdateTextRule {
        /// Correlates the answer.
        request: RequestId,
        /// The rule to change.
        id: u64,
        /// The new text to find, or regular expression.
        pattern: RuleText,
        /// The new replacement.
        replacement: RuleText,
        /// Whether the new pattern is a regular expression.
        regex: bool,
        /// Whether the rule is applied.
        enabled: bool,
    },
    /// Removes a rule. Answered with [`ExtrasEvt::TextRules`].
    RemoveTextRule {
        /// Correlates the answer.
        request: RequestId,
        /// The rule to remove.
        id: u64,
    },
    /// Moves a rule one place up (`up`) or down in the list; a rule already at the edge stays
    /// where it is. Answered with [`ExtrasEvt::TextRules`].
    MoveTextRule {
        /// Correlates the answer.
        request: RequestId,
        /// The rule to move.
        id: u64,
        /// `true` to move it up (earlier, applied before), `false` to move it down.
        up: bool,
    },
}

/// Events from the extras area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ExtrasEvt {
    /// Answer to [`ExtrasCmd::Ping`].
    Pong {
        /// The request being answered.
        request: RequestId,
    },
    /// The enabled features of the account. `request` is `Some` when it answers a command, and
    /// `None` when it is pushed after the store of a newly logged-in account opens.
    Features {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The enabled features, in [`FeatureId::ALL`] order.
        enabled: Vec<FeatureId>,
    },
    /// The hidden rooms of the account, sorted by name (case-insensitive) then by ID. `request`
    /// is `Some` when it answers a command, and `None` when it is pushed after login (or cleared
    /// at logout).
    HiddenRooms {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The hidden rooms, sorted by name then ID.
        rooms: Vec<HiddenRoom>,
    },
    /// The pinned rooms of the account, in pin order. `request` is `Some` when it answers a
    /// command, and `None` when it is pushed: after login, at logout (with an empty list), and
    /// when a room info update of a pinned room changes its summary. A pinned room that is not
    /// joined is left out.
    PinnedRooms {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The pinned rooms, in pin order.
        rooms: Vec<PinnedRoom>,
    },
    /// The hidden room list sections of the account, in [`RoomListSection::ALL`] order. `request`
    /// is `Some` when it answers a command, and `None` when it is pushed after login (or empty
    /// at logout).
    RoomListSections {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The hidden sections, in [`RoomListSection::ALL`] order.
        hidden: Vec<RoomListSection>,
    },
    /// The saved messages of the account, newest saved first. `request` is `Some` when it answers
    /// a command, and `None` when it is pushed after login (or empty at logout).
    SavedMessages {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The saved messages, newest saved first.
        messages: Vec<SavedMessage>,
    },
    /// The GIF settings of the account. `request` is `Some` when it answers a command, and `None`
    /// when it is pushed after login, or at logout (default provider, no keys, no favourites).
    /// Keys never leave the core: only the providers that have one are listed.
    GifSettings {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The provider the account uses.
        provider: GifProvider,
        /// The providers with a non-empty API key stored, in [`GifProvider::ALL`] order.
        has_key: Vec<GifProvider>,
        /// The favourite GIFs of all providers, newest added first.
        favourites: Vec<Gif>,
    },
    /// The results of a GIF search, in the order the provider gave them.
    GifResults {
        /// The request being answered.
        request: RequestId,
        /// The provider that answered.
        provider: GifProvider,
        /// The trimmed query that was searched.
        query: String,
        /// The GIFs found; items without a usable `https://` image are left out.
        gifs: Vec<Gif>,
    },
    /// The bytes of a GIF image asked by [`ExtrasCmd::FetchGifPreview`].
    GifPreview {
        /// The request being answered.
        request: RequestId,
        /// The URL that was fetched.
        url: String,
        /// The image bytes, at most 10 MiB.
        bytes: Vec<u8>,
    },
    /// The full image of a GIF asked by [`ExtrasCmd::DownloadGif`], ready to send.
    GifFile {
        /// The request being answered.
        request: RequestId,
        /// A file name made of the GIF ID and the extension of its MIME type (`gif` or `webp`).
        name: String,
        /// The MIME type of the image (`image/gif` or `image/webp`).
        mime: String,
        /// The image bytes, at most 20 MiB.
        bytes: GifBytes,
    },
    /// The forced presence mode of the account. `request` is `Some` when it answers a command, and
    /// `None` when it is pushed after login, or at logout (`Automatic`).
    StatusMode {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The mode the account forces.
        mode: StatusMode,
    },
    /// The choices of the mods of the account, every choice in [`ModChoice::ALL`] order. `request`
    /// is `Some` when it answers a command, and `None` when it is pushed after login, or at logout
    /// (empty: the UI then shows the defaults).
    Choices {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The value of each choice of the account.
        choices: Vec<(ModChoice, String)>,
    },
    /// A message the logger kept was redacted: the original text is shown instead of "Message
    /// deleted". `request` is always `None` (pushed by the logger, not an answer).
    Deleted {
        /// Always `None`: the event is pushed, not answered.
        request: Option<RequestId>,
        /// The redacted message, with the text the logger kept.
        message: DeletedMessage,
    },
    /// The deleted messages kept by the logger, newest first. `request` is `Some` when it answers a
    /// command, and `None` when it is pushed after login (or empty at logout).
    DeletedMessages {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The deleted messages, newest first.
        messages: Vec<DeletedMessage>,
    },
    /// The limits of the message log. `request` is `Some` when it answers a command, and `None`
    /// when it is pushed after login (or at logout, with the defaults).
    LoggerLimits {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The number of messages kept.
        max_entries: u32,
        /// The number of characters kept per body.
        max_body: u32,
    },
    /// The message subscriptions of the account, in creation order. `request` is `Some` when it
    /// answers a command. It is `None` when pushed after login, when the MessageSubscriptions
    /// feature changes, when a match changes, or empty at logout.
    Subscriptions {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The subscriptions, with their counts.
        subscriptions: Vec<Subscription>,
    },
    /// The matches of one subscription, newest first, within its look-back window.
    SubscriptionMatches {
        /// The request being answered.
        request: RequestId,
        /// The subscription.
        id: u64,
        /// The matches, newest first.
        matches: Vec<SubscriptionMatch>,
    },
    /// The settings of the Autocorrect feature, after a read or a change.
    AutocorrectSettings {
        /// The request being answered.
        request: RequestId,
        /// The settings.
        settings: AutocorrectSettings,
    },
    /// The problems found in a checked text: answer to [`ExtrasCmd::CheckText`].
    AutocorrectMatches {
        /// The request being answered.
        request: RequestId,
        /// The matches, in the order the server gave them.
        matches: Vec<AutocorrectMatch>,
    },
    /// The themes of the account, in list order. `request` is `Some` when it answers a command. It
    /// is `None` when pushed after login, or empty at logout.
    Themes {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The themes, in list order.
        themes: Vec<StoredTheme>,
    },
    /// The text of a theme fetched from a URL: answer to [`ExtrasCmd::FetchThemeUrl`].
    ThemeText {
        /// The request being answered.
        request: RequestId,
        /// The theme text, as the server sent it.
        json: ThemeText,
    },
    /// The timed mutes of the account, sorted by room ID. `request` is `Some` when it answers a
    /// mute command. It is `None` when pushed after login, after a mute ends by itself, or empty at
    /// logout.
    TimedMutes {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The timed mutes still in force.
        mutes: Vec<TimedMute>,
    },
    /// The text replacement rules of the account, in list order. `request` is `Some` when it
    /// answers a command. It is `None` when pushed after login, or empty at logout.
    TextRules {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The rules, in the order they apply.
        rules: Vec<TextRule>,
    },
}

/// How long a room is muted by [`ExtrasCmd::MuteRoom`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MuteDuration {
    /// One hour.
    OneHour,
    /// Eight hours.
    EightHours,
    /// Twenty-four hours.
    TwentyFourHours,
    /// Until the user turns the notifications back on.
    Forever,
}

impl MuteDuration {
    /// The length of the mute in milliseconds, `None` for [`MuteDuration::Forever`].
    pub fn millis(self) -> Option<u64> {
        match self {
            Self::OneHour => Some(60 * 60 * 1000),
            Self::EightHours => Some(8 * 60 * 60 * 1000),
            Self::TwentyFourHours => Some(24 * 60 * 60 * 1000),
            Self::Forever => None,
        }
    }
}

/// A room muted for a time by the account (TimedMute).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimedMute {
    /// The muted room.
    pub room: RoomId,
    /// When the mute ends, in milliseconds since the Unix epoch. `None` until the user turns the
    /// notifications back on.
    pub until_ms: Option<u64>,
}

/// The look-back of a new subscription when the UI does not choose one, in days.
pub const SUBSCRIPTION_DEFAULT_DAYS: u32 = 7;
/// The longest word of a subscription, in characters, once trimmed.
pub const SUBSCRIPTION_WORD_MAX_CHARS: u32 = 100;

/// A word the account follows in one room (MessageSubscriptions). The counts are for the look-back
/// window of the subscription. Its `Debug` prints the IDs and the word length, never the word.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Subscription {
    /// The subscription's ID, for the other commands.
    pub id: u64,
    /// The room the word is followed in.
    pub room: RoomId,
    /// The name of the room, or its ID when the client does not know the name.
    pub room_name: String,
    /// The word as it was added (trimmed, the case kept).
    pub word: SubscriptionWord,
    /// The look-back, in days: `0` means no limit.
    pub days: u32,
    /// The matches within the window.
    pub total: u32,
    /// The matches within the window that arrived after the subscription was last marked seen.
    pub new: u32,
}

impl std::fmt::Debug for Subscription {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Subscription")
            .field("id", &self.id)
            .field("room", &self.room)
            .field("word_len", &self.word.0.chars().count())
            .field("days", &self.days)
            .field("total", &self.total)
            .field("new", &self.new)
            .finish()
    }
}

/// A message that matched a subscription. Its `Debug` prints the IDs and the body length, never
/// the text.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct SubscriptionMatch {
    /// The matching message (for an edit: the original message, with the edited text).
    pub event: EventId,
    /// The room of the message.
    pub room: RoomId,
    /// The sender of the message.
    pub sender: UserId,
    /// The display name of the sender in the room, when the client knows it.
    pub sender_name: Option<String>,
    /// The plain text, cut to the first 2000 characters.
    pub body: String,
    /// When the message was sent (`origin_server_ts`), in milliseconds since the Unix epoch.
    pub timestamp_ms: u64,
}

impl std::fmt::Debug for SubscriptionMatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SubscriptionMatch")
            .field("event", &self.event)
            .field("room", &self.room)
            .field("sender", &self.sender)
            .field("has_sender_name", &self.sender_name.is_some())
            .field("body_len", &self.body.chars().count())
            .field("timestamp_ms", &self.timestamp_ms)
            .finish()
    }
}

/// The longest pattern of a text rule, in characters. A pattern is never trimmed.
pub const TEXT_RULE_PATTERN_MAX_CHARS: u32 = 200;
/// The longest replacement of a text rule, in characters.
pub const TEXT_RULE_REPLACEMENT_MAX_CHARS: u32 = 1000;
/// The most text rules an account keeps.
pub const TEXT_RULES_MAX: u32 = 100;

/// The pattern or the replacement of a text rule. Its `Debug` prints `<redacted>`, so a logged
/// command or event never shows the text the user wrote.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RuleText(pub String);

impl std::fmt::Debug for RuleText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<redacted>")
    }
}

/// A text replacement rule of the account (TextReplace). Rules apply in list order, each on the
/// result of the previous one. The pattern is a literal text, or a regular expression when `regex`
/// is set (the UI compiles it; the core does not check its syntax). A disabled rule is kept but not
/// applied. Its `Debug` prints the IDs and the flags, never the texts.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextRule {
    /// The rule's ID, for the other commands.
    pub id: u64,
    /// The text to find, or the regular expression.
    pub pattern: RuleText,
    /// The text put in place of each match. `$1`-style groups when `regex` is set.
    pub replacement: RuleText,
    /// Whether the pattern is a regular expression.
    pub regex: bool,
    /// Whether the rule is applied.
    pub enabled: bool,
}

impl std::fmt::Debug for TextRule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextRule")
            .field("id", &self.id)
            .field("pattern_len", &self.pattern.0.chars().count())
            .field("replacement_len", &self.replacement.0.chars().count())
            .field("regex", &self.regex)
            .field("enabled", &self.enabled)
            .finish()
    }
}

/// The server of the Autocorrect feature when none was set.
pub const AUTOCORRECT_DEFAULT_SERVER: &str = "http://127.0.0.1:8091";
/// The language of the Autocorrect checks when none was set: `auto` lets the server detect it.
pub const AUTOCORRECT_DEFAULT_LANGUAGE: &str = "auto";
/// The shortest text checked, in characters once trimmed. A shorter text is not sent.
pub const AUTOCORRECT_MIN_CHARS: usize = 3;
/// The longest text checked, in characters. A longer text is not sent.
pub const AUTOCORRECT_MAX_CHARS: usize = 20_000;

/// Composer text: the text sent to be checked, or the matched text of an ignored match. Its `Debug`
/// prints `<redacted>`, so a logged command never shows what the user wrote.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ComposerText(pub String);

impl std::fmt::Debug for ComposerText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<redacted>")
    }
}

/// The URL of the LanguageTool server. Its `Debug` prints the scheme and the host only: no user
/// name, password, path or query.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ServerUrl(pub String);

impl std::fmt::Debug for ServerUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0.split_once("://") {
            Some((scheme, rest)) => {
                let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
                let host = authority
                    .rsplit_once('@')
                    .map_or(authority, |(_, host)| host);
                write!(f, "ServerUrl({scheme}://{host})")
            }
            None => f.write_str("ServerUrl(<not a URL>)"),
        }
    }
}

/// The user name sent with the LanguageTool checks. Its `Debug` prints the length only.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Username(pub String);

impl std::fmt::Debug for Username {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Username(<{} chars>)", self.0.chars().count())
    }
}

/// What a match is about: a spelling mistake (shown in red) or anything else (shown in blue).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AutocorrectKind {
    /// A word the server does not know (its issue type is `misspelling`, or its category is
    /// `TYPOS`).
    Spelling,
    /// A grammar, style or punctuation problem.
    Grammar,
}

/// A match the account chose to ignore for a rule. Its `Debug` never shows the text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutocorrectIgnored {
    /// The rule ID of the match.
    pub rule: String,
    /// The matched text the rule is ignored on.
    pub text: ComposerText,
}

/// The settings of the Autocorrect feature, as the UI sees them. The API key is not in them: only
/// whether one is stored.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutocorrectSettings {
    /// The LanguageTool server, without the `/v2` path.
    pub server_url: ServerUrl,
    /// The language code, or `auto`.
    pub language: String,
    /// The user name sent with the checks, empty when none.
    pub username: Username,
    /// Whether the native spellcheck of the composer is turned off while Autocorrect is on.
    pub native_spellcheck_off: bool,
    /// Whether an API key is stored in the keyring for the account.
    pub has_api_key: bool,
    /// The ignored matches, sorted by rule then text.
    pub ignored: Vec<AutocorrectIgnored>,
    /// The disabled rule IDs, sorted.
    pub disabled_rules: Vec<String>,
}

/// A problem found in a checked text. `start` and `end` are UTF-8 byte offsets into the checked
/// text (`end` is excluded), on character boundaries. Its `Debug` prints the offsets, the kind, the
/// rule ID and the number of replacements, never the message or the replacements.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutocorrectMatch {
    /// The byte offset where the problem starts.
    pub start: usize,
    /// The byte offset where the problem ends, excluded.
    pub end: usize,
    /// Whether the problem is a spelling mistake or something else.
    pub kind: AutocorrectKind,
    /// The rule ID, for ignoring or disabling the rule.
    pub rule: String,
    /// The explanation given by the server.
    pub message: String,
    /// The suggested replacements, at most five, best first.
    pub replacements: Vec<String>,
}

impl std::fmt::Debug for AutocorrectMatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AutocorrectMatch")
            .field("start", &self.start)
            .field("end", &self.end)
            .field("kind", &self.kind)
            .field("rule", &self.rule)
            .field("replacements", &self.replacements.len())
            .finish()
    }
}

/// The smallest number of messages the message log keeps (`SetLoggerLimits` is clamped to it).
pub const LOGGER_LIMIT_MIN: u32 = 100;
/// The largest number of messages the message log keeps (`SetLoggerLimits` is clamped to it).
pub const LOGGER_LIMIT_MAX: u32 = 20_000;
/// The number of messages kept when no limit was set.
pub const LOGGER_DEFAULT_ENTRIES: u32 = 2000;
/// The number of characters kept per body (text and HTML) when no limit was set.
pub const LOGGER_DEFAULT_BODY: u32 = 5000;

/// A redacted message the logger kept, with the text it had. Its `Debug` prints the IDs and the
/// body length, never the text.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct DeletedMessage {
    /// The room of the message.
    pub room: RoomId,
    /// The redacted message.
    pub event: EventId,
    /// The sender of the message.
    pub sender: UserId,
    /// The plain text of the message as kept (cut to the body limit).
    pub body: String,
    /// The HTML of the message as kept, when its format is HTML and it was within the limit.
    pub formatted_body: Option<String>,
    /// When the message was sent (`origin_server_ts`), in milliseconds since the Unix epoch.
    pub ts_ms: u64,
}

impl std::fmt::Debug for DeletedMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeletedMessage")
            .field("room", &self.room)
            .field("event", &self.event)
            .field("sender", &self.sender)
            .field("body_len", &self.body.len())
            .field("has_formatted_body", &self.formatted_body.is_some())
            .field("ts_ms", &self.ts_ms)
            .finish()
    }
}

/// A message saved by the user, with a snapshot of what it showed when it was saved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedMessage {
    /// The room of the message.
    pub room: RoomId,
    /// The saved message.
    pub event: EventId,
    /// The room name as known when it was saved (display name, else the room ID).
    pub room_name: String,
    /// The sender of the message.
    pub sender: UserId,
    /// The sender's display name when it was saved (else the user ID).
    pub sender_name: String,
    /// The sender's avatar when it was saved (an `mxc://` URI), if it had one.
    pub sender_avatar: Option<MxcUri>,
    /// When the message was sent (`origin_server_ts`), in milliseconds since the Unix epoch.
    pub ts_ms: u64,
    /// The plain text of the message (`content.body`).
    pub body: String,
    /// The HTML of the message (`content.formatted_body`), when its format is HTML.
    pub formatted_body: Option<String>,
    /// When the message was saved, in milliseconds since the Unix epoch.
    pub saved_at_ms: u64,
}

/// A room hidden by the user.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HiddenRoom {
    /// The hidden room.
    pub room: RoomId,
    /// The room name as known when it was hidden, for the settings list.
    pub name: String,
}

/// A pinned room, with the live values the space bar button shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PinnedRoom {
    /// The pinned room.
    pub room: RoomId,
    /// The room name as known now (display name, else the room ID).
    pub name: String,
    /// The room avatar (an `mxc://` URI), if it has one.
    pub avatar: Option<MxcUri>,
    /// The number of unread messages, counted by the client.
    pub unread_count: u64,
    /// The number of unread highlights (mentions) of the room.
    pub highlight_count: u64,
}

/// A chip of the room list that the RoomListSections feature can hide. All are shown by default.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum RoomListSection {
    /// The chip of the rooms with unread messages.
    Unreads,
    /// The chip of the direct messages.
    People,
    /// The chip of the rooms.
    Rooms,
    /// The chip of the rooms with mentions.
    Mentions,
    /// The chip of the pending invites.
    Invites,
    /// The chip of the most recent rooms.
    Latest,
}

impl RoomListSection {
    /// Every section, in the order the UI shows the chips.
    pub const ALL: [RoomListSection; 6] = [
        RoomListSection::Unreads,
        RoomListSection::People,
        RoomListSection::Rooms,
        RoomListSection::Mentions,
        RoomListSection::Invites,
        RoomListSection::Latest,
    ];

    /// The stable key of the section, as stored on disk.
    pub fn key(self) -> &'static str {
        match self {
            Self::Unreads => "unreads",
            Self::People => "people",
            Self::Rooms => "rooms",
            Self::Mentions => "mentions",
            Self::Invites => "invites",
            Self::Latest => "latest",
        }
    }

    /// The section with this key, `None` for an unknown key.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|section| section.key() == key)
    }
}

/// A GIF provider of the GIF picker (W10). Giphy is the default.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum GifProvider {
    /// Giphy (`api.giphy.com`).
    #[default]
    Giphy,
    /// Klipy (`api.klipy.com`).
    Klipy,
}

impl GifProvider {
    /// Every provider, in the order the UI lists them.
    pub const ALL: [GifProvider; 2] = [GifProvider::Giphy, GifProvider::Klipy];

    /// The stable key of the provider, as stored on disk.
    pub fn key(self) -> &'static str {
        match self {
            Self::Giphy => "giphy",
            Self::Klipy => "klipy",
        }
    }

    /// The provider with this key, `None` for an unknown key.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|provider| provider.key() == key)
    }
}

/// One image of a GIF: where it is, and its size in pixels (0 when the provider did not say).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GifImage {
    /// The `https://` URL of the image.
    pub url: String,
    /// The width in pixels, 0 when unknown.
    pub width: u32,
    /// The height in pixels, 0 when unknown.
    pub height: u32,
    /// The MIME type, from the URL extension (`image/gif` or `image/webp`).
    pub mime: String,
}

/// A GIF found by a search, or kept as a favourite.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Gif {
    /// The provider the GIF comes from.
    pub provider: GifProvider,
    /// The provider's ID of the GIF.
    pub id: String,
    /// The title of the GIF (may be empty).
    pub title: String,
    /// The small image shown in the picker.
    pub preview: GifImage,
    /// The image inserted in the composer.
    pub full: GifImage,
}

/// The bytes of a downloaded GIF, shared so that an event can be cloned without copying them. Its
/// `Debug` prints the size only, never the bytes. Serialized as a plain byte sequence.
#[derive(Clone, PartialEq, Eq)]
pub struct GifBytes(pub Arc<Vec<u8>>);

impl std::fmt::Debug for GifBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "GifBytes({} bytes)", self.0.len())
    }
}

impl Serialize for GifBytes {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.as_slice().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for GifBytes {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::<u8>::deserialize(deserializer).map(|bytes| Self(Arc::new(bytes)))
    }
}

/// The scope of BlurMedia: every room and direct message.
pub const BLUR_SCOPE_EVERYWHERE: &str = "everywhere";
/// The scope of BlurMedia: every room, but not the direct messages.
pub const BLUR_SCOPE_NON_DM: &str = "non-dm";

/// A choice of a mod that is not a feature: a value among a few, stored per account. The
/// feature the choice belongs to may be off: the value is kept anyway.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ModChoice {
    /// Which images and videos are blurred by the BlurMedia feature: `everywhere` or `non-dm`.
    BlurMediaScope,
}

impl ModChoice {
    /// Every choice, in the order the UI lists them.
    pub const ALL: [ModChoice; 1] = [ModChoice::BlurMediaScope];

    /// The stable key of the choice, as stored on disk (under `choice.<key>`).
    pub fn key(self) -> &'static str {
        match self {
            Self::BlurMediaScope => "blur-media-scope",
        }
    }

    /// The choice with this key, `None` for an unknown key.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|choice| choice.key() == key)
    }

    /// The value the choice has when none was stored.
    pub fn default_value(self) -> &'static str {
        match self {
            Self::BlurMediaScope => BLUR_SCOPE_EVERYWHERE,
        }
    }

    /// The values the choice accepts, the default first.
    pub fn values(self) -> &'static [&'static str] {
        match self {
            Self::BlurMediaScope => &[BLUR_SCOPE_EVERYWHERE, BLUR_SCOPE_NON_DM],
        }
    }
}

/// The presence mode the user forces from the own avatar (W10 status control). `Automatic` forces
/// nothing: the presence is the client's own. The others force Online, Away, Busy or Offline. Stored
/// per account.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StatusMode {
    /// No forced presence.
    #[default]
    Automatic,
    /// Forced online.
    Online,
    /// Forced away.
    Away,
    /// Forced busy.
    Busy,
    /// Forced offline.
    Offline,
}

impl StatusMode {
    /// Every mode, in the order the UI lists them.
    pub const ALL: [StatusMode; 5] = [
        StatusMode::Automatic,
        StatusMode::Online,
        StatusMode::Away,
        StatusMode::Busy,
        StatusMode::Offline,
    ];

    /// The stable key of the mode, as stored on disk.
    pub fn key(self) -> &'static str {
        match self {
            Self::Automatic => "automatic",
            Self::Online => "online",
            Self::Away => "away",
            Self::Busy => "busy",
            Self::Offline => "offline",
        }
    }

    /// The mode with this key, `None` for an unknown key.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.key() == key)
    }
}

/// The bundled themes: their stable IDs and names, in their first order. They are added to the
/// store on the first read of the themes, after the user's themes. They cannot be renamed, edited
/// or deleted; their enabled state and position can change.
pub const THEME_BUNDLED: [(&str, &str); 3] = [
    ("bundled:oled", "OLED"),
    ("bundled:tokyo-night", "Tokyo Night"),
    ("bundled:vibrant-glass", "Vibrant Glass"),
];
/// The largest theme in bytes: the text sent with a command, or the file fetched from a URL.
pub const THEME_MAX_BYTES: usize = 1024 * 1024;
/// The longest theme name, in characters, once trimmed.
pub const THEME_NAME_MAX_CHARS: usize = 100;

/// Whether `id` is the ID of a bundled theme.
pub fn is_bundled_theme(id: &str) -> bool {
    THEME_BUNDLED.iter().any(|(bundled, _)| *bundled == id)
}

/// The text of a theme: its JSON, or a file fetched from a URL. Its `Debug` prints the length
/// only, so a logged command or event never shows the theme.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ThemeText(pub String);

impl std::fmt::Debug for ThemeText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ThemeText")
            .field("len", &self.0.len())
            .finish()
    }
}

/// The URL of a theme file. Its `Debug` prints the host only: the path and the query stay out of
/// logs.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ThemeUrl(pub String);

impl std::fmt::Debug for ThemeUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let host = url::Url::parse(&self.0)
            .ok()
            .and_then(|url| url.host_str().map(str::to_owned));
        f.debug_struct("ThemeUrl").field("host", &host).finish()
    }
}

/// The largest background image in bytes, as sent with [`ExtrasCmd::SetThemeBackground`].
pub const THEME_IMAGE_MAX_BYTES: usize = 8 * 1024 * 1024;

/// The format of a theme background image. The core checks that the bytes start with the
/// signature of the format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeImageFormat {
    /// PNG.
    Png,
    /// JPEG.
    Jpeg,
}

/// A theme background image: the file bytes and their format. Its `Debug` prints the format and
/// the size only, never the bytes.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeImage {
    /// The image file, as it is.
    #[serde(with = "image_bytes")]
    pub bytes: Arc<Vec<u8>>,
    /// The format the bytes are in.
    pub format: ThemeImageFormat,
}

impl std::fmt::Debug for ThemeImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ThemeImage")
            .field("format", &self.format)
            .field("len", &self.bytes.len())
            .finish()
    }
}

/// Serde for the shared bytes of a [`ThemeImage`]: a plain byte sequence.
mod image_bytes {
    use std::sync::Arc;

    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    /// Writes the bytes as a sequence.
    pub fn serialize<S: Serializer>(
        bytes: &Arc<Vec<u8>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        bytes.as_slice().serialize(serializer)
    }

    /// Reads a sequence of bytes.
    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Arc<Vec<u8>>, D::Error> {
        Vec::<u8>::deserialize(deserializer).map(Arc::new)
    }
}

/// A theme of the account, in list order.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredTheme {
    /// The stable ID: `bundled:<name>` for a bundled theme, a generated one otherwise.
    pub id: String,
    /// The name the user sees.
    pub name: String,
    /// Whether the theme is applied.
    pub enabled: bool,
    /// Whether the theme ships with the app: it cannot be renamed, edited or deleted.
    pub bundled: bool,
    /// The theme text. Empty for a bundled theme, whose content is built into the app.
    pub json: ThemeText,
    /// The absolute path of the background image file, when the theme has one. Its `Debug` does
    /// not show it.
    pub background: Option<PathBuf>,
}

impl std::fmt::Debug for StoredTheme {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredTheme")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("enabled", &self.enabled)
            .field("bundled", &self.bundled)
            .field("json", &self.json)
            .field("has_background", &self.background.is_some())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_theme_text_debug_shows_only_its_length() {
        let text = ThemeText("body { color: red; }".to_owned());
        let line = format!("{text:?}");
        assert!(!line.contains("color"), "{line}");
        assert!(line.contains("len: 20"), "{line}");
    }

    #[test]
    fn a_theme_url_debug_shows_only_the_host() {
        let url = ThemeUrl("https://themes.example.org/oled.json?token=secret".to_owned());
        let line = format!("{url:?}");
        assert!(line.contains("themes.example.org"), "{line}");
        assert!(!line.contains("token"), "{line}");
        assert!(!line.contains("oled.json"), "{line}");
    }

    #[test]
    fn a_stored_theme_debug_does_not_show_the_text() {
        let theme = StoredTheme {
            id: "0123456789abcdef".to_owned(),
            name: "Mine".to_owned(),
            enabled: true,
            bundled: false,
            json: ThemeText("secret-css-body".to_owned()),
            background: None,
        };
        let line = format!("{theme:?}");
        assert!(!line.contains("secret-css-body"), "{line}");
        assert!(line.contains("len: 15"), "{line}");
    }

    #[test]
    fn a_stored_theme_debug_does_not_show_the_background_path() {
        let theme = StoredTheme {
            id: "0123456789abcdef".to_owned(),
            name: "Mine".to_owned(),
            enabled: true,
            bundled: false,
            json: ThemeText("body {}".to_owned()),
            background: Some(PathBuf::from("/home/someone/private/0123456789abcdef.png")),
        };
        let line = format!("{theme:?}");
        assert!(!line.contains("private"), "{line}");
        assert!(line.contains("has_background: true"), "{line}");
    }

    #[test]
    fn a_theme_image_debug_shows_the_format_and_size_only() {
        let image = ThemeImage {
            bytes: Arc::new(vec![0x89, b'P', b'N', b'G', 1, 2, 3]),
            format: ThemeImageFormat::Png,
        };
        let line = format!("{image:?}");
        assert!(line.contains("Png"), "{line}");
        assert!(line.contains("len: 7"), "{line}");
        assert!(!line.contains("137"), "{line}");
    }

    #[test]
    fn bundled_ids_are_recognised() {
        assert!(is_bundled_theme("bundled:oled"));
        assert!(!is_bundled_theme("0123456789abcdef"));
        assert!(!is_bundled_theme("bundled:unknown"));
    }

    #[test]
    fn a_logged_key_command_does_not_show_the_key() {
        let command = ExtrasCmd::SetGifKey {
            request: RequestId::next(),
            provider: GifProvider::Giphy,
            key: Some(Secret("abc".to_owned())),
        };
        let line = format!("{command:?}");
        assert!(!line.contains("abc"), "{line}");
        assert!(line.contains("<redacted>"), "{line}");
    }

    #[test]
    fn a_deleted_message_debug_does_not_show_the_body() {
        let message = DeletedMessage {
            room: RoomId::from("!room:example.org"),
            event: EventId::from("$event:example.org"),
            sender: UserId::from("@alice:example.org"),
            body: "secret words".to_owned(),
            formatted_body: Some("<b>secret words</b>".to_owned()),
            ts_ms: 1,
        };
        let line = format!("{message:?}");
        assert!(!line.contains("secret"), "{line}");
        assert!(line.contains("body_len: 12"), "{line}");
    }

    #[test]
    fn a_subscription_debug_does_not_show_the_word() {
        let subscription = Subscription {
            id: 3,
            room: RoomId::from("!room:example.org"),
            room_name: "Room".to_owned(),
            word: SubscriptionWord("secretword".to_owned()),
            days: 7,
            total: 2,
            new: 1,
        };
        let line = format!("{subscription:?}");
        assert!(!line.contains("secretword"), "{line}");
        assert!(line.contains("word_len: 10"), "{line}");
    }

    #[test]
    fn a_subscription_word_debug_is_redacted() {
        let word = SubscriptionWord("secretword".to_owned());
        assert_eq!(format!("{word:?}"), "<redacted>");
        let command = ExtrasCmd::AddSubscription {
            request: RequestId::next(),
            room: RoomId::from("!room:example.org"),
            word,
            days: 7,
        };
        let line = format!("{command:?}");
        assert!(!line.contains("secretword"), "{line}");
    }

    #[test]
    fn a_text_rule_debug_does_not_show_the_texts() {
        let rule = TextRule {
            id: 4,
            pattern: RuleText("secretpattern".to_owned()),
            replacement: RuleText("secretreplace".to_owned()),
            regex: true,
            enabled: false,
        };
        let line = format!("{rule:?}");
        assert!(!line.contains("secret"), "{line}");
        assert!(line.contains("pattern_len: 13"), "{line}");
        assert!(line.contains("replacement_len: 13"), "{line}");
        let command = ExtrasCmd::AddTextRule {
            request: RequestId::next(),
            pattern: RuleText("secretpattern".to_owned()),
            replacement: RuleText("secretreplace".to_owned()),
            regex: false,
        };
        let line = format!("{command:?}");
        assert!(!line.contains("secret"), "{line}");
        assert!(line.contains("<redacted>"), "{line}");
    }

    #[test]
    fn a_subscription_match_debug_does_not_show_the_body() {
        let found = SubscriptionMatch {
            event: EventId::from("$event:example.org"),
            room: RoomId::from("!room:example.org"),
            sender: UserId::from("@alice:example.org"),
            sender_name: Some("Alice".to_owned()),
            body: "secret words".to_owned(),
            timestamp_ms: 1,
        };
        let line = format!("{found:?}");
        assert!(!line.contains("secret"), "{line}");
        assert!(line.contains("body_len: 12"), "{line}");
        assert!(line.contains("has_sender_name: true"), "{line}");
    }

    #[test]
    fn a_check_text_command_does_not_show_the_text() {
        let command = ExtrasCmd::CheckText {
            request: RequestId::next(),
            text: ComposerText("my secret draft".to_owned()),
        };
        let line = format!("{command:?}");
        assert!(!line.contains("secret"), "{line}");
        assert!(line.contains("<redacted>"), "{line}");
    }

    #[test]
    fn an_ignored_match_debug_does_not_show_the_text() {
        let ignored = AutocorrectIgnored {
            rule: "MORFOLOGIK_RULE_EN_US".to_owned(),
            text: ComposerText("secretword".to_owned()),
        };
        let line = format!("{ignored:?}");
        assert!(!line.contains("secretword"), "{line}");
        assert!(line.contains("MORFOLOGIK_RULE_EN_US"), "{line}");
    }

    #[test]
    fn a_server_url_debug_shows_only_scheme_and_host() {
        let url = ServerUrl(
            "https://alice:secretpw@lt.example.org:8443/v2/secretpath?k=secretkey".to_owned(),
        );
        let line = format!("{url:?}");
        assert_eq!(line, "ServerUrl(https://lt.example.org:8443)");
        assert!(!line.contains("alice"), "{line}");
        assert!(!line.contains("secret"), "{line}");
    }

    #[test]
    fn a_username_debug_shows_only_its_length() {
        let name = Username("alice secret".to_owned());
        let line = format!("{name:?}");
        assert_eq!(line, "Username(<12 chars>)");
        assert!(!line.contains("alice"), "{line}");
    }

    #[test]
    fn an_autocorrect_match_debug_shows_no_message_or_replacement() {
        let found = AutocorrectMatch {
            start: 4,
            end: 7,
            kind: AutocorrectKind::Spelling,
            rule: "MORFOLOGIK_RULE_EN_US".to_owned(),
            message: "secret explanation".to_owned(),
            replacements: vec!["secretfix".to_owned()],
        };
        let line = format!("{found:?}");
        assert!(!line.contains("secret"), "{line}");
        assert!(line.contains("replacements: 1"), "{line}");
    }

    #[test]
    fn mod_choice_keys_and_values() {
        for choice in ModChoice::ALL {
            assert_eq!(ModChoice::from_key(choice.key()), Some(choice));
            assert!(choice.values().contains(&choice.default_value()));
        }
        assert_eq!(ModChoice::from_key("blur-media-mode"), None);
    }

    #[test]
    fn status_mode_keys_round_trip() {
        assert_eq!(StatusMode::default(), StatusMode::Automatic);
        for mode in StatusMode::ALL {
            assert_eq!(StatusMode::from_key(mode.key()), Some(mode));
        }
        assert_eq!(StatusMode::from_key("invisible"), None);
    }
}
