//! 2.7 Join, knock, room preview: by ID, alias or matrix.to link.

use matrix_sdk::room_preview::RoomPreview;
use matrix_sdk::ruma::matrix_uri::{MatrixId, MatrixToUri};
use matrix_sdk::ruma::room::JoinRuleSummary;
use matrix_sdk::ruma::{OwnedRoomOrAliasId, OwnedServerName};
use matrix_sdk::{Room, RoomState};

use crate::api::rooms::{Membership, RoomPreviewInfo};
use crate::api::{Event, RequestId, RoomId, RoomsEvt};
use crate::ctx::CoreCtx;

use super::{RoomsError, report, report_command};

/// Joins by ID, alias or matrix.to link; answers `RoomsEvt::Joined`.
pub(super) async fn join(request: RequestId, target: String, via: Vec<String>, ctx: &CoreCtx) {
    match join_room(&target, &via, ctx).await {
        Ok(room) => ctx.emit(Event::Rooms(RoomsEvt::Joined {
            request,
            room: RoomId::from(room.room_id().as_str()),
        })),
        Err(err) => {
            tracing::warn!(error = %err, "join failed");
            report_command(request, &err, ctx);
        }
    }
}

/// Knocks; answers `RoomsEvt::ActionDone`.
pub(super) async fn knock(
    request: RequestId,
    target: String,
    via: Vec<String>,
    reason: Option<String>,
    ctx: &CoreCtx,
) {
    match knock_room(&target, &via, reason, ctx).await {
        Ok(()) => ctx.emit(Event::Rooms(RoomsEvt::ActionDone { request })),
        Err(err) => fail(request, "knock", &err, ctx),
    }
}

/// Previews a room we are not in; answers `RoomsEvt::RoomPreview`.
pub(super) async fn preview(request: RequestId, target: String, via: Vec<String>, ctx: &CoreCtx) {
    match load_preview(&target, &via, ctx).await {
        Ok(preview) => ctx.emit(Event::Rooms(RoomsEvt::RoomPreview { request, preview })),
        Err(err) => fail(request, "room preview", &err, ctx),
    }
}

/// Logs the failure, then reports it to the UI.
fn fail(request: RequestId, what: &str, err: &RoomsError, ctx: &CoreCtx) {
    tracing::warn!(error = %err, "{what} failed");
    report(request, err, ctx);
}

/// The error for any target or via the parser does not accept.
fn invalid_target() -> RoomsError {
    RoomsError::Sdk("invalid room target".to_owned())
}

/// Turns a user-typed target into the room ID or alias the SDK takes, and the servers to try.
/// Accepts `!id:server`, `#alias:server` and `https://matrix.to/#/<id-or-alias>?via=...`
/// (also `http://`, or no scheme, and event permalinks, which resolve to their room).
/// The vias of the link come first, then `via`; duplicates and invalid names are dropped.
fn parse_target(
    target: &str,
    via: &[String],
) -> Result<(OwnedRoomOrAliasId, Vec<OwnedServerName>), RoomsError> {
    let target = target.trim();
    let link = ["https://matrix.to/", "http://matrix.to/", "matrix.to/"]
        .iter()
        .find_map(|prefix| target.strip_prefix(prefix));
    let (id, link_via) = if let Some(rest) = link {
        // The SDK parser only knows the https base URL.
        let uri = MatrixToUri::parse(&format!("https://matrix.to/{rest}"))
            .map_err(|_| invalid_target())?;
        let id = match uri.id() {
            MatrixId::Room(room) => OwnedRoomOrAliasId::from(room.clone()),
            MatrixId::RoomAlias(alias) => OwnedRoomOrAliasId::from(alias.clone()),
            // An event permalink names the room it belongs to; the event is not used.
            MatrixId::Event(room_or_alias, _) => room_or_alias.clone(),
            _ => return Err(invalid_target()),
        };
        (id, uri.via().to_vec())
    } else {
        let id = OwnedRoomOrAliasId::try_from(target).map_err(|_| invalid_target())?;
        (id, Vec::new())
    };

    let mut servers: Vec<OwnedServerName> = Vec::new();
    for server in link_via.into_iter().chain(parse_servers(via)) {
        if !servers.contains(&server) {
            servers.push(server);
        }
    }
    Ok((id, servers))
}

/// Parses the servers of a `via` list. An invalid name is logged and skipped: the other servers
/// still serve the join.
fn parse_servers(via: &[String]) -> Vec<OwnedServerName> {
    via.iter()
        .filter_map(|server| match OwnedServerName::try_from(server.as_str()) {
            Ok(server) => Some(server),
            Err(err) => {
                tracing::warn!(via = server.as_str(), error = %err, "skipping an invalid via server");
                None
            }
        })
        .collect()
}

/// Joins the room with the SDK, which resolves an alias through the given servers.
async fn join_room(target: &str, via: &[String], ctx: &CoreCtx) -> Result<Room, RoomsError> {
    let client = ctx.client().ok_or(RoomsError::NotLoggedIn)?;
    let (id, servers) = parse_target(target, via)?;
    client
        .join_room_by_id_or_alias(&id, &servers)
        .await
        .map_err(RoomsError::from_sdk)
}

/// Sends a knock; the SDK records the room as knocked locally.
async fn knock_room(
    target: &str,
    via: &[String],
    reason: Option<String>,
    ctx: &CoreCtx,
) -> Result<(), RoomsError> {
    let client = ctx.client().ok_or(RoomsError::NotLoggedIn)?;
    let (id, servers) = parse_target(target, via)?;
    client
        .knock(id, reason, servers)
        .await
        .map(|_| ())
        .map_err(RoomsError::from_sdk)
}

/// Fetches what we can see of the room, joined or not.
async fn load_preview(
    target: &str,
    via: &[String],
    ctx: &CoreCtx,
) -> Result<RoomPreviewInfo, RoomsError> {
    let client = ctx.client().ok_or(RoomsError::NotLoggedIn)?;
    let (id, servers) = parse_target(target, via)?;
    let preview = client
        .get_room_preview(&id, servers)
        .await
        .map_err(RoomsError::from_sdk)?;
    Ok(to_vm(&preview))
}

/// Builds the view-model of a preview. Joining is possible when the room is public or we
/// are invited; knocking when its join rule allows it.
fn to_vm(preview: &RoomPreview) -> RoomPreviewInfo {
    let membership = membership_of(preview.state);
    let join_rule = preview.join_rule.as_ref();
    let can_join = matches!(join_rule, Some(JoinRuleSummary::Public))
        || membership == Some(Membership::Invited);
    let can_knock = matches!(
        join_rule,
        Some(JoinRuleSummary::Knock | JoinRuleSummary::KnockRestricted(_))
    );
    let members = preview.num_joined_members;
    RoomPreviewInfo {
        room: RoomId::from(preview.room_id.as_str()),
        name: preview.name.clone(),
        topic: preview.topic.clone().filter(|topic| !topic.is_empty()),
        alias: preview.canonical_alias.as_ref().map(ToString::to_string),
        avatar: preview
            .avatar_url
            .as_ref()
            .map(|url| url.to_string().into()),
        // The summary always reports the count; 0 means unknown.
        member_count: (members > 0).then_some(members),
        membership,
        can_join,
        can_knock,
    }
}

/// Our membership as the SDK knows it; `None` for a room the client has no state for.
fn membership_of(state: Option<RoomState>) -> Option<Membership> {
    state.map(|state| match state {
        RoomState::Joined => Membership::Joined,
        RoomState::Invited => Membership::Invited,
        RoomState::Knocked => Membership::Knocked,
        RoomState::Left => Membership::Left,
        RoomState::Banned => Membership::Banned,
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::json;
    use tokio::sync::broadcast;
    use wiremock::matchers::{body_partial_json, method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::{Area, ErrorKind};
    use crate::test_util::{self, await_event};

    const ROOM: &str = "!room:localhost";
    const TIMEOUT: Duration = Duration::from_secs(5);

    /// A context whose client is logged in, with no room known.
    async fn ctx_for(
        server: &MatrixMockServer,
        dir: &Path,
    ) -> (CoreCtx, broadcast::Receiver<Event>) {
        let client = server.client_builder().build().await;
        let (tx, rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir), tx);
        ctx.set_client(Some(client));
        (ctx, rx)
    }

    fn servers(names: &[&str]) -> Vec<OwnedServerName> {
        names
            .iter()
            .map(|name| OwnedServerName::try_from(*name).unwrap())
            .collect()
    }

    #[test]
    fn parse_target_accepts_id_alias_and_link() {
        let (id, got) = parse_target("!room:localhost", &[]).unwrap();
        assert_eq!(id.as_str(), ROOM);
        assert!(got.is_empty());

        let (id, _) = parse_target("#lobby:localhost", &[]).unwrap();
        assert_eq!(id.as_str(), "#lobby:localhost");

        let (id, _) = parse_target("https://matrix.to/#/#lobby:localhost", &[]).unwrap();
        assert_eq!(id.as_str(), "#lobby:localhost");

        // Link vias come first, then the extra ones; the repeated `b.org` is kept once.
        let (id, got) = parse_target(
            "https://matrix.to/#/!room:localhost?via=a.org&via=b.org",
            &["b.org".to_owned(), "c.org".to_owned()],
        )
        .unwrap();
        assert_eq!(id.as_str(), ROOM);
        assert_eq!(got, servers(&["a.org", "b.org", "c.org"]));
    }

    #[test]
    fn parse_target_resolves_event_links_and_scheme_variants() {
        // An event permalink resolves to the room it belongs to, by ID or by alias.
        let (id, got) = parse_target(
            "https://matrix.to/#/!room:localhost/$ev:localhost?via=a.org",
            &[],
        )
        .unwrap();
        assert_eq!(id.as_str(), ROOM);
        assert_eq!(got, servers(&["a.org"]));

        let (id, _) =
            parse_target("https://matrix.to/#/#lobby:localhost/$ev:localhost", &[]).unwrap();
        assert_eq!(id.as_str(), "#lobby:localhost");

        // `http://` and scheme-less links are the same link.
        for link in [
            "http://matrix.to/#/!room:localhost?via=a.org",
            "matrix.to/#/!room:localhost?via=a.org",
        ] {
            let (id, got) = parse_target(link, &[]).unwrap();
            assert_eq!(id.as_str(), ROOM, "{link}");
            assert_eq!(got, servers(&["a.org"]), "{link}");
        }
    }

    #[test]
    fn parse_target_rejects_garbage() {
        let bad = [
            "",
            "hello",
            "@alice:localhost",
            "https://example.org/#/!room:localhost",
            "https://matrix.to/#/@alice:localhost",
            "https://matrix.to/#/!room:localhost?foo=bar",
            "https://matrix.to/#/!room:localhost?via=bad%20server",
        ];
        for target in bad {
            let got = parse_target(target, &[]);
            assert!(
                matches!(&got, Err(RoomsError::Sdk(msg)) if msg == "invalid room target"),
                "{target:?} was accepted: {:?}",
                got.map(|(id, _)| id)
            );
        }
    }

    #[test]
    fn parse_target_skips_an_invalid_via() {
        let (id, got) = parse_target(ROOM, &["bad server".to_owned(), "good.org".to_owned()])
            .expect("the target is valid");
        assert_eq!(id.as_str(), ROOM);
        assert_eq!(got, servers(&["good.org"]));
    }

    #[tokio::test]
    async fn join_with_an_invalid_via_uses_the_good_one() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_for(&server, dir.path()).await;
        Mock::given(method("POST"))
            .and(path_regex(r"^/_matrix/client/.*/join/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "room_id": ROOM })))
            .expect(1)
            .mount(server.server())
            .await;
        let request = RequestId::next();

        join(
            request,
            ROOM.to_owned(),
            vec!["bad server".to_owned(), "good.org".to_owned()],
            &ctx,
        )
        .await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::Joined { request: got, .. }) if *got == request)
                || matches!(evt, Event::Error { request: Some(got), .. } if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Rooms(RoomsEvt::Joined {
                request,
                room: RoomId::from(ROOM),
            }))
        );
        // The join names the good server (in `via` or `server_name`, by the server's versions),
        // and not the invalid one.
        let sent = server
            .server()
            .received_requests()
            .await
            .unwrap_or_default();
        let joins: Vec<_> = sent
            .iter()
            .filter(|req| req.url.path().contains("/join/"))
            .collect();
        let [join_request] = joins.as_slice() else {
            panic!("one join is sent, got {}", joins.len());
        };
        let query = join_request.url.query().unwrap_or_default();
        assert!(query.contains("good.org"), "{query}");
        assert!(!query.contains("bad"), "{query}");
        server.server().verify().await;
    }

    #[tokio::test]
    async fn join_emits_joined() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_for(&server, dir.path()).await;
        // `join_room_by_id_or_alias` posts to `/join/{id}`, not to the room's own join path.
        Mock::given(method("POST"))
            .and(path_regex(r"^/_matrix/client/.*/join/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "room_id": ROOM })))
            .expect(1)
            .mount(server.server())
            .await;
        let request = RequestId::next();

        join(request, ROOM.to_owned(), vec![], &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::Joined { request: got, .. }) if *got == request)
                || matches!(evt, Event::Error { request: Some(got), .. } if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Rooms(RoomsEvt::Joined {
                request,
                room: RoomId::from(ROOM),
            }))
        );
        server.server().verify().await;
    }

    #[tokio::test]
    async fn knock_emits_action_done() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_for(&server, dir.path()).await;
        Mock::given(method("POST"))
            .and(path_regex(r"^/_matrix/client/.*/knock/"))
            .and(body_partial_json(json!({ "reason": "let me in" })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "room_id": ROOM })))
            .expect(1)
            .mount(server.server())
            .await;
        let request = RequestId::next();

        knock(
            request,
            ROOM.to_owned(),
            vec![],
            Some("let me in".to_owned()),
            &ctx,
        )
        .await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
                || matches!(evt, Event::Error { request: Some(got), .. } if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        server.server().verify().await;
    }

    /// Previews a room whose summary has the given join rule.
    async fn preview_with_rule(join_rule: &str) -> RoomPreviewInfo {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_for(&server, dir.path()).await;
        server
            .mock_room_summary()
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "room_id": ROOM,
                "name": "Lobby",
                "topic": "Say hi",
                "canonical_alias": "#lobby:localhost",
                "num_joined_members": 3,
                "guest_can_join": false,
                "world_readable": false,
                "join_rule": join_rule,
            })))
            .mount()
            .await;
        let request = RequestId::next();

        preview(request, ROOM.to_owned(), vec![], &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::RoomPreview { request: got, .. }) if *got == request)
                || matches!(evt, Event::Error { request: Some(got), .. } if *got == request)
        })
        .await;
        let Some(Event::Rooms(RoomsEvt::RoomPreview { preview, .. })) = got else {
            panic!("no RoomPreview event: {got:?}");
        };
        preview
    }

    #[tokio::test]
    async fn preview_maps_join_rule() {
        let public = preview_with_rule("public").await;
        assert_eq!(public.room, RoomId::from(ROOM));
        assert_eq!(public.name.as_deref(), Some("Lobby"));
        assert_eq!(public.topic.as_deref(), Some("Say hi"));
        assert_eq!(public.alias.as_deref(), Some("#lobby:localhost"));
        assert_eq!(public.member_count, Some(3));
        assert_eq!(public.membership, None);
        assert!(public.can_join);
        assert!(!public.can_knock);

        let knock = preview_with_rule("knock").await;
        assert!(!knock.can_join);
        assert!(knock.can_knock);

        let invite = preview_with_rule("invite").await;
        assert!(!invite.can_join);
        assert!(!invite.can_knock);
    }

    #[tokio::test]
    async fn no_client_reports_auth() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), tx);

        let joining = RequestId::next();
        join(joining, ROOM.to_owned(), vec![], &ctx).await;
        let knocking = RequestId::next();
        knock(knocking, ROOM.to_owned(), vec![], None, &ctx).await;
        let previewing = RequestId::next();
        preview(previewing, ROOM.to_owned(), vec![], &ctx).await;

        for request in [joining, knocking, previewing] {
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
    }
}
