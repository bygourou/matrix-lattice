# Release 1.0.0 (Linux only; public announcement at 1.1.0) — Em, 2026-11-29

Every known user-facing bug is listed here with its fate. Nothing stays only in a session's memory.

## Before 1.0.0 (running or planned)
- [x] "Verify this device" toast returns after every restart, "Later" not kept — `ws/rel-verify` (1cfcf3fe)
- [x] No restart-to-apply settings (font override, desktop settings, proxy) — `ws/rel-live-settings` (fa8843ab)
- [x] Theme applies only after restart; "Offline" bar flashes under load — `ws/rel-ux-a` (5f5392cb)
- [x] Glass settings modal see-through; settings tabs cut off; IRC names truncated; no upload cancel;
      navy "room replaced" banner — `ws/rel-ux-b` (b3f2c2a4)
- [x] Stable `m.poll.start` polls not shown; some senders shown as @user:server — `ws/rel-ux-c` (3df9190d)
- [x] Memory reduction without UX loss — `ws/rel-mem` (01068be8)
- [x] Keyboard-only flows and large font scale — `ws/rel-a11y` (8892add7)
- [ ] Preload rooms on hover (Em 2026-12-14, mods panel `FeatureId::PreloadOnHover`, off by default like every mod):
      resting ~150 ms on a room row (or the Ctrl+K highlighted room) opens its timeline in the background
      (own 2 slots, 60 s, never evicts the 3 warm rooms, one at a time, previous cancelled), so the click is
      instant — lane `ws/ls-p1`
- [ ] Final regression wave on the exact release build (all areas) — after the above merge
  - Not run 2026-12-04: the wave ran on drive builds 564537da to 10667083 and the RW release binary 564537da. HEAD a13c21b4 (ws/qa2-10) and a release build at a13c21b4 are not run. Stays open.
- [ ] Em: manual pass on the real window (GPU, Wayland/X11, HiDPI, tray, notifications, sound)
- [ ] Tag v1.0.0, release workflow (Linux)
- Known low issues shipped in 1.0.0: list and fates in plan/qa-live-2026-11-28.md, section "Final release QA wave (2026-12-02 to 12-04)".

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
- [x] Then: refactor wave (split the largest ui/core files so agents read less: right_panel/mod.rs,
      room/tiles/mod.rs, room/actions.rs, timeline/registry.rs, extras/store.rs...), measured by build
      and check time, no behaviour change — merged: 69908ca6 ws/ref-core, e75bedbd ws/ref-ui, 1e217c54 ws/ref-ui2 (rules
      plan/pilots/refactor-common.md). Baseline in W13 T14; crate splits (T15) after 1.0
- [x] Refactor wave 2 (2026-12-02): split the files that are still the largest, same rules (plan/pilots/refactor-common.md), no behaviour change — done: ws/ref2-core 11a0470c, ws/ref2-ui-a ce47de73, ws/ref2-ui-b cd7abcf3,
      call.rs split c29bc43c (25 files under ~900 non-test lines)
- [ ] Bug batch 2 (sweep 2026-11-30 of plan/ + live-qa; start after the refactor lanes merge, same files):
  - [x] B1 (2f8fac54; limits: thread view after restart, paginated/late-decrypted replies) threads: redacted thread reply shows "Message deleted" in main timeline after restart (Lattice-side
        thread membership storage; lead's call per Em's "every known bug before 1.0") — sonnet
  - [x] B2 (db211c6f, stale open requests cancelled before a new one; live re-test X2/R4) verification: E2EE X2 device-to-device SAS never starts; R4 3rd SAS try cancelled; re-run X3 — sonnet
  - [x] B3 (ws/rel-b3-upload, aafc342b, needs live re-test: encrypted room slow upload; SDK hardcodes 30 s there) resilience B5: 2 MB upload stuck "Sending…" after upload OK, 401 without re-auth state; E2EE C11
        1988-char send hang (spell check rescans per key) — sonnet
        QA 2026-12-01 (live-confirmed): 401 -> signed-out state, 2000-char send. NOT confirmed: 2 MB upload stuck "Sending…", slow encrypted upload. QA 2026-12-04 (q2jc, resilience.md q2jc block): verified. B3a 2m08s; B3b 222 s (401 = MAS refresh + re-upload); B3c "BUG" was a brief error (60 s hold < 300 s timeout; resumed, sent once). 27-min hang not reproduced.
  - [~] B4 (ws/rel-b4-spaces; X5 not reproducible in code, probably server /hierarchy: live repro in QA wave) spaces/rooms: X5 public child hidden in bob's explore; E5 "Unsupported event m.space.parent/child"
        rows; C10 leave-space confirm clipped in the rail; RS C18 kicked user's room shows raw !id, "1 member" — haiku
        QA 2026-12-01 (live-confirmed): X5 explore shows the public child, C10 leave dialog not clipped, kicked room state, raw MXID gone. E5 confirmed in child rooms only; m.space.child rows in the space's own timeline unverified. QA 2026-12-04: q2sq B4 SKIP (space home did not open), spaces.md R3 SKIP (partial); still unverified. Left [~], so Bug batch 2 stays open.
  - [x] B5 misc (lobby and hangup test done; X5 UTD placeholder not reproducible in mocks: live repro in QA wave): E2EE X5 pre-device UTD placeholder missing; call lobby shows "Default" on reopen (read the
        stored device choice); test: hangup arriving by append closes the invite line — haiku
  - [x] B6 image bubble grey strip: tiny-skia offsets upscaled images; blur decoded at frame size while on screen (ws/rel-image-strip)
  - [x] Wayland window share: limitation noted in CHANGELOG "Notes for v1"
  - QA wave re-tests (2026-12-01): resilience A5 (Offline timing): unverified (ws/qa-8 Offline 6-10 s on `down`, blackhole cut still 13-18 s);
    R-rel3-3 upload cancel: unverified; redaction reason R3: ok; SAS R4/R8: ok (DM 5/5, device-to-device third try);
    screen share tile: ok; camera self-ending: unverified (not in the QA section).
- [ ] Then: full QA wave on the release build, all areas

## Classic mode limits (for the release notes)
On a server without simplified sliding sync, Lattice uses classic `/sync` instead, chosen
automatically at every start and never shown in the UI (D3, amended 2026-12-14). For 1.0:
- Rooms without a latest event, often invites, sort by name after the active rooms; there is
  no server recency stamp.
- The first sync is slower and uses more bandwidth on large accounts.
- No thread-subscription catch-up.
- Server-dependent, not Lattice: OIDC, MAS and QR login; delayed events (so no automatic
  call leave on a crash, already tolerated); authenticated media (the SDK falls back where
  it can); MatrixRTC calls when the server has no LiveKit focus (classic 1:1 calls still work).

## Later
- 1.1.0: update-available notice (GitHub releases), Em's daily use on a real account, public announcement.
- 1.0.1: enable the Windows and macOS CI build trigger. Everything else for them (code, packaging, signing,
  updater, CI jobs) is set up before 1.0.0 (D38). Not tested on real hardware; Windows maybe in a VM.
