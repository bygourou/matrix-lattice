use core_api::ExtrasCmd;
use core_api::extras::{ModCmd, RoomLabels};

use super::*;

const WORK: FolderId = FolderId(1);
const HOME: FolderId = FolderId(2);
const URGENT: LabelId = LabelId(1);

fn team() -> RoomId {
    RoomId::from("!team:b.c")
}

fn folder(id: FolderId, name: &str) -> Folder {
    Folder {
        id,
        name: name.into(),
        fill: FolderFill::default(),
    }
}

fn give(state: &mut State, request: Option<RequestId>, folders: Vec<Folder>) {
    state.on_event(
        &RoomFoldersEvt::Folders {
            request,
            folders,
            labels: vec![Label {
                id: URGENT,
                name: "Urgent".into(),
            }],
            rooms: vec![RoomLabels {
                room: team(),
                labels: vec![URGENT],
            }],
        }
        .into(),
    );
}

fn give_count(state: &mut State, rooms: u64) {
    let counts = vec![FolderCount {
        id: WORK,
        rooms,
        unread: 0,
        highlights: 0,
        dot: false,
    }];
    state.on_event(&RoomFoldersEvt::Counts { counts }.into());
}

/// The commands sent so far.
fn sent(state: &mut State) -> Vec<RoomFoldersCmd> {
    let commands = state.take_outbox().into_iter();
    commands
        .map(|command| match command {
            Command::Extras(ExtrasCmd::Mod(ModCmd::RoomFolders(command))) => command,
            _ => panic!("the mod only sends its own commands"),
        })
        .collect()
}

fn refuse(state: &mut State, request: RequestId) {
    state.on_event(&Event::Error {
        area: Area::Extras,
        request: Some(request),
        kind: core_api::ErrorKind::Network,
    });
}

/// The mod switched on, with the folder Work.
fn ready() -> State {
    let mut state = State::default();
    state.feature_changed(true);
    let [RoomFoldersCmd::List { request }] = sent(&mut state)[..] else {
        panic!("the folders are read once");
    };
    give(&mut state, Some(request), vec![folder(WORK, "Work")]);
    state
}

fn say(state: &mut State, messages: impl IntoIterator<Item = Message>) {
    for message in messages {
        state.apply(message);
    }
}

#[test]
fn off_shows_no_folder_and_keeps_none_after_a_reset() {
    let mut state = ready();
    assert_eq!(state.folders().len(), 1);
    state.feature_changed(false);
    assert!(!state.ready() && state.folders().is_empty() && state.folder(WORK).is_none());
    state.reset();
    state.feature_changed(true);
    assert!(!state.ready(), "the folders of the other account are gone");
}

#[test]
fn a_new_folder_takes_the_room_of_the_menu() {
    let mut state = ready();
    say(
        &mut state,
        [
            Message::OpenRoom(team()),
            Message::NewFolder(" work ".into()),
            Message::CreateForRoom,
        ],
    );
    let commands = sent(&mut state);
    assert!(
        matches!(&commands[..], [RoomFoldersCmd::GetRoom { .. }]),
        "a name already taken is not sent: {commands:?}"
    );
    say(
        &mut state,
        [Message::NewFolder("Home".into()), Message::CreateForRoom],
    );
    let [
        RoomFoldersCmd::SaveFolder {
            request,
            folder: None,
            draft,
        },
    ] = &sent(&mut state)[..]
    else {
        panic!("the folder is created");
    };
    assert_eq!(draft.add, [team()]);
    give(
        &mut state,
        Some(*request),
        vec![folder(WORK, "Work"), folder(HOME, "Home")],
    );
    let Some(Dialog::Room(panel)) = &state.dialog else {
        panic!("the dialog stays");
    };
    assert!(panel.new_folder.is_empty());
    assert!(matches!(
        &sent(&mut state)[..],
        [RoomFoldersCmd::GetRoom { .. }]
    ));
}

#[test]
fn a_refused_tick_is_read_again() {
    let mut state = ready();
    say(&mut state, [Message::OpenRoom(team())]);
    let [RoomFoldersCmd::GetRoom { request, .. }] = sent(&mut state)[..] else {
        panic!("the folders of the room are read");
    };
    let room_in = |request| {
        Event::from(RoomFoldersEvt::RoomIn {
            request,
            room: team(),
            name: "Team".into(),
            folders: Vec::new(),
        })
    };
    state.on_event(&room_in(request));
    assert_eq!(state.dialog_title(), "Folders and labels of Team");
    say(&mut state, [Message::Put(WORK, true)]);
    let inside = |state: &State| match &state.dialog {
        Some(Dialog::Room(panel)) => panel.inside.clone(),
        _ => None,
    };
    assert_eq!(inside(&state), Some(vec![WORK]), "ticked at once");
    let [RoomFoldersCmd::PutInFolder { request, .. }] = sent(&mut state)[..] else {
        panic!("the change is sent");
    };
    refuse(&mut state, request);
    let [RoomFoldersCmd::GetRoom { request, .. }] = sent(&mut state)[..] else {
        panic!("the folders of the room are read again");
    };
    state.on_event(&room_in(request));
    assert_eq!(inside(&state), Some(Vec::new()));
}

#[test]
fn the_editor_saves_only_what_was_ticked_and_shows_a_new_folder() {
    let mut state = ready();
    let other = RoomId::from("!other:b.c");
    say(
        &mut state,
        [
            Message::Edit(None),
            Message::Save,
            Message::Name("Home".into()),
            Message::Tick(team(), true),
            Message::Tick(other.clone(), true),
            Message::Search("x".into()),
            Message::Tick(other.clone(), false),
            Message::FillPeople(true),
            Message::Save,
            Message::Save,
        ],
    );
    let commands = sent(&mut state);
    let saves: Vec<_> = commands
        .iter()
        .filter_map(|command| match command {
            RoomFoldersCmd::SaveFolder { request, draft, .. } => Some((*request, draft)),
            _ => None,
        })
        .collect();
    let [(request, draft)] = saves[..] else {
        panic!("saved once: {commands:?}");
    };
    assert_eq!(
        (&draft.add[..], &draft.remove[..]),
        (&[team()][..], &[other][..])
    );
    assert!(draft.fill.people);
    state.take_intents();
    give(
        &mut state,
        Some(request),
        vec![folder(WORK, "Work"), folder(HOME, "Home")],
    );
    let intents = state.take_intents();
    assert!(
        matches!(
            &intents[..],
            [Intent::ShowFolder(HOME), Intent::CloseOverlay]
        ),
        "{intents:?}"
    );
}

#[test]
fn a_failed_save_keeps_what_was_typed() {
    let mut state = ready();
    say(
        &mut state,
        [
            Message::Edit(Some(WORK)),
            Message::Name("Job".into()),
            Message::Save,
        ],
    );
    let commands = sent(&mut state);
    let Some(RoomFoldersCmd::SaveFolder { request, .. }) = commands.last() else {
        panic!("saved: {commands:?}");
    };
    refuse(&mut state, *request);
    let Some(Dialog::Edit(editor)) = &state.dialog else {
        panic!("the editor stays");
    };
    assert!(editor.failed && editor.saving.is_none() && editor.name == "Job");
}

#[test]
fn a_delete_asks_only_when_something_is_lost() {
    let deletes = |state: &mut State| {
        say(state, [Message::Edit(Some(WORK)), Message::Delete]);
        sent(state)
            .iter()
            .any(|command| matches!(command, RoomFoldersCmd::DeleteFolder { .. }))
    };
    let mut state = ready();
    give_count(&mut state, 0);
    assert!(deletes(&mut state), "an empty folder goes at once");
    give_count(&mut state, 2);
    assert!(!deletes(&mut state));
    say(&mut state, [Message::ConfirmDelete]);
    assert!(matches!(
        &sent(&mut state)[..],
        [RoomFoldersCmd::DeleteFolder { .. }]
    ));

    // A label on a room asks too.
    say(&mut state, [Message::DeleteLabel(URGENT)]);
    assert!(sent(&mut state).is_empty());
    say(&mut state, [Message::ConfirmDeleteLabel(URGENT)]);
    assert!(matches!(
        &sent(&mut state)[..],
        [RoomFoldersCmd::DeleteLabel { .. }]
    ));
}

#[test]
fn an_older_search_never_replaces_the_last_one() {
    let mut state = ready();
    say(
        &mut state,
        [Message::Edit(None), Message::Search("te".into())],
    );
    let requests: Vec<_> = sent(&mut state)
        .iter()
        .filter_map(|command| match command {
            RoomFoldersCmd::GetChoices { request, .. } => Some(*request),
            _ => None,
        })
        .collect();
    let answer = |request, more| {
        Event::from(RoomFoldersEvt::Choices {
            request,
            rooms: Vec::new(),
            more,
            spaces: Vec::new(),
        })
    };
    state.on_event(&answer(requests[1], false));
    state.on_event(&answer(requests[0], true));
    let Some(Dialog::Edit(editor)) = &state.dialog else {
        panic!("the editor is open");
    };
    assert!(!editor.choices.as_ref().unwrap().more);
}

#[test]
fn debug_hides_the_typed_names() {
    let shown = format!("{:?}", Message::Name("Divorce".into()));
    assert!(!shown.contains("Divorce"), "{shown}");
}
