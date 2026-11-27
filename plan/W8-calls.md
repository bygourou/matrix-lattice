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
- [ ] **8.3 E2EE for calls** (M4) — per-participant keys via to-device/room events
  (`io.element.call.encryption_keys`), LiveKit frame encryption.
  8.3-A groundwork merged (payload format, sdk-notes/calls.md 357-378).
  **Unblocked by W9 (2026-11-27, `getrandom` added as below):** core had no CSPRNG for the 16-byte per-member call key. Needs
  `getrandom = { workspace = true, optional = true }` in `crates/core/Cargo.toml`, enabled by `calls`
  (`calls = ["dep:livekit", "dep:getrandom"]`). Rejected workaround: key bytes from `ruma::TransactionId::new()`
  (uuid v4; ruma documents its structure as not to be relied on).
  Design ready for when it lands (all in `calls/`, new `calls/e2ee.rs`, no api change except maybe a flag):
  encrypted room (`room.encryption_state().is_encrypted()`) → `RoomOptions.encryption = Some(E2eeOptions{Gcm,
  KeyProvider::new(default)})` at `call.rs:703`; own key = 16 random bytes, index 0, `set_key(own identity)`;
  sent as to-device `io.element.call.encryption_keys` (shape in sdk-notes 368-373, `keys` + `media_key`) with
  `send_encrypted_to_device` to every device of the other memberships, on join and to each new member; rotate
  (index+1, new key, send, then `set_key_index` on local `FrameCryptor`s from `e2ee_manager().frame_cryptors()`
  after ~5 s) when a member leaves. Receive: client `Raw<AnyToDeviceEvent>` handler (as `incoming.rs:162`, drop
  guard) → for the active call's room and a sender matching `member.id` user → `set_key(member_id, index,
  base64-decoded key)`; keys are stored by identity, so early keys before the participant connects are fine.
  Base64: check `matrix_sdk::ruma::serde::Base64` first. Unconfirmed: C++ sender key index after `set_key`.
  Tests must check the 440 Hz tone (Goertzel), not non-silence (sdk-notes 376).
  **Blocked / needs W9 (2026-11-27):** `Client::send_encrypted_to_device` only exists with the matrix-sdk feature
  `experimental-send-custom-to-device` (sdk-notes/calls.md ~151). DONE by W9 2026-11-27, was needed in `crates/core/Cargo.toml`:
  `calls = ["dep:livekit", "dep:getrandom", "matrix-sdk/experimental-send-custom-to-device"]`.
  8.3-B is written and parked on local branch `ws/w8-e2ee-wip` (one WIP commit on top of `02d9f3a`; pure tests
  green without `calls`, `--features calls` fails only on that missing method): new `calls/e2ee.rs` (payload,
  `accept`, `identity_parts`, `next_index`, `CallKeys` with send/rotate/5 s key-index switch, to-device handler),
  wired in `call.rs` (`start` builds `CallKeys` for an encrypted room before the membership is published,
  `connect_live` sets `RoomOptions.encryption`, disconnect watch sends on ParticipantConnected and rotates on
  ParticipantDisconnected), `CallsError::Encryption`. Recipients are the LiveKit participants (identity
  `@u:s:DEV`), not the membership state. Once W9 adds the feature: merge main into the WIP branch,
  `tools/check -p core calls --features calls`, fix clippy, haiku-reviewer, cherry-pick onto `ws/w8-calls`.
- [ ] **8.4 Call UI** (M4) — lobby (device preview), grid/spotlight layouts, controls, PiP
  window, incoming call toast with ringtone.
  Split (2026-11-26): 8.4a in-call view (banner "call in progress" + Join, participant grid with video/avatar,
  speaking, muted, controls mic/camera/leave) built in `screens/call/` as `CallScreen`/`CallMessage` (the unit
  stub `call::State` stays: other lanes build it literally), then app wiring in `app/*`; 8.4b lobby (preview,
  device choice); 8.4c incoming toast + ringtone; 8.4d spotlight + PiP.
  8.4a DONE (2026-11-26): `CallScreen` + app wiring (`app/calls.rs`: one screen per watched room, Watch/Unwatch
  on room switch, a screen holding a call or a join survives the switch, frames subscription only in a call,
  call view 3:2 above the room, banner above it otherwise). Local tile = own identity `user:device`. Gallery
  page `call` (none, ongoing, joining, audio, video, many, error). Checks: ui 3483, gallery 843.
  Gaps: the gallery page shows no own picture (no `set_own`); the banner says "0 participants" while a join is
  pending with no members yet; logout clears the screens without UnwatchRoom.
  Header buttons DONE (2026-11-27): voice/video in the room header → `room::Intent::StartCall` → `App::start_call`
  joins the open room's call directly (ignored while in/joining it); 8.4b routes them through the lobby.
  Next: 8.4b lobby.
  **Done by W9:** `plan/features.md` got under a "Calls (W8)" heading: "8.2b camera:
  local preview, camera publish, remote video frames" and "8.4a in-call UI: call-in-progress banner with Join,
  participant grid with video, speaking and mute, mic/camera/leave controls".
  **Hand-over (2026-11-26, session at context limit):** head `7eab451` + this note. Next session: 8.4b lobby
  (screens/call: preview via SetCameraOn on a room not joined, CameraPreview, device lists from ListAudioDevices
  and SetCameraDevice, Join with mic/camera toggles), then 8.4c toast, 8.4d; 8.3-B when W9 adds getrandom.
  **Unblocked by W9 (2026-11-27, `room/update.rs` now W8-owned):** the header call buttons are built in `room/header.rs` (W8) but its call
  site and the room `Message` match are in `room/update.rs` (W6, exhaustive match): wiring them needs either
  `room/update.rs` ownership for one change or W9 to pass `Some(msg)` for voice/video and map it to the app.
  **Gap (W5):** no mic-off, video-off or hang-up icons in `widgets/icon.rs`; the controls use MicOn/VideoCall/Close
  with the state in the label.
  **Done by W9 (2026-11-27, `reference` symlinked into this worktree):** `tools/import_element_i18n.py` could not read `reference/` in the agent sandbox: `i18n/fr/w8.ftl`
  and `crates/ui/src/i18n/langs.rs` must be regenerated outside it (W9 or Em).
  **Blocked / needs W9 (2026-11-27):** `plan/features.md` is still not in w8's `plan/ownership.txt` (the hook blocks
  it). Lines to add under "Calls (W8)":
  - 8.4a header call buttons: voice/video in a joined room's header start (join) the room's call.
- [ ] **8.5 Screen share** (M4) — capture per OS (`xcap`, platform feature `screen-capture`; `scap` was dropped in
  W0.1, `links = "alsa"` clash; PipeWire portal on
  Wayland), publish as screenshare track.
- [ ] **8.6 Legacy 1:1 VoIP** (optional) — `m.call.*` events with `webrtc` crate, only
  if needed for interop with old clients.
