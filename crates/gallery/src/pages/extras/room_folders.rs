//! Gallery page of the Room folders & labels mod: its settings page and its dialog. The folders
//! above the room list are fixtures of the `room_list` page.

use core_api::extras::{
    Folder, FolderChoice, FolderCount, FolderFill, FolderId, FolderSpace, Label, LabelId, ModCmd,
    RoomFoldersCmd, RoomFoldersEvt, RoomLabels,
};
use core_api::{Event, ExtrasCmd, FeatureId, RequestId, RoomId};
use ui::screens::extras::mods::Page as ModPage;
use ui::screens::extras::mods::room_folders::Message;

use super::fake_core::{FakeExtrasCore, refused};
use crate::registry::{Page, PageView};

const ROOM: &str = "!design:lattice.test";

/// The page. `settings`, `settings_empty`, `settings_long` (long names), `settings_label` (a label
/// about to be deleted), `settings_error` and `settings_loading` are the settings page. `room` is the
/// dialog of a room, `room_first` the same before any folder, `room_refused` a change the core
/// refuses. `new`, `edit`, `taken` (a name that exists), `delete` and `edit_loading` are the
/// editor of a folder.
pub fn page() -> Page {
    Page {
        name: "extras_room_folders",
        fixtures: &[
            "settings",
            "settings_empty",
            "settings_long",
            "settings_label",
            "settings_error",
            "settings_loading",
            "room",
            "room_first",
            "room_refused",
            "new",
            "edit",
            "taken",
            "delete",
            "edit_loading",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let (folders, labels) = match fixture {
        "settings_empty" | "room_first" => (Vec::new(), Vec::new()),
        "settings_long" => (long(), vec![label(1, &"Averylonglabel".repeat(2))]),
        _ => stored(),
    };
    let fixture = fixture.to_owned();
    let of = fixture.clone();
    let mut page = FakeExtrasCore::new([FeatureId::RoomFolders], move |command| {
        let ExtrasCmd::Mod(ModCmd::RoomFolders(command)) = command else {
            return None;
        };
        answer(command, &of, &folders, &labels)
    });
    page.push(
        &RoomFoldersEvt::Counts {
            counts: (1..=3).map(|id| count(id, id * 4)).collect(),
        }
        .into(),
    );
    let room = || Message::OpenRoom(RoomId::from(ROOM));
    let edit = || Message::Edit(Some(FolderId(1)));
    let messages = match fixture.as_str() {
        "room" | "room_first" => vec![room()],
        "room_refused" => vec![room(), Message::Put(FolderId(2), true)],
        "new" => vec![Message::Edit(None)],
        "edit" | "edit_loading" => vec![edit()],
        "taken" => vec![Message::Edit(None), Message::Name("family".into())],
        "delete" => vec![edit(), Message::Delete],
        "settings_label" => {
            page.open(ModPage::RoomFolders);
            vec![Message::DeleteLabel(LabelId(1))]
        }
        _ => {
            page.open(ModPage::RoomFolders);
            Vec::new()
        }
    };
    for message in messages {
        page.apply(message);
    }
    Box::new(page)
}

/// A folder called `name`.
pub fn folder(id: u64, name: &str) -> Folder {
    Folder {
        id: FolderId(id),
        name: name.into(),
        fill: FolderFill::default(),
    }
}

/// The count of a folder of `rooms` rooms with nothing unread.
pub fn count(id: u64, rooms: u64) -> FolderCount {
    FolderCount {
        id: FolderId(id),
        rooms,
        unread: 0,
        highlights: 0,
        dot: false,
    }
}

fn label(id: u64, name: &str) -> Label {
    Label {
        id: LabelId(id),
        name: name.into(),
    }
}

fn stored() -> (Vec<Folder>, Vec<Label>) {
    let mut work = folder(1, "Work");
    work.fill.labels = vec![LabelId(1)];
    (
        vec![work, folder(2, "Family"), folder(3, "Games 🎮")],
        vec![label(1, "Client"), label(2, "Urgent")],
    )
}

/// Names as long as the core takes.
fn long() -> Vec<Folder> {
    vec![
        folder(1, &"A folder with a long name ".repeat(2)),
        folder(2, &"Averyveryverylongname".repeat(2)),
    ]
}

/// What the core answers. Nothing is kept: the fixtures do not change.
fn answer(
    command: RoomFoldersCmd,
    fixture: &str,
    folders: &[Folder],
    labels: &[Label],
) -> Option<Event> {
    let room = RoomId::from(ROOM);
    let list = |request: RequestId| {
        let labels_of = labels.first().map(|label| RoomLabels {
            room: room.clone(),
            labels: vec![label.id],
        });
        RoomFoldersEvt::Folders {
            request: Some(request),
            folders: folders.to_vec(),
            labels: labels.to_vec(),
            rooms: labels_of.into_iter().collect(),
        }
    };
    let event = match command {
        RoomFoldersCmd::List { .. } if fixture == "settings_loading" => return None,
        RoomFoldersCmd::List { request } if fixture == "settings_error" => {
            return Some(refused(request));
        }
        RoomFoldersCmd::GetRoom { request, room } => RoomFoldersEvt::RoomIn {
            request,
            room,
            name: "Design review".into(),
            folders: folders
                .first()
                .map(|folder| folder.id)
                .into_iter()
                .collect(),
        },
        RoomFoldersCmd::GetChoices { .. } if fixture == "edit_loading" => return None,
        RoomFoldersCmd::GetChoices {
            request, folder, ..
        } => RoomFoldersEvt::Choices {
            request,
            rooms: [
                "Design review",
                "Alice Martin",
                "Team Lattice",
                "Weekend plans",
            ]
            .into_iter()
            .enumerate()
            .map(|(at, name)| FolderChoice {
                room: RoomId::from(format!("!room{at}:lattice.test")),
                name: name.into(),
                inside: folder.is_some() && at < 2,
            })
            .collect(),
            more: true,
            spaces: vec![FolderSpace {
                space: RoomId::from("!hq:lattice.test"),
                name: "Lattice HQ".into(),
            }],
        },
        RoomFoldersCmd::PutInFolder { request, .. } => return Some(refused(request)),
        RoomFoldersCmd::List { request }
        | RoomFoldersCmd::SaveFolder { request, .. }
        | RoomFoldersCmd::DeleteFolder { request, .. }
        | RoomFoldersCmd::MoveFolder { request, .. }
        | RoomFoldersCmd::AddLabel { request, .. }
        | RoomFoldersCmd::SetLabel { request, .. }
        | RoomFoldersCmd::RenameLabel { request, .. }
        | RoomFoldersCmd::DeleteLabel { request, .. } => list(request),
    };
    Some(event.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness;

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript_capped(page.as_mut(), None, 0).expect("dump")
    }

    #[test]
    fn each_fixture_shows_its_state() {
        for (fixture, shown) in [
            ("settings", "4 rooms"),
            ("settings", "Move Family up"),
            ("settings", "Rename Client"),
            ("settings_empty", "No folders yet"),
            ("settings_empty", "No labels yet"),
            ("settings_label", "It comes off 1 room"),
            ("settings_error", "Couldn't load your folders"),
            ("settings_loading", "Loading…"),
            ("room", "Add label"),
            ("room_first", "Name your first one below"),
            ("room_refused", "Couldn't do that. Try again."),
            ("new", "Create folder"),
            ("edit", "Search to see more rooms."),
            ("taken", "You already have a folder with this name."),
            ("delete", "you stay in its rooms"),
            ("edit_loading", "Loading…"),
        ] {
            let dump = dump(fixture);
            assert!(dump.contains(shown), "{fixture}: {dump}");
        }
    }
}
