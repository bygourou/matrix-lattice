//! User notes (private notes about people), stored in account data or on the device.

use super::*;

/// The global account data type holding the synced notes (one map user ID to note).
pub const USER_NOTES_ACCOUNT_TYPE: &str = "io.github.bygourou.lattice.user_notes";
/// The largest note, in characters.
pub const USER_NOTE_MAX_CHARS: usize = 2000;
/// The largest note, in UTF-8 bytes.
pub const USER_NOTE_MAX_BYTES: usize = 6 * 1024;
/// The largest serialized account data content holding all notes, in bytes.
pub const USER_NOTES_TOTAL_MAX_BYTES: usize = 60 * 1024;
/// The stable error text when a note or the notes exceed their byte budget (the UI shows it).
pub const USER_NOTES_TOO_LARGE: &str = "user notes too large";
/// The stored value of the UserNotesLocalOnly choice: notes on the homeserver (account data).
pub const USER_NOTES_SYNCED: &str = "synced";
/// The stored value of the UserNotesLocalOnly choice: notes only in the extras store.
pub const USER_NOTES_LOCAL: &str = "local";

/// The text of a note. Its `Debug` prints the length only, so a logged command or event never
/// shows a private note.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NoteText(pub String);

impl std::fmt::Debug for NoteText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("NoteText").field(&self.0.len()).finish()
    }
}

/// One user note: the person and the private note about them.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserNote {
    /// The user the note is about.
    pub user: UserId,
    /// The note, non-empty.
    pub note: NoteText,
}

impl std::fmt::Debug for UserNote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UserNote")
            .field("user", &self.user)
            .field("note_len", &self.note.0.len())
            .finish()
    }
}
