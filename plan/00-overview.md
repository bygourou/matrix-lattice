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

Server requirement: none beyond a Matrix server. Simplified sliding sync (Synapse ≥ 1.114,
matrix.org OK) is preferred; servers without it use the classic `/sync` fallback (D3).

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

## Workstreams

W0-W7 (foundation, session, rooms, timeline, crypto, UI foundation, UI screens, platform)
and W10 (native mods) are done and their task files are retired (git history keeps them).
Live lanes, one orchestrator each (features in `plan/features.md`):

| ID | File | Owns |
|---|---|---|
| W8 | `W8-calls.md` | `core/src/calls`, `api/calls.rs`, `ui/src/screens/call`, `testing/` call stack |
| W10 | `features.md` | `core/src/extras`, `api/extras.rs`, `ui/src/screens/extras` (native mods; done, area kept for follow-ups) |
| W11 | `features.md`, `W11-ux-checklist.md` | feature lane: one vertical slice at a time (core + ui + gallery) |
| W12 | `open-points.md` | refactor lane: splits oversized files into modules (`tools/split-module.py`) |
| W9 | `open-points.md` | integration on `main`: merges, `Cargo.toml`, tools, decisions, backlog |

Everything not done yet (carried-over tasks, gaps, decisions needed from Em, manual tests)
is in `plan/open-points.md`.

## Milestones

M1 daily driver, M2 messaging parity + native mods, M3 full parity (accessibility, multi-
account, auto-update, Flatpak), M4 calls (W8). M1 and M2 are done; see `open-points.md`.

## Harness (how agents work)

See the doc index in `AGENTS.md`. Orchestrators follow `docs/roles/orchestrator.md`.
Guards: `tools/hooks/guard-cargo` blocks direct cargo. The ownership guard was removed (D35): one lead schedules lanes.
Haiku subagents stay under 100k tokens: a task touches ≤ 6 files and ≤ ~800 lines; if a
subagent hits the limit, the orchestrator splits the task, never raises the budget.

## Known risks

- iced text input / IME / accessibility are weaker than browsers → W5 owns a custom
  composer widget and tracks a11y (AccessKit) progress; fallback is documented there.
- `matrix-sdk` API churns: versions pinned in workspace; one bump at a time, owned by W9.
- Calls (W8) are the largest unknown; they are isolated so the rest ships without them.
- Widgets/integration managers/Jitsi need a web view: **out of scope** (documented
  non-parity), as are analytics (PostHog).
