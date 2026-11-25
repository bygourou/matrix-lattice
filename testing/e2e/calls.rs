//! Spike 8.0 (go/no-go): Lattice joins a MatrixRTC call that Element Call has open in a room, and
//! exchanges audio with it. Bob runs Element Call in a browser; this test is alice. Run it by hand
//! against the testing/ stack, with `LATTICE_SPIKE_ROOM` for the room if it is not named "Random".

use std::borrow::Cow;
use std::time::Duration;

use futures_util::StreamExt;
use lattice_core::api::calls::CallIntent;
use lattice_core::calls::focus::{self, GrantRequest};
use lattice_core::calls::membership;
use livekit::options::TrackPublishOptions;
use livekit::prelude::{
    LocalAudioTrack, LocalTrack, RemoteAudioTrack, RemoteTrack, RoomEvent, RoomOptions, TrackSource,
};
use livekit::webrtc::audio_frame::AudioFrame;
use livekit::webrtc::audio_source::native::NativeAudioSource;
use livekit::webrtc::audio_source::{AudioSourceOptions, RtcAudioSource};
use livekit::webrtc::audio_stream::native::NativeAudioStream;
use matrix_sdk::Client;
use matrix_sdk::config::SyncSettings;
use matrix_sdk::ruma::OwnedRoomId;
use matrix_sdk::ruma::events::AnyToDeviceEvent;
use matrix_sdk::ruma::serde::Raw;

use crate::harness::{STEP, homeserver};

/// The seeded alice of `testing/seed.sh`, who shares "Random" with bob (the browser side).
/// `LATTICE_SPIKE_USER` / `LATTICE_SPIKE_PASSWORD` override it.
fn alice_credentials() -> (String, String) {
    let user = std::env::var("LATTICE_SPIKE_USER").unwrap_or_else(|_| "alice".to_owned());
    let password =
        std::env::var("LATTICE_SPIKE_PASSWORD").unwrap_or_else(|_| format!("{user}-password"));
    (user, password)
}
/// The room name the target falls back to when `LATTICE_SPIKE_ROOM` is not set.
const ROOM_NAME: &str = "Random";
/// How long to wait for the browser user's audio track when `LATTICE_SPIKE_WAIT_SECS` is not set.
const DEFAULT_WAIT_SECS: u64 = 120;
/// Sample rate of the tone and of the remote stream we read.
const SAMPLE_RATE: u32 = 48_000;
/// Mono, as a microphone is.
const CHANNELS: u32 = 1;
/// One 10 ms frame at 48 kHz.
const FRAME_SAMPLES: u32 = 480;
/// Frequency of the tone pushed as microphone audio.
const TONE_HZ: f64 = 440.0;
/// Peak amplitude of the tone, well inside i16.
const AMPLITUDE: f64 = 8_000.0;
/// How long the remote audio is read once it is subscribed.
const READ_FOR: Duration = Duration::from_secs(3);

/// Logs alice in on a client of its own (the harness core does not expose its `Client`).
async fn login_alice() -> Client {
    let client = Client::builder()
        .homeserver_url(homeserver())
        .build()
        .await
        .expect("a client for the test homeserver");
    let (user, password) = alice_credentials();
    client
        .matrix_auth()
        .login_username(&user, &password)
        .initial_device_display_name("lattice spike")
        .send()
        .await
        .expect("alice logs in");
    client
}

/// The joined target room: `LATTICE_SPIKE_ROOM` if set, else the joined room named [`ROOM_NAME`].
async fn target_room(client: &Client) -> Option<matrix_sdk::Room> {
    if let Ok(id) = std::env::var("LATTICE_SPIKE_ROOM") {
        let id = OwnedRoomId::try_from(id.as_str()).expect("LATTICE_SPIKE_ROOM is a room ID");
        return client
            .get_room(&id)
            .filter(|room| room.state() == matrix_sdk::RoomState::Joined);
    }
    for room in client.joined_rooms() {
        let named = room
            .display_name()
            .await
            .is_ok_and(|name| name.to_string() == ROOM_NAME);
        if named {
            return Some(room);
        }
    }
    None
}

/// Syncs until the target room is known, and returns it.
async fn sync_until_room(client: &Client) -> matrix_sdk::Room {
    tokio::time::timeout(STEP, async {
        loop {
            client
                .sync_once(SyncSettings::default().timeout(Duration::from_secs(5)))
                .await
                .expect("sync");
            if let Some(room) = target_room(client).await {
                return room;
            }
        }
    })
    .await
    .expect("the target room is joined by alice")
}

/// Pushes a 440 Hz sine into the microphone source, one 10 ms frame every 10 ms.
async fn push_tone(source: NativeAudioSource) {
    let mut interval = tokio::time::interval(Duration::from_millis(10));
    let mut phase: u64 = 0;
    loop {
        interval.tick().await;
        let samples: Vec<i16> = (0..FRAME_SAMPLES)
            .map(|i| {
                let t = (phase + u64::from(i)) as f64 / f64::from(SAMPLE_RATE);
                (AMPLITUDE * (2.0 * std::f64::consts::PI * TONE_HZ * t).sin()) as i16
            })
            .collect();
        phase += u64::from(FRAME_SAMPLES);
        let frame = AudioFrame {
            data: Cow::Owned(samples),
            sample_rate: SAMPLE_RATE,
            num_channels: CHANNELS,
            samples_per_channel: FRAME_SAMPLES,
        };
        if let Err(err) = source.capture_frame(&frame).await {
            println!("SPIKE capture_frame failed: {err:?}");
            break;
        }
    }
}

#[tokio::test]
#[ignore = "spike: needs the testing/ stack and a browser user in a call; run by hand"]
async fn spike_lattice_joins_element_call() {
    let wait_secs: u64 =
        std::env::var("LATTICE_SPIKE_WAIT_SECS")
            .ok()
            .map_or(DEFAULT_WAIT_SECS, |secs| {
                secs.parse()
                    .expect("LATTICE_SPIKE_WAIT_SECS is a number of seconds")
            });

    // 1. Alice logs in and finds the room. 8.3 groundwork: every to-device event alice receives
    // (decrypted when it was Olm-encrypted) is printed, to learn Element Call's key transport.
    // Test server only: the payload holds call keys.
    let client = login_alice().await;
    client.add_event_handler(|event: Raw<AnyToDeviceEvent>| async move {
        println!("SPIKE to-device {}", event.json().get());
    });
    let room = sync_until_room(&client).await;
    let room_id = room.room_id().to_string();
    let user_id = client.user_id().expect("logged in").to_string();
    let device_id = client.device_id().expect("logged in").to_string();
    println!("SPIKE room={room_id} user={user_id} device={device_id}");

    // 2. The LiveKit focus the homeserver advertises, and a grant to join it.
    let service_url = focus::service_url(&client)
        .await
        .expect("the homeserver advertises a LiveKit focus");
    let member_id = format!("{user_id}:{device_id}");
    let grant = focus::fetch_grant(
        &client,
        &service_url,
        GrantRequest {
            room_id: &room_id,
            user_id: &user_id,
            device_id: &device_id,
            member_id: &member_id,
        },
        None,
    )
    .await
    .expect("the JWT service grants alice a LiveKit token");
    println!("SPIKE focus={service_url} sfu={}", grant.url);

    // 3. Alice's membership, so that Element Call sees her in the call.
    let state_key = membership::state_key(&user_id, &device_id).expect("a valid state key");
    let content = membership::join_content(
        &user_id,
        &device_id,
        &service_url,
        Some(&grant.url),
        &room_id,
        &CallIntent::Audio,
    );
    membership::send_membership(&room, &state_key, content)
        .await
        .expect("the join membership is sent");
    // Keep syncing during the call, so to-device messages (call keys) keep arriving.
    let syncing = tokio::spawn({
        let client = client.clone();
        async move {
            let _ = client.sync(SyncSettings::default()).await;
        }
    });

    // 4. Connect to the SFU, unencrypted.
    let (lk_room, mut events) =
        livekit::Room::connect(&grant.url, &grant.jwt, RoomOptions::default())
            .await
            .expect("connect to the LiveKit SFU");

    // 5. Publish the microphone track, fed with the tone.
    let source = NativeAudioSource::new(AudioSourceOptions::default(), SAMPLE_RATE, CHANNELS, 100);
    let track =
        LocalAudioTrack::create_audio_track("lattice-mic", RtcAudioSource::Native(source.clone()));
    lk_room
        .local_participant()
        .publish_track(
            LocalTrack::Audio(track),
            TrackPublishOptions {
                source: TrackSource::Microphone,
                ..Default::default()
            },
        )
        .await
        .expect("the microphone track is published");
    let pump = tokio::spawn(push_tone(source));

    // 6. Wait for the browser user's audio track to be subscribed.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(wait_secs);
    let remote: Option<(String, RemoteAudioTrack)> = loop {
        let event = match tokio::time::timeout_at(deadline, events.recv()).await {
            Ok(Some(event)) => event,
            Ok(None) => break None,
            Err(_) => break None,
        };
        match event {
            RoomEvent::TrackSubscribed {
                track: RemoteTrack::Audio(audio),
                publication,
                participant,
            } => {
                println!(
                    "SPIKE TrackSubscribed kind=audio source={:?} identity={}",
                    publication.source(),
                    participant.identity()
                );
                break Some((participant.identity().to_string(), audio));
            }
            RoomEvent::ParticipantConnected(participant) => {
                println!(
                    "SPIKE ParticipantConnected identity={}",
                    participant.identity()
                );
            }
            RoomEvent::TrackPublished {
                publication,
                participant,
            } => {
                println!(
                    "SPIKE TrackPublished identity={} kind={:?} source={:?}",
                    participant.identity(),
                    publication.kind(),
                    publication.source()
                );
            }
            RoomEvent::ConnectionStateChanged(state) => {
                println!("SPIKE ConnectionStateChanged {state:?}");
            }
            RoomEvent::Disconnected { reason } => {
                println!("SPIKE Disconnected {reason:?}");
                break None;
            }
            _ => {}
        }
    };

    // 6. Read the remote audio for a few seconds and count the non-silent samples.
    let (identity, nonzero, frames) = match remote {
        Some((identity, audio)) => {
            let mut stream =
                NativeAudioStream::new(audio.rtc_track(), SAMPLE_RATE as i32, CHANNELS as i32);
            let until = tokio::time::Instant::now() + READ_FOR;
            let (mut nonzero, mut frames) = (0usize, 0usize);
            while let Ok(Some(frame)) = tokio::time::timeout_at(until, stream.next()).await {
                frames += 1;
                nonzero += frame.data.iter().filter(|sample| **sample != 0).count();
            }
            (Some(identity), nonzero, frames)
        }
        None => (None, 0, 0),
    };

    // 7. Summary, then leave the call and the room.
    println!(
        "SPIKE remote_identity={} remote_audio_nonzero={nonzero} frames={frames}",
        identity.as_deref().unwrap_or("none")
    );
    membership::send_membership(&room, &state_key, membership::leave_content())
        .await
        .expect("the leave membership is sent");
    lk_room.close().await.expect("the LiveKit room closes");
    pump.abort();
    syncing.abort();
    // Throwaway device: log it out on the server.
    client
        .logout()
        .await
        .expect("alice's spike device logs out");

    // 8. The remote audio was subscribed and carried sound.
    assert!(
        identity.is_some(),
        "no remote audio track was subscribed within {wait_secs} s"
    );
    assert!(nonzero > 0, "the remote audio track carried only silence");
}
