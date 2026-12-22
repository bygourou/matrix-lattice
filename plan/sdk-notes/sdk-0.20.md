# matrix-sdk 0.19.1 → 0.20.1 (read this before the other notes)

The other notes were written against 0.19.1: their `file:line` references point into
`matrix-sdk*-0.19.1/` and may have moved. Open the same function under `*-0.20.1/` before relying
on a line number. The API changes below are the ones Lattice hit; the full list is in
`matrix-sdk-0.20.1/CHANGELOG.md` and `matrix-sdk-ui-0.20.1/CHANGELOG.md`.

Versions: matrix-sdk / -ui / -base / -search / -crypto / -sqlite 0.20.1, ruma 0.18.0
(ruma-client-api 0.26, ruma-events 0.36), rusqlite 0.41.1 (libsqlite3-sys 0.39.1, which now
builds SQLCipher from the separate `sqlcipher-src` crate).

## Event cache
- The event cache is always on: `EventCache::subscribe()` / `has_subscribed()` and
  `EventCacheError::NotSubscribedYet` are gone. Do not call anything to start it.
- `Client::event_cache()` returns `Option<&EventCache>` (`None` only for a client built with
  `ClientBuilder::with_event_cache(false)`, which Lattice never does).
  `Client::latest_events().await` returns `Option<&LatestEvents>` for the same reason.
- `Room::event_cache()` is removed. Use `crate::event_cache_ext::RoomEventCacheExt`
  (`use crate::event_cache_ext::RoomEventCacheExt as _;`), which gives back the 0.19 signature
  `room.event_cache().await -> event_cache::Result<(RoomEventCache, Arc<EventCacheDropHandles>)>`
  (a missing cache is `EventCacheError::RoomNotFound`).
- Redecryption reports: `client.event_cache()?.subscribe_to_decryption_reports()`.

## Timeline (matrix-sdk-ui)
- `TimelineFocus::Thread { thread_id }` (was `root_event_id`).
- Reactions: `EventTimelineItem::reactions() -> &ReactionsByKeyBySender` (no longer on
  `TimelineItemContent`, no longer an `Option`).
- `PollResult::votes`: `HashMap<String, Vec<OwnedUserId>>` (was `Vec<String>`).
- `UtdCause::Malformed` is new (Lattice maps it to `UtdReason::Unknown`).

## Search (matrix-sdk-search, feature `experimental-search`)
- `Room::search(..)` returns `SearchResult { total_count, events: Vec<(MilliSecondsSinceUnixEpoch,
  OwnedEventId)> }`, newest first. `client.search_messages(..).build()` pages yield
  `(OwnedRoomId, MilliSecondsSinceUnixEpoch, OwnedEventId)`. There is no relevance score any more:
  local hits have `score: None`.

## Crypto
- `IdentityResetHandle::reset(AuthData)` / `CrossSigningResetHandle::auth(AuthData)`: auth is
  required. For OAuth polling pass `OAuthCrossSigningResetInfo::as_auth_data()`.
- `CrossSigningResetAuthType::Uiaa(UiaaCrossSigningResetInfo)`: `info.session()` (a `&str`,
  always present), `info.auth_info()`, `info.as_password_auth_data(..)`.

## Ruma 0.18
- Delayed events: `delayed_message_event::msc4140`, `delayed_state_event::msc4140`,
  `get_delayed_event::msc4140`, `update_delayed_event::msc4140_v2` (were `unstable` /
  `unstable_v2`).
- Simplified sliding sync types: `sync_events::msc4186` (no `v5` module).
- `LiveKitRtcTransport::url: String` (`service_url` is deprecated, `Option`).
- `sliding_sync::Version::Native` → `Version::Unstable` (Lattice does not name it).

## Test mocks (`matrix_sdk::test_utils::mocks`)
- `mock_room_send().ok_with_delay(id, d)` → `.with_delay(d).ok(id)`.
- `RoomMessagesResponseTemplate::with_delay` is gone: call `.with_delay(d)` on the endpoint.
- `mock_room_leave().ok(..)` takes `impl Into<&RoomId>`: pass `&*owned_room_id`.
