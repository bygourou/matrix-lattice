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
  8.2b core (2026-11-26): WIP `7a2690e` made to compile with and without `calls`, review bugs fixed (a capture
  writer only removes/writes a `VideoKey` it owns; every camera restart drops the old capture before opening the
  new one, a failed start leaves the camera off + `CameraUnavailable`), tests added (`i420_to_vm_*`,
  `push_to_track_*`, preview swap). Remote video: I420 → RGBA into the `VideoFrames` watch, removed on
  unpublish/leave. Media notes: plan/sdk-notes/calls.md 378-405.
  Decisions: (a) `Join.camera_on` stays separate from `intent`: `intent` is the call type advertised in the
  membership/notify (audio vs video call), `camera_on` is this device's state (Element Call's lobby lets you join a
  video call with the camera off). The UI defaults `camera_on = intent == Video`, the lobby toggle overrides it.
  (b) Camera injection deviates from w8-1: no `CoreConfig.camera` field (it is built literally in 5 other-lane
  files); instead a slot shared by `CoreHandle`/`CoreEndpoint`, set once by app with
  `CoreHandle::set_camera_source(Arc<dyn CameraSource>)`, read in core with `CoreCtx::camera()`.
  (c) `SetCameraDevice`/`CameraDeviceSet` added (not in w8-1, W8-owned api/calls.rs, append-only).
  (d) `CameraCapture(pub Box<dyn Send + Sync>)` (w8-1 said `dyn Send`): futures hold it across awaits.
  Gap: in-call `set_camera` publish/unpublish has no unit test (needs a LiveKit server; covered by e2e by hand).
  Round-1 review fix (2026-11-26): `LocalCamera::start` runs the port start on `spawn_blocking`; the preview slot
  is a tokio mutex held across a start, always taken before a call slot (held for a whole camera join). A join
  with the camera stops the preview without an event (`Joined` ends it: one answer per request).
  Gap: if a command task is aborted while a camera opens, the lock is released before the blocking start ends,
  so a next start could briefly overlap it (command tasks are not aborted today).
  **Blocked / needs W9:** `crates/core/src/runtime.rs` (`start_with_shutdown`, ~l.44) must build the ctx with
  `CoreCtx::with_media(config, endpoint.events.clone(), endpoint.video_frames.clone(), endpoint.camera.clone())`
  (then drop `CoreCtx::with_video_frames`). Until then the camera set by app does not reach the core (frames
  watch works). runtime.rs is also not W8-owned for the existing `with_video_frames` lines from the WIP.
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
