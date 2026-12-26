use matrix_sdk::ruma::RoomId as SdkRoomId;
use serde_json::json;

use super::*;
use crate::api::extras::ModEvt;
use crate::api::{Command, ErrorKind, ExtrasCmd, ExtrasEvt};
use crate::calls::test_support::serve_sync;
use crate::extras::extras_test::{LoggedIn, logged_in};

const OLD: &str = "!old:localhost";
const NEW: &str = "!new:localhost";
const TEAM: &str = "!team:localhost";

fn mod_event(event: &Event) -> Option<&RoomFoldersEvt> {
    match event {
        Event::Extras(ExtrasEvt::Mod(ModEvt::RoomFolders(event))) => Some(event),
        _ => None,
    }
}

fn listed_in(answer: Event) -> Listed {
    match mod_event(&answer) {
        Some(RoomFoldersEvt::Folders {
            folders,
            labels,
            rooms,
            ..
        }) => (folders.clone(), labels.clone(), rooms.clone()),
        _ => panic!("expected the folders, got {answer:?}"),
    }
}

fn error_in(answer: &Event) -> &ErrorKind {
    match answer {
        Event::Error { kind, .. } => kind,
        _ => panic!("expected an error, got {answer:?}"),
    }
}

async fn ready() -> LoggedIn {
    let mut account = logged_in().await;
    account
        .pushed(|event| matches!(mod_event(event), Some(RoomFoldersEvt::Folders { .. })))
        .await;
    account.turn_on(FeatureId::RoomFolders).await;
    account
}

fn draft(name: &str, add: &[&str]) -> FolderDraft {
    FolderDraft {
        name: name.into(),
        add: add.iter().map(|room| RoomId::from(*room)).collect(),
        ..FolderDraft::default()
    }
}

async fn save_new(account: &mut LoggedIn, draft: FolderDraft) -> Event {
    account
        .send(|request| RoomFoldersCmd::SaveFolder {
            request,
            folder: None,
            draft,
        })
        .await
}

async fn list(account: &mut LoggedIn) -> Listed {
    listed_in(
        account
            .send(|request| RoomFoldersCmd::List { request })
            .await,
    )
}

fn names(folders: &[Folder]) -> Vec<&str> {
    folders.iter().map(|folder| folder.name.as_str()).collect()
}

/// The rules the room list gets.
fn published(account: &LoggedIn) -> Vec<Arc<FolderRule>> {
    account.ctx.folders().borrow().rules.clone()
}

fn holds(rule: &FolderRule, room: &str) -> bool {
    rule.inside.iter().any(|inside| inside == room)
}

#[tokio::test]
async fn folders_are_saved_moved_and_deleted() {
    let mut account = ready().await;
    save_new(&mut account, draft("  Work ", &[TEAM])).await;
    let (folders, ..) = listed_in(save_new(&mut account, draft("Home", &[])).await);
    assert_eq!(names(&folders), ["Work", "Home"]);
    assert!(holds(&published(&account)[0], TEAM));

    for (name, why) in [("", "empty"), (" work", "taken"), (&"x".repeat(61), "long")] {
        let answer = save_new(&mut account, draft(name, &[])).await;
        assert_eq!(error_in(&answer), &ErrorKind::Forbidden, "{why}");
    }

    let home = folders[1].id;
    let moved = account
        .send(|request| RoomFoldersCmd::MoveFolder {
            request,
            folder: home,
            up: true,
        })
        .await;
    assert_eq!(names(&listed_in(moved).0), ["Home", "Work"]);

    let work = folders[0].id;
    let deleted = account
        .send(|request| RoomFoldersCmd::DeleteFolder {
            request,
            folder: work,
        })
        .await;
    assert_eq!(names(&listed_in(deleted).0), ["Home"]);
    // Its rooms went with it, and its ID is not given to the next folder.
    let (folders, ..) = listed_in(save_new(&mut account, draft("Work", &[])).await);
    assert_ne!(folders[1].id, work);
    assert!(published(&account)[1].inside.is_empty());
}

#[tokio::test]
async fn a_refused_save_changes_nothing() {
    let mut account = ready().await;
    save_new(&mut account, draft("Work", &[])).await;
    let answer = account
        .send(|request| RoomFoldersCmd::PutInFolder {
            request,
            room: RoomId::from(TEAM),
            folder: FolderId(99),
            inside: true,
        })
        .await;
    assert_eq!(error_in(&answer), &ErrorKind::NotFound);
    assert!(published(&account)[0].inside.is_empty());
}

#[tokio::test]
async fn a_room_taken_out_stays_out_only_of_a_folder_that_fills_itself() {
    let mut account = ready().await;
    let labelled = account
        .send(|request| RoomFoldersCmd::AddLabel {
            request,
            room: RoomId::from(TEAM),
            name: "urgent".into(),
        })
        .await;
    let (_, labels, rooms) = listed_in(labelled);
    assert_eq!(rooms[0].labels, [labels[0].id]);
    let label = labels[0].id;
    let mut filled = draft("Urgent", &[]);
    filled.fill.labels = vec![label];
    save_new(&mut account, filled).await;
    let (folders, ..) = listed_in(save_new(&mut account, draft("Plain", &[TEAM])).await);
    assert_eq!(published(&account)[0].labelled.len(), 1);

    for folder in &folders {
        let folder = folder.id;
        account
            .send(|request| RoomFoldersCmd::PutInFolder {
                request,
                room: RoomId::from(TEAM),
                folder,
                inside: false,
            })
            .await;
    }
    let rules = published(&account);
    assert_eq!((rules[0].outside.len(), rules[1].outside.len()), (1, 0));

    // The same name, whatever the case, is the same label.
    let again = account
        .send(|request| RoomFoldersCmd::AddLabel {
            request,
            room: RoomId::from(OLD),
            name: "Urgent".into(),
        })
        .await;
    assert_eq!(listed_in(again).1.len(), 1);
    assert_eq!(published(&account)[0].labelled.len(), 2);

    // Deleting the label empties the folder, which stays.
    let deleted = account
        .send(|request| RoomFoldersCmd::DeleteLabel { request, label })
        .await;
    let (folders, labels, rooms) = listed_in(deleted);
    assert!(labels.is_empty() && rooms.is_empty() && folders[0].fill.labels.is_empty());
    assert!(published(&account)[0].labelled.is_empty());
}

#[tokio::test]
async fn switched_off_the_list_is_the_usual_one_and_the_folders_are_kept() {
    let mut account = ready().await;
    save_new(&mut account, draft("Work", &[TEAM])).await;
    account
        .send(|request| {
            Command::Extras(ExtrasCmd::SetFeature {
                request,
                feature: FeatureId::RoomFolders,
                enabled: false,
            })
        })
        .await;
    assert!(published(&account).is_empty());
    let refused = save_new(&mut account, draft("Other", &[])).await;
    assert!(matches!(refused, Event::Error { .. }));
    assert_eq!(names(&list(&mut account).await.0), ["Work"]);
    account.turn_on(FeatureId::RoomFolders).await;
    assert!(holds(&published(&account)[0], TEAM));
}

#[tokio::test]
async fn logout_shows_nothing_and_login_brings_the_folders_back() {
    let mut account = ready().await;
    save_new(&mut account, draft("Work", &[TEAM])).await;
    account.log_out();
    account
        .pushed(|event| {
            matches!(mod_event(event), Some(RoomFoldersEvt::Folders { request: None, folders, .. })
                if folders.is_empty())
        })
        .await;
    assert!(published(&account).is_empty());
    account.log_in().await;
    account
        .pushed(|event| {
            matches!(mod_event(event), Some(RoomFoldersEvt::Folders { request: None, folders, .. })
                if folders.len() == 1)
        })
        .await;
    assert!(holds(&published(&account)[0], TEAM));
}

#[tokio::test]
async fn an_upgraded_room_gives_its_place_once_the_new_one_is_joined() {
    let mut account = ready().await;
    let client = account.ctx.client().unwrap();
    save_new(&mut account, draft("Work", &[OLD])).await;
    account
        .send(|request| RoomFoldersCmd::AddLabel {
            request,
            room: RoomId::from(OLD),
            name: "urgent".into(),
        })
        .await;
    let tombstone = json!({
        "type": "m.room.tombstone", "state_key": "", "event_id": "$gone", "sender": "@a:localhost",
        "origin_server_ts": 1, "content": {"body": "moved", "replacement_room": NEW},
    });
    let upgraded = json!({"next_batch": "u", "rooms": {"join": {OLD: {
        "state": {"events": [tombstone]},
        "timeline": {"events": [], "limited": false, "prev_batch": "p"},
    }}}});
    serve_sync(&account.server, &client, upgraded).await;
    // The new room is not joined: its folder would be empty.
    tokio::time::sleep(GATHER * 2).await;
    assert!(holds(&published(&account)[0], OLD));

    let new = <&SdkRoomId>::try_from(NEW).unwrap();
    account.server.sync_joined_room(&client, new).await;
    let pushed = account
        .pushed(|event| {
            matches!(
                mod_event(event),
                Some(RoomFoldersEvt::Folders { request: None, .. })
            )
        })
        .await;
    assert_eq!(listed_in(pushed).2[0].room.as_str(), NEW);
    let rule = &published(&account)[0];
    assert!(holds(rule, NEW) && !holds(rule, OLD));
}

#[tokio::test]
async fn rooms_to_choose_leave_out_the_hidden_ones() {
    let mut account = ready().await;
    let client = account.ctx.client().unwrap();
    for room in [OLD, NEW, TEAM] {
        let room = <&SdkRoomId>::try_from(room).unwrap();
        account.server.sync_joined_room(&client, room).await;
    }
    let (folders, ..) = listed_in(save_new(&mut account, draft("Work", &[TEAM])).await);
    account
        .ctx
        .set_hidden_rooms([RoomId::from(OLD)].into_iter().collect());
    let answer = account
        .send(|request| RoomFoldersCmd::GetChoices {
            request,
            folder: Some(folders[0].id),
            search: FolderText::default(),
        })
        .await;
    let Some(RoomFoldersEvt::Choices { rooms, more, .. }) = mod_event(&answer) else {
        panic!("expected the choices, got {answer:?}");
    };
    let shown: Vec<_> = rooms.iter().map(|r| (r.room.as_str(), r.inside)).collect();
    assert_eq!(shown, [(TEAM, true), (NEW, false)]);
    assert!(!more);
    let answer = account
        .send(|request| RoomFoldersCmd::GetRoom {
            request,
            room: RoomId::from(TEAM),
        })
        .await;
    assert!(
        matches!(mod_event(&answer), Some(RoomFoldersEvt::RoomIn { folders: held, .. })
            if *held == [folders[0].id])
    );
}
