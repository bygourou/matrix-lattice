//! 2.9 Members: the member list of a room (`ListKey::Members`), invite, kick, ban and unban
//! with a reason, and the user directory search. Presence is not in the contract.
//!
//! The list is re-sent in full (a reset) on each membership or power-level change. A list
//! that cannot be served ends with an empty reset: when the room is missing, the producer
//! waits for the next sync response (the first one after the subscription), and if the room
//! is still missing then, it ends with `NotFound`. Without a running sync that wait is silent
//! (no event) until the room shows up, the list is dropped, or the client changes.

use std::cmp::Reverse;

use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::room::RoomMember;
use matrix_sdk::ruma::api::client::membership::invite_user::v3::{
    InvitationRecipient, InviteUserId, Request as InviteRequest,
};
use matrix_sdk::ruma::events::room::member::MembershipState;
use matrix_sdk::ruma::events::room::power_levels::UserPowerLevel;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{OwnedRoomId, OwnedUserId};
use matrix_sdk::sync::{RoomUpdate, State};
use matrix_sdk::{Client, Room, RoomMemberships};
use tokio::sync::broadcast::error::{RecvError, TryRecvError};

use super::{RoomsError, report};
use crate::api::rooms::{Member, MemberState, RoomsEvt, UserHit};
use crate::api::{
    Area, Event, ListKey, ListSink, ListSubscription, MxcUri, RequestId, RoomId, SinkState, UserId,
};
use crate::ctx::CoreCtx;

/// Serves `ListKey::Members(room)`: spawns the producer through `ctx.lists().spawn`.
pub(super) fn subscribe(sub: ListSubscription, room: RoomId, ctx: &CoreCtx) {
    let sink = match sub.into_sink::<Member>() {
        Ok(sink) => sink,
        Err(sub) => {
            tracing::error!(key = ?sub.key, "members subscribed with a sink of another type");
            return;
        }
    };
    let producer = produce(sink, room.clone(), ctx.clone());
    ctx.lists().spawn(ListKey::Members(room), producer);
}

/// Which membership action to run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Moderation {
    /// Kick.
    Kick,
    /// Ban.
    Ban,
    /// Unban.
    Unban,
}

/// Invites a user, with an optional reason; answers `RoomsEvt::ActionDone`. A blank reason
/// counts as none.
pub(super) async fn invite(
    request: RequestId,
    room: RoomId,
    user: UserId,
    reason: Option<String>,
    ctx: &CoreCtx,
) {
    let outcome = invite_user(&room, &user, non_blank(reason).as_deref(), ctx).await;
    answer(request, outcome, ctx);
}

/// Sets our display name in one room (`None`, or a blank name, goes back to the global name);
/// answers `RoomsEvt::ActionDone`.
pub(super) async fn set_room_nick(
    request: RequestId,
    room: RoomId,
    name: Option<String>,
    ctx: &CoreCtx,
) {
    let outcome = set_nick(&room, non_blank(name), ctx).await;
    answer(request, outcome, ctx);
}

/// Marks a room as a direct message or as a room; answers `RoomsEvt::ActionDone`.
pub(super) async fn set_direct(request: RequestId, room: RoomId, is_direct: bool, ctx: &CoreCtx) {
    let outcome = set_direct_flag(&room, is_direct, ctx).await;
    answer(request, outcome, ctx);
}

/// Kicks, bans or unbans; answers `RoomsEvt::ActionDone`.
pub(super) async fn moderate(
    request: RequestId,
    action: Moderation,
    room: RoomId,
    user: UserId,
    reason: Option<String>,
    ctx: &CoreCtx,
) {
    let outcome = moderate_user(action, &room, &user, reason.as_deref(), ctx).await;
    answer(request, outcome, ctx);
}

/// Searches the user directory; answers `RoomsEvt::UserSearchResults`.
pub(super) async fn search_users(request: RequestId, term: String, limit: u64, ctx: &CoreCtx) {
    match search(&term, limit, ctx).await {
        Ok(users) => ctx.emit(Event::Rooms(RoomsEvt::UserSearchResults { request, users })),
        Err(err) => {
            tracing::warn!(error = %err, "user search failed");
            report(request, &err, ctx);
        }
    }
}

/// Looks up a user's profile; answers `RoomsEvt::UserProfile` when it is there, else the reported
/// failure (the server answers `NotFound` for an unknown account).
pub(super) async fn user_profile(request: RequestId, user: UserId, ctx: &CoreCtx) {
    let outcome = fetch_profile(&user, ctx).await;
    match outcome {
        Ok(()) => ctx.emit(Event::Rooms(RoomsEvt::UserProfile { request, user })),
        Err(err) => {
            tracing::warn!(error = %err, "user profile lookup failed");
            report(request, &err, ctx);
        }
    }
}

async fn fetch_profile(user: &UserId, ctx: &CoreCtx) -> Result<(), RoomsError> {
    let client: Client = ctx.client().ok_or(RoomsError::NotLoggedIn)?;
    let user = parse_user(user)?;
    client
        .account()
        .fetch_user_profile_of(&user)
        .await
        .map(|_| ())
        .map_err(RoomsError::from_sdk)
}

/// The member list producer: loads every member once (lazy loading may fetch them), then
/// resets the list whenever a membership or a power level changes, until the sink closes,
/// the client changes or the stream ends.
async fn produce(mut sink: ListSink<Member>, room_id: RoomId, ctx: CoreCtx) {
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

    let Ok(id) = OwnedRoomId::try_from(room_id.as_str()) else {
        end_with(&mut sink, &ctx, RoomsError::RoomNotFound).await;
        return;
    };

    // Subscribed before the lookup, so the response that may add the room is not missed.
    let mut syncs = client.subscribe_to_all_room_updates();
    let room = match client.get_room(&id) {
        Some(room) => room,
        None => {
            // The SDK stores a sync response before broadcasting it, so the room is looked up
            // again after the next one. Still missing then, it is not there.
            tokio::select! {
                _ = syncs.recv() => {}
                _ = changes.changed() => {
                    end_empty(&mut sink).await;
                    return;
                }
                () = sink.closed() => return,
            }
            match client.get_room(&id) {
                Some(room) => room,
                None => {
                    end_with(&mut sink, &ctx, RoomsError::RoomNotFound).await;
                    return;
                }
            }
        }
    };

    // Subscribed before the first load, so a change made meanwhile is not lost.
    let mut updates = room.subscribe_to_updates();

    // The first load may fetch the list from the homeserver. A failure still resets the list
    // (empty), so the UI is not left waiting, and the next membership change retries.
    let mut snapshot = match load(&room, true).await {
        Ok(rows) => rows,
        Err(err) => {
            tracing::warn!(error = %err, "members: first load failed");
            ctx.error(Area::Rooms, None, err.kind());
            Vec::new()
        }
    };
    if sink.reset(snapshot.clone()).await == SinkState::Closed {
        return;
    }

    loop {
        tokio::select! {
            update = updates.recv() => {
                let mut refresh = match update {
                    Ok(update) => touches_members(&update),
                    // Some updates were dropped: the list may have changed, so re-read it.
                    Err(RecvError::Lagged(_)) => true,
                    Err(RecvError::Closed) => return,
                };
                // Updates that queued up meanwhile are covered by this one refresh.
                loop {
                    match updates.try_recv() {
                        Ok(update) => refresh |= touches_members(&update),
                        Err(TryRecvError::Lagged(_)) => refresh = true,
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Closed) => return,
                    }
                }
                if refresh && !refresh_list(&mut sink, &room, &mut snapshot, &ctx).await {
                    return;
                }
            }
            _ = changes.changed() => {
                end_empty(&mut sink).await;
                return;
            }
            () = sink.closed() => return,
        }
    }
}

/// Ends the stream with an empty list: a stream never ends without a reset.
async fn end_empty(sink: &mut ListSink<Member>) {
    let _ = sink.reset(Vec::new()).await;
}

/// Ends the stream with an empty list, then reports why.
async fn end_with(sink: &mut ListSink<Member>, ctx: &CoreCtx, err: RoomsError) {
    end_empty(sink).await;
    ctx.error(Area::Rooms, None, err.kind());
}

/// Re-reads the members from the store and resets the list to them. Returns `false` once
/// the stream is dropped.
async fn refresh_list(
    sink: &mut ListSink<Member>,
    room: &Room,
    snapshot: &mut Vec<Member>,
    ctx: &CoreCtx,
) -> bool {
    match load(room, false).await {
        Ok(rows) => *snapshot = rows,
        Err(err) => {
            tracing::warn!(error = %err, "members: refresh failed, keeping the last list");
            ctx.error(Area::Rooms, None, err.kind());
        }
    }
    sink.reset(snapshot.clone()).await != SinkState::Closed
}

/// Whether a sync update of the room carries a membership or a power-level event. The SDK's
/// notable updates only flag the current user's own membership, so they cannot be used.
fn touches_members(update: &RoomUpdate) -> bool {
    match update {
        RoomUpdate::Joined { updates, .. } => {
            has_roster_event(&updates.state, &updates.timeline.events)
        }
        RoomUpdate::Left { updates, .. } => {
            has_roster_event(&updates.state, &updates.timeline.events)
        }
        _ => false,
    }
}

/// Whether the state or the timeline of an update holds a roster event.
fn has_roster_event(state: &State, timeline: &[TimelineEvent]) -> bool {
    let in_state = match state {
        State::Before(events) | State::After(events) => events.iter().any(is_roster_event),
    };
    in_state || timeline.iter().any(|event| is_roster_event(event.raw()))
}

/// Whether a raw event changes the list: a membership (`m.room.member`), or a power level
/// (`m.room.power_levels`), which sets the power levels and so the sort order.
fn is_roster_event<T>(event: &Raw<T>) -> bool {
    match event.get_field::<String>("type") {
        Ok(Some(kind)) => matches!(kind.as_str(), "m.room.member" | "m.room.power_levels"),
        _ => false,
    }
}

/// Every member of `room`, all memberships, sorted for display. `lazy` lets the SDK fetch
/// the list from the homeserver when it is not synced yet.
async fn load(room: &Room, lazy: bool) -> Result<Vec<Member>, RoomsError> {
    let memberships = RoomMemberships::all();
    let members = if lazy {
        room.members(memberships).await
    } else {
        room.members_no_sync(memberships).await
    }
    .map_err(RoomsError::from_sdk)?;
    let mut rows: Vec<Member> = members.iter().map(to_vm).collect();
    sort_members(&mut rows);
    Ok(rows)
}

/// Converts one member into its row.
fn to_vm(member: &RoomMember) -> Member {
    member_row(
        UserId::from(member.user_id().as_str()),
        member.display_name(),
        member.avatar_url().map(|uri| MxcUri::from(uri.as_str())),
        member.power_level(),
        member.membership(),
    )
}

/// One row from the parts of a member.
fn member_row(
    id: UserId,
    display_name: Option<&str>,
    avatar: Option<MxcUri>,
    power_level: UserPowerLevel,
    membership: &MembershipState,
) -> Member {
    Member {
        id,
        display_name: display_name.map(str::to_owned),
        avatar,
        power_level: power_of(power_level),
        state: member_state(membership),
    }
}

/// The contract's power level. A room creator (room version 12 and later) has an infinite
/// level: it sorts above every integer level.
fn power_of(level: UserPowerLevel) -> i64 {
    match level {
        UserPowerLevel::Int(level) => i64::from(level),
        UserPowerLevel::Infinite => i64::MAX,
        _ => 0,
    }
}

/// Maps the SDK membership to the contract's. An unknown membership counts as left.
fn member_state(membership: &MembershipState) -> MemberState {
    match membership {
        MembershipState::Join => MemberState::Joined,
        MembershipState::Invite => MemberState::Invited,
        MembershipState::Knock => MemberState::Knocking,
        MembershipState::Ban => MemberState::Banned,
        _ => MemberState::Left,
    }
}

/// Orders members for display: highest power level first, then by name (case-insensitive,
/// the display name or else the ID), then by ID.
fn sort_members(members: &mut [Member]) {
    members.sort_by_cached_key(|member| {
        (
            Reverse(member.power_level),
            sort_name(member),
            member.id.clone(),
        )
    });
}

/// The name a member is sorted by.
fn sort_name(member: &Member) -> String {
    member
        .display_name
        .as_deref()
        .unwrap_or(member.id.as_str())
        .to_lowercase()
}

/// Finds the room in the logged-in client.
fn find_room(room: &RoomId, ctx: &CoreCtx) -> Result<Room, RoomsError> {
    let client = ctx.client().ok_or(RoomsError::NotLoggedIn)?;
    // An ID that does not parse cannot name a known room.
    let id = OwnedRoomId::try_from(room.as_str()).map_err(|_| RoomsError::RoomNotFound)?;
    client.get_room(&id).ok_or(RoomsError::RoomNotFound)
}

/// Parses a user ID, or fails with the message the UI shows.
fn parse_user(user: &UserId) -> Result<OwnedUserId, RoomsError> {
    OwnedUserId::try_from(user.as_str()).map_err(|_| RoomsError::Sdk("invalid user id".to_owned()))
}

/// The value kept trimmed, or `None` when it is blank.
fn non_blank(value: Option<String>) -> Option<String> {
    value
        .filter(|value| !value.trim().is_empty())
        .map(|value| value.trim().to_owned())
}

/// Invites a user. The SDK helper `invite_user_by_id` also shares the room history with the
/// invitee in an encrypted room; the raw request we send with a reason does not. So in an
/// encrypted room the reason is dropped and the SDK helper is used (logged), and in an
/// unencrypted room the raw request carries the reason.
async fn invite_user(
    room: &RoomId,
    user: &UserId,
    reason: Option<&str>,
    ctx: &CoreCtx,
) -> Result<(), RoomsError> {
    let room = find_room(room, ctx)?;
    let user = parse_user(user)?;
    let reason = match reason {
        Some(_) if room.encryption_state().is_encrypted() => {
            tracing::info!("invite reason dropped: the room is encrypted, keys are shared");
            None
        }
        other => other,
    };
    let Some(reason) = reason else {
        return room
            .invite_user_by_id(&user)
            .await
            .map_err(RoomsError::from_sdk);
    };
    let mut recipient = InviteUserId::new(user);
    recipient.reason = Some(reason.to_owned());
    let request = InviteRequest::new(
        room.room_id().to_owned(),
        InvitationRecipient::UserId(recipient),
    );
    room.client().send(request).await?;
    Ok(())
}

async fn set_nick(room: &RoomId, name: Option<String>, ctx: &CoreCtx) -> Result<(), RoomsError> {
    let room = find_room(room, ctx)?;
    room.set_own_member_display_name(name)
        .await
        .map(|_| ())
        .map_err(RoomsError::from_sdk)
}

async fn set_direct_flag(room: &RoomId, is_direct: bool, ctx: &CoreCtx) -> Result<(), RoomsError> {
    let room = find_room(room, ctx)?;
    room.set_is_direct(is_direct)
        .await
        .map_err(RoomsError::from_sdk)
}

async fn moderate_user(
    action: Moderation,
    room: &RoomId,
    user: &UserId,
    reason: Option<&str>,
    ctx: &CoreCtx,
) -> Result<(), RoomsError> {
    let room = find_room(room, ctx)?;
    let user = parse_user(user)?;
    let outcome = match action {
        Moderation::Kick => room.kick_user(&user, reason).await,
        Moderation::Ban => room.ban_user(&user, reason).await,
        Moderation::Unban => room.unban_user(&user, reason).await,
    };
    outcome.map_err(RoomsError::from_sdk)
}

/// Results asked for when the caller gives no limit (0).
const DEFAULT_SEARCH_LIMIT: u64 = 20;
/// The most results asked from the homeserver in one search.
const MAX_SEARCH_LIMIT: u64 = 100;

/// The limit sent to the homeserver: 0 means the default, and anything above the maximum is
/// capped to it.
fn search_limit(limit: u64) -> u64 {
    if limit == 0 {
        DEFAULT_SEARCH_LIMIT
    } else {
        limit.min(MAX_SEARCH_LIMIT)
    }
}

async fn search(term: &str, limit: u64, ctx: &CoreCtx) -> Result<Vec<UserHit>, RoomsError> {
    let client: Client = ctx.client().ok_or(RoomsError::NotLoggedIn)?;
    // A blank term has nothing to search for: no request, no results.
    if term.trim().is_empty() {
        return Ok(Vec::new());
    }
    let response = client.search_users(term, search_limit(limit)).await?;
    Ok(response
        .results
        .into_iter()
        .map(|user| UserHit {
            id: UserId::from(user.user_id.as_str()),
            display_name: user.display_name,
            avatar: user.avatar_url.map(|uri| MxcUri::from(uri.as_str())),
        })
        .collect())
}

/// Emits `ActionDone` on success, or the reported failure.
fn answer(request: RequestId, outcome: Result<(), RoomsError>, ctx: &CoreCtx) {
    match outcome {
        Ok(()) => ctx.emit(Event::Rooms(RoomsEvt::ActionDone { request })),
        Err(err) => {
            tracing::warn!(error = %err, "member action failed");
            report(request, &err, ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use matrix_sdk::config::SyncSettings;
    use matrix_sdk::ruma::Int;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{body_json, body_partial_json, method, path, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::{ErrorKind, ListDiff, list_channel};
    use crate::test_util::{self, await_event};

    const ROOM: &str = "!room:localhost";
    const ALICE: &str = "@alice:localhost";
    const BOB: &str = "@bob:localhost";
    const CAROL: &str = "@carol:localhost";
    const DAVE: &str = "@dave:localhost";
    const TIMEOUT: Duration = Duration::from_secs(5);

    /// A mock server, a logged-in client synced with `rooms`, and a core context on it.
    struct Harness {
        server: MatrixMockServer,
        ctx: CoreCtx,
        rx: broadcast::Receiver<Event>,
        _dir: tempfile::TempDir,
    }

    async fn harness(rooms: Value) -> Harness {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        mount_sync(&server, json!({ "next_batch": "s1", "rooms": rooms })).await;
        client.sync_once(SyncSettings::default()).await.unwrap();

        let dir = tempfile::tempdir().unwrap();
        let (events, rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client));
        Harness {
            server,
            ctx,
            rx,
            _dir: dir,
        }
    }

    /// Answers the sync endpoint with `body`.
    async fn mount_sync(server: &MatrixMockServer, body: Value) {
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(server.server())
            .await;
    }

    /// Answers the sync endpoint with `bodies` in turn; the last one repeats.
    async fn mount_sync_sequence(server: &MatrixMockServer, bodies: Vec<Value>) {
        let answered = AtomicUsize::new(0);
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(move |_: &wiremock::Request| {
                let index = answered
                    .fetch_add(1, Ordering::SeqCst)
                    .min(bodies.len() - 1);
                ResponseTemplate::new(200).set_body_json(bodies[index].clone())
            })
            .mount(server.server())
            .await;
    }

    /// Answers the room members endpoint, in case the SDK fetches the list. Same members as
    /// the sync state.
    async fn mount_members(server: &MatrixMockServer, members: Vec<Value>) {
        Mock::given(method("GET"))
            .and(path_regex(r"^/_matrix/client/v3/rooms/.*/members$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "chunk": members })))
            .mount(server.server())
            .await;
    }

    /// A joined `ROOM` whose state holds `state` events.
    fn joined_rooms(state: &[Value]) -> Value {
        json!({
            "join": {
                ROOM: {
                    "state": { "events": state },
                    "timeline": { "events": [], "limited": false, "prev_batch": "p" }
                }
            }
        })
    }

    /// A membership state event of `user` in `ROOM`.
    fn member(user: &str, membership: &str, name: Option<&str>) -> Value {
        let mut content = json!({ "membership": membership });
        if let Some(name) = name {
            content["displayname"] = json!(name);
        }
        json!({
            "type": "m.room.member",
            "event_id": format!("$member_{}:localhost", user.trim_start_matches('@').replace(':', "_")),
            "origin_server_ts": 1,
            "room_id": ROOM,
            "state_key": user,
            "sender": ALICE,
            "content": content,
        })
    }

    /// The membership events of `ROOM`: Alice joined, Bob joined, Carol invited.
    fn member_events() -> Vec<Value> {
        vec![
            member(ALICE, "join", Some("Alice")),
            member(BOB, "join", Some("Bob")),
            member(CAROL, "invite", Some("Carol")),
        ]
    }

    /// A power levels state event of `ROOM` giving each listed user its level.
    fn power_levels(event_id: &str, users: &[(&str, i64)]) -> Value {
        let users: serde_json::Map<String, Value> = users
            .iter()
            .map(|(user, level)| ((*user).to_owned(), json!(level)))
            .collect();
        json!({
            "type": "m.room.power_levels",
            "event_id": event_id,
            "origin_server_ts": 1,
            "room_id": ROOM,
            "state_key": "",
            "sender": ALICE,
            "content": { "users": users },
        })
    }

    /// The state of `ROOM`: creator Alice (power 100), then the member events.
    fn members_state() -> Vec<Value> {
        let mut state = vec![
            json!({
                "type": "m.room.create",
                "event_id": "$create:localhost",
                "origin_server_ts": 1,
                "room_id": ROOM,
                "state_key": "",
                "sender": ALICE,
                "content": { "creator": ALICE },
            }),
            power_levels("$power:localhost", &[(ALICE, 100)]),
        ];
        state.extend(member_events());
        state
    }

    fn row(id: &str, name: Option<&str>, power: i64, state: MemberState) -> Member {
        Member {
            id: UserId::from(id),
            display_name: name.map(str::to_owned),
            avatar: None,
            power_level: power,
            state,
        }
    }

    #[test]
    fn member_mapping_maps_membership_and_power() {
        assert_eq!(member_state(&MembershipState::Join), MemberState::Joined);
        assert_eq!(member_state(&MembershipState::Invite), MemberState::Invited);
        assert_eq!(member_state(&MembershipState::Knock), MemberState::Knocking);
        assert_eq!(member_state(&MembershipState::Ban), MemberState::Banned);
        assert_eq!(member_state(&MembershipState::Leave), MemberState::Left);

        assert_eq!(power_of(UserPowerLevel::Int(Int::from(50))), 50);
        assert_eq!(power_of(UserPowerLevel::Int(Int::from(-1))), -1);
        assert_eq!(power_of(UserPowerLevel::Infinite), i64::MAX);

        let got = member_row(
            UserId::from(ALICE),
            Some("Alice"),
            Some(MxcUri::from("mxc://localhost/alice")),
            UserPowerLevel::Int(Int::from(100)),
            &MembershipState::Join,
        );
        assert_eq!(
            got,
            Member {
                id: UserId::from(ALICE),
                display_name: Some("Alice".to_owned()),
                avatar: Some(MxcUri::from("mxc://localhost/alice")),
                power_level: 100,
                state: MemberState::Joined,
            }
        );
    }

    #[test]
    fn members_sorted_by_power_then_name() {
        let mut rows = vec![
            row("@zed:b.c", Some("Zed"), 0, MemberState::Joined),
            row("@amy:b.c", Some("amy"), 0, MemberState::Joined),
            row("@root:b.c", None, 100, MemberState::Joined),
            row("@bob:b.c", Some("Bob"), 50, MemberState::Joined),
            // Same name: the ID breaks the tie.
            row("@sam2:b.c", Some("Sam"), 0, MemberState::Invited),
            row("@sam1:b.c", Some("Sam"), 0, MemberState::Joined),
        ];
        sort_members(&mut rows);
        let ids: Vec<&str> = rows.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "@root:b.c",
                "@bob:b.c",
                "@amy:b.c",
                "@sam1:b.c",
                "@sam2:b.c",
                "@zed:b.c"
            ]
        );
    }

    #[tokio::test]
    async fn members_stream_emits_initial_list() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        mount_sync(
            &server,
            json!({ "next_batch": "s1", "rooms": joined_rooms(&members_state()) }),
        )
        .await;
        mount_members(&server, member_events()).await;
        client.sync_once(SyncSettings::default()).await.unwrap();

        let dir = tempfile::tempdir().unwrap();
        let (events, _rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client));
        let (sink, mut stream) = list_channel::<Member>(16);
        let room = RoomId::from(ROOM);

        subscribe(
            ListSubscription::new(ListKey::Members(room.clone()), sink),
            room,
            &ctx,
        );

        let first = tokio::time::timeout(TIMEOUT, stream.next())
            .await
            .expect("the member list arrives within 5s");
        assert_eq!(
            first,
            Some(ListDiff::Reset(vec![
                row(ALICE, Some("Alice"), 100, MemberState::Joined),
                row(BOB, Some("Bob"), 0, MemberState::Joined),
                row(CAROL, Some("Carol"), 0, MemberState::Invited),
            ]))
        );
    }

    /// Syncs a second membership change (Dave joins) and checks the list is re-sent.
    #[tokio::test]
    async fn members_stream_resets_on_membership_change() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let first_sync = json!({ "next_batch": "s1", "rooms": joined_rooms(&members_state()) });
        let joined_later = json!({
            "next_batch": "s2",
            "rooms": joined_rooms(&[member(DAVE, "join", Some("Dave"))]),
        });
        // The first answer is the initial state; the second adds Dave.
        mount_sync_sequence(&server, vec![first_sync, joined_later]).await;
        mount_members(&server, member_events()).await;
        client.sync_once(SyncSettings::default()).await.unwrap();

        let dir = tempfile::tempdir().unwrap();
        let (events, _rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client.clone()));
        let (sink, mut stream) = list_channel::<Member>(16);
        let room = RoomId::from(ROOM);
        subscribe(
            ListSubscription::new(ListKey::Members(room.clone()), sink),
            room,
            &ctx,
        );
        let mut list: Vec<Member> = Vec::new();
        let initial = tokio::time::timeout(TIMEOUT, stream.next())
            .await
            .expect("the member list arrives within 5s")
            .expect("the stream is open");
        initial.apply(&mut list).unwrap();
        assert_eq!(list.len(), 3);

        client.sync_once(SyncSettings::default()).await.unwrap();

        tokio::time::timeout(TIMEOUT, async {
            while !list.iter().any(|row| row.id.as_str() == DAVE) {
                let diff = stream.next().await.expect("the stream is open");
                diff.apply(&mut list).unwrap();
            }
        })
        .await
        .expect("Dave shows up within 5s");
        let dave = list.iter().find(|row| row.id.as_str() == DAVE).unwrap();
        assert_eq!(dave.state, MemberState::Joined);
        assert_eq!(list.len(), 4);
    }

    #[tokio::test]
    async fn invite_emits_action_done() {
        let mut h = harness(joined_rooms(&members_state())).await;
        Mock::given(method("POST"))
            .and(path_regex(r"^/_matrix/client/v3/rooms/.*/invite$"))
            .and(body_partial_json(json!({ "user_id": DAVE })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        invite(
            request,
            RoomId::from(ROOM),
            UserId::from(DAVE),
            None,
            &h.ctx,
        )
        .await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        h.server.server().verify().await;
    }

    #[tokio::test]
    async fn kick_ban_unban_send_reason() {
        let mut h = harness(joined_rooms(&members_state())).await;
        for (action, endpoint) in [
            (Moderation::Kick, "kick"),
            (Moderation::Ban, "ban"),
            (Moderation::Unban, "unban"),
        ] {
            Mock::given(method("POST"))
                .and(path_regex(format!(
                    r"^/_matrix/client/v3/rooms/.*/{endpoint}$"
                )))
                .and(body_partial_json(
                    json!({ "user_id": BOB, "reason": endpoint }),
                ))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
                .expect(1)
                .mount(h.server.server())
                .await;
            let request = RequestId::next();

            moderate(
                request,
                action,
                RoomId::from(ROOM),
                UserId::from(BOB),
                Some(endpoint.to_owned()),
                &h.ctx,
            )
            .await;

            let got = await_event(&mut h.rx, TIMEOUT, |evt| {
                matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
            })
            .await;
            assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        }
        h.server.server().verify().await;
    }

    #[tokio::test]
    async fn search_users_maps_results() {
        let mut h = harness(json!({})).await;
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/user_directory/search"))
            .and(body_partial_json(json!({ "search_term": "bo" })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "limited": false,
                "results": [
                    {
                        "user_id": BOB,
                        "display_name": "Bob",
                        "avatar_url": "mxc://localhost/bob"
                    },
                    { "user_id": "@bogus:localhost" }
                ]
            })))
            .expect(1)
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        search_users(request, "bo".to_owned(), 10, &h.ctx).await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::UserSearchResults { request: got, .. }) if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Rooms(RoomsEvt::UserSearchResults {
                request,
                users: vec![
                    UserHit {
                        id: UserId::from(BOB),
                        display_name: Some("Bob".to_owned()),
                        avatar: Some(MxcUri::from("mxc://localhost/bob")),
                    },
                    UserHit {
                        id: UserId::from("@bogus:localhost"),
                        display_name: None,
                        avatar: None,
                    },
                ],
            }))
        );
        h.server.server().verify().await;
    }

    #[tokio::test]
    async fn existing_profile_emits_user_profile() {
        let mut h = harness(json!({})).await;
        Mock::given(method("GET"))
            .and(path_regex(r"^/_matrix/client/v3/profile/.*$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "displayname": "Bob"
            })))
            .expect(1)
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        user_profile(request, UserId::from(BOB), &h.ctx).await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::UserProfile { request: got, .. }) if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Rooms(RoomsEvt::UserProfile {
                request,
                user: UserId::from(BOB),
            }))
        );
        h.server.server().verify().await;
    }

    #[tokio::test]
    async fn missing_profile_reports_not_found() {
        let mut h = harness(json!({})).await;
        Mock::given(method("GET"))
            .and(path_regex(r"^/_matrix/client/v3/profile/.*$"))
            .respond_with(ResponseTemplate::new(404).set_body_json(json!({
                "errcode": "M_NOT_FOUND",
                "error": "Profile not found"
            })))
            .expect(1)
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        user_profile(request, UserId::from("@ghost:localhost"), &h.ctx).await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { area: Area::Rooms, request: Some(got), .. } if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::NotFound,
            })
        );
        h.server.server().verify().await;
    }

    #[tokio::test]
    async fn unknown_room_reports_not_found() {
        let mut h = harness(json!({})).await;
        let request = RequestId::next();

        invite(
            request,
            RoomId::from("!missing:localhost"),
            UserId::from(BOB),
            None,
            &h.ctx,
        )
        .await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { area: Area::Rooms, request: Some(got), .. } if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::NotFound,
            })
        );
    }

    #[tokio::test]
    async fn invalid_user_reports_error() {
        let mut h = harness(joined_rooms(&members_state())).await;
        let request = RequestId::next();

        invite(
            request,
            RoomId::from(ROOM),
            UserId::from("not a user id"),
            None,
            &h.ctx,
        )
        .await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { area: Area::Rooms, request: Some(got), .. } if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::Other("invalid user id".to_owned()),
            })
        );
    }

    #[tokio::test]
    async fn no_client_reports_auth() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), tx);
        let request = RequestId::next();

        search_users(request, "bo".to_owned(), 10, &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { area: Area::Rooms, request: Some(got), .. } if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::Auth,
            })
        );
    }

    /// A promoted member moves up the list: the power level change re-sends the list.
    #[tokio::test]
    async fn members_stream_resets_on_power_level_change() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let first_sync = json!({ "next_batch": "s1", "rooms": joined_rooms(&members_state()) });
        // Carol (invited, 0) is promoted to 50: she goes ahead of Bob.
        let promoted = json!({
            "next_batch": "s2",
            "rooms": joined_rooms(&[power_levels("$power2:localhost", &[(ALICE, 100), (CAROL, 50)])]),
        });
        mount_sync_sequence(&server, vec![first_sync, promoted]).await;
        mount_members(&server, member_events()).await;
        client.sync_once(SyncSettings::default()).await.unwrap();

        let dir = tempfile::tempdir().unwrap();
        let (events, _rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client.clone()));
        let (sink, mut stream) = list_channel::<Member>(16);
        let room = RoomId::from(ROOM);
        subscribe(
            ListSubscription::new(ListKey::Members(room.clone()), sink),
            room,
            &ctx,
        );
        let mut list: Vec<Member> = Vec::new();
        let initial = tokio::time::timeout(TIMEOUT, stream.next())
            .await
            .expect("the member list arrives within 5s")
            .expect("the stream is open");
        initial.apply(&mut list).unwrap();
        assert_eq!(list[1].id.as_str(), BOB);

        client.sync_once(SyncSettings::default()).await.unwrap();

        tokio::time::timeout(TIMEOUT, async {
            while !list
                .iter()
                .any(|row| row.id.as_str() == CAROL && row.power_level == 50)
            {
                let diff = stream.next().await.expect("the stream is open");
                diff.apply(&mut list).unwrap();
            }
        })
        .await
        .expect("Carol is promoted within 5s");
        let ids: Vec<&str> = list.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(ids, [ALICE, CAROL, BOB]);
    }

    /// Logging out (the client goes away) ends the list with an empty reset.
    #[tokio::test]
    async fn client_change_ends_the_list() {
        let h = harness(joined_rooms(&members_state())).await;
        mount_members(&h.server, member_events()).await;
        let room = RoomId::from(ROOM);
        let (sink, mut stream) = list_channel::<Member>(16);
        subscribe(
            ListSubscription::new(ListKey::Members(room.clone()), sink),
            room,
            &h.ctx,
        );
        let first = tokio::time::timeout(TIMEOUT, stream.next())
            .await
            .expect("the member list arrives within 5s");
        assert!(matches!(first, Some(ListDiff::Reset(rows)) if rows.len() == 3));

        h.ctx.set_client(None);

        let cleared = tokio::time::timeout(TIMEOUT, stream.next())
            .await
            .expect("the list ends within 5s");
        assert_eq!(cleared, Some(ListDiff::Reset(Vec::new())));
        let end = tokio::time::timeout(TIMEOUT, stream.next())
            .await
            .expect("the stream ends within 5s");
        assert_eq!(end, None);
    }

    /// Dropping the stream ends the producer task.
    #[tokio::test]
    async fn dropping_the_stream_ends_the_producer() {
        let h = harness(joined_rooms(&members_state())).await;
        mount_members(&h.server, member_events()).await;
        let (sink, mut stream) = list_channel::<Member>(16);
        let room = RoomId::from(ROOM);
        let task = tokio::spawn(produce(sink, room, h.ctx.clone()));

        let first = tokio::time::timeout(TIMEOUT, stream.next())
            .await
            .expect("the member list arrives within 5s");
        assert!(matches!(first, Some(ListDiff::Reset(_))));
        drop(stream);

        tokio::time::timeout(TIMEOUT, task)
            .await
            .expect("the producer ends within 5s")
            .expect("the producer does not panic");
    }

    /// A room still missing after the next sync response ends the list: empty, with NotFound.
    #[tokio::test]
    async fn missing_room_ends_empty_after_a_sync() {
        let mut h = harness(json!({})).await;
        let room = RoomId::from("!missing:localhost");
        let (sink, mut stream) = list_channel::<Member>(16);
        subscribe(
            ListSubscription::new(ListKey::Members(room.clone()), sink),
            room,
            &h.ctx,
        );
        // The producer subscribes to the sync updates before this request is answered, so
        // this sync response is the one it waits for.
        let client = h.ctx.client().expect("the harness client");
        client.sync_once(SyncSettings::default()).await.unwrap();

        let first = tokio::time::timeout(TIMEOUT, stream.next())
            .await
            .expect("the list ends within 5s");
        assert_eq!(first, Some(ListDiff::Reset(Vec::new())));
        let end = tokio::time::timeout(TIMEOUT, stream.next())
            .await
            .expect("the stream ends within 5s");
        assert_eq!(end, None);

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(
                evt,
                Event::Error {
                    area: Area::Rooms,
                    request: None,
                    ..
                }
            )
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Rooms,
                request: None,
                kind: ErrorKind::NotFound,
            })
        );
    }

    /// An invalid room ID ends the list with an empty reset, then reports it.
    #[tokio::test]
    async fn invalid_room_id_ends_empty() {
        let mut h = harness(json!({})).await;
        let room = RoomId::from("not a room id");
        let (sink, mut stream) = list_channel::<Member>(16);
        subscribe(
            ListSubscription::new(ListKey::Members(room.clone()), sink),
            room,
            &h.ctx,
        );

        let first = tokio::time::timeout(TIMEOUT, stream.next())
            .await
            .expect("the list ends within 5s");
        assert_eq!(first, Some(ListDiff::Reset(Vec::new())));
        let end = tokio::time::timeout(TIMEOUT, stream.next())
            .await
            .expect("the stream ends within 5s");
        assert_eq!(end, None);

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(
                evt,
                Event::Error {
                    area: Area::Rooms,
                    request: None,
                    ..
                }
            )
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Rooms,
                request: None,
                kind: ErrorKind::NotFound,
            })
        );
    }

    /// Like `harness`, with our own member event (joined as "Me") in the room state.
    async fn harness_with_own_member() -> Harness {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let me = client
            .user_id()
            .expect("the mock client is logged in")
            .to_string();
        let mut state = members_state();
        state.push(member(&me, "join", Some("Me")));
        mount_sync(
            &server,
            json!({ "next_batch": "s1", "rooms": joined_rooms(&state) }),
        )
        .await;
        client.sync_once(SyncSettings::default()).await.unwrap();

        let dir = tempfile::tempdir().unwrap();
        let (events, rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client));
        Harness {
            server,
            ctx,
            rx,
            _dir: dir,
        }
    }

    #[tokio::test]
    async fn invite_with_reason_sends_reason() {
        let mut h = harness(joined_rooms(&members_state())).await;
        Mock::given(method("POST"))
            .and(path_regex(r"^/_matrix/client/v3/rooms/.*/invite$"))
            .and(body_partial_json(
                json!({ "user_id": DAVE, "reason": "welcome" }),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        invite(
            request,
            RoomId::from(ROOM),
            UserId::from(DAVE),
            Some("welcome".to_owned()),
            &h.ctx,
        )
        .await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        h.server.server().verify().await;
    }

    #[tokio::test]
    async fn set_room_nick_puts_member_event_when_joined() {
        let mut h = harness_with_own_member().await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/rooms/.*/state/m\.room\.member/.*$",
            ))
            .and(body_partial_json(
                json!({ "membership": "join", "displayname": "Nick" }),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "event_id": "$nick:localhost"
            })))
            .expect(1)
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        set_room_nick(request, RoomId::from(ROOM), Some("Nick".to_owned()), &h.ctx).await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        h.server.server().verify().await;
    }

    /// Without our member event in the store, the SDK cannot rewrite it: an error answers.
    #[tokio::test]
    async fn set_room_nick_fails_without_member_event() {
        let mut h = harness(joined_rooms(&members_state())).await;
        let request = RequestId::next();

        set_room_nick(request, RoomId::from(ROOM), None, &h.ctx).await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { area: Area::Rooms, request: Some(got), .. } if *got == request)
        })
        .await;
        assert!(matches!(
            got,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(got),
                kind: ErrorKind::Other(_),
            }) if got == request
        ));
    }

    #[tokio::test]
    async fn set_direct_true_marks_room_for_members() {
        let mut h = harness(joined_rooms(&members_state())).await;
        mount_members(&h.server, member_events()).await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/user/.*/account_data/m\.direct$",
            ))
            .and(body_partial_json(json!({ (BOB): [ROOM] })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        set_direct(request, RoomId::from(ROOM), true, &h.ctx).await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        h.server.server().verify().await;
    }

    #[tokio::test]
    async fn set_direct_unknown_room_is_not_found() {
        let mut h = harness(json!({})).await;
        let request = RequestId::next();

        set_direct(request, RoomId::from("!missing:localhost"), true, &h.ctx).await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { area: Area::Rooms, request: Some(got), .. } if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::NotFound,
            })
        );
    }

    /// Matches a request whose JSON body has no `key`, or has it as null.
    struct WithoutKey(&'static str);

    impl wiremock::Match for WithoutKey {
        fn matches(&self, request: &wiremock::Request) -> bool {
            serde_json::from_slice::<Value>(&request.body)
                .is_ok_and(|body| body.get(self.0).is_none_or(Value::is_null))
        }
    }

    /// Like `harness`, with `body` as the first sync response (account data, encryption...).
    async fn harness_with_body(body: Value) -> Harness {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        mount_sync(&server, body).await;
        client.sync_once(SyncSettings::default()).await.unwrap();

        let dir = tempfile::tempdir().unwrap();
        let (events, rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client));
        Harness {
            server,
            ctx,
            rx,
            _dir: dir,
        }
    }

    /// The state event that turns `ROOM` encrypted.
    fn encryption_event() -> Value {
        json!({
            "type": "m.room.encryption",
            "event_id": "$encryption:localhost",
            "origin_server_ts": 1,
            "room_id": ROOM,
            "state_key": "",
            "sender": ALICE,
            "content": { "algorithm": "m.megolm.v1.aes-sha2" },
        })
    }

    /// An encrypted `ROOM` with the usual members: an invite goes through the SDK helper.
    #[tokio::test]
    async fn invite_with_reason_in_encrypted_room_uses_sdk_path() {
        let mut state = members_state();
        state.push(encryption_event());
        let mut h = harness_with_body(json!({
            "next_batch": "s1",
            "rooms": joined_rooms(&state),
        }))
        .await;
        Mock::given(method("POST"))
            .and(path_regex(r"^/_matrix/client/v3/rooms/.*/invite$"))
            .and(body_partial_json(json!({ "user_id": DAVE })))
            .and(WithoutKey("reason"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        invite(
            request,
            RoomId::from(ROOM),
            UserId::from(DAVE),
            Some("welcome".to_owned()),
            &h.ctx,
        )
        .await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        h.server.server().verify().await;
    }

    /// A blank reason is no reason: the invite request carries none.
    #[tokio::test]
    async fn invite_with_blank_reason_sends_no_reason() {
        let mut h = harness(joined_rooms(&members_state())).await;
        Mock::given(method("POST"))
            .and(path_regex(r"^/_matrix/client/v3/rooms/.*/invite$"))
            .and(body_partial_json(json!({ "user_id": DAVE })))
            .and(WithoutKey("reason"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        invite(
            request,
            RoomId::from(ROOM),
            UserId::from(DAVE),
            Some("   ".to_owned()),
            &h.ctx,
        )
        .await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        h.server.server().verify().await;
    }

    #[tokio::test]
    async fn invite_with_reason_forbidden_is_forbidden() {
        let mut h = harness(joined_rooms(&members_state())).await;
        Mock::given(method("POST"))
            .and(path_regex(r"^/_matrix/client/v3/rooms/.*/invite$"))
            .and(body_partial_json(json!({ "reason": "welcome" })))
            .respond_with(ResponseTemplate::new(403).set_body_json(json!({
                "errcode": "M_FORBIDDEN",
                "error": "You are not allowed to invite"
            })))
            .expect(1)
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        invite(
            request,
            RoomId::from(ROOM),
            UserId::from(DAVE),
            Some("welcome".to_owned()),
            &h.ctx,
        )
        .await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { area: Area::Rooms, request: Some(got), .. } if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::Forbidden,
            })
        );
        h.server.server().verify().await;
    }

    /// Blank resets our per-room name: the member event goes out with no displayname.
    #[tokio::test]
    async fn set_room_nick_blank_resets_to_global_name() {
        let mut h = harness_with_own_member().await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/rooms/.*/state/m\.room\.member/.*$",
            ))
            .and(body_partial_json(json!({ "membership": "join" })))
            .and(WithoutKey("displayname"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "event_id": "$nick:localhost"
            })))
            .expect(1)
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        set_room_nick(request, RoomId::from(ROOM), Some("  ".to_owned()), &h.ctx).await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        h.server.server().verify().await;
    }

    #[tokio::test]
    async fn set_room_nick_none_resets_to_global_name() {
        let mut h = harness_with_own_member().await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/rooms/.*/state/m\.room\.member/.*$",
            ))
            .and(body_partial_json(json!({ "membership": "join" })))
            .and(WithoutKey("displayname"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "event_id": "$nick:localhost"
            })))
            .expect(1)
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        set_room_nick(request, RoomId::from(ROOM), None, &h.ctx).await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        h.server.server().verify().await;
    }

    /// Unmarking the only direct room leaves the `m.direct` content empty.
    #[tokio::test]
    async fn set_direct_false_unmarks_room() {
        let mut h = harness_with_body(json!({
            "next_batch": "s1",
            "rooms": joined_rooms(&members_state()),
            "account_data": {
                "events": [{
                    "type": "m.direct",
                    "content": { (BOB): [ROOM] },
                }],
            },
        }))
        .await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/user/.*/account_data/m\.direct$",
            ))
            .and(body_json(json!({})))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        set_direct(request, RoomId::from(ROOM), false, &h.ctx).await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        h.server.server().verify().await;
    }

    #[test]
    fn search_limit_defaults_and_caps() {
        assert_eq!(search_limit(0), 20);
        assert_eq!(search_limit(1), 1);
        assert_eq!(search_limit(100), 100);
        assert_eq!(search_limit(500), 100);
    }

    /// A limit above the maximum is sent capped.
    #[tokio::test]
    async fn search_sends_the_capped_limit() {
        let mut h = harness(json!({})).await;
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/user_directory/search"))
            .and(body_partial_json(json!({ "limit": 100 })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "limited": false,
                "results": []
            })))
            .expect(1)
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        search_users(request, "bo".to_owned(), 500, &h.ctx).await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::UserSearchResults { request: got, .. }) if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Rooms(RoomsEvt::UserSearchResults {
                request,
                users: Vec::new(),
            }))
        );
        h.server.server().verify().await;
    }

    /// A blank term answers with no results and sends no request.
    #[tokio::test]
    async fn blank_search_term_sends_no_request() {
        let mut h = harness(json!({})).await;
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/user_directory/search"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "limited": false,
                "results": []
            })))
            .expect(0)
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        search_users(request, "   ".to_owned(), 10, &h.ctx).await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::UserSearchResults { request: got, .. }) if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Rooms(RoomsEvt::UserSearchResults {
                request,
                users: Vec::new(),
            }))
        );
        h.server.server().verify().await;
    }
}
