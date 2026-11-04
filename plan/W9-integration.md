# W9 — Integration, QA, releases (continuous)

Works on `main` in the root checkout (no `ws/` branch); merges `ws/*` branches there.

Owns `crates/app/`, `testing/e2e/`, `Cargo.lock` bumps, merges into `main`,
`plan/contract-requests/` arbitration.

- [ ] **9.1 App wiring** (M1) — `app` main: load config (W7), start `Core`, start
  platform services, run iced `App`, route platform events (deep link, tray click,
  notification click) into UI messages, graceful shutdown.
- [ ] **9.2 Merge train** (each milestone) — merge `ws/*` branches into `main` in order
  W1→W2→W3→W4→W7→W5→W6→W10, resolve conflicts, full `cargo test --workspace`, CI green on 3
  OSes.
- [ ] **9.3 E2E harness** (M1) — `tools/e2e <test>` (starts `testing/` if needed, prints
  one line per test, log in `target/e2e.log`); tests driving `CoreHandle` against Synapse:
  login, send/receive encrypted message between two clients, verification, recovery.
- [ ] **9.4 UI smoke tests** (M1) — iced headless test runner (`iced_test`) for login →
  room list → send message using fixtures.
- [ ] **9.5 Performance budget** (M1) — benchmarks: cold start < 1 s to cached room
  list, room switch < 100 ms, scroll 10k events at 60 fps, idle RAM < 200 MB with 500
  rooms. Tracked in CI as warnings.
- [ ] **9.6 Contract arbitration** (continuous) — process `plan/contract-requests/`,
  approve breaking changes, update all consumers.
- [ ] **9.7 Parity audit** (M2, M3) — go through element-web features (settings tabs,
  context menus, dialogs, labs flags) and list gaps as new tasks in the right W file.
- [ ] **9.8 Release** (each milestone) — changelog, version bump, tag → packaging
  workflow, smoke-install on the 3 OSes (VMs/CI runners).
- [ ] **9.9 Harness upkeep** (continuous) — when an agent deviates or wastes tokens
  the same way twice, fix the cause in `AGENTS.md`/`docs/` (keep them short: replace,
  don't append), keep `plan/ownership.txt` in sync with the W files.
