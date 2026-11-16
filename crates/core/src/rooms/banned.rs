//! Room settings: banned users. The members with a `ban` membership, with the reason and the
//! sender of the ban, from the local state. `can_unban` tells whether we may lift a ban.

use matrix_sdk::room::RoomMember;
use matrix_sdk::{Room, RoomMemberships};

use super::general::find;
use super::{RoomsError, report};
use crate::api::rooms::BannedMember;
use crate::api::{Event, RequestId, RoomId, RoomsEvt, UserId};
use crate::ctx::CoreCtx;

/// Answers `RoomsEvt::Banned` with the banned members of `room`, sorted for display.
pub(super) async fn list(request: RequestId, room: RoomId, ctx: &CoreCtx) {
    let outcome = match find(&room, ctx) {
        Ok(local) => banned_of(&local).await,
        Err(err) => Err(err),
    };
    match outcome {
        Ok((banned, can_unban)) => ctx.emit(Event::Rooms(RoomsEvt::Banned {
            request,
            room,
            banned,
            can_unban,
        })),
        Err(err) => report(request, &err, ctx),
    }
}

/// The banned members of `room`, and whether we can unban them.
async fn banned_of(room: &Room) -> Result<(Vec<BannedMember>, bool), RoomsError> {
    let members = room
        .members_no_sync(RoomMemberships::BAN)
        .await
        .map_err(RoomsError::from_sdk)?;
    let levels = room
        .power_levels()
        .await
        .map_err(|err| RoomsError::from_sdk(err.into()))?;
    let can_unban = levels.user_can_ban(room.own_user_id());
    let mut banned: Vec<BannedMember> = members.iter().map(to_vm).collect();
    sort_banned(&mut banned);
    Ok((banned, can_unban))
}

/// Converts one banned member into its row.
fn to_vm(member: &RoomMember) -> BannedMember {
    let event = member.event();
    BannedMember {
        user: UserId::from(member.user_id().as_str()),
        display_name: member.display_name().map(str::to_owned),
        reason: event.reason().map(str::to_owned),
        banned_by: UserId::from(event.sender().as_str()),
    }
}

/// Orders banned members like the member list: by name (case-insensitive, the display name or
/// else the ID), then by ID.
fn sort_banned(banned: &mut [BannedMember]) {
    banned.sort_by_cached_key(|member| (sort_name(member), member.user.clone()));
}

/// The name a banned member is sorted by.
fn sort_name(member: &BannedMember) -> String {
    member
        .display_name
        .as_deref()
        .unwrap_or(member.user.as_str())
        .to_lowercase()
}

#[cfg(test)]
mod tests {
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};

    use super::super::upgrade::test_support::{
        CAROL, ROOM, answer_of, create_event, levels_event, synced_ctx,
    };
    use super::*;
    use crate::api::{Area, ErrorKind};

    /// A ban of `user` in `ROOM` by `sender`, with an optional display name and reason.
    fn ban(user: &str, name: Option<&str>, sender: &str, reason: Option<&str>) -> Value {
        json!({
            "type": "m.room.member",
            "event_id": format!("$ban_{}:localhost", user.trim_start_matches('@').replace(':', "_")),
            "origin_server_ts": 1,
            "room_id": ROOM,
            "state_key": user,
            "sender": sender,
            "content": { "membership": "ban", "displayname": name, "reason": reason },
        })
    }

    #[tokio::test]
    async fn banned_lists_banned_members_with_reason_and_sender() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let own = client.user_id().unwrap().to_string();
        let state = vec![
            create_event(CAROL, "9"),
            levels_event(&[(own.as_str(), 100)]),
            // Sorted by display name, not by ID: @zed ("Alpha") before @ann ("Zulu").
            ban("@ann:localhost", Some("Zulu"), CAROL, Some("spam")),
            ban("@zed:localhost", Some("Alpha"), &own, None),
        ];
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), state).await;
        let request = RequestId::next();

        list(request, RoomId::from(ROOM), &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::Banned {
                request,
                room: RoomId::from(ROOM),
                banned: vec![
                    BannedMember {
                        user: UserId::from("@zed:localhost"),
                        display_name: Some("Alpha".to_owned()),
                        reason: None,
                        banned_by: UserId::from(own.as_str()),
                    },
                    BannedMember {
                        user: UserId::from("@ann:localhost"),
                        display_name: Some("Zulu".to_owned()),
                        reason: Some("spam".to_owned()),
                        banned_by: UserId::from(CAROL),
                    },
                ],
                can_unban: true,
            }))
        );
    }

    #[tokio::test]
    async fn banned_empty() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let own = client.user_id().unwrap().to_string();
        let state = vec![create_event(CAROL, "9"), levels_event(&[(own.as_str(), 0)])];
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), state).await;
        let request = RequestId::next();

        list(request, RoomId::from(ROOM), &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::Banned {
                request,
                room: RoomId::from(ROOM),
                banned: Vec::new(),
                can_unban: false,
            }))
        );
    }

    #[tokio::test]
    async fn banned_unknown_room_error() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), Vec::new()).await;
        let request = RequestId::next();

        list(request, RoomId::from("!unknown:localhost"), &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::NotFound,
            })
        );
    }
}
