use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use matrix_sdk::notification_settings::RoomNotificationMode;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use serde_json::{Value, json};
use tokio::sync::broadcast;
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

use super::*;
use crate::api::extras::{ExtrasEvt, FolderCount, ModEvt, RoomFoldersEvt};
use crate::api::rooms::{RoomListFilter, RoomListQuery, RoomSummary, SpaceScope};
use crate::api::{Event, ListDiff, ListKey, ListStream, ListSubscription, RoomsCmd, list_channel};
use crate::calls::test_support::serve_sync;
use crate::ctx::{AreaHandler, CoreCtx};
use crate::rooms::RoomsHandler;
use crate::rooms::state::ThreadUnread;
use crate::test_util;

const WORK: FolderId = FolderId(1);
const ALL: FolderId = FolderId(2);
const TEAM: &str = "!team:b.c";
const PLANS: &str = "!plans:b.c";
const LUNCH: &str = "!lunch:b.c";
const BOB: &str = "!bob:b.c";
const SPACE: &str = "!space:b.c";
const INVITE: &str = "!invite:b.c";

fn ids(rooms: &[&str]) -> HashSet<OwnedRoomId> {
    rooms
        .iter()
        .map(|room| OwnedRoomId::try_from(*room).unwrap())
        .collect()
}

/// A folder with `rooms` put in it by hand.
fn folder(id: FolderId, rooms: &[&str]) -> FolderRule {
    FolderRule {
        id,
        inside: ids(rooms),
        outside: HashSet::new(),
        labelled: HashSet::new(),
        people: false,
        space: None,
        unread_only: false,
    }
}

/// A joined room with its unread messages and mentions, as the server counts them.
fn joined(room: &str, unread: u64, mentions: u64) -> Value {
    json!({
        "state": {"events": [state(room, "m.room.name", "", json!({"name": room}))]},
        "timeline": {"events": [], "limited": false, "prev_batch": "p"},
        "unread_notifications": {"notification_count": unread, "highlight_count": mentions},
    })
}

fn state(room: &str, kind: &str, key: &str, content: Value) -> Value {
    let stem = room.trim_start_matches('!').replace([':', '.'], "_");
    json!({
        "type": kind,
        "state_key": key,
        "event_id": format!("${kind}_{stem}"),
        "sender": "@alice:b.c",
        "origin_server_ts": 1,
        "content": content,
    })
}

/// The answers of the server to the next syncs. With none left, a sync brings nothing.
type Answers = Arc<Mutex<VecDeque<Value>>>;

async fn serve(server: &MatrixMockServer, answers: &Answers) {
    server.mock_versions().ok().mount().await;
    let answers = Arc::clone(answers);
    let count = AtomicU64::new(0);
    Mock::given(method("GET"))
        .and(path("/_matrix/client/v3/sync"))
        .respond_with(move |_: &wiremock::Request| {
            let mut body = answers.lock().unwrap().pop_front().unwrap_or(json!({}));
            body["next_batch"] = json!(format!("s{}", count.fetch_add(1, Ordering::SeqCst)));
            ResponseTemplate::new(200)
                .set_delay(Duration::from_millis(20))
                .set_body_json(body)
        })
        .mount(server.server())
        .await;
}

/// The room list and the badges of an account, over the sync answers a test gives.
struct World {
    _server: MatrixMockServer,
    /// The sync answers to come, which the app's own sync loop asks for.
    answers: Answers,
    client: Client,
    ctx: CoreCtx,
    handler: RoomsHandler,
    stream: ListStream<RoomSummary>,
    list: Vec<RoomSummary>,
    events: broadcast::Receiver<Event>,
    _dir: tempfile::TempDir,
}

impl World {
    /// Shows the folder `WORK` of `rules` after a first sync of `join`.
    async fn new(join: Value, rules: Vec<FolderRule>) -> Self {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        serve_sync(
            &server,
            &client,
            json!({"next_batch": "a", "rooms": {"join": join}}),
        )
        .await;
        let answers = Answers::default();
        serve(&server, &answers).await;
        let dir = tempfile::tempdir().unwrap();
        let (sender, events) = broadcast::channel(1024);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), sender);
        ctx.set_client(Some(client.clone()));
        let handler = RoomsHandler::default();
        let (sink, stream) = list_channel::<RoomSummary>(256);
        let world = Self {
            _server: server,
            answers,
            client,
            ctx,
            handler,
            stream,
            list: Vec::new(),
            events,
            _dir: dir,
        };
        world.publish(rules);
        world.show(Some(WORK), RoomListFilter::All).await;
        let subscription = ListSubscription::new(ListKey::RoomList, sink);
        world.handler.subscribe_list(subscription, &world.ctx).await;
        // The tests publish the unread threads themselves.
        world.ctx.abort_task(crate::rooms::THREAD_UNREAD_TASK);
        world
    }

    fn publish(&self, rules: Vec<FolderRule>) {
        self.ctx.set_folders(Folders {
            owner: self.client.user_id().unwrap().to_string(),
            rules: rules.into_iter().map(Arc::new).collect(),
        });
    }

    async fn show(&self, folder: Option<FolderId>, filter: RoomListFilter) {
        let query = RoomListQuery {
            filter,
            folder,
            ..RoomListQuery::default()
        };
        self.handler
            .handle(RoomsCmd::SetRoomListQuery(query), &self.ctx)
            .await;
    }

    fn sync(&self, rooms: Value) {
        self.answer(json!({"rooms": rooms}));
    }

    fn answer(&self, body: Value) {
        self.answers.lock().unwrap().push_back(body);
    }

    /// The rooms on screen, as the timeline area publishes them.
    fn open(&self, room: &str) {
        self.ctx
            .set_timeline_rooms(BTreeSet::from([api::RoomId::from(room)]));
    }

    /// Waits until the list shows exactly `rooms`. Returns the diffs that led there.
    async fn lists(&mut self, rooms: &[&str]) -> Vec<ListDiff<RoomSummary>> {
        let mut wanted: Vec<&str> = rooms.to_vec();
        wanted.sort_unstable();
        let mut diffs = Vec::new();
        loop {
            let mut shown: Vec<&str> = self.list.iter().map(|room| room.id.as_str()).collect();
            shown.sort_unstable();
            if shown == wanted {
                return diffs;
            }
            let shown = format!("{shown:?}");
            let diff = tokio::time::timeout(Duration::from_secs(10), self.stream.next())
                .await
                .unwrap_or_else(|_| panic!("wanted {wanted:?}, the list shows {shown}"))
                .expect("the list ended");
            diff.clone().apply(&mut self.list).unwrap();
            diffs.push(diff);
        }
    }

    /// Waits until the badge of `folder` is `(rooms, unread, highlights, dot)`.
    async fn counts(&mut self, folder: FolderId, wanted: (u64, u64, u64, bool)) {
        let mut last = None;
        let found = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let event = self.events.recv().await.expect("the events ended");
                let Event::Extras(ExtrasEvt::Mod(ModEvt::RoomFolders(RoomFoldersEvt::Counts {
                    counts,
                }))) = event
                else {
                    continue;
                };
                last = counts.into_iter().find(|count| count.id == folder);
                if last.is_some_and(|count| shown(&count) == wanted) {
                    return;
                }
            }
        })
        .await;
        assert!(found.is_ok(), "wanted {wanted:?}, got {last:?}");
    }
}

fn shown(count: &FolderCount) -> (u64, u64, u64, bool) {
    (count.rooms, count.unread, count.highlights, count.dot)
}

#[tokio::test]
async fn a_folder_lists_its_rooms_wherever_they_are() {
    // PLANS is in a space, so Home leaves it out: its folder shows it all the same.
    let mut space = joined(SPACE, 0, 0);
    space["state"]["events"] = json!([
        state(
            SPACE,
            "m.room.create",
            "",
            json!({"creator": "@alice:b.c", "type": "m.space"})
        ),
        state(SPACE, "m.space.child", PLANS, json!({"via": ["b.c"]})),
    ]);
    let join = json!({TEAM: joined(TEAM, 0, 0), PLANS: joined(PLANS, 0, 0),
        LUNCH: joined(LUNCH, 0, 0), SPACE: space});
    let in_space = FolderRule {
        space: Some(OwnedRoomId::try_from(SPACE).unwrap()),
        ..folder(ALL, &[])
    };
    let mut world = World::new(join, vec![folder(WORK, &[TEAM, PLANS]), in_space]).await;
    world.lists(&[TEAM, PLANS]).await;

    // Another space changes nothing while the folder is shown.
    let scope = SpaceScope::Space(api::RoomId::from(SPACE));
    world
        .handler
        .handle(RoomsCmd::SetSpaceScope { scope }, &world.ctx)
        .await;
    world.show(Some(ALL), RoomListFilter::All).await;
    world.lists(&[PLANS]).await;

    // Leaving the folder shows the space again, and so does a folder that is gone.
    world.publish(Vec::new());
    world.show(Some(ALL), RoomListFilter::All).await;
    world.lists(&[PLANS]).await;
    let home = SpaceScope::Home {
        show_all_rooms: false,
    };
    world
        .handler
        .handle(RoomsCmd::SetSpaceScope { scope: home }, &world.ctx)
        .await;
    world.lists(&[TEAM, LUNCH]).await;
}

#[tokio::test]
async fn a_folder_combines_with_the_filters_and_the_hidden_rooms() {
    let join = json!({TEAM: joined(TEAM, 3, 1), PLANS: joined(PLANS, 0, 0),
        LUNCH: joined(LUNCH, 5, 0)});
    let mut world = World::new(join, vec![folder(WORK, &[TEAM, PLANS, LUNCH])]).await;
    world.lists(&[TEAM, PLANS, LUNCH]).await;
    world.counts(WORK, (3, 8, 1, false)).await;

    world.show(Some(WORK), RoomListFilter::Unread).await;
    world.lists(&[TEAM, LUNCH]).await;

    // A hidden room is neither listed nor counted.
    world
        .ctx
        .set_hidden_rooms(BTreeSet::from([api::RoomId::from(LUNCH)]));
    world.lists(&[TEAM]).await;
    world.counts(WORK, (2, 3, 1, false)).await;
}

#[tokio::test]
async fn badges_follow_mutes_invites_threads_and_leaves() {
    let join = json!({TEAM: joined(TEAM, 3, 1), PLANS: joined(PLANS, 2, 0)});
    let mut world = World::new(join, vec![folder(WORK, &[TEAM, PLANS, INVITE])]).await;
    // Another folder is shown: the badge does not depend on the list.
    world.show(None, RoomListFilter::People).await;
    world.counts(WORK, (2, 5, 1, false)).await;

    let team = world.client.get_room(ids(&[TEAM]).iter().next().unwrap());
    team.unwrap()
        .update_cached_user_defined_notification_mode(RoomNotificationMode::Mute);
    world.sync(json!({"join": {TEAM: joined(TEAM, 4, 1)}}));
    world.counts(WORK, (2, 2, 0, false)).await;

    world
        .handler
        .state
        .thread_unread
        .send_replace(Arc::new(ThreadUnread {
            rows: Vec::new(),
            rooms: BTreeSet::from([api::RoomId::from(TEAM)]),
        }));
    world.counts(WORK, (2, 2, 0, true)).await;
    world
        .handler
        .state
        .thread_unread
        .send_replace(Arc::default());
    world.counts(WORK, (2, 2, 0, false)).await;

    let invite = json!({"invite_state": {"events": [
        state(INVITE, "m.room.name", "", json!({"name": "Invited"}))]}});
    world.sync(json!({"invite": {INVITE: invite}}));
    world.counts(WORK, (3, 2, 0, true)).await;

    let left = json!({"state": {"events": []}, "timeline": {"events": [], "limited": false}});
    world.sync(json!({"leave": {INVITE: left, PLANS: left}}));
    world.counts(WORK, (1, 0, 0, false)).await;

    // Joined again: the room is back in its folder.
    world.sync(json!({"join": {PLANS: joined(PLANS, 1, 0)}}));
    world.counts(WORK, (2, 1, 0, false)).await;
}

#[tokio::test]
async fn people_fill_a_folder_but_not_with_the_rooms_taken_out() {
    let join =
        json!({TEAM: joined(TEAM, 0, 0), BOB: joined(BOB, 1, 0), LUNCH: joined(LUNCH, 1, 0)});
    let people = FolderRule {
        people: true,
        labelled: ids(&[TEAM, LUNCH]),
        outside: ids(&[LUNCH]),
        ..folder(WORK, &[])
    };
    let mut world = World::new(join, vec![people]).await;
    world.lists(&[TEAM]).await;
    // Bob becomes a direct message: the list and the badge follow.
    let body = json!({"account_data": {"events": [
        {"type": "m.direct", "content": {"@bob:b.c": [BOB]}}]}});
    world.answer(body);
    world.lists(&[TEAM, BOB]).await;
    world.counts(WORK, (2, 1, 0, false)).await;
}

#[tokio::test]
async fn the_room_being_read_stays_in_a_folder_of_unread_rooms() {
    let join = json!({TEAM: joined(TEAM, 3, 0), PLANS: joined(PLANS, 2, 0),
        LUNCH: joined(LUNCH, 0, 0), BOB: joined(BOB, 9, 0)});
    let unread = FolderRule {
        unread_only: true,
        ..folder(WORK, &[TEAM, PLANS, LUNCH])
    };
    let mut world = World::new(join, vec![unread]).await;
    world.lists(&[TEAM, PLANS]).await;

    // Read while it is open: it stays. The badge says it is read, and LUNCH comes by itself.
    world.open(TEAM);
    world.sync(json!({"join": {TEAM: joined(TEAM, 0, 0), LUNCH: joined(LUNCH, 1, 0)}}));
    let mut diffs = world.lists(&[TEAM, PLANS, LUNCH]).await;
    world.counts(WORK, (3, 3, 0, false)).await;

    // Another room is opened: the one left goes, since it was read.
    world.open(PLANS);
    diffs.extend(world.lists(&[PLANS, LUNCH]).await);
    // Unread threads bring it back.
    world
        .handler
        .state
        .thread_unread
        .send_replace(Arc::new(ThreadUnread {
            rows: Vec::new(),
            rooms: BTreeSet::from([api::RoomId::from(TEAM)]),
        }));
    diffs.extend(world.lists(&[TEAM, PLANS, LUNCH]).await);
    assert!(
        !diffs.iter().any(|diff| matches!(diff, ListDiff::Reset(_))),
        "the list was sent again: {diffs:?}"
    );
}

#[tokio::test]
async fn an_invite_shows_in_a_folder_of_unread_rooms() {
    let unread = FolderRule {
        unread_only: true,
        ..folder(WORK, &[TEAM, INVITE])
    };
    let mut world = World::new(json!({TEAM: joined(TEAM, 0, 0)}), vec![unread]).await;
    let invite = json!({"invite_state": {"events": [
        state(INVITE, "m.room.name", "", json!({"name": "Invited"}))]}});
    world.sync(json!({"invite": {INVITE: invite}}));
    world.lists(&[INVITE]).await;
    world.counts(WORK, (2, 0, 0, true)).await;
}

#[tokio::test]
async fn a_room_hidden_while_changes_are_gathered_leaves_the_badge() {
    let join = json!({TEAM: joined(TEAM, 3, 0), LUNCH: joined(LUNCH, 5, 0)});
    let mut world = World::new(join, vec![folder(WORK, &[TEAM, LUNCH])]).await;
    world.counts(WORK, (2, 8, 0, false)).await;
    world
        .handler
        .state
        .thread_unread
        .send_replace(Arc::new(ThreadUnread {
            rows: Vec::new(),
            rooms: BTreeSet::from([api::RoomId::from(TEAM)]),
        }));
    tokio::time::sleep(Duration::from_millis(15)).await;
    world
        .ctx
        .set_hidden_rooms(BTreeSet::from([api::RoomId::from(LUNCH)]));
    world.counts(WORK, (1, 3, 0, true)).await;
}

#[tokio::test]
async fn counts_of_replaced_folders_are_dropped() {
    let join = json!({TEAM: joined(TEAM, 1, 0)});
    let mut world = World::new(join, vec![folder(WORK, &[TEAM])]).await;
    world.counts(WORK, (1, 1, 0, false)).await;
    let old = world.ctx.folders().borrow().clone();
    world.ctx.clear_folders();
    let late = FolderCount {
        id: WORK,
        rooms: 9,
        unread: 9,
        highlights: 0,
        dot: false,
    };
    world.ctx.set_folder_counts(&old, vec![late]);
    world.ctx.resend_folder_counts();
    while let Ok(event) = world.events.try_recv() {
        if let Event::Extras(ExtrasEvt::Mod(ModEvt::RoomFolders(RoomFoldersEvt::Counts {
            counts,
        }))) = event
        {
            assert!(counts.is_empty(), "{counts:?}");
        }
    }
}

#[tokio::test]
async fn only_a_change_of_the_folder_shown_sends_the_list_again() {
    let join = json!({TEAM: joined(TEAM, 0, 0), PLANS: joined(PLANS, 0, 0)});
    let mut world = World::new(join, vec![folder(WORK, &[TEAM]), folder(ALL, &[])]).await;
    world.lists(&[TEAM]).await;
    world.publish(vec![folder(WORK, &[TEAM]), folder(ALL, &[PLANS])]);
    world.publish(vec![folder(ALL, &[PLANS]), folder(WORK, &[TEAM, PLANS])]);
    let diffs = world.lists(&[TEAM, PLANS]).await;
    let resets = diffs.iter().filter(|d| matches!(d, ListDiff::Reset(_)));
    assert_eq!(resets.count(), 1, "{diffs:?}");
}

#[tokio::test]
async fn folders_of_another_account_are_not_read() {
    let mut world = World::new(
        json!({TEAM: joined(TEAM, 1, 0)}),
        vec![folder(WORK, &[TEAM])],
    )
    .await;
    world.counts(WORK, (1, 1, 0, false)).await;
    let folders = Folders {
        owner: "@someone.else:b.c".to_owned(),
        rules: vec![Arc::new(folder(WORK, &[]))],
    };
    assert!(folders.of(&world.client).is_empty());
    world.ctx.set_folders(folders);
    let event = test_util::await_event(&mut world.events, Duration::from_secs(5), |event| {
        matches!(event, Event::Extras(ExtrasEvt::Mod(ModEvt::RoomFolders(
            RoomFoldersEvt::Counts { counts }))) if counts.is_empty())
    })
    .await;
    assert!(event.is_some(), "the badges of the first account are left");
}

#[tokio::test]
async fn thousands_of_rooms_are_filtered_and_counted_quickly() {
    const ROOMS: usize = 5000;
    let names: Vec<String> = (0..ROOMS).map(|n| format!("!room{n}:b.c")).collect();
    let join: serde_json::Map<String, Value> = names
        .iter()
        .enumerate()
        .map(|(n, room)| (room.clone(), joined(room, u64::from(n % 10 == 0), 0)))
        .collect();
    let half: Vec<&str> = names.iter().step_by(2).map(String::as_str).collect();
    let unread = FolderRule {
        unread_only: true,
        ..folder(WORK, &half)
    };
    let mut rules = vec![unread];
    rules.extend((2..=u64::from(api::extras::FOLDERS_MAX)).map(|n| folder(FolderId(n), &half)));
    let mut world = World::new(Value::Object(join), rules).await;
    world.counts(WORK, (2500, 500, 0, false)).await;
    while world.list.len() < 50 {
        let diff = world.stream.next().await.expect("the list ended");
        diff.apply(&mut world.list).unwrap();
    }

    // One room changes: one diff or two, not the list, and soon.
    let start = Instant::now();
    world.sync(json!({"join": {names[2].clone(): joined(&names[2], 7, 0)}}));
    world.counts(WORK, (2500, 507, 0, false)).await;
    let counted = start.elapsed();
    let mut diffs = 0;
    while let Some(diff) = world.stream.try_next() {
        assert!(
            !matches!(diff, ListDiff::Reset(_)),
            "the list was sent again"
        );
        diffs += 1;
    }
    println!("counted {counted:?}, {diffs} diffs");
    // Debug build on a loaded machine: the bound only catches work done per room and per folder.
    assert!(counted < Duration::from_secs(2), "{counted:?}");
}
