use std::pin::pin;
use std::time::Duration;

use futures_util::StreamExt;
use matrix_sdk::Client;
use matrix_sdk::ruma::MilliSecondsSinceUnixEpoch;
use matrix_sdk::ruma::events::AnyMessageLikeEventContent;
use matrix_sdk::ruma::events::beacon_info::BeaconInfoEventContent;
use matrix_sdk::ruma::events::room::MediaSource;
use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;
use matrix_sdk::ruma::{event_id, room_id};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_ui::timeline::{RoomExt, Timeline};
use serde_json::{Value, json};
use wiremock::matchers::{method, path, path_regex};
use wiremock::{Mock, ResponseTemplate};

use super::*;
use crate::api::timeline::{PollAnswer, PollKind};

/// A logged-in client whose sync delivers `events` into the room, and the room's
/// timeline. `{ME}` in the events stands for the logged-in user.
async fn timeline_with(events: Vec<Value>) -> (MatrixMockServer, Client, Timeline) {
    timeline_with_ephemeral(events, Vec::new()).await
}

/// Like `timeline_with`, and the sync also carries `ephemeral` events (receipts).
///
/// The room is created first and its timeline built before the events are synced:
/// events synced before a timeline exists do not reach it.
async fn timeline_with_ephemeral(
    events: Vec<Value>,
    ephemeral: Vec<Value>,
) -> (MatrixMockServer, Client, Timeline) {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let me = client.user_id().expect("logged in").to_string();
    let events = with_me(events, &me);
    let ephemeral = with_me(ephemeral, &me);
    let room = server
        .sync_joined_room(&client, room_id!("!room:localhost"))
        .await;
    // Boxed: the unboxed future overflows rustc's query depth in this test build.
    let timeline = Box::pin(room.timeline()).await.expect("timeline builds");
    let sync = json!({
        "next_batch": "s2",
        "rooms": { "join": { "!room:localhost": {
            "timeline": { "events": events, "limited": false, "prev_batch": "t1" },
            "state": { "events": [] },
            "ephemeral": { "events": ephemeral }
        } } }
    });
    Mock::given(method("GET"))
        .and(path("/_matrix/client/v3/sync"))
        .respond_with(ResponseTemplate::new(200).set_body_json(sync))
        .mount(server.server())
        .await;
    client
        .sync_once(Default::default())
        .await
        .expect("sync succeeds");
    (server, client, timeline)
}

/// Replaces the `{ME}` placeholder in the JSON of `values` by the user ID `me`.
fn with_me(values: Vec<Value>, me: &str) -> Vec<Value> {
    serde_json::from_str(&Value::Array(values).to_string().replace("{ME}", me))
        .expect("events are JSON")
}

fn message(id: &str, sender: &str, content: Value) -> Value {
    json!({
        "type": "m.room.message",
        "event_id": id,
        "sender": sender,
        "origin_server_ts": 1_700_000_000_000u64,
        "content": content,
    })
}

/// Converts every event item of `timeline`, in order.
async fn event_items(timeline: &Timeline, own: &SdkUserId) -> Vec<EventItem> {
    timeline
        .items()
        .await
        .iter()
        .filter_map(|item| match to_vm(item, own).kind {
            TimelineItemKind::Event(event) => Some(*event),
            TimelineItemKind::Virtual(_) => None,
        })
        .collect()
}

fn remote(event: &EventItem, id: &str) -> bool {
    event.key == EventKey::Remote(EventId::from(id))
}

#[tokio::test]
async fn text_message_keeps_body_and_sanitised_html() {
    let (_server, client, timeline) = timeline_with(vec![message(
        "$text:localhost",
        "@alice:localhost",
        json!({
            "msgtype": "m.text",
            "body": "hello",
            "format": "org.matrix.custom.html",
            "formatted_body": "<b>hello</b><script>x</script>"
        }),
    )])
    .await;
    let own = client.user_id().expect("logged in").to_owned();

    let events = event_items(&timeline, &own).await;

    let [event] = events.as_slice() else {
        panic!("expected one event, got {events:?}");
    };
    assert!(remote(event, "$text:localhost"));
    assert_eq!(event.sender, UserId::from("@alice:localhost"));
    assert!(!event.is_own);
    assert_eq!(event.shield, None, "a plain room has no shield");
    assert_eq!(event.send_state, None);
    let TimelineContent::Message(message) = &event.content else {
        panic!("expected a message, got {:?}", event.content);
    };
    assert_eq!(message.body, "hello");
    assert_eq!(message.kind, MessageKind::Text);
    let html = message.formatted_html.as_deref().expect("html kept");
    assert!(html.contains("<b>hello</b>"), "{html}");
    assert!(!html.contains("script"), "{html}");
}

#[tokio::test]
async fn room_mention_is_kept_for_remote_and_own_messages() {
    let (_server, client, timeline) = timeline_with(vec![
        message(
            "$remote:localhost",
            "@alice:localhost",
            json!({
                "msgtype": "m.text",
                "body": "@room look",
                "m.mentions": { "room": true }
            }),
        ),
        message(
            "$own:localhost",
            "{ME}",
            json!({
                "msgtype": "m.text",
                "body": "@room me",
                "m.mentions": { "room": true }
            }),
        ),
        message(
            "$plain:localhost",
            "@alice:localhost",
            json!({ "msgtype": "m.text", "body": "@room typed" }),
        ),
    ])
    .await;
    let own = client.user_id().expect("logged in").to_owned();

    let events = event_items(&timeline, &own).await;

    assert!(!events[0].is_own && events[1].is_own);
    let mentions: Vec<bool> = events
        .iter()
        .map(|event| match &event.content {
            TimelineContent::Message(message) => message.mentions_room,
            other => panic!("expected a message, got {other:?}"),
        })
        .collect();
    assert_eq!(mentions, [true, true, false]);
}

#[tokio::test]
async fn location_keeps_its_geo_uri_and_description() {
    let (_server, client, timeline) = timeline_with(vec![
        message(
            "$pin:localhost",
            "@alice:localhost",
            json!({
                "msgtype": "m.location",
                "body": "Cafe",
                "geo_uri": "geo:48.85660,2.35220",
                "org.matrix.msc3488.location": {
                    "uri": "geo:48.85660,2.35220",
                    "description": "Cafe"
                }
            }),
        ),
        message(
            "$bare:localhost",
            "@alice:localhost",
            json!({
                "msgtype": "m.location",
                "body": "Location at geo:-33.5,151.25",
                "geo_uri": "geo:-33.5,151.25"
            }),
        ),
    ])
    .await;
    let own = client.user_id().expect("logged in").to_owned();

    let events = event_items(&timeline, &own).await;

    let [pin, bare] = events.as_slice() else {
        panic!("expected two events, got {events:?}");
    };
    let TimelineContent::Message(message) = &pin.content else {
        panic!("expected a message, got {:?}", pin.content);
    };
    assert_eq!(
        message.kind,
        MessageKind::Location {
            geo_uri: "geo:48.85660,2.35220".to_owned(),
            description: Some("Cafe".to_owned()),
        }
    );
    let TimelineContent::Message(message) = &bare.content else {
        panic!("expected a message, got {:?}", bare.content);
    };
    assert_eq!(
        message.kind,
        MessageKind::Location {
            geo_uri: "geo:-33.5,151.25".to_owned(),
            description: None,
        }
    );
}

#[tokio::test]
async fn voice_event_maps_to_voice_kind() {
    let (_server, client, timeline) = timeline_with(vec![message(
        "$voice:localhost",
        "@alice:localhost",
        json!({
            "msgtype": "m.audio",
            "body": "Voice message",
            "url": "mxc://localhost/voice",
            "info": { "mimetype": "audio/ogg", "size": 1234, "duration": 9000 },
            "org.matrix.msc1767.audio": {
                "duration": 4200,
                "waveform": [0, 512, 1024, 2048]
            },
            "org.matrix.msc3245.voice": {}
        }),
    )])
    .await;
    let own = client.user_id().expect("logged in").to_owned();

    let events = event_items(&timeline, &own).await;

    let TimelineContent::Message(message) = &events[0].content else {
        panic!("expected a message, got {:?}", events[0].content);
    };
    let MessageKind::Voice(voice) = &message.kind else {
        panic!("expected a voice message, got {:?}", message.kind);
    };
    assert_eq!(voice.file.source.uri, MxcUri::from("mxc://localhost/voice"));
    assert_eq!(voice.file.size, Some(1234));
    assert_eq!(voice.file.mimetype.as_deref(), Some("audio/ogg"));
    // The MSC1767 duration wins over `info.duration`.
    assert_eq!(voice.duration_ms, Some(4200));
    // Scaled from 0..=1024 to 0..=1; the amplitude above 1024 is clamped.
    assert_eq!(voice.waveform, vec![0.0, 0.5, 1.0, 1.0]);
}

#[tokio::test]
async fn voice_duration_falls_back_to_info() {
    let (_server, client, timeline) = timeline_with(vec![message(
        "$voice:localhost",
        "@alice:localhost",
        json!({
            "msgtype": "m.audio",
            "body": "Voice message",
            "url": "mxc://localhost/voice",
            "info": { "duration": 9000 },
            "org.matrix.msc3245.voice": {}
        }),
    )])
    .await;
    let own = client.user_id().expect("logged in").to_owned();

    let events = event_items(&timeline, &own).await;

    let TimelineContent::Message(message) = &events[0].content else {
        panic!("expected a message, got {:?}", events[0].content);
    };
    let MessageKind::Voice(voice) = &message.kind else {
        panic!("expected a voice message, got {:?}", message.kind);
    };
    assert_eq!(voice.duration_ms, Some(9000));
    assert!(voice.waveform.is_empty());
}

#[tokio::test]
async fn audio_without_voice_stays_audio() {
    let (_server, client, timeline) = timeline_with(vec![message(
        "$song:localhost",
        "@alice:localhost",
        json!({
            "msgtype": "m.audio",
            "body": "song.mp3",
            "url": "mxc://localhost/song",
            "info": { "mimetype": "audio/mpeg", "duration": 9000 },
            "org.matrix.msc1767.audio": { "duration": 9000, "waveform": [512] }
        }),
    )])
    .await;
    let own = client.user_id().expect("logged in").to_owned();

    let events = event_items(&timeline, &own).await;

    let TimelineContent::Message(message) = &events[0].content else {
        panic!("expected a message, got {:?}", events[0].content);
    };
    let MessageKind::Audio(file) = &message.kind else {
        panic!("expected audio, got {:?}", message.kind);
    };
    assert_eq!(file.mimetype.as_deref(), Some("audio/mpeg"));
}

#[tokio::test]
async fn plain_image_has_its_url_and_size() {
    let (_server, client, timeline) = timeline_with(vec![message(
        "$img:localhost",
        "@alice:localhost",
        json!({
            "msgtype": "m.image",
            "body": "cat.png",
            "url": "mxc://localhost/plain",
            "info": { "w": 640, "h": 480, "mimetype": "image/png" }
        }),
    )])
    .await;
    let own = client.user_id().expect("logged in").to_owned();

    let events = event_items(&timeline, &own).await;

    let TimelineContent::Message(message) = &events[0].content else {
        panic!("expected a message, got {:?}", events[0].content);
    };
    let MessageKind::Image(image) = &message.kind else {
        panic!("expected an image, got {:?}", message.kind);
    };
    assert_eq!(image.source.uri, MxcUri::from("mxc://localhost/plain"));
    assert_eq!((image.width, image.height), (Some(640), Some(480)));
    assert_eq!(image.mimetype.as_deref(), Some("image/png"));
    let source: MediaSource = serde_json::from_str(&image.source.source_json).expect("json");
    assert!(matches!(source, MediaSource::Plain(_)));
}

#[tokio::test]
async fn encrypted_image_keeps_the_ciphertext_uri_and_key() {
    let file = json!({
        "url": "mxc://localhost/cipher",
        "key": {
            "kty": "oct", "alg": "A256CTR", "ext": true,
            "key_ops": ["encrypt", "decrypt"],
            "k": "A".repeat(43)
        },
        "iv": "A".repeat(22),
        "hashes": { "sha256": "A".repeat(43) },
        "v": "v2"
    });
    let (_server, client, timeline) = timeline_with(vec![message(
        "$enc:localhost",
        "@alice:localhost",
        json!({ "msgtype": "m.image", "body": "secret.png", "file": file }),
    )])
    .await;
    let own = client.user_id().expect("logged in").to_owned();

    let events = event_items(&timeline, &own).await;

    let TimelineContent::Message(message) = &events[0].content else {
        panic!("expected a message, got {:?}", events[0].content);
    };
    let MessageKind::Image(image) = &message.kind else {
        panic!("expected an image, got {:?}", message.kind);
    };
    assert_eq!(image.source.uri, MxcUri::from("mxc://localhost/cipher"));
    let source: MediaSource = serde_json::from_str(&image.source.source_json).expect("json");
    assert!(matches!(source, MediaSource::Encrypted(_)), "{source:?}");
}

#[tokio::test]
async fn image_keeps_the_blurhash_the_sender_gave() {
    let (_server, client, timeline) = timeline_with(vec![message(
        "$blur:localhost",
        "@alice:localhost",
        json!({
            "msgtype": "m.image",
            "body": "cat.png",
            "url": "mxc://localhost/blur",
            "info": { "w": 4, "h": 4, "xyz.amorgan.blurhash": "LEHV6nWB2yk8pyo0adR*.7kCMdnj" }
        }),
    )])
    .await;
    let own = client.user_id().expect("logged in").to_owned();

    let events = event_items(&timeline, &own).await;

    let TimelineContent::Message(message) = &events[0].content else {
        panic!("expected a message, got {:?}", events[0].content);
    };
    let MessageKind::Image(image) = &message.kind else {
        panic!("expected an image, got {:?}", message.kind);
    };
    assert_eq!(
        image.blurhash.as_deref(),
        Some("LEHV6nWB2yk8pyo0adR*.7kCMdnj")
    );
}

#[tokio::test]
async fn image_keeps_whether_the_sender_says_it_is_animated() {
    let image = |id: &str, info: Value| {
        let content = json!({
            "msgtype": "m.image",
            "body": "cat.png",
            "url": "mxc://localhost/cat",
            "info": info,
        });
        message(id, "@alice:localhost", content)
    };
    let (_server, client, timeline) = timeline_with(vec![
        image("$still:localhost", json!({ "is_animated": false })),
        image("$moves:localhost", json!({ "is_animated": true })),
        image("$silent:localhost", json!({ "w": 4, "h": 4 })),
    ])
    .await;
    let own = client.user_id().expect("logged in").to_owned();

    let events = event_items(&timeline, &own).await;

    let flags: Vec<Option<bool>> = events
        .iter()
        .filter_map(|event| match &event.content {
            TimelineContent::Message(message) => match &message.kind {
                MessageKind::Image(image) => Some(image.is_animated),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(flags, [Some(false), Some(true), None]);
}

#[tokio::test]
async fn reactions_are_grouped_by_key_in_order() {
    let annotation = |id: &str, sender: &str, key: &str| {
        json!({
            "type": "m.reaction",
            "event_id": id,
            "sender": sender,
            "origin_server_ts": 1_700_000_000_001u64,
            "content": { "m.relates_to": {
                "rel_type": "m.annotation",
                "event_id": "$text:localhost",
                "key": key
            } }
        })
    };
    let (_server, client, timeline) = timeline_with(vec![
        message(
            "$text:localhost",
            "@alice:localhost",
            json!({ "msgtype": "m.text", "body": "react to me" }),
        ),
        annotation("$r1:localhost", "@alice:localhost", "👍"),
        annotation("$r2:localhost", "@bob:localhost", "👍"),
        annotation("$r3:localhost", "@bob:localhost", "🎉"),
    ])
    .await;
    let own = client.user_id().expect("logged in").to_owned();

    let events = event_items(&timeline, &own).await;

    let reactions = &events[0].reactions;
    assert_eq!(reactions.len(), 2, "{reactions:?}");
    assert_eq!(reactions[0].key, "👍");
    assert_eq!(
        reactions[0].senders,
        vec![
            UserId::from("@alice:localhost"),
            UserId::from("@bob:localhost")
        ]
    );
    assert!(!reactions[0].reacted_by_me);
    assert_eq!(reactions[1].key, "🎉");
    assert_eq!(reactions[1].senders, vec![UserId::from("@bob:localhost")]);
}

#[tokio::test]
async fn own_reaction_sets_reacted_by_me() {
    let (_server, client, timeline) = timeline_with(vec![
        message(
            "$text:localhost",
            "@alice:localhost",
            json!({ "msgtype": "m.text", "body": "react to me" }),
        ),
        json!({
            "type": "m.reaction",
            "event_id": "$mine:localhost",
            "sender": "{ME}",
            "origin_server_ts": 1_700_000_000_001u64,
            "content": { "m.relates_to": {
                "rel_type": "m.annotation",
                "event_id": "$text:localhost",
                "key": "👍"
            } }
        }),
    ])
    .await;
    let own = client.user_id().expect("logged in").to_owned();

    let events = event_items(&timeline, &own).await;

    assert!(events[0].reactions[0].reacted_by_me);
}

/// A poll from alice, `$poll:localhost`, with two answers and one selection.
/// A disclosed poll by alice, with two answers and one selection.
fn poll_start() -> Value {
    poll_start_with_kind("org.matrix.msc3381.poll.disclosed")
}

/// A poll by alice of the wire kind `kind`, with two answers and one selection.
fn poll_start_with_kind(kind: &str) -> Value {
    json!({
        "type": "org.matrix.msc3381.poll.start",
        "event_id": "$poll:localhost",
        "sender": "@alice:localhost",
        "origin_server_ts": 1_700_000_000_000u64,
        "content": {
            "org.matrix.msc3381.poll.start": {
                "question": { "org.matrix.msc1767.text": "Lunch?" },
                "kind": kind,
                "max_selections": 1,
                "answers": [
                    { "id": "0", "org.matrix.msc1767.text": "Pizza" },
                    { "id": "1", "org.matrix.msc1767.text": "Soup" }
                ]
            },
            "org.matrix.msc1767.text": "Lunch?"
        }
    })
}

/// A vote by `sender` for the answer `answer`, on `$poll:localhost`, at `ts` ms.
fn poll_vote_at(sender: &str, answer: &str, ts: u64) -> Value {
    json!({
        "type": "org.matrix.msc3381.poll.response",
        "event_id": format!("$vote-{answer}-{ts}:localhost"),
        "sender": sender,
        "origin_server_ts": ts,
        "content": {
            "org.matrix.msc3381.poll.response": { "answers": [answer] },
            "m.relates_to": { "rel_type": "m.reference", "event_id": "$poll:localhost" }
        }
    })
}

/// A vote by `sender` for the answer `answer`, on `$poll:localhost`.
fn poll_vote(sender: &str, answer: &str) -> Value {
    poll_vote_at(sender, answer, 1_700_000_000_001)
}

#[tokio::test]
async fn poll_start_maps_answers_when_disclosed() {
    let (_server, client, timeline) = timeline_with(vec![poll_start()]).await;
    let own = client.user_id().expect("logged in").to_owned();

    let events = event_items(&timeline, &own).await;

    let TimelineContent::Poll(poll) = &events[0].content else {
        panic!("not a poll: {:?}", events[0].content);
    };
    assert_eq!(poll.question, "Lunch?");
    assert_eq!(poll.kind, PollKind::Disclosed);
    assert_eq!(poll.max_selections, 1);
    assert_eq!(
        poll.answers,
        vec![
            PollAnswer {
                id: "0".to_owned(),
                text: "Pizza".to_owned(),
                votes: 0,
            },
            PollAnswer {
                id: "1".to_owned(),
                text: "Soup".to_owned(),
                votes: 0,
            },
        ]
    );
    assert!(!poll.ended);
}

#[tokio::test]
async fn poll_start_maps_undisclosed_kind_when_undisclosed() {
    let (_server, client, timeline) = timeline_with(vec![poll_start_with_kind(
        "org.matrix.msc3381.poll.undisclosed",
    )])
    .await;
    let own = client.user_id().expect("logged in").to_owned();

    let events = event_items(&timeline, &own).await;

    let TimelineContent::Poll(poll) = &events[0].content else {
        panic!("not a poll: {:?}", events[0].content);
    };
    assert_eq!(poll.kind, PollKind::Undisclosed);
}

#[tokio::test]
async fn poll_vote_replaces_the_earlier_one_when_same_user_votes_again() {
    let (_server, client, timeline) = timeline_with(vec![
        poll_start(),
        poll_vote_at("{ME}", "0", 1_700_000_000_001),
        poll_vote_at("{ME}", "1", 1_700_000_000_002),
    ])
    .await;
    let own = client.user_id().expect("logged in").to_owned();

    let events = event_items(&timeline, &own).await;

    let TimelineContent::Poll(poll) = &events[0].content else {
        panic!("not a poll: {:?}", events[0].content);
    };
    assert_eq!(poll.total_votes, 1);
    assert_eq!(poll.answers[0].votes, 0);
    assert_eq!(poll.answers[1].votes, 1);
    assert_eq!(poll.own_votes, vec!["1".to_owned()]);
}

#[tokio::test]
async fn poll_votes_after_end_are_ignored_when_they_arrive_late() {
    let (_server, client, timeline) = timeline_with(vec![
        poll_start(),
        json!({
            "type": "org.matrix.msc3381.poll.end",
            "event_id": "$end:localhost",
            "sender": "@alice:localhost",
            "origin_server_ts": 1_700_000_000_002u64,
            "content": {
                "org.matrix.msc1767.text": "The poll has ended.",
                "org.matrix.msc3381.poll.end": {},
                "m.relates_to": { "rel_type": "m.reference", "event_id": "$poll:localhost" }
            }
        }),
        poll_vote_at("@bob:localhost", "0", 1_700_000_000_003),
    ])
    .await;
    let own = client.user_id().expect("logged in").to_owned();

    let events = event_items(&timeline, &own).await;

    let TimelineContent::Poll(poll) = &events[0].content else {
        panic!("not a poll: {:?}", events[0].content);
    };
    assert!(poll.ended);
    assert_eq!(poll.total_votes, 0, "a vote sent after the end was counted");
    assert_eq!(poll.answers[0].votes, 0);
}

#[tokio::test]
async fn poll_votes_count_per_answer_when_several_users_vote() {
    let (_server, client, timeline) = timeline_with(vec![
        poll_start(),
        poll_vote("@alice:localhost", "1"),
        poll_vote("{ME}", "0"),
    ])
    .await;
    let own = client.user_id().expect("logged in").to_owned();

    let events = event_items(&timeline, &own).await;

    let TimelineContent::Poll(poll) = &events[0].content else {
        panic!("not a poll: {:?}", events[0].content);
    };
    assert_eq!(poll.total_votes, 2);
    assert_eq!(poll.answers[0].votes, 1);
    assert_eq!(poll.answers[1].votes, 1);
    assert_eq!(poll.own_votes, vec!["0".to_owned()]);
}

#[tokio::test]
async fn poll_end_marks_the_poll_ended() {
    let (_server, client, timeline) = timeline_with(vec![
        poll_start(),
        json!({
            "type": "org.matrix.msc3381.poll.end",
            "event_id": "$end:localhost",
            "sender": "@alice:localhost",
            "origin_server_ts": 1_700_000_000_002u64,
            "content": {
                "org.matrix.msc1767.text": "The poll has ended.",
                "org.matrix.msc3381.poll.end": {},
                "m.relates_to": { "rel_type": "m.reference", "event_id": "$poll:localhost" }
            }
        }),
    ])
    .await;
    let own = client.user_id().expect("logged in").to_owned();

    let events = event_items(&timeline, &own).await;

    let TimelineContent::Poll(poll) = &events[0].content else {
        panic!("not a poll: {:?}", events[0].content);
    };
    assert!(poll.ended);
}

#[tokio::test]
async fn poll_end_refused_by_the_check_stays_open() {
    let (_server, client, timeline) = timeline_with(vec![
        poll_start(),
        json!({
            "type": "org.matrix.msc3381.poll.end",
            "event_id": "$end:localhost",
            "sender": "@bob:localhost",
            "origin_server_ts": 1_700_000_000_002u64,
            "content": {
                "org.matrix.msc1767.text": "The poll has ended.",
                "org.matrix.msc3381.poll.end": {},
                "m.relates_to": { "rel_type": "m.reference", "event_id": "$poll:localhost" }
            }
        }),
    ])
    .await;
    let own = client.user_id().expect("logged in").to_owned();
    let ends = PollEnds::default();
    ends.store(event_id!("$poll:localhost"), false);

    let items = timeline.items().await;
    let events: Vec<EventItem> = items
        .iter()
        .filter_map(|item| match to_vm_strict(item, &own, false, &ends).kind {
            TimelineItemKind::Event(event) => Some(*event),
            TimelineItemKind::Virtual(_) => None,
        })
        .collect();

    let TimelineContent::Poll(poll) = &events[0].content else {
        panic!("not a poll: {:?}", events[0].content);
    };
    assert!(!poll.ended);
}

#[tokio::test]
async fn read_by_leaves_out_the_logged_in_user() {
    let receipt = json!({
        "type": "m.receipt",
        "content": { "$text:localhost": { "m.read": {
            "@bob:localhost": { "ts": 1_700_000_000_002u64 },
            "{ME}": { "ts": 1_700_000_000_003u64 }
        } } }
    });
    let (_server, client, timeline) = timeline_with_ephemeral(
        vec![message(
            "$text:localhost",
            "@alice:localhost",
            json!({ "msgtype": "m.text", "body": "read me" }),
        )],
        vec![receipt],
    )
    .await;
    let own = client.user_id().expect("logged in").to_owned();

    let events = event_items(&timeline, &own).await;

    // The sender's implicit receipt (@alice) is kept; only the logged-in user is left out.
    let own_id = UserId::from(own.to_string());
    assert!(events[0].read_by.contains(&UserId::from("@bob:localhost")));
    assert!(
        !events[0].read_by.contains(&own_id),
        "{:?}",
        events[0].read_by
    );
}

#[tokio::test]
async fn reply_keeps_a_preview_of_the_replied_event() {
    let (_server, client, timeline) = timeline_with(vec![
        message(
            "$first:localhost",
            "@alice:localhost",
            json!({ "msgtype": "m.text", "body": "hello" }),
        ),
        message(
            "$reply:localhost",
            "@bob:localhost",
            json!({
                "msgtype": "m.text",
                "body": "hi back",
                "m.relates_to": { "m.in_reply_to": { "event_id": "$first:localhost" } }
            }),
        ),
    ])
    .await;
    let own = client.user_id().expect("logged in").to_owned();

    let events = event_items(&timeline, &own).await;

    let reply = events
        .iter()
        .find(|event| remote(event, "$reply:localhost"))
        .expect("the reply is in the timeline");
    let details = reply.in_reply_to.as_ref().expect("the reply has details");
    assert_eq!(details.event, EventId::from("$first:localhost"));
    let preview = details
        .preview
        .as_ref()
        .expect("the replied event is loaded");
    assert_eq!(preview.sender, UserId::from("@alice:localhost"));
    assert_eq!(preview.body, "hello");
    assert_eq!(preview.media, None);
}

#[tokio::test]
async fn reply_preview_keeps_the_kind_of_a_media_message() {
    let (_server, client, timeline) = timeline_with(vec![
        message(
            "$image:localhost",
            "@alice:localhost",
            json!({
                "msgtype": "m.image",
                "body": "photo.png",
                "url": "mxc://localhost/plain",
                "info": { "w": 640, "h": 480, "mimetype": "image/png" }
            }),
        ),
        message(
            "$reply:localhost",
            "@bob:localhost",
            json!({
                "msgtype": "m.text",
                "body": "nice",
                "m.relates_to": { "m.in_reply_to": { "event_id": "$image:localhost" } }
            }),
        ),
    ])
    .await;
    let own = client.user_id().expect("logged in").to_owned();

    let events = event_items(&timeline, &own).await;

    let reply = events
        .iter()
        .find(|event| remote(event, "$reply:localhost"))
        .expect("the reply is in the timeline");
    let preview = reply
        .in_reply_to
        .as_ref()
        .and_then(|details| details.preview.as_ref())
        .expect("the replied image is loaded");
    assert_eq!(preview.body, "photo.png");
    assert_eq!(preview.media, Some(ReplyMediaKind::Image));
}

#[tokio::test]
async fn reply_preview_shows_the_question_when_replying_to_a_poll() {
    let (_server, client, timeline) = timeline_with(vec![
        poll_start(),
        message(
            "$reply:localhost",
            "@bob:localhost",
            json!({
                "msgtype": "m.text",
                "body": "pizza please",
                "m.relates_to": { "m.in_reply_to": { "event_id": "$poll:localhost" } }
            }),
        ),
    ])
    .await;
    let own = client.user_id().expect("logged in").to_owned();

    let events = event_items(&timeline, &own).await;

    let reply = events
        .iter()
        .find(|event| remote(event, "$reply:localhost"))
        .expect("the reply is in the timeline");
    let preview = reply
        .in_reply_to
        .as_ref()
        .and_then(|details| details.preview.as_ref())
        .expect("the replied poll is loaded");
    assert_eq!(preview.body, "Lunch?");
}

#[tokio::test]
async fn redacted_message_is_marked_redacted() {
    let (_server, client, timeline) = timeline_with(vec![json!({
        "type": "m.room.message",
        "event_id": "$gone:localhost",
        "sender": "@alice:localhost",
        "origin_server_ts": 1_700_000_000_000u64,
        "content": {},
        "unsigned": { "redacted_because": {
            "type": "m.room.redaction",
            "event_id": "$red:localhost",
            "sender": "@alice:localhost",
            "origin_server_ts": 1_700_000_000_001u64,
            "redacts": "$gone:localhost",
            "content": {}
        } }
    })])
    .await;
    let own = client.user_id().expect("logged in").to_owned();

    let events = event_items(&timeline, &own).await;

    let [event] = events.as_slice() else {
        panic!("expected one event, got {events:?}");
    };
    assert!(
        matches!(event.content, TimelineContent::Redacted),
        "{:?}",
        event.content
    );
    // The redaction event has no reason and its sender removed the message.
    let redaction = event.redaction.as_ref().expect("redaction is read");
    assert_eq!(redaction.by, UserId::from("@alice:localhost".to_owned()));
    assert_eq!(redaction.reason, None);
}

#[tokio::test]
async fn undecryptable_message_gives_a_reason() {
    let (_server, client, timeline) = timeline_with(vec![json!({
        "type": "m.room.encrypted",
        "event_id": "$utd:localhost",
        "sender": "@alice:localhost",
        "origin_server_ts": 1_700_000_000_000u64,
        "content": {
            "algorithm": "m.megolm.v1.aes-sha2",
            "ciphertext": "AwgAEnBGv",
            "sender_key": "Gp4QmZp5y1g6Rj9T3kmXwRZdv4wAjOTxU9mqh1A9GBY",
            "session_id": "Sess",
            "device_id": "DEV"
        }
    })])
    .await;
    let own = client.user_id().expect("logged in").to_owned();

    let events = event_items(&timeline, &own).await;

    let [event] = events.as_slice() else {
        panic!("expected one event, got {events:?}");
    };
    // A shield needs encryption info, which only a decrypted event has: none here.
    assert_eq!(event.shield, None);
    assert!(
        matches!(&event.content, TimelineContent::UnableToDecrypt { reason, .. } if !reason.is_empty()),
        "{:?}",
        event.content
    );
}

#[tokio::test]
async fn historical_utd_is_kept_in_live_timeline() {
    let (_server, client, timeline) = timeline_with(vec![json!({
        "type": "m.room.encrypted",
        "event_id": "$historical:localhost",
        "sender": "@alice:localhost",
        "origin_server_ts": 1_700_000_000_000u64,
        "unsigned": { "membership": "leave" },
        "content": {
            "algorithm": "m.megolm.v1.aes-sha2",
            "ciphertext": "AwgAEnBGv",
            "sender_key": "Gp4QmZp5y1g6Rj9T3kmXwRZdv4wAjOTxU9mqh1A9GBY",
            "session_id": "Sess",
            "device_id": "DEV"
        }
    })])
    .await;
    let own = client.user_id().expect("logged in").to_owned();

    let events = event_items(&timeline, &own).await;

    assert!(
        events.iter().any(|e| remote(e, "$historical:localhost")),
        "historical UTD dropped: {events:?}"
    );
}

#[tokio::test]
async fn join_gives_the_display_name() {
    let (_server, client, timeline) = timeline_with(vec![json!({
        "type": "m.room.member",
        "event_id": "$join:localhost",
        "sender": "@alice:localhost",
        "origin_server_ts": 1_700_000_000_000u64,
        "state_key": "@alice:localhost",
        "content": {
            "membership": "join",
            "displayname": "Alice A."
        }
    })])
    .await;
    let own = client.user_id().expect("logged in").to_owned();

    let events = event_items(&timeline, &own).await;

    let [event] = events.as_slice() else {
        panic!("expected one event, got {events:?}");
    };
    assert!(
        matches!(&event.content, TimelineContent::Membership(m) if m.user_name.as_deref() == Some("Alice A.")),
        "{:?}",
        event.content
    );
}

#[test]
fn megolm_utd_carries_typed_cause() {
    let (text, reason) = megolm_utd(&UtdCause::SentBeforeWeJoined);
    assert_eq!(reason, UtdReason::SentBeforeJoined);
    assert_eq!(text, "Sent before you joined the room");

    let (_, reason) = megolm_utd(&UtdCause::WithheldBySender);
    assert_eq!(reason, UtdReason::WithheldBySender);
}

#[test]
fn megolm_utd_labels_messages_sent_before_this_device() {
    // The SDK says "sent before this device existed" with two causes: no backup on the server,
    // or a backup this unverified device cannot use. Each reaches the UI as its own reason.
    let (text, reason) = megolm_utd(&UtdCause::HistoricalMessageAndBackupIsDisabled);
    assert_eq!(reason, UtdReason::HistoricalNoBackup);
    assert_eq!(text, "Old message, and key backup is turned off");

    let (text, reason) = megolm_utd(&UtdCause::HistoricalMessageAndDeviceIsUnverified);
    assert_eq!(reason, UtdReason::HistoricalUnverifiedDevice);
    assert_eq!(text, "Old message from a device that is not verified");

    // Any other cause keeps the generic reason.
    let (_, reason) = megolm_utd(&UtdCause::Unknown);
    assert_eq!(reason, UtdReason::Unknown);
}

#[tokio::test]
async fn local_echo_is_sending_then_sent() {
    let (server, client, timeline) = timeline_with(Vec::new()).await;
    let own = client.user_id().expect("logged in").to_owned();
    // The send queue reads the encryption state first: an unencrypted room answers 404.
    Box::pin(
        Mock::given(method("GET"))
            .and(path_regex(
                r"^/_matrix/client/v3/rooms/.*/state/m\.room\.encryption/?$",
            ))
            .respond_with(
                ResponseTemplate::new(404).set_body_json(
                    json!({ "errcode": "M_NOT_FOUND", "error": "No encryption event" }),
                ),
            )
            .mount(server.server()),
    )
    .await;
    Box::pin(
        server
            .mock_room_send()
            .with_delay(Duration::from_millis(300))
            .ok(event_id!("$sent:localhost"))
            .expect(1)
            .mount(),
    )
    .await;
    let (_, diffs) = timeline.subscribe().await;
    let mut diffs = pin!(diffs);
    Box::pin(timeline.send(AnyMessageLikeEventContent::RoomMessage(
        RoomMessageEventContent::text_plain("queued"),
    )))
    .await
    .expect("send queues");

    // The queue reports the echo asynchronously: wait for the first diff that has it.
    let pending = tokio::time::timeout(
        Duration::from_secs(5),
        Box::pin(async {
            loop {
                let items = event_items(&timeline, &own).await;
                if !items.is_empty() {
                    return items;
                }
                // A closed stream ends the wait with no items: the assert below fails.
                if diffs.next().await.is_none() {
                    return items;
                }
            }
        }),
    )
    .await
    .expect("local echo appears");
    let [echo] = pending.as_slice() else {
        panic!("expected one local echo, got {pending:?}");
    };
    assert!(matches!(echo.key, EventKey::Local(_)), "{:?}", echo.key);
    assert!(echo.is_own);
    assert_eq!(echo.send_state, Some(SendState::Sending));

    let sent = tokio::time::timeout(
        Duration::from_secs(5),
        Box::pin(async {
            while diffs.next().await.is_some() {
                let items = event_items(&timeline, &own).await;
                if matches!(items.as_slice(), [event] if event.send_state == Some(SendState::Sent))
                {
                    return true;
                }
            }
            false
        }),
    )
    .await;
    assert_eq!(sent.ok(), Some(true));
}

#[test]
fn formatted_html_keeps_emoticon_img() {
    let emoticon = formatted_html(&FormattedBody::html(
        r#"<img data-mx-emoticon src="mxc://x/y" alt=":a:">"#,
    ))
    .expect("html kept");
    assert!(emoticon.contains("data-mx-emoticon"), "{emoticon}");
    assert!(emoticon.contains(r#"src="mxc://x/y""#), "{emoticon}");
    assert!(emoticon.contains(r#"alt=":a:""#), "{emoticon}");

    let script =
        formatted_html(&FormattedBody::html("<script>alert(1)</script>hi")).expect("html kept");
    assert!(!script.contains("<script"), "{script}");
    assert!(!script.contains("alert"), "{script}");

    let https = formatted_html(&FormattedBody::html(
        r#"<img src="https://example.org/a.png" alt="a">"#,
    ))
    .expect("html kept");
    assert_eq!(https, r#"<img src="https://example.org/a.png" alt="a">"#);
}

#[test]
fn formatted_html_keeps_colours_and_code_language() {
    // What Element sends for `/rainbow` and for a code block.
    let rainbow = formatted_html(&FormattedBody::html(
        r##"<font color="#ff0000">a</font><span data-mx-color="#00ff00" data-mx-bg-color="#102030">b</span>"##,
    ))
    .expect("html kept");
    assert!(
        rainbow.contains(r##"<font color="#ff0000">a</font>"##),
        "{rainbow}"
    );
    assert!(
        rainbow.contains(r##"data-mx-color="#00ff00""##),
        "{rainbow}"
    );
    assert!(
        rainbow.contains(r##"data-mx-bg-color="#102030""##),
        "{rainbow}"
    );

    // What `/spoiler` sends: the spoiler is hidden until it is clicked.
    let spoiler = formatted_html(&FormattedBody::html(
        r#"<span data-mx-spoiler>secret</span>"#,
    ))
    .expect("html kept");
    assert!(spoiler.contains("data-mx-spoiler"), "{spoiler}");

    let code = formatted_html(&FormattedBody::html(
        r#"<pre><code class="language-python">print(1)</code></pre>"#,
    ))
    .expect("html kept");
    assert!(code.contains(r#"<code class="language-python">"#), "{code}");
}

/// A live location state started at `started`, shared for an hour.
fn live_state(
    description: Option<&str>,
    live: bool,
    started: MilliSecondsSinceUnixEpoch,
) -> LiveLocationState {
    LiveLocationState::new(BeaconInfoEventContent::new(
        description.map(str::to_owned),
        Duration::from_secs(3_600),
        live,
        Some(started),
    ))
}

/// The live location info of `state`, as a message.
fn live_info(state: &LiveLocationState) -> (String, LiveLocationInfo) {
    let TimelineContent::Message(message) = live_location_to_vm(state) else {
        panic!("expected a message");
    };
    let MessageKind::LiveLocation(info) = message.kind else {
        panic!("expected a live location, got {:?}", message.kind);
    };
    (message.body, info)
}

#[test]
fn live_location_maps_a_running_share_with_its_description() {
    let started = MilliSecondsSinceUnixEpoch::now();
    let state = live_state(Some("Walk home"), true, started);

    let (body, info) = live_info(&state);

    assert_eq!(body, "Live location Walk home");
    assert_eq!(
        info,
        LiveLocationInfo {
            live: true,
            description: Some("Walk home".to_owned()),
            started_ms: u64::from(started.get()),
            timeout_ms: 3_600_000,
            latest_geo_uri: None,
            latest_ms: None,
        }
    );
}

#[test]
fn live_location_maps_a_stopped_share_as_not_live() {
    let state = live_state(None, false, MilliSecondsSinceUnixEpoch::now());

    let (body, info) = live_info(&state);

    assert_eq!(body, "Live location");
    assert!(!info.live);
    assert_eq!(info.description, None);
}

#[test]
fn live_location_maps_a_share_past_its_timeout_as_not_live() {
    // Started at the epoch: its hour is long over, though the flag still says live.
    let state = live_state(None, true, MilliSecondsSinceUnixEpoch(UInt::from(0u32)));

    let (_, info) = live_info(&state);

    assert!(!info.live);
    assert_eq!(info.started_ms, 0);
}
