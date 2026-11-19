# W2 — Rooms, spaces, membership (core)

Owns `crates/core/src/rooms/`, `crates/core/src/api/rooms.rs`.
Reference (in `reference/element-web/`, see `docs/reference-map.md`): `apps/web/src/stores/room-list-v3/`, `apps/web/src/stores/spaces/`,
`apps/web/src/components/views/rooms/RoomListPanel/`, `apps/web/src/components/views/settings/tabs/room/`.

- [x] **2.1 Sync service** (M1) — start/stop `SyncService`, offline/online/error state
  evt, retry with backoff.
  Deviation: backoff resets to 1s only after >= 60s of Running (start() sets Running at once). `Offline` is never emitted (needs `with_offline_mode`). Sync starts/stops by itself on `client_changes()` (watcher started lazily by the first rooms command or list subscription until W9 adds the start hook, `contract-requests/w2-1.md`); `StartSync`/`StopSync` stay for W7.17 (restart after sleep). Client swap Some(A)→Some(B) without None does not restart sync.
- [x] **2.2 Room list** (M1) — `RoomListService` all rooms → `ListDiff<RoomSummary>`
  (id, name, avatar, last message preview, timestamp, unread/highlight counts, is_dm,
  is_encrypted, tags, membership). Lazy range loading for virtualised list.
  Deviation: no end-to-end producer test (needs a sliding-sync mock). The SDK names rooms during sync, so late-joining rooms show under a text query; a `room_info_notable_update` arm re-filters as a fallback (no mock reproduces the unnamed case, so the arm itself is untested). End-to-end test: `room_list_stream_shows_late_room_matching_query`.
- [x] **2.3 Filters & sorting** (M1) — unread, people, rooms, favourites, mentions,
  invites, low priority; sort by activity / A–Z; text filter.
  Deviation (decided by Em): `RoomSort::Name` falls back to activity, A–Z is task 2.19. Spaces are always excluded; `All` includes invited and knocked rooms; `Mentions` = unread mentions only (marked-unread rooms are under `Unread`); positive mention-count case untested (counts come from the event cache).
- [x] **2.4 Room actions** (M1) — favourite/low-priority tags, mark read/unread,
  leave, forget.
  Note: mark read sends an unthreaded read receipt for the latest event (SDK clears the unread flag itself); falls back to clearing the flag when no latest event id.
- [x] **2.5 Invites** (M1) — accept/decline/decline+ignore inviter, invite preview
  (inviter, room info).
  Note: if ignoring the inviter fails, decline stops and reports the error (room not left).
- [x] **2.6 Create room / DM** (M2) — name, topic, public/private/knock, encryption,
  alias; DM to user (reuse existing DM).
  Note: empty name/topic/alias are not sent; Knock = private preset + `m.room.join_rules` knock (needs room version >= 7, server default assumed); DM reuse only among joined rooms.
- [x] **2.7 Join** (M2) — join by alias/ID/matrix.to link with via servers, knock,
  room preview for non-joined rooms.
  Note: `parse_target` accepts IDs, aliases and matrix.to links (https/http/scheme-less, event permalinks resolve to the room); a bad `via` rejects the request; `can_knock` also covers knock-restricted.
- [x] **2.8 Room directory** (M2) — public rooms search, server picker, pagination.
  Note: limit 0 -> 20, clamped to 100; the SDK retry policy is not overridden.
- [x] **2.9 Members** (M2) — member list as `ListDiff<Member>` (power, membership,
  presence), invite users, kick/ban/unban with reason, user directory search.
  Deviation: presence is not in the contract (`Member` has no presence field) and is not implemented; every roster change (member or power-levels event) re-sends a full `Reset` instead of minimal diffs; a subscription for a room absent after the next sync ends with an empty Reset + NotFound.
- [x] **2.10 Room settings: general** (M2) — name, topic, avatar, aliases (local +
  published, canonical), URL previews toggle.
  Deviation: no "may edit" field in `RoomSettings` (the UI uses `Permissions`). URL previews are per-user room account data `org.matrix.room.preview_urls` ("for us"). Unpublishing an alias also removes its directory mapping. Known: back-to-back alias commands on one room read the sync cache and can overwrite each other until the sync echo (no per-room serialization).
- [x] **2.11 Room settings: security** (M2) — join rules (incl. restricted to spaces),
  guest access, history visibility, enable encryption.
  Deviation: no per-field "may change" in the contract; setters do not pre-check our level (the server refuses). A missing history_visibility event reads as Shared; a restricted rule without room spaces reads as `None`.
- [x] **2.12 Roles & permissions** (M2) — power levels read/write, per-event-type
  defaults, privileged users, banned list.
  Deviation: infinite power levels (creators, room v12+) are not in the users list (`own_level` is i64::MAX). Known: concurrent power-level writes read the sync cache and can overwrite each other; unknown keys of `m.room.power_levels` are dropped on write (typed struct round trip).
- [x] **2.13 Room notifications** (M2) — per-room mode (default/all/mentions/mute)
  through `NotificationSettings`.
  Known: `get` right after `set` may read the old mode until the sync echoes the push rule.
- [x] **2.14a Spaces: list & filter** (M2) — space list (top-level + nesting), filter
  room list by space, "Home" options (show all rooms).
  Contract: `SetSpaceScope` (room list scope: Home {show_all_rooms} or Space) and `ListKey::Spaces` (every joined space, `parents` = direct joined parents). Deviation: Home hides rooms listed by a joined space, invites included; a list-level full Reset on every change of the space tree (no minimal diffs, same for the Spaces list).
- [x] **2.14b Spaces: hierarchy** (M2) — space hierarchy browse (paginated), join rooms
  from hierarchy.
  Deviation: `LoadMoreSpaceChildren` reaches the producer through a process-global registry keyed by (CoreCtx, space) in space_hierarchy.rs (a `CoreCtx` registry field would be cleaner). Empty `via` for room v12+ IDs of rooms unknown locally.
- [x] **2.14c Spaces: manage** (M2) — add/remove child rooms, create space, space
  settings (reuses 2.10/2.11).
  Deviation: direct `m.space.child` state events (the SDK helper ignores `suggested`); `m.space.parent` is not written on the child; re-adding keeps `order`; create_space access mapping duplicated from create.rs.
- [x] **2.15 Room upgrade & tombstone** (M3) — upgrade room, follow tombstone, show
  predecessor link. Done in W11 F32/F36 (`rooms/upgrade.rs`, room settings Advanced, tombstone tile).
- [x] **2.15b Serialize room-state writes** (M3, W9) — one queue per room for aliases, power
  levels and pins so quick successive edits don't overwrite each other before the sync
  echo; keep unknown power-level keys on write.
  Done in W11 F3 (rooms/state_writes.rs).
- [x] **2.16 Pinned events** (M2) — list, pin/unpin.
  Deviation: pinned events that fail to load or have no sender are skipped; `body` is plain text only for `m.text`; an edited message previews its original body.
- [x] **2.17 Account notification rules** (M2) — push rules: global modes, keywords,
  mentions, per-type (DM/group/encrypted/calls/invites), email notifications toggle.
  Deviation: `Mute` is not a valid default mode (the SDK writes the same actions as mentions-only); email = pusher kind email, app_id `m.email`; `set_default_mode` writes unencrypted then encrypted rules with no rollback (UI re-reads after an error). Reads only the unencrypted default.
- [x] **2.18 Moderation extras** (M3) — report room/user, server ACL view, bridges info
  (`m.bridge` state).
- [x] **2.19 Sort A–Z** (M2) — `RoomSort::Name` for the room list: a custom pipeline over
  `client.rooms_stream()` (the SDK's dynamic adapters hard-code the activity sort).
  Done in W11 F34/F36 (`rooms/room_list.rs` name order over the room list; 500 rooms in 1 ms).
