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
  **Unblocked by W9 (2026-11-27, runtime uses `with_media`, `with_video_frames` removed):** `crates/core/src/runtime.rs` (`start_with_shutdown`, ~l.44) must build the ctx with
  `CoreCtx::with_media(config, endpoint.events.clone(), endpoint.video_frames.clone(), endpoint.camera.clone())`
  (then drop `CoreCtx::with_video_frames`). Until then the camera set by app does not reach the core (frames
  watch works). runtime.rs is also not W8-owned for the existing `with_video_frames` lines from the WIP.
  Split approved by W9: 8.2a call audio (core: `livekit::PlatformAudio`, mic publish, mute via
  `LocalTrackPublication`, ADM device list/selection, noise suppression, `LocalMedia` + `Participants` events),
  then 8.2b camera/video (contract request `plan/contract-requests/w8-1.md`, accepted).
- [x] **8.3 E2EE for calls** (M4) — per-participant keys via to-device (`io.element.call.encryption_keys`), LiveKit
  frame encryption. 8.3-A payload groundwork (sdk-notes/calls.md 357-378); 8.3-B done 2026-11-27 in `calls/e2ee.rs`
  + `call.rs`: encrypted room → `RoomOptions.encryption` (GCM); own 16-byte key (getrandom) at index 0, sent with
  `send_encrypted_to_device` to each LiveKit participant (`@u:s:DEV`) on connect; rotate on leave (index+1,
  key-index switch after 5 s); key handler installed before the membership is published; payload checks room,
  sender user and `member.id == member_id`. Keys go out as unpadded base64 (like matrix-js-sdk).
  Gaps: no "key recent enough" reuse on join; C++ sender key index after `set_key` unconfirmed; no live test yet.
  Manual (Em): encrypted DM call Lattice ↔ Element Call, both hear/see each other; a third member leaves, media keeps flowing.
- [x] **8.4 Call UI** (M4) — split: 8.4a in-call view, 8.4b lobby, 8.4c incoming toast + ringtone, 8.4d spotlight + PiP.
  8.4a DONE (`7eab451`, header buttons `02d9f3a`): `screens/call` `CallScreen`, wiring `app/calls.rs`, gallery page `call`.
  8.4b DONE (2026-11-27): `screens/call/lobby.rs`, opened by header voice/video and banner Join; preview via `SetCameraOn`
  on a room not joined; mic/speaker/camera dropdowns (`AudioDevices.cameras`, `CameraSource::devices()`); toggles,
  Join/Cancel; a failed join restores the lobby; a stray "on" preview is turned off. Gallery page `call-lobby`.
  Gaps: dropdowns show "Default" even after an earlier choice (core doesn't report it); no mic-off/video-off/hang-up
  icons (W5); logout clears screens without UnwatchRoom.
  8.4c DONE (2026-11-27): `screens/call/incoming.rs` (toast builder, synthesized 90 s WAV ringtone), wiring in
  `app/calls.rs`: sticky toast per `Ringing` (Join → room + lobby, Decline → `CallsCmd::Decline`), DM ring plays the
  ringtone via `host.play_audio` (not while in a call, one at a time), × silences it, `RingingEnded`/logout clear it.
  Gallery page `call-incoming`. Gaps: no OS notification for a ring while the window is hidden; no ringtone setting/volume.
  8.4d DONE (2026-11-27): spotlight layout (`CallLayout`, `Pin`, focus = pinned > remote speaker > remote screenshare >
  first remote > self, `tiles::spotlight_focus`), layout toggle in the controls; PiP card (`screens/call/pip.rs`) stacked
  over the shell in `app/view.rs` when a joined call's room is not open (body → `ReturnToCall`, mic, leave).
  Gaps: no visual check of PiP placement; PiP is the first joined call only; grid tiles show camera only (screenshare
  shown only for the spotlight focus/PiP).
  Next: 8.5 screen share.
  Manual (Em): header Video → lobby shows your camera; switch camera/mic, toggle camera off/on, Cancel (camera light off); Video → Join → in call with the chosen media.
  Manual 8.4d (Em): in a 3+ person call, toggle Spotlight, click a tile to pin/unpin; open another room → PiP bottom-right, mic/leave work, click → back to the call.
  Manual 8.4c (Em): from Element, call a DM with Lattice → toast + ringtone; Decline stops it (Element sees decline); call again → Join opens the lobby; × silences; caller hangs up → toast goes.
- [ ] **8.5 Screen share** (M4) — core + UI DONE (2026-11-27): port `ScreenSource` (`ListScreenSources`,
  `SetScreenShare`, `LocalMediaVm.screen_sharing`), `LocalScreen`/`publish_screen` (screencast, `TrackSource::Screenshare`),
  share stops on leave, on failure and when the capture ends; in-call "Share screen" picker (screens/windows), own share
  in the self tile. Platform `XcapScreen` (`platform/src/devices/screen.rs`, monitors via xcap video recorder, windows
  polled at 10 fps) + app wiring behind feature `screen-capture` are written but NOT compiled:
  **Blocked / needs W9:** `libpipewire-0.3-dev` missing on the dev machine (libspa-sys); add it to `tools/install-deps`
  and build `-p platform --features screen-capture`, then `-p app --features calls,screen-capture`.
  Gaps: camera has the same self-ending capture gap; no share control in the PiP; Wayland window list is empty-ish
  (xcap: not fully supported).
  Manual 8.5 (Em): in a call, Share screen → pick a monitor → Element sees it; Stop sharing; pick a window.
- [ ] **8.6 Legacy 1:1 VoIP** (optional) — `m.call.*` events with `webrtc` crate, only
  if needed for interop with old clients.
