# W2 — Rooms, spaces, membership (core)

Owns `crates/core/src/rooms/`, `crates/core/src/api/rooms.rs`.
Reference (in `reference/element-web/`, see `docs/reference-map.md`): `apps/web/src/stores/room-list-v3/`, `apps/web/src/stores/spaces/`,
`apps/web/src/components/views/rooms/RoomListPanel/`, `apps/web/src/components/views/settings/tabs/room/`.

- [x] **2.1 Sync service** (M1) — start/stop `SyncService`, offline/online/error state
  evt, retry with backoff.
  Deviation: backoff resets to 1s only after >= 60s of Running (start() sets Running at once). `Offline` is never emitted (needs `with_offline_mode`). Added `StartSync`/`StopSync` cmds and `SyncStatus`; W1/W9 must send StartSync after login/restore and StopSync on logout.
- [x] **2.2 Room list** (M1) — `RoomListService` all rooms → `ListDiff<RoomSummary>`
  (id, name, avatar, last message preview, timestamp, unread/highlight counts, is_dm,
  is_encrypted, tags, membership). Lazy range loading for virtualised list.
  Deviation: no end-to-end producer test (needs a sliding-sync mock). Known gap: with a text query, a room joining later with no cached display name stays hidden until the query changes (needs a room_info_notable_update arm).
- [x] **2.3 Filters & sorting** (M1) — unread, people, rooms, favourites, mentions,
  invites, low priority; sort by activity / A–Z; text filter.
  Deviation: `RoomSort::Name` NOT implemented: `entries_with_dynamic_adapters` hard-codes the sort (activity); needs a custom pipeline over `client.rooms_stream()`. Spaces are always excluded from the list; `All` includes invited and knocked rooms; `Mentions` also matches rooms marked unread (SDK formula).
- [x] **2.4 Room actions** (M1) — favourite/low-priority tags, mark read/unread,
  leave, forget.
  Note: mark read sends an unthreaded read receipt for the latest event (SDK clears the unread flag itself); falls back to clearing the flag when no latest event id.
- [x] **2.5 Invites** (M1) — accept/decline/decline+ignore inviter, invite preview
  (inviter, room info).
  Note: if ignoring the inviter fails, decline stops and reports the error (room not left).
- [ ] **2.6 Create room / DM** (M2) — name, topic, public/private/knock, encryption,
  alias; DM to user (reuse existing DM).
- [ ] **2.7 Join** (M2) — join by alias/ID/matrix.to link with via servers, knock,
  room preview for non-joined rooms.
- [ ] **2.8 Room directory** (M2) — public rooms search, server picker, pagination.
- [ ] **2.9 Members** (M2) — member list as `ListDiff<Member>` (power, membership,
  presence), invite users, kick/ban/unban with reason, user directory search.
- [ ] **2.10 Room settings: general** (M2) — name, topic, avatar, aliases (local +
  published, canonical), URL previews toggle.
- [ ] **2.11 Room settings: security** (M2) — join rules (incl. restricted to spaces),
  guest access, history visibility, enable encryption.
- [ ] **2.12 Roles & permissions** (M2) — power levels read/write, per-event-type
  defaults, privileged users, banned list.
- [ ] **2.13 Room notifications** (M2) — per-room mode (default/all/mentions/mute)
  through `NotificationSettings`.
- [ ] **2.14a Spaces: list & filter** (M2) — space list (top-level + nesting), filter
  room list by space, "Home" options (show all rooms).
- [ ] **2.14b Spaces: hierarchy** (M2) — space hierarchy browse (paginated), join rooms
  from hierarchy.
- [ ] **2.14c Spaces: manage** (M2) — add/remove child rooms, create space, space
  settings (reuses 2.10/2.11).
- [ ] **2.15 Room upgrade & tombstone** (M3) — upgrade room, follow tombstone, show
  predecessor link.
- [ ] **2.16 Pinned events** (M2) — list, pin/unpin.
- [ ] **2.17 Account notification rules** (M2) — push rules: global modes, keywords,
  mentions, per-type (DM/group/encrypted/calls/invites), email notifications toggle.
- [ ] **2.18 Moderation extras** (M3) — report room/user, server ACL view, bridges info
  (`m.bridge` state).
