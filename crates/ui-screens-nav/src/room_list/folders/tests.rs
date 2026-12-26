use core_api::extras::{FolderFill, RoomFoldersEvt};
use core_api::rooms::RoomsCmd;
use core_api::{Command, ListDiff};

use super::super::State;
use super::*;
use crate::screens::extras::mods::UiMod;

fn folder(id: u64) -> Folder {
    Folder {
        id: FolderId(id),
        name: format!("F{id}").as_str().into(),
        fill: FolderFill::default(),
    }
}

/// The mod switched on with `folders`, each holding `rooms` rooms.
fn with(folders: Vec<Folder>, rooms: u64) -> room_folders::State {
    let mut state = room_folders::State::default();
    state.feature_changed(true);
    let counts = folders
        .iter()
        .map(|folder| FolderCount {
            id: folder.id,
            rooms,
            unread: 0,
            highlights: 0,
            dot: false,
        })
        .collect();
    state.on_event(
        &RoomFoldersEvt::Folders {
            request: None,
            folders,
            labels: Vec::new(),
            rooms: Vec::new(),
        }
        .into(),
    );
    state.on_event(&RoomFoldersEvt::Counts { counts }.into());
    state
}

/// The folder of each query sent.
fn sent(state: &mut State) -> Vec<Option<FolderId>> {
    let commands = state.take_outbox().into_iter();
    commands
        .filter_map(|command| match command {
            Command::Rooms(RoomsCmd::SetRoomListQuery(query)) => Some(query.folder),
            _ => None,
        })
        .collect()
}

#[test]
fn the_collapsed_row_always_has_the_folder_shown() {
    let folders: Vec<_> = (1..=5).map(folder).collect();
    let ids = |open, expanded| -> Vec<u64> {
        let shown = shown(&folders, open, expanded);
        shown.iter().map(|folder| folder.id.0).collect()
    };
    assert_eq!(ids(None, false), [1, 2, 3]);
    assert_eq!(ids(Some(FolderId(2)), false), [1, 2, 3]);
    assert_eq!(ids(Some(FolderId(5)), false), [1, 2, 5]);
    assert_eq!(ids(None, true).len(), 5);
}

#[test]
fn the_keys_go_through_the_folders_and_the_whole_list() {
    let folders = [folder(1), folder(2)];
    let next = |open: Option<u64>, forward| {
        neighbour(&folders, open.map(FolderId), forward).map(|folder| folder.0)
    };
    assert_eq!(
        [next(None, true), next(Some(1), true), next(Some(2), true)],
        [Some(1), Some(2), None]
    );
    assert_eq!(
        [
            next(None, false),
            next(Some(2), false),
            next(Some(1), false)
        ],
        [Some(2), Some(1), None]
    );
    assert_eq!(neighbour(&[], None, false), None);
}

#[test]
fn a_folder_that_goes_away_gives_the_whole_list_back() {
    let mut state = State::default();
    let mut folders = with(vec![folder(1), folder(2)], 1);
    let _ = state.update(Message::Folder(Some(FolderId(1))));
    assert_eq!(sent(&mut state), [Some(FolderId(1))]);
    state.sync_folders(&folders);
    assert!(sent(&mut state).is_empty(), "nothing changed");

    // Deleted.
    state.sync_folders(&with(vec![folder(2)], 1));
    assert_eq!(sent(&mut state), [None]);

    // The feature is switched off.
    let _ = state.update(Message::Folder(Some(FolderId(2))));
    let _ = sent(&mut state);
    folders.feature_changed(false);
    state.sync_folders(&folders);
    assert_eq!(sent(&mut state), [None]);
}

#[test]
fn choosing_a_space_leaves_the_folder_once() {
    let mut state = State::default();
    state.leave_folder();
    assert!(sent(&mut state).is_empty(), "no folder to leave");
    let _ = state.update(Message::Folder(Some(FolderId(1))));
    let _ = state.update(Message::Folder(Some(FolderId(1))));
    state.leave_folder();
    assert_eq!(sent(&mut state), [Some(FolderId(1)), None]);
}

#[test]
fn an_empty_list_says_why() {
    let query = |filter| RoomListQuery {
        filter,
        folder: Some(FolderId(1)),
        ..RoomListQuery::default()
    };
    let all = query(RoomListFilter::All);
    let mut unread = folder(1);
    unread.fill.unread_only = true;
    for (folder, rooms, query, said) in [
        (folder(1), 0, &all, Some("This folder is empty")),
        (unread, 2, &all, Some("Nothing unread in this folder")),
        (
            folder(1),
            2,
            &query(RoomListFilter::People),
            Some("No room of this folder matches the filter"),
        ),
        // The rooms are on their way.
        (folder(1), 2, &all, None),
    ] {
        let folders = with(vec![folder.clone()], rooms);
        let view = empty(&folders, &folder, query);
        assert_eq!(view.is_some(), said.is_some());
        if let (Some(view), Some(said)) = (view, said) {
            assert!(iced_test::simulator(view).find(said).is_ok(), "{said}");
        }
    }
}

#[test]
fn the_folder_shown_survives_a_diff_and_not_an_account_switch() {
    let mut state = State::default();
    let _ = state.update(Message::Folder(Some(FolderId(1))));
    let _ = state.on_diff(ListDiff::Clear);
    assert_eq!(state.query().folder, Some(FolderId(1)));
    state.reset_for_account();
    assert_eq!(state.query().folder, None);
}
