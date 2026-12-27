use std::pin::pin;
use std::sync::Arc;

use futures_util::StreamExt;
use image::codecs::gif::GifEncoder;
use image::{Frame, Rgb, RgbImage, Rgba, RgbaImage};
use matrix_sdk::Client;
use matrix_sdk::ruma::{event_id, mxc_uri, room_id, uint};
use matrix_sdk::send_queue::AbstractProgress;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_ui::timeline::{EventSendState, TimelineItem};
use serde_json::json;
use tokio::sync::broadcast;
use wiremock::matchers::{body_string_contains, method, path_regex};
use wiremock::{Mock, ResponseTemplate};

use super::*;
use crate::api::timeline::{MessageKind, TimelineContent, TimelineItemKind};
use crate::test_util::{self, await_event};
use crate::timeline::item::to_vm;

const TIMEOUT: Duration = Duration::from_secs(5);

const ROOM: &str = "!room:localhost";

/// A logged-in client that has joined `ROOM`, whose room is not encrypted.
async fn logged_in_room() -> (MatrixMockServer, Client) {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    server
        .sync_joined_room(&client, room_id!("!room:localhost"))
        .await;
    (server, client)
}

/// A core context holding `client`, with a temporary data directory.
fn context(client: &Client) -> (tempfile::TempDir, CoreCtx, broadcast::Receiver<Event>) {
    let dir = tempfile::tempdir().unwrap();
    let (events, rx) = broadcast::channel(64);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
    ctx.set_client(Some(client.clone()));
    (dir, ctx, rx)
}

/// A small attachment to `ROOM`, with no caption and no reply.
fn upload(request: RequestId, name: &str, mime: &str) -> Upload {
    Upload {
        request,
        room: RoomId::from(ROOM),
        name: name.to_owned(),
        mime: mime.to_owned(),
        bytes: vec![1, 2, 3, 4],
        caption: None,
        in_reply_to: None,
        thread: None,
        voice: None,
    }
}

/// The label of a local echo's send state, when it is one the test follows.
fn send_label<'a>(items: impl IntoIterator<Item = &'a Arc<TimelineItem>>) -> Option<&'static str> {
    let states: Vec<EventSendState> = items
        .into_iter()
        .filter_map(|item| item.as_event()?.send_state().cloned())
        .collect();
    match states.as_slice() {
        [EventSendState::NotSentYet { .. }] => Some("pending"),
        [EventSendState::Sent { .. }] => Some("sent"),
        _ => None,
    }
}

#[tokio::test]
async fn send_attachment_creates_local_echo_then_sent() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    server.mock_room_state_encryption().plain().mount().await;
    // The size limit is read before the upload (either endpoint, depending on the server).
    server
        .mock_media_config()
        .ok(uint!(1_000_000))
        .mount()
        .await;
    server
        .mock_authenticated_media_config()
        .ok(uint!(1_000_000))
        .mount()
        .await;
    server
        .mock_upload()
        .ok(mxc_uri!("mxc://localhost/pixel"))
        .mount()
        .await;
    server
        .mock_room_send()
        .ok(event_id!("$sent:localhost"))
        .expect(1)
        .mount()
        .await;
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    let request = RequestId::next();
    // Subscribed before the send, so every state of the echo is seen as a diff.
    let timeline = registry::current(&reg, &ctx, &room).await.unwrap();
    let (mut items, diffs) = timeline.subscribe().await;
    let mut diffs = pin!(diffs);

    send(&reg, upload(request, "pixel.png", "image/png"), &ctx).await;

    let got = await_event(&mut rx, TIMEOUT, |evt| {
        matches!(evt, Event::Timeline(TimelineEvt::Queued { .. }))
    })
    .await;
    assert_eq!(
        got,
        Some(Event::Timeline(TimelineEvt::Queued {
            request,
            room: RoomId::from(ROOM),
        }))
    );
    let mut sequence: Vec<&'static str> = Vec::new();
    let sent = tokio::time::timeout(TIMEOUT, async {
        while let Some(batch) = diffs.next().await {
            for diff in batch {
                diff.apply(&mut items);
                if let Some(label) =
                    send_label(&items).filter(|label| sequence.last() != Some(label))
                {
                    sequence.push(label);
                }
            }
            if sequence.contains(&"sent") {
                return true;
            }
        }
        false
    })
    .await;
    assert_eq!(sent.ok(), Some(true), "the echo was not sent: {sequence:?}");
    let pending = sequence.iter().position(|label| *label == "pending");
    let sent_at = sequence.iter().position(|label| *label == "sent");
    assert!(
        matches!((pending, sent_at), (Some(p), Some(s)) if p < s),
        "expected pending then sent, got {sequence:?}"
    );
}

/// The state label of the only local echo, with `failed` for a send that gave up.
fn state_of(items: &[Arc<TimelineItem>]) -> Option<&'static str> {
    let states: Vec<EventSendState> = items
        .iter()
        .filter_map(|item| item.as_event()?.send_state().cloned())
        .collect();
    match states.as_slice() {
        [EventSendState::SendingFailed { .. }] => Some("failed"),
        [EventSendState::Sent { .. }] => Some("sent"),
        _ => None,
    }
}

/// The server answers 401 to the upload or to the event send (an expired token): the echo
/// must turn into a failed one, never stay "Sending…", and the client must tell the session
/// watcher (the re-auth state) about the rejection. Returns the echo's state and whether
/// the rejection (with its `soft_logout` flag) was broadcast.
async fn echo_after_rejection(soft_logout: bool, on_upload: bool) -> (Option<&'static str>, bool) {
    let (server, client) = logged_in_room().await;
    let mut changes = client.subscribe_to_session_changes();
    let (_dir, ctx, _rx) = context(&client);
    server.mock_room_state_encryption().plain().mount().await;
    server
        .mock_media_config()
        .ok(uint!(1_000_000))
        .mount()
        .await;
    server
        .mock_authenticated_media_config()
        .ok(uint!(1_000_000))
        .mount()
        .await;
    let rejected = || {
        ResponseTemplate::new(401).set_body_json(json!({
            "errcode": "M_UNKNOWN_TOKEN",
            "error": "token expired",
            "soft_logout": soft_logout,
        }))
    };
    if on_upload {
        Mock::given(method("POST"))
            .and(path_regex(r"/media/v3/upload"))
            .respond_with(rejected())
            .mount(server.server())
            .await;
    } else {
        server
            .mock_upload()
            .ok(mxc_uri!("mxc://localhost/pixel"))
            .mount()
            .await;
        Mock::given(method("PUT"))
            .and(path_regex(r"/rooms/.*/send/"))
            .respond_with(rejected())
            .mount(server.server())
            .await;
    }
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    let timeline = registry::current(&reg, &ctx, &room).await.unwrap();
    send(
        &reg,
        upload(RequestId::next(), "pixel.png", "image/png"),
        &ctx,
    )
    .await;
    let (_, diffs) = timeline.subscribe().await;
    let mut diffs = pin!(diffs);
    let label = tokio::time::timeout(TIMEOUT, async {
        loop {
            let items: Vec<_> = timeline.items().await.iter().cloned().collect();
            if let Some(label) = state_of(&items) {
                return Some(label);
            }
            diffs.next().await?;
        }
    })
    .await
    .unwrap_or(None);
    let broadcast = matches!(
        changes.try_recv(),
        Ok(matrix_sdk::SessionChange::UnknownToken(data)) if data.soft_logout == soft_logout
    );
    (label, broadcast)
}

#[tokio::test]
async fn thread_attachment_carries_thread_relation() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    let own = client.user_id().unwrap().to_owned();
    server.mock_room_state_encryption().plain().mount().await;
    server
        .mock_media_config()
        .ok(uint!(1_000_000))
        .mount()
        .await;
    server
        .mock_authenticated_media_config()
        .ok(uint!(1_000_000))
        .mount()
        .await;
    server
        .mock_upload()
        .ok(mxc_uri!("mxc://localhost/pixel"))
        .mount()
        .await;
    // The thread has no event yet: the fallback reply fetches its root.
    Mock::given(method("GET"))
        .and(path_regex(r"/_matrix/client/v3/rooms/[^/]+/event/[^/]+$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "type": "m.room.message",
            "event_id": "$root:localhost",
            "sender": "@alice:localhost",
            "origin_server_ts": 1_700_000_000_000u64,
            "content": { "msgtype": "m.text", "body": "root" },
        })))
        .mount(server.server())
        .await;
    let (sent, mock) = server
        .mock_room_send()
        .ok_with_capture(event_id!("$reply:localhost"), own);
    mock.mount().await;
    let reg = Registry::default();
    let request = RequestId::next();
    let mut upload = upload(request, "pixel.png", "image/png");
    upload.thread = Some(EventId::from("$root:localhost"));

    send(&reg, upload, &ctx).await;

    let answer = await_event(&mut rx, TIMEOUT, |evt| match evt {
        Event::Timeline(TimelineEvt::Queued { request: got, .. }) => *got == request,
        Event::Error {
            request: Some(got), ..
        } => *got == request,
        _ => false,
    })
    .await;
    assert!(
        matches!(answer, Some(Event::Timeline(TimelineEvt::Queued { .. }))),
        "the attachment was not queued: {answer:?}"
    );
    let event = tokio::time::timeout(TIMEOUT, sent)
        .await
        .expect("the attachment is sent in time")
        .expect("the attachment reached the server");
    let event = serde_json::to_value(&event).expect("the event serialises");
    assert_eq!(event["content"]["msgtype"], "m.image");
    assert_eq!(event["content"]["m.relates_to"]["rel_type"], "m.thread");
    assert_eq!(
        event["content"]["m.relates_to"]["event_id"],
        "$root:localhost"
    );
}

#[tokio::test]
async fn rejected_token_fails_the_image_echo() {
    assert_eq!(
        echo_after_rejection(false, false).await,
        (Some("failed"), true)
    );
}

#[tokio::test]
async fn rejected_token_fails_the_image_echo_at_upload() {
    assert_eq!(
        echo_after_rejection(false, true).await,
        (Some("failed"), true)
    );
}

#[tokio::test]
async fn soft_logout_fails_the_image_echo() {
    assert_eq!(
        echo_after_rejection(true, false).await,
        (Some("failed"), true)
    );
}

/// A PNG wider than the thumbnail box, so the send uploads a thumbnail then the file.
fn big_png() -> Vec<u8> {
    let img = RgbImage::from_fn(1200, 900, |x, y| {
        Rgb([(x * 7 + y) as u8, (y * 3) as u8, (x ^ y) as u8])
    });
    let mut out = Vec::new();
    DynamicImage::from(img)
        .write_to(Cursor::new(&mut out), ImageFormat::Png)
        .unwrap();
    out
}

#[tokio::test]
async fn slow_image_upload_with_thumbnail_is_sent() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    server.mock_room_state_encryption().plain().mount().await;
    server
        .mock_media_config()
        .ok(uint!(10_000_000))
        .mount()
        .await;
    server
        .mock_authenticated_media_config()
        .ok(uint!(10_000_000))
        .mount()
        .await;
    server
        .mock_upload()
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_millis(300))
                .set_body_json(json!({"content_uri": "mxc://localhost/pixel"})),
        )
        .mount()
        .await;
    server
        .mock_room_send()
        .ok(event_id!("$sent:localhost"))
        .expect(1)
        .mount()
        .await;
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    let timeline = registry::current(&reg, &ctx, &room).await.unwrap();
    let mut up = upload(RequestId::next(), "big.png", "image/png");
    up.bytes = big_png();
    send(&reg, up, &ctx).await;
    let (_, diffs) = timeline.subscribe().await;
    let mut diffs = pin!(diffs);
    let got = tokio::time::timeout(TIMEOUT, async {
        loop {
            let items: Vec<_> = timeline.items().await.iter().cloned().collect();
            if send_label(&items) == Some("sent") {
                return true;
            }
            if diffs.next().await.is_none() {
                return false;
            }
        }
    })
    .await;
    assert_eq!(got.ok(), Some(true));
}

/// The Image editor mod relies on it: what is sent beside the file (the thumbnail, the blurhash) is
/// made from the bytes given, so what a box hid cannot come back that way.
#[tokio::test]
async fn nothing_but_the_bytes_given_is_uploaded() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    server.mock_room_state_encryption().plain().mount().await;
    server
        .mock_media_config()
        .ok(uint!(10_000_000))
        .mount()
        .await;
    server
        .mock_authenticated_media_config()
        .ok(uint!(10_000_000))
        .mount()
        .await;
    server
        .mock_upload()
        .ok(mxc_uri!("mxc://localhost/pixel"))
        .mount()
        .await;
    let own = client.user_id().unwrap().to_owned();
    let (sent, mock) = server
        .mock_room_send()
        .ok_with_capture(event_id!("$sent:localhost"), own);
    mock.mount().await;
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    let timeline = registry::current(&reg, &ctx, &room).await.unwrap();
    let (_, diffs) = timeline.subscribe().await;
    let mut diffs = pin!(diffs);
    // A black box over most of a grey picture: what an edited screenshot looks like.
    let edited = RgbImage::from_fn(1200, 900, |x, _| {
        Rgb(if x > 100 { [0, 0, 0] } else { [90, 90, 90] })
    });
    let mut up = upload(RequestId::next(), "edited.png", "image/png");
    up.bytes = png(&DynamicImage::from(edited));
    let file = up.bytes.clone();
    send(&reg, up, &ctx).await;
    let queued = await_event(&mut rx, TIMEOUT, |evt| {
        matches!(evt, Event::Timeline(TimelineEvt::Queued { .. }))
    });
    assert!(queued.await.is_some());
    let done = tokio::time::timeout(TIMEOUT, async {
        loop {
            let items: Vec<_> = timeline.items().await.iter().cloned().collect();
            if send_label(&items) == Some("sent") || diffs.next().await.is_none() {
                return;
            }
        }
    });
    done.await.unwrap();
    // The echo says what is sent: a still picture.
    let user = client.user_id().unwrap();
    let echoes = timeline.items().await;
    let flags: Vec<Option<bool>> = echoes
        .iter()
        .filter_map(|item| match to_vm(item, user).kind {
            TimelineItemKind::Event(event) => match event.content {
                TimelineContent::Message(message) => match message.kind {
                    MessageKind::Image(image) => Some(image.is_animated),
                    _ => None,
                },
                _ => None,
            },
            TimelineItemKind::Virtual(_) => None,
        })
        .collect();
    assert_eq!(flags, [Some(false)]);
    let event = tokio::time::timeout(TIMEOUT, sent)
        .await
        .expect("the edited attachment is sent in time")
        .expect("the edited attachment reached the server");
    let event = serde_json::to_value(&event).expect("the event serialises");
    let expected = image_meta(&file).expect("the edited picture has metadata");
    let info = &event["content"]["info"];
    assert_eq!(info["size"], json!(file.len()));
    assert_eq!(info["w"], json!(expected.width));
    assert_eq!(info["h"], json!(expected.height));
    assert_eq!(info["is_animated"], json!(false));
    match &expected.blurhash {
        Some(blurhash) => assert_eq!(info["xyz.amorgan.blurhash"], json!(blurhash)),
        None => assert!(info.get("xyz.amorgan.blurhash").is_none()),
    }
    let requests = server.server().received_requests().await.unwrap();
    let uploads: Vec<_> = requests
        .iter()
        .filter(|request| request.url.path().ends_with("/media/v3/upload"))
        .map(|request| request.body.clone())
        .collect();
    assert_eq!(uploads.len(), 2, "the file and its thumbnail");
    assert!(uploads.contains(&file));
    for body in uploads {
        let image = image::load_from_memory(&body).unwrap().into_rgb8();
        assert!(image.pixels().all(|pixel| pixel.0[0] <= 100));
        let (width, height) = image.dimensions();
        for x in width / 4..width {
            assert!(image.get_pixel(x, height / 2).0[0] < 12);
        }
    }
}

/// Cancels an attachment while its upload is in flight (the server answers after 30 s): the
/// echo leaves the timeline, and no event is ever sent.
async fn cancel_during_upload(encrypted: bool, name: &str, mime: &str, bytes: Vec<u8>) {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    if encrypted {
        server
            .mock_room_state_encryption()
            .encrypted()
            .mount()
            .await;
    } else {
        server.mock_room_state_encryption().plain().mount().await;
    }
    server
        .mock_media_config()
        .ok(uint!(10_000_000))
        .mount()
        .await;
    server
        .mock_authenticated_media_config()
        .ok(uint!(10_000_000))
        .mount()
        .await;
    server
        .mock_upload()
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_secs(30))
                .set_body_json(json!({"content_uri": "mxc://localhost/pixel"})),
        )
        .mount()
        .await;
    server
        .mock_room_send()
        .ok(event_id!("$never:localhost"))
        .expect(0)
        .mount()
        .await;
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    let timeline = registry::current(&reg, &ctx, &room).await.unwrap();
    let mut up = upload(RequestId::next(), name, mime);
    up.bytes = bytes;
    send(&reg, up, &ctx).await;

    // The upload request is on the wire, and the echo is there.
    let in_flight = tokio::time::timeout(TIMEOUT, async {
        loop {
            let requests = server.server().received_requests().await;
            let uploading = requests
                .iter()
                .flatten()
                .any(|request| request.url.path().contains("/upload"));
            let items: Vec<_> = timeline.items().await.iter().cloned().collect();
            let echo = items.iter().any(|item| {
                item.as_event()
                    .is_some_and(|event| event.transaction_id().is_some())
            });
            if uploading && echo {
                return;
            }
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert!(in_flight.is_ok(), "the upload never started");
    let items: Vec<_> = timeline.items().await.iter().cloned().collect();
    let key = items
        .iter()
        .filter_map(|item| item.as_event())
        .find_map(|event| {
            event
                .transaction_id()
                .map(|txn| EventKey::Local(txn.to_string()))
        })
        .expect("a local echo");

    let request = RequestId::next();
    crate::timeline::queue::cancel(&reg, request, room.clone(), key, &ctx).await;

    let done = await_event(&mut rx, TIMEOUT, |evt| {
        matches!(evt, Event::Timeline(TimelineEvt::Done { .. }))
    })
    .await;
    assert_eq!(done, Some(Event::Timeline(TimelineEvt::Done { request })));
    let gone = tokio::time::timeout(TIMEOUT, async {
        loop {
            let items: Vec<_> = timeline.items().await.iter().cloned().collect();
            if !items.iter().any(|item| item.as_event().is_some()) {
                return;
            }
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert!(gone.is_ok(), "the echo is still there");
}

#[tokio::test]
async fn cancel_aborts_upload_in_flight_in_a_plain_room() {
    cancel_during_upload(false, "doc.bin", "application/octet-stream", vec![1, 2, 3]).await;
}

#[tokio::test]
async fn cancel_aborts_upload_in_flight_in_an_encrypted_room() {
    cancel_during_upload(true, "doc.bin", "application/octet-stream", vec![1, 2, 3]).await;
}

#[tokio::test]
async fn cancel_aborts_image_upload_in_flight() {
    cancel_during_upload(false, "big.png", "image/png", big_png()).await;
}

#[tokio::test]
async fn file_over_the_server_limit_is_rejected() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    server.mock_media_config().ok(uint!(3)).mount().await;
    server
        .mock_authenticated_media_config()
        .ok(uint!(3))
        .mount()
        .await;
    let request = RequestId::next();

    send(
        &Registry::default(),
        upload(request, "pixel.png", "image/png"),
        &ctx,
    )
    .await;

    let got = await_event(&mut rx, TIMEOUT, |evt| {
        matches!(
            evt,
            Event::Error {
                area: Area::Timeline,
                ..
            }
        )
    })
    .await;
    assert_eq!(
        got,
        Some(Event::Error {
            area: Area::Timeline,
            request: Some(request),
            kind: ErrorKind::Other("file too large: the server takes at most 3 bytes".to_owned()),
        })
    );
    // Nothing is queued for a refused file.
    let queued = await_event(&mut rx, Duration::from_millis(200), |evt| {
        matches!(evt, Event::Timeline(TimelineEvt::Queued { .. }))
    })
    .await;
    assert_eq!(queued, None);
}

#[tokio::test]
async fn file_at_the_limit_is_accepted() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    server.mock_room_state_encryption().plain().mount().await;
    server.mock_media_config().ok(uint!(4)).mount().await;
    server
        .mock_authenticated_media_config()
        .ok(uint!(4))
        .mount()
        .await;
    server
        .mock_upload()
        .ok(mxc_uri!("mxc://localhost/pixel"))
        .mount()
        .await;
    server
        .mock_room_send()
        .ok(event_id!("$sent:localhost"))
        .mount()
        .await;
    let request = RequestId::next();

    // `upload` sends 4 bytes: exactly the limit.
    send(
        &Registry::default(),
        upload(request, "pixel.png", "image/png"),
        &ctx,
    )
    .await;

    let got = await_event(&mut rx, TIMEOUT, |evt| {
        matches!(evt, Event::Timeline(TimelineEvt::Queued { .. }))
    })
    .await;
    assert_eq!(
        got,
        Some(Event::Timeline(TimelineEvt::Queued {
            request,
            room: RoomId::from(ROOM),
        }))
    );
}

#[tokio::test]
async fn empty_name_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let (events, mut rx) = broadcast::channel(16);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
    let request = RequestId::next();

    send(
        &Registry::default(),
        upload(request, "  ", "image/png"),
        &ctx,
    )
    .await;

    let got = await_event(&mut rx, TIMEOUT, |evt| {
        matches!(
            evt,
            Event::Error {
                area: Area::Timeline,
                ..
            }
        )
    })
    .await;
    assert_eq!(
        got,
        Some(Event::Error {
            area: Area::Timeline,
            request: Some(request),
            kind: ErrorKind::Other("empty file name".to_owned()),
        })
    );
}

#[tokio::test]
async fn unparsable_mime_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let (events, mut rx) = broadcast::channel(16);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
    let request = RequestId::next();

    send(
        &Registry::default(),
        upload(request, "pixel.png", "not a mime"),
        &ctx,
    )
    .await;

    let got = await_event(&mut rx, TIMEOUT, |evt| {
        matches!(
            evt,
            Event::Error {
                area: Area::Timeline,
                ..
            }
        )
    })
    .await;
    assert_eq!(
        got,
        Some(Event::Error {
            area: Area::Timeline,
            request: Some(request),
            kind: ErrorKind::Other("invalid mime type".to_owned()),
        })
    );
}

#[tokio::test]
async fn send_voice_uploads_and_sends_voice_event() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    server.mock_room_state_encryption().plain().mount().await;
    server
        .mock_media_config()
        .ok(uint!(1_000_000))
        .mount()
        .await;
    server
        .mock_authenticated_media_config()
        .ok(uint!(1_000_000))
        .mount()
        .await;
    server
        .mock_upload()
        .ok(mxc_uri!("mxc://localhost/voice"))
        .mount()
        .await;
    // The sent event must carry both MSC blocks and the duration: anything else is refused.
    Mock::given(method("PUT"))
        .and(path_regex(
            r"/rooms/(!|%21)room(:|%3A)localhost/send/m\.room\.message/",
        ))
        .and(body_string_contains("org.matrix.msc3245.voice"))
        .and(body_string_contains("org.matrix.msc1767.audio"))
        .and(body_string_contains("\"duration\":4200"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "event_id": "$voice:localhost" })),
        )
        .expect(1)
        .mount(server.server())
        .await;
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    let request = RequestId::next();
    let timeline = registry::current(&reg, &ctx, &room).await.unwrap();
    let (mut items, diffs) = timeline.subscribe().await;
    let mut diffs = pin!(diffs);
    let voice = VoiceMeta {
        duration_ms: 4200,
        waveform: vec![0.0, 0.5, 1.5, -1.0],
    };

    send(
        &reg,
        Upload::voice(request, room, vec![1, 2, 3, 4], voice, None),
        &ctx,
    )
    .await;

    let mut sequence: Vec<&'static str> = Vec::new();
    let sent = tokio::time::timeout(TIMEOUT, async {
        while let Some(batch) = diffs.next().await {
            for diff in batch {
                diff.apply(&mut items);
                if let Some(label) =
                    send_label(&items).filter(|label| sequence.last() != Some(label))
                {
                    sequence.push(label);
                }
            }
            if sequence.contains(&"sent") {
                return true;
            }
        }
        false
    })
    .await;
    assert_eq!(
        sent.ok(),
        Some(true),
        "the voice message was not sent: {sequence:?}"
    );
}

#[tokio::test]
async fn send_voice_rejects_empty() {
    let dir = tempfile::tempdir().unwrap();
    let (events, mut rx) = broadcast::channel(16);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
    let request = RequestId::next();
    let voice = VoiceMeta {
        duration_ms: 1000,
        waveform: vec![0.5],
    };

    send(
        &Registry::default(),
        Upload::voice(request, RoomId::from(ROOM), Vec::new(), voice, None),
        &ctx,
    )
    .await;

    let got = await_event(&mut rx, TIMEOUT, |evt| {
        matches!(
            evt,
            Event::Error {
                area: Area::Timeline,
                ..
            }
        )
    })
    .await;
    assert_eq!(
        got,
        Some(Event::Error {
            area: Area::Timeline,
            request: Some(request),
            kind: ErrorKind::Other("empty file".to_owned()),
        })
    );
}

#[test]
fn voice_info_clamps_and_caps_the_waveform() {
    let waveform = vec![0.25; MAX_WAVEFORM + 5];
    let info = voice_info(
        VoiceMeta {
            duration_ms: 1500,
            waveform,
        },
        UInt::new(4),
    );

    assert!(matches!(
        info,
        AttachmentInfo::Voice(info)
            if info.duration == Some(Duration::from_millis(1500))
                && info.size == UInt::new(4)
                && info.waveform.as_ref().map(Vec::len) == Some(MAX_WAVEFORM)
    ));
}

#[test]
fn info_follows_the_mime_family() {
    let size = UInt::new(4);
    assert!(matches!(
        info_for("image/png", size, None),
        AttachmentInfo::Image(info) if info.size == size
    ));
    assert!(matches!(
        info_for("Video/mp4", size, None),
        AttachmentInfo::Video(info) if info.size == size
    ));
    assert!(matches!(
        info_for("audio/ogg", size, None),
        AttachmentInfo::Audio(info) if info.size == size
    ));
    assert!(matches!(
        info_for("application/pdf", size, None),
        AttachmentInfo::File(info) if info.size == size
    ));
}

#[test]
fn first_and_last_progress_are_always_emitted() {
    assert!(should_emit(None, 0, 1_000));
    assert!(should_emit(Some((500, 1_000)), 1_000, 1_000));
}

#[test]
fn progress_is_emitted_per_percent_point() {
    // 10% already emitted: 10.5% is the same point, 11% is the next one.
    assert!(!should_emit(Some((100, 1_000)), 105, 1_000));
    assert!(should_emit(Some((100, 1_000)), 110, 1_000));
    // No move is reported before the percentage changes, even in a small total.
    assert!(!should_emit(Some((0, 3)), 0, 3));
    assert!(should_emit(Some((0, 3)), 1, 3));
}

#[test]
fn throttle_forgets_an_upload_once_complete() {
    let key = EventKey::Local("txn".to_owned());
    let progress = |sent, total| TimelineEvt::UploadProgress {
        room: RoomId::from(ROOM),
        key: key.clone(),
        sent,
        total,
    };
    let mut throttle = Throttle::default();
    assert!(throttle.admit(&progress(100, 1_000)));
    assert!(!throttle.admit(&progress(105, 1_000)));
    assert!(throttle.admit(&progress(1_000, 1_000)));
    assert!(throttle.last.is_empty());
}

#[test]
fn upload_progress_maps_to_event() {
    let txn = TransactionId::new();
    let update = SendQueueUpdate {
        room_id: room_id!("!room:localhost").to_owned(),
        update: RoomSendQueueUpdate::MediaUpload {
            related_to: txn.clone(),
            file: None,
            index: 0,
            progress: AbstractProgress {
                current: 5,
                total: 10,
            },
        },
    };

    assert_eq!(
        progress_event(update),
        Some(TimelineEvt::UploadProgress {
            room: RoomId::from(ROOM),
            key: EventKey::Local(txn.to_string()),
            sent: 5,
            total: 10,
        })
    );
}

#[test]
fn sent_update_is_not_progress() {
    let update = SendQueueUpdate {
        room_id: room_id!("!room:localhost").to_owned(),
        update: RoomSendQueueUpdate::SentEvent {
            transaction_id: TransactionId::new(),
            event_id: event_id!("$sent:localhost").to_owned(),
        },
    };

    assert_eq!(progress_event(update), None);
}

/// The PNG bytes of an image.
fn png(img: &DynamicImage) -> Vec<u8> {
    let mut bytes = Vec::new();
    img.write_to(Cursor::new(&mut bytes), ImageFormat::Png)
        .unwrap();
    bytes
}

#[test]
fn image_meta_reads_size_and_blurhash() {
    let bytes = png(&DynamicImage::from(RgbaImage::from_pixel(
        100,
        50,
        Rgba([10, 200, 30, 255]),
    )));

    let meta = image_meta(&bytes).unwrap();

    assert_eq!((meta.width, meta.height), (100, 50));
    // 4×3 components: one size, one maximum, four for the DC and two per AC component.
    assert_eq!(meta.blurhash.as_deref().map(str::len), Some(28));
    assert!(meta.thumbnail.is_none());
}

#[test]
fn png_with_alpha_gets_a_png_thumbnail() {
    let bytes = png(&DynamicImage::from(RgbaImage::from_fn(
        2000,
        1000,
        |x, y| Rgba([(x % 256) as u8, (y % 256) as u8, 90, 128]),
    )));

    let thumb = image_meta(&bytes).unwrap().thumbnail.unwrap();

    assert_eq!(thumb.mime, "image/png");
    assert!(thumb.data.starts_with(b"\x89PNG"), "{thumb:?}");
    assert!(thumb.width <= 800 && thumb.height <= 600, "{thumb:?}");
    assert!(thumb.data.len() < bytes.len());
}

#[test]
fn info_for_fills_image_meta() {
    let mut meta = ImageMeta {
        width: 3,
        height: 2,
        blurhash: Some("LEHV6nWB2yk8".to_owned()),
        thumbnail: None,
        is_animated: Some(true),
    };

    let info = info_for("image/png", UInt::new(4), Some(&meta));

    assert!(matches!(
        info,
        AttachmentInfo::Image(info)
            if info.width == Some(uint!(3))
                && info.height == Some(uint!(2))
                && info.blurhash.as_deref() == Some("LEHV6nWB2yk8")
                && info.is_animated == Some(true)
    ));
    for flag in [Some(false), None] {
        meta.is_animated = flag;
        let info = info_for("image/png", UInt::new(4), Some(&meta));
        assert!(matches!(info, AttachmentInfo::Image(info) if info.is_animated == flag));
    }
}

/// A GIF of `frames` solid 4×4 frames, as the encoder writes them.
fn gif(frames: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut encoder = GifEncoder::new(&mut bytes);
        encoder
            .encode_frames((0..frames).map(|shade| {
                let red = u8::try_from(shade * 80).unwrap_or(u8::MAX);
                Frame::new(RgbaImage::from_pixel(4, 4, Rgba([red, 20, 30, 255])))
            }))
            .unwrap();
    }
    bytes
}

#[test]
fn animated_gif_is_animated() {
    let bytes = gif(2);

    assert_eq!(animation_of(ImageFormat::Gif, &bytes), Some(true));
    assert_eq!(image_meta(&bytes).unwrap().is_animated, Some(true));
}

#[test]
fn still_gif_is_not_animated() {
    let bytes = gif(1);

    assert_eq!(animation_of(ImageFormat::Gif, &bytes), Some(false));
    assert_eq!(image_meta(&bytes).unwrap().is_animated, Some(false));
}

#[test]
fn png_is_not_animated() {
    let bytes = png(&DynamicImage::from(RgbImage::from_pixel(
        4,
        4,
        Rgb([200, 120, 40]),
    )));

    assert_eq!(animation_of(ImageFormat::Png, &bytes), Some(false));
    assert_eq!(image_meta(&bytes).unwrap().is_animated, Some(false));
}

#[test]
fn jpeg_has_no_animation_flag() {
    let mut bytes = Vec::new();
    DynamicImage::from(RgbImage::from_pixel(4, 4, Rgb([200, 120, 40])))
        .write_to(Cursor::new(&mut bytes), ImageFormat::Jpeg)
        .unwrap();

    assert_eq!(animation_of(ImageFormat::Jpeg, &bytes), None);
    assert_eq!(image_meta(&bytes).unwrap().is_animated, None);
}

#[tokio::test]
async fn svg_has_no_meta() {
    let bytes = png(&DynamicImage::from(RgbImage::from_pixel(
        10,
        10,
        Rgb([1, 2, 3]),
    )));

    // The same bytes are read as a PNG, so the SVG answer comes from the type alone.
    assert!(image_meta_for("image/png", &bytes).await.is_some());
    assert!(image_meta_for("image/svg+xml", &bytes).await.is_none());
}

/// A JPEG of `width`×`height` whose Exif holds `orientation` (the TIFF orientation tag).
fn jpeg_with_orientation(width: u32, height: u32, orientation: u16) -> Vec<u8> {
    let mut jpeg = Vec::new();
    DynamicImage::from(RgbImage::from_pixel(width, height, Rgb([200, 120, 40])))
        .write_to(Cursor::new(&mut jpeg), ImageFormat::Jpeg)
        .unwrap();
    // "Exif\0\0", then a big-endian TIFF: its header, one IFD with the orientation entry
    // (SHORT, count 1, left-justified value), and no next IFD.
    let mut payload = b"Exif\0\0MM\0\x2a\0\0\0\x08".to_vec();
    payload.extend_from_slice(&1u16.to_be_bytes());
    payload.extend_from_slice(&0x0112u16.to_be_bytes());
    payload.extend_from_slice(&3u16.to_be_bytes());
    payload.extend_from_slice(&1u32.to_be_bytes());
    payload.extend_from_slice(&[(orientation >> 8) as u8, orientation as u8, 0, 0]);
    payload.extend_from_slice(&0u32.to_be_bytes());
    // An APP1 segment right after SOI (FF D8); its length counts itself.
    let length = u16::try_from(payload.len() + 2).unwrap();
    let mut out = jpeg[..2].to_vec();
    out.extend_from_slice(&[0xFF, 0xE1]);
    out.extend_from_slice(&length.to_be_bytes());
    out.extend_from_slice(&payload);
    out.extend_from_slice(&jpeg[2..]);
    out
}

#[test]
fn oriented_jpeg_reports_the_rotated_size() {
    // Stored 40×20; orientation 6 is a quarter turn, so it is reported 20×40.
    let turned = image_meta(&jpeg_with_orientation(40, 20, 6)).unwrap();
    assert_eq!((turned.width, turned.height), (20, 40));
    // Orientation 1 leaves the stored size alone.
    let upright = image_meta(&jpeg_with_orientation(40, 20, 1)).unwrap();
    assert_eq!((upright.width, upright.height), (40, 20));
}

#[test]
fn big_image_gets_a_smaller_thumbnail() {
    // Opaque pixels: an RGB PNG, so the thumbnail is JPEG.
    let bytes = png(&DynamicImage::from(RgbImage::from_pixel(
        2000,
        1000,
        Rgb([200, 120, 40]),
    )));

    let thumb = image_meta(&bytes).unwrap().thumbnail.unwrap();

    assert!(thumb.width <= 800 && thumb.height <= 600, "{thumb:?}");
    assert_eq!(thumb.width, thumb.height * 2, "{thumb:?}");
    assert_eq!(thumb.mime, "image/jpeg");
    assert!(thumb.data.len() < bytes.len());
}

#[test]
fn non_image_bytes_have_no_meta() {
    assert!(image_meta(b"not an image").is_none());
}
