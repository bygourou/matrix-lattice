//! Extras contract: native mods, off by default (W10). Owned by one workstream; append-only.

use serde::{Deserialize, Serialize};

use super::RequestId;

/// A native mod of the extras. Each one is off by default and persisted per account.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum FeatureId {
    /// Hide a room from the room list.
    HideRoom,
    /// Pin rooms to the top of the room list.
    PinRooms,
    /// Group the room list into custom sections.
    RoomListSections,
    /// Control the status message from the status bar.
    StatusControl,
    /// Show and set a user status.
    UserStatus,
    /// Keep a log of the messages seen by the client.
    MessageLogger,
    /// Save messages locally.
    SaveMessage,
    /// Subscribe to messages matching rules.
    MessageSubscriptions,
    /// Insert GIFs in the composer.
    GifPicker,
    /// Suggest spelling corrections in the composer.
    Autocorrect,
    /// Switch the client theme.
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
}
