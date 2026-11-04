# W0 — Foundation (blocking, sequential)

Goal: everything other workstreams need to start in parallel without touching each
other's files. Run by one lead session **on `main` in the root checkout** (no `ws/`
branch, so the ownership hook doesn't apply). The lead may brief Haiku implementers
for parts of a task, but splits 0.1/0.2 itself (they exceed one Haiku run).
After W0 every file it created belongs to the workstream in `plan/ownership.txt`;
shared skeleton files (`Cargo.toml`s, `core/src/lib.rs`, `core/src/ports.rs`,
`core/src/api/mod.rs`, `ui/src/lib.rs`, `ui/src/extensions/mod.rs`, gallery `mod.rs`
roots) belong to W9; `ui/src/app.rs` and `ui/src/screens/mod.rs` belong to W6.

- [x] **0.1 Repo + workspace** (M1) — `git init`, workspace `Cargo.toml` pinning the
  **union of every crate named in the overview stack and in all W files** (incl. `rqrr`,
  `nokhwa`, `xcap`, `dark-light`, `rfd`, `arboard`, `open`, `rustls-platform-verifier`,
  `rusqlite` with `bundled-sqlcipher`, `thiserror`, `anyhow`, `tracing`,
  `tracing-appender`, `iced_test`; emoji data as a build-time JSON file, not a crate,
  `reqwest` (rustls), `serde`/`serde_json`, `criterion`), resolve latest compatible
  versions once, `cargo fetch` (0.8 reads the sources), commit `Cargo.lock`. Check every feature name
  exists at the pinned version (matrix-sdk OIDC is now `oauth`). Crates `brand core ui
  platform app gallery`, each `Cargo.toml` **pre-declaring every workspace dep that
  crate's workstreams will use** (`workspace = true`; heavy ones optional behind
  features, D12), so no workstream edits a `Cargo.toml`. `brand`: `APP_NAME`, `APP_ID`,
  `APP_SCHEME` (D17). `[workspace.lints]`: `unsafe_code = "deny"` (allowed in
  `platform`), clippy `unwrap_used`/`expect_used = "deny"` (`clippy.toml`:
  allowed in tests). `rust-toolchain.toml`, `.cargo/config.toml` (sccache wrapper, mold
  on Linux, D13; install steps in `CONTRIBUTING.md`), tracing log setup with rotation.
  Done: `cargo build --workspace` passes, `tools/check -p core` prints OK.
    Deviations: matrix-sdk 0.19.1 has no `oauth`/`qr-login` feature (OAuth is always on;
    QR login = `qrcode`). `seshat` 6.0.1 left out: it pins `serde =1.0.118`,
    `serde_json =1.0.61`, rusqlite 0.31 (second `links = "sqlite3"`), so it can't share a
    graph with matrix-sdk; replaced by matrix-sdk `experimental-search` (D21, core feature
    `search-index`). `scap` dropped (old cpal, `links =
    "alsa"` clash), W8.5 uses `xcap`. `rusqlite` pinned to 0.40 (matrix-sdk-sqlite's).
    `wysiwyg` is a git dep (tag 2.37.9, not on crates.io). Package `core` has lib name
    `lattice_core` (a crate can't be called `core`), so code says `lattice_core::api`.
    Opt-in features needing system libs (not built by default): platform `tray`,
    `audio`, `camera`, `screen-capture`, `updater`; ui `video`, `aw`; core `calls`,
    `voip-legacy`. Log setup: `platform::logging::init`.
- [x] **0.2 Contract skeleton** (M1) — `core/src/api/{mod,session,rooms,timeline,media,
  crypto,search,settings,calls,extras}.rs` with the `Command`/`Event` enums, `CoreHandle`
  (tokio mpsc in, broadcast out for small events, one bounded stream per list, D6), ID
  newtypes, `RequestId`, `Event::Error { area, request, kind }` with `ErrorKind`, and
  `ListDiff<T>` mirroring matrix-sdk-ui `VectorDiff` exactly: `Append(Vec<T>)`, `Clear`,
  `PushFront(T)`, `PushBack(T)`, `PopFront`, `PopBack`, `Insert{index,value}`,
  `Set{index,value}`, `Remove{index}`, `Truncate{length}`, `Reset(Vec<T>)`. One
  placeholder variant per area. **List subscriptions**: `CoreHandle::subscribe_list::<T>(
  ListKey) -> ListStream<T>` (`ListKey` = `RoomList`, `Timeline(RoomId)`,
  `Members(RoomId)`, …; bounded channel, `Reset` sent first and after any overflow;
  dropping the stream unsubscribes). **Ports** in `core/src/ports.rs`: `trait
  SecretStore` (get/set/delete), `trait UrlOpener`, data/cache dir paths in `CoreConfig`;
  `core::test_util::MemorySecrets`. `platform` implements the traits, `app` injects them,
  so `core` never depends on `platform`. Done: doc comments on every type, a unit test
  round-trips a Command through `CoreHandle` to a stub, `ListDiff::apply` tested.
    Notes: placeholder per area = `Ping { request }` → `Pong { request }`; `ErrorKind::
    RateLimited { retry_after_ms }`, `Other(String)`; extra IDs `DeviceId`, `RoomAlias`,
    `MxcUri`; `CoreHandle::channel()` returns the core side (`CoreEndpoint`) so tests and
    the gallery can fake a core; `CoreHandle::closed()` (the broadcast never closes);
    `SecretStore` is blocking (call via `spawn_blocking`); `test_util` always compiled.
- [x] **0.3 Core runtime** (M1) — `core/src/lib.rs`: `Core::start(config) -> CoreHandle`,
  dispatch loop routing each `Command` area to a `trait AreaHandler` impl in
  `core/src/<area>/mod.rs` (empty impls, all 9 areas: session, rooms, timeline, media,
  crypto, search, settings, calls, extras), so workstreams fill their handler without
  touching `lib.rs`. Signature: `async fn handle(&self, cmd: <Area>Cmd, ctx: &CoreCtx)`;
  `CoreCtx` gives the current `matrix_sdk::Client` (if logged in), the ports, the event
  sender and the list-stream registry. Internal taps: `ctx.taps()` broadcast of decrypted
  `m.room.message` and `m.room.redaction` events seen by sync (filled by W3.20). `core::test_util` with an
  `await_event(timeout, predicate)` helper. Done: dispatch test.
    Notes: `AreaHandler` has an associated `Cmd` and a default `subscribe_list`;
    producers run through `ctx.lists()` (`ListRegistry`, cancelled on shutdown); taps are
    `ctx::Tap` (Message/Redaction, plain data); client via `ctx.client()`/`set_client`.
- [x] **0.3b Platform skeleton** (M1) — `platform::secrets` (keyring impl of
  `SecretStore` + Linux fallback stub), `platform::open` (`UrlOpener`),
  `platform::paths` (data/cache/log dirs), wired in `app`. Done: `app` starts core with
  real ports; unit test with `MemorySecrets`.
    Notes: `SystemOpener` only opens http/https/mailto; no keyring backend →
    `UnavailableSecrets` stub (W7.3 replaces it); `brand::ORG_QUALIFIER`/`ORG_NAME` added.
- [x] **0.4 UI shell skeleton** (M1) — `ui` crate: `App` (iced `application`) in
  `ui/src/app.rs` with a `Screen` enum and `Message` enum that **already contain every
  screen module** (`screens/{auth,shell,room_list,room,…,call,extras}/mod.rs` as empty
  stubs), subscription bridging `CoreHandle` events. `i18n/en/<ws>.ftl` stub per
  workstream (w5, w6, w8, w10) and a minimal English-only `t!("key")` macro that loads
  them all (W5.11 later adds languages, runtime switch and RTL behind the same macro). `app` binary opens an
  empty window. `gallery` binary with `registry.rs` collecting
  `pages::{widgets,screens,call,extras}::all()` (one stub `mod.rs` each) and
  `fixtures/{widgets,screens,call,extras}/`. Done: both binaries start.
    Notes: 18 screen stubs (incl. `server_info` for W5.1); `App` bridges core events
    (lagged events skipped) and `CoreHandle::closed()` → `Message::CoreStopped`; `t!` =
    `ui::t!`, English bundle from `i18n/en/*.ftl`; `theme`/`widgets` mod stubs for W5.
    Gallery `Page { name, fixtures, build }` + `PageView`, `--page/--fixture` CLI; its
    dev labels are plain strings (not `t!`).
- [x] **0.5 CI** (M1) — GitHub Actions: fmt, clippy `-D warnings`, test on ubuntu/windows/
  macos, sccache cache, `tools/check-ownership` on PRs from `ws/*`. Linux deps
  (`libxkbcommon`, `libdbus`, `libsecret`…) documented in `CONTRIBUTING.md`.
    Notes: not run on GitHub yet (no remote). Linux job also lints `platform` with
    `tray,audio`. Ownership job checks out `$GITHUB_HEAD_REF` (the script needs a branch).
- [x] **0.6 Test infra** (M1) — `testing/docker-compose.yml` (Synapse with simplified
  sliding sync + MAS for OIDC), `testing/seed.sh` (create users alice/bob, a few rooms,
  encrypted DM), `testing/README.md`. Done: `docker compose up` + seed works locally.
    Notes: run `./setup.sh` first (generates keys/secrets into git-ignored `data/`);
    nginx on :8008 routes legacy login/logout/refresh to MAS (password login) and the rest
    to Synapse. Pinned Synapse v1.164.2, MAS 1.28.0. Verified from scratch: seed, password
    login, OIDC metadata (issuer `http://localhost:8080/`), simplified sliding sync.
- [x] **0.7 UI extension points** (M1) — `ui/src/extensions/mod.rs`: registry types that
  W6 screens query: room context menu items, message context menu items, space-bar
  slots, settings tabs, composer buttons, composer decoration providers, room-list
  sections/filters, timeline tile overlays (e.g. redacted tile content). Each entry is a trait object:
  `fn view(&self, ctx: &ExtCtx, target: &<Target>) -> Option<Element<Message>>` (target =
  `RoomSummary`, `TimelineItem`, …); `ExtCtx` gives read access to the contributor's own
  UI state (e.g. W10's `ExtrasState`, updated from `ExtrasEvt`). Entries come from one file per contributor, `ui/src/extensions/{w6,w7,w8,w10}.rs` (stubs), each
  owned by its workstream. Done: each registry has a doc comment and a test with a dummy
  entry.
    Notes: targets carry IDs only (`RoomTarget { room }`, `MessageTarget { room, event }`,
    `TileTarget { room, event, redacted }`, …): `RoomSummary`/`TimelineItem` don't exist yet;
    entries look up the rest in their own state via `ExtCtx { extras, call }`. Adding
    fields to a target later is a W9 change.
- [x] **0.8 SDK notes** (M1) — for the pinned `matrix-sdk`/`matrix-sdk-ui`, write
  `plan/sdk-notes/{session,rooms,timeline,media,crypto,search,notifications,settings,
  calls}.md`: exact signatures, feature flags, pitfalls, ≤ 300 lines each. One Haiku per
  file, briefed with the **list of symbols** to document (taken from the W file's
  tasks) and the source path of each, so it reads only those items, never whole
  modules. Done: every symbol has a signature and a one-line usage note.
    Notes: 9 files, 134–300 lines. Every `fn` in their signature blocks checked to exist in
    the 0.19.1 / livekit sources (426 names). Names missing in 0.19.1 are written as such,
    with the alternative. Found while writing them, fixed in 0.1's manifests: `search-index`
    also enables `matrix-sdk-ui/experimental-search` + optional `matrix-sdk-search`; core
    gets `matrix-sdk-base` for `matrix_sdk_base::crypto::{TrustRequirement, …}` (not
    re-exported by matrix-sdk). `ruma` is `matrix_sdk::ruma`.
- [x] **0.9 Reference slice** (M1) — one complete core feature to copy: "server info"
  (`SessionCmd::FetchServerInfo` → handler in `core/src/session/server_info.rs` with
  `MatrixMockServer` tests → `SessionEvt::ServerInfo` with versions and login flows).
  The UI half (screen + gallery page + `tools/ui-dump` test) is W5.1's first page.
  Done: matches `docs/rules/core.md`.
    Notes: `SessionCmd::FetchServerInfo { request, server }` → `SessionEvt::ServerInfo {
    request, info: ServerInfo { homeserver_url, versions, login_flows } }` or `Event::Error`;
    `session/error.rs` maps to `ErrorKind`. `wiremock` added as core dev-dep for endpoints
    MatrixMockServer has no `mock_*` for (here `GET /login`).
- [x] **0.10 Worktrees** (M1) — commit W0 on `main`, then create branches
  `ws/w1-session` … `ws/w10-mods` (except W9, which works on `main` in the root
  checkout) from it, one worktree each (`../lattice-w<n>`), and
  `plan/contract-requests/README.md` (request format).
    Notes: branches `ws/w1-session`, `ws/w2-rooms`, `ws/w3-timeline`, `ws/w4-crypto`,
    `ws/w5-ui-foundation`, `ws/w6-ui-screens`, `ws/w7-platform`, `ws/w8-calls`, `ws/w10-mods`;
    each worktree links `reference` to the main checkout's copy (one element-web
    checkout, excluded via `.git/info/exclude`).
- [x] **0.11 Harness check** (M1) — run `tools/fetch-reference`, `tools/check` on each
  crate, the ownership hook in the `ws/w2` worktree (owned file passes, `Cargo.toml` and
  the main checkout are blocked), `tools/check-ownership`, and one dry-run brief with
  `haiku-implementer` on a trivial task; fix the docs wherever the agent hesitated or
  read more than the brief. Note its token usage here.
    Result: fetch-reference OK (2.5 s, already present); tools/check OK on the 6 crates;
    hook in ws/w2: owned file, own api file and contract request pass; Cargo.toml, another
    area, the main checkout and another worktree are blocked; check-ownership catches a
    Bash-written Cargo.toml. Dry run (W2 Ping test): passed, first check in a fresh worktree
    2 min 9 s (sccache warm), ~24k tokens (report turn; the first turn's count was lost in
    a session crash). Docs fixed from its feedback: brief template gives line ranges and the
    type files, test names `<behaviour>_<condition>`, 5 s test timeout, filter semantics in
    docs/testing.md, orchestrator reruns the check when an implementer is interrupted.
