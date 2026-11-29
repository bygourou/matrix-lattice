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

## Known, not fixed for 1.0.0 (decide: fix now or accept)
- Undisclosed poll tallies: reported once, never reproduced (code hides them).
- Threads: orphan thread stubs (C-14); blank timeline when re-entering a thread (C-16).
- Messages from before a new device joined: not labelled distinctly from other undecryptable ones.
- Space directory doesn't refresh while open (shows new rooms after reopening).
- Key-backup progress is not shown anywhere.
- "Offline" appears ~30 s after an outage and clears ~30 s after recovery (SDK retry timing).
- A 401 on sync after a slow upload showed no state (maybe a test-harness artefact).
- Group calls have no "call ended" notice; no missed-call notice when no hangup arrives.
- Location pin drop has no map; Element Web shows rounded coordinates of our shares.
- Classic 1:1 calls never tested against Element (test Element uses Element Call only).
- 10k-message rooms: ~17 ms per new event (normal rooms 2-3 ms).
- No screen reader support (accesskit) — post-1.0.

## Later
- 1.1.0: update-available notice (GitHub releases), Em's daily use on a real account, public announcement.
- Windows, then macOS builds (CI ready, untested).
