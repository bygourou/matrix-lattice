//! The folders of the Room folders & labels mod, as the room list and their badges read them: which
//! rooms a folder holds. The extras area keeps the folders in its store and publishes them to
//! [`CoreCtx::set_folders`](crate::ctx::CoreCtx::set_folders); the room list filters with
//! [`FolderRooms`], and [`counts`] counts with it, so a badge and its folder never disagree.
//!
//! A folder holds rooms of any space: it takes the place of the space scope, it is not a filter
//! inside it. Home leaves out the rooms of the spaces, so a folder inside Home would miss them.

use std::collections::{BTreeSet, HashSet};
use std::sync::{Arc, PoisonError, RwLock};

use matrix_sdk::ruma::{OwnedRoomId, RoomId};
use matrix_sdk::{Client, Room, RoomState};

use super::room_list::{unread_mentions, unread_messages};
use super::spaces::{SpaceChildren, descendants, space_children};
use super::state::ThreadUnread;
use crate::api;
use crate::api::extras::FolderId;

pub(super) mod counts;

/// The most folders the badges can count: the bits of [`counts`]'s mask.
const _: () = assert!(api::extras::FOLDERS_MAX <= 64);

/// The folders of one account.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Folders {
    /// The account they belong to: they are never read with the client of another one.
    pub(crate) owner: String,
    /// The folders, in the user's order. Empty while the feature is off.
    pub(crate) rules: Vec<Arc<FolderRule>>,
}

impl Folders {
    /// The folders, if they belong to the account of `client`.
    pub(crate) fn of(&self, client: &Client) -> &[Arc<FolderRule>] {
        if client.user_id().is_some_and(|user| *user == *self.owner) {
            &self.rules
        } else {
            &[]
        }
    }
}

/// What a folder holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FolderRule {
    /// The folder.
    pub(crate) id: FolderId,
    /// The rooms put in it by hand.
    pub(crate) inside: HashSet<OwnedRoomId>,
    /// The rooms taken out of it by hand: what fills the folder does not bring them back.
    pub(crate) outside: HashSet<OwnedRoomId>,
    /// The rooms that carry one of its labels.
    pub(crate) labelled: HashSet<OwnedRoomId>,
    /// Whether it holds the direct messages.
    pub(crate) people: bool,
    /// The space whose rooms it holds.
    pub(crate) space: Option<OwnedRoomId>,
    /// Whether it shows only the unread rooms and the room being read.
    pub(crate) unread_only: bool,
}

/// A folder with the rooms of its space.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FolderRooms {
    pub(crate) rule: Arc<FolderRule>,
    space: HashSet<OwnedRoomId>,
}

impl FolderRooms {
    pub(super) fn new(rule: &Arc<FolderRule>, children: &SpaceChildren) -> Self {
        Self {
            rule: Arc::clone(rule),
            space: rule
                .space
                .as_ref()
                .map(|space| descendants(children, space))
                .unwrap_or_default(),
        }
    }

    /// Whether the folder holds `room`, unread or not.
    pub(crate) fn holds(&self, room: &Room) -> bool {
        self.holds_id(room.room_id(), || room.is_dm())
    }

    fn holds_id(&self, room: &RoomId, is_dm: impl FnOnce() -> bool) -> bool {
        let rule = &self.rule;
        rule.inside.contains(room)
            || (!rule.outside.contains(room)
                && (rule.labelled.contains(room)
                    || self.space.contains(room)
                    || (rule.people && is_dm())))
    }
}

/// The folders of `client` with the rooms of their spaces, read now.
pub(crate) async fn read(folders: &Folders, client: &Client) -> Vec<FolderRooms> {
    let rules = folders.of(client);
    let children = children_for(rules, client).await;
    rules
        .iter()
        .map(|rule| FolderRooms::new(rule, &children))
        .collect()
}

/// The children of the spaces, read only when a folder holds a space.
async fn children_for(rules: &[Arc<FolderRule>], client: &Client) -> SpaceChildren {
    if rules.iter().any(|rule| rule.space.is_some()) {
        space_children(client).await
    } else {
        SpaceChildren::new()
    }
}

/// Whether the room list hides `room`: only a joined or left room can be hidden, an invite shows.
pub(crate) fn is_hidden(room: &Room, hidden: &BTreeSet<api::RoomId>) -> bool {
    matches!(room.state(), RoomState::Joined | RoomState::Left)
        && hidden.contains(&api::RoomId::from(room.room_id().as_str()))
}

/// What a folder that shows only the unread rooms reads at each check of a room. It changes without
/// a new filter, which would send the whole list again: the room list then checks again only the
/// rooms concerned (`RoomFeed::check_again`).
#[derive(Debug, Default)]
pub(super) struct Live(RwLock<LiveState>);

#[derive(Clone, Debug, Default)]
struct LiveState {
    threads: Arc<ThreadUnread>,
    /// The rooms on screen: they stay in the folder once read, until another one is opened.
    open: Arc<BTreeSet<api::RoomId>>,
}

impl Live {
    /// Replaces the rooms with unread threads. Returns the rooms that changed.
    pub(super) fn set_threads(&self, threads: &Arc<ThreadUnread>) -> Vec<OwnedRoomId> {
        let mut state = self.0.write().unwrap_or_else(PoisonError::into_inner);
        let changed = changed(&state.threads.rooms, &threads.rooms);
        state.threads = Arc::clone(threads);
        changed
    }

    /// Replaces the rooms on screen. Returns the rooms that changed.
    pub(super) fn set_open(&self, open: &Arc<BTreeSet<api::RoomId>>) -> Vec<OwnedRoomId> {
        let mut state = self.0.write().unwrap_or_else(PoisonError::into_inner);
        let changed = changed(&state.open, open);
        state.open = Arc::clone(open);
        changed
    }

    /// Whether a folder of unread rooms shows `room`: what gives it a badge (see `counts::Facts`), and
    /// the rooms on screen.
    pub(super) fn shows(&self, room: &Room) -> bool {
        if unread_messages(room) > 0
            || unread_mentions(room) > 0
            || room.is_marked_unread()
            || room.state() == RoomState::Invited
        {
            return true;
        }
        let id = api::RoomId::from(room.room_id().as_str());
        let state = self.0.read().unwrap_or_else(PoisonError::into_inner);
        state.open.contains(&id) || state.threads.contains(&id)
    }
}

/// The rooms in one set and not in the other.
fn changed(before: &BTreeSet<api::RoomId>, after: &BTreeSet<api::RoomId>) -> Vec<OwnedRoomId> {
    before
        .symmetric_difference(after)
        .filter_map(|room| OwnedRoomId::try_from(room.as_str()).ok())
        .collect()
}

#[cfg(test)]
mod tests;
