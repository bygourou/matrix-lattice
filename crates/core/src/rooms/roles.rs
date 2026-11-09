//! 2.12 Roles & permissions: the room's power levels. Reads come from the local state; writes
//! are `m.room.power_levels` state events sent through the SDK. Nothing checks that our own
//! level allows the change: the server refuses it.

use matrix_sdk::Room;
use matrix_sdk::ruma::events::TimelineEventType;
use matrix_sdk::ruma::events::room::power_levels::{
    RoomPowerLevels, RoomPowerLevelsEventContent, UserPowerLevel as Level,
};
use matrix_sdk::ruma::{Int, OwnedUserId};

use super::general::{answer, find};
use super::{RoomsError, report};
use crate::api::rooms::{EventPowerLevel, Permissions, PowerDefaults, UserPowerLevel};
use crate::api::{Event, RequestId, RoomId, RoomsEvt, UserId};
use crate::ctx::CoreCtx;

/// Answers `RoomsEvt::Permissions`.
pub(super) async fn get(request: RequestId, room: RoomId, ctx: &CoreCtx) {
    let outcome = match find(&room, ctx) {
        Ok(room) => permissions(&room).await,
        Err(err) => Err(err),
    };
    match outcome {
        Ok(permissions) => ctx.emit(Event::Rooms(RoomsEvt::Permissions {
            request,
            permissions,
        })),
        Err(err) => {
            tracing::warn!(error = %err, "reading permissions failed");
            report(request, &err, ctx);
        }
    }
}

/// Sets one user's level. The SDK drops the entry when the level equals the room default.
pub(super) async fn set_user_level(
    request: RequestId,
    room: RoomId,
    user: UserId,
    level: i64,
    ctx: &CoreCtx,
) {
    let outcome = match find(&room, ctx) {
        Ok(room) => set_user(&room, &user, level).await,
        Err(err) => Err(err),
    };
    answer(request, outcome, ctx);
}

/// Sets the level needed for an event type.
pub(super) async fn set_event_level(
    request: RequestId,
    room: RoomId,
    event_type: String,
    level: i64,
    ctx: &CoreCtx,
) {
    let outcome = match find(&room, ctx) {
        Ok(room) => set_event(&room, &event_type, level).await,
        Err(err) => Err(err),
    };
    answer(request, outcome, ctx);
}

/// Sets the room-wide defaults.
pub(super) async fn set_defaults(
    request: RequestId,
    room: RoomId,
    defaults: PowerDefaults,
    ctx: &CoreCtx,
) {
    let outcome = match find(&room, ctx) {
        Ok(room) => set_all_defaults(&room, defaults).await,
        Err(err) => Err(err),
    };
    answer(request, outcome, ctx);
}

/// Builds the permissions of a room from its local state.
async fn permissions(room: &Room) -> Result<Permissions, RoomsError> {
    let levels = room
        .power_levels()
        .await
        .map_err(|err| RoomsError::Sdk(err.to_string()))?;
    let own = OwnedUserId::from(room.own_user_id());

    let mut users: Vec<UserPowerLevel> = levels
        .users
        .iter()
        .map(|(user, level)| UserPowerLevel {
            user: UserId::from(user.as_str()),
            level: i64::from(*level),
        })
        .collect();
    users.sort_by(|a, b| {
        b.level
            .cmp(&a.level)
            .then_with(|| a.user.as_str().cmp(b.user.as_str()))
    });

    Ok(Permissions {
        room: RoomId::from(room.room_id().as_str()),
        defaults: defaults_of(&levels),
        events: levels
            .events
            .iter()
            .map(|(kind, level)| EventPowerLevel {
                event_type: kind.to_string(),
                level: i64::from(*level),
            })
            .collect(),
        users,
        own_level: power_of(levels.for_user(&own)),
    })
}

/// The room-wide defaults of a set of power levels.
fn defaults_of(levels: &RoomPowerLevels) -> PowerDefaults {
    PowerDefaults {
        users_default: i64::from(levels.users_default),
        events_default: i64::from(levels.events_default),
        state_default: i64::from(levels.state_default),
        ban: i64::from(levels.ban),
        kick: i64::from(levels.kick),
        invite: i64::from(levels.invite),
        redact: i64::from(levels.redact),
    }
}

/// The contract's level. A room creator (room version 12 and later) has an infinite level:
/// it sorts above every integer level.
fn power_of(level: Level) -> i64 {
    match level {
        Level::Int(level) => i64::from(level),
        Level::Infinite => i64::MAX,
        _ => 0,
    }
}

/// A level as the SDK stores it. Levels outside the range JSON numbers can hold are refused.
fn to_int(level: i64) -> Result<Int, RoomsError> {
    Int::new(level).ok_or_else(|| RoomsError::Sdk(format!("power level {level} is out of range")))
}

/// Parses a user ID, or fails with the message the UI shows.
fn parse_user(user: &UserId) -> Result<OwnedUserId, RoomsError> {
    OwnedUserId::try_from(user.as_str()).map_err(|_| RoomsError::Sdk("invalid user id".to_owned()))
}

async fn set_user(room: &Room, user: &UserId, level: i64) -> Result<(), RoomsError> {
    let user = parse_user(user)?;
    let level = to_int(level)?;
    room.update_power_levels(vec![(&*user, level)])
        .await
        .map(|_| ())
        .map_err(RoomsError::from_sdk)
}

async fn set_event(room: &Room, event_type: &str, level: i64) -> Result<(), RoomsError> {
    if event_type.is_empty() {
        return Err(RoomsError::Sdk("event type is empty".to_owned()));
    }
    let level = to_int(level)?;
    let kind = TimelineEventType::from(event_type);
    update_levels(room, move |levels| {
        levels.events.insert(kind, level);
    })
    .await
}

async fn set_all_defaults(room: &Room, defaults: PowerDefaults) -> Result<(), RoomsError> {
    let users_default = to_int(defaults.users_default)?;
    let events_default = to_int(defaults.events_default)?;
    let state_default = to_int(defaults.state_default)?;
    let ban = to_int(defaults.ban)?;
    let kick = to_int(defaults.kick)?;
    let invite = to_int(defaults.invite)?;
    let redact = to_int(defaults.redact)?;
    update_levels(room, move |levels| {
        levels.users_default = users_default;
        levels.events_default = events_default;
        levels.state_default = state_default;
        levels.ban = ban;
        levels.kick = kick;
        levels.invite = invite;
        levels.redact = redact;
    })
    .await
}

/// Reads the current levels, applies `change` and sends them back as the room's state.
async fn update_levels(
    room: &Room,
    change: impl FnOnce(&mut RoomPowerLevels),
) -> Result<(), RoomsError> {
    let mut levels = room
        .power_levels()
        .await
        .map_err(|err| RoomsError::Sdk(err.to_string()))?;
    change(&mut levels);
    let content = RoomPowerLevelsEventContent::try_from(levels)
        .map_err(|err| RoomsError::Sdk(err.to_string()))?;
    room.send_state_event(content)
        .await
        .map(|_| ())
        .map_err(RoomsError::from_sdk)
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use matrix_sdk::Client;
    use matrix_sdk::config::SyncSettings;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{body_partial_json, method, path, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::{Area, ErrorKind};
    use crate::test_util::{self, await_event};

    const ROOM: &str = "!room:localhost";
    const MISSING: &str = "!missing:localhost";
    const BOB: &str = "@bob:localhost";
    const TIMEOUT: Duration = Duration::from_secs(5);

    /// A context on `client`, which has joined `ROOM` with `state` events.
    async fn synced_ctx(
        server: &MatrixMockServer,
        client: Client,
        dir: &Path,
        state: Vec<Value>,
    ) -> (CoreCtx, broadcast::Receiver<Event>) {
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": "s1",
                "rooms": { "join": { ROOM: {
                    "state": { "events": state },
                    "timeline": { "events": [], "limited": false, "prev_batch": "p" }
                } } }
            })))
            .mount(server.server())
            .await;
        client.sync_once(SyncSettings::default()).await.unwrap();
        let (tx, rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir), tx);
        ctx.set_client(Some(client));
        (ctx, rx)
    }

    /// The answer to `request`: `ActionDone` or an error, whichever comes first.
    async fn answer_of(rx: &mut broadcast::Receiver<Event>, request: RequestId) -> Option<Event> {
        await_event(rx, TIMEOUT, |evt| match evt {
            Event::Rooms(RoomsEvt::ActionDone { request: got }) => *got == request,
            Event::Error {
                area: Area::Rooms,
                request: Some(got),
                ..
            } => *got == request,
            _ => false,
        })
        .await
    }

    /// A state event of the joined room, as a sync response carries it.
    fn state_event(kind: &str, content: Value) -> Value {
        json!({
            "type": kind,
            "state_key": "",
            "event_id": format!("${kind}:localhost"),
            "sender": "@alice:localhost",
            "origin_server_ts": 1,
            "content": content,
        })
    }

    /// The room state: `own` created the room and is at 100, Bob is at 50. Name changes need 50.
    fn state_with_levels(own: &str) -> Vec<Value> {
        vec![
            state_event("m.room.create", json!({ "creator": own })),
            state_event(
                "m.room.power_levels",
                json!({
                    "users": { own: 100, BOB: 50 },
                    "users_default": 0,
                    "events_default": 0,
                    "state_default": 50,
                    "ban": 50,
                    "kick": 50,
                    "invite": 0,
                    "redact": 50,
                    "events": { "m.room.name": 50 },
                }),
            ),
        ]
    }

    #[tokio::test]
    async fn get_permissions_reads_local_state() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let own = client.user_id().unwrap().to_string();
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), state_with_levels(&own)).await;
        let request = RequestId::next();

        get(request, RoomId::from(ROOM), &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::Permissions { request: got, .. }) if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Rooms(RoomsEvt::Permissions {
                request,
                permissions: Permissions {
                    room: RoomId::from(ROOM),
                    defaults: PowerDefaults {
                        users_default: 0,
                        events_default: 0,
                        state_default: 50,
                        ban: 50,
                        kick: 50,
                        invite: 0,
                        redact: 50,
                    },
                    events: vec![EventPowerLevel {
                        event_type: "m.room.name".to_owned(),
                        level: 50,
                    }],
                    users: vec![
                        UserPowerLevel {
                            user: UserId::from(own.as_str()),
                            level: 100,
                        },
                        UserPowerLevel {
                            user: UserId::from(BOB),
                            level: 50,
                        },
                    ],
                    own_level: 100,
                },
            }))
        );
    }

    #[tokio::test]
    async fn get_permissions_unknown_room_reports_not_found() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), Vec::new()).await;
        let request = RequestId::next();

        get(request, RoomId::from(MISSING), &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::NotFound,
            })
        );
    }

    #[tokio::test]
    async fn set_user_level_sends_power_levels() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let own = client.user_id().unwrap().to_string();
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), state_with_levels(&own)).await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/rooms/.*/state/m\.room\.power_levels/?$",
            ))
            .and(body_partial_json(json!({ "users": { BOB: 75 } })))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "event_id": "$p:localhost" })),
            )
            .expect(1)
            .mount(server.server())
            .await;
        let request = RequestId::next();

        set_user_level(request, RoomId::from(ROOM), UserId::from(BOB), 75, &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::ActionDone { request }))
        );
        server.server().verify().await;
    }

    #[tokio::test]
    async fn set_user_level_unknown_room_reports_not_found() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), Vec::new()).await;
        let request = RequestId::next();

        set_user_level(request, RoomId::from(MISSING), UserId::from(BOB), 75, &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::NotFound,
            })
        );
    }

    /// Mounts one power levels PUT whose body contains `body`, and expects exactly one call.
    async fn expect_levels_put(server: &MatrixMockServer, body: Value) {
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/rooms/.*/state/m\.room\.power_levels/?$",
            ))
            .and(body_partial_json(body))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "event_id": "$p:localhost" })),
            )
            .expect(1)
            .mount(server.server())
            .await;
    }

    #[tokio::test]
    async fn set_event_level_keeps_users_and_other_levels() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let own = client.user_id().unwrap().to_string();
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), state_with_levels(&own)).await;
        expect_levels_put(
            &server,
            json!({
                "events": { "m.room.name": 50, "m.room.topic": 25 },
                "users": { own.clone(): 100, BOB: 50 },
            }),
        )
        .await;
        let request = RequestId::next();

        set_event_level(
            request,
            RoomId::from(ROOM),
            "m.room.topic".to_owned(),
            25,
            &ctx,
        )
        .await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::ActionDone { request }))
        );
        server.server().verify().await;
    }

    #[tokio::test]
    async fn set_defaults_keeps_users_and_events() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let own = client.user_id().unwrap().to_string();
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), state_with_levels(&own)).await;
        expect_levels_put(
            &server,
            json!({
                "users_default": 10,
                "events_default": 5,
                "state_default": 60,
                "ban": 70,
                "kick": 70,
                "invite": 20,
                "redact": 80,
                "events": { "m.room.name": 50 },
                "users": { own.clone(): 100, BOB: 50 },
            }),
        )
        .await;
        let request = RequestId::next();
        let defaults = PowerDefaults {
            users_default: 10,
            events_default: 5,
            state_default: 60,
            ban: 70,
            kick: 70,
            invite: 20,
            redact: 80,
        };

        set_defaults(request, RoomId::from(ROOM), defaults, &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::ActionDone { request }))
        );
        server.server().verify().await;
    }

    #[tokio::test]
    async fn set_event_level_rejects_empty_event_type() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let own = client.user_id().unwrap().to_string();
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), state_with_levels(&own)).await;
        let request = RequestId::next();

        set_event_level(request, RoomId::from(ROOM), String::new(), 25, &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::Other("event type is empty".to_owned()),
            })
        );
    }

    #[tokio::test]
    async fn set_user_level_rejects_out_of_range_level() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let own = client.user_id().unwrap().to_string();
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), state_with_levels(&own)).await;
        let request = RequestId::next();

        set_user_level(
            request,
            RoomId::from(ROOM),
            UserId::from(BOB),
            i64::MAX,
            &ctx,
        )
        .await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::Other(format!("power level {} is out of range", i64::MAX)),
            })
        );
    }

    #[tokio::test]
    async fn set_user_level_rejects_invalid_user_id() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let own = client.user_id().unwrap().to_string();
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), state_with_levels(&own)).await;
        let request = RequestId::next();

        set_user_level(
            request,
            RoomId::from(ROOM),
            UserId::from("not a user"),
            75,
            &ctx,
        )
        .await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::Other("invalid user id".to_owned()),
            })
        );
    }
}
