# Lattice (element-rust) — master plan

Native Matrix client in Rust (iced) for Windows, macOS, Linux, aiming at **feature parity
with Element Desktop**, without Electron or any web view.

We do not port element-web's TypeScript. Protocol, sync and E2EE come from
`matrix-rust-sdk` (`matrix-sdk` + `matrix-sdk-ui`, the engine of Element X). We write the
glue, the native UI and the desktop platform layer. element-web
(github.com/element-hq/element-web) is a UX/feature reference only.

## Stack

| Concern | Crate |
|---|---|
| Matrix, sync, E2EE | `matrix-sdk` (`e2e-encryption`, `sqlite`, `sso-login`; OIDC is now the `oauth` API in recent versions: W0.1 checks every feature name), `matrix-sdk-ui` (`SyncService`, `RoomListService`, `Timeline`) |
| UI | `iced` (+ `iced_aw` only if needed), `iced_test` for headless UI tests |
| Async | `tokio` |
| Rich text composer | `wysiwyg` (matrix-org/matrix-rich-text-editor core, Rust) |
| Markdown / HTML | `pulldown-cmark`, `ammonia`, `html5ever` |
| Code highlight | `syntect` |
| Encrypted search | `matrix-sdk` `experimental-search` (`matrix-sdk-search`: tantivy, encrypted index; seshat can't share our dependency graph) |
| Images / blurhash | `image`, `blurhash` |
| Audio (voice msgs) | `cpal`, `opus`, `symphonia` |
| Calls | `livekit` Rust SDK (MatrixRTC), `webrtc` for legacy 1:1 |
| Secrets | `keyring` |
| Paths | `directories` |
| Notifications | `notify-rust` (+ `mac-notification-sys`, `winrt-notification` through it) |
| Tray | `tray-icon`, `muda` (menus) |
| Spellcheck | `spellbook` (pure Rust, reads hunspell dicts) |
| i18n | `fluent` + script importing element-web translation JSON |
| Autostart / single instance / deep links | `auto-launch`, `single-instance`, OS URL scheme registration via packager |
| Updates | `self_update` / `cargo-packager-updater` |
| Packaging | `cargo-packager`: .msi/.exe (NSIS), .dmg/.app, .deb/.rpm/.AppImage (+ Flatpak manifest) |

Server requirement: simplified sliding sync (Synapse ≥ 1.114, matrix.org OK). Legacy
`/sync` fallback is out of scope.

## Repository layout (created by W0)

Crates and top-level folders: see `AGENTS.md`. Also: `i18n/en/<ws>.ftl` (strings, one
file per UI workstream), `packaging/` (icons, packager config, flatpak), `testing/`
(docker Synapse + MAS, seed, e2e), `tools/` (agent tools and hooks).

## The contract (keeps every agent's context small)

`crates/core/src/api/mod.rs` defines:

```rust
pub enum Command { Session(SessionCmd), Rooms(RoomsCmd), Timeline(TimelineCmd),
                   Crypto(CryptoCmd), Media(MediaCmd), Settings(SettingsCmd),
                   Search(SearchCmd), Calls(CallsCmd), Extras(ExtrasCmd) }
pub enum Event   { Session(SessionEvt), Rooms(RoomsEvt), Timeline(TimelineEvt), ... }
pub struct CoreHandle { /* send(Command), subscribe() -> Receiver<Event> */ }
```

Each sub-enum and its view-model structs live in `api/<area>.rs`, **owned by one
workstream**. Rules:

- Only the owner edits its `api/<area>.rs`. Additions are append-only; renames/removals
  need the integrator (W9) to update consumers in the same change.
- View-models are plain data (`Clone`, `Debug`, `serde`), never `matrix_sdk` types, so
  `ui` never depends on `matrix-sdk`.
- IDs are newtype strings (`RoomId(String)`, `EventId(String)`, `UserId(String)`).
- UI workstreams may request contract additions by adding one file per request in
  `plan/contract-requests/<ws>-<n>.md` (one file each, so parallel branches never
  conflict); the owner implements it.
- List diffs never go through the global broadcast (a lagging receiver silently drops
  diffs and corrupts the list): each list (room list, a timeline, members) is its own
  bounded `mpsc` stream; on overflow the core sends `Reset`.

## Workstreams (one orchestrator each)

| ID | File | Owns | Starts after |
|---|---|---|---|
| W0 | `W0-foundation.md` | workspace, contract skeleton, CI, test infra | — (blocking) |
| W1 | `W1-session.md` | `core/src/session`, `api/session.rs` | W0 |
| W2 | `W2-rooms.md` | `core/src/rooms`, `api/rooms.rs` | W0 |
| W3 | `W3-timeline.md` | `core/src/timeline`, `core/src/media`, `api/timeline.rs`, `api/media.rs` | W0 |
| W4 | `W4-crypto.md` | `core/src/crypto`, `core/src/search`, `api/crypto.rs`, `api/search.rs` | W0 |
| W5 | `W5-ui-foundation.md` | `ui/src/theme`, `ui/src/widgets`, `ui/src/i18n`, `gallery/` | W0 |
| W6 | `W6-ui-screens.md` | `ui/src/app.rs`, `ui/src/screens/*` | W5 5.1–5.3c (per-task needs in W6) |
| W7 | `W7-platform.md` | `platform/`, `packaging/`, `core/src/settings`, `api/settings.rs` | W0 |
| W8 | `W8-calls.md` | `core/src/calls`, `api/calls.rs`, `ui/src/screens/call` | M2 |
| W9 | `W9-integration.md` | `app/`, `testing/e2e`, merges, releases | W0, then continuous |
| W10 | `W10-mods.md` | `core/src/extras`, `api/extras.rs`, `ui/src/screens/extras` | per-task `Needs:` lines (10.1 after W7.3) |

W1–W5 and W7 run fully in parallel. W6 starts when W5 has merged 5.1–5.3c.
W10 (native mods) plugs into W6 screens only through the W0.7 extension points.

## Milestones

- **M1 — daily driver**: login (password/SSO/OIDC), session restore, E2EE with
  verification + recovery, room list, timeline (text, replies, edits, reactions, images),
  composer, desktop notifications, tray, installers for 3 OSes.
- **M2 — messaging parity + native mods (W10)**: all message types, threads, spaces, search, invites/room
  creation, room & user settings, voice messages, polls, location, rich text editor,
  autocomplete, slash commands, i18n.
- **M3 — full parity**: every settings tab, admin/moderation, sessions manager, device
  QR login, high-contrast/custom themes, accessibility, auto-update, Flatpak.
- **M4 — calls**: 1:1 and group calls (Element Call / MatrixRTC), screen share.

Every task in the W files is tagged with its milestone. Orchestrators do M1 tasks first.

## Harness (how agents work)

See the doc index in `AGENTS.md`. Orchestrators follow `docs/roles/orchestrator.md`.
Guards: the edit hook and `tools/check-ownership` enforce `plan/ownership.txt` (D19).
Haiku subagents stay under 100k tokens: a task touches ≤ 6 files and ≤ ~800 lines; if a
subagent hits the limit, the orchestrator splits the task, never raises the budget.

## Known risks

- iced text input / IME / accessibility are weaker than browsers → W5 owns a custom
  composer widget and tracks a11y (AccessKit) progress; fallback is documented there.
- `matrix-sdk` API churns: versions pinned in workspace; one bump at a time, owned by W9.
- Calls (W8) are the largest unknown; they are isolated so the rest ships without them.
- Widgets/integration managers/Jitsi need a web view: **out of scope** (documented
  non-parity), as are analytics (PostHog) and legacy `/sync`.
