//! The folder the room list shows, and what leaves it.

use core_api::extras::{Folder, FolderFill, FolderId, RoomFoldersEvt};

use super::host::shell_with_room;
use super::*;

const WORK: FolderId = FolderId(1);
const HOME: FolderId = FolderId(2);

fn features(enabled: Vec<FeatureId>) -> Event {
    Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled,
    })
}

fn folders(ids: &[FolderId]) -> Event {
    let folders = ids.iter().map(|id| Folder {
        id: *id,
        name: format!("Folder {}", id.0).as_str().into(),
        fill: FolderFill::default(),
    });
    RoomFoldersEvt::Folders {
        request: None,
        folders: folders.collect(),
        labels: Vec::new(),
        rooms: Vec::new(),
    }
    .into()
}

/// The app with the feature on and two folders.
fn app() -> App {
    let mut app = shell_with_room(Host::default(), "!design:lattice.test");
    let _ = app.update(core_event(features(vec![FeatureId::RoomFolders])));
    let _ = app.update(core_event(folders(&[WORK, HOME])));
    app
}

fn shown(app: &App) -> Option<FolderId> {
    app.room_list.query().folder
}

#[test]
fn the_keys_walk_the_folders_and_come_back_to_the_list() {
    let mut app = app();
    let mut seen = Vec::new();
    for _ in 0..3 {
        let _ = app.update(Message::StepFolder(true));
        seen.push(shown(&app));
    }
    assert_eq!(seen, [Some(WORK), Some(HOME), None]);
    app.overlay = Some(Overlay::Extras);
    let _ = app.update(Message::StepFolder(true));
    assert_eq!(shown(&app), None, "a dialog is open");
}

#[test]
fn a_space_a_delete_and_the_feature_off_leave_the_folder() {
    let mut app = app();
    let _ = app.update(Message::StepFolder(true));
    let _ = app.update(Message::Spaces(screens::spaces::Message::SelectHome));
    assert_eq!(shown(&app), None, "Home was the scope already");

    let _ = app.update(Message::StepFolder(true));
    let _ = app.update(core_event(folders(&[HOME])));
    assert_eq!(shown(&app), None, "the folder was deleted");

    let _ = app.update(Message::StepFolder(true));
    assert_eq!(shown(&app), Some(HOME));
    let _ = app.update(core_event(features(Vec::new())));
    assert_eq!(shown(&app), None);
    let _ = app.update(Message::StepFolder(true));
    assert_eq!(shown(&app), None, "the key does nothing while it is off");
}

#[test]
fn a_new_folder_is_shown_once_it_is_created() {
    let mut app = app();
    let _ = app.extras_intent(screens::extras::Intent::ShowFolder(HOME));
    assert_eq!(shown(&app), Some(HOME));
}
