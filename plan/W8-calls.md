# W8 — Calls (M4, starts after M2)

Owns `crates/core/src/calls/`, `api/calls.rs`, `crates/ui/src/screens/call/`.
Element Desktop embeds Element Call (web) as a widget; we implement MatrixRTC natively.
Reference: MSC4143 (MatrixRTC), MSC4195 (LiveKit focus), element-call repo
`src/livekit/`, `src/state/`; matrix-sdk `widget`/`matrixrtc` modules if present.

Start with a 1-day spike (8.0) before committing to the rest.

- [x] **8.0 Spike** (M4) — join a call created by Element Web on the test server using the
  `livekit` Rust SDK: get LiveKit JWT from the focus (`/sfu/get`), publish mic, receive
  one remote audio track. Go/no-go report in this file.
  **GO (2026-11-25).** `testing/e2e/calls.rs::spike_lattice_joins_element_call` (ignored, by hand):
  Lattice alice (8.1a focus + membership code, livekit 0.10.0) joins the call bob holds in
  Element Call (Element Web v1.12.35, headless Chromium with fake mic, host-network container).
  Element Web shows alice's call as in progress; Element Call counts 2 members, matches alice's
  membership to her LiveKit participant and subscribes her 440 Hz track; Lattice subscribes
  bob's mic (identity `@bob:localhost:DEVICE`) and reads non-silent audio (77 753 non-zero
  samples in 3 s). Leave is clean on both sides. Unencrypted room (E2EE is 8.3).
  How to run: build `tools/cargo test -p core --features calls --test e2e --no-run`, then run
  the `e2e-*` binary with `LATTICE_E2E_HS=http://localhost:8008 --ignored --exact
  calls::spike_lattice_joins_element_call --nocapture` while bob is in the call (the agent
  sandbox has no loopback, so it runs in `--network host` Docker). Cost: first `calls` build
  13 min, 3.3 GB peak, +2.2 GB target (clang 21 required, `tools/install-deps --calls`).
- [x] **8.1 MatrixRTC membership** (M4) — `m.rtc.member` / `org.matrix.msc3401.call.member`
  state events, join/leave/expiry, participant list evt, call ring/notify events.
  Done: 8.1a focus/grant/membership, 8.1b WatchRoom/Join/Leave + delayed leave + keep-alive, 8.1b part 2
  Ringing/RingingEnded/Decline with review fixes (`17dbbc2`). Checks green (`tools/check -p core calls`: 85 passed;
  `--features calls`: 84). Review pass done (`71fb798`).
- [ ] **8.2 Media pipeline** (M4) — mic/cam capture (`cpal`, `nokhwa`), devices selection,
  mute/unmute, noise suppression flag, video frames → iced image texture.
  8.2a DONE: mic published via `PlatformAudio` (Join `mic_muted`), SetMicMuted/LocalMedia, ListAudioDevices,
  SetAudioSettings (devices, in memory), ParticipantChanged/Left, Speakers (`7568893`, merged).
  NEXT 8.2b: WIP committed unreviewed on `ws/w8-calls` (`7a2690e`: core camera port, `calls/video.rs`,
  api/ctx/runtime changes). Review 2026-11-26: does NOT compile (`api/handle.rs:187` missing `RoomId` import;
  unused imports; `set_camera`/`restart_camera` in `call.rs` use `CameraSource` ungated vs `cfg(feature="calls")`).
  Bugs: `LocalCamera::drop` -> `close_entry(key)` removes the NEW capture's entry on restart/preview swap (remove
  only if the entry is this writer's); `set_preview` opens a second capture before stopping the first. Gaps: no
  tests for `i420_to_vm`/`push_to_track`/in-call `set_camera`; camera driven by a new `Join.camera_on` field, not
  intent Video (document or change); `SetCameraDevice`/`CameraDeviceSet` not in w8-1; platform `NokhwaCamera`
  and app wiring not started. Plan: (1) core implementer: w8-1 port + watch, camera
  publish on Join intent Video + `SetCameraOn { request, room, on }` cmd (LocalMediaVm gains `camera_on`,
  no consumer outside core yet), remote video tracks → `NativeVideoStream` → RGBA (`i420_to_abgr`) into the
  `VideoFrames` watch, entries removed on unpublish/leave; frame conversion as pure tested helpers. (2) then a
  platform implementer: `NokhwaCamera` in `platform/src/devices/camera.rs` (own thread, RGBA, stop on drop)
  + one line in `app/src/main.rs`. Injection question open with W9: `CoreConfig { .. }` is built literally in
  other lanes' files (search/store.rs, crypto/test_support.rs, extras/{status,gif,features}.rs, test_util.rs),
  so a new field breaks them; alternatives: W9 adds the field everywhere, or a setter on `CoreEndpoint`.
  Media notes: plan/sdk-notes/calls.md 378-405.
  Split approved by W9: 8.2a call audio (core: `livekit::PlatformAudio`, mic publish, mute via
  `LocalTrackPublication`, ADM device list/selection, noise suppression, `LocalMedia` + `Participants` events),
  then 8.2b camera/video (contract request `plan/contract-requests/w8-1.md`, accepted).
- [ ] **8.3 E2EE for calls** (M4) — per-participant keys via to-device/room events
  (`io.element.call.encryption_keys`), LiveKit frame encryption.
- [ ] **8.4 Call UI** (M4) — lobby (device preview), grid/spotlight layouts, controls, PiP
  window, incoming call toast with ringtone.
- [ ] **8.5 Screen share** (M4) — capture per OS (`xcap`, platform feature `screen-capture`; `scap` was dropped in
  W0.1, `links = "alsa"` clash; PipeWire portal on
  Wayland), publish as screenshare track.
- [ ] **8.6 Legacy 1:1 VoIP** (optional) — `m.call.*` events with `webrtc` crate, only
  if needed for interop with old clients.
