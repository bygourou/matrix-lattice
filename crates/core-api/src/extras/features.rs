//! The table of the native mods: everything that tells one feature from another is in its row.

use super::*;

/// Generates [`FeatureId`], [`FeatureId::ALL`] and the answers of its methods from the rows.
macro_rules! feature_table {
    (@default on) => { true };
    (@default off) => { false };
    (@name $key:literal) => { concat!("mod-", $key) };
    (@name $key:literal $name:literal) => { $name };
    ($($(#[$doc:meta])* $variant:ident = $key:literal, $default:ident $(, $name:literal)?;)*) => {
        /// A native mod of the extras, persisted per account. A feature without a stored choice uses
        /// [`FeatureId::default_enabled`].
        #[derive(
            Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
        )]
        pub enum FeatureId {
            $($(#[$doc])* $variant,)*
        }

        impl FeatureId {
            /// Every feature, in the order the UI lists them.
            pub const ALL: [FeatureId; [$($key),*].len()] = [$(FeatureId::$variant),*];

            /// The stable key of the feature, as stored on disk.
            pub fn key(self) -> &'static str {
                match self { $(Self::$variant => $key,)* }
            }

            /// Whether the feature is on when the account has no stored choice for it.
            pub fn default_enabled(self) -> bool {
                match self { $(Self::$variant => feature_table!(@default $default),)* }
            }

            /// The translation key of the feature's name, shown on its switch.
            pub fn name_key(self) -> &'static str {
                match self { $(Self::$variant => feature_table!(@name $key $($name)?),)* }
            }

            /// The translation key of the feature's description: the name's, then `-description`.
            pub fn description_key(self) -> &'static str {
                match self {
                    $(Self::$variant => {
                        concat!(feature_table!(@name $key $($name)?), "-description")
                    })*
                }
            }
        }
    };
}

// One row per feature: `Variant = "stored-key", on|off;`. The stored key and the variant name never
// change once shipped. The name and the description are the messages `mod-<key>` and
// `mod-<key>-description`; the features older than `i18n/en/mod-<key>.ftl` name theirs. New rows go
// at the end, in one line each, so two branches adding one merge by themselves (`.gitattributes`).
feature_table! {
    /// Hide a room from the room list.
    HideRoom = "hide-room", off, "w10-feature-hide-room";
    /// Pin rooms as buttons in the space bar.
    PinRooms = "pin-rooms", on, "w10-feature-pin-rooms";
    /// Show or hide room list sections, plus a Latest section.
    RoomListSections = "room-list-sections", on, "w10-feature-room-list-sections";
    /// Force the presence (Online, Away, Busy, Offline) from the own avatar.
    StatusControl = "status-control", on, "w10-feature-status-control";
    /// Show and set an emoji + text user status (MSC4426).
    UserStatus = "user-status", off, "w10-feature-user-status";
    /// Keep message text locally and show deleted messages.
    MessageLogger = "message-logger", off, "w10-feature-message-logger";
    /// Save messages locally.
    SaveMessage = "save-message", off, "w10-feature-save-message";
    /// Gather messages containing a word from a room.
    MessageSubscriptions = "message-subscriptions", off, "w10-feature-message-subscriptions";
    /// Insert GIFs in the composer.
    GifPicker = "gif-picker", on, "w10-feature-gif-picker";
    /// LanguageTool spelling and grammar checks in the composer.
    Autocorrect = "autocorrect", off, "w10-feature-autocorrect";
    /// Custom themes (token overrides).
    Themes = "themes", off, "w10-feature-themes";
    /// Remove tracking parameters from the links of the text messages sent.
    CleanUrls = "clean-urls", off, "w10-feature-clean-urls";
    /// Send the files under a random name, without the metadata of the JPEG and PNG images.
    AnonymiseUploads = "anonymise-uploads", off, "w10-feature-anonymise-uploads";
    /// Show the images and videos of the timeline blurred until they are clicked.
    BlurMedia = "blur-media", off, "w10-feature-blur-media";
    /// Hide the activity: read receipts sent as private, no typing notifications, presence Offline.
    GhostMode = "ghost-mode", off, "w10-feature-ghost-mode";
    /// Hide the names, avatars and message previews outside the open timeline, so the screen can
    /// be shared.
    StreamerMode = "streamer-mode", off, "w10-feature-streamer-mode";
    /// Mute a room for one hour, eight hours or a day: its notifications come back on when the time
    /// is up.
    TimedMute = "timed-mute", off, "w10-feature-timed-mute";
    /// Replace the text of the messages sent with the account's rules (plain text or regular
    /// expression), just before they are sent.
    TextReplace = "text-replace", off, "w10-feature-text-replace";
    /// Show the quoted message under a message that links to an event of a joined room.
    MessageLinkPreviews = "message-link-previews", off, "w10-feature-message-link-previews";
    /// Open a room in the background when the pointer rests on its row, so it opens instantly.
    PreloadOnHover = "preload-on-hover", on, "w10-feature-preload-on-hover";
    /// Split a long message into several messages under the length the account chose.
    SplitLongMessages = "split-long-messages", off, "w11-feature-split-long-messages";
    /// The account's own /commands and aliases that expand in the composer.
    CustomCommands = "custom-commands", off, "w11-feature-custom-commands";
    /// Play voice messages and audio files faster or slower.
    PlaybackSpeed = "playback-speed", off, "w10-feature-playback-speed";
    /// Use custom sound files for notifications, globally or per room.
    CustomNotificationSounds = "custom-notification-sounds", off, "w10-feature-notification-sounds";
    /// Keep private notes about people, shown on their profile and in the member list.
    UserNotes = "user-notes", off, "w10-feature-user-notes";
    /// Show cards for GitHub and GitLab repositories, issues, pull/merge requests and commits.
    CodeLinkPreviews = "code-link-previews", off, "w10-feature-code-link-previews";
    /// Remind the user of a message at a time they choose.
    MessageReminders = "message-reminders", off;
    /// Translate a message or the draft with the service the account set up, on a click only.
    Translate = "translate", off;
    /// Narrow a message search with from:, in:, has:, before: and after: (local index only).
    SearchFilters = "search-filters", off;
    /// Crop, rotate, draw on and hide parts of a picture before it is sent.
    ImageEditor = "image-editor", off;
    /// Group the rooms into the user's own folders, and put labels on them.
    RoomFolders = "room-folders", off;
    /// Keep several rooms open in tabs above the room.
    RoomTabs = "room-tabs", off;
}

impl FeatureId {
    /// The feature with this key, `None` for an unknown key.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|feature| feature.key() == key)
    }
}
