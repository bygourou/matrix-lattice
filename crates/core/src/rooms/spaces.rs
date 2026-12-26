//! 2.14a Spaces: the room list scope (home or one space). The `Spaces` and `SpaceChildren`
//! lists come later, with their contract change.
//!
//! The tree comes from the `m.space.child` state of the joined spaces, read from the local
//! store: a space we are not in has no known children.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use matrix_sdk::Client;
use matrix_sdk::deserialized_responses::SyncOrStrippedState;
use matrix_sdk::ruma::events::SyncStateEvent;
use matrix_sdk::ruma::events::space::child::SpaceChildEventContent;
use matrix_sdk::ruma::{OwnedRoomId, RoomId};

use crate::api::rooms::SpaceScope;

use super::RoomsState;
use super::filters::ScopeFilter;

/// The direct children of each joined space: space room ID -> child room IDs.
pub(super) type SpaceChildren = HashMap<OwnedRoomId, HashSet<OwnedRoomId>>;

/// Sets the room list scope. The room list producer reacts to the change.
pub(super) fn set_scope(scope: SpaceScope, state: &RoomsState) {
    state.scope.send_if_modified(|current| {
        let changed = *current != scope;
        if changed {
            *current = scope;
        }
        changed
    });
}

/// Reads the direct children of every joined space from the local store. A space whose
/// read fails is left out, with a warning.
pub(super) async fn space_children(client: &Client) -> SpaceChildren {
    space_children_keeping(client, &SpaceChildren::new()).await
}

/// Like `space_children`, but a space whose read fails keeps its entry from `previous`, if it
/// had one.
pub(super) async fn space_children_keeping(
    client: &Client,
    previous: &SpaceChildren,
) -> SpaceChildren {
    let mut children = SpaceChildren::new();
    for space in client.joined_space_rooms() {
        let space_id = space.room_id().to_owned();
        match space
            .get_state_events_static::<SpaceChildEventContent>()
            .await
        {
            Ok(events) => {
                let rooms: HashSet<OwnedRoomId> = events
                    .iter()
                    .filter_map(|event| match event.deserialize() {
                        Ok(SyncOrStrippedState::Sync(SyncStateEvent::Original(e))) => {
                            Some(e.state_key)
                        }
                        Ok(SyncOrStrippedState::Stripped(e)) => Some(e.state_key),
                        Ok(SyncOrStrippedState::Sync(SyncStateEvent::Redacted(_))) => None,
                        // A removed child has empty content, which does not deserialize.
                        Err(err) => {
                            tracing::trace!(%err, "room list: m.space.child not readable");
                            None
                        }
                    })
                    .collect();
                children.insert(space_id, rooms);
            }
            Err(err) => {
                tracing::warn!(%err, room = %space_id, "room list: space children unreadable");
                if let Some(rooms) = previous.get(&space_id) {
                    children.insert(space_id, rooms.clone());
                }
            }
        }
    }
    children
}

/// The room list filter for `scope`, given the children of the joined spaces.
///
/// Home without all rooms keeps the rooms that no joined space lists as a child. Home with
/// all rooms keeps everything. A space keeps its descendants.
pub(super) fn scope_filter(scope: &SpaceScope, children: &SpaceChildren) -> ScopeFilter {
    match scope {
        SpaceScope::Home {
            show_all_rooms: true,
        } => ScopeFilter::Any,
        SpaceScope::Home {
            show_all_rooms: false,
        } => ScopeFilter::Except(Arc::new(children.values().flatten().cloned().collect())),
        SpaceScope::Space(space) => {
            // An ID that is not a room ID has no children: the scope shows nothing.
            let rooms = match OwnedRoomId::try_from(space.as_str()) {
                Ok(space) => descendants(children, &space),
                Err(_) => HashSet::new(),
            };
            ScopeFilter::Only(Arc::new(rooms))
        }
    }
}

/// The rooms below `space`: its children, their children, and so on. `space` itself is not
/// in the result, even on a cycle. Each space is expanded once, so a cycle ends.
pub(super) fn descendants(children: &SpaceChildren, space: &RoomId) -> HashSet<OwnedRoomId> {
    let mut found = HashSet::new();
    let mut expanded = HashSet::new();
    let mut pending = vec![space.to_owned()];
    while let Some(parent) = pending.pop() {
        if !expanded.insert(parent.clone()) {
            continue;
        }
        for child in children.get(&parent).into_iter().flatten() {
            found.insert(child.clone());
            pending.push(child.clone());
        }
    }
    found.remove(space);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: &str = "!work:b.c"; // joined space: CHAT and SUB
    const SUB: &str = "!sub:b.c"; // joined space inside WORK: DEEP
    const CHAT: &str = "!chat:b.c";
    const DEEP: &str = "!deep:b.c";
    const LOOSE: &str = "!loose:b.c"; // in no joined space

    fn room(id: &str) -> OwnedRoomId {
        OwnedRoomId::try_from(id).unwrap()
    }

    /// `edges` as space -> children.
    fn children(edges: &[(&str, &[&str])]) -> SpaceChildren {
        edges
            .iter()
            .map(|(space, kids)| {
                (
                    room(space),
                    kids.iter().map(|kid| room(kid)).collect::<HashSet<_>>(),
                )
            })
            .collect()
    }

    fn only(ids: &[&str]) -> ScopeFilter {
        ScopeFilter::Only(Arc::new(ids.iter().map(|id| room(id)).collect()))
    }

    fn except(ids: &[&str]) -> ScopeFilter {
        ScopeFilter::Except(Arc::new(ids.iter().map(|id| room(id)).collect()))
    }

    fn in_space(id: &str) -> SpaceScope {
        SpaceScope::Space(crate::api::RoomId::from(id))
    }

    fn tree() -> SpaceChildren {
        children(&[(WORK, &[CHAT, SUB]), (SUB, &[DEEP])])
    }

    #[test]
    fn space_scope_includes_children_of_child_spaces() {
        let got = scope_filter(&in_space(WORK), &tree());

        assert_eq!(got, only(&[CHAT, SUB, DEEP]));
    }

    #[test]
    fn space_scope_of_a_room_without_children_is_empty() {
        let got = scope_filter(&in_space(CHAT), &tree());

        assert_eq!(got, only(&[]));
    }

    #[test]
    fn space_scope_of_an_unknown_space_is_empty() {
        let got = scope_filter(&in_space(LOOSE), &tree());

        assert_eq!(got, only(&[]));
    }

    #[test]
    fn space_scope_of_an_invalid_id_is_empty() {
        let got = scope_filter(
            &SpaceScope::Space(crate::api::RoomId::from("not a room id")),
            &tree(),
        );

        assert_eq!(got, only(&[]));
    }

    #[test]
    fn descendants_stop_on_cycles_and_exclude_the_space_itself() {
        // A -> B -> A and B -> C: the walk from A reaches B and C, and A only as itself.
        let map = children(&[("!a:b.c", &["!b:b.c"]), ("!b:b.c", &["!a:b.c", "!c:b.c"])]);

        let got = scope_filter(&in_space("!a:b.c"), &map);

        assert_eq!(got, only(&["!b:b.c", "!c:b.c"]));
    }

    #[test]
    fn descendants_stop_on_a_space_that_lists_itself() {
        let map = children(&[("!a:b.c", &["!a:b.c", "!c:b.c"])]);

        let got = scope_filter(&in_space("!a:b.c"), &map);

        assert_eq!(got, only(&["!c:b.c"]));
    }

    #[test]
    fn home_without_all_rooms_hides_every_child_of_a_joined_space() {
        let home = SpaceScope::Home {
            show_all_rooms: false,
        };

        let got = scope_filter(&home, &tree());

        // DEEP is a child of a child space: still a child of a joined space, so it is hidden.
        assert_eq!(got, except(&[CHAT, SUB, DEEP]));
        assert!(got.keeps(&room(LOOSE)));
        assert!(!got.keeps(&room(DEEP)));
    }

    #[test]
    fn home_with_all_rooms_keeps_every_room() {
        let home = SpaceScope::Home {
            show_all_rooms: true,
        };

        let got = scope_filter(&home, &tree());

        assert_eq!(got, ScopeFilter::Any);
        assert!(got.keeps(&room(CHAT)));
        assert!(got.keeps(&room(LOOSE)));
    }

    #[test]
    fn home_without_spaces_keeps_every_room() {
        let home = SpaceScope::Home {
            show_all_rooms: false,
        };

        let got = scope_filter(&home, &SpaceChildren::new());

        assert!(got.keeps(&room(LOOSE)));
    }

    #[test]
    fn room_without_a_parent_is_hidden_only_by_a_space_scope() {
        // An invite has no known parent: Home keeps it, a space drops it.
        let invite = room(LOOSE);
        let home = scope_filter(
            &SpaceScope::Home {
                show_all_rooms: false,
            },
            &tree(),
        );

        assert!(home.keeps(&invite));
        assert!(!scope_filter(&in_space(WORK), &tree()).keeps(&invite));
    }

    #[test]
    fn set_scope_with_an_equal_scope_does_not_notify() {
        let state = RoomsState::default();
        let rx = state.scope.subscribe();

        set_scope(
            SpaceScope::Home {
                show_all_rooms: false,
            },
            &state,
        );
        assert!(!rx.has_changed().unwrap_or(false));

        set_scope(in_space(WORK), &state);
        assert!(rx.has_changed().unwrap_or(false));
    }
}
