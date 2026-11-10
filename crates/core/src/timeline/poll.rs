//! Polls (F33a, MSC3381): creating one, voting on it, closing it, and the view of its votes.

use std::collections::HashSet;
use std::sync::Arc;

use matrix_sdk::ruma::events::AnyMessageLikeEventContent;
use matrix_sdk::ruma::events::poll::start::PollKind as SdkPollKind;
use matrix_sdk::ruma::events::poll::unstable_end::UnstablePollEndEventContent;
use matrix_sdk::ruma::events::poll::unstable_response::UnstablePollResponseEventContent;
use matrix_sdk::ruma::events::poll::unstable_start::{
    NewUnstablePollStartEventContent, UnstablePollAnswer, UnstablePollAnswers,
    UnstablePollStartContentBlock, UnstablePollStartEventContent,
};
use matrix_sdk::ruma::{EventId as SdkEventId, OwnedEventId, UInt, UserId as SdkUserId};
use matrix_sdk_ui::timeline::{PollState, Timeline};

use crate::api::timeline::{EventKey, Poll, PollAnswer, PollKind, TimelineEvt};
use crate::api::{Area, ErrorKind, Event, EventId, RequestId, RoomId};
use crate::ctx::CoreCtx;

use super::registry::Registry;
use super::{TimelineError, registry};

/// Fewest answers a poll can have.
const MIN_ANSWERS: usize = 2;
/// Most answers a poll can have.
const MAX_ANSWERS: usize = 20;
/// The fallback text of a poll that is closed.
const ENDED_TEXT: &str = "The poll has ended.";

/// The fields of `TimelineCmd::SendPoll`.
pub(super) struct NewPoll {
    pub request: RequestId,
    pub room: RoomId,
    /// The thread root when the poll is in a thread.
    pub thread: Option<EventId>,
    pub question: String,
    pub answers: Vec<String>,
    pub kind: PollKind,
    pub max_selections: u64,
}

/// What the vote and end commands need to know about the poll they target.
#[derive(Debug)]
struct PollTarget {
    /// The ids of the answers, in the order the poll gave them.
    answers: Vec<String>,
    /// How many answers one voter may pick.
    max_selections: u64,
    /// The poll has been closed.
    ended: bool,
    /// The logged-in user sent the poll.
    is_own: bool,
}

/// The view of `poll`: the votes counted per answer. `own_user` (when known) marks the
/// answers they picked.
pub(super) fn to_vm(poll: &PollState, own_user: Option<&SdkUserId>) -> Poll {
    let results = poll.results();
    let voters: HashSet<&String> = results.votes.values().flatten().collect();
    let total_votes = count(voters.len());
    let answers: Vec<PollAnswer> = results
        .answers
        .iter()
        .map(|answer| PollAnswer {
            id: answer.id.clone(),
            text: answer.text.clone(),
            votes: count(results.votes.get(&answer.id).map_or(0, Vec::len)),
        })
        .collect();
    let own_votes: Vec<String> = own_user.map_or_else(Vec::new, |me| {
        results
            .answers
            .iter()
            .filter(|answer| {
                results
                    .votes
                    .get(&answer.id)
                    .is_some_and(|voters| voters.iter().any(|voter| voter.as_str() == me.as_str()))
            })
            .map(|answer| answer.id.clone())
            .collect()
    });
    // A custom kind, which this client does not know, hides its votes like undisclosed.
    let kind = if matches!(results.kind, SdkPollKind::Disclosed) {
        PollKind::Disclosed
    } else {
        PollKind::Undisclosed
    };
    Poll {
        question: results.question,
        kind,
        max_selections: results.max_selections,
        answers,
        total_votes,
        own_votes,
        ended: results.end_time.is_some(),
        edited: results.has_been_edited,
    }
}

/// A count as the contract carries it.
fn count(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// An invalid request, with the reason to show.
fn invalid(reason: &str) -> ErrorKind {
    ErrorKind::Other(reason.to_owned())
}

/// The `m.poll.start` content of a new poll, or the reason it is invalid.
fn start_content(
    question: &str,
    answers: &[String],
    kind: PollKind,
    max_selections: u64,
) -> Result<AnyMessageLikeEventContent, ErrorKind> {
    let question = question.trim();
    if question.is_empty() {
        return Err(invalid("empty poll question"));
    }
    let texts: Vec<&str> = answers.iter().map(|answer| answer.trim()).collect();
    if texts.iter().any(|text| text.is_empty()) {
        return Err(invalid("empty poll answer"));
    }
    if !(MIN_ANSWERS..=MAX_ANSWERS).contains(&texts.len()) {
        return Err(invalid("a poll needs 2 to 20 answers"));
    }
    if max_selections == 0 {
        return Err(invalid("a poll needs at least one selection"));
    }
    if max_selections > count(texts.len()) {
        return Err(invalid("a poll cannot allow more selections than answers"));
    }
    let max_selections =
        UInt::try_from(max_selections).map_err(|_| invalid("too many selections"))?;
    // The answer ids are their positions: unique, and stable for the votes that follow.
    let sdk_answers = texts
        .iter()
        .enumerate()
        .map(|(index, text)| UnstablePollAnswer::new(index.to_string(), *text))
        .collect::<Vec<_>>();
    let sdk_answers = UnstablePollAnswers::try_from(sdk_answers)
        .map_err(|_| invalid("a poll needs 2 to 20 answers"))?;
    let mut block = UnstablePollStartContentBlock::new(question, sdk_answers);
    block.kind = match kind {
        PollKind::Disclosed => SdkPollKind::Disclosed,
        PollKind::Undisclosed => SdkPollKind::Undisclosed,
    };
    block.max_selections = max_selections;
    // What clients without polls show: the question, then the answers numbered from 1.
    let lines: Vec<String> = texts
        .iter()
        .enumerate()
        .map(|(index, text)| format!("{}. {text}", index + 1))
        .collect();
    let fallback = format!("{question}\n{}", lines.join("\n"));
    Ok(AnyMessageLikeEventContent::UnstablePollStart(
        UnstablePollStartEventContent::New(NewUnstablePollStartEventContent::plain_text(
            fallback, block,
        )),
    ))
}

/// The event ID of the poll `key` points to. Only a poll the server has can be answered.
fn remote_poll(key: &EventKey) -> Result<OwnedEventId, ErrorKind> {
    match key {
        EventKey::Local(_) => Err(invalid("the poll is not sent yet")),
        EventKey::Remote(event) => <&SdkEventId>::try_from(event.as_str())
            .map(ToOwned::to_owned)
            .map_err(|_| invalid("invalid event id")),
    }
}

/// What `poll` is, as `timeline` shows it: a poll with its answers, or the reason it cannot
/// be answered.
async fn poll_target(timeline: &Timeline, poll: &SdkEventId) -> Result<PollTarget, ErrorKind> {
    let Some(item) = timeline.item_by_event_id(poll).await else {
        return Err(invalid("the poll is not in this timeline"));
    };
    let Some(state) = item.content().as_poll() else {
        return Err(invalid("not a poll"));
    };
    let results = state.results();
    Ok(PollTarget {
        answers: results
            .answers
            .iter()
            .map(|answer| answer.id.clone())
            .collect(),
        max_selections: results.max_selections,
        ended: results.end_time.is_some(),
        is_own: item.is_own(),
    })
}

/// Whether `answers` can be voted on `poll`: the poll is open, each answer is one of its ids
/// and is chosen once, and there are no more answers than selections. An empty list passes:
/// it withdraws the vote.
fn check_vote(poll: &PollTarget, answers: &[String]) -> Result<(), ErrorKind> {
    if poll.ended {
        return Err(invalid("the poll has ended"));
    }
    let mut chosen = HashSet::new();
    for answer in answers {
        if !poll.answers.contains(answer) {
            return Err(invalid("unknown answer"));
        }
        if !chosen.insert(answer) {
            return Err(invalid("an answer is chosen twice"));
        }
    }
    if count(answers.len()) > poll.max_selections {
        return Err(invalid("too many answers for this poll"));
    }
    Ok(())
}

/// Whether `poll` can be ended: the logged-in user sent it, and it is still open.
fn check_end(poll: &PollTarget) -> Result<(), ErrorKind> {
    if !poll.is_own {
        return Err(invalid("only the sender can end the poll"));
    }
    if poll.ended {
        return Err(invalid("the poll has already ended"));
    }
    Ok(())
}

/// Sends `content` in `timeline`: the local echo appears at once, the send goes on in the
/// background.
async fn send_content(
    timeline: &Timeline,
    content: AnyMessageLikeEventContent,
) -> Result<(), ErrorKind> {
    timeline
        .send(content)
        .await
        .map(|_| ())
        .map_err(|err| TimelineError::from(err).kind())
}

/// Answers `request` with `Done`, or with the error `result` holds.
fn done(ctx: &CoreCtx, request: RequestId, result: Result<(), ErrorKind>) {
    match result {
        Ok(()) => ctx.emit(Event::Timeline(TimelineEvt::Done { request })),
        Err(kind) => ctx.error(Area::Timeline, Some(request), kind),
    }
}

/// The timeline a poll of `thread` is shown in: the thread's, or the one `room` shows.
async fn shown_timeline(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
    thread: Option<&EventId>,
) -> Result<Arc<Timeline>, ErrorKind> {
    match thread {
        Some(root) => registry::thread(reg, ctx, room, root)
            .await
            .map_err(|failure| failure.kind()),
        None => registry::current(reg, ctx, room)
            .await
            .map_err(|err| err.kind()),
    }
}

/// Queues a poll start: in the thread `thread` when it is given, else in the live timeline of
/// `room`. The SDK adds the thread relation to a poll start sent in a thread-focused timeline.
async fn queue_start(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
    thread: Option<&EventId>,
    content: AnyMessageLikeEventContent,
) -> Result<(), ErrorKind> {
    if let Some(root) = thread {
        let timeline = registry::thread(reg, ctx, room, root)
            .await
            .map_err(|failure| failure.kind())?;
        return send_content(&timeline, content).await;
    }
    // A poll always goes to the live timeline, as a message does.
    let (timeline, returned_to_live) = registry::live_for_send(reg, ctx, room)
        .await
        .map_err(|err| err.kind())?;
    if returned_to_live {
        ctx.emit(Event::Timeline(TimelineEvt::ReturnedToLive {
            room: room.clone(),
        }));
    }
    send_content(&timeline, content).await
}

/// Sends a response or an end in the timeline `room` shows. They relate to the poll by
/// reference, so they need no thread relation, wherever the poll is.
async fn send_in_current(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
    content: AnyMessageLikeEventContent,
) -> Result<(), ErrorKind> {
    let timeline = registry::current(reg, ctx, room)
        .await
        .map_err(|err| err.kind())?;
    send_content(&timeline, content).await
}

/// Checks a vote against the poll it targets, in `thread` or in the room, then queues it.
async fn queue_vote(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
    thread: Option<&EventId>,
    poll: &EventKey,
    answers: &[String],
) -> Result<(), ErrorKind> {
    let poll = remote_poll(poll)?;
    let shown = shown_timeline(reg, ctx, room, thread).await?;
    let target = poll_target(&shown, &poll).await?;
    check_vote(&target, answers)?;
    let content = AnyMessageLikeEventContent::UnstablePollResponse(
        UnstablePollResponseEventContent::new(answers.to_vec(), poll),
    );
    send_in_current(reg, ctx, room, content).await
}

/// Checks the end of a poll against the poll it targets, in `thread` or in the room, then
/// queues it.
async fn queue_end(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
    thread: Option<&EventId>,
    poll: &EventKey,
) -> Result<(), ErrorKind> {
    let poll = remote_poll(poll)?;
    let shown = shown_timeline(reg, ctx, room, thread).await?;
    let target = poll_target(&shown, &poll).await?;
    check_end(&target)?;
    let content = AnyMessageLikeEventContent::UnstablePollEnd(UnstablePollEndEventContent::new(
        ENDED_TEXT, poll,
    ));
    send_in_current(reg, ctx, room, content).await
}

/// Handles `TimelineCmd::SendPoll`: answers `Queued`, or an error when nothing was queued.
pub(super) async fn send(reg: &Registry, poll: NewPoll, ctx: &CoreCtx) {
    let NewPoll {
        request,
        room,
        thread,
        question,
        answers,
        kind,
        max_selections,
    } = poll;
    let result = match start_content(&question, &answers, kind, max_selections) {
        Ok(content) => queue_start(reg, ctx, &room, thread.as_ref(), content).await,
        Err(reason) => Err(reason),
    };
    match result {
        Ok(()) => ctx.emit(Event::Timeline(TimelineEvt::Queued { request, room })),
        Err(kind) => ctx.error(Area::Timeline, Some(request), kind),
    }
}

/// Handles `TimelineCmd::VotePoll`: answers `Done`. An empty `answers` withdraws the vote.
pub(super) async fn vote(
    reg: &Registry,
    request: RequestId,
    room: RoomId,
    thread: Option<EventId>,
    poll: EventKey,
    answers: Vec<String>,
    ctx: &CoreCtx,
) {
    let result = queue_vote(reg, ctx, &room, thread.as_ref(), &poll, &answers).await;
    done(ctx, request, result);
}

/// Handles `TimelineCmd::EndPoll`: answers `Done`.
pub(super) async fn end(
    reg: &Registry,
    request: RequestId,
    room: RoomId,
    thread: Option<EventId>,
    poll: EventKey,
    ctx: &CoreCtx,
) {
    let result = queue_end(reg, ctx, &room, thread.as_ref(), &poll).await;
    done(ctx, request, result);
}

#[cfg(test)]
mod tests {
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
    use wiremock::matchers::{method, path, path_regex};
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
        json!({
            "type": "org.matrix.msc3381.poll.start",
            "event_id": POLL,
            "sender": sender,
            "origin_server_ts": 1_700_000_000_000u64,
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
        json!({
            "type": "org.matrix.msc3381.poll.end",
            "event_id": "$end:localhost",
            "sender": sender,
            "origin_server_ts": 1_700_000_000_001u64,
            "content": {
                "org.matrix.msc1767.text": ENDED_TEXT,
                "org.matrix.msc3381.poll.end": {},
                "m.relates_to": { "rel_type": "m.reference", "event_id": POLL }
            }
        })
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
        let (server, client) = logged_in_room().await;
        let own = client.user_id().expect("logged in").to_owned();
        let (dir, ctx, rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        registry::current(&reg, &ctx, &room)
            .await
            .expect("the timeline opens");
        let events: Vec<Value> = serde_json::from_str(
            &serde_json::to_string(&events)
                .expect("the events serialise")
                .replace("{ME}", own.as_str()),
        )
        .expect("the events parse back");
        let sync = json!({
            "next_batch": "s2",
            "rooms": { "join": { "!room:localhost": {
                "timeline": { "events": events, "limited": false, "prev_batch": "t1" },
                "state": { "events": [] }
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
        registry::paginate_thread(reg, RequestId::next(), room.clone(), root.clone(), 20, ctx)
            .await;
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
}
