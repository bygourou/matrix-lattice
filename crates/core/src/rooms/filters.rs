//! 2.3 Filters & sorting: the SDK filter of the room list (scope AND category AND text).
//!
//! Sorting is not here: the SDK's dynamic-adapter stream sorts with a fixed order
//! (see `build_filter`'s callers in 2.2), so only the filter is built.

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use matrix_sdk::RoomState;
use matrix_sdk::ruma::{OwnedRoomId, RoomId};
use matrix_sdk_ui::room_list_service::RoomListItem;
use matrix_sdk_ui::room_list_service::filters::{
    BoxedFilterFn, RoomCategory, new_filter_all, new_filter_category, new_filter_favourite,
    new_filter_invite, new_filter_low_priority, new_filter_non_left,
    new_filter_normalized_match_room_name, new_filter_space,
};

use super::folders::{FolderRooms, Live};
use super::room_list::{unread_mentions, unread_messages};
use super::state::ThreadUnread;
use crate::api::rooms::{RoomListFilter, RoomListQuery};

/// The rooms a scope keeps, computed by `spaces::scope_filter` from the joined spaces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ScopeFilter {
    /// Every room (home, all rooms).
    Any,
    /// Only these rooms (the descendants of one space).
    Only(Arc<HashSet<OwnedRoomId>>),
    /// Every room but these (home: the rooms of no joined space are kept).
    Except(Arc<HashSet<OwnedRoomId>>),
}

impl ScopeFilter {
    /// Whether the scope keeps `room`. A room with no known parent is kept by `Except` and
    /// dropped by `Only`.
    pub(super) fn keeps(&self, room: &RoomId) -> bool {
        match self {
            Self::Any => true,
            Self::Only(rooms) => rooms.contains(room),
            Self::Except(rooms) => !rooms.contains(room),
        }
    }
}

/// The SDK filter for `query` within `scope` (scope AND category AND text), without the rooms
/// in `hidden`. Called by the room list producer on every query, scope or hidden change, then
/// passed to `RoomListDynamicEntriesController::set_filter`.
///
/// `folder` is the folder shown, if any: it takes the place of the scope (see [`super::folders`]).
///
/// Every filter keeps non-left rooms (`new_filter_non_left`, which keeps invites and
/// knocks) and drops the joined spaces: they have their own navigation (2.14a) and never
/// appear in the room list. A space invite is kept like a room invite, so that it can be
/// accepted or declined from the list. So "All" means every joined room plus the pending
/// invites (spaces included) and knocks.
pub(super) fn build_filter(
    query: &RoomListQuery,
    scope: &ScopeFilter,
    hidden: Arc<BTreeSet<crate::api::RoomId>>,
    thread_unread: Arc<ThreadUnread>,
    folder: Option<(Arc<FolderRooms>, Arc<Live>)>,
) -> BoxedFilterFn {
    let mut filters: Vec<BoxedFilterFn> = vec![
        Box::new(new_filter_non_left()),
        Box::new(not_joined_space()),
    ];
    if let Some((folder, live)) = folder {
        filters.push(folder_rule(folder, live));
    } else if let Some(scope) = scope_rule(scope) {
        filters.push(scope);
    }
    if let Some(hidden) = hidden_rule(&hidden) {
        filters.push(hidden);
    }
    if let Some(category) = category_filter(query.filter, &thread_unread) {
        filters.push(category);
    }
    let text = query.text.trim();
    if !text.is_empty() {
        filters.push(Box::new(new_filter_normalized_match_room_name(text)));
    }
    Box::new(new_filter_all(filters))
}

/// Drops the spaces, except the ones we are invited to.
fn not_joined_space() -> impl Fn(&RoomListItem) -> bool {
    let is_space = new_filter_space();
    let is_invite = new_filter_invite();
    move |room: &RoomListItem| !is_space(room) || is_invite(room)
}

/// The scope filter, or `None` when the scope keeps every room.
fn scope_rule(scope: &ScopeFilter) -> Option<BoxedFilterFn> {
    if matches!(scope, ScopeFilter::Any) {
        return None;
    }
    let scope = scope.clone();
    let filter: BoxedFilterFn = Box::new(move |room: &RoomListItem| scope.keeps(room.room_id()));
    Some(filter)
}

/// The filter of a folder: the rooms it holds and, when it shows only the unread ones, those that
/// `live` shows now.
fn folder_rule(folder: Arc<FolderRooms>, live: Arc<Live>) -> BoxedFilterFn {
    Box::new(move |room: &RoomListItem| {
        folder.holds(room) && (!folder.rule.unread_only || live.shows(room))
    })
}

/// The rule that drops the hidden rooms, or `None` when no room is hidden. Only joined and left
/// rooms are dropped: an invite (or a knock) of a hidden room still shows.
fn hidden_rule(hidden: &BTreeSet<crate::api::RoomId>) -> Option<BoxedFilterFn> {
    if hidden.is_empty() {
        return None;
    }
    let ids: HashSet<OwnedRoomId> = hidden
        .iter()
        .filter_map(|id| OwnedRoomId::try_from(id.as_str()).ok())
        .collect();
    let filter: BoxedFilterFn = Box::new(move |room: &RoomListItem| {
        !(matches!(room.state(), RoomState::Joined | RoomState::Left)
            && ids.contains(room.room_id()))
    });
    Some(filter)
}

/// The category filter of `filter`, or `None` when the category does not narrow the list.
///
/// `Unread` is the badge's rule (unread messages, marked unread, or unread threads in the
/// shared thread state, see `unread_messages`): the SDK's read-receipt filter counts only the
/// events of the rooms already cached, and does not see thread replies here.
/// `Mentions` is stricter: only rooms with unread mentions match, like Element's MentionsFilter,
/// so a room flagged unread by hand stays under `Unread` only. The mention count is the larger of
/// the event cache's and the server's (see `unread_mentions`), so `Mentions` also matches on the
/// first sync, before the room's slice is loaded.
fn category_filter(
    filter: RoomListFilter,
    thread_unread: &Arc<ThreadUnread>,
) -> Option<BoxedFilterFn> {
    let filter: BoxedFilterFn = match filter {
        RoomListFilter::All => return None,
        RoomListFilter::Unread => {
            let threads: HashSet<OwnedRoomId> = thread_unread
                .rooms
                .iter()
                .filter_map(|id| OwnedRoomId::try_from(id.as_str()).ok())
                .collect();
            Box::new(move |room: &RoomListItem| {
                unread_messages(room) > 0
                    || room.is_marked_unread()
                    || threads.contains(room.room_id())
            })
        }
        RoomListFilter::People => Box::new(new_filter_category(RoomCategory::People)),
        RoomListFilter::Rooms => Box::new(new_filter_category(RoomCategory::Group)),
        RoomListFilter::Favourites => Box::new(new_filter_favourite()),
        RoomListFilter::Mentions => Box::new(|room: &RoomListItem| unread_mentions(room) > 0),
        RoomListFilter::Invites => Box::new(new_filter_invite()),
        RoomListFilter::LowPriority => Box::new(new_filter_low_priority()),
    };
    Some(filter)
}

#[cfg(test)]
mod tests {
    use matrix_sdk::{Client, config::SyncSettings, test_utils::mocks::MatrixMockServer};
    use serde_json::{Value, json};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;

    const ALPHA: &str = "!alpha:b.c"; // joined group room "Alpha Team"
    const BOB: &str = "!bob:b.c"; // joined DM "Bob", favourite, marked unread
    const LUNCH: &str = "!lunch:b.c"; // joined group room "Déjeuner Club", low priority
    const OLD: &str = "!old:b.c"; // left room "Old Room"
    const INVITE: &str = "!invite:b.c"; // pending invite "Invited Room"
    const SPACE: &str = "!space:b.c"; // joined space "Work Space"
    const SPACE_INVITE: &str = "!spaceinvite:b.c"; // pending invite to the space "Club Space"

    /// A state or stripped state event; `room` makes the event ID unique per room.
    fn state_event(room: &str, kind: &str, content: Value) -> Value {
        json!({
            "type": kind,
            "state_key": "",
            "event_id": format!("${kind}_{room}"),
            "sender": "@alice:example.org",
            "origin_server_ts": 0,
            "content": content,
        })
    }

    fn name_event(room: &str, name: &str) -> Value {
        state_event(room, "m.room.name", json!({ "name": name }))
    }

    /// A room account data event (tags, marked unread).
    fn account_event(kind: &str, content: Value) -> Value {
        json!({ "type": kind, "content": content })
    }

    fn joined(state: Vec<Value>, account: Vec<Value>) -> Value {
        json!({
            "state": { "events": state },
            "timeline": { "events": [], "limited": false, "prev_batch": "p" },
            "account_data": { "events": account },
            "ephemeral": { "events": [] },
        })
    }

    /// Syncs the fixture rooms once and returns them as [`RoomListItem`]s.
    async fn synced_rooms() -> (MatrixMockServer, Vec<RoomListItem>) {
        let server = MatrixMockServer::new().await;
        let client: Client = server.client_builder().build().await;

        let mut body = json!({
            "next_batch": "s1",
            "account_data": { "events": [
                account_event("m.direct", json!({ "@bob:example.org": [BOB] })),
            ] },
            "rooms": {
                "join": {
                    ALPHA: joined(vec![name_event(ALPHA, "Alpha Team")], vec![]),
                    BOB: joined(
                        vec![name_event(BOB, "Bob")],
                        vec![
                            account_event("m.tag", json!({ "tags": { "m.favourite": { "order": 0.1 } } })),
                            account_event("m.marked_unread", json!({ "unread": true })),
                        ],
                    ),
                    LUNCH: joined(
                        vec![name_event(LUNCH, "Déjeuner Club")],
                        vec![account_event("m.tag", json!({ "tags": { "m.lowpriority": { "order": 0.2 } } }))],
                    ),
                    SPACE: joined(
                        vec![
                            state_event(SPACE, "m.room.create", json!({ "creator": "@alice:example.org", "type": "m.space" })),
                            name_event(SPACE, "Work Space"),
                        ],
                        vec![],
                    ),
                },
                "invite": {
                    INVITE: { "invite_state": { "events": [name_event(INVITE, "Invited Room")] } },
                    SPACE_INVITE: { "invite_state": { "events": [
                        state_event(SPACE_INVITE, "m.room.create", json!({ "creator": "@alice:example.org", "type": "m.space" })),
                        name_event(SPACE_INVITE, "Club Space"),
                    ] } },
                },
                "leave": {
                    OLD: {
                        "state": { "events": [name_event(OLD, "Old Room")] },
                        "timeline": { "events": [], "limited": false, "prev_batch": "p" },
                    },
                },
            },
        });

        // A room never opened: its unread messages and mentions come from the server's counts only.
        body["rooms"]["join"][LUNCH]["unread_notifications"] =
            json!({ "notification_count": 2, "highlight_count": 1 });
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(server.server())
            .await;
        client.sync_once(SyncSettings::default()).await.unwrap();

        let mut rooms = Vec::new();
        for id in [ALPHA, BOB, LUNCH, OLD, INVITE, SPACE, SPACE_INVITE] {
            let room = client
                .get_room(<&matrix_sdk::ruma::RoomId>::try_from(id).unwrap())
                .unwrap();
            // The text filter reads the cached display name, which is filled on demand.
            room.display_name().await.unwrap();
            rooms.push(RoomListItem::from(room));
        }
        (server, rooms)
    }

    /// The room IDs of `rooms` that pass the filter built for `query`, in input order.
    fn matching(rooms: &[RoomListItem], query: &RoomListQuery) -> Vec<String> {
        matching_in(rooms, query, &ScopeFilter::Any)
    }

    /// Like [`matching`], within `scope`.
    fn matching_in(
        rooms: &[RoomListItem],
        query: &RoomListQuery,
        scope: &ScopeFilter,
    ) -> Vec<String> {
        let filter = build_filter(query, scope, Arc::default(), Arc::default(), None);
        rooms
            .iter()
            .filter(|room| filter(room))
            .map(|room| room.room_id().to_string())
            .collect()
    }

    /// Like [`matching`], with `rooms` in the shared thread-unread set.
    fn matching_threads(
        rooms: &[RoomListItem],
        query: &RoomListQuery,
        threads: &[&str],
    ) -> Vec<String> {
        let thread_unread = Arc::new(ThreadUnread {
            rows: Vec::new(),
            rooms: threads
                .iter()
                .map(|id| crate::api::RoomId::from(*id))
                .collect(),
        });
        let filter = build_filter(
            query,
            &ScopeFilter::Any,
            Arc::default(),
            thread_unread,
            None,
        );
        rooms
            .iter()
            .filter(|room| filter(room))
            .map(|room| room.room_id().to_string())
            .collect()
    }

    /// The room IDs of `rooms` that pass the all-rooms filter with `hidden` hidden.
    fn matching_hiding(rooms: &[RoomListItem], hidden: &[&str]) -> Vec<String> {
        let hidden: BTreeSet<crate::api::RoomId> = hidden
            .iter()
            .map(|id| crate::api::RoomId::from(*id))
            .collect();
        let filter = build_filter(
            &query(RoomListFilter::All, ""),
            &ScopeFilter::Any,
            Arc::new(hidden),
            Arc::default(),
            None,
        );
        rooms
            .iter()
            .filter(|room| filter(room))
            .map(|room| room.room_id().to_string())
            .collect()
    }

    fn query(filter: RoomListFilter, text: &str) -> RoomListQuery {
        RoomListQuery {
            filter,
            text: text.to_owned(),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn all_keeps_joined_and_invited_rooms_and_drops_left_and_spaces() {
        let (_server, rooms) = synced_rooms().await;

        let got = matching(&rooms, &query(RoomListFilter::All, ""));

        assert_eq!(got, [ALPHA, BOB, LUNCH, INVITE, SPACE_INVITE]);
    }

    #[tokio::test]
    async fn invited_space_passes_invites_and_joined_space_passes_no_list() {
        let (_server, rooms) = synced_rooms().await;

        let invites = matching(&rooms, &query(RoomListFilter::Invites, ""));
        assert!(invites.contains(&SPACE_INVITE.to_owned()));
        for filter in [
            RoomListFilter::All,
            RoomListFilter::Unread,
            RoomListFilter::People,
            RoomListFilter::Rooms,
            RoomListFilter::Favourites,
            RoomListFilter::Mentions,
            RoomListFilter::Invites,
            RoomListFilter::LowPriority,
        ] {
            assert!(
                !matching(&rooms, &query(filter, "")).contains(&SPACE.to_owned()),
                "{filter:?} kept the joined space"
            );
        }
    }

    #[tokio::test]
    async fn all_includes_invited_rooms() {
        let (_server, rooms) = synced_rooms().await;

        let got = matching(&rooms, &query(RoomListFilter::All, ""));

        assert!(got.contains(&INVITE.to_owned()));
    }

    #[tokio::test]
    async fn unread_matches_marked_rooms_and_rooms_with_unread_messages() {
        let (_server, rooms) = synced_rooms().await;

        let got = matching(&rooms, &query(RoomListFilter::Unread, ""));

        assert_eq!(got, [BOB, LUNCH]);
    }

    #[tokio::test]
    async fn unread_matches_rooms_with_only_unread_threads() {
        let (_server, rooms) = synced_rooms().await;

        // ALPHA has no unread messages and no mark: only its thread replies make it unread.
        let got = matching_threads(&rooms, &query(RoomListFilter::Unread, ""), &[ALPHA]);

        assert_eq!(got, [ALPHA, BOB, LUNCH]);
    }

    #[tokio::test]
    async fn people_matches_direct_messages_only() {
        let (_server, rooms) = synced_rooms().await;

        let got = matching(&rooms, &query(RoomListFilter::People, ""));

        assert_eq!(got, [BOB]);
    }

    #[tokio::test]
    async fn rooms_matches_group_rooms_only() {
        let (_server, rooms) = synced_rooms().await;

        let got = matching(&rooms, &query(RoomListFilter::Rooms, ""));

        assert_eq!(got, [ALPHA, LUNCH, INVITE, SPACE_INVITE]);
    }

    #[tokio::test]
    async fn favourites_matches_favourite_tag_only() {
        let (_server, rooms) = synced_rooms().await;

        let got = matching(&rooms, &query(RoomListFilter::Favourites, ""));

        assert_eq!(got, [BOB]);
    }

    #[tokio::test]
    async fn mentions_match_server_highlights_and_skip_rooms_marked_unread() {
        // LUNCH has a server highlight, never opened: it matches. BOB is marked unread by hand
        // but has no mention: Mentions must skip it.
        let (_server, rooms) = synced_rooms().await;

        let got = matching(&rooms, &query(RoomListFilter::Mentions, ""));

        assert_eq!(got, [LUNCH]);
    }

    #[tokio::test]
    async fn invites_matches_invited_rooms_only() {
        let (_server, rooms) = synced_rooms().await;

        let got = matching(&rooms, &query(RoomListFilter::Invites, ""));

        assert_eq!(got, [INVITE, SPACE_INVITE]);
    }

    #[tokio::test]
    async fn low_priority_matches_low_priority_tag_only() {
        let (_server, rooms) = synced_rooms().await;

        let got = matching(&rooms, &query(RoomListFilter::LowPriority, ""));

        assert_eq!(got, [LUNCH]);
    }

    #[tokio::test]
    async fn text_matches_name_ignoring_case_and_surrounding_spaces() {
        let (_server, rooms) = synced_rooms().await;

        let got = matching(&rooms, &query(RoomListFilter::All, "  ALPHA  "));

        assert_eq!(got, [ALPHA]);
    }

    #[tokio::test]
    async fn text_matches_name_ignoring_accents() {
        let (_server, rooms) = synced_rooms().await;

        let got = matching(&rooms, &query(RoomListFilter::All, "dejeuner"));

        assert_eq!(got, [LUNCH]);
    }

    #[tokio::test]
    async fn text_blank_after_trim_matches_like_no_text() {
        let (_server, rooms) = synced_rooms().await;

        let blank = matching(&rooms, &query(RoomListFilter::All, "   "));
        let none = matching(&rooms, &query(RoomListFilter::All, ""));

        assert_eq!(blank, none);
    }

    #[tokio::test]
    async fn people_and_text_both_apply_when_combined() {
        let (_server, rooms) = synced_rooms().await;

        let bob = matching(&rooms, &query(RoomListFilter::People, "bob"));
        let alpha = matching(&rooms, &query(RoomListFilter::People, "alpha"));

        assert_eq!(bob, [BOB]);
        assert!(alpha.is_empty());
    }

    /// A scope that keeps exactly `ids`.
    fn only(ids: &[&str]) -> ScopeFilter {
        ScopeFilter::Only(Arc::new(room_ids(ids)))
    }

    /// A scope that keeps everything but `ids`.
    fn except(ids: &[&str]) -> ScopeFilter {
        ScopeFilter::Except(Arc::new(room_ids(ids)))
    }

    fn room_ids(ids: &[&str]) -> HashSet<OwnedRoomId> {
        ids.iter()
            .map(|id| OwnedRoomId::try_from(*id).unwrap())
            .collect()
    }

    #[tokio::test]
    async fn space_scope_keeps_only_its_rooms_and_still_drops_spaces_and_invites() {
        let (_server, rooms) = synced_rooms().await;

        // SPACE is in the scope but is a space: the list never shows it. INVITE has no parent.
        let got = matching_in(
            &rooms,
            &query(RoomListFilter::All, ""),
            &only(&[ALPHA, BOB, SPACE]),
        );

        assert_eq!(got, [ALPHA, BOB]);
    }

    #[tokio::test]
    async fn home_scope_hides_listed_rooms_and_keeps_invites() {
        let (_server, rooms) = synced_rooms().await;

        let got = matching_in(
            &rooms,
            &query(RoomListFilter::All, ""),
            &except(&[ALPHA, SPACE]),
        );

        assert_eq!(got, [BOB, LUNCH, INVITE, SPACE_INVITE]);
    }

    #[tokio::test]
    async fn scope_combines_with_category_and_text() {
        let (_server, rooms) = synced_rooms().await;
        let scope = only(&[ALPHA, BOB, LUNCH]);

        let people = matching_in(&rooms, &query(RoomListFilter::People, ""), &scope);
        let text = matching_in(&rooms, &query(RoomListFilter::All, "club"), &scope);
        let out_of_scope = matching_in(&rooms, &query(RoomListFilter::All, "invited"), &scope);

        assert_eq!(people, [BOB]);
        assert_eq!(text, [LUNCH]);
        assert!(out_of_scope.is_empty());
    }

    #[tokio::test]
    async fn filter_drops_hidden_room() {
        let (_server, rooms) = synced_rooms().await;

        let got = matching_hiding(&rooms, &[ALPHA]);

        assert_eq!(got, [BOB, LUNCH, INVITE, SPACE_INVITE]);
    }

    #[tokio::test]
    async fn filter_keeps_hidden_invite() {
        let (_server, rooms) = synced_rooms().await;

        let got = matching_hiding(&rooms, &[INVITE]);

        assert_eq!(got, [ALPHA, BOB, LUNCH, INVITE, SPACE_INVITE]);
    }

    #[test]
    fn scope_keeps_follows_the_set_kind() {
        let child = OwnedRoomId::try_from(ALPHA).unwrap();
        let stranger = OwnedRoomId::try_from("!stranger:b.c").unwrap();

        assert!(ScopeFilter::Any.keeps(&stranger));
        assert!(!only(&[ALPHA]).keeps(&stranger));
        assert!(only(&[ALPHA]).keeps(&child));
        assert!(except(&[ALPHA]).keeps(&stranger));
        assert!(!except(&[ALPHA]).keeps(&child));
    }
}
