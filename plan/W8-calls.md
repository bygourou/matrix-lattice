# W8 — Calls (M4, starts after M2)

Owns `crates/core/src/calls/`, `api/calls.rs`, `crates/ui/src/screens/call/`.
Element Desktop embeds Element Call (web) as a widget; we implement MatrixRTC natively.
Reference: MSC4143 (MatrixRTC), MSC4195 (LiveKit focus), element-call repo
`src/livekit/`, `src/state/`; matrix-sdk `widget`/`matrixrtc` modules if present.

Start with a 1-day spike (8.0) before committing to the rest.

- [ ] **8.0 Spike** (M4) — join a call created by Element Web on the test server using the
  `livekit` Rust SDK: get LiveKit JWT from the focus (`/sfu/get`), publish mic, receive
  one remote audio track. Go/no-go report in this file.
- [ ] **8.1 MatrixRTC membership** (M4) — `m.rtc.member` / `org.matrix.msc3401.call.member`
  state events, join/leave/expiry, participant list evt, call ring/notify events.
- [ ] **8.2 Media pipeline** (M4) — mic/cam capture (`cpal`, `nokhwa`), devices selection,
  mute/unmute, noise suppression flag, video frames → iced image texture.
- [ ] **8.3 E2EE for calls** (M4) — per-participant keys via to-device/room events
  (`io.element.call.encryption_keys`), LiveKit frame encryption.
- [ ] **8.4 Call UI** (M4) — lobby (device preview), grid/spotlight layouts, controls, PiP
  window, incoming call toast with ringtone.
- [ ] **8.5 Screen share** (M4) — capture per OS (`xcap`, platform feature `screen-capture`; `scap` was dropped in
  W0.1, `links = "alsa"` clash; PipeWire portal on
  Wayland), publish as screenshare track.
- [ ] **8.6 Legacy 1:1 VoIP** (optional) — `m.call.*` events with `webrtc` crate, only
  if needed for interop with old clients.
