//! 2.11 Room settings: security. Join rule, guest access, history visibility and encryption.
//! Reads come from the local state; writes are state events sent through the SDK.

use matrix_sdk::Room;
use matrix_sdk::ruma::OwnedRoomId;
use matrix_sdk::ruma::events::room::guest_access::{GuestAccess, RoomGuestAccessEventContent};
use matrix_sdk::ruma::events::room::history_visibility::HistoryVisibility;
use matrix_sdk::ruma::events::room::join_rules::{AllowRule, JoinRule, Restricted};

use super::general::{answer, find};
use super::{RoomsError, report};
use crate::api::rooms::{HistoryVisibilitySetting, JoinRuleSetting, SecuritySettings};
use crate::api::{Event, RequestId, RoomId, RoomsEvt};
use crate::ctx::CoreCtx;

/// Answers `RoomsEvt::SecuritySettings`.
pub(super) async fn get(request: RequestId, room: RoomId, ctx: &CoreCtx) {
    match find(&room, ctx) {
        Ok(room) => {
            let settings = settings(&room);
            ctx.emit(Event::Rooms(RoomsEvt::SecuritySettings {
                request,
                settings,
            }));
        }
        Err(err) => {
            tracing::warn!(error = %err, "reading security settings failed");
            report(request, &err, ctx);
        }
    }
}

/// Changes the join rule.
pub(super) async fn set_join_rule(
    request: RequestId,
    room: RoomId,
    rule: JoinRuleSetting,
    ctx: &CoreCtx,
) {
    let outcome = match find(&room, ctx) {
        Ok(room) => match join_rule(rule) {
            Ok(rule) => {
                let settings = room.privacy_settings();
                settings
                    .update_join_rule(rule)
                    .await
                    .map_err(RoomsError::from_sdk)
            }
            Err(err) => Err(err),
        },
        Err(err) => Err(err),
    };
    answer(request, outcome, ctx);
}

/// Allows or forbids guests.
pub(super) async fn set_guest_access(
    request: RequestId,
    room: RoomId,
    allowed: bool,
    ctx: &CoreCtx,
) {
    let guest = if allowed {
        GuestAccess::CanJoin
    } else {
        GuestAccess::Forbidden
    };
    let outcome = match find(&room, ctx) {
        Ok(room) => room
            .send_state_event(RoomGuestAccessEventContent::new(guest))
            .await
            .map(|_| ())
            .map_err(RoomsError::from_sdk),
        Err(err) => Err(err),
    };
    answer(request, outcome, ctx);
}

/// Changes the history visibility.
pub(super) async fn set_history_visibility(
    request: RequestId,
    room: RoomId,
    visibility: HistoryVisibilitySetting,
    ctx: &CoreCtx,
) {
    let visibility = history_visibility(visibility);
    let outcome = match find(&room, ctx) {
        Ok(room) => {
            let settings = room.privacy_settings();
            settings
                .update_room_history_visibility(visibility)
                .await
                .map_err(RoomsError::from_sdk)
        }
        Err(err) => Err(err),
    };
    answer(request, outcome, ctx);
}

/// Turns on end-to-end encryption. There is no way to turn it off, as in Matrix.
pub(super) async fn enable_encryption(request: RequestId, room: RoomId, ctx: &CoreCtx) {
    let outcome = match find(&room, ctx) {
        Ok(room) => room.enable_encryption().await.map_err(RoomsError::from_sdk),
        Err(err) => Err(err),
    };
    answer(request, outcome, ctx);
}

/// Builds the security settings of a room from its local state.
fn settings(room: &Room) -> SecuritySettings {
    SecuritySettings {
        room: RoomId::from(room.room_id().as_str()),
        join_rule: join_rule_setting(room.join_rule()),
        guest_access: matches!(room.guest_access(), GuestAccess::CanJoin),
        history_visibility: history_visibility_setting(room.history_visibility_or_default()),
        encrypted: room.encryption_state().is_encrypted(),
    }
}

/// The contract's join rule. A rule the settings UI cannot show is `None`, and so is a
/// restricted rule with no room-membership space to show.
fn join_rule_setting(rule: Option<JoinRule>) -> Option<JoinRuleSetting> {
    match rule {
        Some(JoinRule::Invite) => Some(JoinRuleSetting::Invite),
        Some(JoinRule::Public) => Some(JoinRuleSetting::Public),
        Some(JoinRule::Knock) => Some(JoinRuleSetting::Knock),
        Some(JoinRule::Restricted(restricted)) => {
            let spaces: Vec<RoomId> = restricted
                .allow
                .iter()
                .filter_map(|allow| match allow {
                    AllowRule::RoomMembership(membership) => {
                        Some(RoomId::from(membership.room_id.as_str()))
                    }
                    _ => None,
                })
                .collect();
            if spaces.is_empty() {
                None
            } else {
                Some(JoinRuleSetting::Restricted { spaces })
            }
        }
        _ => None,
    }
}

/// The SDK's join rule for a setting. A restricted room needs at least one valid space.
fn join_rule(rule: JoinRuleSetting) -> Result<JoinRule, RoomsError> {
    Ok(match rule {
        JoinRuleSetting::Invite => JoinRule::Invite,
        JoinRuleSetting::Public => JoinRule::Public,
        JoinRuleSetting::Knock => JoinRule::Knock,
        JoinRuleSetting::Restricted { spaces } => {
            if spaces.is_empty() {
                return Err(RoomsError::Sdk(
                    "a restricted room needs at least one space".to_owned(),
                ));
            }
            let allow = spaces
                .iter()
                .map(|space| {
                    OwnedRoomId::try_from(space.as_str())
                        .map(AllowRule::room_membership)
                        .map_err(|_| {
                            RoomsError::Sdk(format!("invalid space id {}", space.as_str()))
                        })
                })
                .collect::<Result<Vec<_>, _>>()?;
            JoinRule::Restricted(Restricted::new(allow))
        }
    })
}

/// The contract's history visibility. An unknown one is `None`.
fn history_visibility_setting(visibility: HistoryVisibility) -> Option<HistoryVisibilitySetting> {
    match visibility {
        HistoryVisibility::WorldReadable => Some(HistoryVisibilitySetting::WorldReadable),
        HistoryVisibility::Shared => Some(HistoryVisibilitySetting::Shared),
        HistoryVisibility::Invited => Some(HistoryVisibilitySetting::Invited),
        HistoryVisibility::Joined => Some(HistoryVisibilitySetting::Joined),
        _ => None,
    }
}

/// The SDK's history visibility for a setting.
fn history_visibility(visibility: HistoryVisibilitySetting) -> HistoryVisibility {
    match visibility {
        HistoryVisibilitySetting::WorldReadable => HistoryVisibility::WorldReadable,
        HistoryVisibilitySetting::Shared => HistoryVisibility::Shared,
        HistoryVisibilitySetting::Invited => HistoryVisibility::Invited,
        HistoryVisibilitySetting::Joined => HistoryVisibility::Joined,
    }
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
    use crate::api::Area;
    use crate::api::ErrorKind;
    use crate::test_util::{self, await_event};

    const ROOM: &str = "!room:localhost";
    const MISSING: &str = "!missing:localhost";
    const SPACE: &str = "!space:localhost";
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

    #[tokio::test]
    async fn get_security_reads_local_state() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let state = vec![
            state_event(
                "m.room.join_rules",
                json!({
                    "join_rule": "restricted",
                    "allow": [{ "type": "m.room_membership", "room_id": SPACE }]
                }),
            ),
            state_event("m.room.guest_access", json!({ "guest_access": "can_join" })),
            state_event(
                "m.room.history_visibility",
                json!({ "history_visibility": "shared" }),
            ),
            state_event(
                "m.room.encryption",
                json!({ "algorithm": "m.megolm.v1.aes-sha2" }),
            ),
        ];
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), state).await;
        let request = RequestId::next();

        get(request, RoomId::from(ROOM), &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::SecuritySettings { request: got, .. }) if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Rooms(RoomsEvt::SecuritySettings {
                request,
                settings: SecuritySettings {
                    room: RoomId::from(ROOM),
                    join_rule: Some(JoinRuleSetting::Restricted {
                        spaces: vec![RoomId::from(SPACE)],
                    }),
                    guest_access: true,
                    history_visibility: Some(HistoryVisibilitySetting::Shared),
                    encrypted: true,
                },
            }))
        );
    }

    #[tokio::test]
    async fn get_security_unknown_room_reports_not_found() {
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
    async fn set_join_rule_sends_restricted_rule() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), Vec::new()).await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/rooms/.*/state/m\.room\.join_rules/?$",
            ))
            .and(body_partial_json(json!({
                "join_rule": "restricted",
                "allow": [{ "type": "m.room_membership", "room_id": SPACE }]
            })))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "event_id": "$j:localhost" })),
            )
            .expect(1)
            .mount(server.server())
            .await;
        let request = RequestId::next();

        set_join_rule(
            request,
            RoomId::from(ROOM),
            JoinRuleSetting::Restricted {
                spaces: vec![RoomId::from(SPACE)],
            },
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
    async fn set_join_rule_unknown_room_reports_not_found() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), Vec::new()).await;
        let request = RequestId::next();

        set_join_rule(
            request,
            RoomId::from(MISSING),
            JoinRuleSetting::Public,
            &ctx,
        )
        .await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::NotFound,
            })
        );
    }

    /// Reads the settings of ROOM once the get has been answered.
    async fn settings_of(
        rx: &mut broadcast::Receiver<Event>,
        request: RequestId,
    ) -> SecuritySettings {
        let got = await_event(rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::SecuritySettings { request: got, .. }) if *got == request)
        })
        .await;
        match got {
            Some(Event::Rooms(RoomsEvt::SecuritySettings { settings, .. })) => settings,
            other => panic!("no security settings: {other:?}"),
        }
    }

    #[tokio::test]
    async fn get_security_without_history_visibility_reads_shared() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), Vec::new()).await;
        let request = RequestId::next();

        get(request, RoomId::from(ROOM), &ctx).await;

        assert_eq!(
            settings_of(&mut rx, request).await.history_visibility,
            Some(HistoryVisibilitySetting::Shared)
        );
    }

    #[tokio::test]
    async fn get_security_restricted_without_spaces_reads_no_join_rule() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let state = vec![state_event(
            "m.room.join_rules",
            json!({ "join_rule": "restricted", "allow": [] }),
        )];
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), state).await;
        let request = RequestId::next();

        get(request, RoomId::from(ROOM), &ctx).await;

        assert_eq!(settings_of(&mut rx, request).await.join_rule, None);
    }

    #[tokio::test]
    async fn set_guest_access_sends_guest_access() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), Vec::new()).await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/rooms/.*/state/m\.room\.guest_access/?$",
            ))
            .and(body_partial_json(json!({ "guest_access": "forbidden" })))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "event_id": "$g:localhost" })),
            )
            .expect(1)
            .mount(server.server())
            .await;
        let request = RequestId::next();

        set_guest_access(request, RoomId::from(ROOM), false, &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::ActionDone { request }))
        );
        server.server().verify().await;
    }

    #[tokio::test]
    async fn set_history_visibility_sends_visibility() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), Vec::new()).await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/rooms/.*/state/m\.room\.history_visibility/?$",
            ))
            .and(body_partial_json(
                json!({ "history_visibility": "invited" }),
            ))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "event_id": "$h:localhost" })),
            )
            .expect(1)
            .mount(server.server())
            .await;
        let request = RequestId::next();

        set_history_visibility(
            request,
            RoomId::from(ROOM),
            HistoryVisibilitySetting::Invited,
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
    async fn enable_encryption_sends_megolm_algorithm() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), Vec::new()).await;
        // The SDK asks the server first whether the room is encrypted: none is not an error.
        Mock::given(method("GET"))
            .and(path_regex(
                r"^/_matrix/client/v3/rooms/.*/state/m\.room\.encryption/?$",
            ))
            .respond_with(
                ResponseTemplate::new(404)
                    .set_body_json(json!({ "errcode": "M_NOT_FOUND", "error": "Not found" })),
            )
            .mount(server.server())
            .await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/rooms/.*/state/m\.room\.encryption/?$",
            ))
            .and(body_partial_json(
                json!({ "algorithm": "m.megolm.v1.aes-sha2" }),
            ))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "event_id": "$e:localhost" })),
            )
            .expect(1)
            .mount(server.server())
            .await;
        let request = RequestId::next();

        enable_encryption(request, RoomId::from(ROOM), &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::ActionDone { request }))
        );
        server.server().verify().await;
    }

    #[tokio::test]
    async fn set_join_rule_rejects_invalid_space_id() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), Vec::new()).await;
        let request = RequestId::next();

        set_join_rule(
            request,
            RoomId::from(ROOM),
            JoinRuleSetting::Restricted {
                spaces: vec![RoomId::from("space")],
            },
            &ctx,
        )
        .await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::Other("invalid space id space".to_owned()),
            })
        );
    }
}
