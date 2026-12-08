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
use matrix_sdk::ruma::events::direct::DirectEventContent;
use matrix_sdk::ruma::events::room::member::MembershipState;
use matrix_sdk::ruma::events::room::power_levels::UserPowerLevel;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{OwnedRoomId, OwnedUserId};
use matrix_sdk::sync::{RoomUpdate, State};
use matrix_sdk::{Client, Room, RoomMemberships};
use tokio::sync::broadcast::error::{RecvError, TryRecvError};

use super::{RoomsError, report, report_command};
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
    if !is_direct {
        return room
            .set_is_direct(false)
            .await
            .map_err(RoomsError::from_sdk);
    }
    mark_direct(&room).await
}

/// Marks a room in `m.direct`, keyed by each other active member. The SDK's `set_is_direct` keys
/// the room by other members only, so a room with nobody else would stay unmarked: such a room is
/// keyed by the user's own id instead, so the mark still lands in `m.direct`.
async fn mark_direct(room: &Room) -> Result<(), RoomsError> {
    let client = room.client();
    let mut content = client
        .account()
        .account_data::<DirectEventContent>()
        .await
        .map_err(RoomsError::from_sdk)?
        .map(|raw| raw.deserialize())
        .transpose()
        .map_err(|err| RoomsError::Sdk(err.to_string()))?
        .unwrap_or_default();
    let own: OwnedUserId = room.own_user_id().to_owned();
    let members = room
        .members(RoomMemberships::ACTIVE)
        .await
        .map_err(RoomsError::from_sdk)?;
    let mut targets: Vec<OwnedUserId> = members
        .iter()
        .map(|member| member.user_id().to_owned())
        .filter(|user| *user != own)
        .collect();
    if targets.is_empty() {
        targets.push(own);
    }
    let room_id: OwnedRoomId = room.room_id().to_owned();
    for user in &targets {
        let entry = content.entry((&**user).into()).or_default();
        if !entry.contains(&room_id) {
            entry.push(room_id.clone());
        }
    }
    client
        .account()
        .set_account_data(content)
        .await
        .map_err(RoomsError::from_sdk)?;
    Ok(())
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
            report_command(request, &err, ctx);
        }
    }
}

#[cfg(test)]
mod tests;
