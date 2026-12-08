//! 2.10b Room aliases: the aliases registered on our homeserver (local), the published ones
//! (listed as alternatives in `m.room.canonical_alias`) and the main (canonical) one.

use matrix_sdk::Room;
use matrix_sdk::ruma::OwnedRoomAliasId;
use matrix_sdk::ruma::api::client::room::aliases::v3::Request as AliasesRequest;
use matrix_sdk::ruma::api::error::ErrorKind as RumaErrorKind;
use serde_json::{Map, Value};

use super::general::{answer, find};
use super::state_writes::{array_mut, modify};
use super::{RoomsError, report};
use crate::api::rooms::RoomAliases;
use crate::api::{Event, RequestId, RoomId, RoomsEvt};
use crate::ctx::CoreCtx;

/// The state event that holds the main alias and the published ones.
const CANONICAL: &str = "m.room.canonical_alias";

/// Answers `RoomsEvt::Aliases`.
pub(super) async fn get(request: RequestId, room: RoomId, ctx: &CoreCtx) {
    let outcome = match find(&room, ctx) {
        Ok(room) => list(&room).await,
        Err(err) => Err(err),
    };
    match outcome {
        Ok(aliases) => ctx.emit(Event::Rooms(RoomsEvt::Aliases { request, aliases })),
        Err(err) => {
            tracing::warn!(error = %err, "reading room aliases failed");
            report(request, &err, ctx);
        }
    }
}

/// Creates a local alias.
pub(super) async fn add_local(request: RequestId, room: RoomId, alias: String, ctx: &CoreCtx) {
    let outcome = match find(&room, ctx) {
        Ok(room) => add_local_alias(&room, &alias).await,
        Err(err) => Err(err),
    };
    answer(request, outcome, ctx);
}

/// Deletes a local alias.
pub(super) async fn remove_local(request: RequestId, room: RoomId, alias: String, ctx: &CoreCtx) {
    let outcome = match find(&room, ctx) {
        Ok(room) => remove_local_alias(&room, &alias).await,
        Err(err) => Err(err),
    };
    answer(request, outcome, ctx);
}

/// Publishes or unpublishes an alias. Unpublishing also removes the alias mapping from our homeserver.
pub(super) async fn set_published(
    request: RequestId,
    room: RoomId,
    alias: String,
    published: bool,
    ctx: &CoreCtx,
) {
    let outcome = match find(&room, ctx) {
        Ok(room) => set_alias_published(ctx, &room, &alias, published).await,
        Err(err) => Err(err),
    };
    answer(request, outcome, ctx);
}

/// Sets or clears the canonical alias.
pub(super) async fn set_canonical(
    request: RequestId,
    room: RoomId,
    alias: Option<String>,
    ctx: &CoreCtx,
) {
    let outcome = match find(&room, ctx) {
        Ok(room) => set_canonical_alias(ctx, &room, alias.as_deref()).await,
        Err(err) => Err(err),
    };
    answer(request, outcome, ctx);
}

/// Reads the three alias lists of a room.
async fn list(room: &Room) -> Result<RoomAliases, RoomsError> {
    let local = room
        .client()
        .send(AliasesRequest::new(room.room_id().to_owned()))
        .await
        .map_err(RoomsError::Http)?;
    Ok(RoomAliases {
        room: RoomId::from(room.room_id().as_str()),
        canonical: room.canonical_alias().map(|alias| alias.to_string()),
        published: room.alt_aliases().iter().map(ToString::to_string).collect(),
        local: local.aliases.iter().map(ToString::to_string).collect(),
    })
}

/// Registers the alias on our homeserver, pointing at this room.
async fn add_local_alias(room: &Room, alias: &str) -> Result<(), RoomsError> {
    let alias = parse(alias)?;
    room.client()
        .create_room_alias(&alias, room.room_id())
        .await
        .map_err(RoomsError::Http)
}

/// Removes the alias from our homeserver. An alias the server no longer maps (for instance one
/// unpublished, which drops its mapping) is already gone: the removal is done, as it is for the
/// mapping removal of unpublishing.
async fn remove_local_alias(room: &Room, alias: &str) -> Result<(), RoomsError> {
    let alias = parse(alias)?;
    remove_alias_mapping(room, &alias).await
}

/// Lists the alias in the canonical alias event and in the room directory, or takes it out of
/// both. Publishing refuses an alias that points at another room, before any state is written.
/// Unpublishing writes the canonical alias event first, then removes the alias mapping.
async fn set_alias_published(
    ctx: &CoreCtx,
    room: &Room,
    alias: &str,
    published: bool,
) -> Result<(), RoomsError> {
    let alias = parse(alias)?;
    if published {
        let created = room
            .privacy_settings()
            .publish_room_alias_in_room_directory(&alias)
            .await
            .map_err(RoomsError::from_sdk)?;
        if !created {
            ensure_points_at_room(room, &alias).await?;
        }
        modify(ctx, room, CANONICAL, "", |content| {
            edit_alt_aliases(content, |listed| {
                if !listed
                    .iter()
                    .any(|other| other.as_str() == Some(alias.as_str()))
                {
                    listed.push(Value::from(alias.as_str()));
                }
            })
        })
        .await
    } else {
        modify(ctx, room, CANONICAL, "", |content| {
            if content.get("alias").and_then(Value::as_str) == Some(alias.as_str()) {
                content.remove("alias");
            }
            edit_alt_aliases(content, |listed| {
                listed.retain(|other| other.as_str() != Some(alias.as_str()));
            })
        })
        .await?;
        remove_alias_mapping(room, &alias).await
    }
}

/// Edits the list of published aliases of the canonical alias content. An empty list is left
/// out of the content, as the SDK serializes it.
fn edit_alt_aliases(
    content: &mut Map<String, Value>,
    edit: impl FnOnce(&mut Vec<Value>),
) -> Result<(), RoomsError> {
    let listed = array_mut(content, "alt_aliases")?;
    edit(listed);
    if listed.is_empty() {
        content.remove("alt_aliases");
    }
    Ok(())
}

/// Fails unless the alias already resolves to this room.
async fn ensure_points_at_room(room: &Room, alias: &OwnedRoomAliasId) -> Result<(), RoomsError> {
    let resolved = room
        .client()
        .resolve_room_alias(alias)
        .await
        .map_err(RoomsError::Http)?;
    if resolved.room_id.as_str() == room.room_id().as_str() {
        Ok(())
    } else {
        Err(RoomsError::Sdk(
            "alias already used by another room".to_owned(),
        ))
    }
}

/// Removes the alias mapping from our homeserver. An alias that is already gone counts as removed.
async fn remove_alias_mapping(room: &Room, alias: &OwnedRoomAliasId) -> Result<(), RoomsError> {
    match room.client().remove_room_alias(alias).await {
        Ok(()) => Ok(()),
        Err(err) if matches!(err.client_api_error_kind(), Some(RumaErrorKind::NotFound)) => Ok(()),
        Err(err) => Err(RoomsError::Http(err)),
    }
}

/// Sets the main alias, keeping the other published aliases (the new main one is not repeated).
async fn set_canonical_alias(
    ctx: &CoreCtx,
    room: &Room,
    alias: Option<&str>,
) -> Result<(), RoomsError> {
    let alias = alias.map(parse).transpose()?;
    let main = alias.as_ref().map(|alias| alias.as_str());
    modify(ctx, room, CANONICAL, "", |content| {
        match main {
            Some(main) => {
                content.insert("alias".to_owned(), Value::from(main));
            }
            None => {
                content.remove("alias");
            }
        }
        // The new main alias is not repeated among the published ones. Without a main alias
        // the published list is left as it is.
        match main {
            Some(main) => edit_alt_aliases(content, |listed| {
                listed.retain(|other| other.as_str() != Some(main));
            }),
            None => Ok(()),
        }
    })
    .await
}

/// Parses a full alias such as `#team:example.org`.
fn parse(alias: &str) -> Result<OwnedRoomAliasId, RoomsError> {
    OwnedRoomAliasId::try_from(alias).map_err(|_| RoomsError::Sdk(format!("invalid alias {alias}")))
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use matrix_sdk::config::SyncSettings;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{body_json, method, path, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::{Area, ErrorKind};
    use crate::rooms::state_writes::test_support::{mount_get, mount_stored_delayed};
    use crate::test_util::{self, await_event};

    const ROOM: &str = "!room:localhost";
    const ALIAS: &str = "#team:localhost";
    const PUBLISHED: &str = "#pub:localhost";
    const TIMEOUT: Duration = Duration::from_secs(5);
    const DIRECTORY: &str = r"^/_matrix/client/v3/directory/room/.*$";
    const CANONICAL_PUT: &str = r"^/_matrix/client/v3/rooms/.*/state/m\.room\.canonical_alias/?$";

    /// A context whose client is logged in and has joined `ROOM`, with no state.
    async fn joined_ctx(
        server: &MatrixMockServer,
        dir: &Path,
    ) -> (CoreCtx, broadcast::Receiver<Event>) {
        synced_ctx(server, dir, Vec::new()).await
    }

    /// A context whose client has synced `ROOM` with `state` as its state events.
    async fn synced_ctx(
        server: &MatrixMockServer,
        dir: &Path,
        state: Vec<Value>,
    ) -> (CoreCtx, broadcast::Receiver<Event>) {
        let client = server.client_builder().build().await;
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

    /// A canonical alias state event with `content`.
    fn canonical(content: Value) -> Value {
        json!({
            "type": "m.room.canonical_alias",
            "state_key": "",
            "event_id": "$canonical:localhost",
            "sender": "@alice:localhost",
            "origin_server_ts": 1,
            "content": content,
        })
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

    /// A 200 answer with an empty body that also satisfies event writes.
    fn ok() -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(json!({ "event_id": "$e:localhost" }))
    }

    /// Mocks `times` calls of `verb` on a path matching `pattern`, with an optional exact body.
    async fn mock_call(
        server: &MatrixMockServer,
        verb: &str,
        pattern: &str,
        response: ResponseTemplate,
        body: Option<Value>,
        times: u64,
    ) {
        let mut mock = Mock::given(method(verb)).and(path_regex(pattern));
        if let Some(body) = body {
            mock = mock.and(body_json(body));
        }
        mock.respond_with(response)
            .expect(times)
            .mount(server.server())
            .await;
    }

    #[tokio::test]
    async fn get_aliases_lists_canonical_published_and_local() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = synced_ctx(
            &server,
            dir.path(),
            vec![canonical(
                json!({ "alias": ALIAS, "alt_aliases": [PUBLISHED] }),
            )],
        )
        .await;
        mock_call(
            &server,
            "GET",
            r"^/_matrix/client/v3/rooms/.*/aliases$",
            ResponseTemplate::new(200).set_body_json(json!({
                "aliases": [ALIAS, "#local:localhost"]
            })),
            None,
            1,
        )
        .await;
        let request = RequestId::next();

        get(request, RoomId::from(ROOM), &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::Aliases { request: got, .. }) if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Rooms(RoomsEvt::Aliases {
                request,
                aliases: RoomAliases {
                    room: RoomId::from(ROOM),
                    canonical: Some(ALIAS.to_owned()),
                    published: vec![PUBLISHED.to_owned()],
                    local: vec![ALIAS.to_owned(), "#local:localhost".to_owned()],
                },
            }))
        );
        server.server().verify().await;
    }

    #[tokio::test]
    async fn add_local_registers_alias() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        mock_call(&server, "PUT", DIRECTORY, ok(), None, 1).await;
        let request = RequestId::next();

        add_local(request, RoomId::from(ROOM), ALIAS.to_owned(), &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::ActionDone { request }))
        );
        server.server().verify().await;
    }

    #[tokio::test]
    async fn add_local_unknown_room_reports_not_found() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        let request = RequestId::next();

        add_local(
            request,
            RoomId::from("!missing:localhost"),
            ALIAS.to_owned(),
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

    #[tokio::test]
    async fn add_local_server_error_is_reported() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        let response = ResponseTemplate::new(500).set_body_json(json!({
            "errcode": "M_UNKNOWN", "error": "boom"
        }));
        mock_call(&server, "PUT", DIRECTORY, response, None, 1).await;
        let request = RequestId::next();

        add_local(request, RoomId::from(ROOM), ALIAS.to_owned(), &ctx).await;

        let got = answer_of(&mut rx, request).await;
        assert!(
            matches!(
                got,
                Some(Event::Error {
                    kind: ErrorKind::Other(_),
                    ..
                })
            ),
            "unexpected answer: {got:?}"
        );
    }

    #[tokio::test]
    async fn remove_local_deletes_alias() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        mock_call(&server, "DELETE", DIRECTORY, ok(), None, 1).await;
        let request = RequestId::next();

        remove_local(request, RoomId::from(ROOM), ALIAS.to_owned(), &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::ActionDone { request }))
        );
        server.server().verify().await;
    }

    #[tokio::test]
    async fn remove_local_unknown_alias_is_done() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        mock_call(
            &server,
            "DELETE",
            DIRECTORY,
            ResponseTemplate::new(404).set_body_json(json!({
                "errcode": "M_NOT_FOUND", "error": "Unknown room alias"
            })),
            None,
            1,
        )
        .await;
        let request = RequestId::next();

        remove_local(request, RoomId::from(ROOM), ALIAS.to_owned(), &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::ActionDone { request }))
        );
        server.server().verify().await;
    }

    #[tokio::test]
    async fn publish_free_alias_lists_it_in_canonical_event() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = synced_ctx(
            &server,
            dir.path(),
            vec![canonical(json!({ "alias": ALIAS }))],
        )
        .await;
        mount_get(&server, CANONICAL, Some(json!({ "alias": ALIAS }))).await;
        // Alias is free: the availability check gets a 404, then the alias is created.
        mock_call(
            &server,
            "GET",
            DIRECTORY,
            ResponseTemplate::new(404).set_body_json(json!({
                "errcode": "M_NOT_FOUND", "error": "Room alias not found"
            })),
            None,
            1,
        )
        .await;
        mock_call(&server, "PUT", DIRECTORY, ok(), None, 1).await;
        mock_call(
            &server,
            "PUT",
            CANONICAL_PUT,
            ok(),
            Some(json!({ "alias": ALIAS, "alt_aliases": [PUBLISHED] })),
            1,
        )
        .await;
        let request = RequestId::next();

        set_published(
            request,
            RoomId::from(ROOM),
            PUBLISHED.to_owned(),
            true,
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
    async fn publish_alias_of_another_room_is_refused_before_state_write() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = synced_ctx(
            &server,
            dir.path(),
            vec![canonical(json!({ "alias": ALIAS }))],
        )
        .await;
        // The alias is taken, and it points at another room.
        mock_call(
            &server,
            "GET",
            DIRECTORY,
            ResponseTemplate::new(200).set_body_json(json!({
                "room_id": "!other:localhost", "servers": []
            })),
            None,
            2,
        )
        .await;
        mock_call(&server, "PUT", CANONICAL_PUT, ok(), None, 0).await;
        let request = RequestId::next();

        set_published(
            request,
            RoomId::from(ROOM),
            PUBLISHED.to_owned(),
            true,
            &ctx,
        )
        .await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::Other("alias already used by another room".to_owned()),
            })
        );
        server.server().verify().await;
    }

    #[tokio::test]
    async fn unpublish_updates_canonical_event_then_removes_mapping() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = synced_ctx(
            &server,
            dir.path(),
            vec![canonical(
                json!({ "alias": ALIAS, "alt_aliases": [PUBLISHED] }),
            )],
        )
        .await;
        mount_get(
            &server,
            CANONICAL,
            Some(json!({ "alias": ALIAS, "alt_aliases": [PUBLISHED] })),
        )
        .await;
        mock_call(
            &server,
            "PUT",
            CANONICAL_PUT,
            ok(),
            Some(json!({ "alias": ALIAS })),
            1,
        )
        .await;
        mock_call(&server, "DELETE", DIRECTORY, ok(), None, 1).await;
        let request = RequestId::next();

        set_published(
            request,
            RoomId::from(ROOM),
            PUBLISHED.to_owned(),
            false,
            &ctx,
        )
        .await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::ActionDone { request }))
        );
        server.server().verify().await;
    }

    /// The two publishes run at once. Their canonical GETs answer after a delay, so without the
    /// room's queue both would read the same list and the second PUT would drop the first alias.
    #[tokio::test]
    async fn concurrent_alt_alias_writes_both_survive() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let stored = mount_stored_delayed(
            &server,
            CANONICAL,
            Some(json!({ "alias": ALIAS })),
            Duration::from_millis(100),
        )
        .await;
        let (ctx, mut rx) = synced_ctx(
            &server,
            dir.path(),
            vec![canonical(json!({ "alias": ALIAS }))],
        )
        .await;
        // Both aliases are free: the availability checks get a 404, then the aliases are created.
        mock_call(
            &server,
            "GET",
            DIRECTORY,
            ResponseTemplate::new(404).set_body_json(json!({
                "errcode": "M_NOT_FOUND", "error": "Room alias not found"
            })),
            None,
            2,
        )
        .await;
        mock_call(&server, "PUT", DIRECTORY, ok(), None, 2).await;
        let (first, second) = (RequestId::next(), RequestId::next());

        tokio::join!(
            set_published(
                first,
                RoomId::from(ROOM),
                "#first:localhost".to_owned(),
                true,
                &ctx
            ),
            set_published(
                second,
                RoomId::from(ROOM),
                "#second:localhost".to_owned(),
                true,
                &ctx
            ),
        );

        for _ in 0..2 {
            let got = await_event(&mut rx, TIMEOUT, |evt| {
                matches!(
                    evt,
                    Event::Rooms(RoomsEvt::ActionDone { .. }) | Event::Error { .. }
                )
            })
            .await;
            assert!(
                matches!(got, Some(Event::Rooms(RoomsEvt::ActionDone { .. }))),
                "unexpected answer: {got:?}"
            );
        }
        let content = stored.content().unwrap_or_default();
        let mut listed: Vec<&str> = content["alt_aliases"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        listed.sort_unstable();
        assert_eq!(listed, ["#first:localhost", "#second:localhost"]);
        assert_eq!(content["alias"], json!(ALIAS));
    }

    #[tokio::test]
    async fn set_canonical_keeps_other_published_aliases() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = synced_ctx(
            &server,
            dir.path(),
            vec![canonical(
                json!({ "alias": ALIAS, "alt_aliases": [PUBLISHED, "#new:localhost"] }),
            )],
        )
        .await;
        mount_get(
            &server,
            CANONICAL,
            Some(json!({ "alias": ALIAS, "alt_aliases": [PUBLISHED, "#new:localhost"] })),
        )
        .await;
        mock_call(
            &server,
            "PUT",
            CANONICAL_PUT,
            ok(),
            Some(json!({ "alias": "#new:localhost", "alt_aliases": [PUBLISHED] })),
            1,
        )
        .await;
        let request = RequestId::next();

        set_canonical(
            request,
            RoomId::from(ROOM),
            Some("#new:localhost".to_owned()),
            &ctx,
        )
        .await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::ActionDone { request }))
        );
        server.server().verify().await;
    }
}
