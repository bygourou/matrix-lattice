//! Message reminders: a message the user asked to be told about again at a time they chose. They
//! are kept on this device only, in the encrypted store of the account, and fire while the app runs.

use super::*;

/// The most reminders an account keeps waiting.
pub const REMINDERS_MAX: u32 = 200;

/// The settings of the Message reminders mod.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MessageRemindersSettings {
    /// Whether a reminder shows a desktop notification even when its room is open and the window
    /// has focus. Off: it is then a notice in the window.
    pub notify_open_room: bool,
}

impl Default for MessageRemindersSettings {
    fn default() -> Self {
        Self {
            notify_open_room: true,
        }
    }
}

/// A text a reminder shows: a name or the message. Its `Debug` prints `<redacted>`, so a logged
/// event never shows it.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ReminderText(pub String);

impl std::fmt::Debug for ReminderText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<redacted>")
    }
}

/// A reminder of the account. A message has at most one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reminder {
    /// The room of the message.
    pub room: RoomId,
    /// The message.
    pub event: EventId,
    /// The name of the room.
    pub room_name: ReminderText,
    /// The name of who sent the message. Empty when it is not known.
    pub sender_name: ReminderText,
    /// The start of the message, on one line. `None` when it has no text to show, or when `gone`.
    pub preview: Option<ReminderText>,
    /// Whether the message was deleted, or the account can no longer read it.
    pub gone: bool,
    /// When it is due, in milliseconds since the Unix epoch.
    pub due_ms: u64,
    /// When it fired, `None` while it waits. A reminder that fired stays listed until the user
    /// opens or removes it.
    pub fired_ms: Option<u64>,
}

/// Commands of the Message reminders mod.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum MessageRemindersCmd {
    /// Reads the reminders: answered with [`MessageRemindersEvt::List`]. The messages are then
    /// looked at again, and a new list is pushed when one was deleted or edited since.
    List {
        /// Correlates the answer.
        request: RequestId,
    },
    /// Sets the reminder of a message, or changes its time when it has one (a reminder that fired
    /// waits again). Answered with [`MessageRemindersEvt::List`]. `FeatureOff` while the feature
    /// is off; the time must be in the future, and an account keeps at most [`REMINDERS_MAX`].
    Set {
        /// Correlates the answer.
        request: RequestId,
        /// The room of the message.
        room: RoomId,
        /// The message.
        event: EventId,
        /// When it is due, in milliseconds since the Unix epoch.
        due_ms: u64,
    },
    /// Removes the reminder of a message, waiting or not. Answered with
    /// [`MessageRemindersEvt::List`], also when there is none.
    Remove {
        /// Correlates the answer.
        request: RequestId,
        /// The room of the message.
        room: RoomId,
        /// The message.
        event: EventId,
    },
    /// The user opened the message: its reminder is removed if it fired, and kept if it waits.
    /// Answered with [`MessageRemindersEvt::List`].
    Opened {
        /// Correlates the answer.
        request: RequestId,
        /// The room of the message.
        room: RoomId,
        /// The message.
        event: EventId,
    },
    /// Removes every reminder that fired. Answered with [`MessageRemindersEvt::List`].
    ClearFired {
        /// Correlates the answer.
        request: RequestId,
    },
    /// Reads the settings: answered with [`MessageRemindersEvt::Settings`].
    GetSettings {
        /// Correlates the answer.
        request: RequestId,
    },
    /// Stores the settings: answered with [`MessageRemindersEvt::Settings`].
    SetSettings {
        /// Correlates the answer.
        request: RequestId,
        /// The new settings.
        settings: MessageRemindersSettings,
    },
}

/// Events of the Message reminders mod.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum MessageRemindersEvt {
    /// Every reminder of the account: the waiting ones first, soonest first, then the ones that
    /// fired, latest first. `request` is `None` when pushed: after login, when a reminder fired or
    /// its message changed, and empty at logout.
    List {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The reminders.
        reminders: Vec<Reminder>,
    },
    /// The settings of the account. `request` is `None` when they are pushed: after login, and at
    /// logout with the defaults.
    Settings {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The settings.
        settings: MessageRemindersSettings,
    },
    /// A reminder is due: it must be shown. Sent once per reminder, whatever happens after it.
    Due {
        /// The reminder. Its preview is there only when the message could be checked just now.
        reminder: Reminder,
        /// Whether it is late: the app was closed or the computer asleep when it was due.
        missed: bool,
        /// Whether the room is muted: the notification plays no sound.
        silent: bool,
        /// See [`MessageRemindersSettings::notify_open_room`].
        notify_open_room: bool,
    },
}
