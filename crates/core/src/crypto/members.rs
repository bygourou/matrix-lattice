//! Identity status per room member (4.10).

use matrix_sdk::{Client, RoomMemberships};

use super::CryptoError;
use super::trust::trust_of_identity;
use crate::api::crypto::{CryptoEvt, IdentityTrust, MemberIdentity};
use crate::api::{Area, ErrorKind, Event, RequestId, RoomId, UserId};
use crate::ctx::CoreCtx;

/// Handles `CryptoCmd::GetRoomIdentities`. Reads the local store only: no request per member.
///
/// Pin violations of unverified identities are not reported: the SDK offers no public per-user
/// accessor for the pin flag, and the room's identity status stream is not usable here.
pub(super) async fn room_identities(request: RequestId, room: RoomId, ctx: &CoreCtx) {
    let Some(client) = ctx.client() else {
        ctx.error(Area::Crypto, Some(request), CryptoError::NoClient.kind());
        return;
    };
    let room_id = match matrix_sdk::ruma::RoomId::parse(room.as_str()) {
        Ok(room_id) => room_id,
        Err(err) => {
            let msg = format!("invalid room id `{room}`: {err}");
            ctx.error(Area::Crypto, Some(request), ErrorKind::Other(msg));
            return;
        }
    };
    let Some(joined) = client.get_room(&room_id) else {
        ctx.error(Area::Crypto, Some(request), ErrorKind::NotFound);
        return;
    };
    let members = match joined.members_no_sync(RoomMemberships::ACTIVE).await {
        Ok(members) => members,
        Err(err) => {
            tracing::warn!(error = %err, "room members failed");
            ctx.error(Area::Crypto, Some(request), CryptoError::Sdk(err).kind());
            return;
        }
    };
    let mut identities = Vec::with_capacity(members.len());
    for member in members {
        let trust = match trust_in_store(&client, member.user_id()).await {
            Ok(trust) => trust,
            Err(err) => {
                tracing::warn!(error = %err, "identity read failed for a room member");
                ctx.error(Area::Crypto, Some(request), CryptoError::Sdk(err).kind());
                return;
            }
        };
        identities.push(MemberIdentity {
            user: UserId::from(member.user_id().as_str()),
            trust,
        });
    }
    identities.sort_by(|a, b| a.user.cmp(&b.user));
    ctx.emit(Event::Crypto(CryptoEvt::RoomIdentities {
        request,
        room,
        members: identities,
    }));
}

/// The trust of `user` from the local store. A store error is returned, not read as no identity.
async fn trust_in_store(
    client: &Client,
    user: &matrix_sdk::ruma::UserId,
) -> Result<IdentityTrust, matrix_sdk::Error> {
    let identity = client.encryption().get_user_identity(user).await?;
    Ok(trust_of_identity(identity.as_ref()))
}

#[cfg(test)]
mod tests {
    use matrix_sdk::config::SyncSettings;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;

    use super::super::test_support::{AccountData, ctx_with_client, drain, logged_in};

    const ROOM: &str = "!room:localhost";

    #[tokio::test]
    async fn room_identities_fails_without_client() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_client(dir.path(), None);
        let request = RequestId::next();

        room_identities(request, RoomId::from(ROOM), &ctx).await;

        assert_eq!(
            drain(&mut rx),
            vec![Event::Error {
                area: Area::Crypto,
                request: Some(request),
                kind: ErrorKind::Auth,
            }]
        );
    }

    #[tokio::test]
    async fn room_identities_rejects_invalid_room_id() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client, _data) = logged_in(AccountData::default()).await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
        let request = RequestId::next();

        room_identities(request, RoomId::from("not a room"), &ctx).await;

        let events = drain(&mut rx);
        assert!(
            matches!(
                events.as_slice(),
                [Event::Error { area: Area::Crypto, request: Some(got), kind: ErrorKind::Other(msg) }]
                    if *got == request && msg.contains("not a room")
            ),
            "{events:?}"
        );
    }

    #[tokio::test]
    async fn room_identities_reports_not_found_for_unknown_room() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client, _data) = logged_in(AccountData::default()).await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
        let request = RequestId::next();

        room_identities(request, RoomId::from(ROOM), &ctx).await;

        assert_eq!(
            drain(&mut rx),
            vec![Event::Error {
                area: Area::Crypto,
                request: Some(request),
                kind: ErrorKind::NotFound,
            }]
        );
    }

    #[tokio::test]
    async fn room_identities_reports_no_identity_for_members_sorted() {
        let dir = tempfile::tempdir().unwrap();
        let (server, client, _data) = logged_in(AccountData::default()).await;
        let own = client.user_id().unwrap().to_string();
        sync_members(
            &server,
            &client,
            &[
                own.clone(),
                "@carol:localhost".into(),
                "@bob:localhost".into(),
            ],
        )
        .await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
        let request = RequestId::next();

        room_identities(request, RoomId::from(ROOM), &ctx).await;

        let mut expected = vec![
            member(&own, IdentityTrust::NoIdentity),
            member("@bob:localhost", IdentityTrust::NoIdentity),
            member("@carol:localhost", IdentityTrust::NoIdentity),
        ];
        expected.sort_by(|a, b| a.user.cmp(&b.user));
        assert_eq!(
            drain(&mut rx),
            vec![Event::Crypto(CryptoEvt::RoomIdentities {
                request,
                room: RoomId::from(ROOM),
                members: expected,
            })]
        );
    }

    #[tokio::test]
    async fn room_identities_marks_unverified_member() {
        let dir = tempfile::tempdir().unwrap();
        let server = MatrixMockServer::new().await;
        server.mock_crypto_endpoints_preset().await;
        let (alice, bob) = server.set_up_alice_and_bob_for_encryption().await;
        // Bob has a cross-signing identity that alice has not verified.
        bob.encryption()
            .bootstrap_cross_signing(None)
            .await
            .unwrap();
        alice
            .encryption()
            .request_user_identity(bob.user_id().unwrap())
            .await
            .unwrap();
        let alice_id = alice.user_id().unwrap().to_string();
        let bob_id = bob.user_id().unwrap().to_string();
        sync_members(&server, &alice, &[alice_id.clone(), bob_id.clone()]).await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(alice));
        let request = RequestId::next();

        room_identities(request, RoomId::from(ROOM), &ctx).await;

        let mut expected = vec![
            member(&alice_id, IdentityTrust::NoIdentity),
            member(&bob_id, IdentityTrust::Unverified),
        ];
        expected.sort_by(|a, b| a.user.cmp(&b.user));
        assert_eq!(
            drain(&mut rx),
            vec![Event::Crypto(CryptoEvt::RoomIdentities {
                request,
                room: RoomId::from(ROOM),
                members: expected,
            })]
        );
    }

    #[tokio::test]
    async fn room_identities_excludes_left_member() {
        let dir = tempfile::tempdir().unwrap();
        let (server, client, _data) = logged_in(AccountData::default()).await;
        let own = client.user_id().unwrap().to_string();
        sync_memberships(
            &server,
            &client,
            &[
                (own.as_str(), "join"),
                ("@bob:localhost", "join"),
                ("@carol:localhost", "leave"),
            ],
        )
        .await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
        let request = RequestId::next();

        room_identities(request, RoomId::from(ROOM), &ctx).await;

        let mut expected = vec![
            member(&own, IdentityTrust::NoIdentity),
            member("@bob:localhost", IdentityTrust::NoIdentity),
        ];
        expected.sort_by(|a, b| a.user.cmp(&b.user));
        assert_eq!(
            drain(&mut rx),
            vec![Event::Crypto(CryptoEvt::RoomIdentities {
                request,
                room: RoomId::from(ROOM),
                members: expected,
            })]
        );
    }

    fn member(user: &str, trust: IdentityTrust) -> MemberIdentity {
        MemberIdentity {
            user: UserId::from(user),
            trust,
        }
    }

    /// Syncs `client` once with a joined room whose joined members are `users`.
    async fn sync_members(server: &MatrixMockServer, client: &Client, users: &[String]) {
        let memberships: Vec<(&str, &str)> =
            users.iter().map(|user| (user.as_str(), "join")).collect();
        sync_memberships(server, client, &memberships).await;
    }

    /// Syncs `client` once with a room whose members are `memberships`: (user, membership).
    async fn sync_memberships(
        server: &MatrixMockServer,
        client: &Client,
        memberships: &[(&str, &str)],
    ) {
        let events: Vec<Value> = memberships
            .iter()
            .enumerate()
            .map(|(i, (user, membership))| {
                json!({
                    "type": "m.room.member",
                    "state_key": user,
                    "sender": user,
                    "event_id": format!("$member{i}:localhost"),
                    "origin_server_ts": 1_700_000_000_000u64,
                    "room_id": ROOM,
                    "content": { "membership": membership, "displayname": user },
                })
            })
            .collect();
        let body = json!({
            "next_batch": "s1",
            "rooms": {
                "join": {
                    "!room:localhost": {
                        "state": { "events": events },
                        "timeline": { "events": [], "limited": false, "prev_batch": "p0" },
                    }
                }
            }
        });
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(server.server())
            .await;
        client.sync_once(SyncSettings::default()).await.unwrap();
    }
}
