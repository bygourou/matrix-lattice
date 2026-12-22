//! 2.8 Room directory: searches the public room directory of a server, page by page.

use matrix_sdk::ruma::api::client::directory::get_public_rooms_filtered::v3::{Request, Response};
use matrix_sdk::ruma::api::{FeatureFlag, MatrixVersion};
use matrix_sdk::ruma::directory::{Filter, PublicRoomsChunk, RoomTypeFilter};
use matrix_sdk::ruma::{OwnedServerName, UInt};

use crate::api::rooms::DirectoryRoom;
use crate::api::{Event, MxcUri, RequestId, RoomId, RoomsEvt};
use crate::ctx::CoreCtx;

use super::{RoomsError, report};

/// Page size when the caller asks for 0.
const DEFAULT_LIMIT: u32 = 20;
/// Largest page the homeserver is asked for.
const MAX_LIMIT: u32 = 100;

/// The unstable feature that says the server filters public rooms by room type (MSC3827).
const SPACE_FILTER_FEATURE: &str = "org.matrix.msc3827.stable";

/// Searches the public directory; answers `RoomsEvt::DirectoryPage`.
pub(super) async fn search(
    request: RequestId,
    server: Option<String>,
    term: String,
    since: Option<String>,
    limit: u32,
    room_type: Option<String>,
    ctx: &CoreCtx,
) {
    let wanted = room_type
        .as_deref()
        .map(str::trim)
        .filter(|kind| !kind.is_empty())
        .map(str::to_owned);
    match fetch(server, term, since, limit, wanted.clone(), ctx).await {
        Ok(response) => ctx.emit(Event::Rooms(RoomsEvt::DirectoryPage {
            request,
            rooms: response
                .chunk
                .iter()
                .filter(|chunk| room_matches(chunk, wanted.as_deref()))
                .map(to_vm)
                .collect(),
            next_batch: response.next_batch,
        })),
        Err(err) => {
            tracing::warn!(error = %err, "directory search failed");
            report(request, &err, ctx);
        }
    }
}

/// Builds and sends the directory request.
async fn fetch(
    server: Option<String>,
    term: String,
    since: Option<String>,
    limit: u32,
    room_type: Option<String>,
    ctx: &CoreCtx,
) -> Result<Response, RoomsError> {
    let client = ctx.client().ok_or(RoomsError::NotLoggedIn)?;
    let server = server
        .map(|name| {
            OwnedServerName::try_from(name.as_str())
                .map_err(|_| RoomsError::Sdk("invalid server name".to_owned()))
        })
        .transpose()?;
    let term = term.trim();
    let mut filter = Filter::new();
    if !term.is_empty() {
        filter.generic_search_term = Some(term.to_owned());
    }
    if let Some(kind) = &room_type
        && supports_room_type_filter(&client).await
    {
        filter.room_types = vec![RoomTypeFilter::from(Some(kind.clone()))];
    }
    let mut request = Request::new();
    request.server = server;
    request.limit = Some(UInt::from(page_size(limit)));
    request.since = since;
    request.filter = filter;
    Ok(client.public_rooms_filtered(request).await?)
}

/// Whether the homeserver supports filtering the public directory by room type. An unknown
/// answer counts as supported: the server ignores the filter if it does not, and the response is
/// filtered locally anyway.
async fn supports_room_type_filter(client: &matrix_sdk::Client) -> bool {
    match client.supported_versions_cached().await {
        Ok(Some(supported)) => {
            supported
                .versions
                .iter()
                .any(|version| *version >= MatrixVersion::V1_4)
                || supported
                    .features
                    .contains(&FeatureFlag::from(SPACE_FILTER_FEATURE))
        }
        _ => true,
    }
}

/// Whether a directory chunk matches the requested room type. Every chunk matches when no type
/// was asked for; otherwise the room must carry that type (the client-side fallback for servers
/// that ignore `room_types`).
fn room_matches(chunk: &PublicRoomsChunk, room_type: Option<&str>) -> bool {
    let Some(wanted) = room_type else {
        return true;
    };
    chunk
        .room_type
        .as_ref()
        .is_some_and(|kind| kind.as_str() == wanted)
}

/// Clamps the page size to what the homeserver accepts; 0 means the default.
fn page_size(limit: u32) -> u32 {
    match limit {
        0 => DEFAULT_LIMIT,
        limit => limit.min(MAX_LIMIT),
    }
}

/// Maps one directory entry to its view-model.
fn to_vm(chunk: &PublicRoomsChunk) -> DirectoryRoom {
    DirectoryRoom {
        room: RoomId::from(chunk.room_id.as_str()),
        name: chunk.name.clone(),
        topic: chunk.topic.clone(),
        alias: chunk.canonical_alias.as_ref().map(ToString::to_string),
        avatar: chunk
            .avatar_url
            .as_ref()
            .map(|uri| MxcUri::from(uri.as_str())),
        member_count: u64::from(chunk.num_joined_members),
        guest_can_join: chunk.guest_can_join,
        world_readable: chunk.world_readable,
        room_type: chunk
            .room_type
            .as_ref()
            .map(|kind| kind.as_str().to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::json;
    use tokio::sync::broadcast;
    use wiremock::matchers::{body_json, method, path, query_param};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::{Area, ErrorKind};
    use crate::test_util::{self, await_event};

    const TIMEOUT: Duration = Duration::from_secs(5);

    /// A context whose client is logged in against the mock server.
    async fn logged_in_ctx(
        server: &MatrixMockServer,
        dir: &Path,
    ) -> (CoreCtx, broadcast::Receiver<Event>) {
        let client = server.client_builder().build().await;
        let (tx, rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir), tx);
        ctx.set_client(Some(client));
        (ctx, rx)
    }

    /// The `DirectoryPage` answer to `request`, if one arrives.
    async fn await_page(rx: &mut broadcast::Receiver<Event>, request: RequestId) -> Option<Event> {
        await_event(rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::DirectoryPage { request: got, .. }) if *got == request)
        })
        .await
    }

    fn sample_chunk() -> PublicRoomsChunk {
        serde_json::from_value(json!({
            "room_id": "!rust:example.org",
            "name": "Rust",
            "topic": "All things Rust",
            "canonical_alias": "#rust:example.org",
            "avatar_url": "mxc://example.org/abc",
            "num_joined_members": 42,
            "world_readable": true,
            "guest_can_join": false,
            "room_type": "m.space"
        }))
        .unwrap()
    }

    #[test]
    fn to_vm_maps_all_fields() {
        let got = to_vm(&sample_chunk());

        assert_eq!(
            got,
            DirectoryRoom {
                room: RoomId::from("!rust:example.org"),
                name: Some("Rust".to_owned()),
                topic: Some("All things Rust".to_owned()),
                alias: Some("#rust:example.org".to_owned()),
                avatar: Some(MxcUri::from("mxc://example.org/abc")),
                member_count: 42,
                guest_can_join: false,
                world_readable: true,
                room_type: Some("m.space".to_owned()),
            }
        );
    }

    #[tokio::test]
    async fn search_sends_term_server_and_since() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = logged_in_ctx(&server, dir.path()).await;
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/publicRooms"))
            .and(query_param("server", "example.org"))
            .and(body_json(json!({
                "limit": 5,
                "since": "s1",
                "filter": { "generic_search_term": "rust" }
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "chunk": [] })))
            .expect(1)
            .mount(server.server())
            .await;
        let request = RequestId::next();

        search(
            request,
            Some("example.org".to_owned()),
            " rust ".to_owned(),
            Some("s1".to_owned()),
            5,
            None,
            &ctx,
        )
        .await;

        let got = await_page(&mut rx, request).await;
        assert_eq!(
            got,
            Some(Event::Rooms(RoomsEvt::DirectoryPage {
                request,
                rooms: vec![],
                next_batch: None,
            }))
        );
        server.server().verify().await;
    }

    #[tokio::test]
    async fn search_returns_next_batch() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = logged_in_ctx(&server, dir.path()).await;
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/publicRooms"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "chunk": [{
                    "room_id": "!rust:example.org",
                    "num_joined_members": 3,
                    "world_readable": false,
                    "guest_can_join": true
                }],
                "next_batch": "n2",
                "total_room_count_estimate": 1
            })))
            .expect(1)
            .mount(server.server())
            .await;
        let request = RequestId::next();

        search(request, None, String::new(), None, 10, None, &ctx).await;

        let got = await_page(&mut rx, request).await;
        assert_eq!(
            got,
            Some(Event::Rooms(RoomsEvt::DirectoryPage {
                request,
                rooms: vec![DirectoryRoom {
                    room: RoomId::from("!rust:example.org"),
                    name: None,
                    topic: None,
                    alias: None,
                    avatar: None,
                    member_count: 3,
                    guest_can_join: true,
                    world_readable: false,
                    room_type: None,
                }],
                next_batch: Some("n2".to_owned()),
            }))
        );
        server.server().verify().await;
    }

    #[tokio::test]
    async fn empty_term_sends_no_filter() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = logged_in_ctx(&server, dir.path()).await;
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/publicRooms"))
            .and(body_json(json!({ "limit": 20 })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "chunk": [] })))
            .expect(1)
            .mount(server.server())
            .await;
        let request = RequestId::next();

        search(request, None, "   ".to_owned(), None, 0, None, &ctx).await;

        let got = await_page(&mut rx, request).await;
        assert!(matches!(
            got,
            Some(Event::Rooms(RoomsEvt::DirectoryPage { .. }))
        ));
        server.server().verify().await;
    }

    #[tokio::test]
    async fn its_space_filter_drops_other_rooms_from_the_answer() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = logged_in_ctx(&server, dir.path()).await;
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/publicRooms"))
            .and(body_json(json!({
                "limit": 20,
                "filter": {
                    "generic_search_term": "design",
                    "room_types": ["m.space"]
                }
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "chunk": [
                    {
                        "room_id": "!space:example.org",
                        "name": "Design space",
                        "num_joined_members": 5,
                        "world_readable": true,
                        "guest_can_join": false,
                        "room_type": "m.space"
                    },
                    {
                        "room_id": "!room:example.org",
                        "name": "Design room",
                        "num_joined_members": 9,
                        "world_readable": true,
                        "guest_can_join": false
                    }
                ]
            })))
            .expect(1)
            .mount(server.server())
            .await;
        let request = RequestId::next();

        search(
            request,
            None,
            "design".to_owned(),
            None,
            0,
            Some("m.space".to_owned()),
            &ctx,
        )
        .await;

        let Some(Event::Rooms(RoomsEvt::DirectoryPage { rooms, .. })) =
            await_page(&mut rx, request).await
        else {
            panic!("no directory page");
        };
        assert_eq!(rooms.len(), 1, "only the space is returned");
        assert_eq!(rooms[0].room, RoomId::from("!space:example.org"));
        assert_eq!(rooms[0].room_type.as_deref(), Some("m.space"));
        server.server().verify().await;
    }

    #[tokio::test]
    async fn an_old_server_gets_no_room_type_filter_and_is_filtered_locally() {
        use matrix_sdk::ruma::api::MatrixVersion;

        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server
            .client_builder()
            .server_versions(vec![MatrixVersion::V1_3])
            .build()
            .await;
        let (tx, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), tx);
        ctx.set_client(Some(client));
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/publicRooms"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "chunk": [
                    {
                        "room_id": "!room:example.org",
                        "name": "Design room",
                        "num_joined_members": 9,
                        "world_readable": true,
                        "guest_can_join": false
                    },
                    {
                        "room_id": "!space:example.org",
                        "name": "Design space",
                        "num_joined_members": 5,
                        "world_readable": true,
                        "guest_can_join": false,
                        "room_type": "m.space"
                    }
                ]
            })))
            .expect(1)
            .mount(server.server())
            .await;
        let request = RequestId::next();

        search(
            request,
            None,
            "design".to_owned(),
            None,
            0,
            Some("m.space".to_owned()),
            &ctx,
        )
        .await;

        let Some(Event::Rooms(RoomsEvt::DirectoryPage { rooms, .. })) =
            await_page(&mut rx, request).await
        else {
            panic!("no directory page");
        };
        assert_eq!(rooms.len(), 1, "the client-side filter keeps the space");
        assert_eq!(rooms[0].room, RoomId::from("!space:example.org"));
        let requests = server
            .server()
            .received_requests()
            .await
            .expect("the request was received");
        let directory = requests
            .iter()
            .find(|request| request.url.path().ends_with("/publicRooms"))
            .expect("a directory request was received");
        let body: serde_json::Value =
            serde_json::from_slice(&directory.body).expect("the request body is JSON");
        assert_eq!(
            body["filter"],
            json!({ "generic_search_term": "design" }),
            "an old server is not sent room_types"
        );
        server.server().verify().await;
    }

    #[tokio::test]
    async fn invalid_server_reports_error() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = logged_in_ctx(&server, dir.path()).await;
        let request = RequestId::next();

        search(
            request,
            Some("not a server".to_owned()),
            String::new(),
            None,
            10,
            None,
            &ctx,
        )
        .await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { area: Area::Rooms, request: Some(got), .. } if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::Other("invalid server name".to_owned()),
            })
        );
    }

    #[tokio::test]
    async fn no_client_reports_auth() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), tx);
        let request = RequestId::next();

        search(request, None, String::new(), None, 10, None, &ctx).await;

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
