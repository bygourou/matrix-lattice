//! 2.3 Filters & sorting: the SDK filter of the room list (category AND text).
//!
//! Sorting is not here: the SDK's dynamic-adapter stream sorts with a fixed order
//! (see `build_filter`'s callers in 2.2), so only the filter is built.

use matrix_sdk_ui::room_list_service::RoomListItem;
use matrix_sdk_ui::room_list_service::filters::{
    BoxedFilterFn, ReadReceiptsCategory, RoomCategory, new_filter_all, new_filter_category,
    new_filter_favourite, new_filter_invite, new_filter_low_priority, new_filter_non_left,
    new_filter_normalized_match_room_name, new_filter_not, new_filter_read_receipts,
    new_filter_space,
};

use crate::api::rooms::{RoomListFilter, RoomListQuery};

/// The SDK filter for `query` (category AND text). Called by the room list producer on
/// every query change, then passed to `RoomListDynamicEntriesController::set_filter`.
///
/// Every filter keeps non-left rooms (`new_filter_non_left`, which keeps invites and
/// knocks) and drops spaces (`new_filter_not(new_filter_space)`): spaces have their own
/// navigation (2.14a) and never appear in the room list. So "All" means every joined
/// room plus the pending invites and knocks.
pub(super) fn build_filter(query: &RoomListQuery) -> BoxedFilterFn {
    let mut filters: Vec<BoxedFilterFn> = vec![
        Box::new(new_filter_non_left()),
        Box::new(new_filter_not(Box::new(new_filter_space()))),
    ];
    if let Some(category) = category_filter(query.filter) {
        filters.push(category);
    }
    let text = query.text.trim();
    if !text.is_empty() {
        filters.push(Box::new(new_filter_normalized_match_room_name(text)));
    }
    Box::new(new_filter_all(filters))
}

/// The category filter of `filter`, or `None` when the category does not narrow the list.
///
/// `Unread` uses the SDK's read-receipt formula (unread notifications OR marked unread).
/// `Mentions` is stricter: only rooms with unread mentions match, like Element's
/// MentionsFilter, so a room flagged unread by hand stays under `Unread` only. The mention
/// count comes from the event cache, so `Mentions` only matches once it has computed the
/// read receipts of the room.
fn category_filter(filter: RoomListFilter) -> Option<BoxedFilterFn> {
    let filter: BoxedFilterFn = match filter {
        RoomListFilter::All => return None,
        RoomListFilter::Unread => Box::new(new_filter_read_receipts(
            ReadReceiptsCategory::Notifications,
        )),
        RoomListFilter::People => Box::new(new_filter_category(RoomCategory::People)),
        RoomListFilter::Rooms => Box::new(new_filter_category(RoomCategory::Group)),
        RoomListFilter::Favourites => Box::new(new_filter_favourite()),
        RoomListFilter::Mentions => Box::new(|room: &RoomListItem| room.num_unread_mentions() > 0),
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

        let body = json!({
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
                },
                "leave": {
                    OLD: {
                        "state": { "events": [name_event(OLD, "Old Room")] },
                        "timeline": { "events": [], "limited": false, "prev_batch": "p" },
                    },
                },
            },
        });

        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(server.server())
            .await;
        client.sync_once(SyncSettings::default()).await.unwrap();

        let mut rooms = Vec::new();
        for id in [ALPHA, BOB, LUNCH, OLD, INVITE, SPACE] {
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
        let filter = build_filter(query);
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

        assert_eq!(got, [ALPHA, BOB, LUNCH, INVITE]);
    }

    #[tokio::test]
    async fn all_includes_invited_rooms() {
        let (_server, rooms) = synced_rooms().await;

        let got = matching(&rooms, &query(RoomListFilter::All, ""));

        assert!(got.contains(&INVITE.to_owned()));
    }

    #[tokio::test]
    async fn unread_matches_rooms_marked_unread_only() {
        let (_server, rooms) = synced_rooms().await;

        let got = matching(&rooms, &query(RoomListFilter::Unread, ""));

        assert_eq!(got, [BOB]);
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

        assert_eq!(got, [ALPHA, LUNCH, INVITE]);
    }

    #[tokio::test]
    async fn favourites_matches_favourite_tag_only() {
        let (_server, rooms) = synced_rooms().await;

        let got = matching(&rooms, &query(RoomListFilter::Favourites, ""));

        assert_eq!(got, [BOB]);
    }

    #[tokio::test]
    async fn mentions_excludes_rooms_marked_unread() {
        // BOB is marked unread by hand but has no unread mention: Mentions must skip it.
        // Setting a mention count needs the event cache (not reachable from this test),
        // so the positive case (a room with mentions matches) is not covered here.
        let (_server, rooms) = synced_rooms().await;

        let got = matching(&rooms, &query(RoomListFilter::Mentions, ""));

        assert!(got.is_empty());
    }

    #[tokio::test]
    async fn invites_matches_invited_rooms_only() {
        let (_server, rooms) = synced_rooms().await;

        let got = matching(&rooms, &query(RoomListFilter::Invites, ""));

        assert_eq!(got, [INVITE]);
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
}
