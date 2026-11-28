//! Our own removal from a room: a kick or a ban by someone else. Read from our member event in
//! the local state: its sender is the actor, its reason is the reason. A leave we chose is not a
//! removal.

use matrix_sdk::Room;
use matrix_sdk::ruma::events::room::member::MembershipState;

use super::general::find;
use super::notify::sender_name;
use super::{RoomsError, report};
use crate::api::rooms::Removal;
use crate::api::{Event, RequestId, RoomId, RoomsEvt};
use crate::ctx::CoreCtx;

/// Answers `RoomsEvt::Removal` with who removed us from `room`, and why.
pub(super) async fn answer(request: RequestId, room: RoomId, ctx: &CoreCtx) {
    let outcome = match find(&room, ctx) {
        Ok(local) => removal_of(&local).await,
        Err(err) => Err(err),
    };
    match outcome {
        Ok(removal) => ctx.emit(Event::Rooms(RoomsEvt::Removal {
            request,
            room,
            removal,
        })),
        Err(err) => report(request, &err, ctx),
    }
}

/// The removal of our own member event in `room`: `None` when we are not removed (joined, invited,
/// or we left by ourselves).
async fn removal_of(room: &Room) -> Result<Option<Removal>, RoomsError> {
    let own = room.own_user_id();
    let Some(member) = room
        .get_member_no_sync(own)
        .await
        .map_err(RoomsError::from_sdk)?
    else {
        return Ok(None);
    };
    let banned = match member.membership() {
        MembershipState::Leave => false,
        MembershipState::Ban => true,
        _ => return Ok(None),
    };
    let event = member.event();
    let actor = event.sender();
    if actor == own {
        return Ok(None);
    }
    Ok(Some(Removal {
        banned,
        actor: crate::api::UserId::from(actor.as_str()),
        actor_name: sender_name(room, actor).await,
        reason: event.reason().map(str::to_owned),
    }))
}

#[cfg(test)]
mod tests {
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};

    use super::super::upgrade::test_support::{CAROL, ROOM, TIMEOUT, create_event, synced_ctx};
    use super::*;
    use crate::api::{Area, ErrorKind};
    use crate::test_util::await_event;
    use tokio::sync::broadcast;

    /// The answer to `request`: the removal that carries it, or an error for it.
    async fn answer_of(rx: &mut broadcast::Receiver<Event>, request: RequestId) -> Option<Event> {
        await_event(rx, TIMEOUT, |evt| match evt {
            Event::Rooms(RoomsEvt::Removal { request: got, .. }) => *got == request,
            Event::Error {
                area: Area::Rooms,
                request: Some(got),
                ..
            } => *got == request,
            _ => false,
        })
        .await
    }

    /// Our own member event in `ROOM`, with `membership`, sent by `sender`.
    fn own_member(own: &str, membership: &str, sender: &str, reason: Option<&str>) -> Value {
        json!({
            "type": "m.room.member",
            "event_id": "$own:localhost",
            "origin_server_ts": 1,
            "room_id": ROOM,
            "state_key": own,
            "sender": sender,
            "content": { "membership": membership, "reason": reason },
        })
    }

    /// The sender that stands for the client's own user ID.
    const SELF: &str = "self";

    /// A context whose client is `own`, with the room state `own` removed by `sender`.
    async fn removed(
        membership: &str,
        sender: &str,
        reason: Option<&str>,
    ) -> (
        CoreCtx,
        tokio::sync::broadcast::Receiver<Event>,
        tempfile::TempDir,
        MatrixMockServer,
    ) {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let own = client.user_id().unwrap().to_string();
        let state = vec![
            create_event(CAROL, "9"),
            own_member(
                &own,
                membership,
                if sender == SELF { &own } else { sender },
                reason,
            ),
        ];
        let (ctx, rx) = synced_ctx(&server, client, dir.path(), state).await;
        (ctx, rx, dir, server)
    }

    #[tokio::test]
    async fn kick_reads_the_actor_and_the_reason() {
        let (ctx, mut rx, _dir, _server) = removed("leave", CAROL, Some("off topic")).await;
        let request = RequestId::next();

        answer(request, RoomId::from(ROOM), &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::Removal {
                request,
                room: RoomId::from(ROOM),
                removal: Some(Removal {
                    banned: false,
                    actor: crate::api::UserId::from(CAROL),
                    actor_name: CAROL.to_owned(),
                    reason: Some("off topic".to_owned()),
                }),
            }))
        );
    }

    #[tokio::test]
    async fn ban_is_marked_banned() {
        let (ctx, mut rx, _dir, _server) = removed("ban", CAROL, None).await;
        let request = RequestId::next();

        answer(request, RoomId::from(ROOM), &ctx).await;

        let Some(Event::Rooms(RoomsEvt::Removal {
            removal: Some(removal),
            ..
        })) = answer_of(&mut rx, request).await
        else {
            panic!("expected a removal");
        };
        assert!(removal.banned);
        assert_eq!(removal.reason, None);
    }

    #[tokio::test]
    async fn leave_by_ourselves_is_no_removal() {
        let (ctx, mut rx, _dir, _server) = removed("leave", SELF, None).await;
        let request = RequestId::next();

        answer(request, RoomId::from(ROOM), &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::Removal {
                request,
                room: RoomId::from(ROOM),
                removal: None,
            }))
        );
    }

    #[tokio::test]
    async fn unknown_room_is_an_error() {
        let (ctx, mut rx, _dir, _server) = removed("leave", CAROL, None).await;
        let request = RequestId::next();

        answer(request, RoomId::from("!nowhere:localhost"), &ctx).await;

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
