//! Per-account lists (saved messages, hidden and pinned rooms, room list sections) and GIFs.

use super::*;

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

/// A source of the GIF picker (W10): animated GIFs or static image memes. Giphy is the default.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum GifProvider {
    /// Giphy (`api.giphy.com`), needs an API key.
    #[default]
    Giphy,
    /// Klipy (`api.klipy.com`), needs an API key.
    Klipy,
    /// urGIF (`api.urgif.com`), no API key.
    UrGif,
    /// Imgflip (`api.imgflip.com`), static image memes, no API key.
    Imgflip,
    /// Wikimedia Commons (`commons.wikimedia.org`), free-licensed images, no API key.
    Wikimedia,
}

impl GifProvider {
    /// Every provider, in the order the UI lists them.
    pub const ALL: [GifProvider; 5] = [
        GifProvider::Giphy,
        GifProvider::Klipy,
        GifProvider::UrGif,
        GifProvider::Imgflip,
        GifProvider::Wikimedia,
    ];

    /// The stable key of the provider, as stored on disk.
    pub fn key(self) -> &'static str {
        match self {
            Self::Giphy => "giphy",
            Self::Klipy => "klipy",
            Self::UrGif => "urgif",
            Self::Imgflip => "imgflip",
            Self::Wikimedia => "wikimedia",
        }
    }

    /// The provider with this key, `None` for an unknown key.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|provider| provider.key() == key)
    }

    /// Whether the provider needs an API key in the keyring to search.
    pub fn needs_key(self) -> bool {
        matches!(self, Self::Giphy | Self::Klipy)
    }
}

/// One image of a GIF: where it is, its size in pixels (0 when the provider did not say) and its
/// file size in bytes when the provider reported one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GifImage {
    /// The `https://` URL of the image.
    pub url: String,
    /// The width in pixels, 0 when unknown.
    pub width: u32,
    /// The height in pixels, 0 when unknown.
    pub height: u32,
    /// The MIME type of the image (`image/gif`, `image/webp`, `image/jpeg` or `image/png`).
    pub mime: String,
    /// The file size in bytes, `None` when the provider did not report one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
}

/// A GIF or static image found by a search, or kept as a favourite.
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
