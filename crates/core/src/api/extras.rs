//! Extras contract: native mods, off by default (W10). Owned by one workstream; append-only.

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
}

impl FeatureId {
    /// Every feature, in the order the UI lists them.
    pub const ALL: [FeatureId; 11] = [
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

#[cfg(test)]
mod tests {
    use super::*;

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
    fn status_mode_keys_round_trip() {
        assert_eq!(StatusMode::default(), StatusMode::Automatic);
        for mode in StatusMode::ALL {
            assert_eq!(StatusMode::from_key(mode.key()), Some(mode));
        }
        assert_eq!(StatusMode::from_key("invisible"), None);
    }
}
