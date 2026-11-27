use std::future::Future;
use std::pin::pin;
use std::time::Duration;

use futures_util::StreamExt;
use matrix_sdk::Client;
use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{OwnedUserId, event_id, room_id};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::broadcast;
use wiremock::matchers::{method, path, path_regex, query_param, query_param_is_missing};
use wiremock::{Mock, ResponseTemplate};

use super::*;
use crate::test_util::{self, await_event};

/// Upper bound for any wait in these tests. A passing test never comes close.
const TIMEOUT: Duration = Duration::from_secs(5);

const ROOM: &str = "!room:localhost";
/// The poll the votes and the end go on.
const POLL: &str = "$poll:localhost";
/// A poll sender other than the logged-in user.
const ALICE: &str = "@alice:localhost";
/// A user who sends no poll and holds no power in `ROOM`.
const BOB: &str = "@bob:localhost";
/// A user who may redact others' events in `ROOM`.
const CAROL: &str = "@carol:localhost";

/// A logged-in client that has joined `ROOM`.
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

/// The answer to `request` (`Queued`, `Done` or an error), within `TIMEOUT`.
async fn answer_of(rx: &mut broadcast::Receiver<Event>, request: RequestId) -> Event {
    await_event(rx, TIMEOUT, |evt| match evt {
        Event::Timeline(TimelineEvt::Queued { request: got, .. })
        | Event::Timeline(TimelineEvt::Done { request: got }) => *got == request,
        Event::Error {
            request: Some(got), ..
        } => *got == request,
        _ => false,
    })
    .await
    .expect("the request is answered")
}

/// The reason a command was refused: the text of its `ErrorKind::Other`.
fn refusal(answer: &Event) -> String {
    let Event::Error {
        kind: ErrorKind::Other(reason),
        ..
    } = answer
    else {
        panic!("the command was not refused with a reason: {answer:?}");
    };
    reason.clone()
}

/// The event the server received, as JSON, once it arrives within `TIMEOUT`.
async fn sent_json<F, T, E>(sent: F) -> Value
where
    F: Future<Output = Result<T, E>>,
    T: Serialize,
    E: std::fmt::Debug,
{
    let event = tokio::time::timeout(TIMEOUT, sent)
        .await
        .expect("the event is sent in time")
        .expect("the event reached the server");
    serde_json::to_value(&event).expect("the event serialises")
}

/// A poll by `sender` in `ROOM`, with two answers and `max_selections` selections.
fn poll_start(sender: &str, max_selections: u64) -> Value {
    poll_at(POLL, sender, 1_700_000_000_000, max_selections)
}

/// A poll `id` by `sender` sent at `ts`, in `ROOM`, with two answers and `max_selections`
/// selections.
fn poll_at(id: &str, sender: &str, ts: u64, max_selections: u64) -> Value {
    json!({
        "type": "org.matrix.msc3381.poll.start",
        "event_id": id,
        "sender": sender,
        "origin_server_ts": ts,
        "content": {
            "org.matrix.msc3381.poll.start": {
                "question": { "org.matrix.msc1767.text": "Lunch?" },
                "kind": "org.matrix.msc3381.poll.disclosed",
                "max_selections": max_selections,
                "answers": [
                    { "id": "0", "org.matrix.msc1767.text": "Pizza" },
                    { "id": "1", "org.matrix.msc1767.text": "Soup" }
                ]
            },
            "org.matrix.msc1767.text": "Lunch?"
        }
    })
}

/// A plain text message by alice, which is not a poll.
fn message() -> Value {
    json!({
        "type": "m.room.message",
        "event_id": "$message:localhost",
        "sender": ALICE,
        "origin_server_ts": 1_700_000_000_000u64,
        "content": { "msgtype": "m.text", "body": "not a poll" }
    })
}

/// The end of `POLL` by `sender`.
fn poll_end(sender: &str) -> Value {
    end_at("$end:localhost", sender, 1_700_000_000_001, POLL)
}

/// An end `id` by `sender`, sent at `ts`, of the poll `poll`.
fn end_at(id: &str, sender: &str, ts: u64, poll: &str) -> Value {
    json!({
        "type": "org.matrix.msc3381.poll.end",
        "event_id": id,
        "sender": sender,
        "origin_server_ts": ts,
        "content": {
            "org.matrix.msc1767.text": ENDED_TEXT,
            "org.matrix.msc3381.poll.end": {},
            "m.relates_to": { "rel_type": "m.reference", "event_id": poll }
        }
    })
}

/// A vote by `sender` for `answer` on `POLL`.
fn poll_vote(sender: &str, answer: &str) -> Value {
    json!({
        "type": "org.matrix.msc3381.poll.response",
        "event_id": "$vote:localhost",
        "sender": sender,
        "origin_server_ts": 1_700_000_000_002u64,
        "content": {
            "org.matrix.msc3381.poll.response": { "answers": [answer] },
            "m.relates_to": { "rel_type": "m.reference", "event_id": POLL }
        }
    })
}

/// The power levels of `ROOM`, where `user` holds `level`. Redacting others' events needs 50.
fn power_levels(user: &str, level: u64) -> Value {
    let mut users = serde_json::Map::new();
    users.insert(user.to_owned(), json!(level));
    json!({
        "type": "m.room.power_levels",
        "event_id": "$levels:localhost",
        "sender": "{ME}",
        "origin_server_ts": 1_700_000_000_000u64,
        "state_key": "",
        "content": {
            "users": users,
            "users_default": 0,
            "events_default": 0,
            "state_default": 50,
            "ban": 50,
            "kick": 50,
            "redact": 50,
            "invite": 0
        }
    })
}

/// The creation of `ROOM` by `creator`: the power levels are read against it.
fn room_create(creator: &str) -> Value {
    json!({
        "type": "m.room.create",
        "event_id": "$create:localhost",
        "sender": creator,
        "origin_server_ts": 1_700_000_000_000u64,
        "state_key": "",
        "content": { "creator": creator, "room_version": "10" }
    })
}

/// Replaces `{ME}` by the logged-in user in each of `values`.
fn replace_me(values: &[Value], own: &OwnedUserId) -> Vec<Value> {
    serde_json::from_str(
        &serde_json::to_string(values)
            .expect("the events serialise")
            .replace("{ME}", own.as_str()),
    )
    .expect("the events parse back")
}

/// A logged-in client whose timeline of `ROOM` holds `events`, with the registry and the
/// context the commands run with.
struct Fixture {
    server: MatrixMockServer,
    own: OwnedUserId,
    reg: Registry,
    ctx: CoreCtx,
    rx: broadcast::Receiver<Event>,
    _dir: tempfile::TempDir,
}

/// Builds the fixture. The timeline is built before the events are synced: events synced
/// before a timeline exists do not reach it. `{ME}` in `events` stands for the logged-in
/// user.
async fn fixture(events: Vec<Value>) -> Fixture {
    fixture_with(events, Vec::new()).await
}

/// As `fixture`, with `state` as the room state the sync brings.
async fn fixture_with(events: Vec<Value>, state: Vec<Value>) -> Fixture {
    let (server, client) = logged_in_room().await;
    let own = client.user_id().expect("logged in").to_owned();
    let (dir, ctx, rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    registry::current(&reg, &ctx, &room)
        .await
        .expect("the timeline opens");
    let events = replace_me(&events, &own);
    let state = replace_me(&state, &own);
    let sync = json!({
        "next_batch": "s2",
        "rooms": { "join": { "!room:localhost": {
            "timeline": { "events": events, "limited": false, "prev_batch": "t1" },
            "state": { "events": state }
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
    Fixture {
        server,
        own,
        reg,
        ctx,
        rx,
        _dir: dir,
    }
}

/// A new poll in `ROOM` with the given answers and selections.
fn new_poll(request: RequestId, answers: &[&str], max_selections: u64) -> NewPoll {
    NewPoll {
        request,
        room: RoomId::from(ROOM),
        thread: None,
        question: "Lunch?".to_owned(),
        answers: answers.iter().map(|answer| (*answer).to_owned()).collect(),
        kind: PollKind::Disclosed,
        max_selections,
    }
}

/// The remote id of `POLL`, as the commands take it.
fn poll_key() -> EventKey {
    EventKey::Remote(EventId::from(POLL))
}

/// Mounts the mocks a send needs, and returns the receiver of the sent event.
async fn mount_send(
    server: &MatrixMockServer,
    own: &OwnedUserId,
    sent_id: &SdkEventId,
) -> tokio::sync::oneshot::Receiver<Raw<AnySyncTimelineEvent>> {
    // The room is not encrypted: the send queue asks for its encryption state first.
    server.mock_room_state_encryption().plain().mount().await;
    let (sent, mock) = server
        .mock_room_send()
        .ok_with_capture(sent_id.to_owned(), own.clone());
    mock.mount().await;
    sent
}

/// Mounts the relations the server holds for a poll: `ends` are the events that refer to
/// it, which the core reads to tell whether the end of the poll counts.
async fn mount_poll_ends(server: &MatrixMockServer, ends: Vec<Value>) {
    Mock::given(method("GET"))
        .and(path_regex(r"/_matrix/client/.*/rooms/[^/]+/relations/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "chunk": ends,
            "prev_batch": null,
            "next_batch": null,
        })))
        .mount(server.server())
        .await;
}

/// One page of relations: `chunk`, and `next` as the token of the page after it.
fn relations_page(chunk: Vec<Value>, next: Option<&str>) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "chunk": chunk,
        "prev_batch": null,
        "next_batch": next,
    }))
}

#[tokio::test]
async fn poll_end_on_a_later_page_of_relations_is_kept() {
    let stranger_end = end_at("$stranger:localhost", BOB, 1_700_000_000_001, POLL);
    let creator_end = poll_end(ALICE);
    let f = fixture(vec![poll_start(ALICE, 1), creator_end.clone()]).await;
    Mock::given(method("GET"))
        .and(path_regex(r"/_matrix/client/.*/rooms/[^/]+/relations/"))
        .and(query_param_is_missing("from"))
        .respond_with(relations_page(vec![stranger_end], Some("page-2")))
        .mount(f.server.server())
        .await;
    Mock::given(method("GET"))
        .and(path_regex(r"/_matrix/client/.*/rooms/[^/]+/relations/"))
        .and(query_param("from", "page-2"))
        .respond_with(relations_page(vec![creator_end], None))
        .mount(f.server.server())
        .await;
    let mut rx = f.rx;
    let request = RequestId::next();

    let Fixture { reg, ctx, .. } = f;
    vote(
        &reg,
        request,
        RoomId::from(ROOM),
        None,
        poll_key(),
        vec!["0".to_owned()],
        &ctx,
    )
    .await;

    let answer = answer_of(&mut rx, request).await;
    assert_eq!(refusal(&answer), "the poll has ended");
}

#[tokio::test]
async fn relations_that_never_end_keep_the_sdk_view() {
    let f = fixture(vec![poll_start(ALICE, 1), poll_end(ALICE)]).await;
    // Every page says there is another: the walk stops at its cap, and the read fails.
    Mock::given(method("GET"))
        .and(path_regex(r"/_matrix/client/.*/rooms/[^/]+/relations/"))
        .respond_with(relations_page(Vec::new(), Some("more")))
        .mount(f.server.server())
        .await;
    let mut rx = f.rx;
    let request = RequestId::next();

    let Fixture { reg, ctx, .. } = f;
    vote(
        &reg,
        request,
        RoomId::from(ROOM),
        None,
        poll_key(),
        vec!["0".to_owned()],
        &ctx,
    )
    .await;

    let answer = answer_of(&mut rx, request).await;
    assert_eq!(refusal(&answer), "the poll has ended");
}

#[tokio::test]
async fn failed_read_keeps_no_verdict_and_the_next_read_counts() {
    let stranger_end = end_at("$stranger:localhost", BOB, 1_700_000_000_001, POLL);
    let f = fixture(vec![poll_start(ALICE, 1), poll_end(ALICE)]).await;
    // The first read fails; the second one finds only a stranger's end.
    Mock::given(method("GET"))
        .and(path_regex(r"/_matrix/client/.*/rooms/[^/]+/relations/"))
        .respond_with(ResponseTemplate::new(500))
        .up_to_n_times(1)
        .mount(f.server.server())
        .await;
    mount_poll_ends(&f.server, vec![stranger_end]).await;
    let sent = mount_send(&f.server, &f.own, event_id!("$vote:localhost")).await;
    let mut rx = f.rx;
    let first = RequestId::next();
    let second = RequestId::next();

    let Fixture { reg, ctx, .. } = f;
    vote(
        &reg,
        first,
        RoomId::from(ROOM),
        None,
        poll_key(),
        vec!["1".to_owned()],
        &ctx,
    )
    .await;
    let refused = answer_of(&mut rx, first).await;
    assert_eq!(refusal(&refused), "the poll has ended");

    vote(
        &reg,
        second,
        RoomId::from(ROOM),
        None,
        poll_key(),
        vec!["1".to_owned()],
        &ctx,
    )
    .await;
    let answer = answer_of(&mut rx, second).await;
    assert!(
        matches!(answer, Event::Timeline(TimelineEvt::Done { .. })),
        "the failed read was kept as a verdict: {answer:?}"
    );
    sent_json(sent).await;
}

#[tokio::test]
async fn undecryptable_poll_end_on_the_server_does_not_close_the_poll() {
    let encrypted_end = json!({
        "type": "m.room.encrypted",
        "event_id": "$end:localhost",
        "sender": ALICE,
        "origin_server_ts": 1_700_000_000_001u64,
        "content": {
            "algorithm": "m.megolm.v1.aes-sha2",
            "ciphertext": "AAAA",
            "sender_key": "abc",
            "session_id": "unknown-session",
            "device_id": "DEVICE"
        }
    });
    let f = fixture(vec![poll_start(ALICE, 1), poll_end(ALICE)]).await;
    Mock::given(method("GET"))
        .and(path_regex(r"/_matrix/client/.*/rooms/[^/]+/relations/"))
        .respond_with(relations_page(vec![encrypted_end], None))
        .mount(f.server.server())
        .await;
    let sent = mount_send(&f.server, &f.own, event_id!("$vote:localhost")).await;
    let mut rx = f.rx;
    let request = RequestId::next();

    let Fixture { reg, ctx, .. } = f;
    vote(
        &reg,
        request,
        RoomId::from(ROOM),
        None,
        poll_key(),
        vec!["0".to_owned()],
        &ctx,
    )
    .await;

    let answer = answer_of(&mut rx, request).await;
    assert!(
        matches!(answer, Event::Timeline(TimelineEvt::Done { .. })),
        "an undecryptable end closed the poll: {answer:?}"
    );
    sent_json(sent).await;
}

#[tokio::test]
async fn poll_end_by_stranger_is_ignored() {
    let stranger_end = end_at("$end:localhost", BOB, 1_700_000_000_001, POLL);
    let f = fixture(vec![poll_start(ALICE, 1), stranger_end.clone()]).await;
    mount_poll_ends(&f.server, vec![stranger_end]).await;
    let sent = mount_send(&f.server, &f.own, event_id!("$vote:localhost")).await;
    let mut rx = f.rx;
    let request = RequestId::next();

    let Fixture { reg, ctx, .. } = f;
    vote(
        &reg,
        request,
        RoomId::from(ROOM),
        None,
        poll_key(),
        vec!["1".to_owned()],
        &ctx,
    )
    .await;

    let answer = answer_of(&mut rx, request).await;
    assert!(
        matches!(answer, Event::Timeline(TimelineEvt::Done { .. })),
        "a stranger's end closed the poll: {answer:?}"
    );
    sent_json(sent).await;
}

#[tokio::test]
async fn poll_end_by_creator_is_kept() {
    let creator_end = poll_end(ALICE);
    let f = fixture(vec![poll_start(ALICE, 1), creator_end.clone()]).await;
    mount_poll_ends(&f.server, vec![creator_end]).await;
    let mut rx = f.rx;
    let request = RequestId::next();

    let Fixture { reg, ctx, .. } = f;
    vote(
        &reg,
        request,
        RoomId::from(ROOM),
        None,
        poll_key(),
        vec!["0".to_owned()],
        &ctx,
    )
    .await;

    let answer = answer_of(&mut rx, request).await;
    assert_eq!(refusal(&answer), "the poll has ended");
}

#[tokio::test]
async fn poll_end_by_moderator_is_kept() {
    let moderator_end = end_at("$end:localhost", CAROL, 1_700_000_000_001, POLL);
    let f = fixture_with(
        vec![poll_start(ALICE, 1), moderator_end.clone()],
        vec![room_create("{ME}"), power_levels(CAROL, 50)],
    )
    .await;
    mount_poll_ends(&f.server, vec![moderator_end]).await;
    let mut rx = f.rx;
    let request = RequestId::next();

    let Fixture { reg, ctx, .. } = f;
    vote(
        &reg,
        request,
        RoomId::from(ROOM),
        None,
        poll_key(),
        vec!["0".to_owned()],
        &ctx,
    )
    .await;

    let answer = answer_of(&mut rx, request).await;
    assert_eq!(refusal(&answer), "the poll has ended");
}

#[tokio::test]
async fn send_poll_queues_the_start_event() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    let reg = Registry::default();
    let own = client.user_id().expect("logged in").to_owned();
    let sent = mount_send(&server, &own, event_id!("$poll:localhost")).await;
    let request = RequestId::next();

    send(
        &reg,
        NewPoll {
            question: " Lunch? ".to_owned(),
            ..new_poll(request, &["Pizza", " Soup "], 1)
        },
        &ctx,
    )
    .await;

    let answer = answer_of(&mut rx, request).await;
    assert!(
        matches!(answer, Event::Timeline(TimelineEvt::Queued { .. })),
        "the poll was not queued: {answer:?}"
    );
    let event = sent_json(sent).await;
    assert_eq!(event["type"], "org.matrix.msc3381.poll.start");
    let start = &event["content"]["org.matrix.msc3381.poll.start"];
    assert_eq!(start["question"]["org.matrix.msc1767.text"], "Lunch?");
    assert_eq!(start["kind"], "org.matrix.msc3381.poll.disclosed");
    assert_eq!(start["max_selections"], 1);
    assert_eq!(start["answers"][0]["id"], "0");
    assert_eq!(start["answers"][0]["org.matrix.msc1767.text"], "Pizza");
    assert_eq!(start["answers"][1]["id"], "1");
    assert_eq!(start["answers"][1]["org.matrix.msc1767.text"], "Soup");
    assert_eq!(
        event["content"]["org.matrix.msc1767.text"],
        "Lunch?\n1. Pizza\n2. Soup"
    );
}

#[tokio::test]
async fn send_poll_rejects_invalid_polls_before_sending() {
    let (_server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    let reg = Registry::default();
    let too_many: Vec<String> = (0..=MAX_ANSWERS).map(|n| format!("answer {n}")).collect();
    let cases: Vec<(NewPoll, &str)> = vec![
        (
            NewPoll {
                question: "  ".to_owned(),
                ..new_poll(RequestId::next(), &["a", "b"], 1)
            },
            "empty poll question",
        ),
        (
            new_poll(RequestId::next(), &["only one"], 1),
            "a poll needs 2 to 20 answers",
        ),
        (
            new_poll(RequestId::next(), &["a", " "], 1),
            "empty poll answer",
        ),
        (
            new_poll(RequestId::next(), &["a", "b"], 0),
            "a poll needs at least one selection",
        ),
        (
            new_poll(RequestId::next(), &["a", "b"], 3),
            "a poll cannot allow more selections than answers",
        ),
        (
            NewPoll {
                answers: too_many,
                ..new_poll(RequestId::next(), &[], 1)
            },
            "a poll needs 2 to 20 answers",
        ),
    ];

    for (poll, reason) in cases {
        let request = poll.request;
        send(&reg, poll, &ctx).await;
        let answer = answer_of(&mut rx, request).await;
        assert_eq!(refusal(&answer), reason);
    }
}

#[tokio::test]
async fn send_poll_fails_in_unknown_room() {
    let (_server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    let reg = Registry::default();
    let request = RequestId::next();

    send(
        &reg,
        NewPoll {
            room: RoomId::from("!unknown:localhost"),
            ..new_poll(request, &["a", "b"], 1)
        },
        &ctx,
    )
    .await;

    let answer = answer_of(&mut rx, request).await;
    assert!(
        matches!(
            answer,
            Event::Error {
                kind: ErrorKind::NotFound,
                ..
            }
        ),
        "the poll was not refused as a missing room: {answer:?}"
    );
}

#[tokio::test]
async fn vote_queues_the_response_when_poll_is_open() {
    let f = fixture(vec![poll_start(ALICE, 1)]).await;
    let sent = mount_send(&f.server, &f.own, event_id!("$vote:localhost")).await;
    let mut rx = f.rx;
    let request = RequestId::next();

    let Fixture { reg, ctx, .. } = f;
    vote(
        &reg,
        request,
        RoomId::from(ROOM),
        None,
        poll_key(),
        vec!["1".to_owned()],
        &ctx,
    )
    .await;

    let answer = answer_of(&mut rx, request).await;
    assert!(
        matches!(answer, Event::Timeline(TimelineEvt::Done { .. })),
        "the vote was not answered: {answer:?}"
    );
    let event = sent_json(sent).await;
    assert_eq!(event["type"], "org.matrix.msc3381.poll.response");
    assert_eq!(
        event["content"]["org.matrix.msc3381.poll.response"]["answers"][0],
        "1"
    );
    assert_eq!(event["content"]["m.relates_to"]["event_id"], POLL);
    assert_eq!(event["content"]["m.relates_to"]["rel_type"], "m.reference");
}

#[tokio::test]
async fn vote_withdraws_the_vote_when_answers_are_empty() {
    let f = fixture(vec![poll_start(ALICE, 1)]).await;
    let sent = mount_send(&f.server, &f.own, event_id!("$vote:localhost")).await;
    let mut rx = f.rx;
    let request = RequestId::next();

    let Fixture { reg, ctx, .. } = f;
    vote(
        &reg,
        request,
        RoomId::from(ROOM),
        None,
        poll_key(),
        Vec::new(),
        &ctx,
    )
    .await;

    let answer = answer_of(&mut rx, request).await;
    assert!(
        matches!(answer, Event::Timeline(TimelineEvt::Done { .. })),
        "the withdrawal was not answered: {answer:?}"
    );
    let event = sent_json(sent).await;
    assert_eq!(
        event["content"]["org.matrix.msc3381.poll.response"]["answers"],
        json!([])
    );
}

#[tokio::test]
async fn vote_fails_when_poll_is_not_sent() {
    let f = fixture(vec![]).await;
    let mut rx = f.rx;
    let request = RequestId::next();

    vote(
        &f.reg,
        request,
        RoomId::from(ROOM),
        None,
        EventKey::Local("txn1".to_owned()),
        vec!["0".to_owned()],
        &f.ctx,
    )
    .await;

    let answer = answer_of(&mut rx, request).await;
    assert_eq!(refusal(&answer), "the poll is not sent yet");
}

#[tokio::test]
async fn vote_fails_when_poll_is_not_in_timeline() {
    let f = fixture(vec![]).await;
    let mut rx = f.rx;
    let request = RequestId::next();

    vote(
        &f.reg,
        request,
        RoomId::from(ROOM),
        None,
        poll_key(),
        vec!["0".to_owned()],
        &f.ctx,
    )
    .await;

    let answer = answer_of(&mut rx, request).await;
    assert_eq!(refusal(&answer), "the poll is not in this timeline");
}

#[tokio::test]
async fn vote_fails_when_target_is_not_a_poll() {
    let f = fixture(vec![message()]).await;
    let mut rx = f.rx;
    let request = RequestId::next();

    vote(
        &f.reg,
        request,
        RoomId::from(ROOM),
        None,
        EventKey::Remote(EventId::from("$message:localhost")),
        vec!["0".to_owned()],
        &f.ctx,
    )
    .await;

    let answer = answer_of(&mut rx, request).await;
    assert_eq!(refusal(&answer), "not a poll");
}

#[tokio::test]
async fn vote_fails_when_poll_has_ended() {
    let f = fixture(vec![poll_start(ALICE, 1), poll_end(ALICE)]).await;
    let mut rx = f.rx;
    let request = RequestId::next();

    vote(
        &f.reg,
        request,
        RoomId::from(ROOM),
        None,
        poll_key(),
        vec!["0".to_owned()],
        &f.ctx,
    )
    .await;

    let answer = answer_of(&mut rx, request).await;
    assert_eq!(refusal(&answer), "the poll has ended");
}

#[tokio::test]
async fn vote_fails_when_answer_is_unknown() {
    let f = fixture(vec![poll_start(ALICE, 1)]).await;
    let mut rx = f.rx;
    let request = RequestId::next();

    vote(
        &f.reg,
        request,
        RoomId::from(ROOM),
        None,
        poll_key(),
        vec!["7".to_owned()],
        &f.ctx,
    )
    .await;

    let answer = answer_of(&mut rx, request).await;
    assert_eq!(refusal(&answer), "unknown answer");
}

#[tokio::test]
async fn vote_fails_when_answer_is_repeated() {
    let f = fixture(vec![poll_start(ALICE, 2)]).await;
    let mut rx = f.rx;
    let request = RequestId::next();

    vote(
        &f.reg,
        request,
        RoomId::from(ROOM),
        None,
        poll_key(),
        vec!["0".to_owned(), "0".to_owned()],
        &f.ctx,
    )
    .await;

    let answer = answer_of(&mut rx, request).await;
    assert_eq!(refusal(&answer), "an answer is chosen twice");
}

#[tokio::test]
async fn vote_fails_when_too_many_answers() {
    let f = fixture(vec![poll_start(ALICE, 1)]).await;
    let mut rx = f.rx;
    let request = RequestId::next();

    vote(
        &f.reg,
        request,
        RoomId::from(ROOM),
        None,
        poll_key(),
        vec!["0".to_owned(), "1".to_owned()],
        &f.ctx,
    )
    .await;

    let answer = answer_of(&mut rx, request).await;
    assert_eq!(refusal(&answer), "too many answers for this poll");
}

#[tokio::test]
async fn end_queues_the_end_event_when_poll_is_own() {
    let f = fixture(vec![poll_start("{ME}", 1)]).await;
    let sent = mount_send(&f.server, &f.own, event_id!("$end:localhost")).await;
    let mut rx = f.rx;
    let request = RequestId::next();

    let Fixture { reg, ctx, .. } = f;
    end(&reg, request, RoomId::from(ROOM), None, poll_key(), &ctx).await;

    let answer = answer_of(&mut rx, request).await;
    assert!(
        matches!(answer, Event::Timeline(TimelineEvt::Done { .. })),
        "the end was not answered: {answer:?}"
    );
    let event = sent_json(sent).await;
    assert_eq!(event["type"], "org.matrix.msc3381.poll.end");
    assert_eq!(event["content"]["m.relates_to"]["event_id"], POLL);
    assert_eq!(event["content"]["m.relates_to"]["rel_type"], "m.reference");
    assert_eq!(event["content"]["org.matrix.msc1767.text"], ENDED_TEXT);
}

#[tokio::test]
async fn end_fails_when_poll_is_not_own() {
    let f = fixture(vec![poll_start(ALICE, 1)]).await;
    let mut rx = f.rx;
    let request = RequestId::next();

    end(
        &f.reg,
        request,
        RoomId::from(ROOM),
        None,
        poll_key(),
        &f.ctx,
    )
    .await;

    let answer = answer_of(&mut rx, request).await;
    assert_eq!(refusal(&answer), "only the sender can end the poll");
}

#[tokio::test]
async fn end_fails_when_poll_has_already_ended() {
    let f = fixture(vec![poll_start("{ME}", 1), poll_end("{ME}")]).await;
    let mut rx = f.rx;
    let request = RequestId::next();

    end(
        &f.reg,
        request,
        RoomId::from(ROOM),
        None,
        poll_key(),
        &f.ctx,
    )
    .await;

    let answer = answer_of(&mut rx, request).await;
    assert_eq!(refusal(&answer), "the poll has already ended");
}

#[tokio::test]
async fn end_fails_when_target_is_not_a_poll() {
    let f = fixture(vec![message()]).await;
    let mut rx = f.rx;
    let request = RequestId::next();

    end(
        &f.reg,
        request,
        RoomId::from(ROOM),
        None,
        EventKey::Remote(EventId::from("$message:localhost")),
        &f.ctx,
    )
    .await;

    let answer = answer_of(&mut rx, request).await;
    assert_eq!(refusal(&answer), "not a poll");
}

/// The root of the thread the thread tests use.
const THREAD_ROOT: &str = "$root:localhost";

/// The poll `POLL`, sent by `sender` as a reply in the thread of `THREAD_ROOT`.
fn thread_poll(sender: &str) -> Value {
    let mut event = poll_start(sender, 1);
    event["content"]["m.relates_to"] = json!({
        "rel_type": "m.thread",
        "event_id": THREAD_ROOT,
        "is_falling_back": true,
        "m.in_reply_to": { "event_id": THREAD_ROOT },
    });
    event
}

/// Serves the root of the thread, for any room (what the SDK fetches for a reply).
async fn mount_root(server: &MatrixMockServer, sender: &str) {
    Mock::given(method("GET"))
        .and(path_regex(r"/_matrix/client/v3/rooms/[^/]+/event/[^/]+$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "type": "m.room.message",
            "event_id": THREAD_ROOT,
            "sender": sender,
            "origin_server_ts": 1_700_000_000_000u64,
            "content": { "msgtype": "m.text", "body": "root" },
        })))
        .mount(server.server())
        .await;
}

/// Serves the thread of `THREAD_ROOT`: its root, and the poll `POLL` as its only reply.
async fn mount_thread(server: &MatrixMockServer, sender: &str) {
    mount_root(server, sender).await;
    Mock::given(method("GET"))
        .and(path_regex(
            r"/_matrix/client/v1/rooms/[^/]+/relations/[^/]+(/m\.thread)?$",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "chunk": [thread_poll(sender)],
            "prev_batch": null,
        })))
        .mount(server.server())
        .await;
}

/// Loads the thread of `THREAD_ROOT` in `reg`, and waits until `POLL` is in it.
async fn load_thread(reg: &Registry, ctx: &CoreCtx, room: &RoomId) {
    let root = EventId::from(THREAD_ROOT);
    registry::paginate_thread(reg, RequestId::next(), room.clone(), root.clone(), 20, ctx).await;
    let thread = registry::thread(reg, ctx, room, &root)
        .await
        .expect("the thread opens");
    let (_, diffs) = thread.subscribe().await;
    let mut diffs = pin!(diffs);
    tokio::time::timeout(TIMEOUT, async {
        while thread
            .item_by_event_id(event_id!("$poll:localhost"))
            .await
            .is_none()
        {
            if diffs.next().await.is_none() {
                panic!("the thread stopped");
            }
        }
    })
    .await
    .expect("the poll reaches the thread in time");
}

#[tokio::test]
async fn send_poll_in_thread_relates_to_root() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    let reg = Registry::default();
    let own = client.user_id().expect("logged in").to_owned();
    mount_root(&server, ALICE).await;
    let sent = mount_send(&server, &own, event_id!("$poll:localhost")).await;
    let request = RequestId::next();

    send(
        &reg,
        NewPoll {
            thread: Some(EventId::from(THREAD_ROOT)),
            ..new_poll(request, &["Pizza", "Soup"], 1)
        },
        &ctx,
    )
    .await;

    let answer = answer_of(&mut rx, request).await;
    assert!(
        matches!(answer, Event::Timeline(TimelineEvt::Queued { .. })),
        "the poll was not queued: {answer:?}"
    );
    let event = sent_json(sent).await;
    assert_eq!(event["type"], "org.matrix.msc3381.poll.start");
    assert_eq!(event["content"]["m.relates_to"]["rel_type"], "m.thread");
    assert_eq!(event["content"]["m.relates_to"]["event_id"], THREAD_ROOT);
}

#[tokio::test]
async fn vote_poll_in_thread_finds_poll() {
    let f = fixture(vec![]).await;
    mount_thread(&f.server, ALICE).await;
    load_thread(&f.reg, &f.ctx, &RoomId::from(ROOM)).await;
    let sent = mount_send(&f.server, &f.own, event_id!("$vote:localhost")).await;
    let mut rx = f.rx;
    let request = RequestId::next();

    let Fixture { reg, ctx, .. } = f;
    vote(
        &reg,
        request,
        RoomId::from(ROOM),
        Some(EventId::from(THREAD_ROOT)),
        poll_key(),
        vec!["1".to_owned()],
        &ctx,
    )
    .await;

    let answer = answer_of(&mut rx, request).await;
    assert!(
        matches!(answer, Event::Timeline(TimelineEvt::Done { .. })),
        "the vote was not answered: {answer:?}"
    );
    let event = sent_json(sent).await;
    assert_eq!(event["type"], "org.matrix.msc3381.poll.response");
    assert_eq!(
        event["content"]["org.matrix.msc3381.poll.response"]["answers"][0],
        "1"
    );
    assert_eq!(event["content"]["m.relates_to"]["event_id"], POLL);
    assert_eq!(event["content"]["m.relates_to"]["rel_type"], "m.reference");
}

#[tokio::test]
async fn end_poll_in_thread_finds_poll() {
    let f = fixture(vec![]).await;
    mount_thread(&f.server, f.own.as_str()).await;
    load_thread(&f.reg, &f.ctx, &RoomId::from(ROOM)).await;
    let sent = mount_send(&f.server, &f.own, event_id!("$end:localhost")).await;
    let mut rx = f.rx;
    let request = RequestId::next();

    let Fixture { reg, ctx, .. } = f;
    end(
        &reg,
        request,
        RoomId::from(ROOM),
        Some(EventId::from(THREAD_ROOT)),
        poll_key(),
        &ctx,
    )
    .await;

    let answer = answer_of(&mut rx, request).await;
    assert!(
        matches!(answer, Event::Timeline(TimelineEvt::Done { .. })),
        "the end was not answered: {answer:?}"
    );
    let event = sent_json(sent).await;
    assert_eq!(event["type"], "org.matrix.msc3381.poll.end");
    assert_eq!(event["content"]["m.relates_to"]["event_id"], POLL);
    assert_eq!(event["content"]["m.relates_to"]["rel_type"], "m.reference");
}

/// The edit of `POLL` the edit tests send: the question `Tea?` and two answers.
fn poll_edit(request: RequestId) -> PollEdit {
    PollEdit {
        request,
        room: RoomId::from(ROOM),
        thread: None,
        poll: poll_key(),
        question: "Tea?".to_owned(),
        answers: vec!["Tea".to_owned(), "Coffee".to_owned()],
        kind: PollKind::Disclosed,
        max_selections: 1,
    }
}

#[tokio::test]
async fn edit_poll_replaces_question_and_answers() {
    let f = fixture(vec![poll_start("{ME}", 1)]).await;
    let sent = mount_send(&f.server, &f.own, event_id!("$edit:localhost")).await;
    let mut rx = f.rx;
    let request = RequestId::next();

    let Fixture { reg, ctx, .. } = f;
    edit(&reg, poll_edit(request), &ctx).await;

    let answer = answer_of(&mut rx, request).await;
    assert!(
        matches!(answer, Event::Timeline(TimelineEvt::Done { .. })),
        "the edit was not answered: {answer:?}"
    );
    let event = sent_json(sent).await;
    assert_eq!(event["type"], "org.matrix.msc3381.poll.start");
    assert_eq!(event["content"]["m.relates_to"]["rel_type"], "m.replace");
    assert_eq!(event["content"]["m.relates_to"]["event_id"], POLL);
    let new = &event["content"]["m.new_content"];
    let start = &new["org.matrix.msc3381.poll.start"];
    assert_eq!(start["question"]["org.matrix.msc1767.text"], "Tea?");
    assert_eq!(start["answers"][0]["org.matrix.msc1767.text"], "Tea");
    assert_eq!(start["answers"][1]["org.matrix.msc1767.text"], "Coffee");
}

#[tokio::test]
async fn edit_poll_refused_after_a_vote() {
    let f = fixture(vec![poll_start("{ME}", 1), poll_vote(ALICE, "0")]).await;
    let mut rx = f.rx;
    let request = RequestId::next();

    edit(&f.reg, poll_edit(request), &f.ctx).await;

    let answer = answer_of(&mut rx, request).await;
    assert_eq!(refusal(&answer), "the poll has votes");
}

#[tokio::test]
async fn edit_poll_refused_for_another_senders_poll() {
    let f = fixture(vec![poll_start(ALICE, 1)]).await;
    let mut rx = f.rx;
    let request = RequestId::next();

    edit(&f.reg, poll_edit(request), &f.ctx).await;

    let answer = answer_of(&mut rx, request).await;
    assert_eq!(refusal(&answer), "only the sender can edit the poll");
}

#[tokio::test]
async fn edit_poll_refused_when_ended() {
    let f = fixture(vec![poll_start("{ME}", 1), poll_end("{ME}")]).await;
    let mut rx = f.rx;
    let request = RequestId::next();

    edit(&f.reg, poll_edit(request), &f.ctx).await;

    let answer = answer_of(&mut rx, request).await;
    assert_eq!(refusal(&answer), "the poll has ended");
}

/// Serves one page of the messages of `ROOM`: the page that starts at `from` (the live end of
/// the room when `None`), with the token `end` of the next older page.
async fn mount_page(
    server: &MatrixMockServer,
    from: Option<&str>,
    chunk: Vec<Value>,
    end: Option<&str>,
) {
    let mock =
        Mock::given(method("GET")).and(path_regex(r"/_matrix/client/v3/rooms/[^/]+/messages$"));
    let mock = match from {
        Some(token) => mock.and(query_param("from", token)),
        None => mock.and(query_param_is_missing("from")),
    };
    mock.respond_with(ResponseTemplate::new(200).set_body_json(json!({
        "chunk": chunk,
        "start": "start",
        "end": end,
    })))
    .mount(server.server())
    .await;
}

/// The answer to a `GetPollHistory` command: the polls, the next token and whether the start
/// of the room was reached.
async fn history_of(
    rx: &mut broadcast::Receiver<Event>,
    request: RequestId,
) -> (Vec<PollSummary>, Option<String>, bool) {
    let answer = await_event(rx, TIMEOUT, |evt| match evt {
        Event::Timeline(TimelineEvt::PollHistory { request: got, .. }) => *got == request,
        Event::Error {
            request: Some(got), ..
        } => *got == request,
        _ => false,
    })
    .await
    .expect("the history is answered");
    match answer {
        Event::Timeline(TimelineEvt::PollHistory {
            polls,
            next,
            reached_start,
            ..
        }) => (polls, next, reached_start),
        other => panic!("the history was not read: {other:?}"),
    }
}

#[tokio::test]
async fn poll_history_lists_polls_newest_first() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    let now = now_ms();
    mount_page(
        &server,
        None,
        vec![
            poll_at("$p3:localhost", ALICE, now - 1_000, 1),
            poll_at("$p2:localhost", ALICE, now - 2_000, 1),
            poll_at("$p1:localhost", ALICE, now - 3_000, 1),
        ],
        None,
    )
    .await;
    let request = RequestId::next();

    history(
        request,
        RoomId::from(ROOM),
        1,
        None,
        &PollCursors::default(),
        &ctx,
    )
    .await;

    let (polls, next, reached_start) = history_of(&mut rx, request).await;
    let ids: Vec<&str> = polls.iter().map(|poll| poll.event.as_str()).collect();
    assert_eq!(ids, ["$p3:localhost", "$p2:localhost", "$p1:localhost"]);
    assert_eq!(next, None);
    assert!(reached_start);
}

#[tokio::test]
async fn poll_history_end_from_another_sender_is_ignored() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    let now = now_ms();
    mount_page(
        &server,
        None,
        vec![
            end_at("$e2:localhost", ALICE, now - 200, "$p2:localhost"),
            end_at(
                "$e1:localhost",
                "@bob:localhost",
                now - 500,
                "$p1:localhost",
            ),
            poll_at("$p2:localhost", ALICE, now - 1_000, 1),
            poll_at("$p1:localhost", ALICE, now - 2_000, 1),
        ],
        None,
    )
    .await;
    let request = RequestId::next();

    history(
        request,
        RoomId::from(ROOM),
        1,
        None,
        &PollCursors::default(),
        &ctx,
    )
    .await;

    let (polls, _, _) = history_of(&mut rx, request).await;
    let ended: Vec<(&str, bool)> = polls
        .iter()
        .map(|poll| (poll.event.as_str(), poll.ended))
        .collect();
    assert_eq!(ended, [("$p2:localhost", true), ("$p1:localhost", false)]);
}

#[tokio::test]
async fn poll_history_ignores_stranger_end() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    let now = now_ms();
    mount_page(
        &server,
        None,
        vec![
            end_at("$e1:localhost", BOB, now - 500, "$p1:localhost"),
            poll_at("$p1:localhost", ALICE, now - 2_000, 1),
        ],
        None,
    )
    .await;
    let request = RequestId::next();

    history(
        request,
        RoomId::from(ROOM),
        1,
        None,
        &PollCursors::default(),
        &ctx,
    )
    .await;

    let (polls, _, _) = history_of(&mut rx, request).await;
    let ended: Vec<(&str, bool)> = polls
        .iter()
        .map(|poll| (poll.event.as_str(), poll.ended))
        .collect();
    assert_eq!(ended, [("$p1:localhost", false)]);
}

#[tokio::test]
async fn poll_history_stops_at_the_day_limit() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    let now = now_ms();
    // The first page is inside the window and names an older one. The second page is all
    // older than the window, so the walk stops there and never asks for the page it names.
    mount_page(
        &server,
        None,
        vec![poll_at("$recent:localhost", ALICE, now - 3_600_000, 1)],
        Some("t2"),
    )
    .await;
    mount_page(
        &server,
        Some("t2"),
        vec![poll_at("$old:localhost", ALICE, now - 3 * DAY_MS, 1)],
        Some("t3"),
    )
    .await;
    let request = RequestId::next();

    history(
        request,
        RoomId::from(ROOM),
        1,
        None,
        &PollCursors::default(),
        &ctx,
    )
    .await;

    let (polls, next, reached_start) = history_of(&mut rx, request).await;
    let ids: Vec<&str> = polls.iter().map(|poll| poll.event.as_str()).collect();
    assert_eq!(ids, ["$recent:localhost"]);
    assert_eq!(next, None);
    assert!(!reached_start);
}

#[tokio::test]
async fn poll_history_reports_reached_start() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    let now = now_ms();
    mount_page(
        &server,
        None,
        vec![poll_at("$p2:localhost", ALICE, now - 1_000, 1)],
        Some("t1"),
    )
    .await;
    mount_page(
        &server,
        Some("t1"),
        vec![poll_at("$p1:localhost", ALICE, now - 2_000, 1)],
        None,
    )
    .await;
    let request = RequestId::next();

    history(
        request,
        RoomId::from(ROOM),
        1,
        None,
        &PollCursors::default(),
        &ctx,
    )
    .await;

    let (polls, next, reached_start) = history_of(&mut rx, request).await;
    let ids: Vec<&str> = polls.iter().map(|poll| poll.event.as_str()).collect();
    assert_eq!(ids, ["$p2:localhost", "$p1:localhost"]);
    assert_eq!(next, None);
    assert!(reached_start);
}

/// The content of a stable poll with the question `question`.
fn stable_body(question: &str) -> Value {
    // The stable text blocks are lists of representations.
    json!({
        "m.poll": {
            "question": { "m.text": [{ "body": question, "mimetype": "text/plain" }] },
            "kind": "m.disclosed",
            "max_selections": 1,
            "answers": [
                { "m.id": "0", "m.text": [{ "body": "Pizza", "mimetype": "text/plain" }] },
                { "m.id": "1", "m.text": [{ "body": "Soup", "mimetype": "text/plain" }] }
            ]
        },
        "m.text": [{ "body": question, "mimetype": "text/plain" }]
    })
}

/// A stable poll `id` by `sender` sent at `ts`, in `ROOM`, with the question `question`.
fn stable_poll_at(id: &str, sender: &str, ts: u64, question: &str) -> Value {
    json!({
        "type": "m.poll.start",
        "event_id": id,
        "sender": sender,
        "origin_server_ts": ts,
        "content": stable_body(question),
    })
}

/// A stable edit `id` by `sender` sent at `ts`, which replaces the poll `poll` with `question`.
fn stable_edit_at(id: &str, sender: &str, ts: u64, poll: &str, question: &str) -> Value {
    let mut event = stable_poll_at(id, sender, ts, question);
    event["content"]["m.relates_to"] = json!({ "rel_type": "m.replace", "event_id": poll });
    event["content"]["m.new_content"] = stable_body(question);
    event
}

#[tokio::test]
async fn poll_history_applies_a_stable_edit_from_the_sender_only() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    let now = now_ms();
    mount_page(
        &server,
        None,
        vec![
            stable_edit_at("$edit:localhost", ALICE, now - 500, "$p1:localhost", "Tea?"),
            stable_edit_at(
                "$hack:localhost",
                "@bob:localhost",
                now - 400,
                "$p1:localhost",
                "Hacked?",
            ),
            stable_poll_at("$p1:localhost", ALICE, now - 1_000, "Lunch?"),
        ],
        None,
    )
    .await;
    let request = RequestId::next();

    history(
        request,
        RoomId::from(ROOM),
        1,
        None,
        &PollCursors::default(),
        &ctx,
    )
    .await;

    let (polls, _, _) = history_of(&mut rx, request).await;
    let found: Vec<(&str, &str)> = polls
        .iter()
        .map(|poll| (poll.event.as_str(), poll.question.as_str()))
        .collect();
    assert_eq!(found, [("$p1:localhost", "Tea?")]);
}

#[tokio::test]
async fn poll_history_reports_the_thread_of_a_poll() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    let now = now_ms();
    let mut threaded = poll_at("$p2:localhost", ALICE, now - 1_000, 1);
    threaded["content"]["m.relates_to"] = json!({
        "rel_type": "m.thread",
        "event_id": THREAD_ROOT,
        "is_falling_back": true,
        "m.in_reply_to": { "event_id": THREAD_ROOT },
    });
    mount_page(
        &server,
        None,
        vec![threaded, poll_at("$p1:localhost", ALICE, now - 2_000, 1)],
        None,
    )
    .await;
    let request = RequestId::next();

    history(
        request,
        RoomId::from(ROOM),
        1,
        None,
        &PollCursors::default(),
        &ctx,
    )
    .await;

    let (polls, _, _) = history_of(&mut rx, request).await;
    let threads: Vec<Option<&str>> = polls
        .iter()
        .map(|poll| poll.thread.as_ref().map(|root| root.as_str()))
        .collect();
    assert_eq!(threads, [Some(THREAD_ROOT), None]);
}

#[tokio::test]
async fn poll_history_keeps_a_recent_poll_listed_after_an_old_one() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    let now = now_ms();
    mount_page(
        &server,
        None,
        vec![
            poll_at("$old:localhost", ALICE, now - 3 * DAY_MS, 1),
            poll_at("$recent:localhost", ALICE, now - 1_000, 1),
        ],
        None,
    )
    .await;
    let request = RequestId::next();

    history(
        request,
        RoomId::from(ROOM),
        1,
        None,
        &PollCursors::default(),
        &ctx,
    )
    .await;

    let (polls, next, reached_start) = history_of(&mut rx, request).await;
    let ids: Vec<&str> = polls.iter().map(|poll| poll.event.as_str()).collect();
    assert_eq!(ids, ["$recent:localhost"]);
    assert_eq!(next, None);
    assert!(reached_start);
}

#[tokio::test]
async fn poll_history_reads_an_end_found_in_an_earlier_call() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    let now = now_ms();
    // The end is in the first page, the start in the second: the first call reads one page.
    mount_page(
        &server,
        None,
        vec![end_at("$e:localhost", ALICE, now - 100, "$p1:localhost")],
        Some("t1"),
    )
    .await;
    mount_page(
        &server,
        Some("t1"),
        vec![poll_at("$p1:localhost", ALICE, now - 1_000, 1)],
        None,
    )
    .await;
    let cursors = PollCursors::default();
    let room = RoomId::from(ROOM);

    let first = read_history(&ctx, &cursors, &room, 1, None, now, 1)
        .await
        .expect("the first call reads");
    assert!(first.polls.is_empty());
    assert!(!first.reached_start);
    let id = first.next.expect("the walk is kept open");

    let second = read_history(&ctx, &cursors, &room, 1, Some(id), now, 1)
        .await
        .expect("the resumed call reads");
    let ended: Vec<(&str, bool)> = second
        .polls
        .iter()
        .map(|poll| (poll.event.as_str(), poll.ended))
        .collect();
    assert_eq!(ended, [("$p1:localhost", true)]);
    assert_eq!(second.next, None);
    assert!(second.reached_start);
}

#[tokio::test]
async fn poll_history_resumes_after_the_page_cap() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    let now = now_ms();
    // Eleven pages of one poll each: a call reads at most `MAX_HISTORY_PAGES`, ten.
    for page in 1..=11u64 {
        let from = (page > 1).then(|| format!("t{}", page - 1));
        let end = (page < 11).then(|| format!("t{page}"));
        let id = format!("$p{page}:localhost");
        mount_page(
            &server,
            from.as_deref(),
            vec![poll_at(&id, ALICE, now - page * 1_000, 1)],
            end.as_deref(),
        )
        .await;
    }
    let cursors = PollCursors::default();
    let room = RoomId::from(ROOM);

    let first = read_history(&ctx, &cursors, &room, 1, None, now, MAX_HISTORY_PAGES)
        .await
        .expect("the first call reads");
    assert_eq!(first.polls.len(), MAX_HISTORY_PAGES);
    assert!(!first.reached_start);
    let id = first.next.expect("the walk resumes");

    // The cursor is not consumed: a resumed call that is repeated reads the same rest.
    for _ in 0..2 {
        let rest = read_history(
            &ctx,
            &cursors,
            &room,
            1,
            Some(id.clone()),
            now,
            MAX_HISTORY_PAGES,
        )
        .await
        .expect("the resumed call reads");
        let ids: Vec<&str> = rest.polls.iter().map(|poll| poll.event.as_str()).collect();
        assert_eq!(ids, ["$p11:localhost"]);
        assert_eq!(rest.next, None);
        assert!(rest.reached_start);
    }
}

#[tokio::test]
async fn poll_history_refuses_zero_days() {
    let (_server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);

    let result = read_history(
        &ctx,
        &PollCursors::default(),
        &RoomId::from(ROOM),
        0,
        None,
        now_ms(),
        MAX_HISTORY_PAGES,
    )
    .await;

    let Err(kind) = result else {
        panic!("a history of no day was read");
    };
    let ErrorKind::Other(reason) = kind else {
        panic!("the history was not refused with a reason");
    };
    assert_eq!(reason, "the history covers at least one day");
}

#[tokio::test]
async fn poll_history_refuses_an_unknown_cursor() {
    let (_server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    let request = RequestId::next();

    history(
        request,
        RoomId::from(ROOM),
        1,
        Some("42".to_owned()),
        &PollCursors::default(),
        &ctx,
    )
    .await;

    let answer = answer_of(&mut rx, request).await;
    assert_eq!(refusal(&answer), "unknown poll history cursor");
}
