# matrix-sdk 0.19.1 / matrix-sdk-ui 0.19.1 — used by W2

**Contents** (line ranges in this file):
- 3-28 intro  ·  30-44 Sync (matrix-sdk-ui `src/sync_service.rs`)  ·  46-98 What Lattice uses now (`RoomFeed`, classic `sync_once`)
- 100-118 Room list (matrix-sdk-ui `src/room_list_service/`)  ·  120-146 Room list filters (re-exports in `room_list_service/filters/mod.rs`, lines 87-104)
- 148-176 Room info (matrix-sdk `src/room/`, matrix-sdk-base `src/room/`)  ·  178-191 Members and power levels (matrix-sdk `src/room/`)
- 193-210 Room settings, pins, reports (matrix-sdk `src/room/`)  ·  212-218 Notification modes, two calls only (2.13; full coverage in `notifications.md`)
- 220-232 Create, join, directory (matrix-sdk `src/client/mod.rs`)  ·  234-256 Spaces (matrix-sdk-ui `src/spaces/`)
- 258-270 Special care: how the room list streams work  ·  272-284 Pitfalls
- 286-302 Test support (matrix-sdk `src/test_utils/mocks/mod.rs`, signatures only)

Scope: sync, room list, room actions, create/join/directory, members, room settings, pins, reports, spaces. Room notification modes (2.13) are covered here only by the two `NotificationSettings` calls; account rules (2.17) are in `notifications.md`.

Conventions:
- Paths are relative to `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/` (for example `matrix-sdk-0.19.1/src/room/mod.rs:471`).
- Each code line is the signature as in source (multi-line signatures joined on one line), followed by `// task - file:line - gotcha`.
- "check source at <path:line>" means the item was not fully read: do not guess, open that line.

Features: `matrix-sdk-ui` sync service needs sliding sync (MSC4186) — Lattice runs it only
on servers that advertise it, classic `/sync` otherwise (see "What Lattice uses now" below).
`matrix-sdk-base` feature `experimental-encrypted-state-events` changes `EncryptionState::is_encrypted` (encryption.rs:52-64). Other feature flags: check `crates/core/Cargo.toml`.

Imports (verify re-exports in `matrix-sdk-0.19.1/src/lib.rs` before importing other names):
- `matrix_sdk::Client`, `matrix_sdk::Room`, `matrix_sdk::RoomPreview`
- `matrix_sdk_ui::sync_service::{SyncService, State, SyncServiceBuilder}`
- `matrix_sdk_ui::room_list_service::{RoomListService, RoomList, RoomListItem, RoomListDynamicEntriesController, RoomListLoadingState}`
- `matrix_sdk_ui::room_list_service::filters::{...}` (module is `pub mod filters`, mod.rs:54)
- `matrix_sdk_ui::spaces::{SpaceService, SpaceRoom, SpaceRoomList}`

## Sync (matrix-sdk-ui `src/sync_service.rs`)

```rust
pub struct SyncService                                                   // 2.1 - sync_service.rs:583 - needs MSC4186 on the homeserver (doc :539-540)
pub fn builder(client: Client) -> SyncServiceBuilder                     // 2.1 - sync_service.rs:606
pub async fn build(self) -> Result<SyncService, Error>                   // 2.1 - sync_service.rs:849 - creates the syncs, does NOT start them
pub fn with_offline_mode(mut self) -> Self                               // 2.1 optional - sync_service.rs:812 - other builder setters: :820 :826 :832 :839
pub async fn start(&self)                                                // 2.1 - sync_service.rs:629 - no Result; errors only visible via state(); idempotent
pub async fn stop(&self)                                                 // 2.1 - sync_service.rs:657 - call when the app goes to background
pub fn state(&self) -> Subscriber<State>                                 // 2.1 - sync_service.rs:617 - observe Idle/Running/Offline/Terminated/Error
pub fn room_list_service(&self) -> Arc<RoomListService>                  // 2.2 - sync_service.rs:612 - SDK room list; Lattice uses RoomFeed (below)
pub enum State { Idle, Running, Terminated, Error(Arc<Error>), Offline } // 2.1 - sync_service.rs:64 (Offline at :97) - Error is Arc-wrapped (clone-friendly)
```

No retry or backoff setting appears in the listed API. Implement backoff in core around `start()`, and check `sync_service.rs:629` for what `start` does on failure before relying on it.

## What Lattice uses now (2026-12-14)

Two backends behind the `SyncBackend` seam (`crates/core/src/rooms/sync/`): `SyncService` when
`/versions` advertises MSC4186, else a `Client::sync_once` loop (D3). One room list pipeline
feeds both, so the room list below is SDK reference, not the Lattice path.

### Room list: shared `RoomFeed` (`rooms/room_list/feed.rs`, producer `rooms/room_list.rs`)

`RoomFeed::new(client)` reproduces `entries_with_dynamic_adapters` without `RoomListService`:
1. `client.rooms_stream()` (snapshot + diffs), each `Room` mapped with `RoomListItem: From<Room>`.
2. Merged with `client.room_info_notable_update_receiver()`: a notable update (except a
   recency-stamp-only one) becomes a `VectorDiff::Set`, the item rebuilt with
   `RoomListItem::from(inner)` — the SDK's in-place refresh is not public.
3. The public filters and sorters (`room_list_service::{filters,sorters}`): filter, then
   `new_sorter_lexicographic([new_sorter_latest_event, new_sorter_recency, new_sorter_name])`.
4. The `eyeball-im-util` adapters (`VectorObserverExt`: `filter`, `sort_by`,
   `dynamic_head_with_initial_value`) supply the page limit head (`PAGE_SIZE` = 50).
Controller mirrors the SDK's: `set_filter` restarts the pipeline with a `VectorDiff::Reset`
first, `add_one_page`, `reset_to_one_page`. Two differences, forced by local-only data:
- Paging is counted on the local (filtered) rooms — the task reports the filtered count and
  `add_one_page` grows the limit only while it is below it (unknown count: grow). No server
  room count is involved.
- No `loading_state`: the producer emits `RoomListLoaded` from the sync supervisor's `synced`
  flag, set on the backend's first response for the current client.

`RoomListService` is only inside the sliding backend (`rooms/sync/sliding.rs`): its `state()`
supplies the response beats and `set_room_subscriptions` takes the focus rooms. Do not build
a room list on it: its paging needs the server's room count and its `loading_state` stays
`NotLoaded` when its sliding sync never runs.

### Classic sync: `Client::sync_once` (`rooms/sync/classic.rs`)

```rust
pub async fn sync_once(&self, sync_settings: crate::config::SyncSettings) -> Result<SyncResponse>  // matrix-sdk-0.19.1/src/client/mod.rs:3182
SyncSettings::new().token(...).timeout(...).filter(...)  // config/sync.rs:58ff builders; token takes SyncToken
```

- Token: `SyncToken::ReusePrevious` (the default) reuses the token saved in the state store;
  the response's `next_batch` is saved and sent as the next request's `since`.
  `SyncToken::NoToken` sends no `since` — the classic backend uses it only until the first
  answered request after a switch to classic (that token belongs to an older classic period
  and may have expired; sliding sync never updates it).
- E2EE: every pass sends the outgoing crypto requests before the request and again after the
  response is processed, and processing handles to-device events, device lists and one-time
  key counts — so the verification wake-up in `crypto/wake.rs` works unchanged here.
- It also feeds the event cache, room-info updates and `LatestEvent`s — the event cache only
  once `event_cache().subscribe()` has run, which the lifecycle does before any backend starts.
- HTTP timeout = the client's base timeout plus the `SyncSettings` timeout (`sync_once` adds
  them, `client/mod.rs:3214`): the classic loop's 300 s first (no-token) request and
  30 s incremental requests are both long-poll timeouts, with the base added on top for HTTP.
- The loop ends on the first failed request (`Phase::Error`); the shared supervisor backs off
  and calls `start` again. Filter sent inline: lazy-load members, timeline limit 20,
  per-thread unread counts on, presence ignored.

## Room list (matrix-sdk-ui `src/room_list_service/`)

```rust
pub struct RoomListService                                               // mod.rs:124
pub fn state(&self) -> Subscriber<State>                                 // 2.2 - mod.rs:456 - this is room_list_service::State (state.rs:29), NOT sync_service::State
pub async fn all_rooms(&self) -> Result<RoomList, Error>                 // 2.2 - mod.rs:465 - the "all rooms" list; call after start()
pub fn room(&self, room_id: &RoomId) -> Result<Room, Error>              // 2.2/2.4 - mod.rs:470 - single room lookup; check source at mod.rs:470 for the error case
pub struct RoomList                                                      // room_list.rs:47
pub fn loading_state(&self) -> Subscriber<RoomListLoadingState>          // 2.2 - room_list.rs:119 - first update is the current state (doc :116)
pub fn entries_with_dynamic_adapters(&self, page_size: usize) -> (impl Stream<Item = Vec<VectorDiff<RoomListItem>>> + '_, RoomListDynamicEntriesController)  // 2.2/2.3 - room_list.rs:139 - see "Special care"
pub struct RoomListDynamicEntriesController                              // room_list.rs:321
pub fn set_filter(&self, filter: BoxedFilterFn) -> bool                  // 2.3 - room_list.rs:342 - Controller method - Reset then updates; false if stream dropped
pub fn add_one_page(&self)                                               // 2.2 - room_list.rs:356 - Controller method - shows page_size more entries
pub fn reset_to_one_page(&self)                                          // 2.2/2.3 - room_list.rs:375 - Controller method - back to the first page, forgets extra pages
pub struct RoomListItem                                                  // room_list.rs:392 - Deref<Target = Room> (room_list.rs:458-460); `into_inner(self) -> Room` at :422
pub enum RoomListLoadingState { NotLoaded, Loaded { maximum_number_of_rooms } }  // room_list.rs:282 - NotLoaded then Loaded, never back
```

The sort API lives in `room_list_service/sorters` (declared at mod.rs:56). Not read: check source before using it for 2.3 sort by activity or A-Z.

## Room list filters (re-exports in `room_list_service/filters/mod.rs`, lines 87-104)

The source functions are all named `new_filter`; the re-export name is `new_filter_<x>`. Grep for `fn new_filter_all` finds nothing: use the re-export name.

```rust
pub type BoxedFilterFn = Box<dyn Filter + Send + Sync>;                  // filters/mod.rs:115 (cfg not wasm) - the type set_filter expects
pub fn new_filter(filters: Vec<BoxedFilterFn>) -> impl Filter            // new_filter_all - all.rs:19 - AND of the filters - 2.3 - wrap each with Box::new(...)
pub fn new_filter(filters: Vec<BoxedFilterFn>) -> impl Filter + use<>    // new_filter_any - any.rs:19 - OR of the filters - 2.3
pub fn new_filter(read_receipts_category: Category) -> impl Filter       // new_filter_read_receipts - read_receipts.rs:74 - 2.3 unread/mentions - Category::{Mentions, Notifications, Messages} (:24)
pub fn new_filter() -> impl Filter                                       // new_filter_favourite - favourite.rs:23 - 2.3 favourites
pub fn new_filter() -> impl Filter                                       // new_filter_low_priority - low_priority.rs:23 - 2.3 low priority
pub fn new_filter() -> impl Filter                                       // new_filter_invite - invite.rs:25 - 2.3/2.5 invites
pub fn new_filter() -> impl Filter                                       // new_filter_joined - joined.rs:25 - joined rooms only
pub fn new_filter() -> impl Filter                                       // new_filter_non_left - non_left.rs:27 - hides left rooms - 2.3 default list
pub fn new_filter() -> impl Filter                                       // new_filter_space - space.rs:23 - 2.14a space filter (check source for the exact rule)
pub fn new_filter() -> impl Filter                                       // new_filter_none - none.rs:18 - matches everything (check source)
pub fn new_filter() -> impl Filter                                       // new_filter_deduplicate_versions - deduplicate_versions.rs:68 - check source before use
pub fn new_filter(expected_category: RoomCategory) -> impl Filter        // new_filter_category - category.rs:46 - 2.3 people vs rooms - RoomCategory::{Group, People} (category.rs:30); People = is_dm()
pub fn new_filter(pattern: &str) -> impl Filter + use<>                  // new_filter_fuzzy_match_room_name - fuzzy_match_room_name.rs:47 - 2.3 text filter
pub fn new_filter(pattern: &str) -> impl Filter + use<>                  // new_filter_normalized_match_room_name - normalized_match_room_name.rs:48 - 2.3 text filter (accent/case normalised)
pub fn new_filter(identifiers: Vec<OwnedRoomId>) -> impl Filter          // new_filter_identifiers - identifiers.rs:21 - keeps listed room IDs
pub fn new_filter(filter: BoxedFilterFn) -> impl Filter                  // new_filter_not - not.rs:21 - negates one filter
```

Unread filter: there is no `new_filter_unread` in 0.19.1. Use `new_filter_read_receipts(ReadReceiptsCategory::Notifications)` (formula `num_unread > 0 || is_marked_unread`, read_receipts.rs:60-80). For mention counts use `Room::num_unread_mentions()` (`new_filter_read_receipts(Mentions)` also matches rooms marked unread by hand).

Filter trait: `pub trait Filter: Fn(&RoomListItem) -> bool {}` (filters/mod.rs, just after the `pub use` block). Any `Fn(&RoomListItem) -> bool` closure is a filter. Check the doc example at filters/mod.rs:30-50 for `Box::new(...)` usage.

## Room info (matrix-sdk `src/room/`, matrix-sdk-base `src/room/`)

```rust
pub struct Room                                                          // matrix-sdk room/mod.rs:214 - Deref<Target = BaseRoom> (room/mod.rs:219-220)
pub async fn display_name(&self) -> StoreResult<RoomDisplayName>         // 2.2 - base room/display_name.rs:50 - computes and caches; can be slow
pub fn cached_display_name(&self) -> Option<RoomDisplayName>             // 2.2 - display_name.rs:61 - sync, None until display_name() has run once; use in list rows
pub fn avatar_url(&self) -> Option<OwnedMxcUri>                          // 2.2 - base room/mod.rs:240 - mxc URI, not HTTP; media layer converts it
pub async fn is_direct(&self) -> StoreResult<bool>                       // 2.2 - base room/mod.rs:276 - reads storage; exact DM flag
pub fn is_dm(&self) -> bool                                              // 2.2 - matrix-sdk room/mod.rs:4737 - approximate, doc says may be wrong for invites (:4734-4738)
pub fn state(&self) -> RoomState                                         // 2.2/2.5 - base room/state.rs:23 - RoomState::{Joined, Left, Invited, Knocked, Banned} (state.rs:33-41)
pub fn is_space(&self) -> bool                                           // 2.14a - base room/mod.rs:156
pub fn encryption_state(&self) -> EncryptionState                        // 2.2 - base room/encryption.rs:21 - there is no Room::is_encrypted in 0.19.1
pub fn is_encrypted(&self) -> bool                                       // 2.2 - EncryptionState method, encryption.rs:55 (:62 with the feature) - use room.encryption_state().is_encrypted()
pub async fn latest_encryption_state(&self) -> Result<EncryptionState>   // matrix-sdk room/mod.rs:1124 - forces a server refresh; not for list rows
pub fn latest_event(&self) -> LatestEventValue                           // 2.2 - base room/latest_event.rs:25 - last-message preview; clones the value (doc :22-23); no new_latest_event in 0.19.1
pub fn unread_notification_counts(&self) -> UnreadNotificationsCount     // 2.2/2.4 - base room/mod.rs:181 - server-side counts; may be wrong for encrypted rooms (doc :175-180)
pub fn num_unread_messages(&self) -> u64                                 // 2.2 - base room/mod.rs:189 - client-side; better for encrypted rooms
pub fn is_marked_unread(&self) -> bool                                   // 2.4 - base room/mod.rs:582
pub async fn set_unread_flag(&self, unread: bool) -> Result<()>          // 2.4 - matrix-sdk room/mod.rs:3947 - mark read/unread; no-op if value unchanged (doc :3945-3946)
pub fn is_favourite(&self) -> bool                                       // 2.2/2.4 - base room/tags.rs:40
pub async fn set_is_favourite(&self, is_favourite: bool, tag_order: Option<f64>) -> Result<()>  // 2.4 - matrix-sdk room/mod.rs:1752 - true also removes m.lowpriority (doc :1745-1746)
pub async fn set_is_low_priority(&self, is_low_priority: bool, tag_order: Option<f64>) -> Result<()>  // 2.4 - matrix-sdk room/mod.rs:1776 - true also removes m.favourite (doc :1769-1770)
pub async fn leave(&self) -> Result<()>                                  // 2.4 - matrix-sdk room/mod.rs:471 - also leaves predecessor rooms; invited rooms are forgotten too (doc :464-466)
pub async fn forget(&self) -> Result<()>                                 // 2.4 - matrix-sdk room/mod.rs:3793 - only left or banned rooms (doc :3792)
pub fn is_tombstoned(&self) -> bool                                      // 2.15 - base room/tombstone.rs:26
pub fn tombstone_content(&self) -> Option<PossiblyRedactedRoomTombstoneEventContent>  // 2.15 - base tombstone.rs:37 - no Room::tombstone in 0.19.1
pub fn successor_room(&self) -> Option<SuccessorRoom>                    // 2.15 - base tombstone.rs:48 - follow the upgrade
pub fn predecessor_room(&self) -> Option<PredecessorRoom>                // 2.15 - base tombstone.rs:69 - "upgraded from" link
```

## Members and power levels (matrix-sdk `src/room/`)

```rust
pub async fn members(&self, memberships: RoomMemberships) -> Result<Vec<RoomMember>>      // 2.9 - matrix-sdk room/mod.rs:1233 - may fetch from server (lazy loading); doc :1227-1229 says it may panic off a tokio thread
pub async fn members_no_sync(&self, memberships: RoomMemberships) -> Result<Vec<RoomMember>>  // 2.9 - matrix-sdk room/mod.rs:1246 - no request; use this in UI paths
pub async fn get_member(&self, user_id: &UserId) -> Result<Option<RoomMember>>            // 2.9 - matrix-sdk room/mod.rs:1199 - may fetch from server
pub async fn get_member_no_sync(&self, user_id: &UserId) -> Result<Option<RoomMember>>    // 2.9 - matrix-sdk room/mod.rs:1217 - store only
pub async fn invite_user_by_id(&self, user_id: &UserId) -> Result<()>                     // 2.9 - matrix-sdk room/mod.rs:2033
pub async fn kick_user(&self, user_id: &UserId, reason: Option<&str>) -> Result<()>       // 2.9 - matrix-sdk room/mod.rs:2018
pub async fn ban_user(&self, user_id: &UserId, reason: Option<&str>) -> Result<()>        // 2.9 - matrix-sdk room/mod.rs:1983
pub async fn unban_user(&self, user_id: &UserId, reason: Option<&str>) -> Result<()>      // 2.9 - matrix-sdk room/mod.rs:2000
pub async fn power_levels(&self) -> Result<RoomPowerLevels, Error>                        // 2.12 - base room/mod.rs:392 - needs power levels known locally
pub async fn update_power_levels(&self, updates: Vec<(&UserId, Int)>) -> Result<send_state_event::v3::Response>  // 2.12 - matrix-sdk room/mod.rs:2926 - no permission check; may use stale levels (doc :2922-2925)
```

## Room settings, pins, reports (matrix-sdk `src/room/`)

```rust
pub async fn set_name(&self, name: String) -> Result<send_state_event::v3::Response>       // 2.10 - matrix-sdk room/mod.rs:3000
pub async fn set_room_topic(&self, topic: &str) -> Result<send_state_event::v3::Response>  // 2.10 - matrix-sdk room/mod.rs:3005
pub async fn upload_avatar(&self, mime: &Mime, data: Vec<u8>, info: Option<avatar::ImageInfo>) -> Result<send_state_event::v3::Response>  // 2.10 - matrix-sdk room/mod.rs:3040 - raw bytes; check source at :3040 for media upload details
pub fn privacy_settings(&self) -> RoomPrivacySettings<'_>                                 // 2.10/2.11 - matrix-sdk room/mod.rs:4402 - struct at room/privacy_settings.rs:26
pub async fn update_join_rule(&'a self, new_rule: JoinRule) -> Result<()>                 // 2.11 - privacy_settings.rs:131 - on RoomPrivacySettings<'a>; restricted rules per spec
pub async fn update_room_history_visibility(&'a self, new_value: HistoryVisibility) -> Result<()>  // 2.11 - privacy_settings.rs:112
pub async fn publish_room_alias_in_room_directory(&'a self, alias: &RoomAliasId) -> Result<bool>   // 2.10 - privacy_settings.rs:42 - false if already published
pub async fn enable_encryption(&self) -> Result<()>                                       // 2.11 - matrix-sdk room/mod.rs:2354 - no disable call in this file
pub async fn pin_event(&self, event_id: &EventId) -> Result<bool>                         // 2.16 - matrix-sdk room/mod.rs:4684 - false if already pinned; state first, then server (doc :4678-4680)
pub async fn unpin_event(&self, event_id: &EventId) -> Result<bool>                       // 2.16 - matrix-sdk room/mod.rs:4710
pub async fn report_content(&self, event_id: OwnedEventId, reason: Option<String>) -> Result<report_content::v3::Response>  // 2.18 - matrix-sdk room/mod.rs:3905 - must be joined (doc :3903)
pub async fn report_room(&self, reason: String) -> Result<report_room::v3::Response>      // 2.18 - matrix-sdk room/mod.rs:3936 - joining not required (doc :3927)
ReportUserRequest::new(user_id: OwnedUserId, reason: String); client.send(request).await   // 2.18 - ruma-client-api-0.25.2 reporting/report_user.rs:44 (MSC4260, v1.14: POST /users/{user_id}/report) - M_UNRECOGNIZED on old servers, map to NotFound
pub async fn get_state_event_static<C>(&self) -> Result<Option<RawSyncOrStrippedState<C>>>  // 2.18 - matrix-sdk room/mod.rs:1425 - local state; C = RoomServerAclEventContent; deserialize, then SyncOrStrippedState::Sync(ev).as_original() (see space_manage.rs)
```

## Notification modes, two calls only (2.13; full coverage in `notifications.md`)

```rust
pub async fn get_user_defined_room_notification_mode(&self, room_id: &RoomId) -> Option<RoomNotificationMode>  // 2.13 - matrix-sdk notification_settings/mod.rs:129 - "user defined": None if not set (check source at :129)
pub async fn set_room_notification_mode(&self, room_id: &RoomId, mode: RoomNotificationMode) -> Result<(), NotificationSettingsError>  // 2.13 - notification_settings/mod.rs:305 - error type is NotificationSettingsError
pub enum RoomNotificationMode { AllMessages, MentionsAndKeywordsOnly, Mute }             // matrix-sdk-base notification_settings.rs:21 - no Default variant (see Pitfalls)
```

## Create, join, directory (matrix-sdk `src/client/mod.rs`)

```rust
pub async fn create_room(&self, request: create_room::v3::Request) -> Result<Room>        // 2.6 - client/mod.rs:1931 - ruma request type (name, topic, preset, alias, visibility, encryption go in it)
pub async fn create_dm(&self, user_id: &UserId) -> Result<Room>                           // 2.6 - client/mod.rs:1964 - always creates; does not reuse (doc :1952-1963)
pub fn get_dm_room(&self, user_id: &UserId) -> Option<Room>                               // 2.6 - client/mod.rs:1987 - existing DM to reuse; call before create_dm
pub async fn join_room_by_id_or_alias(&self, alias: &RoomOrAliasId, server_names: &[OwnedServerName]) -> Result<Room>  // 2.7 - client/mod.rs:1840 - via servers used for alias resolution
pub async fn knock(&self, room_id_or_alias: OwnedRoomOrAliasId, reason: Option<String>, server_names: Vec<OwnedServerName>) -> Result<Room>  // 2.7 - client/mod.rs:3666
pub async fn get_room_preview(&self, room_or_alias_id: &RoomOrAliasId, via: Vec<OwnedServerName>) -> Result<RoomPreview>  // 2.7 - client/mod.rs:1493 - works for rooms not joined
pub struct RoomPreview                                                                     // matrix-sdk room_preview.rs:36 - pub fields room_id, canonical_alias, name, topic, ... (room_preview.rs:36-50)
pub async fn public_rooms_filtered(&self, request: get_public_rooms_filtered::v3::Request) -> HttpResult<get_public_rooms_filtered::v3::Response>  // 2.8 - client/mod.rs:2049 - ruma request; check the response's next-batch field in ruma before paging
pub async fn search_users(&self, search_term: &str, limit: u64) -> HttpResult<search_users::v3::Response>  // 2.9 - client/mod.rs:803 - limit is explicit (doc: default 10)
```

## Spaces (matrix-sdk-ui `src/spaces/`)

```rust
pub struct SpaceService                                                                    // 2.14a - spaces/mod.rs:144
pub async fn new(client: Client) -> Self                                                   // 2.14a - spaces/mod.rs:154 - build once and keep alive
pub async fn subscribe_to_top_level_joined_spaces(&self) -> (Vector<SpaceRoom>, VectorSubscriberBatchedStream<SpaceRoom>)  // 2.14a - spaces/mod.rs:212 - the 0.19.1 name; subscribe_to_joined_spaces does not exist
pub async fn top_level_joined_spaces(&self) -> Vec<SpaceRoom>                              // 2.14a - spaces/mod.rs:226
pub async fn space_room_list(&self, space_id: OwnedRoomId) -> SpaceRoomList                // 2.14a/b - spaces/mod.rs:334
pub async fn get_space_room(&self, room_id: &RoomId) -> Option<SpaceRoom>                  // 2.14a - spaces/mod.rs:424
pub async fn add_child_to_space(&self, child_id: OwnedRoomId, space_id: OwnedRoomId) -> Result<(), Error>     // 2.14c - spaces/mod.rs:439
pub async fn remove_child_from_space(&self, child_id: OwnedRoomId, space_id: OwnedRoomId) -> Result<(), Error> // 2.14c - spaces/mod.rs:476
pub async fn leave_space(&self, space_id: &RoomId) -> Result<LeaveSpaceHandle, Error>      // 2.4/2.14c - spaces/mod.rs:538 - check source before use
pub struct SpaceRoomList                                                                   // spaces/room_list.rs:104 - re-exported as spaces::SpaceRoomList (spaces/mod.rs:56)
pub async fn new(client: Client, space_id: OwnedRoomId) -> Self                            // 2.14b - spaces/room_list.rs:126
pub async fn rooms(&self) -> Vec<SpaceRoom>                                                // 2.14b - room_list.rs:251
pub async fn subscribe_to_room_updates(&self) -> (Vector<SpaceRoom>, VectorSubscriberBatchedStream<SpaceRoom>)  // 2.14b - room_list.rs:256
pub async fn paginate(&self) -> Result<(), Error>                                          // 2.14b - room_list.rs:264 - next page of the hierarchy
pub fn pagination_state(&self) -> SpaceRoomListPaginationState                             // 2.14b - room_list.rs:239
pub async fn reset(&self)                                                                  // 2.14b - room_list.rs:380
pub enum SpaceRoomListPaginationState { Idle { end_reached: bool }, Loading }              // 2.14b - room_list.rs:38 - stop paginating when end_reached
```

Space order (F13a, MSC3230): the order is room account data `org.matrix.msc3230.space_order` (`{ "order": ... }`), read with `Room::account_data` (store, whole event: read `content`) and written with `Room::set_account_data_raw`, which does not update the store. Our own write is shown at once from an echo map (`rooms/space_order.rs`, `OrderEcho`) until the stored order equals it. Remote changes come through room updates, no extra subscription.

## Special care: how the room list streams work

SDK list (`RoomListService`) below; Lattice's `RoomFeed` mirrors the same stream and
controller shape (see "What Lattice uses now"), with local paging and no `loading_state`.

- `entries_with_dynamic_adapters(page_size)` returns the stream and the controller together (room_list.rs:139-142). The stream yields nothing until `set_filter` is called once (room_list.rs:134-135). Call `set_filter` right after creating it.
- Each `set_filter` makes the stream yield a `VectorDiff::Reset` followed by updates until the next reset (room_list.rs:136-138). Changing the filter is a new `set_filter` call, not a new stream.
- Items of the stream are `Vec<VectorDiff<RoomListItem>>`: a batch of diffs. Apply every diff in the batch, in order.
- `VectorDiff` in `eyeball-im` 0.9.1 (version pinned in `Cargo.lock`, `eyeball-im-0.9.1/src/vector.rs`) has the variants Append, Clear, PushFront, PushBack, PopFront, PopBack, Insert, Set, Remove, Truncate, Reset. Our `ListDiff` (`crates/core/src/api/list.rs`) has the same 11 variants, so the mapping is 1:1: `Reset{values}` maps to `ListDiff::Reset(Vec<T>)`. Map each `RoomListItem` to `RoomSummary` in core before it crosses the API.
- The stream borrows the `RoomList` (`+ '_`, room_list.rs:139-142). Keep the `RoomList` alive for as long as the stream is used.
- Paging (SDK list): `page_size` is the initial window. `add_one_page()` shows `page_size` more entries — but does nothing without the server's room count (room_list.rs:354-356). `reset_to_one_page()` goes back to the first page (room_list.rs:373-375). Show an empty state only after `loading_state()` reports `Loaded` (room_list.rs:119; states at :282). `RoomFeed` instead counts pages on the local filtered rooms and has no loading state (see "What Lattice uses now").
- If the stream was dropped, `set_filter` returns `false` and has no effect (room_list.rs:340-341).
- Filter type: `set_filter` takes `BoxedFilterFn`, so wrap each filter with `Box::new(...)` before combining them in `new_filter_all` / `new_filter_any` (filters/mod.rs:36-50).

## Pitfalls

- The sync service (sliding backend only) needs a homeserver with MSC4186 (sliding sync); without it, it fails with 404 `M_UNRECOGNIZED` (sync_service.rs:539-540). Lattice detects the mode at every start and runs classic `/sync` on such servers instead — only force sliding there via `LATTICE_SYNC_MODE=sliding` in tests.
- Two different `State` enums: `matrix_sdk_ui::sync_service::State` (Idle, Running, Terminated, Error, Offline) and `room_list_service::State` (state.rs:29). Qualify both in code.
- Stream items are batches of `VectorDiff`, not single diffs. Dropping or reordering a diff in a batch corrupts the list. Test with a multi-diff batch.
- `SyncService::start()` returns nothing. Errors arrive only through `state()`, so watch for `State::Error`.
- These names do not exist in 0.19.1: `new_filter_unread`, `Room::is_encrypted`, `Room::new_latest_event`, `Room::tombstone`, `SpaceService::subscribe_to_joined_spaces`. Use the names in this file.
- `Room::is_dm()` is approximate (room/mod.rs:4734-4738). Use `is_direct().await` when the DM flag must be exact. The category filter uses `is_dm()`, so its result has the same approximation.
- `unread_notification_counts()` is server-side and may be wrong in encrypted rooms (room/mod.rs:175-180). `num_unread_messages()` is computed client-side and is the better choice there.
- `members()` and `get_member()` may query the server (lazy loading). Use the `_no_sync` variants in UI code paths.
- `leave()` also leaves predecessor rooms. `forget()` is refused unless the room is left or banned.
- `RoomNotificationMode` has no `Default` variant. "default" in 2.13 needs another mechanism: see `notifications.md`.
- `update_power_levels` does not check permissions and may use stale levels (room/mod.rs:2922-2925). Check the user's power level before calling it.

## Test support (matrix-sdk `src/test_utils/mocks/mod.rs`, signatures only)

```rust
pub async fn new() -> Self                                                                 // MatrixMockServer, mocks/mod.rs:187
pub fn client_builder(&self) -> MockClientBuilder                                          // mocks/mod.rs:213
pub fn mock_sync(&self) -> MockEndpoint<'_, SyncEndpoint>                                  // mocks/mod.rs:366 - GET /_matrix/client/v3/sync (classic sync, not sliding sync)
pub fn mock_sliding_sync(&self) -> MockEndpoint<'_, SlidingSyncEndpoint>                   // mocks/mod.rs:375 - POST /_matrix/client/unstable/org.matrix.simplified_msc3575/sync; use for SyncService and room list tests
pub async fn sync_room(&self, client: &Client, room_data: impl Into<AnyRoomBuilder>) -> Room  // mocks/mod.rs:255
pub async fn sync_joined_room(&self, client: &Client, room_id: &RoomId) -> Room            // mocks/mod.rs:295
pub fn mock_room_join(&self, room_id: &RoomId) -> MockEndpoint<'_, JoinRoomEndpoint>       // mocks/mod.rs:405
pub fn mock_room_leave(&self) -> MockEndpoint<'_, RoomLeaveEndpoint>                       // mocks/mod.rs:1205
pub fn mock_room_forget(&self) -> MockEndpoint<'_, RoomForgetEndpoint>                     // mocks/mod.rs:1212
pub fn mock_room_state_encryption(&self) -> MockEndpoint<'_, EncryptionStateEndpoint>      // mocks/mod.rs:528
pub fn mock_room_summary(&self) -> MockEndpoint<'_, RoomSummaryEndpoint>                   // mocks/mod.rs:1097
```

Other `mock_room_*` helpers: grep `fn mock_room_` in `matrix-sdk-0.19.1/src/test_utils/mocks/mod.rs`. Check `MockEndpoint` methods in the same file before use (check source).

## Chat export (W11, `rooms/export/`)

pub async fn messages(&self, options: MessagesOptions) -> Result<Messages>  // matrix-sdk-0.19.1/src/room/mod.rs:612 - decrypts (room/messages.rs:339); `end` None = room start
pub fn backward() -> Self; pub fn from<'a>(self, from: impl Into<Option<&'a str>>) -> Self; pub limit: UInt  // room/messages.rs:88,106,70 - `uint!(100)`
pub struct Messages { pub start: String, pub end: Option<String>, pub chunk: Vec<TimelineEvent>, pub state: Vec<Raw<AnyStateEvent>> }  // messages.rs:139 - chunk newest first
pub fn raw(&self) -> &Raw<AnySyncTimelineEvent>  // matrix-sdk-common-0.19.1/src/deserialized_responses.rs:810 - decrypted form when decrypted; `.json().get()` (ruma-common-0.20.2/src/serde/raw.rs:77) then serde_json
pub async fn get_member_no_sync(&self, user_id: &UserId) -> Result<Option<RoomMember>>  // room/mod.rs:1217 - local cache only
pub fn display_name(&self) -> Option<&str>  // matrix-sdk-base-0.19.1/src/room/members.rs:333
pub fn name(&self) -> Option<String>  // matrix-sdk-base-0.19.1/src/room/mod.rs:425 - reached through Deref<Target = BaseRoom>
Poll start content: "m.poll" { question: {"m.text"}, answers: [{"m.id", "m.text"}] }  // ruma-events-0.35.2/src/poll/start.rs:37,176,268 - read as JSON, text blocks may be strings or arrays
zip 9.3.0 (default-features = false): ZipWriter::new(W: Write + Seek) (zip-9.3.0/src/write.rs:606); start_file(name, SimpleFileOptions) (write.rs:1119); finish(self) -> ZipResult<W> (write.rs:1470); SimpleFileOptions::default().compression_method(CompressionMethod::Stored) (write.rs:231); ZipError (result.rs:15)
