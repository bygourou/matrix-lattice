# matrix-sdk 0.19.1 (`experimental-search`) — used by W4

**Contents** (line ranges in this file):
- 10-16 intro  ·  17-28 Facts to know first
- 30-40 1. Creating the index (path, password)  ·  42-53 2. How events get indexed (automatic)
- 55-63 3. How to query  ·  65-271 4. Symbols
- 273-286 Gaps vs seshat (W4.11a must check before coding)  ·  288-302 Pitfalls
- 304-320 Answers to the gaps (explored 2026-11-05, from source, not run)

Context: W4 tasks 4.11a (store & crawler), 4.11b (query & manage), 4.12 (server-side search).
Decision D21: the local encrypted index is matrix-sdk's `experimental-search` (crate `matrix-sdk-search`),
enabled by core feature `search-index`. Not seshat.

Root `R=/home/guerin/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f`; paths below are relative to `$R`.
Read on 2026-11-04. Never guess a signature: copy it from here, or re-read the file.

## Facts to know first

- Core `search-index` = `matrix-sdk/experimental-search` (`crates/core/Cargo.toml`). It also enables the optional
  `matrix-sdk-search` dependency, so core names `matrix_sdk_search::{IndexError, RoomIndex, …}`.
- `ruma` IS reachable: `matrix_sdk_common` has `pub use ruma;` and `matrix_sdk` glob-re-exports
  it (`pub use matrix_sdk_common::*;`), so the server search request is
  `matrix_sdk::ruma::api::client::search::search_events::v3::Request` (no new dependency).
  `matrix_sdk_search` is not re-exported by matrix-sdk; core declares it as an
  optional dependency under `search-index` (added in W0.8).
- `SearchService` needs `matrix-sdk-ui/experimental-search`: core's `search-index` feature enables
  it too (fixed in W0.8).
- `matrix_sdk::search_index`, `message_search` and `Client::search_index` are all `cfg(feature = "experimental-search")`.

## 1. Creating the index (path, password)

- `ClientBuilder::search_index_store(kind)` sets the location. Default is `InMemory`
  (`matrix-sdk-0.19.1/src/client/builder/mod.rs:186`): without the call, nothing persists.
- Layout: one directory per room, `<base path>/<room_id>` (`matrix-sdk-search-0.19.1/src/index/builder.rs`).
  Missing directories are created on first use.
- Encrypted: `EncryptedMmapDirectory::open_or_create(path, password, PBKDF_COUNT)`, `PBKDF_COUNT = 10_000` in
  non-test builds (`matrix-sdk-search-0.19.1/src/encrypted/encrypted_dir.rs:83`). Key file holds a random salt
  and a version byte.
- One password per store, shared by all rooms. The SDK takes a `String`; the app reads the keyring and passes it in.
- Unknown: changing the password, and the error on a wrong password at reopen (check `encrypted_dir.rs`, `open_or_create`).

## 2. How events get indexed (automatic)

1. Call `client.event_cache().subscribe()` once after building the client. It starts the sync subscription and the
   `search_indexing_task` (`matrix-sdk-0.19.1/src/event_cache/mod.rs:303`, spawn at `:357-366`).
2. The task listens to linked-chunk updates per room (`event_cache/tasks.rs:491`) and calls
   `bulk_handle_timeline_event` with the room event cache and the room's redaction rules.
- Only events that pass through the event cache are indexed: live sync events and events loaded by event-cache
  back-pagination. Old messages that never enter the event cache are not indexed.
- Indexed (`matrix-sdk-0.19.1/src/search_index/mod.rs:462`, `parse_timeline_event`): `m.room.message` text, emote,
  notice, server notice, location (`body`), image/video/audio/file (`filename` plus `caption`); stickers; poll starts.
  Skipped: UTD events (`is_utd()`), state events.
- Edits index the latest valid replacement under the original id. Redactions remove the document, or restore the previous edit.

## 3. How to query

- One room: `Room::search` (one page, offset-based) or `Room::search_messages` (stream of pages of 100).
  Result: `Vec<(f32, OwnedEventId)>`, sorted by descending score.
- All joined rooms: `Client::search_messages(query)` returns a `GlobalSearchBuilder`; narrow with
  `only_dm_rooms` / `no_dms`; results `(OwnedRoomId, f32, OwnedEventId)`, merged by score
  (`matrix-sdk-0.19.1/src/message_search.rs`). `build_events` loads full `TimelineEvent`s (store, then network).
- Query syntax is tantivy's, over the default field `body` (`matrix-sdk-search-0.19.1/src/schema.rs:62`).
  Other fields: `event_id`, `original_event_id`, `date`, `sender` (`schema.rs:52-60`). Bad syntax returns `IndexError`.

## 4. Symbols

Local index (matrix-sdk 0.19.1):

```rust
// client/mod.rs:3726 (cfg experimental-search)
pub fn search_index(&self) -> &SearchIndex
// Client handle to the index; lock() it to search or index.
```

```rust
// client/builder/mod.rs:622 (cfg experimental-search)
pub fn search_index_store(mut self, kind: SearchIndexStoreKind) -> Self
// Sets the store location and password; call before build().
```

```rust
// search_index/mod.rs:54
pub enum SearchIndexStoreKind {
    UnencryptedDirectory(PathBuf),
    EncryptedDirectory(PathBuf, Password), // Password = String
    InMemory,
}
// Use EncryptedDirectory(dir, password) for D21. InMemory is the default.
```

```rust
// search_index/mod.rs:65
pub struct SearchIndex { /* private: Arc<Mutex<HashMap<OwnedRoomId, RoomIndex>>> + kind */ }
// Holds open room indexes; one lock for all rooms.
```

```rust
// search_index/mod.rs:83
pub async fn lock(&self) -> SearchIndexGuard<'_>
// Locks the whole index. Searching and indexing both go through it.
```

```rust
// search_index/mod.rs:184
pub async fn handle_timeline_event(&mut self, event: TimelineEvent, room_cache: &RoomEventCache, room_id: &RoomId, redaction_rules: &RedactionRules) -> Result<(), IndexError>
// Applies one event to the index. Normally unneeded: the event cache task does it.
```

```rust
// search_index/mod.rs:202
pub async fn bulk_handle_timeline_event<T>(&mut self, events: T, room_cache: &RoomEventCache, room_id: &RoomId, redaction_rules: &RedactionRules) -> Result<(), IndexError> where T: Iterator<Item = TimelineEvent>
// Batch version of the above. Normally unneeded.
```

```rust
// event_cache/mod.rs:303 (on EventCache, returned by client.event_cache())
pub fn subscribe(&self) -> Result<()>
// Starts sync subscription and search indexing. Idempotent and cheap.
```

```rust
// client/mod.rs:3624
pub fn event_cache(&self) -> &EventCache
// Returns the client's event cache; call subscribe() on it.
```

```rust
// message_search.rs:122 (impl Room, cfg experimental-search)
pub async fn search(&self, query: &str, max_number_of_results: usize, pagination_offset: Option<usize>) -> Result<Vec<(f32, OwnedEventId)>, IndexError>
// One page of scored event ids for this room. Locks the index.
```

```rust
// message_search.rs:149 (impl Room)
pub fn search_messages(&self, query: String) -> impl Stream<Item = Result<Vec<(f32, OwnedEventId)>, IndexError>> + use<>
// Pages of 100 results until an empty page.
```

```rust
// message_search.rs:173 (impl Room)
pub fn search_messages_events(&self, query: String) -> impl Stream<Item = Result<Vec<TimelineEvent>, SearchError>> + use<>
// Like search_messages, loading each event (store, then network).
```

```rust
// message_search.rs:136
pub enum SearchError {
    IndexError(IndexError),        // #[error(transparent)]
    EventLoadError(crate::Error),  // #[error(transparent)]
}
// Error of the event-loading helpers.
```

```rust
// message_search.rs:345 (impl Client)
pub fn search_messages(&self, query: String) -> GlobalSearchBuilder
// Cross-room search over joined rooms.
```

```rust
// message_search.rs:214 (impl GlobalSearchBuilder)
pub async fn only_dm_rooms(mut self) -> Result<Self, crate::Error>
// message_search.rs:226
pub async fn no_dms(mut self) -> Result<Self, crate::Error>
// Narrow the room set to DMs, or to non-DM rooms.
```

```rust
// message_search.rs:240 (impl GlobalSearchBuilder)
pub fn build(self) -> impl Stream<Item = Result<Vec<(OwnedRoomId, f32, OwnedEventId)>, IndexError>>
// Score-merged pages across rooms.
```

```rust
// message_search.rs:304 (impl GlobalSearchBuilder)
pub fn build_events(self) -> impl Stream<Item = Result<Vec<(OwnedRoomId, TimelineEvent)>, SearchError>>
// Same with full events. Skips rooms that get_room no longer finds.
```

Index internals (`matrix-sdk-search-0.19.1`; core names them as `matrix_sdk_search::…` with feature `search-index`):

```rust
// src/index/mod.rs:221
pub fn search(&self, query: &str, max_number_of_results: usize, pagination_offset: Option<usize>) -> Result<Vec<(f32, OwnedEventId)>, IndexError>
// Low-level search on a RoomIndex; reached through Room::search.
```

```rust
// src/index/mod.rs:388
pub fn execute(&mut self, operation: RoomIndexOperation) -> Result<(), IndexError>
// src/index/mod.rs:404
pub fn bulk_execute(&mut self, operations: Vec<RoomIndexOperation>) -> Result<(), IndexError>
// Write path. Both commit by themselves. There is no add_event.
```

```rust
// src/index/mod.rs:107: pub enum RoomIndexOperation { Add(IndexableEvent), Remove(OwnedEventId), Edit(OwnedEventId, IndexableEvent), Noop }
// Built by the SDK from timeline events; passed to execute / bulk_execute.
```

```rust
// src/index/builder.rs:22 (builder.rs:56 .encrypted(password) / :105 .build() on the returned builder)
pub fn new_on_disk<R: Into<OwnedRoomId>>(path: PathBuf, room_id: R) -> PhysicalRoomIndexBuilder
// Standalone encrypted room index (IndexableEvent::new at index/mod.rs:81 is internal). Not needed: use the client builder.
```

```rust
// src/index/mod.rs:204 — PRIVATE: fn commit_and_reload(&mut self, writer: &mut SearchIndexWriter) -> Result<OpStamp, IndexError>
// NOT FOUND: RoomIndex::add_event (there is no such function).
```

Server-side search (`ruma-client-api-0.25.2`, the version in `Cargo.lock`; path `src/search/search_events.rs`):

```rust
// search_events.rs:42 (#[request]; POST, AccessToken, /_matrix/client/v3/search)
pub struct Request {
    #[ruma_api(query)]
    pub next_batch: Option<String>,
    pub search_categories: Categories,
}
// search_events.rs:62
pub fn new(search_categories: Categories) -> Self   // impl Request
// Build with Request::new(categories). Types here are non_exhaustive: no struct literals.
```

```rust
// search_events.rs:77 (non_exhaustive): pub struct Categories { pub room_events: Option<Criteria> }
// Categories::new() -> Self (Default). Set room_events by assignment.
// search_events.rs:93 (non_exhaustive)
pub struct Criteria {
    pub search_term: String,
    pub keys: Option<Vec<SearchKeys>>,
    pub filter: RoomEventFilter,
    pub order_by: Option<OrderBy>,
    pub event_context: EventContext,
    pub include_state: Option<bool>,
    pub groupings: Groupings,
}
// search_events.rs:126: pub fn new(search_term: String) -> Self. Then assign fields.
```

```rust
// search_events.rs:301 and :323
pub enum SearchKeys { ContentBody, ContentName, ContentTopic, /* _Custom */ }
pub enum OrderBy { Recent, Rank, /* _Custom */ }
// keys = None means all keys.
```

```rust
// search_events.rs:55
pub struct Response { pub search_categories: ResultCategories }
// search_events.rs:354 (also count, groups, state, highlights)
pub struct ResultRoomEvents {
    pub next_batch: Option<String>,   // None = no more results
    pub results: Vec<SearchResult>,
    /* ... */
}
// search_events.rs:537
pub struct SearchResult {
    pub context: EventContextResult,
    pub rank: Option<f64>,
    pub result: Option<Raw<AnyTimelineEvent>>,
}
// result is raw JSON and may be None: deserialize, never unwrap.
```

```rust
// client/mod.rs:2094: pub fn send<Request>(&self, request: Request) -> SendRequest<Request>
// where Request: OutgoingRequest + Clone + Debug (full bounds at 2095-2101).
// client.send(request).await yields HttpResult<search_events::v3::Response> (futures.rs:88).
```

## Gaps vs seshat (W4.11a must check before coding)

- Crawler / backfill of old messages: none in the SDK. Only events entering the event cache are indexed.
  Unknown how to trigger back-pagination publicly: check `event_cache/caches/room/pagination.rs:129`
  (`run_backwards_until`), its visibility, and the room's public timeline API.
- Index stats (document count, size): no public stats function found in `matrix-sdk-search-0.19.1/src/index/mod.rs`
  or `matrix-sdk-0.19.1/src/search_index/`. Unknown: measure the directory on disk, or check again.
- Deletion: no public API to delete a room's index or wipe the store. Only per-event removal (redaction,
  `RoomIndexOperation::Remove`). Directory removal is up to the app; an open index stays in the `SearchIndex` map.
  Left rooms: unknown, check `event_cache/mod.rs` `handle_room_updates` (left-rooms branch, ~line 689).
- Encryption at rest: `EncryptedDirectory` (key file, salt, derived encryption and MAC keys, per the
  `encrypted/encrypted_dir.rs` header). Keyring handling is the app's.
- Per-room vs global: per-room indexes on disk; global search merges per-room results, joined rooms only, in memory.
- Encrypted rooms: indexed after decryption (UTD skipped). Server search over encrypted rooms: unknown, not checked.

## Pitfalls

1. No `subscribe()` means no indexing, and searches return empty results with no error.
2. `Client::builder()` defaults to `InMemory`: without `search_index_store`, the index is lost on restart.
3. `Room::search` and the indexing task share one Mutex. A long bulk index blocks searches; keep calls async.
4. The first access to a room's index opens it; for an encrypted store that runs key derivation
   (`PBKDF_COUNT = 10_000`) while holding the lock. Expect a delay on the first search per room.
5. `ruma` is `matrix_sdk::ruma`; `IndexError`/`RoomIndex` are `matrix_sdk_search::…` (optional core dep, feature `search-index`, added in W0.8).
   Report the Cargo change to W9 rather than adding it.
6. Local pagination is by offset: events indexed between two pages can shift results (inferred, not tested).
7. The query is tantivy syntax on `body`: escape or handle `IndexError` for user input.
8. ruma `Categories`, `Criteria` and `Request` are `non_exhaustive`: use `new()` and field assignment.
9. `SearchService` silently drops unresolved hits (`MessageResult::from_event` returns `None`).
   `Room::search` on a never-indexed room returns `Ok(vec![])`, not an error.
10. Server results: `result` is `Option<Raw<AnyTimelineEvent>>`. Handle `None`.

## Answers to the gaps (explored 2026-11-05, from source, not run)

- Backfill: `Room::event_cache().await -> Result<(RoomEventCache, Arc<EventCacheDropHandles>)>` (`room/mod.rs:3969`,
  `NotSubscribedYet` before `client.event_cache().subscribe()`); `RoomEventCache::pagination() -> RoomPagination`;
  `RoomPagination::run_backwards_until(num_events: u16) -> Result<BackPaginationOutcome>` (`pagination.rs:129`),
  `run_backwards_once(batch: u16)` (`:140`), `status()` (`:145`); `BackPaginationOutcome { reached_start: bool, events }`.
  Back-paginated events go through the linked-chunk update sender, so they ARE indexed, decrypted at fetch time.
  It waits for a sync prev-token first. Events decrypted later (redecryption) are probably NOT indexed.
- Stats: none public. Measure the directory `<base>/<room_id>`.
- Deletion: none public, open indexes stay in the map until the client drops, and a left room's index stays on disk.
  So deletion = pending marker + remove directories before the next client build.
- Wrong password: `IndexError::OpenDirectoryError(..)` on first use (message "invalid MAC of the store key"), not cached,
  re-derives the key each call. Indexing failures are only logged (`tasks.rs:541`). No password change API.
- Hit display: `TimelineEvent::{event_id, sender, timestamp, raw}`; no body accessor (deserialize `raw()`).
  Context: `Room::event_with_context(event_id, lazy_load_members, context_size: UInt, None) -> EventWithContextResponse
  { event, events_before (reverse), events_after }` (`room/mod.rs:989`).
- `EventCache::subscribe()` is idempotent (safe from several callers).

## Fields other than `body` in a query (17.8, run against matrix-sdk-search 0.20.1)

Proven by `search::filtered::tests::index_matches_a_sender_with_colons_and_date_ranges`:

- `+sender:"@ann:localhost:8448"` matches the whole id only (raw field), colons included; `OR` works in a group.
- `+date:[2026-03-10T00:00:00Z TO 2026-03-11T00:00:00Z}` works, `*` is an open end. Dates are kept to the second, and
  messages of one second come back in no order.
- `*` alone matches every document, so a search without words works.
- The document of an edited message has the date of its last edit, not of the message.
- `Client::search_messages` merges every joined room; for some rooms only, merge `Room::search_messages` by hand.
