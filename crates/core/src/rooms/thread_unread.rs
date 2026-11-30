//! Threads activity centre (W16.3): the rooms with unread threads, the `UnreadThreads` list.
//!
//! A room is scanned when it may have changed: every joined room once when the list is
//! subscribed, then a room whose sync brings it events or a receipt. A scan reads the room's
//! first thread roots from the server, newest activity first (`scan_threads`), and each root's
//! unread state is the threads panel's rule. The level of an unread thread comes from the push
//! actions of the sync events that reply in it: highlight, else notify. A reply synced before this
//! session, or an encrypted one (its relation is not readable), has no level and counts as activity.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::ruma::push::Action;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{OwnedEventId, OwnedRoomId};
use matrix_sdk::sync::RoomUpdates;
use matrix_sdk::{Client, RoomState};
use serde_json::Value;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};

use crate::api::rooms::{ThreadLevel, UnreadThreadRoom};
use crate::api::{ListKey, ListSink, ListSubscription, MxcUri, RoomId, SinkState};
use crate::ctx::CoreCtx;
use crate::timeline::room_lists::scan_threads;

/// Serves `ListKey::UnreadThreads`: spawns the producer through `ctx.lists().spawn`.
pub(super) fn subscribe(sub: ListSubscription, ctx: &CoreCtx) {
    let sink = match sub.into_sink::<UnreadThreadRoom>() {
        Ok(sink) => sink,
        Err(sub) => {
            tracing::error!(key = ?sub.key, "unread threads subscribed with a sink of another type");
            return;
        }
    };
    let producer = produce(sink, ctx.clone());
    ctx.lists().spawn(ListKey::UnreadThreads, producer);
}

/// The unread threads of one room: its name and picture, and each unread thread with the time of
/// its latest reply (milliseconds since the Unix epoch, when the server sent it).
#[derive(Clone, Debug, PartialEq)]
struct RoomThreads {
    name: String,
    avatar: Option<MxcUri>,
    unread: Vec<(OwnedEventId, Option<u64>)>,
}

/// What the producer knows: the rooms with unread threads, and the levels of the threads that
/// sync reported as notified (keyed by room and thread root).
#[derive(Debug, Default)]
struct Board {
    rooms: BTreeMap<OwnedRoomId, RoomThreads>,
    levels: HashMap<(OwnedRoomId, OwnedEventId), ThreadLevel>,
}

impl Board {
    /// Stores the scan of `room`: its unread roots (a room without any is dropped). The levels of
    /// the threads that are no longer unread are dropped too.
    fn store(
        &mut self,
        room: &OwnedRoomId,
        name: String,
        avatar: Option<MxcUri>,
        roots: &[crate::api::timeline::ThreadRoot],
    ) {
        let unread: Vec<(OwnedEventId, Option<u64>)> = roots
            .iter()
            .filter(|root| root.unread)
            .filter_map(|root| {
                let event = OwnedEventId::try_from(root.event.as_str()).ok()?;
                Some((event, root.latest_timestamp_ms))
            })
            .collect();
        self.levels
            .retain(|(id, root), _| id != room || unread.iter().any(|(event, _)| event == root));
        if unread.is_empty() {
            self.rooms.remove(room);
        } else {
            self.rooms.insert(
                room.clone(),
                RoomThreads {
                    name,
                    avatar,
                    unread,
                },
            );
        }
    }

    /// Drops everything known of `room`.
    fn forget(&mut self, room: &OwnedRoomId) {
        self.rooms.remove(room);
        self.levels.retain(|(id, _), _| id != room);
    }

    /// Keeps the strongest level of each thread that a timeline event of `room` replies in.
    fn note(&mut self, room: &OwnedRoomId, events: &[TimelineEvent]) {
        for event in events {
            let (Some(root), Some(level)) = (
                reply_root(event.raw()),
                event.push_actions().and_then(level_of_actions),
            ) else {
                continue;
            };
            let entry = self.levels.entry((room.clone(), root)).or_default();
            *entry = (*entry).max(level);
        }
    }

    /// The level of the thread `root` of `room`: activity when sync reported no notification.
    fn level_of(&self, room: &OwnedRoomId, root: &OwnedEventId) -> ThreadLevel {
        self.levels
            .get(&(room.clone(), root.clone()))
            .copied()
            .unwrap_or_default()
    }

    /// The rooms with unread threads, strongest level first, then the latest reply first, then
    /// the room ID, so that equal boards give equal lists.
    fn list(&self) -> Vec<UnreadThreadRoom> {
        let mut rows: Vec<(ThreadLevel, Option<u64>, UnreadThreadRoom)> = self
            .rooms
            .iter()
            .map(|(id, threads)| {
                let level = threads
                    .unread
                    .iter()
                    .map(|(root, _)| self.level_of(id, root))
                    .max()
                    .unwrap_or_default();
                let latest = threads.unread.iter().filter_map(|(_, ts)| *ts).max();
                let row = UnreadThreadRoom {
                    room: RoomId::from(id.as_str()),
                    name: threads.name.clone(),
                    avatar: threads.avatar.clone(),
                    level,
                    unread_threads: u64::try_from(threads.unread.len()).unwrap_or(u64::MAX),
                };
                (level, latest, row)
            })
            .collect();
        rows.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then(b.1.cmp(&a.1))
                .then_with(|| a.2.room.as_str().cmp(b.2.room.as_str()))
        });
        rows.into_iter().map(|(_, _, row)| row).collect()
    }
}

/// The level a sync event's push actions give its thread: highlight, else notify, else none.
fn level_of_actions(actions: &[Action]) -> Option<ThreadLevel> {
    if actions.iter().any(Action::is_highlight) {
        Some(ThreadLevel::Highlight)
    } else if actions.iter().any(Action::should_notify) {
        Some(ThreadLevel::Notification)
    } else {
        None
    }
}

/// The thread root an event replies in (its `m.thread` relation), `None` for any other event or
/// when the relation is not readable (encrypted).
fn reply_root<T>(raw: &Raw<T>) -> Option<OwnedEventId> {
    let json: Value = raw.deserialize_as().ok()?;
    let relates = json.pointer("/content/m.relates_to")?;
    if relates.get("rel_type")?.as_str()? != "m.thread" {
        return None;
    }
    OwnedEventId::try_from(relates.get("event_id")?.as_str()?).ok()
}

/// Whether an ephemeral event is a receipt (a read receipt, own or other's).
fn is_receipt<T>(raw: &Raw<T>) -> bool {
    raw.deserialize_as::<Value>()
        .is_ok_and(|json| json.get("type").and_then(Value::as_str) == Some("m.receipt"))
}

/// The joined rooms that are not spaces: the rooms the list covers.
fn joined_rooms(client: &Client) -> BTreeSet<OwnedRoomId> {
    client
        .joined_rooms()
        .into_iter()
        .filter(|room| !room.is_space())
        .map(|room| room.room_id().to_owned())
        .collect()
}

/// Notes what an update changes: the levels of its thread replies, and the rooms to scan again
/// (rooms with new events or a receipt). A left room is forgotten.
fn absorb(board: &mut Board, dirty: &mut BTreeSet<OwnedRoomId>, update: &RoomUpdates) {
    for (room, joined) in &update.joined {
        board.note(room, &joined.timeline.events);
        if !joined.timeline.events.is_empty() || joined.ephemeral.iter().any(is_receipt) {
            dirty.insert(room.clone());
        }
    }
    for room in update.left.keys() {
        board.forget(room);
    }
}

/// Scans `room` again: its unread threads are stored, or it is forgotten when it is no longer a
/// joined room. A failed scan keeps what was stored.
async fn scan_room(client: &Client, board: &mut Board, id: &OwnedRoomId) {
    let joined = client
        .get_room(id)
        .filter(|room| matches!(room.state(), RoomState::Joined) && !room.is_space());
    let Some(room) = joined else {
        board.forget(id);
        return;
    };
    match scan_threads(&room).await {
        Ok(roots) => {
            let name = room
                .cached_display_name()
                .map(|name| super::name::name_text(&name))
                .unwrap_or_else(|| id.to_string());
            let avatar = room.avatar_url().map(|uri| MxcUri::from(uri.as_str()));
            board.store(id, name, avatar, &roots);
        }
        Err(error) => tracing::warn!(%error, "thread scan failed"),
    }
}

/// The producer of `ListKey::UnreadThreads`: waits for a client, scans every joined room, sends
/// the list, then scans the rooms that sync touched and re-sends the list when it changed, until
/// the sink closes, the client changes or the updates end.
async fn produce(mut sink: ListSink<UnreadThreadRoom>, ctx: CoreCtx) {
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

    // Subscribed before the first scan, so an update that arrives meanwhile is not lost.
    let mut updates = client.subscribe_to_all_room_updates();
    let mut board = Board::default();
    let mut dirty = joined_rooms(&client);
    let mut snapshot: Vec<UnreadThreadRoom> = Vec::new();
    loop {
        for id in std::mem::take(&mut dirty) {
            scan_room(&client, &mut board, &id).await;
        }
        let next = board.list();
        if next != snapshot {
            snapshot = next;
            if sink.reset(snapshot.clone()).await == SinkState::Closed {
                return;
            }
        }
        tokio::select! {
            update = updates.recv() => {
                match update {
                    Ok(update) => absorb(&mut board, &mut dirty, &update),
                    Err(RecvError::Lagged(_)) => dirty.extend(joined_rooms(&client)),
                    Err(RecvError::Closed) => return,
                }
                // Updates that queued up meanwhile are covered by this one pass.
                loop {
                    match updates.try_recv() {
                        Ok(update) => absorb(&mut board, &mut dirty, &update),
                        Err(TryRecvError::Lagged(_)) => dirty.extend(joined_rooms(&client)),
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Closed) => return,
                    }
                }
            }
            _ = changes.changed() => {
                // The client went away (logout): end with an empty list.
                let _ = sink.reset(Vec::new()).await;
                return;
            }
            () = sink.closed() => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::events::AnySyncTimelineEvent;
    use matrix_sdk::ruma::push::{HighlightTweakValue, Tweak};
    use serde_json::json;

    use super::*;

    fn event(id: &str) -> OwnedEventId {
        OwnedEventId::try_from(id).unwrap()
    }

    fn room(id: &str) -> OwnedRoomId {
        OwnedRoomId::try_from(id).unwrap()
    }

    fn raw(value: Value) -> Raw<AnySyncTimelineEvent> {
        Raw::new(&value).unwrap().cast_unchecked()
    }

    fn root(id: &str, unread: bool, ts: Option<u64>) -> crate::api::timeline::ThreadRoot {
        crate::api::timeline::ThreadRoot {
            event: crate::api::EventId::from(id),
            sender: crate::api::UserId::from("@bob:localhost"),
            body: None,
            redacted: false,
            timestamp_ms: Some(1),
            replies: Some(1),
            latest_sender: None,
            latest_body: None,
            latest_event: None,
            latest_timestamp_ms: ts,
            unread,
        }
    }

    fn highlight() -> Vec<Action> {
        vec![
            Action::Notify,
            Action::SetTweak(Tweak::Highlight(HighlightTweakValue::Yes)),
        ]
    }

    #[test]
    fn level_of_actions_ranks_highlight_over_notify() {
        assert_eq!(level_of_actions(&highlight()), Some(ThreadLevel::Highlight));
        assert_eq!(
            level_of_actions(&[Action::Notify]),
            Some(ThreadLevel::Notification)
        );
        assert_eq!(level_of_actions(&[]), None);
    }

    #[test]
    fn reply_root_reads_the_thread_relation() {
        let reply = raw(json!({
            "event_id": "$reply:localhost",
            "type": "m.room.message",
            "sender": "@bob:localhost",
            "origin_server_ts": 2,
            "content": {
                "msgtype": "m.text",
                "body": "in thread",
                "m.relates_to": { "rel_type": "m.thread", "event_id": "$root:localhost" },
            },
        }));
        assert_eq!(reply_root(&reply), Some(event("$root:localhost")));

        let plain = raw(json!({
            "event_id": "$plain:localhost",
            "type": "m.room.message",
            "sender": "@bob:localhost",
            "origin_server_ts": 2,
            "content": { "msgtype": "m.text", "body": "main" },
        }));
        assert_eq!(reply_root(&plain), None);

        let quoted = raw(json!({
            "event_id": "$quote:localhost",
            "type": "m.room.message",
            "sender": "@bob:localhost",
            "origin_server_ts": 2,
            "content": {
                "msgtype": "m.text",
                "body": "> reply",
                "m.relates_to": { "m.in_reply_to": { "event_id": "$x:localhost" } },
            },
        }));
        assert_eq!(reply_root(&quoted), None);
    }

    #[test]
    fn list_orders_by_level_then_latest_reply() {
        let mut board = Board::default();
        let quiet = room("!quiet:localhost");
        let loud = room("!loud:localhost");
        let mention = room("!mention:localhost");
        board.store(
            &quiet,
            "Quiet".to_owned(),
            None,
            &[root("$q:localhost", true, Some(900))],
        );
        board.store(
            &loud,
            "Loud".to_owned(),
            None,
            &[
                root("$l1:localhost", true, Some(100)),
                root("$l2:localhost", true, Some(200)),
                root("$read:localhost", false, Some(999)),
            ],
        );
        board.store(
            &mention,
            "Mention".to_owned(),
            None,
            &[root("$m:localhost", true, Some(50))],
        );
        board.levels.insert(
            (mention.clone(), event("$m:localhost")),
            ThreadLevel::Highlight,
        );

        let list = board.list();
        let names: Vec<&str> = list.iter().map(|row| row.name.as_str()).collect();
        // The highlight first, then the activity: the latest reply of the two first.
        assert_eq!(names, vec!["Mention", "Quiet", "Loud"]);
        assert_eq!(list[0].level, ThreadLevel::Highlight);
        assert_eq!(list[0].unread_threads, 1);
        assert_eq!(list[2].unread_threads, 2, "the read thread is not counted");
        assert_eq!(list[1].level, ThreadLevel::Activity);
    }

    #[test]
    fn store_drops_levels_of_threads_that_are_read() {
        let mut board = Board::default();
        let chat = room("!chat:localhost");
        board.levels.insert(
            (chat.clone(), event("$done:localhost")),
            ThreadLevel::Notification,
        );
        board.levels.insert(
            (chat.clone(), event("$open:localhost")),
            ThreadLevel::Notification,
        );
        board.store(
            &chat,
            "Chat".to_owned(),
            None,
            &[
                root("$done:localhost", false, None),
                root("$open:localhost", true, None),
            ],
        );
        assert!(
            board
                .levels
                .contains_key(&(chat.clone(), event("$open:localhost")))
        );
        assert!(
            !board
                .levels
                .contains_key(&(chat.clone(), event("$done:localhost")))
        );

        board.store(
            &chat,
            "Chat".to_owned(),
            None,
            &[root("$open:localhost", false, None)],
        );
        assert!(
            board.list().is_empty(),
            "a room with nothing unread is dropped"
        );
        assert!(board.levels.is_empty());
    }

    #[test]
    fn forget_drops_a_room_and_its_levels() {
        let mut board = Board::default();
        let gone = room("!gone:localhost");
        board.store(
            &gone,
            "Gone".to_owned(),
            None,
            &[root("$t:localhost", true, None)],
        );
        board.levels.insert(
            (gone.clone(), event("$t:localhost")),
            ThreadLevel::Highlight,
        );
        board.forget(&gone);
        assert!(board.list().is_empty());
        assert!(board.levels.is_empty());
    }
}
