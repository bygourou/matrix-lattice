//! 2.14a Spaces: the `Spaces` list (`ListKey::Spaces`), every joined space with its parent
//! spaces, child count and the unread counts of its joined children, then the spaces we are
//! invited to (flagged `invited`).
//!
//! The tree comes from the `m.space.child` state of the joined spaces, read from the local
//! store (see `spaces.rs`). The list is recomputed on every room update and re-sent in full
//! (a reset) only when it changed. Minimal diffs are a later optimisation, as in `members.rs`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use matrix_sdk::ruma::OwnedRoomId;
use matrix_sdk::{Client, RoomState};
use matrix_sdk_base::RoomInfoNotableUpdateReasons;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};

use super::room_list::unread_messages;
use super::space_order::{self, OrderEcho};
use super::spaces::space_children;
use crate::api::rooms::SpaceSummary;
use crate::api::{ListKey, ListSink, ListSubscription, MxcUri, RoomId, SinkState};
use crate::ctx::CoreCtx;

/// Serves `ListKey::Spaces`: spawns the producer through `ctx.lists().spawn`. `echo` holds
/// the orders this session wrote, shown until the room account data has them.
pub(super) fn subscribe(sub: ListSubscription, ctx: &CoreCtx, echo: Arc<OrderEcho>) {
    let sink = match sub.into_sink::<SpaceSummary>() {
        Ok(sink) => sink,
        Err(sub) => {
            tracing::error!(key = ?sub.key, "spaces subscribed with a sink of another type");
            return;
        }
    };
    let producer = produce(sink, ctx.clone(), echo);
    ctx.lists().spawn(ListKey::Spaces, producer);
}

/// What the summary of one joined space needs, read from the client.
#[derive(Clone, Debug, PartialEq)]
struct SpaceFacts {
    /// Space ID.
    id: OwnedRoomId,
    /// Display name.
    name: String,
    /// Avatar.
    avatar: Option<MxcUri>,
    /// Topic, `None` when unset or empty.
    topic: Option<String>,
    /// Direct children (rooms and spaces), from `m.space.child`.
    children: HashSet<OwnedRoomId>,
    /// The MSC3230 order shown for this space, `None` when unset.
    order: Option<String>,
    /// A pending invite, not a joined space.
    invited: bool,
}

/// Unread counts of one joined room.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Unread {
    /// Unread messages.
    messages: u64,
    /// Unread highlights.
    highlights: u64,
}

/// The summaries of `spaces`, sorted by name (case-insensitive) then ID, so that equal inputs
/// give equal lists. Among the top-level spaces, the ones with an order come first, by order
/// (then name, then ID), in the slots the name sort gave the top-level spaces. `parents` are
/// the direct parents: the other spaces that list this one as a child, in the same order.
/// `unread` holds the counts of the joined rooms only; a child missing from it counts as
/// zero. A space's counts sum its direct children, not their own. A space listing itself is
/// not its own child: it is left out of the count and the sums.
fn summarize(spaces: &[SpaceFacts], unread: &HashMap<OwnedRoomId, Unread>) -> Vec<SpaceSummary> {
    let mut sorted: Vec<&SpaceFacts> = spaces.iter().collect();
    sorted.sort_by_cached_key(|space| (space.name.to_lowercase(), space.id.clone()));

    // A top-level space is one that no other joined space lists as a child.
    let listed: HashSet<&OwnedRoomId> = spaces
        .iter()
        .flat_map(|space| space.children.iter().filter(|child| **child != space.id))
        .collect();
    let is_root = |space: &SpaceFacts| !listed.contains(&space.id);
    let mut roots: Vec<&SpaceFacts> = sorted
        .iter()
        .copied()
        .filter(|space| is_root(space))
        .collect();
    roots.sort_by_cached_key(|space| {
        (
            space.order.is_none(),
            space.order.clone(),
            space.name.to_lowercase(),
            space.id.clone(),
        )
    });
    let mut roots = roots.into_iter();
    let sorted: Vec<&SpaceFacts> = sorted
        .into_iter()
        .map(|space| {
            if is_root(space) {
                roots.next().unwrap_or(space)
            } else {
                space
            }
        })
        .collect();

    // Child -> the spaces listing it, in display order. A space listing itself is no parent.
    let mut parents: HashMap<OwnedRoomId, Vec<RoomId>> = HashMap::new();
    for space in &sorted {
        for child in space.children.iter().filter(|child| **child != space.id) {
            parents
                .entry(child.clone())
                .or_default()
                .push(RoomId::from(space.id.as_str()));
        }
    }

    sorted
        .iter()
        .map(|space| {
            // A space listing itself is no child of its own: not counted, not summed.
            let children: Vec<&OwnedRoomId> = space
                .children
                .iter()
                .filter(|child| **child != space.id)
                .collect();
            let counts = children.iter().filter_map(|child| unread.get(*child)).fold(
                Unread::default(),
                |sum, count| Unread {
                    messages: sum.messages.saturating_add(count.messages),
                    highlights: sum.highlights.saturating_add(count.highlights),
                },
            );
            SpaceSummary {
                id: RoomId::from(space.id.as_str()),
                name: space.name.clone(),
                avatar: space.avatar.clone(),
                topic: space.topic.clone(),
                parents: parents.get(&space.id).cloned().unwrap_or_default(),
                children_count: u64::try_from(children.len()).unwrap_or(u64::MAX),
                unread_count: counts.messages,
                highlight_count: counts.highlights,
                order: space.order.clone(),
                invited: space.invited,
            }
        })
        .collect()
}

/// Reads the joined spaces and the unread counts of their joined children from the store.
async fn read_spaces(
    client: &Client,
    echo: &OrderEcho,
) -> (Vec<SpaceFacts>, HashMap<OwnedRoomId, Unread>) {
    let children = space_children(client).await;
    let mut spaces = Vec::new();
    for room in client.joined_space_rooms() {
        let id = room.room_id().to_owned();
        let order = echo.resolve(&id, space_order::stored_order(&room).await);
        spaces.push(SpaceFacts {
            children: children.get(&id).cloned().unwrap_or_default(),
            name: room
                .cached_display_name()
                .map(|name| super::name::name_text(&name))
                .unwrap_or_else(|| id.to_string()),
            avatar: room.avatar_url().map(|uri| MxcUri::from(uri.as_str())),
            topic: room.topic().filter(|topic| !topic.is_empty()),
            order,
            invited: false,
            id,
        });
    }
    // The echoes of the spaces we left or lost are no longer needed.
    let joined: HashSet<OwnedRoomId> = spaces.iter().map(|space| space.id.clone()).collect();
    echo.keep_only(&joined);

    // The spaces we are invited to: no children or order known yet, and no unread counts.
    for room in client.invited_rooms() {
        if !room.is_space() {
            continue;
        }
        let id = room.room_id().to_owned();
        spaces.push(SpaceFacts {
            children: HashSet::new(),
            name: room
                .display_name()
                .await
                .ok()
                .map(|name| super::name::name_text(&name))
                .unwrap_or_else(|| id.to_string()),
            avatar: room.avatar_url().map(|uri| MxcUri::from(uri.as_str())),
            topic: room.topic().filter(|topic| !topic.is_empty()),
            order: None,
            invited: true,
            id,
        });
    }

    let child_ids: HashSet<OwnedRoomId> = spaces
        .iter()
        .flat_map(|space| space.children.iter().cloned())
        .collect();
    let mut unread = HashMap::new();
    for child in child_ids {
        let Some(room) = client.get_room(&child) else {
            continue;
        };
        if !matches!(room.state(), RoomState::Joined) {
            continue;
        }
        let counts = Unread {
            messages: unread_messages(&room),
            highlights: room.unread_notification_counts().highlight_count,
        };
        unread.insert(child, counts);
    }
    (spaces, unread)
}

/// Every joined space as a summary, read from the store now.
pub(super) async fn read_summaries(client: &Client, echo: &OrderEcho) -> Vec<SpaceSummary> {
    let (spaces, unread) = read_spaces(client, echo).await;
    summarize(&spaces, &unread)
}

/// Drops the echo of each joined room whose update carries a space order: from then on the
/// stored order is shown, the one we wrote or another device's (element-web does the same).
fn clear_remote_orders(echo: &OrderEcho, update: &matrix_sdk::sync::RoomUpdates) {
    for (room, joined) in &update.joined {
        if space_order::carries_order(&joined.account_data) {
            echo.clear(room);
        }
    }
}

/// The spaces list producer: waits for a client, sends the list, then re-sends it whenever a
/// room update or an order change ends in a different list, until the sink closes, the client
/// changes or the updates end.
async fn produce(mut sink: ListSink<SpaceSummary>, ctx: CoreCtx, echo: Arc<OrderEcho>) {
    let mut changes = ctx.client_changes();
    let client = loop {
        let current = changes.borrow_and_update().clone();
        if let Some(client) = current {
            break client;
        }
        tokio::select! {
            changed = changes.changed() => {
                if changed.is_err() {
                    return;
                }
            }
            () = sink.closed() => return,
        }
    };

    // Subscribed before the first read, so a room update or an order change made meanwhile is
    // not lost.
    let mut updates = client.subscribe_to_all_room_updates();
    // Our own join or leave (an accepted or declined invite) changes the room's state in the
    // store without a room update: the notable update with the membership reason carries it.
    let mut notable = client.room_info_notable_update_receiver();
    let mut wake = echo.subscribe();
    let mut snapshot = read_summaries(&client, &echo).await;
    if sink.reset(snapshot.clone()).await == SinkState::Closed {
        return;
    }

    loop {
        tokio::select! {
            update = updates.recv() => {
                match update {
                    Ok(update) => clear_remote_orders(&echo, &update),
                    Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => return,
                }
                // Updates that queued up meanwhile are covered by this one recompute.
                loop {
                    match updates.try_recv() {
                        Ok(update) => clear_remote_orders(&echo, &update),
                        Err(TryRecvError::Lagged(_)) => {}
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Closed) => return,
                    }
                }
            }
            update = notable.recv() => {
                match update {
                    Ok(update) if !update.reasons.contains(RoomInfoNotableUpdateReasons::MEMBERSHIP) => continue,
                    Ok(_) | Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => return,
                }
            }
            changed = wake.changed() => {
                // The sender lives as long as the handler: an error means the core is ending.
                if changed.is_err() {
                    return;
                }
            }
            _ = changes.changed() => {
                // The client went away (logout): end with an empty list.
                let _ = sink.reset(Vec::new()).await;
                return;
            }
            () = sink.closed() => return,
        }
        let next = read_summaries(&client, &echo).await;
        if next != snapshot {
            snapshot = next;
            if sink.reset(snapshot.clone()).await == SinkState::Closed {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use matrix_sdk::config::SyncSettings;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::{ListDiff, ListStream, list_channel};
    use crate::test_util;

    const TIMEOUT: Duration = Duration::from_secs(5);
    const WORK: &str = "!work:localhost";
    const SUB: &str = "!sub:localhost";
    const CHAT: &str = "!chat:localhost";
    const DEEP: &str = "!deep:localhost";
    const CLUB: &str = "!club:localhost";

    fn room(id: &str) -> OwnedRoomId {
        OwnedRoomId::try_from(id).unwrap()
    }

    fn facts(id: &str, name: &str, children: &[&str]) -> SpaceFacts {
        SpaceFacts {
            id: room(id),
            name: name.to_owned(),
            avatar: None,
            topic: None,
            children: children.iter().map(|child| room(child)).collect(),
            order: None,
            invited: false,
        }
    }

    fn counts(messages: u64, highlights: u64) -> Unread {
        Unread {
            messages,
            highlights,
        }
    }

    fn summary(
        id: &str,
        name: &str,
        parents: &[&str],
        children_count: u64,
        unread: (u64, u64),
    ) -> SpaceSummary {
        SpaceSummary {
            id: RoomId::from(id),
            name: name.to_owned(),
            avatar: None,
            topic: None,
            parents: parents.iter().map(|parent| RoomId::from(*parent)).collect(),
            children_count,
            unread_count: unread.0,
            highlight_count: unread.1,
            order: None,
            invited: false,
        }
    }

    #[test]
    fn spaces_with_order_sort_before_unordered() {
        // Both are top-level. Beta has an order, so it goes first although its name sorts last.
        let alpha = facts("!alpha:localhost", "Alpha", &[]);
        let mut beta = facts("!beta:localhost", "Beta", &[]);
        beta.order = Some("a".to_owned());

        let got = summarize(&[alpha, beta], &HashMap::new());

        let mut beta_summary = summary("!beta:localhost", "Beta", &[], 0, (0, 0));
        beta_summary.order = Some("a".to_owned());
        assert_eq!(
            got,
            [
                beta_summary,
                summary("!alpha:localhost", "Alpha", &[], 0, (0, 0)),
            ]
        );
    }

    #[test]
    fn summary_counts_direct_children_and_their_parents() {
        // WORK holds CHAT and SUB; SUB holds DEEP. Only joined children have counts.
        let spaces = [
            facts(WORK, "Work", &[CHAT, SUB]),
            facts(SUB, "Sub", &[DEEP]),
        ];
        let unread = HashMap::from([
            (room(CHAT), counts(2, 1)),
            (room(SUB), counts(0, 0)),
            (room(DEEP), counts(5, 2)),
        ]);

        let got = summarize(&spaces, &unread);

        // Sorted by name: Sub before Work. WORK's counts are CHAT and SUB, not DEEP.
        assert_eq!(
            got,
            [
                summary(SUB, "Sub", &[WORK], 1, (5, 2)),
                summary(WORK, "Work", &[], 2, (2, 1)),
            ]
        );
    }

    #[test]
    fn summary_lists_every_joined_parent_and_ignores_self_links() {
        // ROOM is in two spaces; A also lists itself, which is not a parent of A.
        let spaces = [
            facts("!b:localhost", "Beta", &["!room:localhost"]),
            facts(
                "!a:localhost",
                "Alpha",
                &["!a:localhost", "!room:localhost"],
            ),
        ];

        // Alpha's own unread counts must not leak into its sums through the self-link.
        let unread = HashMap::from([(room("!a:localhost"), counts(7, 3))]);

        let got = summarize(&spaces, &unread);

        // Alpha counts ROOM only (the self-link is not a child): one child, no unread.
        assert_eq!(
            got,
            [
                summary("!a:localhost", "Alpha", &[], 1, (0, 0)),
                summary("!b:localhost", "Beta", &[], 1, (0, 0)),
            ]
        );
        // The room is a child of no space in the list, so it has no entry of its own.
        assert!(
            got.iter()
                .all(|space| space.id.as_str() != "!room:localhost")
        );
    }

    #[test]
    fn summary_of_a_space_without_children_is_empty() {
        let spaces = [facts(WORK, "Work", &[])];

        let got = summarize(&spaces, &HashMap::new());

        assert_eq!(got, [summary(WORK, "Work", &[], 0, (0, 0))]);
    }

    /// `m.space.child` state of `space` listing `child`.
    fn space_child(space: &str, child: &str) -> Value {
        json!({
            "type": "m.space.child",
            "event_id": format!("$child_{}:localhost", child.trim_start_matches('!').replace(':', "_")),
            "origin_server_ts": 1,
            "room_id": space,
            "state_key": child,
            "sender": "@alice:localhost",
            "content": { "via": ["localhost"] },
        })
    }

    /// A `m.room.create` of type `m.space`, and a `m.room.name` of `name`, for `room`.
    fn space_state(room: &str, name: &str) -> Vec<Value> {
        vec![
            json!({
                "type": "m.room.create",
                "event_id": format!("$create_{}:localhost", room.trim_start_matches('!').replace(':', "_")),
                "origin_server_ts": 1,
                "room_id": room,
                "state_key": "",
                "sender": "@alice:localhost",
                "content": { "type": "m.space", "creator": "@alice:localhost" },
            }),
            json!({
                "type": "m.room.name",
                "event_id": format!("$name_{}:localhost", room.trim_start_matches('!').replace(':', "_")),
                "origin_server_ts": 1,
                "room_id": room,
                "state_key": "",
                "sender": "@alice:localhost",
                "content": { "name": name },
            }),
        ]
    }

    /// A joined room with `state` and `highlights` unread highlights.
    fn joined(state: &[Value], highlights: u64) -> Value {
        json!({
            "state": { "events": state },
            "timeline": { "events": [], "limited": false, "prev_batch": "p" },
            "unread_notifications": { "notification_count": highlights, "highlight_count": highlights },
        })
    }

    /// The sync answer: WORK is a joined space holding CHAT, which has one highlight.
    fn work_and_chat() -> Value {
        let mut work = space_state(WORK, "Work");
        work.push(space_child(WORK, CHAT));
        let chat = [json!({
            "type": "m.room.name",
            "event_id": "$chat_name:localhost",
            "origin_server_ts": 1,
            "room_id": CHAT,
            "state_key": "",
            "sender": "@alice:localhost",
            "content": { "name": "Chat" },
        })];
        json!({
            "next_batch": "s1",
            "rooms": { "join": { WORK: joined(&work, 0), CHAT: joined(&chat, 1) } },
        })
    }

    /// The spaces list holds the joined space with its child count, and its child's unread count
    /// and highlight. The child was never opened: its unread count is the server's count (see
    /// `unread_messages`), as the room badge shows it.
    #[tokio::test]
    async fn spaces_list_holds_the_joined_space_with_its_child() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(work_and_chat()))
            .mount(server.server())
            .await;
        client.sync_once(SyncSettings::default()).await.unwrap();

        let dir = tempfile::tempdir().unwrap();
        let (events, _rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client));
        let (sink, mut stream) = list_channel::<SpaceSummary>(16);

        subscribe(
            ListSubscription::new(ListKey::Spaces, sink),
            &ctx,
            Arc::new(OrderEcho::default()),
        );

        let first = tokio::time::timeout(TIMEOUT, stream.next())
            .await
            .expect("the spaces list arrives within 5s");
        assert_eq!(
            first,
            Some(ListDiff::Reset(vec![summary(WORK, "Work", &[], 1, (1, 1))]))
        );
    }

    /// A space we are invited to is in the list, flagged `invited`, next to the joined one.
    #[tokio::test]
    async fn spaces_list_holds_an_invited_space_as_invited() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let mut body = work_and_chat();
        body["rooms"]["invite"] = json!({ CLUB: { "invite_state": { "events": [
            {
                "type": "m.room.create", "state_key": "", "sender": "@alice:localhost",
                "content": { "type": "m.space", "creator": "@alice:localhost" },
            },
            {
                "type": "m.room.name", "state_key": "", "sender": "@alice:localhost",
                "content": { "name": "Club" },
            },
        ] } } });
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(server.server())
            .await;
        client.sync_once(SyncSettings::default()).await.unwrap();

        let got = read_summaries(&client, &OrderEcho::default()).await;

        let mut club = summary(CLUB, "Club", &[], 0, (0, 0));
        club.invited = true;
        assert_eq!(got, [club, summary(WORK, "Work", &[], 1, (1, 1))]);
    }

    /// A mock server and a client synced with `WORK` joined and `CLUB` an invited space, and the
    /// spaces list subscribed on them.
    async fn invited_club() -> (
        MatrixMockServer,
        Client,
        ListStream<SpaceSummary>,
        CoreCtx,
        tempfile::TempDir,
    ) {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let mut body = work_and_chat();
        body["rooms"]["invite"] = json!({ CLUB: { "invite_state": { "events": [
            {
                "type": "m.room.create", "state_key": "", "sender": "@alice:localhost",
                "content": { "type": "m.space", "creator": "@alice:localhost" },
            },
            {
                "type": "m.room.name", "state_key": "", "sender": "@alice:localhost",
                "content": { "name": "Club" },
            },
        ] } } });
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(server.server())
            .await;
        client.sync_once(SyncSettings::default()).await.unwrap();

        let dir = tempfile::tempdir().unwrap();
        let (events, _rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client.clone()));
        let (sink, mut stream) = list_channel::<SpaceSummary>(16);
        subscribe(
            ListSubscription::new(ListKey::Spaces, sink),
            &ctx,
            Arc::new(OrderEcho::default()),
        );
        let first = tokio::time::timeout(TIMEOUT, stream.next())
            .await
            .expect("the spaces list arrives within 5s");
        let Some(ListDiff::Reset(list)) = first else {
            panic!("the first list is a reset, got {first:?}");
        };
        assert!(
            list.iter()
                .any(|space| space.id.as_str() == CLUB && space.invited)
        );
        (server, client, stream, ctx, dir)
    }

    /// The `CLUB` entry of the next list, within the timeout, whose presence and flag satisfy
    /// `wanted`.
    async fn next_club(
        stream: &mut ListStream<SpaceSummary>,
        wanted: impl Fn(Option<&SpaceSummary>) -> bool,
    ) {
        let read = async {
            while let Some(diff) = stream.next().await {
                if let ListDiff::Reset(list) = diff
                    && wanted(list.iter().find(|space| space.id.as_str() == CLUB))
                {
                    return;
                }
            }
            panic!("the spaces list ended");
        };
        tokio::time::timeout(TIMEOUT, read)
            .await
            .expect("the expected spaces list arrives within 5s");
    }

    /// Accepting the invite turns the entry into a joined space, with no sync in between.
    #[tokio::test]
    async fn spaces_list_turns_an_accepted_invite_into_a_joined_space() {
        let (server, client, mut stream, _ctx, _dir) = invited_club().await;
        let club = room(CLUB);
        server.mock_room_join(&club).ok().mount().await;

        client.get_room(&club).unwrap().join().await.unwrap();

        next_club(&mut stream, |space| {
            space.is_some_and(|space| !space.invited)
        })
        .await;
    }

    /// Declining the invite drops the entry, with no sync in between.
    #[tokio::test]
    async fn spaces_list_drops_a_declined_invite() {
        let (server, client, mut stream, _ctx, _dir) = invited_club().await;
        let club = room(CLUB);
        server.mock_room_leave().ok(&club).mount().await;

        client.get_room(&club).unwrap().leave().await.unwrap();

        next_club(&mut stream, |space| space.is_none()).await;
    }

    /// The order of `WORK` in the next list holding it, within the timeout.
    async fn next_work_order(stream: &mut ListStream<SpaceSummary>) -> Option<String> {
        let read = async {
            loop {
                match stream.next().await {
                    Some(ListDiff::Reset(list)) => {
                        if let Some(work) = list.into_iter().find(|space| space.id.as_str() == WORK)
                        {
                            return work.order;
                        }
                    }
                    Some(_) => {}
                    None => return None,
                }
            }
        };
        tokio::time::timeout(TIMEOUT, read)
            .await
            .expect("a spaces list arrives within 5s")
    }

    /// An order written here shows at once; an order another device writes replaces it, even
    /// when the other device wrote before our write reached the server.
    #[tokio::test]
    async fn remote_order_overrides_echo() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(work_and_chat()))
            .up_to_n_times(1)
            .mount(server.server())
            .await;
        client.sync_once(SyncSettings::default()).await.unwrap();
        // The next sync carries the order another device wrote for WORK.
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": "s2",
                "rooms": { "join": { WORK: {
                    "state": { "events": [] },
                    "timeline": { "events": [], "limited": false, "prev_batch": "p" },
                    "account_data": { "events": [{
                        "type": "org.matrix.msc3230.space_order",
                        "content": { "order": "z" },
                    }] },
                } } },
            })))
            .mount(server.server())
            .await;

        let dir = tempfile::tempdir().unwrap();
        let (events, _rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client.clone()));
        let echo = Arc::new(OrderEcho::default());
        let (sink, mut stream) = list_channel::<SpaceSummary>(16);
        subscribe(
            ListSubscription::new(ListKey::Spaces, sink),
            &ctx,
            Arc::clone(&echo),
        );
        assert_eq!(next_work_order(&mut stream).await, None);

        echo.set(&room(WORK), "m");
        assert_eq!(next_work_order(&mut stream).await, Some("m".to_owned()));

        client.sync_once(SyncSettings::default()).await.unwrap();
        assert_eq!(next_work_order(&mut stream).await, Some("z".to_owned()));
    }

    /// The same joined space fed by the classic `/sync` backend through the
    /// rooms handler lifecycle (a mock server without the sliding sync
    /// feature, so detection picks classic): the spaces list producer reads
    /// the space and its `m.space.child` child from the classic sync.
    #[tokio::test]
    async fn classic_sync_spaces_list_holds_the_joined_space_with_its_child() {
        use crate::ctx::AreaHandler;
        use crate::rooms::RoomsHandler;
        use crate::test_util::classic_sync::ClassicSync;

        let sync = ClassicSync::new(vec![work_and_chat()]).await;
        let client = sync.client().await;

        let dir = tempfile::tempdir().unwrap();
        let (events, _rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client));
        let handler = RoomsHandler::default();
        let (sink, mut stream) = list_channel::<SpaceSummary>(16);
        handler
            .subscribe_list(ListSubscription::new(ListKey::Spaces, sink), &ctx)
            .await;

        let work = tokio::time::timeout(TIMEOUT, async {
            loop {
                match stream.next().await {
                    Some(ListDiff::Reset(spaces)) => {
                        if let Some(work) =
                            spaces.into_iter().find(|space| space.id.as_str() == WORK)
                        {
                            return work;
                        }
                    }
                    Some(_) => {}
                    None => panic!("the spaces list ended before WORK arrived"),
                }
            }
        })
        .await
        .expect("the classic spaces list arrives within 5s");

        assert_eq!(work, summary(WORK, "Work", &[], 1, (1, 1)));
    }
}
