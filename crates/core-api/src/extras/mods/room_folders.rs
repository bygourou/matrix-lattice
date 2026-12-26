//! Room folders & labels: the user's own groups of rooms, on this device only.
//!
//! A folder holds the rooms put in it by hand, and those its [`FolderFill`] brings. A label is a
//! short name put on rooms; a folder can fill itself with the rooms of a label. The room list shows
//! one folder with [`RoomListQuery::folder`](crate::rooms::RoomListQuery::folder).

use super::*;

/// The longest name of a folder, in characters.
pub const FOLDER_NAME_MAX_CHARS: u32 = 60;
/// The longest name of a label, in characters.
pub const LABEL_NAME_MAX_CHARS: u32 = 30;
/// The most folders an account keeps.
pub const FOLDERS_MAX: u32 = 50;
/// The most labels an account keeps.
pub const LABELS_MAX: u32 = 100;
/// The most rooms one [`RoomFoldersEvt::Choices`] answer lists.
pub const FOLDER_CHOICES_MAX: u32 = 50;

/// A folder of the account. IDs are never used again after a delete.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FolderId(pub u64);

/// A label of the account. IDs are never used again after a delete.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LabelId(pub u64);

/// A private text of the mod: the name of a folder, a label or a room, an emoji, or a typed search.
/// Its `Debug` prints `<redacted>`, since commands and events are logged.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FolderText(pub String);

impl FolderText {
    /// The text itself.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for FolderText {
    fn from(text: &str) -> Self {
        Self(text.to_owned())
    }
}

impl std::fmt::Debug for FolderText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<redacted>")
    }
}

/// What fills a folder by itself, besides the rooms put in it by hand. Each source adds rooms;
/// `unread_only` then narrows what the folder shows. All off by default.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FolderFill {
    /// The rooms that carry any of these labels.
    pub labels: Vec<LabelId>,
    /// The direct messages.
    pub people: bool,
    /// The rooms of this space, and of the spaces in it.
    pub space: Option<RoomId>,
    /// Shows only the rooms with something unread, and the room being read.
    pub unread_only: bool,
}

/// A folder, as the user made it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folder {
    /// The folder.
    pub id: FolderId,
    /// Its name, never empty. Two folders cannot have the same name, whatever the case.
    pub name: FolderText,
    /// Its emoji, empty when it has none.
    pub emoji: FolderText,
    /// What fills it by itself.
    pub fill: FolderFill,
}

/// A label.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Label {
    /// The label.
    pub id: LabelId,
    /// Its name, never empty. Two labels cannot have the same name, whatever the case.
    pub name: FolderText,
}

/// The labels of a room.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomLabels {
    /// The room.
    pub room: RoomId,
    /// Its labels, by name. Never empty.
    pub labels: Vec<LabelId>,
}

/// The rooms of a folder, counted on every room of the account whatever the room list shows. The
/// hidden rooms are left out. The counts of a room are those of its row in the room list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderCount {
    /// The folder.
    pub id: FolderId,
    /// How many rooms are in it, `unread_only` left aside.
    pub rooms: u64,
    /// Unread messages.
    pub unread: u64,
    /// Unread mentions.
    pub highlights: u64,
    /// A room is marked unread, has unread threads, or is an invite.
    pub dot: bool,
}

/// What the user edited of a folder, saved in one go.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderDraft {
    /// The name: 1 to [`FOLDER_NAME_MAX_CHARS`] characters once trimmed.
    pub name: FolderText,
    /// The emoji, or empty.
    pub emoji: FolderText,
    /// What fills the folder by itself.
    pub fill: FolderFill,
    /// The rooms to put in the folder. The rooms in neither list keep their place.
    pub add: Vec<RoomId>,
    /// The rooms to take out of the folder, even if `fill` brings them.
    pub remove: Vec<RoomId>,
}

/// A room to put in a folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderChoice {
    /// The room.
    pub room: RoomId,
    /// Its name.
    pub name: FolderText,
    /// Its avatar.
    pub avatar: Option<MxcUri>,
    /// Whether it is in the folder now, by hand or by what fills the folder.
    pub inside: bool,
}

/// A space that can fill a folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderSpace {
    /// The space.
    pub space: RoomId,
    /// Its name.
    pub name: FolderText,
}

/// Commands of the Room folders & labels mod. The changes need the feature on. A refused text or a
/// full list is `ErrorKind::Forbidden`, an unknown folder or label `ErrorKind::NotFound`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum RoomFoldersCmd {
    /// Reads the folders and the labels: answered with [`RoomFoldersEvt::Folders`].
    List {
        /// Correlates the answer.
        request: RequestId,
    },
    /// Creates a folder at the end of the list (`folder` is `None`), or changes one. Answered with
    /// [`RoomFoldersEvt::Folders`].
    SaveFolder {
        /// Correlates the answer.
        request: RequestId,
        /// The folder to change.
        folder: Option<FolderId>,
        /// What it becomes.
        draft: FolderDraft,
    },
    /// Deletes a folder. Its rooms are not touched. Answered with [`RoomFoldersEvt::Folders`].
    DeleteFolder {
        /// Correlates the answer.
        request: RequestId,
        /// The folder.
        folder: FolderId,
    },
    /// Moves a folder one place up or down. One at the edge stays. Answered with
    /// [`RoomFoldersEvt::Folders`].
    MoveFolder {
        /// Correlates the answer.
        request: RequestId,
        /// The folder.
        folder: FolderId,
        /// `true` to move it up.
        up: bool,
    },
    /// Puts a room in a folder, or takes it out: a room that the folder brings by itself then stays
    /// out. Answered with [`RoomFoldersEvt::Folders`].
    PutInFolder {
        /// Correlates the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// The folder.
        folder: FolderId,
        /// Whether the room is in the folder after it.
        inside: bool,
    },
    /// Puts the label with this name on a room, and creates it if there is none. Answered with
    /// [`RoomFoldersEvt::Folders`].
    AddLabel {
        /// Correlates the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// The name: 1 to [`LABEL_NAME_MAX_CHARS`] characters once trimmed.
        name: FolderText,
    },
    /// Puts a label on a room, or takes it off. Answered with [`RoomFoldersEvt::Folders`].
    SetLabel {
        /// Correlates the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// The label.
        label: LabelId,
        /// Whether the room has the label after it.
        on: bool,
    },
    /// Renames a label. Answered with [`RoomFoldersEvt::Folders`].
    RenameLabel {
        /// Correlates the answer.
        request: RequestId,
        /// The label.
        label: LabelId,
        /// Its new name, as in [`RoomFoldersCmd::AddLabel`].
        name: FolderText,
    },
    /// Deletes a label and takes it off its rooms. Answered with [`RoomFoldersEvt::Folders`].
    DeleteLabel {
        /// Correlates the answer.
        request: RequestId,
        /// The label.
        label: LabelId,
    },
    /// Asks which folders a room is in: answered with [`RoomFoldersEvt::RoomIn`].
    GetRoom {
        /// Correlates the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
    },
    /// Asks for the rooms to put in a folder: answered with [`RoomFoldersEvt::Choices`].
    GetChoices {
        /// Correlates the answer.
        request: RequestId,
        /// The folder, `None` for a new one.
        folder: Option<FolderId>,
        /// Only the rooms whose name contains this, whatever the case and the accents.
        search: FolderText,
    },
}

/// Events of the Room folders & labels mod.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum RoomFoldersEvt {
    /// The folders and the labels of the account. `request` is `None` when pushed: after login, when
    /// an upgraded room took the place of the old one, and empty at logout. They are kept while the
    /// feature is off.
    Folders {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The folders, in the user's order.
        folders: Vec<Folder>,
        /// The labels, by name.
        labels: Vec<Label>,
        /// The labels of each room that has some.
        rooms: Vec<RoomLabels>,
    },
    /// The counts of every folder, pushed when one changes. Empty while the feature is off.
    Counts {
        /// One count per folder.
        counts: Vec<FolderCount>,
    },
    /// Answers [`RoomFoldersCmd::GetRoom`].
    RoomIn {
        /// The request being answered.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// Its name.
        name: FolderText,
        /// The folders it is in, by hand or by what fills them.
        folders: Vec<FolderId>,
    },
    /// Answers [`RoomFoldersCmd::GetChoices`].
    Choices {
        /// The request being answered.
        request: RequestId,
        /// The first [`FOLDER_CHOICES_MAX`] rooms: those in the folder first, then by name. The
        /// hidden rooms are left out.
        rooms: Vec<FolderChoice>,
        /// Whether more rooms match.
        more: bool,
        /// The joined spaces, by name.
        spaces: Vec<FolderSpace>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_hides_the_names() {
        let command = RoomFoldersCmd::SaveFolder {
            request: RequestId::next(),
            folder: None,
            draft: FolderDraft {
                name: "Divorce".into(),
                emoji: "💔".into(),
                ..FolderDraft::default()
            },
        };
        let shown = format!("{command:?}");
        assert!(
            !shown.contains("Divorce") && !shown.contains('💔'),
            "{shown}"
        );
    }

    #[test]
    fn a_stored_fill_without_the_later_fields_still_reads() {
        let fill: FolderFill = serde_json::from_str(r#"{"people":true}"#).unwrap();
        assert!(fill.people && fill.labels.is_empty() && !fill.unread_only);
    }
}
