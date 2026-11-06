# W9 — Integration, QA, releases (continuous)

Works on `main` in the root checkout (no `ws/` branch); merges `ws/*` branches there.

Owns `crates/app/`, `testing/e2e/`, `Cargo.lock` bumps, merges into `main`,
`plan/contract-requests/` arbitration.

- [ ] **9.1 App wiring** (M1) — `app` main: load config (W7), start `Core`, start
  platform services, run iced `App`, route platform events (deep link, tray click,
  notification click) into UI messages, graceful shutdown.
  W7 wiring notes (read the module docs): window state load/sanitise at start, save on
  change (7.7a); `platform::menu::install_event_handlers(menu_cb, tray_cb)` exactly once
  (muda keeps the first handler); AppMenu macOS-only, alive for the process, installed
  after the first `resumed`; MenuAction::Quit and TrayEvent::Quit quit unconditionally;
  LinuxTray (own GTK thread), WindowsTray on the event-loop thread, NoopTray on macOS;
  badges wrapped in Deduplicating (LauncherBadge via spawn_blocking, DockBadge main
  thread, TaskbarBadge COM on caller thread); ForwardedArgs from instance::acquire;
  secrets via system_store_with_fallback + PassphraseProvider (prompt UI from W6); tray
  and menu labels passed in translated by app (platform has no i18n; TrayLabels,
  MenuLabels; macOS finds Window/Help by title, so they must differ). Never put rfd or
  gtk in the hack crate.
  Done so far: `ui::host::Host` (window init, host events, geometry/unread/clipboard
  callbacks, close_to_tray); app does single instance (non-fatal), window state load + 500 ms
  debounced save, Linux launcher badge, Linux tray (`app` default feature `tray`; show/hide,
  quit, unread icon; close hides to tray when the tray started), clipboard images.
  Then: desktop notifications (core `rooms/notify.rs` → `RoomsEvt::Notification`, shown
  unless the window is focused on that room; click opens the room), deep links (room IDs via
  matrix.to / `matrix:`; aliases and users only logged), start-minimised and close-to-tray
  settings read at start (`settings::read_device_bool`).
  Left: Windows tray, tray/menu label i18n, monitor-aware `sanitise` (iced gives no monitor
  origin), macOS/Windows badges, macOS AppMenu, invite notifications (stripped invites have
  no event ID), notification avatars, encrypted-file secrets fallback (needs a passphrase
  prompt UI), fullscreen/zoom restore.
- [ ] **9.2 Merge train** (each milestone) — after any merge that touches `core/src/api/`,
  check every crate (core, platform, ui, gallery, app), not only the merged one: ui and
  gallery build `api` structs literally. Merge `ws/*` branches into `main` in order
  W1→W2→W3→W4→W7→W5→W6→W10, resolve conflicts, full `cargo test --workspace`, CI green on 3
  OSes.
- [x] **9.3 E2E harness** (M1) — `tools/e2e <test>` (starts `testing/` if needed, prints
  one line per test, log in `target/e2e.log`); tests driving `CoreHandle` against Synapse:
  login, send/receive encrypted message between two clients, verification, recovery.
  Tests in `testing/e2e/` (core `[[test]] e2e`, ignored by default), fresh users per run.
  Also covers OIDC client registration with MAS (browser step not driven). Found and fixed:
  the throwaway login client ran the SDK's encryption set-up (lost cross-signing keys,
  clashing one-time keys); MAS login rate limit lifted in `testing/mas-overrides.yaml`.
  Gap: on servers without MAS, the first cross-signing upload needs the password (UIA) and
  the persistent client restores without it, so it is not set up at login there.
- [x] **9.4 UI smoke tests** (M1) — iced headless test runner (`iced_test`) for login →
  room list → send message using fixtures.
  `crates/ui/tests/smoke.rs`: the whole `App` on a fake core (`CoreHandle::channel`); clicks
  and typing go through the simulator, core answers are fed as events. Fields are found by
  position (no labels/ids on the login form yet).
- [x] **9.5 Performance budget** (M1) — benchmarks: cold start < 1 s to cached room
  list, room switch < 100 ms, scroll 10k events at 60 fps, idle RAM < 200 MB with 500
  rooms. Tracked in CI as warnings.
  `tools/perf`: ui bench `crates/ui/benches/perf.rs` (also a CI job, warnings) and the e2e
  test `testing/e2e/perf.rs`. Results: cold start 282 ms, idle RSS 92 MB (core + test
  process, not the full app), room switch 0.6 ms, 10k open 5.3 ms, 10k scroll frame 1.6 ms
  (CPU side: layout, update, draw recording; GPU not measured). The bench keeps one renderer
  and widget cache across frames like the app; per-frame simulators cost ~30 ms and the first
  version's wheel did not scroll (up from the top), which made scrolling look 3x over budget.
- [ ] **9.6 Contract arbitration** (continuous) — process `plan/contract-requests/`,
  approve breaking changes, update all consumers.
- [ ] **9.7 Parity audit** (M2, M3) — go through element-web features (settings tabs,
  context menus, dialogs, labs flags) and list gaps as new tasks in the right W file.
- [ ] **9.8 Release** (each milestone) — changelog, version bump, tag → packaging
  workflow, smoke-install on the 3 OSes (VMs/CI runners).
- [ ] **9.9 Harness upkeep** (continuous) — when an agent deviates or wastes tokens
  the same way twice, fix the cause in `AGENTS.md`/`docs/` (keep them short: replace,
  don't append), keep `plan/ownership.txt` in sync with the W files.
