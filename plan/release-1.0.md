# Release 1.0.0 (Linux only; public announcement at 1.1.0) — Em, 2026-11-29

Every known user-facing bug is listed here with its fate. Nothing stays only in a session's memory.

## Before 1.0.0 (running or planned)
- [ ] "Verify this device" toast returns after every restart, "Later" not kept — `ws/rel-verify`
- [ ] No restart-to-apply settings (font override, desktop settings, proxy) — `ws/rel-live-settings`
- [ ] Theme applies only after restart; "Offline" bar flashes under load — `ws/rel-ux-a`
- [ ] Glass settings modal see-through; settings tabs cut off; IRC names truncated; no upload cancel;
      navy "room replaced" banner — `ws/rel-ux-b`
- [ ] Stable `m.poll.start` polls not shown; some senders shown as @user:server — `ws/rel-ux-c`
- [ ] Memory reduction without UX loss — `ws/rel-mem`
- [ ] Keyboard-only flows and large font scale — `ws/rel-a11y`
- [ ] Final regression wave on the exact release build (all areas) — after the above merge
- [ ] Em: manual pass on the real window (GPU, Wayland/X11, HiDPI, tray, notifications, sound)
- [ ] Tag v1.0.0, release workflow (Linux)

## Queued fix lanes (Em: every known bug is fixed before 1.0.0), started as running lanes finish
- [x] Q1 threads: orphan thread stubs (C-14), blank timeline on re-entry (C-16) — sonnet
- [x] Q2 E2EE UX: pre-device messages labelled distinctly; key-backup progress shown; 401/session-rejected
      state (repro through faultproxy with MAS proxied, then a clear "signed out, sign in again") — sonnet
- [x] Q3 freshness: space directory refreshes while open; "Offline" shown/cleared faster than SDK retries
      (own probe on /versions, debounced) — sonnet (after ws/rel-ux-a, same area)
- [x] Q4 calls: group call "ended" notice, missed-call notice without hangup (Element wording), classic 1:1
      call interop with Element (test EW config without `use_exclusively`) — sonnet
- [x] Q5 location: pin drop map (same tile source as the location view; no map configured = coordinates
      field), our shares carry full precision (check geo: URI and `m.location` content) — haiku
- [x] Q6 polls: undisclosed tallies live repro with Element Web as the voter; 10k-room new-event cost
      (sync only added rows, tiles/update.rs:121,362) — haiku + sonnet
- [ ] Then: refactor wave (split the largest ui/core files so agents read less: right_panel/mod.rs,
      room/tiles/mod.rs, room/actions.rs, timeline/registry.rs, extras/store.rs...), measured by build
      and check time, no behaviour change — RUNNING 2026-11-30: ws/ref-core, ws/ref-ui, ws/ref-ui2 (rules
      plan/pilots/refactor-common.md). Baseline in W13 T14; crate splits (T15) after 1.0
- [ ] Bug batch 2 (sweep 2026-11-30 of plan/ + live-qa; start after the refactor lanes merge, same files):
  - [x] B1 (2f8fac54; limits: thread view after restart, paginated/late-decrypted replies) threads: redacted thread reply shows "Message deleted" in main timeline after restart (Lattice-side
        thread membership storage; lead's call per Em's "every known bug before 1.0") — sonnet
  - [x] B2 (db211c6f, stale open requests cancelled before a new one; live re-test X2/R4) verification: E2EE X2 device-to-device SAS never starts; R4 3rd SAS try cancelled; re-run X3 — sonnet
  - [~] B3 (ws/rel-b3-upload, aafc342b, needs live re-test: encrypted room slow upload; SDK hardcodes 30 s there) resilience B5: 2 MB upload stuck "Sending…" after upload OK, 401 without re-auth state; E2EE C11
        1988-char send hang (spell check rescans per key) — sonnet
  - [~] B4 (ws/rel-b4-spaces; X5 not reproducible in code, probably server /hierarchy: live repro in QA wave) spaces/rooms: X5 public child hidden in bob's explore; E5 "Unsupported event m.space.parent/child"
        rows; C10 leave-space confirm clipped in the rail; RS C18 kicked user's room shows raw !id, "1 member" — haiku
  - [x] B5 misc (lobby and hangup test done; X5 UTD placeholder not reproducible in mocks: live repro in QA wave): E2EE X5 pre-device UTD placeholder missing; call lobby shows "Default" on reopen (read the
        stored device choice); test: hangup arriving by append closes the invite line — haiku
  - [x] B6 image bubble grey strip: tiny-skia offsets upscaled images; blur decoded at frame size while on screen (ws/rel-image-strip)
  - [x] Wayland window share: limitation noted in CHANGELOG "Notes for v1"
  - QA wave re-tests: resilience A5 (Offline timing), R-rel3-3 upload cancel, redaction reason R3, SAS R4/R8,
    screen share tile, camera self-ending.
- [ ] Then: full QA wave on the release build, all areas

## Later
- 1.1.0: update-available notice (GitHub releases), Em's daily use on a real account, public announcement.
- Windows, then macOS builds (CI ready, untested).
