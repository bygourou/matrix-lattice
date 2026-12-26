//! The badges of the folders: the unread counts of their rooms, on every room of the account
//! whatever the room list shows. Each room is read again only when it changes, and the sums are
//! sent only when they change.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Duration;

use matrix_sdk::ruma::{OwnedRoomId, RoomId};
use matrix_sdk::{Client, Room, RoomState};
use tokio::sync::Notify;
use tokio::sync::broadcast::Receiver;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};
use tokio::sync::watch;

use super::super::RoomsState;
use super::super::room_list::{DirectWatch, unread_mentions, unread_messages};
use super::super::state::ThreadUnread;
use super::{FolderRooms, Folders, children_for, is_hidden};
use crate::api;
use crate::api::extras::{FolderCount, RoomFoldersEvt};
use crate::ctx::CoreCtx;

/// How long the changes are gathered before the sums are made: a sync often changes many rooms.
const GATHER: Duration = Duration::from_millis(50);

/// What the badges need of a room.
#[derive(Clone, Copy, Debug)]
struct Facts {
    /// The folders that hold it: bit `n` for the folder at place `n`.
    folders: u64,
    unread: u64,
    highlights: u64,
    /// Marked unread, or an invite.
    dot: bool,
}

/// Follows the account and its folders, and pushes their counts. Nothing is read without a folder.
pub(in crate::rooms) async fn watch(state: &RoomsState, ctx: &CoreCtx) {
    let mut clients = ctx.client_changes();
    let mut folders = ctx.folders();
    let mut last = Vec::new();
    loop {
        let client = clients.borrow_and_update().clone();
        let published = folders.borrow_and_update().clone();
        let client = client.filter(|client| !published.of(client).is_empty());
        let open = match client {
            Some(client) => {
                let threads = state.thread_unread.subscribe();
                count(&client, ctx, &mut clients, &mut folders, threads, &mut last).await
            }
            None => {
                push(ctx, &mut last, Vec::new());
                tokio::select! {
                    changed = clients.changed() => changed.is_ok(),
                    changed = folders.changed() => changed.is_ok(),
                }
            }
        };
        if !open {
            return;
        }
    }
}

/// Counts the folders of `client` until the client or the folders change. Returns `false` when the
/// core ends.
async fn count(
    client: &Client,
    ctx: &CoreCtx,
    clients: &mut watch::Receiver<Option<Client>>,
    folders: &mut watch::Receiver<Arc<Folders>>,
    mut threads: watch::Receiver<Arc<ThreadUnread>>,
    last: &mut Vec<FolderCount>,
) -> bool {
    // Subscribed before the rooms are read, so no change is missed.
    let mut notable = client.room_info_notable_update_receiver();
    let mut updates = client.subscribe_to_all_room_updates();
    let direct_changed = Arc::new(Notify::new());
    let _direct = DirectWatch::attach(client, Arc::clone(&direct_changed));
    let mut hidden = ctx.hidden_rooms();
    let published = folders.borrow_and_update().clone();
    let rules = published.of(client);
    let mut children = children_for(rules, client).await;
    let resolve = |children: &_| -> Vec<FolderRooms> {
        rules
            .iter()
            .map(|rule| FolderRooms::new(rule, children))
            .collect()
    };
    let with_space = rules.iter().any(|rule| rule.space.is_some());
    let mut resolved = resolve(&children);
    let mut facts = Table::read(client, &resolved, &hidden.borrow_and_update().clone());
    loop {
        let counts = facts.counts(&resolved, &threads.borrow_and_update().clone());
        push(ctx, last, counts);

        let mut changed = Changed::default();
        tokio::select! {
            // The two that end this count go first: nothing is read for an account that left.
            biased;
            open = clients.changed() => return open.is_ok(),
            open = folders.changed() => return open.is_ok(),
            open = hidden.changed() => {
                if open.is_err() {
                    return false;
                }
                changed.all = true;
            }
            open = threads.changed() => {
                if open.is_err() {
                    return false;
                }
            }
            () = direct_changed.notified() => changed.all = true,
            update = notable.recv() => match update {
                Ok(update) => { changed.rooms.insert(update.room_id); }
                Err(RecvError::Lagged(_)) => changed.all = true,
                Err(RecvError::Closed) => return true,
            },
            update = updates.recv() => match update {
                Ok(update) => changed.rooms.extend(update.iter_all_room_ids().cloned()),
                Err(RecvError::Lagged(_)) => changed.all = true,
                Err(RecvError::Closed) => return true,
            },
        }
        tokio::time::sleep(GATHER).await;
        drain(&mut notable, &mut changed, |update, rooms| {
            rooms.insert(update.room_id);
        });
        drain(&mut updates, &mut changed, |update, rooms| {
            rooms.extend(update.iter_all_room_ids().cloned());
        });

        let space_changed = changed.all
            || changed.rooms.iter().any(|id| {
                children.contains_key(id) || client.get_room(id).is_some_and(|room| room.is_space())
            });
        if with_space && space_changed {
            let next = children_for(rules, client).await;
            if next != children {
                children = next;
                resolved = resolve(&children);
                changed.all = true;
            }
        }
        let hidden = hidden.borrow_and_update().clone();
        if changed.all {
            facts = Table::read(client, &resolved, &hidden);
        } else {
            for room in &changed.rooms {
                facts.update(client, room, &resolved, &hidden);
            }
        }
    }
}

/// What changed since the last count.
#[derive(Default)]
struct Changed {
    rooms: BTreeSet<OwnedRoomId>,
    /// Every room must be read again.
    all: bool,
}

/// Takes the updates already waiting in `receiver`.
fn drain<T: Clone>(
    receiver: &mut Receiver<T>,
    changed: &mut Changed,
    take: impl Fn(T, &mut BTreeSet<OwnedRoomId>),
) {
    loop {
        match receiver.try_recv() {
            Ok(update) => take(update, &mut changed.rooms),
            Err(TryRecvError::Lagged(_)) => changed.all = true,
            // A closed channel ends the count at its next wait.
            Err(TryRecvError::Empty | TryRecvError::Closed) => return,
        }
    }
}

/// Pushes `counts` if they are not the last ones pushed.
fn push(ctx: &CoreCtx, last: &mut Vec<FolderCount>, counts: Vec<FolderCount>) {
    if *last != counts {
        last.clone_from(&counts);
        ctx.emit(RoomFoldersEvt::Counts { counts }.into());
    }
}

/// The rooms that count in a folder.
#[derive(Debug, Default)]
struct Table(HashMap<OwnedRoomId, Facts>);

impl Table {
    fn read(client: &Client, folders: &[FolderRooms], hidden: &BTreeSet<api::RoomId>) -> Self {
        Self(
            client
                .rooms()
                .iter()
                .filter_map(|room| Some((room.room_id().to_owned(), facts(room, folders, hidden)?)))
                .collect(),
        )
    }

    fn update(
        &mut self,
        client: &Client,
        id: &RoomId,
        folders: &[FolderRooms],
        hidden: &BTreeSet<api::RoomId>,
    ) {
        match client
            .get_room(id)
            .and_then(|room| facts(&room, folders, hidden))
        {
            Some(facts) => {
                self.0.insert(id.to_owned(), facts);
            }
            None => {
                self.0.remove(id);
            }
        }
    }

    /// The counts of `folders`, in their order.
    fn counts(&self, folders: &[FolderRooms], threads: &ThreadUnread) -> Vec<FolderCount> {
        let mut counts: Vec<FolderCount> = folders
            .iter()
            .map(|folder| FolderCount {
                id: folder.rule.id,
                rooms: 0,
                unread: 0,
                highlights: 0,
                dot: false,
            })
            .collect();
        let mut add = |facts: &Facts, change: &dyn Fn(&mut FolderCount)| {
            for (place, count) in counts.iter_mut().enumerate() {
                if facts.folders & (1 << place) != 0 {
                    change(count);
                }
            }
        };
        for facts in self.0.values() {
            add(facts, &|count| {
                count.rooms += 1;
                count.unread = count.unread.saturating_add(facts.unread);
                count.highlights = count.highlights.saturating_add(facts.highlights);
                count.dot |= facts.dot;
            });
        }
        for room in &threads.rooms {
            let facts = <&RoomId>::try_from(room.as_str())
                .ok()
                .and_then(|room| self.0.get(room));
            if let Some(facts) = facts {
                add(facts, &|count| count.dot = true);
            }
        }
        counts
    }
}

/// The facts of a room, `None` when it is in no folder or when the room list never shows it: left,
/// hidden, or a joined space.
fn facts(room: &Room, folders: &[FolderRooms], hidden: &BTreeSet<api::RoomId>) -> Option<Facts> {
    let invite = matches!(room.state(), RoomState::Invited);
    match room.state() {
        RoomState::Joined | RoomState::Knocked if room.is_space() => return None,
        RoomState::Joined | RoomState::Invited | RoomState::Knocked => {}
        RoomState::Left | RoomState::Banned => return None,
    }
    let folders = folders
        .iter()
        .enumerate()
        .filter(|(_, folder)| folder.holds(room))
        .fold(0, |mask, (place, _)| mask | (1 << place));
    if folders == 0 || is_hidden(room, hidden) {
        return None;
    }
    Some(Facts {
        folders,
        unread: unread_messages(room),
        highlights: unread_mentions(room),
        dot: room.is_marked_unread() || invite,
    })
}
