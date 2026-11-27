# matrix-sdk 0.19.1 + livekit 0.10.0 (core feature `calls`, off by default) — used by W8

**Contents** (line ranges in this file):
- 12-14 intro  ·  15-24 Conventions and feature gates
- 26-96 (1) MatrixRTC: membership, active participants, notify, decline  ·  98-141 (2) LiveKit focus and JWT discovery
- 143-183 (3) Per-participant E2EE keys (`io.element.call.encryption_keys`)  ·  185-254 (4) LiveKit: connect, publish, receive
- 256-273 What the SDK does NOT provide  ·  275-300 `Room::send_state_event_raw` (W8 uses it for membership)
- 302-312 Pitfalls  ·  314-329 Confirmed on the test stack (W8, 2026-11-24, lk-jwt-service 0.10.0, Rust)
- 331-358 Element Call wire format (8.0 spike, observed 2026-11-24, Element Web v1.12.35 headless, fake media)  ·  360-368 Delayed events on Synapse 1.164 (measured 2026-11-25)
- 370-390 Call E2EE as Element Call does it (8.3 groundwork, two headless EC clients in an encrypted DM)  ·  392-426 Media (8.2; livekit 0.10.0 / libwebrtc 0.3.55 / nokhwa 0.10.11, read in source 2026-11-25)

Source: `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/` (read-only). Paths below are relative to that root.
Every symbol was read in source. Items marked **SPIKE** are unconfirmed: the spike (8.0) must check them before use.

## Conventions and feature gates

- Workspace matrix-sdk features: `e2e-encryption`, `sqlite`, `sso-login`, `qrcode`. `crates/core` has `calls = ["dep:livekit"]`; `livekit = "0.10.0"` is optional. The default build has none of this.
- Default-on (matrix-sdk-base enables ruma unstable-msc3401, msc4143, msc4195): membership, notify, decline, transports, get_token.
- **Gated, not enabled:**
  - `unstable-msc4426` (matrix-sdk lib.rs:105): `enable_automatic_call_status`, `Account::clear_call`.
  - `experimental-widgets` (lib.rs:64): `WidgetDriver`, `WidgetSettings`.
  - `experimental-encrypted-state-events`: `send_state_event_raw` variant returning `SendRawStateEvent`.
  - `experimental-send-custom-to-device`: `encrypt_and_send_raw_to_device`.
- Enabling any gated feature needs a Cargo.toml change, which only W9 may make (AGENTS.md rule 2).

## (1) MatrixRTC: membership, active participants, notify, decline

### Active call state (matrix-sdk-base, default)

```rust
impl Room {   // Room derefs to BaseRoom (matrix-sdk-0.19.1/src/room/mod.rs:219)
    pub fn has_active_room_call(&self) -> bool;
    pub fn active_room_call_participants(&self) -> Vec<OwnedUserId>;
    pub fn is_device_in_active_room_call(&self, user_id: &ruma::UserId, device_id: &ruma::DeviceId) -> bool;
    pub fn active_room_call_consensus_intent(&self) -> CallIntentConsensus;
}
```

- `matrix-sdk-base-0.19.1/src/room/call.rs:46,58,65,75`. Filled from sync into `rtc_member_events` (`room/room_info.rs:444-472`).
- `active_room_call_participants` lists users, not devices.
- The SDK does not check `expires`; see Pitfalls.

### Membership event (ruma-events 0.35.2, default)

```rust
// type "org.matrix.msc3401.call.member", kind = State, state_key_type = CallMemberStateKey
pub enum CallMemberEventContent { /* Session(SessionMembershipData) | Empty(..) */ }
impl CallMemberEventContent {
    pub fn new(application: Application, device_id: OwnedDeviceId, focus_active: ActiveFocus,
               foci_preferred: Vec<Focus>, created_ts: Option<MilliSecondsSinceUnixEpoch>,
               expires: Option<Duration>) -> Self;   // expires None = 4h
    pub fn new_empty(leave_reason: Option<LeaveReason>) -> Self;
}
impl CallMemberStateKey {
    pub fn new(user_id: OwnedUserId, member_id: Option<String>, underscore: bool) -> Self;
}
pub enum Application { Call(CallApplicationContent) }   // JSON "m.call"
impl CallApplicationContent {
    pub fn new(call_id: String, scope: CallScope) -> Self;   // also new_with_intent; CallScope::Room
}
pub enum Focus { Livekit(LivekitFocus) }
impl LivekitFocus { pub fn new(alias: String, service_url: String) -> Self; }  // JSON livekit_alias, livekit_service_url
pub enum ActiveFocus { Livekit(ActiveLivekitFocus) }
impl ActiveLivekitFocus { pub fn new() -> Self; }   // uses OldestMembership
```

- `ruma-events-0.35.2/src/call/member.rs:39,69,88`; `src/call/member/member_state_key.rs:29`; `src/call/member/member_data.rs:250` (`SessionMembershipData`: application flattened, device_id, foci_preferred, focus_active, created_ts, expires), `:292`, `:328`, `:346`, `:356`; `src/call/member/focus.rs`.

### Notify and decline (ruma-events 0.35.2, default)

```rust
// type "m.rtc.notification", kind = MessageLike
pub struct RtcNotificationEventContent { /* sender_ts, lifetime, mentions, relates_to, notification_type, call_intent */ }
impl RtcNotificationEventContent {
    pub fn new(sender_ts: MilliSecondsSinceUnixEpoch, lifetime: Duration, notification_type: NotificationType) -> Self;
}
pub enum NotificationType { Ring, Notification }
pub enum CallIntent { Audio, Video }
// type "org.matrix.msc4310.rtc.decline", alias "m.rtc.decline", kind = MessageLike
pub struct RtcDeclineEventContent { /* ... */ }
```

- `ruma-events-0.35.2/src/rtc/notification.rs:25,117,133`; `src/rtc/decline.rs:16-17`.
- Sync form of a notification: generic `OriginalSyncMessageLikeEvent<C>` (`src/kinds.rs:208`). No `Sync*` alias for `m.rtc.notification` was found.

### Decline (matrix-sdk, default)

```rust
impl Room {
    pub async fn make_decline_call_event(&self, notification_event_id: &EventId, /* more args: room/calls.rs:56 */);   // SPIKE: read full signature
    pub fn subscribe_to_call_decline_events(&self, notification_event_id: &EventId)
        -> (EventHandlerDropGuard, broadcast::Receiver<OwnedUserId>);
}
```

- `matrix-sdk-0.19.1/src/room/calls.rs:56,115`. `CallError` variants: `Fetch`, `BadEventType`, `DeclineOwnCall`, `Deserialize`.

## (2) LiveKit focus and JWT discovery

### Transports (matrix-sdk, default)

```rust
impl Client {
    pub async fn discover_rtc_transports(&self) -> /* SPIKE: client/mod.rs:2898 */;
    pub async fn well_known_rtc_transports(&self) -> /* SPIKE: client/mod.rs:2752 */;
    pub async fn fetch_rtc_transports(&self) -> /* SPIKE: client/mod.rs:2855 */;
    pub async fn reset_rtc_transports(&self) -> /* SPIKE: client/mod.rs:2867 */;
    #[deprecated] pub async fn rtc_foci(&self) -> HttpResult<Vec<RtcTransport>>;   // client/mod.rs:2720
}
```

- Use `discover_rtc_transports` or `well_known_rtc_transports`. `Client::rtc_foci` is deprecated.
- `.well-known` `rtc_foci` is the discovery source.
- `RtcTransport::LiveKit(LiveKitRtcTransport)` (`ruma-client-api-0.25.2/src/rtc.rs:18-28`, cfg `unstable-msc4195`); `LiveKitRtcTransport { service_url }` (`rtc.rs:122`, serde `livekit_service_url`); `pub fn transport_type(&self) -> &str` (`rtc.rs:83`, "livekit").

### Endpoints (ruma-client-api 0.25.2)

```rust
// GET  /_matrix/client/unstable/org.matrix.msc4143/rtc/transports     (src/rtc/transports.rs:17-22)

// ruma::api::client::rtc::livekit::get_token   (cfg unstable-msc4195)
// POST /_matrix/client/unstable/io.element.msc4195/rtc/livekit/get_token
pub struct Request {
    pub server_name: Option<OwnedServerName>,  // omitted when None
    pub url: String,                           // LiveKit SFU WebSocket URL
    pub room_id: OwnedRoomId,
    pub slot_id: String,
    pub member_id: String,
}
impl Request { pub fn new(url: String, room_id: OwnedRoomId, slot_id: String, member_id: String) -> Self; }
pub struct Response { pub jwt: String }

// ruma::api::client::rtc::livekit::delegate_delayed_leave   (cfg unstable-msc4195)
// POST /_matrix/client/unstable/io.element.msc4195/rtc/livekit/delegate_delayed_leave
// fields: url, room_id, slot_id, member_id
```

- Files: `src/rtc/livekit/get_token.rs`, `src/rtc/livekit/delegate_delayed_leave.rs`.
- **SPIKE:** what fills `slot_id` and `member_id` (membership `member.id` or the state key). Check the reference in `docs/reference-map.md`. Do not guess.
- **`/sfu/get` is NOT in the SDK** (zero hits across the registry). Lattice calls the endpoints above itself.
- Authenticated HTTP goes through `Client::send` (`matrix-sdk-0.19.1/src/client/mod.rs:2094`). **SPIKE:** confirm its signature.

## (3) Per-participant E2EE keys (`io.element.call.encryption_keys`)

- **No typed content** for `io.element.call.encryption_keys` in ruma or matrix-sdk (only widget permission strings). Lattice defines its own payload in `core::api`.
- Default, ungated send path:

```rust
impl Client { pub fn encryption(&self) -> Encryption; }   // client/mod.rs:923
impl Encryption {                                         // encryption/mod.rs:1037, method at :920
    pub async fn send_encrypted_to_device(
        &self,
        event_type: &ToDeviceEventType,
        recipients: BTreeMap<OwnedUserId, Vec<DeviceIdOrAllDevices>>,
        content: Raw<AnyToDeviceEventContent>,
    ) -> Result<BTreeMap<OwnedUserId, Vec<OwnedDeviceId>>>;
}
```

- **Correction (2026-11-27):** the method above is in an `impl Client` block (not `Encryption`) gated by
  `#[cfg(feature = "experimental-send-custom-to-device")]` (`encryption/mod.rs:891`), and so is
  `encrypt_and_send_raw_to_device` (:2315). The default build has no way to Olm-send a custom to-device event
  (sdk `Device` derefs to `DeviceData`; crypto `Device::encrypt_event_raw` is not reachable). Needs
  `matrix-sdk/experimental-send-custom-to-device` in core's `calls` feature (W9).
- **SPIKE:** building `ToDeviceEventType` from a custom string; casting a custom payload to `Raw<AnyToDeviceEventContent>`; the receive dispatch for custom to-device types; whether the default build sends unknown types.

### Keys in LiveKit (livekit 0.10.0)

```rust
pub struct E2eeOptions { pub encryption_type: EncryptionType, pub key_provider: KeyProvider }
pub use livekit_common::EncryptionType;   // None | Gcm | Custom
impl KeyProvider {
    pub fn new(options: KeyProviderOptions) -> Self;
    pub fn with_shared_key(options: KeyProviderOptions, shared_key: Vec<u8>) -> Self;
    pub fn set_shared_key(&self, shared_key: Vec<u8>, key_index: i32);
    pub fn set_key(&self, identity: &ParticipantIdentity, key_index: i32, key: Vec<u8>) -> bool;
    pub fn get_latest_key_index(&self) -> i32;
}
// KeyProviderOptions: pub ratchet_window_size, ratchet_salt, failure_tolerance, key_ring_size, key_derivation_algorithm; Default
```

- `livekit-0.10.0/src/room/e2ee/mod.rs:28`; `src/room/e2ee/key_provider.rs:32,53,60,74,87,100,117` (`get_key` at :109).
- `set_key` is per participant identity. Distributing keys (over to-device) is Lattice's job.

## (4) LiveKit: connect, publish, receive

### Connect (livekit 0.10.0)

```rust
impl Room {
    pub async fn connect(url: &str, token: &str, mut options: RoomOptions)
        -> RoomResult<(Self, mpsc::UnboundedReceiver<RoomEvent>)>;   // tokio mpsc
    pub fn local_participant(&self) -> LocalParticipant;
    pub fn subscribe(&self) -> /* SPIKE: room/mod.rs:932 */;
}
pub type RoomResult<T> = Result<T, RoomError>;
```

- `livekit-0.10.0/src/room/mod.rs:563,963,932,87`.
- `RoomOptions` (`room/mod.rs:436`) is `#[non_exhaustive]` with `Default`: use `..Default::default()`.
- `RoomOptions.e2ee` is `#[deprecated]`; use `encryption: Option<E2eeOptions>`.
- `pub enum RoomEvent` (`room/mod.rs:107-288`): participant connect and disconnect, track publish and subscribe, mute, active speakers, data, connection state, reconnecting. **SPIKE:** whether it is `#[non_exhaustive]`; use a wildcard arm either way.

### Publish (livekit 0.10.0)

```rust
impl LocalParticipant {
    pub async fn publish_track(&self, track: LocalTrack, options: TrackPublishOptions) -> RoomResult<LocalTrackPublication>;
}
pub enum LocalTrack { Audio(LocalAudioTrack), Video(LocalVideoTrack) }
impl LocalAudioTrack { pub fn create_audio_track(name: &str, source: RtcAudioSource) -> LocalAudioTrack; }
pub struct TrackPublishOptions { pub source: TrackSource, /* dtx, red, simulcast */ }   // Default
pub enum TrackSource { Unknown, Camera, Microphone, Screenshare, ScreenshareAudio }
```

- `livekit-0.10.0/src/room/participant/local_participant.rs:357`; `src/room/track/local_track.rs:25`; `src/room/track/local_audio_track.rs:25,53`; `src/room/options.rs:117,156`; `src/room/track/mod.rs:62`.

### Push audio (libwebrtc 0.3.55, via livekit)

```rust
pub enum RtcAudioSource { Native(native::NativeAudioSource) /* ... */ }
impl native::NativeAudioSource {
    pub fn new(options: AudioSourceOptions, sample_rate: u32, num_channels: u32, queue_size_ms: u32) -> NativeAudioSource;
    pub async fn capture_frame(&self, frame: &AudioFrame<'_>) -> Result<(), RtcError>;
}
pub struct AudioFrame<'a> { pub data: Cow<'a, [i16]>, pub sample_rate: u32, pub num_channels: u32, pub samples_per_channel: u32 }
impl AudioFrame<'_> { pub fn new(sample_rate: u32, num_channels: u32, samples_per_channel: u32) -> Self; }
```

- `libwebrtc-0.3.55/src/audio_source.rs:22,45,69,162,170,181,194`; `src/audio_frame.rs:18-27`. `AudioSourceOptions` has `Default`.
- Frames are `i16` PCM at the sample rate and channel count given to `new`.

### Receive audio (libwebrtc 0.3.55, via livekit)

```rust
impl RemoteAudioTrack { pub fn rtc_track(&self) -> RtcAudioTrack; }   // livekit remote_audio_track.rs:86
pub enum RemoteTrack { Audio(RemoteAudioTrack), Video(RemoteVideoTrack) }   // remote_track.rs:25
impl native::NativeAudioStream { pub fn new(audio_track: RtcAudioTrack, sample_rate: i32, num_channels: i32) -> Self; }
// Stream<Item = AudioFrame<'static>>
```

- `libwebrtc-0.3.55/src/audio_stream.rs:18,62,98`. **SPIKE:** module path of `RtcAudioTrack` (believed libwebrtc audio track, unconfirmed).

### Device audio (livekit 0.10.0, ADM path)

```rust
pub struct PlatformAudio;
impl PlatformAudio {
    pub fn new() -> AudioResult<Self>;
    pub fn rtc_source(&self) -> /* SPIKE: platform_audio/mod.rs:419 */;
}
```

- `livekit-0.10.0/src/platform_audio/mod.rs:419,443` (device selection, `set_echo_cancellation` at :443). Use only if the OS mic and speaker go through the SDK. **SPIKE:** choose between this and `NativeAudioSource`.

## What the SDK does NOT provide

Checked against the registry:

- `Room::send_call_notification`, `Room::send_call_notification_if_needed`: NOT FOUND. Lattice builds `m.rtc.notification` with `send_state_event_raw` or `send`.
- `Room::observe_live_location_shares`: NOT FOUND under that name; the real API (matrix-sdk 0.19.1) is
  `Room::live_locations_observer()` → `LiveLocationsObserver::subscribe()`, plus `start_live_location_share`,
  `stop_live_location_share`, `send_location_beacon` (W10 M5, 2026-11-20).
- `Room::rtc_foci`: NOT FOUND. Use the `Client` methods in section 2.
- `/sfu/get`: NOT FOUND.
- Typed `io.element.call.encryption_keys` content: NOT FOUND.
- Typed `m.rtc.member` content: only doc-comment mentions.
- Membership logic: join, leave, renewal before `expires`, delayed-leave scheduling. The SDK types the events; Lattice writes them.
- Ringing UI, push rules, ring timeouts.
- Camera or microphone capture (except the ADM path in `PlatformAudio`).
- Widget hosting (`experimental-widgets`, not enabled).
- Automatic call status (`unstable-msc4426`, not enabled).
- A legacy 1:1 VoIP helper.

## `Room::send_state_event_raw` (W8 uses it for membership)

Default build (`matrix-sdk-0.19.1/src/room/mod.rs:3321-3330`):

```rust
pub async fn send_state_event_raw(
    &self,
    event_type: &str,
    state_key: &str,
    content: impl IntoRawStateEventContent,
) -> Result<send_state_event::v3::Response>;
```

- Calls `self.ensure_room_joined()?` first (`:3330`): fails on a room that is not joined.
- Gated variant (`:3382-3389`, `experimental-encrypted-state-events`, not enabled):

```rust
pub fn send_state_event_raw<'a>(
    &'a self,
    event_type: &'a str,
    state_key: &'a str,
    content: impl IntoRawStateEventContent,
) -> SendRawStateEvent<'a>;
```

- Read helpers: `get_state_events_static` (`room/mod.rs:1330`), `get_state_event` (`:1395`), `get_state_event_static_for_key` (`:1454`).

## Pitfalls

- **libwebrtc download at build time.** livekit uses libwebrtc 0.3.55 and webrtc-sys 0.3.52. Its `build.rs` downloads a prebuilt libwebrtc when the webrtc directory is missing (lines 112-114); `LK_CUSTOM_WEBRTC` (line 29) points to a local copy. The first build needs network access and is slow. See `CONTRIBUTING.md:48`. Keep `calls` out of the default build.
- **Feature leakage.** Keep every `livekit` import in `crates/core` behind `#[cfg(feature = "calls")]`. `ui` uses `core::api` types only (AGENTS.md rule 4).
- **Gated symbols.** Do not use `enable_automatic_call_status`, `clear_call`, `WidgetDriver`, `WidgetSettings`, `encrypt_and_send_raw_to_device`, or the `SendRawStateEvent` variant without the feature enabled through W9.
- **Legacy membership format.** Older clients use a different `m.call.member` shape and state key. Parse both, or skip what cannot be parsed. Test with real events from the reference.
- **Several devices per user.** `active_room_call_participants` lists users. Use `is_device_in_active_room_call` to dedupe by device.
- **Expiry.** `expires` defaults to 4 hours when `None`. The SDK does not drop expired memberships; Lattice checks `created_ts` plus `expires` and renews before expiry.
- **Deprecated options.** `RoomOptions.e2ee` is deprecated (use `encryption`). `RoomOptions` is `#[non_exhaustive]`: never use a struct literal. `Client::rtc_foci` is deprecated.
- **Key indexes.** `set_key` and `set_shared_key` take an index. Rotate with `get_latest_key_index`; respect `key_ring_size`.
- **Unverified items.** Every **SPIKE** item must be confirmed by the spike (8.0) before an implementer uses it.

## Confirmed on the test stack (W8, 2026-11-24, lk-jwt-service 0.10.0, Rust)

- `.well-known/matrix/client` (Synapse, `http://localhost:8008/`) returns
  `"org.matrix.msc4143.rtc_foci": [{"type": "livekit", "livekit_service_url": "http://localhost:8008/livekit/jwt"}]`.
- OpenID: `client.account().request_openid_token()` (`matrix-sdk-0.19.1/src/account.rs:163`) →
  `{access_token, token_type, matrix_server_name, expires_in}`; serialise it as-is into `openid_token`.
- `POST {livekit_service_url}/get_token` (current), body
  `{"room_id", "slot_id": "m.call#ROOM", "openid_token": {..}, "member": {"id", "claimed_user_id", "claimed_device_id"}}`
  → `{"url": "ws://localhost:7880", "jwt"}`. LiveKit room = unpadded base64 SHA-256 of JSON `["<room_id>","<slot_id>"]`
  (slot normalised to `m.call#room`); identity = unpadded base64 SHA-256 of JSON `["<user_id>","<member.id>"]`.
- `POST {livekit_service_url}/sfu/get` (legacy), body `{"room": "<room_id>", "openid_token": {..}, "device_id"}` →
  same response; identity `"<user_id>:<device_id>"`, slot fixed `m.call#room`.
- Both answer 200 with CORS `*`; errors are Matrix-style JSON (`M_UNAUTHORIZED` 401, `M_UNRECOGNIZED` 404).
  JWT TTL 1 h. Fields are `#[serde(default)]`, so a missing field is not rejected: send every field.
- Which endpoint and member id Element Call uses (it decides the LiveKit identity, hence E2EE key mapping) is
  still a SPIKE item (8.0).

## Element Call wire format (8.0 spike, observed 2026-11-24, Element Web v1.12.35 headless, fake media)

Sequence (all 200): `GET /_matrix/client/unstable/org.matrix.msc4143/rtc/transports` →
`PUT /_matrix/client/unstable/org.matrix.msc4140/rooms/{room}/delayed_event/org.matrix.msc3401.call.member/{txn}`
(delayed leave, returns `delay_id`) → `POST /_matrix/client/v3/user/{me}/openid/request_token` →
`POST {livekit_service_url}/sfu/get` `{"room", "openid_token", "device_id", "delay_id", "delay_timeout": 3600000,
"delay_cs_api_url"}` → LiveKit `ws://localhost:7880/rtc/v1` → `PUT .../state/org.matrix.msc3401.call.member/_@bob:localhost_{DEVICE}_m.call`
→ `POST .../delayed_events/{delay_id}/restart` (keep-alive) → mic + camera published →
`PUT .../send/org.matrix.msc4075.rtc.notification/{txn}`. Leave: `POST .../delayed_events/{delay_id}/send`
(the delayed empty membership is sent), LiveKit disconnect.

- **Element Call uses the legacy `/sfu/get`** (log: "Trying to get JWT with legacy endpoint"), so its LiveKit
  identity is `"@user:server:DEVICE"`. Lattice uses `/sfu/get` with `device_id` too, so identities match
  (E2EE keys are keyed by identity).
- Join content (state key `_@bob:localhost_cO8chCr6Nr_m.call`):
  `{"application": "m.call", "call_id": "", "scope": "m.room", "device_id": "cO8chCr6Nr", "expires": 14400000,
  "m.call.intent": "video", "membershipID": "@bob:localhost:cO8chCr6Nr",
  "focus_active": {"type": "livekit", "focus_selection": "multi_sfu"},
  "foci_preferred": [{"type": "livekit", "livekit_alias": "<room id>", "livekit_service_url": "http://localhost:8008/livekit/jwt", "url": "ws://localhost:7880"}]}`.
  Not what ruma's `ActiveLivekitFocus::new()` (`oldest_membership`) produces: write this JSON with
  `send_state_event_raw`, parse leniently.
- Leave content: `{}` (same state key).
- Ring/notify: type **`org.matrix.msc4075.rtc.notification`** (unstable; ruma types `m.rtc.notification`), content
  `{"slot_id": "m.call#ROOM", "notification_type": "notification" | "ring", "lifetime": 90000, "sender_ts",
  "m.call.intent": "video" | "audio", "m.mentions": {"room": true, "user_ids": []}, "msc4354_sticky_key": "m.call#ROOM",
  "m.relates_to": {"rel_type": "m.reference", "event_id": "<own call.member event>"}}`. It tries MSC4354 sticky events
  first and falls back to a normal event (Synapse has no sticky events). Lattice must listen to both type names.
- `delegate_delayed_leave` (homeserver, MSC4195) is called but optional.

## Delayed events on Synapse 1.164 (measured 2026-11-25)

- Create: `PUT /_matrix/client/unstable/org.matrix.msc4140/rooms/{room}/delayed_event/{type}/{txn}`, body
  `{"delay_ms", "state_key", "content"}` → `{"delay_id"}`. ruma 0.25.2's `send_delayed_event::unstable` sends
  `"delay"` and is rejected (400 M_MISSING_PARAM `.delay_ms`): Lattice defines its own request type.
- `POST .../org.matrix.msc4140/delayed_events/{delay_id}/{restart|send|cancel}` `{}` needs the access token (401
  without); ruma types it `NoAccessToken`, so matrix-sdk would send it unauthenticated.
- Element Call: `delay_ms` 3600000, restarts from the client and also hands the leave to lk-jwt
  (`delegate_delayed_leave`, MSC4195 via Synapse). Lattice: 20 s delay, restart every 5 s.

## Call E2EE as Element Call does it (8.3 groundwork, two headless EC clients in an encrypted DM)

- Encrypted room → LiveKit frame encryption on (`encrypted=true` on every track); unencrypted room → off.
- Per-sender keys, `ToDeviceKeyTransport`: each member sends its own key to every other member's device as an
  Olm-encrypted to-device message (`PUT /sendToDevice/m.room.encrypted/...`); "Received key over transport
  @bob:localhost:DEVICE at index N". Inner event type and payload are encrypted on the wire: the 8.3 spike logs
  them on the Lattice side (decrypted to-device handler) before we write the format.
- Element Call installs each key for two LiveKit identities of the sender: the legacy `@user:server:DEVICE`
  (what `/sfu/get` gives) and the hashed `/get_token` identity. Lattice uses the legacy one.
- Rotation ("rollout"): new key index when a member leaves; on join the current key is kept if recent
  ("key is recent enough"). Remote tracks get "MissingKey at index 0" until the key arrives.
- **Key payload (observed 2026-11-25, decrypted on the Lattice side by the spike in the encrypted DM).** Olm-encrypted
  to-device event, type `io.element.call.encryption_keys`, sent by each member to every device of the others:
  `{"keys": {"index": 0, "key": "<base64 of 16 random bytes>"}, "media_key": {"index": 0, "key": "<same>"},
  "member": {"claimed_device_id": "DEV", "id": "@bob:localhost:DEV"}, "member_id": "@bob:localhost:DEV",
  "room_id": "!..."}` (`media_key` duplicates `keys` for newer readers). Received through a plain
  `Raw<AnyToDeviceEvent>` handler (matrix-sdk delivers the decrypted event). Lattice sends the same shape with
  `Encryption::send_encrypted_to_device` and installs keys with `KeyProvider::set_key(identity = member.id, index, key)`.
  Lattice sends the key unpadded (ruma `Base64<Standard>`, as matrix-js-sdk `encodeUnpaddedBase64`) and decodes either.
- Pitfall for tests: a LiveKit client without the key still "receives audio" (encrypted frames decode to noise,
  non-zero samples). E2EE tests must check the tone (e.g. Goertzel at 440 Hz), not non-silence.

## Media (8.2; livekit 0.10.0 / libwebrtc 0.3.55 / nokhwa 0.10.11, read in source 2026-11-25)

- **Audio = `livekit::PlatformAudio`** (`platform_audio/mod.rs`; no feature flag; `Clone`, Arc inside, Send+Sync
  by inference). `new() -> AudioResult<Self>` :443 (fails `PlatformInitFailed` without an audio device: treat
  as "no audio", not as a failed join). Keep one clone alive for the whole call: dropping the last one stops mic
  and speaker. Remote audio plays by itself through the ADM (no NativeAudioStream). Mic track:
  `LocalAudioTrack::create_audio_track("mic", audio.rtc_source())` (`RtcAudioSource::Device`).
  Devices: `recording_devices()` :565 / `playout_devices()` :606 → `{ id, name, index }`; `set_recording_device`
  :706 / `set_playout_device` :795 before start, `switch_recording_device` :882 / `switch_playout_device` :976
  during a call. Processing: `set_echo_cancellation(on, prefer_hw)` :1347, `set_noise_suppression` :1379,
  `set_auto_gain_control` :1363 (defaults all on). Errors `AudioError` (error.rs:21).
- **Mute:** `LocalTrackPublication::mute()/unmute()` (publication/local.rs:81/91; tells the server),
  `is_muted()` :133. Prefer it over `LocalAudioTrack::mute` (local only).
- **Video out:** `NativeVideoSource::new(VideoResolution { width, height }, is_screencast)` (native/video_source.rs:100,
  needs a tokio runtime); `capture_frame(&VideoFrame<I420Buffer>) -> bool` :143; `VideoFrame::new(rotation,
  buffer)`; `I420Buffer::new(w, h)`, `data_mut()`, `strides()`. RGBA → I420: `yuv_helper::abgr_to_i420(src,
  src_stride, y, sy, u, su, v, sv, w, h)` (libyuv "ABGR" = R,G,B,A bytes in memory). Track:
  `LocalVideoTrack::create_video_track("camera", RtcVideoSource::Native(src))`, publish with `TrackSource::Camera`.
- **Video in:** `NativeVideoStream::new(rtc_track, Some(queue))` (native/video_stream.rs:46), items
  `VideoFrame<Box<dyn VideoBuffer>>`; `buffer.to_i420()` then `yuv_helper::i420_to_abgr(.., dst_rgba, w*4, w, h)`.
- **E2EE:** `RoomOptions { encryption: Some(E2eeOptions { encryption_type: EncryptionType::Gcm, key_provider }),
  ..Default::default() }` (room/mod.rs:443; `e2ee` field deprecated). `KeyProviderOptions` defaults: ratchet
  window 16, key ring 16, PBKDF2, salt "LKFrameEncryptionKey".
- **Camera (nokhwa):** `nokhwa::query(ApiBackend::Auto)`; `Camera::new(CameraIndex, RequestedFormat::new::<RgbAFormat>(
  RequestedFormatType::AbsoluteHighestFrameRate))`; `open_stream()` then blocking `frame()?.decode_image::<RgbAFormat>()`.
  `Camera` is NOT Send in our build (`camera-sync-impl` off): own it on one dedicated thread, send RGBA frames out.
  Existing: `platform/src/devices/camera.rs` lists cameras only. No YUYV/RGB24→I420 converter in libwebrtc: decode
  to RGBA first.
- **Screen share (8.5):** `NativeVideoSource::new(VideoResolution, is_screencast: bool)` (`libwebrtc-0.3.55/src/video_source.rs:86`);
  the screen uses `true`. Track `LocalVideoTrack::create_video_track("screen", RtcVideoSource::Native(src))`, published with
  `TrackPublishOptions { source: TrackSource::Screenshare, .. }` (`livekit-0.10.0/src/room/track/mod.rs:66`; `src/room/options.rs:584`:
  screenshare defaults to `MaintainResolution`). Remote side: the same `TrackSource::Screenshare` maps to `VideoSource::Screenshare`.
- Encoder setup uses the resolution given at publish (`compute_video_encodings(width, height, options)`, `options.rs:223`), so
  the screen source is hinted 1920x1080. `push_to_track` builds each I420 buffer at the frame's own size (`calls/video.rs`), so a
  window of another size is sent as it comes. Unverified: the encoder's behaviour on a size change mid-track (needs a live test).
