//! `SearchCmd::Search` (4.12): merges the local index and the server, one opaque page token.
//!
//! The token is a JSON string, `{"v":1,"local":<offset>,"server":<next_batch>}`. Without a token
//! both sources start. A side that is `null` has no more hits; when both are `null` there is no
//! next page.

use std::cmp::Reverse;
use std::collections::HashSet;

use serde::{Deserialize, Serialize};

#[cfg(feature = "search-index")]
use super::local;
use super::{SearchError, ServerPage, names, server};
use crate::api::search::{SearchHit, SearchScope};
use crate::api::{Area, ErrorKind, Event, EventId, RequestId, RoomId, SearchEvt};
use crate::ctx::CoreCtx;

/// Hits asked from the local index per page.
#[cfg(feature = "search-index")]
const LOCAL_PAGE: usize = 20;
/// Version written in the page token; other versions are refused.
const TOKEN_VERSION: u8 = 1;

/// Where one source stands. `Start`: before its first page (no token yet). `At`: where its next
/// page starts. `Done`: no more hits, or it failed on the last page.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Pos<T> {
    Start,
    At(T),
    Done,
}

/// Where both sources stand: the state behind one page token.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Cursor {
    local: Pos<usize>,
    server: Pos<String>,
}

impl Cursor {
    /// The first page. Without the `search-index` feature the local source never runs.
    fn start() -> Self {
        Self {
            local: if cfg!(feature = "search-index") {
                Pos::Start
            } else {
                Pos::Done
            },
            server: Pos::Start,
        }
    }
}

/// The page token as written in the response. A `null` side has no more hits.
#[derive(Serialize, Deserialize)]
struct Token {
    v: u8,
    local: Option<usize>,
    server: Option<String>,
}

/// The cursor a page request starts from, `None` when the token is not one this build wrote.
fn decode_token(page: Option<&str>) -> Option<Cursor> {
    let Some(page) = page else {
        return Some(Cursor::start());
    };
    let token: Token = serde_json::from_str(page).ok()?;
    if token.v != TOKEN_VERSION {
        return None;
    }
    Some(Cursor {
        local: token.local.map_or(Pos::Done, Pos::At),
        server: token.server.map_or(Pos::Done, Pos::At),
    })
}

/// The token of the next page, `None` when both sources are done. A source still at `Start` is
/// written as `null`, but that cannot happen: every source that runs moves on in the page it runs.
fn encode_token(cursor: &Cursor) -> Option<String> {
    let local = match cursor.local {
        Pos::At(offset) => Some(offset),
        Pos::Start | Pos::Done => None,
    };
    let server = match &cursor.server {
        Pos::At(token) => Some(token.clone()),
        Pos::Start | Pos::Done => None,
    };
    if local.is_none() && server.is_none() {
        return None;
    }
    serde_json::to_string(&Token {
        v: TOKEN_VERSION,
        local,
        server,
    })
    .ok()
}

/// What one source gave for this page.
enum Fetched<T> {
    /// The source has no more hits (it was done before this page).
    Skipped,
    /// The page, and where the source stands after it.
    Page(T),
    /// The source failed; it is done from now on.
    Failed(SearchError),
}

type LocalOutcome = Fetched<(Vec<SearchHit>, Pos<usize>)>;
type ServerOutcome = Fetched<(Vec<SearchHit>, Pos<String>)>;

/// One page of the local index, starting at the cursor. Skipped when it is done.
#[cfg(feature = "search-index")]
async fn local_part(
    ctx: &CoreCtx,
    query: &str,
    scope: &SearchScope,
    pos: &Pos<usize>,
    context: u8,
) -> LocalOutcome {
    let offset = match pos {
        Pos::Done => return Fetched::Skipped,
        Pos::Start => 0,
        Pos::At(offset) => *offset,
    };
    match local::search(ctx, query, scope, offset, LOCAL_PAGE, context).await {
        Ok(page) => Fetched::Page((page.hits, page.next_offset.map_or(Pos::Done, Pos::At))),
        Err(err) => Fetched::Failed(err),
    }
}

/// Without the local index there is nothing to fetch.
#[cfg(not(feature = "search-index"))]
async fn local_part(
    _ctx: &CoreCtx,
    _query: &str,
    _scope: &SearchScope,
    _pos: &Pos<usize>,
    _context: u8,
) -> LocalOutcome {
    Fetched::Skipped
}

/// One page of the server, starting at the cursor. Skipped when it is done.
async fn server_part(
    ctx: &CoreCtx,
    query: &str,
    scope: &SearchScope,
    pos: &Pos<String>,
    context: u8,
) -> ServerOutcome {
    let token = match pos {
        Pos::Done => return Fetched::Skipped,
        Pos::Start => None,
        Pos::At(token) => Some(token.as_str()),
    };
    match server::search(ctx, query, scope, token, context).await {
        Ok(ServerPage { hits, next_token }) => {
            Fetched::Page((hits, next_token.map_or(Pos::Done, Pos::At)))
        }
        Err(err) => Fetched::Failed(err),
    }
}

/// Joins the two sources of one page into the hits and the next cursor. A failed source is
/// logged and marked done. The page fails only when no source answered and one of them failed:
/// the kind of the first failure is returned.
fn combine(
    local: LocalOutcome,
    server: ServerOutcome,
    mut cursor: Cursor,
) -> Result<(Vec<SearchHit>, Cursor), ErrorKind> {
    let mut local_hits = Vec::new();
    let mut server_hits = Vec::new();
    let mut answered = false;
    let mut failure: Option<ErrorKind> = None;
    match local {
        Fetched::Skipped => {}
        Fetched::Page((hits, next)) => {
            answered = true;
            local_hits = hits;
            cursor.local = next;
        }
        Fetched::Failed(err) => {
            tracing::warn!(error = %err, "local search failed");
            if failure.is_none() {
                failure = Some(err.kind());
            }
            cursor.local = Pos::Done;
        }
    }
    match server {
        Fetched::Skipped => {}
        Fetched::Page((hits, next)) => {
            answered = true;
            server_hits = hits;
            cursor.server = next;
        }
        Fetched::Failed(err) => {
            tracing::warn!(error = %err, "server search failed");
            if failure.is_none() {
                failure = Some(err.kind());
            }
            cursor.server = Pos::Done;
        }
    }
    if let Some(kind) = failure.filter(|_| !answered) {
        return Err(kind);
    }
    Ok((merge_hits(local_hits, server_hits), cursor))
}

/// Drops the server hits the local index already gave (same room and event), orders the page by
/// time, newest first, and keeps one hit per message (an edit can come back beside its original;
/// the newer one carries the latest text). Scores are not compared across sources: they do not
/// share a scale. Ties keep the local hits first.
fn merge_hits(local: Vec<SearchHit>, server: Vec<SearchHit>) -> Vec<SearchHit> {
    let kept: Vec<SearchHit> = {
        let known: HashSet<(&RoomId, &EventId)> =
            local.iter().map(|hit| (&hit.room, &hit.event)).collect();
        server
            .into_iter()
            .filter(|hit| !known.contains(&(&hit.room, &hit.event)))
            .collect()
    };
    let mut hits = local;
    hits.extend(kept);
    hits.sort_by_key(|hit| Reverse(hit.ts_ms));
    let mut seen = HashSet::new();
    hits.retain(|hit| seen.insert((hit.room.clone(), hit.event.clone())));
    hits
}

/// Handles `SearchCmd::Search`: answers `Results` with one page of hits, or one `Error`.
pub(super) async fn search(
    request: RequestId,
    query: String,
    scope: SearchScope,
    page: Option<String>,
    context: u8,
    ctx: &CoreCtx,
) {
    let Some(cursor) = decode_token(page.as_deref()) else {
        ctx.error(
            Area::Search,
            Some(request),
            ErrorKind::Other("invalid page token".to_owned()),
        );
        return;
    };
    let query = query.trim();
    if query.is_empty() {
        ctx.emit(Event::Search(SearchEvt::Results {
            request,
            hits: Vec::new(),
            next_page: None,
            filtered: None,
        }));
        return;
    }
    if ctx.client().is_none() {
        ctx.error(Area::Search, Some(request), SearchError::NoClient.kind());
        return;
    }
    let (local, server) = tokio::join!(
        local_part(ctx, query, &scope, &cursor.local, context),
        server_part(ctx, query, &scope, &cursor.server, context),
    );
    match combine(local, server, cursor) {
        Ok((mut hits, cursor)) => {
            if let Some(client) = ctx.client() {
                names::fill(&client, &mut hits).await;
            }
            ctx.emit(Event::Search(SearchEvt::Results {
                request,
                hits,
                next_page: encode_token(&cursor),
                filtered: None,
            }));
        }
        Err(kind) => ctx.error(Area::Search, Some(request), kind),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::json;
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path, query_param, query_param_is_missing};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::UserId;
    use crate::api::search::HitSource;
    use crate::test_util::{self, await_event};

    const ROOM: &str = "!room:example.org";
    const TIMEOUT: Duration = Duration::from_secs(5);

    fn hit(room: &str, event: &str, ts_ms: u64, source: HitSource) -> SearchHit {
        SearchHit {
            room: RoomId::from(room),
            event: EventId::from(event),
            sender: UserId::from("@alice:example.org"),
            sender_name: None,
            ts_ms,
            body: format!("body of {event}"),
            score: None,
            source,
            before: Vec::new(),
            after: Vec::new(),
        }
    }

    fn server_cursor(token: &str) -> Cursor {
        Cursor {
            local: Pos::Done,
            server: Pos::At(token.to_owned()),
        }
    }

    fn done() -> Cursor {
        Cursor {
            local: Pos::Done,
            server: Pos::Done,
        }
    }

    #[test]
    fn token_absent_starts_both_sources() {
        assert_eq!(decode_token(None), Some(Cursor::start()));
    }

    #[test]
    fn token_round_trips_positions() {
        let cursor = Cursor {
            local: Pos::At(20),
            server: Pos::At("t1".to_owned()),
        };

        let token = encode_token(&cursor).unwrap();

        assert_eq!(decode_token(Some(&token)), Some(cursor));
    }

    #[test]
    fn token_keeps_an_exhausted_side_done() {
        let cursor = server_cursor("t2");

        let token = encode_token(&cursor).unwrap();

        assert_eq!(decode_token(Some(&token)), Some(cursor));
    }

    #[test]
    fn token_is_none_when_both_sources_are_done() {
        assert_eq!(encode_token(&done()), None);
    }

    #[test]
    fn token_is_versioned_json() {
        let token = encode_token(&server_cursor("t3")).unwrap();

        assert_eq!(token, r#"{"v":1,"local":null,"server":"t3"}"#);
    }

    #[test]
    fn token_rejects_garbage_and_other_versions() {
        assert_eq!(decode_token(Some("not json")), None);
        assert_eq!(decode_token(Some("")), None);
        assert_eq!(
            decode_token(Some(r#"{"v":2,"local":null,"server":null}"#)),
            None
        );
        assert_eq!(decode_token(Some(r#"{"local":3,"server":null}"#)), None);
    }

    #[test]
    fn merge_hits_drops_server_duplicates_of_local_hits() {
        let local = vec![hit(ROOM, "$1", 10, HitSource::Local)];
        let server = vec![
            hit(ROOM, "$1", 20, HitSource::Server),
            hit(ROOM, "$2", 30, HitSource::Server),
        ];

        let hits = merge_hits(local, server);

        let got: Vec<(&str, HitSource)> = hits
            .iter()
            .map(|hit| (hit.event.as_str(), hit.source))
            .collect();
        assert_eq!(got, [("$2", HitSource::Server), ("$1", HitSource::Local)]);
    }

    #[test]
    fn merge_hits_keeps_one_server_hit_per_event() {
        let server = vec![
            hit(ROOM, "$1", 10, HitSource::Server),
            hit(ROOM, "$1", 20, HitSource::Server),
            hit(ROOM, "$2", 30, HitSource::Server),
        ];

        let hits = merge_hits(Vec::new(), server);

        let got: Vec<(&str, u64)> = hits
            .iter()
            .map(|hit| (hit.event.as_str(), hit.ts_ms))
            .collect();
        assert_eq!(got, [("$2", 30), ("$1", 20)]);
    }

    #[test]
    fn merge_hits_keeps_same_event_id_in_another_room() {
        let local = vec![hit(ROOM, "$1", 10, HitSource::Local)];
        let server = vec![hit("!other:example.org", "$1", 20, HitSource::Server)];

        assert_eq!(merge_hits(local, server).len(), 2);
    }

    #[test]
    fn merge_hits_orders_newest_first_across_sources() {
        let local = vec![
            hit(ROOM, "$a", 5, HitSource::Local),
            hit(ROOM, "$b", 15, HitSource::Local),
        ];
        let server = vec![
            hit(ROOM, "$c", 10, HitSource::Server),
            hit(ROOM, "$d", 20, HitSource::Server),
        ];

        let ts: Vec<u64> = merge_hits(local, server)
            .iter()
            .map(|hit| hit.ts_ms)
            .collect();

        assert_eq!(ts, [20, 15, 10, 5]);
    }

    #[test]
    fn combine_keeps_the_other_source_when_one_fails() {
        let local = Fetched::Failed(SearchError::IndexUnreadable("invalid MAC".into()));
        let server = Fetched::Page((
            vec![hit(ROOM, "$s", 7, HitSource::Server)],
            Pos::At("t".to_owned()),
        ));

        let (hits, cursor) = combine(local, server, Cursor::start()).unwrap();

        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].event, EventId::from("$s"));
        assert_eq!(cursor, server_cursor("t"));
    }

    #[test]
    fn combine_fails_with_the_first_kind_when_both_fail() {
        let local = Fetched::Failed(SearchError::InvalidQuery("(".into()));
        let server = Fetched::Failed(SearchError::UnknownRoom);

        let kind = combine(local, server, Cursor::start()).unwrap_err();

        assert_eq!(kind, SearchError::InvalidQuery("(".into()).kind());
    }

    #[test]
    fn combine_fails_when_the_only_running_source_fails() {
        let server: ServerOutcome = Fetched::Failed(SearchError::UnknownRoom);

        let kind = combine(Fetched::Skipped, server, server_cursor("t")).unwrap_err();

        assert_eq!(kind, ErrorKind::NotFound);
    }

    #[test]
    fn combine_is_empty_and_done_when_nothing_runs() {
        let (hits, cursor) = combine(Fetched::Skipped, Fetched::Skipped, done()).unwrap();

        assert!(hits.is_empty());
        assert_eq!(cursor, done());
    }

    #[test]
    fn combine_ends_paging_when_both_sources_are_exhausted() {
        let local: LocalOutcome = Fetched::Page((Vec::new(), Pos::Done));
        let server: ServerOutcome = Fetched::Page((Vec::new(), Pos::Done));

        let (_, cursor) = combine(local, server, Cursor::start()).unwrap();

        assert_eq!(encode_token(&cursor), None);
    }

    #[test]
    fn combine_keeps_paging_while_one_source_has_more() {
        let local: LocalOutcome =
            Fetched::Page((vec![hit(ROOM, "$l", 1, HitSource::Local)], Pos::Done));
        let server: ServerOutcome = Fetched::Page((Vec::new(), Pos::At("t".to_owned())));

        let (hits, cursor) = combine(local, server, Cursor::start()).unwrap();

        assert_eq!(hits.len(), 1);
        let token = encode_token(&cursor).unwrap();
        assert_eq!(decode_token(Some(&token)), Some(server_cursor("t")));
    }

    /// A context whose client is logged in against the mock server.
    async fn logged_in_ctx(
        server: &MatrixMockServer,
        dir: &Path,
    ) -> (CoreCtx, broadcast::Receiver<Event>) {
        let client = server.client_builder().build().await;
        let (tx, rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir), tx);
        ctx.set_client(Some(client));
        (ctx, rx)
    }

    /// Everything already sent on the receiver. The handler emits before it returns.
    fn sent(rx: &mut broadcast::Receiver<Event>) -> Vec<Event> {
        std::iter::from_fn(|| rx.try_recv().ok()).collect()
    }

    #[tokio::test]
    async fn invalid_token_answers_error_without_request() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), tx);
        let request = RequestId::next();

        search(
            request,
            "rust".to_owned(),
            SearchScope::AllRooms,
            Some("garbage".to_owned()),
            0,
            &ctx,
        )
        .await;

        assert_eq!(
            sent(&mut rx),
            vec![Event::Error {
                area: Area::Search,
                request: Some(request),
                kind: ErrorKind::Other("invalid page token".to_owned()),
            }]
        );
    }

    #[tokio::test]
    async fn blank_query_answers_empty_results_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), tx);
        let request = RequestId::next();

        search(
            request,
            "  ".to_owned(),
            SearchScope::AllRooms,
            None,
            0,
            &ctx,
        )
        .await;

        assert_eq!(
            sent(&mut rx),
            vec![Event::Search(SearchEvt::Results {
                request,
                hits: Vec::new(),
                next_page: None,
                filtered: None,
            })]
        );
    }

    #[tokio::test]
    async fn no_client_answers_auth_error() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), tx);
        let request = RequestId::next();

        search(
            request,
            "rust".to_owned(),
            SearchScope::AllRooms,
            None,
            0,
            &ctx,
        )
        .await;

        assert_eq!(
            sent(&mut rx),
            vec![Event::Error {
                area: Area::Search,
                request: Some(request),
                kind: ErrorKind::Auth,
            }]
        );
    }

    #[tokio::test]
    async fn server_page_then_next_page_follows_the_token() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = logged_in_ctx(&server, dir.path()).await;
        let text = |id: &str, ts: u64| {
            json!({
                "type": "m.room.message",
                "event_id": id,
                "room_id": ROOM,
                "sender": "@alice:example.org",
                "origin_server_ts": ts,
                "content": {"msgtype": "m.text", "body": "rust"}
            })
        };
        // The second page is asked with the token of the first; it is the last one.
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/search"))
            .and(query_param("next_batch", "n2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "search_categories": {"room_events": {
                    "results": [{"rank": 1.0, "result": text("$second", 50), "context": {}}]
                }}
            })))
            .expect(1)
            .mount(server.server())
            .await;
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/search"))
            .and(query_param_is_missing("next_batch"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "search_categories": {"room_events": {
                    "next_batch": "n2",
                    "results": [{"rank": 2.0, "result": text("$first", 100), "context": {}}]
                }}
            })))
            .expect(1)
            .mount(server.server())
            .await;
        let first = RequestId::next();
        search(
            first,
            "rust".to_owned(),
            SearchScope::AllRooms,
            None,
            0,
            &ctx,
        )
        .await;
        let Some(Event::Search(SearchEvt::Results {
            hits: first_hits,
            next_page: Some(token),
            ..
        })) = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Search(SearchEvt::Results { request, .. }) if *request == first)
        })
        .await
        else {
            panic!("no first page");
        };
        assert_eq!(first_hits.len(), 1);
        assert_eq!(first_hits[0].event, EventId::from("$first"));
        assert_eq!(first_hits[0].source, HitSource::Server);
        assert_eq!(
            decode_token(Some(&token)).map(|c| c.server),
            Some(Pos::At("n2".to_owned()))
        );

        let second = RequestId::next();
        search(
            second,
            "rust".to_owned(),
            SearchScope::AllRooms,
            Some(token),
            0,
            &ctx,
        )
        .await;
        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Search(SearchEvt::Results { request, .. }) if *request == second)
        })
        .await;

        assert_eq!(
            got,
            Some(Event::Search(SearchEvt::Results {
                request: second,
                hits: vec![SearchHit {
                    // The room is not in the client's local state: no name, no request.
                    sender_name: None,
                    body: "rust".to_owned(),
                    score: Some(1.0),
                    ..hit(ROOM, "$second", 50, HitSource::Server)
                }],
                next_page: None,
                filtered: None,
            }))
        );
    }
}
