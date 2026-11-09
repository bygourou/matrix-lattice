# W11 — Feature lane

Vertical slices: each feature goes through `core::api`, the core handler, the UI screen
and gallery fixtures in one branch (`ws/w11-features`, worktree `../lattice-w11`), so a
screen never waits on a contract request. One feature at a time; commit `F<n>: <title>`,
tick it here, report to W9. Ownership: `plan/ownership.txt` (w11). Rules: `docs/rules/core.md`,
`docs/rules/ui.md`; role: `docs/roles/orchestrator.md` ("Feature lane").
While W11 runs, W1, W2, W3, W5 and W6 stay paused (they share its files); W4, W7, W8 and
W10 may run when they don't touch the same files.

Each feature replaces the listed contract requests: mark them `done (<commit>)` there.

- [x] **F1 Space hierarchy, finished** — w6-10: pagination state on `SpaceChildren`
  (end reached, failed page tied to its space), the UI hides "Load more" at the end and
  shows an error state; then 6.9 rest: add/remove a child room, create-space dialog.
  Add/Remove are shown to everyone (no power-level check yet: a refusal shows on the row); the
  picker cannot exclude children on pages not loaded yet.
  W9: gate Add/Remove on the power level (m.space.child) in F3 or F4.
- [x] **F2 Account** — w6-11: own profile (display name, avatar), the account's email
  addresses, change password, deactivate; the user settings Account tab (6.12a).
  Avatar shown as initials (no mxc image yet); Remove buttons have no per-address label (button
  widget has no accessible label); OIDC accounts (no password flow) get an error on password
  change/deactivate; the Notifications tab still lists only `emails_seen` (GetThreepids is there
  to use).
- [x] **F3 Room-state writes in order** — 2.15b (M3): one queue per room for aliases,
  power levels and pins; keep unknown power-level keys. Core only.
- [x] **F4 Ignore users, threads list, files list** — w6-9: ignore/unignore (member
  panel, user settings Security tab list), room threads list and room files list in the
  right panel.
  Threads/files are request/answer pages (`TimelineCmd::ListThreads/ListFiles` with a `from`
  token), not `ListKey` streams: no `list.rs` change. Ignored list read from the server (local
  account data is stale after a write), changes serialized. Also: space Add/Remove gated on
  `m.space.child` power; Notifications emails from `GetThreepids`; Security tab = ignored users only.
  Gaps: panel lists are plain columns (no virtual list, as pinned); Download/row buttons have only a
  tooltip (no a11y label widget); encrypted rooms' files list pages client-side (can be slow).
- [x] **F5 Composer editor per instance** — w6-8: per-instance editor id in the composer
  widget; the thread composer gets its focus operations back.
  The emoji picker's search field got a per-instance id too (`with_field_id`, `focus(&self)`);
  `State::for_thread()` builds the thread composer. Attach stays hidden in threads (no thread upload).
- [ ] **F6 Encryption wiring** — w4-1..w4-5: UTD hook on timelines, client built with
  W4's encryption settings and the search index store, per-event shields shown on tiles,
  "exclude insecure devices"; user settings Encryption and Sessions tabs (6.12b) where
  the core contract exists.
