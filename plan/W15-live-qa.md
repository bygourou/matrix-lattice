# W15 — live QA: agents drive the real app

Goal: a haiku agent can run the real Lattice (real cores, local Synapse/MAS/LiveKit of `testing/`) with no window,
click/type/read/screenshot it from bash, and run a QA campaign per area. Branch `ws/w15-drive`, worktree
`~/Desktop/lattice-w15`. Format: `plan/FORMAT.md`.

## Harness (`tools/drive`)
- Engine: `iced_test::Emulator` (iced 0.14) runs the real `ui` program headless: tasks and subscriptions run, so
  the cores sync for real. `ui` exposes `application(cores, host)` (what `run` builds) so the app can hand it to
  the emulator instead of `.run()`.
- `app --drive <dir>` (cargo feature `drive`, off by default, never in release): no window, a Unix socket
  `<dir>/sock`, profile data in `<dir>`, a file secret store (no keyring), notifications/tray/file dialogs
  replaced by recording/scripted fakes, test-pattern camera and screen sources, audio on the default device or null.
- Widget-tree dump shared with the gallery (moved from `gallery/src/harness/dump.rs` into `ui` behind feature
  `drive`; the gallery uses it from there).
- `tools/drive` (bash + a small python client):
  `build` | `start <name> [--user alice|bob|<new>] [--size WxH]` (starts `testing/` and registers the user if
  needed, logs in) | `stop <name>|--all` | `ls` | `<name> <cmd>`.
- Commands (each answers after the UI settles, ≤ 20 lines: screen, focused field, new toasts, errors):
  `tree [N]`, `find "text"`, `click "text" [nth]` | `click X Y`, `type "text"`, `key <name> [ctrl|shift|alt]...`,
  `scroll DY [X Y]`, `wait "text" [secs]`, `gone "text" [secs]`, `shot [label]` (PNG path), `pick <path>...`
  (answer the next file dialog), `drop <path>`, `notifications`, `clipboard [text]`, `resize W H`, `sleep MS`, `quit`.
- Peers: a second session (`start bob --user bob`) is the other party for DMs, receipts, verification and calls;
  Element Web (`testing/`, port in its README) is the interop peer when needed.

## Campaign (`plan/live-qa/`)
- `README.md`: how to drive, rules (one area per agent, two sessions max, `stop` at the end, never edit code),
  report format (`<area>.md`: one line per check: ok / BUG severity, steps, expected, got, shot path).
- Areas: auth (password, OIDC, register, forgot, soft logout, sign out); room list (filters, sections, context
  menu, search, create/join); timeline (send, receive, edit, reply, react, redact, read receipts, typing,
  long/empty/emoji/markdown, unread jumps); composer (rich text, mentions, commands, drafts); media (images,
  files, voice, video, lightbox, export); threads; polls; location; spaces; room settings (every tab, roles,
  bans, invites, knocks); user settings (every tab); E2EE (verify, backup, recovery, UTD); calls (lobby, join,
  mute, camera, screen share, PiP, ring, decline); search; notifications; multi-account; mods (extras).

## Tasks
- [x] 15.1 Harness: ui `application()`, app `drive` feature + socket server + fakes, shared dump, `tools/drive`,
  docs (`docs/testing.md` row). Test: a script logs alice in, sends a message, bob sees it.
- [ ] 15.2 Campaign README + area list; dry run on one area to tune the command output.
- [ ] 15.3 Campaign: haiku per area (2–3 at a time), reports triaged into `plan/qa-live-<date>.md`.
