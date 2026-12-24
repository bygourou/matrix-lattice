//! Extras commands (the UI to core) and the secret strings they carry.

use super::*;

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
    /// Reads the private user notes of the account: answered with [`ExtrasEvt::UserNotes`].
    GetUserNotes {
        /// Correlates the answer.
        request: RequestId,
    },
    /// Saves a private note about `user`, or removes it when the note is blank: answered with
    /// [`ExtrasEvt::UserNotes`] (the notes after the change). The note is at most
    /// [`USER_NOTE_MAX_CHARS`] characters.
    SetUserNote {
        /// Correlates the answer.
        request: RequestId,
        /// The user the note is about.
        user: UserId,
        /// The note text; blank removes the note.
        note: NoteText,
    },
    /// Reads the preview of a code link (GitHub or GitLab repository, issue, pull/merge request or
    /// commit): answered with [`ExtrasEvt::CodePreview`]. A link that is not a code link, a
    /// refused or rate-limited request, and a link whose feature is off answer with no preview.
    GetCodePreview {
        /// Correlates the answer.
        request: RequestId,
        /// The link from a message.
        url: String,
    },
    /// Reads the settings of the code link previews (the hosts and whether a token is stored):
    /// answered with [`ExtrasEvt::CodePreviewSettings`].
    GetCodePreviewSettings {
        /// Correlates the answer.
        request: RequestId,
    },
    /// Adds a self-hosted GitLab host to the code link previews: answered with
    /// [`ExtrasEvt::CodePreviewSettings`]. A built-in host, a duplicate or an invalid host is
    /// refused with an error.
    AddCodePreviewHost {
        /// Correlates the answer.
        request: RequestId,
        /// The host name (a scheme or trailing slash is stripped).
        host: String,
    },
    /// Removes a user-added GitLab host from the code link previews (and deletes its token):
    /// answered with [`ExtrasEvt::CodePreviewSettings`]. A built-in host is refused.
    RemoveCodePreviewHost {
        /// Correlates the answer.
        request: RequestId,
        /// The host name.
        host: String,
    },
    /// Stores the personal token of a code host in the keyring, or deletes it when the token is
    /// missing or blank: answered with [`ExtrasEvt::CodePreviewSettings`]. The token never leaves
    /// the core.
    SetCodePreviewToken {
        /// Correlates the answer.
        request: RequestId,
        /// The host the token belongs to.
        host: String,
        /// The token, or `None` to delete the stored one.
        token: Option<Secret>,
    },
    /// Reads the settings of the Split long messages feature: answered with
    /// [`ExtrasEvt::SplitSettings`].
    GetSplitSettings {
        /// Correlates the answer.
        request: RequestId,
    },
    /// Stores the settings of the Split long messages feature. The length is checked against
    /// [`SPLIT_MAX_CHARS_MIN`] and [`SPLIT_MAX_CHARS_MAX`]. Answered with
    /// [`ExtrasEvt::SplitSettings`].
    SetSplitSettings {
        /// Correlates the answer.
        request: RequestId,
        /// The new settings.
        settings: SplitSettings,
    },
    /// Reads the custom commands of the account, in list order: answered with
    /// [`ExtrasEvt::CustomCommands`]. The commands are kept whether the CustomCommands feature is
    /// on or not.
    GetCustomCommands {
        /// Correlates the answer.
        request: RequestId,
    },
    /// Adds a custom command at the end of the list. Answered with
    /// [`ExtrasEvt::CustomCommands`]. `FeatureOff` while the CustomCommands feature is off; the
    /// limits of [`AddCustomCommand`] apply and a built-in name is refused.
    AddCustomCommand {
        /// Correlates the answer.
        request: RequestId,
        /// The command name, without its slash.
        name: String,
        /// The expansion text.
        expansion: CommandText,
        /// Whether the expansion is sent at once instead of inserted in the composer.
        send_immediately: bool,
    },
    /// Changes a custom command, keeping its place. Answered with
    /// [`ExtrasEvt::CustomCommands`]. The limits of [`ExtrasCmd::AddCustomCommand`] apply, and the
    /// feature must be on.
    UpdateCustomCommand {
        /// Correlates the answer.
        request: RequestId,
        /// The command to change.
        id: u64,
        /// The new name, without its slash.
        name: String,
        /// The new expansion text.
        expansion: CommandText,
        /// Whether the expansion is sent at once instead of inserted in the composer.
        send_immediately: bool,
    },
    /// Removes a custom command. Answered with [`ExtrasEvt::CustomCommands`].
    RemoveCustomCommand {
        /// Correlates the answer.
        request: RequestId,
        /// The command to remove.
        id: u64,
    },
    /// Moves a custom command one place up (`up`) or down in the list; a command already at the
    /// edge stays where it is. Answered with [`ExtrasEvt::CustomCommands`].
    MoveCustomCommand {
        /// Correlates the answer.
        request: RequestId,
        /// The command to move.
        id: u64,
        /// `true` to move it up, `false` to move it down.
        up: bool,
    },
    /// Replaces the whole list of custom commands (JSON import). All are checked first, and
    /// nothing is written when one is refused. Answered with [`ExtrasEvt::CustomCommands`].
    /// `FeatureOff` while the CustomCommands feature is off.
    ImportCustomCommands {
        /// Correlates the answer.
        request: RequestId,
        /// The new list, in order.
        commands: Vec<CustomCommandInput>,
    },
    /// Reads the custom notification sounds of the account: answered with
    /// [`ExtrasEvt::NotificationSounds`].
    GetNotificationSounds {
        /// Correlates the answer.
        request: RequestId,
    },
    /// Imports a custom notification sound for a slot (`room` is `None` for the account-wide
    /// sounds, `Some` for a room's own sound). The file is checked (at most
    /// [`NOTIFICATION_SOUND_MAX_BYTES`], OGG/Opus, WAV or MP3 by extension) and copied into the
    /// account's data directory. Answered with [`ExtrasEvt::NotificationSounds`].
    SetNotificationSound {
        /// Correlates the answer.
        request: RequestId,
        /// Which account-wide sound to replace; ignored when `room` is set.
        slot: NotificationSoundSlot,
        /// The room whose own sound is replaced, or `None` for an account-wide sound.
        room: Option<RoomId>,
        /// The sound file to import.
        file: SoundFile,
    },
    /// Removes a custom notification sound so the fallback (or the system sound) plays again.
    /// Answered with [`ExtrasEvt::NotificationSounds`].
    ClearNotificationSound {
        /// Correlates the answer.
        request: RequestId,
        /// Which account-wide sound to remove; ignored when `room` is set.
        slot: NotificationSoundSlot,
        /// The room whose sound is removed, or `None` for an account-wide sound.
        room: Option<RoomId>,
    },
    /// Stores the volume of custom notification sounds, 0 to [`NOTIFICATION_SOUND_VOLUME_MAX`]
    /// percent. Answered with [`ExtrasEvt::NotificationSounds`].
    SetNotificationSoundVolume {
        /// Correlates the answer.
        request: RequestId,
        /// The volume in percent.
        volume: u8,
    },
}
