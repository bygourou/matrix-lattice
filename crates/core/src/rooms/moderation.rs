//! Moderation extras (2.18): report a room or a user to the server admins, and read a room's
//! server ACL and its bridges. The reports are server calls; the ACL and the bridges come from the
//! local state.

use std::collections::BTreeMap;

use matrix_sdk::deserialized_responses::SyncOrStrippedState;
use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk::ruma::api::client::reporting::report_user::v3::Request as ReportUserRequest;
use matrix_sdk::ruma::api::error::ErrorKind as RumaErrorKind;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::events::room::server_acl::RoomServerAclEventContent;
use matrix_sdk::{Client, Room};
use serde_json::Value;

use super::general::{answer, find};
use super::{RoomsError, report};
use crate::api::rooms::{BridgeEntity, BridgeInfo, RoomModeration, ServerAcl};
use crate::api::{Area, ErrorKind, Event, RequestId, RoomId, RoomsEvt, UserId};
use crate::ctx::CoreCtx;

/// The state event types that describe a bridge: the MSC2346 type and its unstable name. The
/// stable type wins when both exist for one state key.
const BRIDGE_TYPES: [&str; 2] = ["m.bridge", "uk.half-shot.bridge"];

/// Answers `RoomsCmd::ReportRoom`. Joining the room is not needed.
pub(super) async fn report_room(request: RequestId, room: RoomId, reason: String, ctx: &CoreCtx) {
    let outcome = match find(&room, ctx) {
        Ok(local) => local
            .report_room(reason)
            .await
            .map(|_| ())
            .map_err(RoomsError::from_sdk),
        Err(err) => Err(err),
    };
    answer(request, outcome, ctx);
}

/// Answers `RoomsCmd::ReportUser`. A server without the endpoint answers `NotFound`.
pub(super) async fn report_user(request: RequestId, user: UserId, reason: String, ctx: &CoreCtx) {
    match send_report_user(&user, reason, ctx).await {
        Ok(()) => ctx.emit(Event::Rooms(RoomsEvt::ActionDone { request })),
        Err(kind) => {
            tracing::warn!(?kind, "reporting the user failed");
            ctx.error(Area::Rooms, Some(request), kind);
        }
    }
}

/// Answers `RoomsCmd::GetModeration`, from the local state. Unreadable state is logged and left
/// out.
pub(super) async fn moderation(request: RequestId, room: RoomId, ctx: &CoreCtx) {
    match find(&room, ctx) {
        Ok(local) => {
            let info = moderation_of(&local).await;
            ctx.emit(Event::Rooms(RoomsEvt::Moderation { request, info }));
        }
        Err(err) => report(request, &err, ctx),
    }
}

/// Sends the report of `user`. The error is the kind the UI shows.
async fn send_report_user(user: &UserId, reason: String, ctx: &CoreCtx) -> Result<(), ErrorKind> {
    let client: Client = ctx
        .client()
        .ok_or(RoomsError::NotLoggedIn)
        .map_err(|err| err.kind())?;
    let user_id = OwnedUserId::try_from(user.as_str())
        .map_err(|_| RoomsError::Sdk(format!("invalid user ID {}", user.as_str())).kind())?;
    let request = ReportUserRequest::new(user_id, reason);
    match client.send(request).await {
        Ok(_) => Ok(()),
        // Servers without the endpoint answer M_UNRECOGNIZED: the report is not available there.
        Err(err)
            if matches!(
                err.client_api_error_kind(),
                Some(RumaErrorKind::Unrecognized)
            ) =>
        {
            Err(ErrorKind::NotFound)
        }
        Err(err) => Err(RoomsError::Http(err).kind()),
    }
}

/// The server ACL and the bridges of `room`.
async fn moderation_of(room: &Room) -> RoomModeration {
    RoomModeration {
        room: RoomId::from(room.room_id().as_str()),
        server_acl: server_acl_of(room).await,
        bridges: bridges_of(room).await,
    }
}

/// The server ACL of `room`; `None` when it has none or the event cannot be read.
async fn server_acl_of(room: &Room) -> Option<ServerAcl> {
    let raw = match room
        .get_state_event_static::<RoomServerAclEventContent>()
        .await
    {
        Ok(raw) => raw?,
        Err(err) => {
            tracing::warn!(error = %err, "reading the server ACL failed");
            return None;
        }
    };
    match raw.deserialize() {
        Ok(SyncOrStrippedState::Sync(event)) => {
            event.as_original().map(|original| to_vm(&original.content))
        }
        Ok(_) => None,
        Err(err) => {
            tracing::warn!(error = %err, "the server ACL cannot be read");
            None
        }
    }
}

/// The bridges of `room`, one per state key, sorted by state key.
async fn bridges_of(room: &Room) -> Vec<BridgeInfo> {
    let mut by_key: BTreeMap<String, BridgeInfo> = BTreeMap::new();
    for event_type in BRIDGE_TYPES {
        let raws = match room
            .get_state_events(StateEventType::from(event_type))
            .await
        {
            Ok(raws) => raws,
            Err(err) => {
                tracing::warn!(error = %err, event_type, "reading the bridges failed");
                continue;
            }
        };
        for raw in raws {
            // The serialized form is the event JSON: its state key and its content.
            let Ok(event) = serde_json::to_value(&raw) else {
                continue;
            };
            let (Some(state_key), Some(content)) = (
                event.get("state_key").and_then(Value::as_str),
                event.get("content"),
            ) else {
                continue;
            };
            if by_key.contains_key(state_key) {
                continue;
            }
            if let Some(bridge) = bridge_from(state_key, content) {
                by_key.insert(state_key.to_owned(), bridge);
            }
        }
    }
    by_key.into_values().collect()
}

/// The bridge a state event describes, read from its content. `None` when the protocol or the
/// channel has no ID.
fn bridge_from(state_key: &str, content: &Value) -> Option<BridgeInfo> {
    Some(BridgeInfo {
        state_key: state_key.to_owned(),
        bridgebot: user_field(content, "bridgebot"),
        creator: user_field(content, "creator"),
        protocol: bridge_entity(content.get("protocol")?)?,
        network: content.get("network").and_then(bridge_entity),
        channel: bridge_entity(content.get("channel")?)?,
    })
}

/// A user ID named by `key` in `content`, if any.
fn user_field(content: &Value, key: &str) -> Option<UserId> {
    content.get(key).and_then(Value::as_str).map(UserId::from)
}

/// A protocol, network or channel object of a bridge event. `None` when it has no `id`.
fn bridge_entity(value: &Value) -> Option<BridgeEntity> {
    let id = value
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())?;
    Some(BridgeEntity {
        id: id.to_owned(),
        name: text_field(value, "displayname"),
        avatar: text_field(value, "avatar_url"),
        url: text_field(value, "external_url"),
    })
}

/// A string field of `value`, if any.
fn text_field(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_owned)
}

/// The view-model of a server ACL event.
fn to_vm(acl: &RoomServerAclEventContent) -> ServerAcl {
    ServerAcl {
        allow: acl.allow.clone(),
        deny: acl.deny.clone(),
        allow_ip_literals: acl.allow_ip_literals,
    }
}

#[cfg(test)]
mod tests {
    use matrix_sdk::Client;
    use matrix_sdk::ruma::api::MatrixVersion;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{body_partial_json, method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::super::upgrade::test_support::{ROOM, TIMEOUT, state_event, synced_ctx};
    use super::*;
    use crate::test_util::await_event;

    const UNKNOWN: &str = "!unknown:localhost";
    const BOT: &str = "@bot:localhost";
    const CAROL: &str = "@carol:localhost";
    const BAD_USER: &str = "@troll:localhost";

    /// The answer to `request`: an `ActionDone` or a `Moderation` that carries it, or an error.
    async fn answer_of(rx: &mut broadcast::Receiver<Event>, request: RequestId) -> Option<Event> {
        await_event(rx, TIMEOUT, |evt| match evt {
            Event::Rooms(RoomsEvt::ActionDone { request: got })
            | Event::Rooms(RoomsEvt::Moderation { request: got, .. }) => *got == request,
            Event::Error {
                area: Area::Rooms,
                request: Some(got),
                ..
            } => *got == request,
            _ => false,
        })
        .await
    }

    /// A state event of `ROOM` with `state_key` and a unique event ID.
    fn bridge_event(kind: &str, state_key: &str, content: Value) -> Value {
        let mut event = state_event(kind, content);
        event["state_key"] = json!(state_key);
        event["event_id"] = json!(format!("${kind}_{state_key}:localhost"));
        event
    }

    /// A bridge entity with only its ID.
    fn entity(id: &str) -> BridgeEntity {
        BridgeEntity {
            id: id.to_owned(),
            name: None,
            avatar: None,
            url: None,
        }
    }

    /// A client of `server` that speaks v1.14: the report endpoints are then their `v3` paths
    /// (rooms from v1.13, users from v1.14), not the unstable ones.
    async fn client_of_v1_14(server: &MatrixMockServer) -> Client {
        server
            .client_builder()
            .server_versions(vec![MatrixVersion::V1_14])
            .build()
            .await
    }

    #[tokio::test]
    async fn report_room_posts_reason() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = client_of_v1_14(&server).await;
        Mock::given(method("POST"))
            .and(path_regex(r"^/_matrix/client/v3/rooms/.*/report$"))
            .and(body_partial_json(json!({ "reason": "spam" })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(server.server())
            .await;
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), vec![]).await;
        let request = RequestId::next();

        report_room(request, RoomId::from(ROOM), "spam".to_owned(), &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::ActionDone { request }))
        );
    }

    #[tokio::test]
    async fn report_room_unknown_room_reports_not_found() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), vec![]).await;
        let request = RequestId::next();

        report_room(request, RoomId::from(UNKNOWN), "spam".to_owned(), &ctx).await;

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
    async fn report_user_posts_reason() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = client_of_v1_14(&server).await;
        Mock::given(method("POST"))
            .and(path_regex(r"^/_matrix/client/v3/users/.*/report$"))
            .and(body_partial_json(json!({ "reason": "abuse" })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(server.server())
            .await;
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), vec![]).await;
        let request = RequestId::next();

        report_user(request, UserId::from(BAD_USER), "abuse".to_owned(), &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::ActionDone { request }))
        );
    }

    #[tokio::test]
    async fn report_user_unrecognized_maps_not_found() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = client_of_v1_14(&server).await;
        Mock::given(method("POST"))
            .and(path_regex(r"^/_matrix/client/v3/users/.*/report$"))
            .respond_with(ResponseTemplate::new(404).set_body_json(json!({
                "errcode": "M_UNRECOGNIZED",
                "error": "Unrecognized request",
            })))
            .mount(server.server())
            .await;
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), vec![]).await;
        let request = RequestId::next();

        report_user(request, UserId::from(BAD_USER), "abuse".to_owned(), &ctx).await;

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
    async fn moderation_reads_server_acl() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let state = vec![state_event(
            "m.room.server_acl",
            json!({ "allow": ["*"], "deny": ["evil.example"], "allow_ip_literals": false }),
        )];
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), state).await;
        let request = RequestId::next();

        moderation(request, RoomId::from(ROOM), &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::Moderation {
                request,
                info: RoomModeration {
                    room: RoomId::from(ROOM),
                    server_acl: Some(ServerAcl {
                        allow: vec!["*".to_owned()],
                        deny: vec!["evil.example".to_owned()],
                        allow_ip_literals: false,
                    }),
                    bridges: vec![],
                },
            }))
        );
    }

    #[tokio::test]
    async fn moderation_without_acl_is_none() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), vec![]).await;
        let request = RequestId::next();

        moderation(request, RoomId::from(ROOM), &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::Moderation {
                request,
                info: RoomModeration {
                    room: RoomId::from(ROOM),
                    server_acl: None,
                    bridges: vec![],
                },
            }))
        );
    }

    #[tokio::test]
    async fn moderation_lists_bridges_both_types() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let state = vec![
            bridge_event(
                "m.bridge",
                "bridge1",
                json!({ "bridgebot": BOT, "protocol": { "id": "irc" }, "channel": { "id": "#a" } }),
            ),
            bridge_event(
                "uk.half-shot.bridge",
                "bridge2",
                json!({ "protocol": { "id": "slack" }, "channel": { "id": "C1" } }),
            ),
            bridge_event(
                "m.bridge",
                "shared",
                json!({ "protocol": { "id": "matrix" }, "channel": { "id": "room-a", "displayname": "stable" } }),
            ),
            bridge_event(
                "uk.half-shot.bridge",
                "shared",
                json!({ "protocol": { "id": "matrix" }, "channel": { "id": "room-a", "displayname": "unstable" } }),
            ),
        ];
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), state).await;
        let request = RequestId::next();

        moderation(request, RoomId::from(ROOM), &ctx).await;

        let Some(Event::Rooms(RoomsEvt::Moderation { info, .. })) =
            answer_of(&mut rx, request).await
        else {
            panic!("no moderation answer");
        };
        assert_eq!(
            info.bridges,
            vec![
                BridgeInfo {
                    state_key: "bridge1".to_owned(),
                    bridgebot: Some(UserId::from(BOT)),
                    creator: None,
                    protocol: entity("irc"),
                    network: None,
                    channel: entity("#a"),
                },
                BridgeInfo {
                    state_key: "bridge2".to_owned(),
                    bridgebot: None,
                    creator: None,
                    protocol: entity("slack"),
                    network: None,
                    channel: entity("C1"),
                },
                BridgeInfo {
                    state_key: "shared".to_owned(),
                    bridgebot: None,
                    creator: None,
                    protocol: entity("matrix"),
                    network: None,
                    channel: BridgeEntity {
                        name: Some("stable".to_owned()),
                        ..entity("room-a")
                    },
                },
            ]
        );
    }

    #[test]
    fn bridge_from_skips_missing_channel_id() {
        let no_id = json!({ "protocol": { "id": "irc" }, "channel": { "displayname": "x" } });
        let no_channel = json!({ "protocol": { "id": "irc" } });
        let no_protocol_id = json!({ "protocol": {}, "channel": { "id": "#a" } });

        assert_eq!(bridge_from("k", &no_id), None);
        assert_eq!(bridge_from("k", &no_channel), None);
        assert_eq!(bridge_from("k", &no_protocol_id), None);
    }

    #[test]
    fn bridge_from_reads_names_and_urls() {
        let content = json!({
            "bridgebot": BOT,
            "creator": CAROL,
            "protocol": {
                "id": "irc",
                "displayname": "IRC",
                "avatar_url": "mxc://localhost/proto",
                "external_url": "https://irc.example",
            },
            "network": { "id": "libera", "displayname": "Libera.Chat" },
            "channel": {
                "id": "#lattice",
                "displayname": "Lattice",
                "external_url": "https://libera.example/#lattice",
            },
        });

        assert_eq!(
            bridge_from("k", &content),
            Some(BridgeInfo {
                state_key: "k".to_owned(),
                bridgebot: Some(UserId::from(BOT)),
                creator: Some(UserId::from(CAROL)),
                protocol: BridgeEntity {
                    id: "irc".to_owned(),
                    name: Some("IRC".to_owned()),
                    avatar: Some("mxc://localhost/proto".to_owned()),
                    url: Some("https://irc.example".to_owned()),
                },
                network: Some(BridgeEntity {
                    id: "libera".to_owned(),
                    name: Some("Libera.Chat".to_owned()),
                    avatar: None,
                    url: None,
                }),
                channel: BridgeEntity {
                    id: "#lattice".to_owned(),
                    name: Some("Lattice".to_owned()),
                    avatar: None,
                    url: Some("https://libera.example/#lattice".to_owned()),
                },
            })
        );
    }
}
