//! Custom notification sounds (W11): the account's sound files, their volume and the per-room
//! overrides, and the limits of an imported file.

use super::*;

/// Largest notification sound file accepted, in bytes (2 MiB).
pub const NOTIFICATION_SOUND_MAX_BYTES: usize = 2 * 1024 * 1024;
/// Longest notification sound accepted, in seconds.
pub const NOTIFICATION_SOUND_MAX_DURATION_SECS: u64 = 30;
/// Largest volume of custom notification sounds, in percent.
pub const NOTIFICATION_SOUND_VOLUME_MAX: u8 = 100;
/// Volume of custom notification sounds when none was set, in percent.
pub const NOTIFICATION_SOUND_VOLUME_DEFAULT: u8 = 100;
/// Longest display name of a sound file kept with it, in characters.
pub const NOTIFICATION_SOUND_NAME_MAX_CHARS: u32 = 100;

/// What a custom notification sound plays for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NotificationSoundSlot {
    /// The sound of the account's ordinary notifications.
    Default,
    /// The sound of mentions and keyword highlights (falls back to the default sound).
    Mention,
}

impl NotificationSoundSlot {
    /// The stable key of the slot.
    pub fn key(self) -> &'static str {
        match self {
            NotificationSoundSlot::Default => "default",
            NotificationSoundSlot::Mention => "mention",
        }
    }
}

/// A sound file imported into the account's data directory. Its `Debug` never prints the path.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationSound {
    /// The original file name, shown to the user.
    pub name: String,
    /// The absolute path of the copied file in the app's data directory.
    pub path: PathBuf,
}

impl std::fmt::Debug for NotificationSound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NotificationSound")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// A room's own notification sound.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomNotificationSound {
    /// The room the sound plays for.
    pub room: RoomId,
    /// The room's sound.
    pub sound: NotificationSound,
}

/// The custom notification sounds of the account, as the core last read them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationSoundSettings {
    /// Whether the CustomNotificationSounds feature is on.
    pub enabled: bool,
    /// Volume of the custom sounds, in percent.
    pub volume: u8,
    /// The account's default sound, `None` to use the system sound.
    pub default: Option<NotificationSound>,
    /// The mention/keyword sound, `None` to reuse the default sound.
    pub mention: Option<NotificationSound>,
    /// The per-room overrides, sorted by room ID.
    pub rooms: Vec<RoomNotificationSound>,
}

impl Default for NotificationSoundSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            volume: NOTIFICATION_SOUND_VOLUME_DEFAULT,
            default: None,
            mention: None,
            rooms: Vec::new(),
        }
    }
}

impl NotificationSoundSettings {
    /// The custom sound to play for a notification of `room`, `highlight` for a mention or a
    /// keyword. `None` while the feature is off or when no custom sound applies (the system sound
    /// then plays). A room's own sound takes precedence over the mention sound, which takes
    /// precedence over the default sound.
    pub fn sound_for(&self, room: &RoomId, highlight: bool) -> Option<&NotificationSound> {
        if !self.enabled {
            return None;
        }
        if let Some(room_sound) = self.rooms.iter().find(|entry| &entry.room == room) {
            return Some(&room_sound.sound);
        }
        if highlight && let Some(sound) = &self.mention {
            return Some(sound);
        }
        self.default.as_ref()
    }

    /// The room's own sound, if it has one.
    pub fn room_sound(&self, room: &RoomId) -> Option<&NotificationSound> {
        self.rooms
            .iter()
            .find(|entry| &entry.room == room)
            .map(|entry| &entry.sound)
    }
}

/// A sound file to import: its display name and bytes. Its `Debug` prints the name and the
/// length only, never the bytes.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoundFile {
    /// The original file name, shown to the user.
    pub name: String,
    /// The file bytes (at most [`NOTIFICATION_SOUND_MAX_BYTES`]).
    pub bytes: Vec<u8>,
}

impl std::fmt::Debug for SoundFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SoundFile")
            .field("name", &self.name)
            .field("len", &self.bytes.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sound(name: &str) -> NotificationSound {
        NotificationSound {
            name: name.to_owned(),
            path: PathBuf::from("/data/sounds/file.ogg"),
        }
    }

    #[test]
    fn sound_for_uses_room_then_mention_then_default() {
        let room = RoomId::from("!room:example.org");
        let other = RoomId::from("!other:example.org");
        let settings = NotificationSoundSettings {
            enabled: true,
            volume: 80,
            default: Some(sound("default.ogg")),
            mention: Some(sound("mention.ogg")),
            rooms: vec![RoomNotificationSound {
                room: room.clone(),
                sound: sound("room.ogg"),
            }],
        };
        assert_eq!(
            settings.sound_for(&room, false).map(|s| s.name.as_str()),
            Some("room.ogg")
        );
        assert_eq!(
            settings.sound_for(&room, true).map(|s| s.name.as_str()),
            Some("room.ogg")
        );
        assert_eq!(
            settings.sound_for(&other, true).map(|s| s.name.as_str()),
            Some("mention.ogg")
        );
        assert_eq!(
            settings.sound_for(&other, false).map(|s| s.name.as_str()),
            Some("default.ogg")
        );
    }

    #[test]
    fn disabled_settings_play_no_custom_sound() {
        let room = RoomId::from("!room:example.org");
        let settings = NotificationSoundSettings {
            enabled: false,
            default: Some(sound("default.ogg")),
            ..NotificationSoundSettings::default()
        };
        assert_eq!(settings.sound_for(&room, false), None);
    }

    #[test]
    fn a_sound_file_debug_hides_its_bytes() {
        let file = SoundFile {
            name: "ping.ogg".to_owned(),
            bytes: vec![0x4f, 0x67, 0x67, 0x53],
        };
        let line = format!("{file:?}");
        assert!(line.contains("len: 4"), "{line}");
        assert!(!line.contains("79"), "{line}");
    }

    #[test]
    fn a_sound_debug_hides_its_path() {
        let line = format!("{:?}", sound("ping.ogg"));
        assert!(line.contains("ping.ogg"), "{line}");
        assert!(!line.contains("/data"), "{line}");
    }
}
