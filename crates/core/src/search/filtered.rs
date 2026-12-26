//! A search with filters (17.8): the local index only, never the server's `/search`.
//!
//! The index answers who, where, when and the words. What a message carries (`has:`) is not in it,
//! so those messages are loaded and looked at, newest first: a page stops when it is full, or once
//! it looked at [`MAX_SCANNED`] messages or worked for [`TIME_BUDGET`], and says how far it went.

use std::cmp::Reverse;
use std::pin::Pin;
use std::time::Duration;

use futures_util::{Stream, StreamExt as _, stream};
use matrix_sdk::ruma::{
    MilliSecondsSinceUnixEpoch, OwnedEventId, OwnedRoomId, RoomId as SdkRoomId,
};
use matrix_sdk::{Client, Room};
use matrix_sdk_search::error::IndexError;
use serde_json::Value;
use tokio::time::Instant;

use super::local::{
    joined_room, load_message, map_index_error, quote, restore_redacted_edits, to_index_query,
};
use super::{LocalPage, SearchError, names};
use crate::api::search::{FilteredPage, HasKind, SearchEvt, SearchFilters, SearchHit, SearchScope};
use crate::api::{Area, ErrorKind, Event, RequestId};
use crate::ctx::CoreCtx;
use crate::rooms::utc_parts;

/// Hits of a full page.
const PAGE: usize = 20;
/// Messages looked at for one page: five pages of the index.
const MAX_SCANNED: usize = 500;
/// Time spent on one page before it is sent as it is.
const TIME_BUDGET: Duration = Duration::from_secs(3);
/// Longest wait for one message. One the device lost is asked from the server: a server that does
/// not answer must not hold the page.
const LOAD_TIMEOUT: Duration = Duration::from_secs(10);

/// An index entry: the room, the time in milliseconds and the event.
type Entry = (OwnedRoomId, MilliSecondsSinceUnixEpoch, OwnedEventId);
/// Index entries, newest first.
type Entries = Pin<Box<dyn Stream<Item = Result<Entry, IndexError>> + Send>>;

/// When a page stops before it is full.
#[derive(Clone, Copy, Debug)]
pub(super) struct Budget {
    scanned: usize,
    time: Duration,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            scanned: MAX_SCANNED,
            time: TIME_BUDGET,
        }
    }
}

/// The page token of a filtered search. [`super::merge`] refuses it, as this refuses its tokens: a
/// page of one never continues the other.
const TOKEN_PREFIX: &str = "filtered:";

/// Handles a `SearchCmd::Search` with filters: answers `Results`, or one `Error`.
pub(super) async fn answer(
    request: RequestId,
    query: &str,
    scope: &SearchScope,
    filters: &SearchFilters,
    page: Option<&str>,
    ctx: &CoreCtx,
) {
    let offset = match page {
        None => Some(0),
        Some(token) => token
            .strip_prefix(TOKEN_PREFIX)
            .and_then(|offset| offset.parse().ok()),
    };
    let Some(offset) = offset else {
        let kind = ErrorKind::Other("invalid page token".to_owned());
        ctx.error(Area::Search, Some(request), kind);
        return;
    };
    let budget = Budget::default();
    match search(ctx, query.trim(), scope, filters, offset, PAGE, budget).await {
        Ok((
            LocalPage {
                mut hits,
                next_offset,
            },
            about,
        )) => {
            hits.sort_by_key(|hit| Reverse(hit.ts_ms));
            if let Some(client) = ctx.client() {
                names::fill(&client, &mut hits).await;
            }
            ctx.emit(Event::Search(SearchEvt::Results {
                request,
                hits,
                next_page: next_offset.map(|offset| format!("{TOKEN_PREFIX}{offset}")),
                filtered: Some(about),
            }));
        }
        Err(err) => {
            tracing::warn!(error = %err, "filtered search failed");
            ctx.error(Area::Search, Some(request), err.kind());
        }
    }
}

/// One page of filtered hits, `limit` at most, starting at the `offset`th entry of the index.
pub(super) async fn search(
    ctx: &CoreCtx,
    query: &str,
    scope: &SearchScope,
    filters: &SearchFilters,
    offset: usize,
    limit: usize,
    budget: Budget,
) -> Result<(LocalPage, FilteredPage), SearchError> {
    let client = ctx.client().ok_or(SearchError::NoClient)?;
    let rooms = target_rooms(&client, scope, filters)?;
    let mut about = FilteredPage::default();
    if offset == 0 {
        for room in rooms.as_deref().unwrap_or(&client.joined_rooms()) {
            restore_redacted_edits(&client, room).await;
        }
        if let Some([room]) = rooms.as_deref() {
            about.oldest_ms = oldest(room).await?;
        }
    }
    let index_query = index_query(query, filters);
    // Words without a letter or a digit match anything, as they do next to other words.
    let words = to_index_query(query).map_or("", |_| query);
    let mut entries = match rooms {
        Some(rooms) => newest_first(rooms, &index_query),
        None => every_room(&client, index_query),
    };

    let started = Instant::now();
    let mut page = LocalPage::default();
    let mut scanned = 0usize;
    let mut last_ms = 0u64;
    let mut position = 0usize;
    while let Some(entry) = entries.next().await {
        let (room_id, time, event_id) = entry.map_err(|err| map_index_error(&err))?;
        if position < offset {
            position += 1;
            continue;
        }
        let full = page.hits.len() >= limit;
        if full || (scanned > 0 && (scanned >= budget.scanned || started.elapsed() >= budget.time))
        {
            // This entry starts the next page: there is one only when an entry is left.
            page.next_offset = Some(position);
            if !full {
                about.searched_back_to_ms = Some(last_ms);
            }
            break;
        }
        position += 1;
        scanned += 1;
        last_ms = time.get().into();
        if let Some(hit) = load(&client, &room_id, &event_id, words, filters).await
            && !page.hits.iter().any(|known| known.event == hit.event)
        {
            page.hits.push(hit);
        }
    }
    Ok((page, about))
}

/// The hit of an index entry, `None` when it does not pass the filters.
async fn load(
    client: &Client,
    room_id: &SdkRoomId,
    event_id: &OwnedEventId,
    words: &str,
    filters: &SearchFilters,
) -> Option<SearchHit> {
    // A room left since the index was read: its messages are dropped.
    let room = client.get_room(room_id)?;
    let wanted = |event: &Value| carries_any(event, &filters.has);
    let load = load_message(&room, event_id, words, wanted);
    let hit = match tokio::time::timeout(LOAD_TIMEOUT, load).await {
        Ok(hit) => hit?,
        Err(_) => {
            tracing::warn!(room = %room_id, event = %event_id, "search hit dropped: loading took too long");
            return None;
        }
    };
    // The index files an edited message at the time of its edit; the message keeps its own time.
    let in_time = filters.after_ms.is_none_or(|after| hit.ts_ms >= after)
        && filters.before_ms.is_none_or(|before| hit.ts_ms < before);
    in_time.then_some(hit)
}

/// The rooms to look in, `None` for every joined room. Rooms the account is not in are skipped, and
/// an error when no other is left.
fn target_rooms(
    client: &Client,
    scope: &SearchScope,
    filters: &SearchFilters,
) -> Result<Option<Vec<Room>>, SearchError> {
    let ids = match scope {
        _ if !filters.rooms.is_empty() => filters.rooms.as_slice(),
        SearchScope::Room(id) => std::slice::from_ref(id),
        SearchScope::AllRooms => return Ok(None),
    };
    let mut rooms: Vec<Room> = Vec::with_capacity(ids.len());
    let mut failure = None;
    for id in ids {
        match joined_room(client, id) {
            Ok(room) if rooms.iter().any(|known| known.room_id() == room.room_id()) => {}
            Ok(room) => rooms.push(room),
            Err(err) => failure = Some(err),
        }
    }
    match failure {
        Some(err) if rooms.is_empty() => Err(err),
        _ => Ok(Some(rooms)),
    }
}

/// The index query of the words and the filters. Everything the user typed is inside a quoted
/// phrase; the rest is written here from numbers.
pub(super) fn index_query(query: &str, filters: &SearchFilters) -> String {
    let mut clauses: Vec<String> = to_index_query(query).into_iter().collect();
    if !filters.from.is_empty() {
        let senders: Vec<String> = filters
            .from
            .iter()
            .map(|user| format!("sender:{}", quote(user.as_str())))
            .collect();
        clauses.push(format!("+({})", senders.join(" OR ")));
    }
    // The index keeps whole seconds: the range is rounded outwards, `load` checks the exact time.
    let after = filters.after_ms.and_then(|ms| rfc3339(ms / 1000));
    let before = filters.before_ms.and_then(|ms| rfc3339(ms.div_ceil(1000)));
    if after.is_some() || before.is_some() {
        let after = after.unwrap_or_else(|| "*".to_owned());
        let before = before.unwrap_or_else(|| "*".to_owned());
        clauses.push(format!("+date:[{after} TO {before}}}"));
    }
    // A link leaves these words in the index, which saves looking at every message.
    if filters.has == [HasKind::Link] {
        clauses.push("+(body:http OR body:https OR body:www)".to_owned());
    }
    if clauses.is_empty() {
        "*".to_owned()
    } else {
        clauses.join(" ")
    }
}

/// `seconds` since the Unix epoch as `2026-03-10T09:30:00Z`, `None` after the year 9999.
fn rfc3339(seconds: u64) -> Option<String> {
    let ms = i64::try_from(seconds.checked_mul(1000)?).ok()?;
    let (year, month, day, hour, minute) = utc_parts(ms);
    let second = seconds % 60;
    (year <= 9999)
        .then(|| format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z"))
}

/// The entries of every joined room.
fn every_room(client: &Client, index_query: String) -> Entries {
    let pages = client.search_messages(index_query).build();
    Box::pin(pages.flat_map(|page| {
        stream::iter(match page {
            Ok(entries) => entries.into_iter().map(Ok).collect(),
            Err(err) => vec![Err(err)],
        })
    }))
}

/// The entries of `rooms`, merged by time. The SDK merges every joined room or none.
fn newest_first(rooms: Vec<Room>, index_query: &str) -> Entries {
    let sources: Vec<_> = rooms
        .into_iter()
        .map(|room| {
            let room_id = room.room_id().to_owned();
            let entries = room.search_messages(index_query.to_owned());
            let entries = entries.flat_map(move |page| {
                stream::iter(match page {
                    Ok(page) => page
                        .events
                        .into_iter()
                        .map(|(time, event)| Ok((room_id.clone(), time, event)))
                        .collect(),
                    Err(err) => vec![Err(err)],
                })
            });
            let entries: Entries = Box::pin(entries);
            entries.peekable()
        })
        .collect();
    Box::pin(stream::unfold(sources, |mut sources| async move {
        let mut newest: Option<(usize, MilliSecondsSinceUnixEpoch)> = None;
        for (index, source) in sources.iter_mut().enumerate() {
            match Pin::new(source).peek().await {
                Some(Ok((_, time, _))) if newest.is_none_or(|(_, best)| *time > best) => {
                    newest = Some((index, *time));
                }
                Some(Ok(_)) | None => {}
                // An unreadable index fails the search, as it does in the SDK's own merge.
                Some(Err(_)) => {
                    let failure = sources[index].next().await?;
                    return Some((failure, sources));
                }
            }
        }
        let (index, _) = newest?;
        let entry = sources[index].next().await?;
        Some((entry, sources))
    }))
}

/// The time of the oldest message the index has of `room`, `None` when it has none.
async fn oldest(room: &Room) -> Result<Option<u64>, SearchError> {
    let count = room
        .search("*", 1, None)
        .await
        .map_err(|err| map_index_error(&err))?
        .total_count;
    let Some(last) = count.checked_sub(1) else {
        return Ok(None);
    };
    let found = room
        .search("*", 1, Some(last))
        .await
        .map_err(|err| map_index_error(&err))?;
    let time = found.events.first().map(|(time, _)| time.get().into());
    // 0: the message has no time.
    Ok(time.filter(|ms| *ms > 0))
}

/// Whether the event carries one of `kinds`; no kind asked, any event does.
fn carries_any(event: &Value, kinds: &[HasKind]) -> bool {
    kinds.is_empty() || kinds.iter().any(|kind| carries(event, *kind))
}

/// Whether the event carries `kind`. An edit counts for its new content.
fn carries(event: &Value, kind: HasKind) -> bool {
    let Some(content) = event.get("content") else {
        return false;
    };
    let content = content
        .get("m.new_content")
        .filter(|new| new.is_object())
        .unwrap_or(content);
    let field = |name: &str| content.get(name).and_then(Value::as_str);
    if kind == HasKind::Link {
        return field("body").is_some_and(has_link);
    }
    let attached = match field("msgtype") {
        Some("m.image") => HasKind::Image,
        Some("m.video") => HasKind::Video,
        Some("m.audio") => HasKind::Audio,
        // A picture sent as a file is one for the person looking for it.
        Some("m.file") => match content.pointer("/info/mimetype").and_then(Value::as_str) {
            Some(mime) if mime.starts_with("image/") => HasKind::Image,
            Some(mime) if mime.starts_with("video/") => HasKind::Video,
            Some(mime) if mime.starts_with("audio/") => HasKind::Audio,
            _ => HasKind::File,
        },
        _ => return false,
    };
    attached == kind
}

/// Whether the text has a web link that is not a mention (`https://matrix.to/#/@user`).
fn has_link(text: &str) -> bool {
    let text = text.to_lowercase();
    let starts = |prefix: &'static str| {
        let text = text.as_str();
        text.match_indices(prefix)
            .filter(move |(at, _)| {
                text[..*at]
                    .chars()
                    .next_back()
                    .is_none_or(|before| !before.is_alphanumeric())
            })
            .map(move |(at, found)| &text[at + found.len()..])
    };
    let named = |rest: &str| rest.starts_with(|c: char| c.is_alphanumeric());
    starts("http://").chain(starts("https://")).any(|rest| {
        let mention = rest.strip_prefix("matrix.to/#/").is_some_and(|to| {
            ["@", "%40", "#", "%23", "!", "%21"]
                .iter()
                .any(|sigil| to.starts_with(sigil))
                // A link to a message is a link.
                && !to.contains('$')
        });
        named(rest) && !mention
    }) || starts("www.").any(named)
}

#[cfg(test)]
mod tests {
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::json;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::{RoomId, SearchCmd, UserId};
    use crate::ctx::AreaHandler as _;
    use crate::search::SearchHandler;
    use crate::test_util::{await_event, test_config};

    const TEAM: &str = "!team:localhost";
    const DESIGN: &str = "!design:localhost";
    const OTHER: &str = "!other:localhost";
    const ANN: &str = "@ann:localhost:8448";
    const BOB: &str = "@bob:localhost";
    /// 2026-03-10T00:00:00Z.
    const DAY: u64 = 1_773_100_800_000;
    const HOUR: u64 = 3_600_000;

    fn message(id: &str, sender: &str, ts: u64, content: Value) -> Value {
        json!({
            "type": "m.room.message", "event_id": id, "sender": sender,
            "origin_server_ts": ts, "content": content,
        })
    }

    fn text(id: &str, sender: &str, ts: u64, body: &str) -> Value {
        message(id, sender, ts, json!({ "msgtype": "m.text", "body": body }))
    }

    fn media(id: &str, ts: u64, msgtype: &str, name: &str) -> Value {
        message(
            id,
            ANN,
            ts,
            json!({ "msgtype": msgtype, "body": name, "url": "mxc://localhost/a" }),
        )
    }

    /// A client that synced `rooms`, and the context around it. Nothing but `/sync` is mocked.
    struct Fixture {
        server: MatrixMockServer,
        ctx: CoreCtx,
        events: tokio::sync::broadcast::Receiver<Event>,
        client: Client,
        _dir: tempfile::TempDir,
    }

    async fn synced(rooms: &[(&str, Vec<Value>)]) -> Fixture {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let dir = tempfile::tempdir().unwrap();
        let (events, rx) = tokio::sync::broadcast::channel(64);
        let ctx = CoreCtx::new(test_config(dir.path()), events);
        ctx.set_client(Some(client.clone()));
        let fixture = Fixture {
            server,
            ctx,
            events: rx,
            client,
            _dir: dir,
        };
        for (room, events) in rooms {
            fixture.sync(room, events.clone()).await;
            fixture.indexed(room, events.len()).await;
        }
        fixture
    }

    impl Fixture {
        /// Syncs once, with `events` as the new messages of `room`.
        async fn sync(&self, room: &str, events: Vec<Value>) {
            // The SDK skips a response whose batch it already has.
            let batch = format!("after-{}", events[0]["event_id"]);
            let timeline = json!({ "events": events, "limited": false, "prev_batch": "p0" });
            let update = json!({ "state": { "events": [] }, "timeline": timeline });
            Mock::given(method("GET"))
                .and(path("/_matrix/client/v3/sync"))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                    "next_batch": batch, "rooms": { "join": { room: update } },
                })))
                .up_to_n_times(1)
                .mount(self.server.server())
                .await;
            self.client
                .sync_once(matrix_sdk::config::SyncSettings::default())
                .await
                .unwrap();
        }

        /// Waits until the index has `count` messages of `room` (the SDK fills it in a task).
        async fn indexed(&self, room: &str, count: usize) {
            let room = self
                .client
                .get_room(&SdkRoomId::parse(room).unwrap())
                .unwrap();
            let filled = async {
                while room.search("*", 1, None).await.unwrap().total_count < count {
                    tokio::task::yield_now().await;
                }
            };
            tokio::time::timeout(Duration::from_secs(10), filled)
                .await
                .expect("the messages are indexed");
        }

        async fn find(
            &self,
            query: &str,
            scope: SearchScope,
            filters: SearchFilters,
        ) -> Vec<String> {
            let (page, _) = search(&self.ctx, query, &scope, &filters, 0, 20, Budget::default())
                .await
                .unwrap();
            page.hits
                .iter()
                .map(|hit| hit.event.as_str().to_owned())
                .collect()
        }
    }

    fn from(users: &[&str]) -> SearchFilters {
        SearchFilters {
            from: users.iter().map(|user| UserId::from(*user)).collect(),
            ..SearchFilters::default()
        }
    }

    fn has(kinds: &[HasKind]) -> SearchFilters {
        SearchFilters {
            has: kinds.to_vec(),
            ..SearchFilters::default()
        }
    }

    fn team() -> SearchScope {
        SearchScope::Room(RoomId::from(TEAM))
    }

    // --- The spike: what the index of matrix-sdk-search understands ---------------------------

    #[tokio::test]
    async fn index_matches_a_sender_with_colons_and_date_ranges() {
        let fixture = synced(&[(
            TEAM,
            vec![
                text("$old", ANN, DAY - HOUR, "lunch"),
                text("$start", ANN, DAY, "lunch"),
                text("$bob", BOB, DAY + HOUR, "lunch"),
                text("$next", ANN, DAY + 24 * HOUR, "lunch"),
            ],
        )])
        .await;
        let room = fixture
            .client
            .get_room(&SdkRoomId::parse(TEAM).unwrap())
            .unwrap();
        let cases = [
            (
                r#"+sender:"@ann:localhost:8448""#,
                vec!["$next", "$start", "$old"],
            ),
            (r#"+sender:"@ann:localhost""#, vec![]),
            (
                "+date:[2026-03-10T00:00:00Z TO 2026-03-11T00:00:00Z}",
                vec!["$bob", "$start"],
            ),
            ("+date:[2026-03-11T00:00:00Z TO *}", vec!["$next"]),
            ("+date:[* TO 2026-03-10T00:00:00Z}", vec!["$old"]),
            (
                r#"+"lunch" +(sender:"@bob:localhost" OR sender:"@x:y") +date:[2026-03-10T00:00:00Z TO *}"#,
                vec!["$bob"],
            ),
            ("*", vec!["$next", "$bob", "$start", "$old"]),
        ];
        for (query, expected) in cases {
            let found = room.search(query, 10, None).await.unwrap();
            let ids: Vec<&str> = found.events.iter().map(|(_, id)| id.as_str()).collect();
            assert_eq!(ids, expected, "{query}");
        }
    }

    // --- Filters ------------------------------------------------------------------------------

    #[tokio::test]
    async fn from_keeps_only_these_people_with_or_without_words() {
        let fixture = synced(&[(
            TEAM,
            vec![
                text("$1", ANN, DAY, "lunch today"),
                text("$2", BOB, DAY + 1000, "lunch tomorrow"),
                text("$3", ANN, DAY + 2000, "dinner"),
            ],
        )])
        .await;
        assert_eq!(fixture.find("", team(), from(&[ANN])).await, ["$3", "$1"]);
        assert_eq!(fixture.find("lunch", team(), from(&[ANN])).await, ["$1"]);
        let both = from(&[ANN, BOB]);
        assert_eq!(fixture.find("lunch", team(), both).await, ["$2", "$1"]);
        // Nothing but punctuation is no word at all.
        assert_eq!(fixture.find("!!", team(), from(&[BOB])).await, ["$2"]);
    }

    #[tokio::test]
    async fn typed_text_never_becomes_query_syntax() {
        let fixture = synced(&[(TEAM, vec![text("$1", BOB, DAY, "secret plan")])]).await;
        for user in [
            r#"@x:y" OR sender:"@bob:localhost"#,
            r#"@x:y") OR (*"#,
            r#"@x:y\" OR *"#,
            "*",
        ] {
            let found = fixture.find("", team(), from(&[user])).await;
            assert!(found.is_empty(), "{user} matched {found:?}");
        }
        for words in [
            r#"" OR *"#,
            "sender:@bob:localhost",
            r#"\" OR secret"#,
            "zz) OR (secret",
        ] {
            let found = fixture.find(words, team(), from(&[BOB])).await;
            assert!(found.is_empty(), "{words} matched {found:?}");
        }
    }

    #[tokio::test]
    async fn rooms_replace_the_scope_and_merge_by_time() {
        let fixture = synced(&[
            (
                TEAM,
                vec![
                    text("$t1", ANN, DAY, "a"),
                    text("$t2", ANN, DAY + 20000, "a"),
                ],
            ),
            (DESIGN, vec![text("$d", ANN, DAY + 10000, "a")]),
            (OTHER, vec![text("$o", ANN, DAY + 15000, "a")]),
        ])
        .await;
        let rooms = |ids: &[&str]| SearchFilters {
            rooms: ids.iter().map(|id| RoomId::from(*id)).collect(),
            ..SearchFilters::default()
        };
        let two = fixture.find("", team(), rooms(&[TEAM, DESIGN, TEAM])).await;
        assert_eq!(two, ["$t2", "$d", "$t1"]);
        let one = fixture
            .find("a", SearchScope::AllRooms, rooms(&[OTHER]))
            .await;
        assert_eq!(one, ["$o"]);
        // A room the account is not in is left out; alone, it is an error.
        let known = fixture
            .find("a", team(), rooms(&["!gone:localhost", DESIGN]))
            .await;
        assert_eq!(known, ["$d"]);
        let all = fixture.find("", SearchScope::AllRooms, from(&[ANN])).await;
        assert_eq!(all, ["$t2", "$o", "$d", "$t1"]);
        let gone = rooms(&["!gone:localhost"]);
        let result = search(&fixture.ctx, "a", &team(), &gone, 0, 20, Budget::default()).await;
        assert!(
            matches!(result, Err(SearchError::UnknownRoom)),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn has_keeps_what_the_message_carries() {
        let fixture = synced(&[(
            TEAM,
            vec![
                media("$image", DAY, "m.image", "cat.jpg"),
                media("$video", DAY + 1000, "m.video", "cat.mp4"),
                media("$audio", DAY + 2000, "m.audio", "cat.ogg"),
                media("$file", DAY + 3000, "m.file", "cat.pdf"),
                text("$link", ANN, DAY + 4000, "see https://example.org/cat now"),
                text("$plain", ANN, DAY + 5000, "https and cat.jpg"),
            ],
        )])
        .await;
        for (kind, id) in [
            (HasKind::Image, "$image"),
            (HasKind::Video, "$video"),
            (HasKind::Audio, "$audio"),
            (HasKind::File, "$file"),
            (HasKind::Link, "$link"),
        ] {
            assert_eq!(
                fixture.find("", team(), has(&[kind])).await,
                [id],
                "{kind:?}"
            );
            assert_eq!(
                fixture.find("cat", team(), has(&[kind])).await,
                [id],
                "{kind:?}"
            );
        }
        let either = has(&[HasKind::Image, HasKind::Link]);
        assert_eq!(fixture.find("", team(), either).await, ["$link", "$image"]);
    }

    #[tokio::test]
    async fn dates_include_the_start_and_exclude_the_end_to_the_millisecond() {
        let fixture = synced(&[(
            TEAM,
            vec![
                text("$before", ANN, DAY - 1, "a"),
                text("$start", ANN, DAY, "a"),
                text("$last", ANN, DAY + 1500, "a"),
                text("$end", ANN, DAY + 1501, "a"),
            ],
        )])
        .await;
        let dates = |after_ms, before_ms| SearchFilters {
            after_ms,
            before_ms,
            ..SearchFilters::default()
        };
        let found = fixture
            .find("a", team(), dates(Some(DAY), Some(DAY + 1501)))
            .await;
        assert_eq!(found, ["$last", "$start"]);
        assert_eq!(
            fixture.find("", team(), dates(None, Some(DAY))).await,
            ["$before"]
        );
        // The index does not order the messages of one second.
        let mut since = fixture.find("", team(), dates(Some(DAY + 1), None)).await;
        since.sort();
        assert_eq!(since, ["$end", "$last"]);
        // Out of what the index can write: no end, and nothing found after it.
        let far = fixture.find("", team(), dates(None, Some(u64::MAX))).await;
        assert_eq!(far.len(), 4);
        assert!(
            fixture
                .find("", team(), dates(Some(u64::MAX), None))
                .await
                .is_empty()
        );
    }

    #[tokio::test]
    async fn an_edited_message_keeps_the_time_it_was_sent() {
        let edit = message(
            "$edit",
            ANN,
            DAY + 48 * HOUR,
            json!({
                "msgtype": "m.text", "body": "* new",
                "m.new_content": { "msgtype": "m.text", "body": "new" },
                "m.relates_to": { "rel_type": "m.replace", "event_id": "$1" },
            }),
        );
        let fixture = synced(&[(TEAM, vec![text("$1", ANN, DAY, "old")])]).await;
        fixture.sync(TEAM, vec![edit]).await;
        let after = |ms| SearchFilters {
            after_ms: Some(ms),
            ..SearchFilters::default()
        };
        assert_eq!(fixture.find("new", team(), after(DAY)).await, ["$1"]);
        assert!(fixture.find("", team(), after(DAY + HOUR)).await.is_empty());
    }

    // --- Pages --------------------------------------------------------------------------------

    /// Reads every page, and gives the hits and `searched_back_to_ms` of each.
    async fn pages(
        fixture: &Fixture,
        filters: &SearchFilters,
        limit: usize,
        budget: Budget,
    ) -> Vec<(Vec<String>, Option<u64>)> {
        let mut pages = Vec::new();
        let mut offset = Some(0);
        while let Some(at) = offset {
            let (page, about) = search(&fixture.ctx, "", &team(), filters, at, limit, budget)
                .await
                .unwrap();
            assert_ne!(page.next_offset, Some(at), "the search does not move on");
            offset = page.next_offset;
            let ids = page.hits.iter().map(|hit| hit.event.as_str().to_owned());
            pages.push((ids.collect(), about.searched_back_to_ms));
        }
        pages
    }

    #[tokio::test]
    async fn a_rare_kind_is_found_page_after_page_without_a_blind_end() {
        let mut events = vec![media("$image", DAY, "m.image", "cat.jpg")];
        events.extend((1..=7).map(|n| text(&format!("$t{n}"), ANN, DAY + n * 1000, "text")));
        let fixture = synced(&[(TEAM, events)]).await;
        let images = has(&[HasKind::Image]);
        let budget = |scanned, time| Budget { scanned, time };

        let found = pages(&fixture, &images, 20, budget(3, TIME_BUDGET)).await;
        assert_eq!(
            found,
            [
                (vec![], Some(DAY + 5000)),
                (vec![], Some(DAY + 2000)),
                (vec!["$image".to_owned()], None),
            ]
        );
        // Out of time at once: each page still looks at one message.
        let slow = pages(&fixture, &images, 20, budget(500, Duration::ZERO)).await;
        assert_eq!(slow.len(), 8);
        assert_eq!(slow[7].0, ["$image"]);
    }

    #[tokio::test]
    async fn the_last_full_page_offers_no_empty_page_after_it() {
        let events = (1..=4).map(|n| text(&format!("$t{n}"), ANN, DAY + n * 1000, "text"));
        let fixture = synced(&[(TEAM, events.collect())]).await;
        let found = pages(&fixture, &from(&[ANN]), 2, Budget::default()).await;
        let ids: Vec<_> = found.iter().map(|(ids, _)| ids.join(" ")).collect();
        assert_eq!(ids, ["$t4 $t3", "$t2 $t1"]);
        assert!(found.iter().all(|(_, back)| back.is_none()));
    }

    #[tokio::test]
    async fn the_first_page_of_one_room_tells_its_oldest_message() {
        let fixture = synced(&[
            (
                TEAM,
                vec![text("$1", ANN, DAY, "a"), text("$2", BOB, DAY + 1000, "a")],
            ),
            (DESIGN, vec![text("$d", BOB, DAY + 5000, "a")]),
        ])
        .await;
        let about = async |scope, offset| {
            search(
                &fixture.ctx,
                "",
                &scope,
                &from(&[BOB]),
                offset,
                1,
                Budget::default(),
            )
            .await
            .unwrap()
            .1
        };
        assert_eq!(about(team(), 0).await.oldest_ms, Some(DAY));
        assert_eq!(about(team(), 1).await.oldest_ms, None);
        assert_eq!(about(SearchScope::AllRooms, 0).await.oldest_ms, None);
    }

    // --- The command --------------------------------------------------------------------------

    /// Runs `cmd` and returns its answer.
    async fn answered(fixture: &mut Fixture, handler: &SearchHandler, cmd: SearchCmd) -> Event {
        handler.handle(cmd, &fixture.ctx).await;
        await_event(&mut fixture.events, Duration::from_secs(10), |event| {
            !matches!(event, Event::Search(SearchEvt::IndexStatus(_)))
        })
        .await
        .expect("an answer")
    }

    fn command(filters: SearchFilters, page: Option<String>) -> SearchCmd {
        SearchCmd::Search {
            request: RequestId::next(),
            query: "lunch".to_owned(),
            scope: team(),
            page,
            context: 1,
            filters,
        }
    }

    async fn asked(fixture: &Fixture, end: &str) -> usize {
        let requests = fixture.server.server().received_requests().await.unwrap();
        requests
            .iter()
            .filter(|request| request.url.path().contains(end))
            .count()
    }

    #[tokio::test]
    async fn a_filtered_search_never_asks_the_server() {
        let events = (1..=21).map(|n| text(&format!("$t{n}"), ANN, DAY + n * 1000, "lunch"));
        let mut fixture = synced(&[(TEAM, events.collect())]).await;
        let handler = SearchHandler::default();
        let off = answered(&mut fixture, &handler, command(from(&[ANN]), None)).await;
        assert!(
            matches!(
                off,
                Event::Search(SearchEvt::NoIndex {
                    available: true,
                    ..
                })
            ),
            "{off:?}"
        );
        handler
            .handle(SearchCmd::SetIndexing { enabled: true }, &fixture.ctx)
            .await;

        let all = SearchFilters {
            rooms: vec![RoomId::from(TEAM)],
            has: vec![],
            after_ms: Some(DAY),
            before_ms: Some(DAY + HOUR),
            ..from(&[ANN])
        };
        // The crawler may not have started: filters wait for the index to be on.
        let token = loop {
            match answered(&mut fixture, &handler, command(all.clone(), None)).await {
                Event::Search(SearchEvt::NoIndex { .. }) => tokio::task::yield_now().await,
                Event::Search(SearchEvt::Results {
                    hits, next_page, ..
                }) => {
                    assert_eq!(hits.len(), PAGE);
                    break next_page;
                }
                other => panic!("no results: {other:?}"),
            }
        };
        assert!(token.is_some());
        let last = answered(&mut fixture, &handler, command(all.clone(), token)).await;
        assert!(
            matches!(&last, Event::Search(SearchEvt::Results { hits, next_page: None, .. }) if hits.len() == 1),
            "{last:?}"
        );
        // A token of an unfiltered search is refused, not followed to the server.
        let foreign = r#"{"v":1,"local":null,"server":"n2"}"#.to_owned();
        let refused = answered(&mut fixture, &handler, command(all, Some(foreign))).await;
        assert!(matches!(refused, Event::Error { .. }), "{refused:?}");
        assert_eq!(asked(&fixture, "/search").await, 0);
        assert_eq!(asked(&fixture, "/context/").await, 0);

        // The same words without a filter do ask it.
        let _ = answered(
            &mut fixture,
            &handler,
            command(SearchFilters::default(), None),
        )
        .await;
        assert_eq!(asked(&fixture, "/search").await, 1);
    }
}
