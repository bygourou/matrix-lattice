//! Extras contract: native mods, off by default (W10). Owned by one workstream; append-only.

use serde::{Deserialize, Serialize};

use super::{RequestId, RoomId};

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
}

/// A room hidden by the user.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HiddenRoom {
    /// The hidden room.
    pub room: RoomId,
    /// The room name as known when it was hidden, for the settings list.
    pub name: String,
}
