# Classic /sync fallback (old homeservers) — plan 2026-12-14 (opus-planner, session 01a273b6-9607)


## Goal
Lattice must work on servers without simplified sliding sync (SSS) without bolting anything onto the SSS path. A sync-backend seam in core puts SSS and classic `/sync` behind one interface, and one room list pipeline, shared by both backends, feeds the same `ListDiff` streams. The work comes in two phases: first the refactor, with SSS only and behaviour unchanged, fully tested; then the classic backend.

## What the design rests on (SDK 0.19.1, read in the source)
- **The room list data does not come from sliding sync.** `RoomListService`'s room list (`entries_with_dynamic_adapters`) is only `client.rooms_stream()` plus `room_info_notable_update_receiver`, then filter, sort and a page limit (`ui/room_list_service/room_list.rs:125-190`). Classic sync feeds both.
- **The sliding-sync-only parts of `RoomListService` are loading state and paging.**
  - `add_one_page` does nothing without the server's room count (`room_list.rs:356`).
  - `loading_state` stays `NotLoaded` if its sliding sync never runs.
  - So the room list should be built on the client, not on `RoomListService`.
- **Our room list code can live without `RoomListService`.** The SDK's filter and sort functions are public (`room_list_service::{filters,sorters}`, `RoomListItem: From<Room>`), and SSS mode still downloads every room: the list switches to growing mode (`state.rs:171`).
- **`Client::sync_once` (`client/mod.rs:3182`) already does the hard parts.**
  - It saves and reuses the sync token (base `client.rs:654,819`).
  - It handles E2EE: to-device events, device lists, one-time key counts, and sends pending crypto requests before and after each request.
  - It feeds the event cache, the room-info updates and `LatestEvents` (`sync.rs:154`, only once the event cache is subscribed).
  - Typing, receipts, account data and `register_notification_handler` all work under classic sync. Timeline, `/hierarchy` and spaces only use the event cache and REST.
  - Only our `media/url_preview.rs` calls the v1 authenticated endpoint directly; the SDK falls back elsewhere (`media.rs:625,820`).
  - Old servers ignore the `use_state_after` parameter, and the base client handles the old `state` field (`sync_v2.rs:300`).
- **There is no minimum spec version to enforce:** ruma still has the r0 paths.

## Target architecture (`crates/core/src/rooms/sync/`)
- **`backend.rs`:** a closed `enum SyncBackend { Sliding(SlidingBackend), Classic(ClassicBackend) }`. It is an enum, not a trait object, because async traits can't be used through `dyn` without a new dependency.
  - Methods: `mode()`, `start()`, `stop()`, `phases()` (Idle, Running, Offline, Error), `responses()` (one item per sync response), `set_focus_rooms(&[RoomId])`.
  - `set_focus_rooms` sets the SSS room subscriptions for the rooms with an open timeline. In classic mode it does nothing, since every room syncs anyway.
- **`supervisor.rs`:** today's `run_status`, `Health` and server probes, moved as they are. They already take plain streams, so they don't depend on the backend.
- **`lifecycle.rs`:** `start`, `stop` and `watch_client` with the existing install-race logic.
  - A backend-neutral setup runs before any backend starts: `event_cache().subscribe()`, which the classic backend relies on for latest events.
  - It publishes `SyncStatus`.
- **`sliding.rs`:** wraps `SyncService`. Today's `responses()` (from `RoomListService` state) and `follow_timeline_rooms` move here.
- **`classic.rs`** (phase 2): a spawned loop of `sync_once`.
  - `Ok` gives a response beat and `Running`. `Err` gives `Error` and ends the loop; the supervisor's backoff restarts it. `stop` aborts the loop.
  - Filter, sent inline: lazy-load members, timeline limit 20, thread unread counts on, presence off (as with SSS).
  - The first request without a token gets a long timeout. Synapse answers an initial sync at once, and the HTTP timeout is base + timeout, so a slow server isn't retried in a loop.
  - `crypto/wake.rs` still works as it is: `sync_once` sends pending crypto requests on each pass. Only its doc comment changes.
- **`mode.rs`** (phase 2): `detect(&Client) -> SyncMode`, run at every start (login, restore, wake from sleep, client change).
  - It fetches `/versions` fresh, falling back to the SDK's cached copy. SSS is chosen when `features` contains `Msc4186`.
  - The last mode is saved with `state_store().set_custom_value("lattice.sync_mode")`. A switch to classic starts without a token, so no stale token is used.
  - `/versions` unreadable with no saved mode: SSS.
  - Test override: env var `LATTICE_SYNC_MODE`.
  - A server upgraded later is picked up at the next start.
- **Room list pipeline, shared by both backends: `rooms/room_list/feed.rs`.**
  - `RoomFeed::new(client)` builds the list from `client.rooms_stream()` plus room-info updates (Set diffs), then the SDK's filters and sorters, then our own page limit. Paging is counted on the local rooms, so `LoadMoreRooms` works in both modes.
  - The controller offers `set_filter`, `add_one_page` and `reset_to_one_page`.
  - The producer in `room_list.rs` depends on the client and a `RoomsState.synced: watch<bool>`, set by the supervisor on the first response for each client. `RoomListLoaded` comes from that flag. `RoomListService` stays inside the SSS backend only.
- **Contract and ui changes (small, deliberate):**
  - `api::rooms::SyncMode { Sliding, Classic }` and `RoomsEvt::SyncMode`, emitted on start.
  - `ServerInfo.sliding_sync: bool`.
  - In the ui: Settings › About shows the sync mode, and sign-in shows a short "compatibility mode, some features limited" note. A gallery fixture covers it.

## Order and lanes (at most 3 at once)
**Phase 1 is the seam with SSS only, behaviour unchanged.** It must be merged and pass a drive smoke test before phase 2.

| id | files | model | depends on | acceptance |
|---|---|---|---|---|
| R1 seam | split `rooms/sync.rs` into `sync/{mod,backend,supervisor,lifecycle,sliding}.rs`; `rooms/state.rs` (`Arc<SyncBackend>`, `synced`); `rooms/mod.rs`; move `sync/tests.rs` | opus | – | All existing sync tests green, unchanged apart from moves. New tests: `synced` flips on the first response and resets on client change; `set_focus_rooms` reaches the SSS room subscriptions. |
| R2a feed | new `rooms/room_list/feed.rs` and its tests | opus | W9 dependency (decision 1) | Filtering, sorting (local latest event, then recency, then name), notable-update Set diffs, paging past 50, filter reset. Same output as `RoomListService` on a fixture. Runs in parallel with R1. |
| R2b wiring | `rooms/room_list.rs`, `rooms/room_list/tests.rs` | haiku (high) | R1, R2a | Existing room-list tests green with the producer on `RoomFeed`. No `RoomListService` left in `room_list.rs`. |
| G1 gate | – | lead + haiku | R1–R2b | `tools/check -p core`, then a drive smoke on the current stack: sign-in, list, filters, spaces, paging, open room. |

**Phase 2: classic backend and the surrounding lanes.**

| id | files | model | depends on | acceptance |
|---|---|---|---|---|
| C1 classic + detection | `sync/{classic,mode}.rs`, `backend.rs` (variant), `lifecycle.rs` (choice), tests | opus | G1 | Mock server: detection with and without msc4186; saved mode and switch without a token; Connecting→Running; 500→backoff→restart; stop gives Idle; second request carries `since`; first request uses the long timeout. |
| C2 preview | `media/url_preview.rs` (use `client.media().get_media_preview`) | haiku | – (any time) | Without v1.11 it calls `/media/v3/preview_url`; with v1.11 it calls v1. |
| C3 test infra | `testing/docker-compose.yml` (profile `legacy`: `matrixdotorg/synapse:v1.88.0`, sqlite, no MAS, port 8018, shared-secret registration), `testing/{setup,seed}-legacy.sh`, `tools/drive` and `drive_client.py` (password login, `--hs`), `docs/testing.md` | haiku | – (any time) | `--profile legacy up`; drive signs in on 8018; seeding (room, DM, space, encrypted room, invite) can run twice safely. |
| C4 contract + ui | `api/rooms/*` (`SyncMode`, event), `api/session.rs` (`ServerInfo.sliding_sync`), `session/server_info.rs`, ui About and sign-in note, gallery | haiku | C1 (the event); contract part may come earlier | ui and gallery checks green; screenshots of both modes. |
| C5 classic coverage | `room_list/tests.rs`, `space_list` tests, `notify` tests (classic-mode cases with `mock_sync`) | haiku | C1 | Joined, invite, DM, favourite and low-priority filters; server unread counts; more than 50 rooms; space scope; notifications. |
| C6 docs | `docs/decisions.md` (amend D3: SSS preferred, classic fallback through the seam), `plan/sdk-notes/rooms.md`, `README.md:74`, `plan/00-overview.md:35`, `crypto/wake.rs` doc comment | haiku | C1 | Read by the lead. |
| C7 live QA | `plan/live-qa/` | haiku | C1–C5 | On 1.88: sign-in, list, encrypted send/receive, DM verification. Then Em's server, compared with Element Web. |

Parallel sets: in phase 1, R1 and R2a, with C2 and C3 alongside. In phase 2, C1 first; then C4, C5 and C6.

## What classic mode drops for 1.0 (release notes)
- Rooms without a latest event, often invites, sort by name after the active rooms; there is no server recency stamp.
- The first sync is slower and uses more bandwidth on large accounts.
- No thread-subscription catch-up.
- These depend on the server, not on Lattice:
  - OIDC, MAS and QR login.
  - Delayed events: no automatic call leave on a crash (already tolerated).
  - Authenticated media (the SDK falls back).
  - MatrixRTC calls when the server has no LiveKit focus. Classic 1:1 calls still work.

## Open decisions for Em (my recommendation in bold)
1. **W9 adds `eyeball-im-util` to core, pinned to the version already in `Cargo.lock`.** It is already compiled because `matrix-sdk-ui` uses it, and it gives the filter, sort and page-limit adapters. The alternative is our own diff code: more code, more risk.
2. `/versions` unreadable with no saved mode: **use SSS and re-check at the next start**.
3. Test override: **env var `LATTICE_SYNC_MODE`, read in core** (`docs/rules/core.md` not checked; move it to the app crate if a rule forbids env reads in core).
4. Show the mode in the UI: **yes, in About plus the sign-in note (C4)**. No hard block on old servers.

## Risks
- `RoomFeed` must match `RoomListService`'s room list exactly: the order of room-info updates, and the reset when a filter is set. R2a's fixture comparison and G1 cover this.
- Initial sync on large accounts on an old Synapse can take minutes.
- Lists of 1000+ rooms in classic mode could cost UI performance.
- A stale token after a mode switch (handled by starting without a token).
- To confirm in C7: that Synapse 1.88 answers a request without `since` immediately.

## Estimate
| Phase | Lanes | Wall-clock |
|---|---|---|
| Phase 1 | R1 about 1 day (opus), R2a 1 day (opus), R2b plus gate 0.5 day | about 2 days |
| Phase 2 | C1 1.5 days (opus), C3 0.5–1 day, C4 0.5 day, C5 0.5 day, C2 and C6 0.5 day, C7 0.5–1 day | about 3 days |

About 5 days wall-clock, about 7 dev-days in total.

## Em's decisions (2026-12-14)
1. eyeball-im-util added to core (done, 310ed7b2, version pinned =0.11.0 as in the lock).
2. `/versions` unreadable and no saved mode: SSS, re-check at the next start.
3. Test override `LATTICE_SYNC_MODE` (sliding|classic) read in core.
4. NOTHING shown about the mode: fully transparent. Instead, features the server can't provide are hidden (not greyed, not erroring). C4 becomes "capability flags": core::api exposes what the server supports (e.g. sliding sync, thread subscriptions, delayed events/MatrixRTC focus, QR login, OIDC) and the ui hides the matching entries. No About line, no sign-in note.
5. Lanes run on `opencode-go/muse-ember-1.1-free:max` (implementers and orchestrators); Opus only plans and reviews.
