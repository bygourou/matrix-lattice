//! Extras contract: native mods (W10). Some default on (see [`FeatureId::default_enabled`]).
//! Owned by one workstream; append-only.

use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::{EventId, MxcUri, RequestId, RoomId, UserId};

/// A native mod of the extras, persisted per account. A feature without a stored choice uses
/// [`FeatureId::default_enabled`].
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
    /// Open a room in the background when the pointer rests on its row, so it opens instantly.
    PreloadOnHover,
    /// Split a long message into several messages under the length the account chose.
    SplitLongMessages,
    /// The account's own /commands and aliases that expand in the composer.
    CustomCommands,
    /// Play voice messages and audio files faster or slower.
    PlaybackSpeed,
    /// Use custom sound files for notifications, globally or per room.
    CustomNotificationSounds,
    /// Keep private notes about people, shown on their profile and in the member list.
    UserNotes,
    /// Show cards for GitHub and GitLab repositories, issues, pull/merge requests and commits.
    CodeLinkPreviews,
}

impl FeatureId {
    /// Every feature, in the order the UI lists them.
    pub const ALL: [FeatureId; 26] = [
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
        FeatureId::PreloadOnHover,
        FeatureId::SplitLongMessages,
        FeatureId::CustomCommands,
        FeatureId::PlaybackSpeed,
        FeatureId::CustomNotificationSounds,
        FeatureId::UserNotes,
        FeatureId::CodeLinkPreviews,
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
            Self::PreloadOnHover => "preload-on-hover",
            Self::SplitLongMessages => "split-long-messages",
            Self::CustomCommands => "custom-commands",
            Self::PlaybackSpeed => "playback-speed",
            Self::CustomNotificationSounds => "custom-notification-sounds",
            Self::UserNotes => "user-notes",
            Self::CodeLinkPreviews => "code-link-previews",
        }
    }

    /// The feature with this key, `None` for an unknown key.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|feature| feature.key() == key)
    }

    /// Whether the feature is on when the account has no stored choice for it.
    pub fn default_enabled(self) -> bool {
        matches!(
            self,
            Self::PinRooms
                | Self::RoomListSections
                | Self::StatusControl
                | Self::GifPicker
                | Self::PreloadOnHover
        )
    }
}

mod autocorrect;
mod cmd;
mod code_previews;
mod custom_commands;
mod evt;
mod lists;
mod sounds;
mod split;
mod themes;
mod user_notes;

pub use autocorrect::*;
pub use cmd::*;
pub use code_previews::*;
pub use custom_commands::*;
pub use evt::*;
pub use lists::*;
pub use sounds::*;
pub use split::*;
pub use themes::*;
pub use user_notes::*;

#[cfg(test)]
mod tests;
