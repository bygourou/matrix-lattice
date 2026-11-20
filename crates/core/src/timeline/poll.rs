//! Polls (F33a, MSC3381): creating one, editing it, voting on it, closing it, the view of its
//! votes, and the poll history of a room.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::room::MessagesOptions;
use matrix_sdk::room::edit::EditedContent;
use matrix_sdk::ruma::api::client::filter::RoomEventFilter;
use matrix_sdk::ruma::events::message::TextContentBlock;
use matrix_sdk::ruma::events::poll::start::PollKind as SdkPollKind;
use matrix_sdk::ruma::events::poll::unstable_end::UnstablePollEndEventContent;
use matrix_sdk::ruma::events::poll::unstable_response::UnstablePollResponseEventContent;
use matrix_sdk::ruma::events::poll::unstable_start::{
    NewUnstablePollStartEventContent, UnstablePollAnswer, UnstablePollAnswers,
    UnstablePollStartContentBlock, UnstablePollStartEventContent,
};
use matrix_sdk::ruma::events::room::message::{Relation, RelationWithoutReplacement};
use matrix_sdk::ruma::events::{
    AnyMessageLikeEventContent, AnySyncMessageLikeEvent, AnySyncTimelineEvent, SyncMessageLikeEvent,
};
use matrix_sdk::ruma::{
    EventId as SdkEventId, MilliSecondsSinceUnixEpoch, OwnedEventId, OwnedUserId, UInt,
    UserId as SdkUserId, uint,
};
use matrix_sdk_ui::timeline::{PollState, Timeline};

use crate::api::timeline::{EventKey, Poll, PollAnswer, PollKind, PollSummary, TimelineEvt};
use crate::api::{Area, ErrorKind, Event, EventId, RequestId, RoomId, UserId};
use crate::ctx::CoreCtx;

use super::key::item_id;
use super::poll_end::{self, PollEnds};
use super::registry::Registry;
use super::{TimelineError, registry, room_lists};

/// Fewest answers a poll can have.
const MIN_ANSWERS: usize = 2;
/// Most answers a poll can have.
const MAX_ANSWERS: usize = 20;
/// The fallback text of a poll that is closed.
const ENDED_TEXT: &str = "The poll has ended.";
/// Server pages one `GetPollHistory` reads, at most: bounds the work of a command.
const MAX_HISTORY_PAGES: usize = 10;
/// Open poll-history walks kept for `GetPollHistory { from }`: the oldest is dropped beyond this.
const MAX_CURSORS: usize = 16;
/// Milliseconds in a day.
const DAY_MS: u64 = 86_400_000;
/// The types of poll starts and poll ends, stable and unstable. A poll edit has the start type.
const POLL_TYPES: [&str; 4] = [
    "m.poll.start",
    "org.matrix.msc3381.poll.start",
    "m.poll.end",
    "org.matrix.msc3381.poll.end",
];
/// The type of an encrypted event: a poll in an encrypted room is read from it, decrypted.
const ENCRYPTED_TYPE: &str = "m.room.encrypted";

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

/// The fields of `TimelineCmd::EditPoll`.
pub(super) struct PollEdit {
    pub request: RequestId,
    pub room: RoomId,
    /// The thread root when the poll is in a thread.
    pub thread: Option<EventId>,
    /// The poll (`EventKey::Remote`).
    pub poll: EventKey,
    pub question: String,
    pub answers: Vec<String>,
    pub kind: PollKind,
    pub max_selections: u64,
}

/// What the vote, end and edit commands need to know about the poll they target.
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
    /// Someone has voted on the poll.
    has_votes: bool,
}

/// The view of `poll`: the votes counted per answer. `own_user` (when known) marks the
/// answers they picked. `end_valid` tells whether the end of the poll, if any, counts: an end
/// that does not is not shown as closing it.
pub(super) fn to_vm(poll: &PollState, own_user: Option<&SdkUserId>, end_valid: bool) -> Poll {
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
        ended: results.end_time.is_some() && end_valid,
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

/// The fallback text and the start block of a poll, or the reason it is invalid. A new poll and
/// an edit of one share them.
fn start_parts(
    question: &str,
    answers: &[String],
    kind: PollKind,
    max_selections: u64,
) -> Result<(String, UnstablePollStartContentBlock), ErrorKind> {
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
    Ok((fallback, block))
}

/// The `m.poll.start` content of a new poll, or the reason it is invalid.
fn start_content(
    question: &str,
    answers: &[String],
    kind: PollKind,
    max_selections: u64,
) -> Result<AnyMessageLikeEventContent, ErrorKind> {
    let (fallback, block) = start_parts(question, answers, kind, max_selections)?;
    Ok(AnyMessageLikeEventContent::UnstablePollStart(
        UnstablePollStartEventContent::New(NewUnstablePollStartEventContent::plain_text(
            fallback, block,
        )),
    ))
}

/// A timestamp in milliseconds since the Unix epoch.
fn millis(ts: MilliSecondsSinceUnixEpoch) -> u64 {
    u64::from(ts.0)
}

/// The current time, in milliseconds since the Unix epoch.
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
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
/// be answered. `ends` holds the verdicts of the registry on the poll ends.
async fn poll_target(
    timeline: &Timeline,
    poll: &SdkEventId,
    ends: &PollEnds,
) -> Result<PollTarget, ErrorKind> {
    let Some(item) = timeline.item_by_event_id(poll).await else {
        return Err(invalid("the poll is not in this timeline"));
    };
    let Some(state) = item.content().as_poll() else {
        return Err(invalid("not a poll"));
    };
    let results = state.results();
    // The SDK takes every end at face value: an end that does not count leaves the poll open.
    // The verdict the lists hold is read first, so a poll is judged the same way everywhere.
    let ended = match results.end_time {
        Some(_) => match ends.verdict(poll) {
            Some(valid) => valid,
            None => poll_end::end_is_valid(timeline.room(), poll, item.sender()).await,
        },
        None => false,
    };
    Ok(PollTarget {
        answers: results
            .answers
            .iter()
            .map(|answer| answer.id.clone())
            .collect(),
        max_selections: results.max_selections,
        ended,
        is_own: item.is_own(),
        has_votes: results.votes.values().any(|voters| !voters.is_empty()),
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

/// Whether `poll` can be edited: the logged-in user sent it, it is still open, and nobody has
/// voted yet, so no vote refers to answers that are about to change.
fn check_edit(poll: &PollTarget) -> Result<(), ErrorKind> {
    if !poll.is_own {
        return Err(invalid("only the sender can edit the poll"));
    }
    if poll.ended {
        return Err(invalid("the poll has ended"));
    }
    if poll.has_votes {
        return Err(invalid("the poll has votes"));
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
    let target = poll_target(&shown, &poll, &reg.ends()).await?;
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
    let target = poll_target(&shown, &poll, &reg.ends()).await?;
    check_end(&target)?;
    let content = AnyMessageLikeEventContent::UnstablePollEnd(UnstablePollEndEventContent::new(
        ENDED_TEXT, poll,
    ));
    send_in_current(reg, ctx, room, content).await
}

/// Checks an edit against the poll it targets, in `thread` or in the room, then replaces the poll
/// in that timeline. The replacement goes through the send queue like a message edit.
async fn queue_edit(reg: &Registry, ctx: &CoreCtx, edit: &PollEdit) -> Result<(), ErrorKind> {
    let poll = remote_poll(&edit.poll)?;
    let (fallback_text, new_content) = start_parts(
        &edit.question,
        &edit.answers,
        edit.kind,
        edit.max_selections,
    )?;
    let shown = shown_timeline(reg, ctx, &edit.room, edit.thread.as_ref()).await?;
    let target = poll_target(&shown, &poll, &reg.ends()).await?;
    check_edit(&target)?;
    let item = item_id(&edit.poll)?;
    shown
        .edit(
            &item,
            EditedContent::PollStart {
                fallback_text,
                new_content,
            },
        )
        .await
        .map_err(|err| TimelineError::from(err).kind())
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

/// Handles `TimelineCmd::EditPoll`: answers `Done`.
pub(super) async fn edit(reg: &Registry, poll: PollEdit, ctx: &CoreCtx) {
    let result = queue_edit(reg, ctx, &poll).await;
    done(ctx, poll.request, result);
}

/// The polls of one call of the history, and where the call stops.
struct History {
    /// The polls read, newest first.
    polls: Vec<PollSummary>,
    /// The opaque id of the cursor that resumes the walk, when it stopped before the room's start
    /// and before the end of the window.
    next: Option<String>,
    /// The start of the room was reached.
    reached_start: bool,
}

/// Where a walk of the poll history stopped, kept so that the next call resumes it.
#[derive(Clone, Debug)]
struct Cursor {
    /// Order of creation: the lowest is the oldest.
    seq: u64,
    /// The room walked.
    room: RoomId,
    /// The server's token for the next older page.
    server_token: String,
    /// What the walk read so far, which the polls read later need.
    scan: Scan,
}

/// The cursors of the poll histories, shared by the commands of one core.
#[derive(Debug, Default)]
pub(super) struct PollCursors {
    book: Mutex<CursorBook>,
}

/// The open cursors, by id.
#[derive(Debug, Default)]
struct CursorBook {
    /// The sequence number of the next cursor.
    next_seq: u64,
    cursors: HashMap<String, Cursor>,
}

impl PollCursors {
    /// The book. A poisoned lock still holds valid entries, so it is used as it is.
    fn book(&self) -> MutexGuard<'_, CursorBook> {
        self.book.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Stores a walk that stopped before `server_token` and returns its id. Beyond `MAX_CURSORS`
    /// the oldest cursor is dropped.
    fn insert(&self, room: &RoomId, server_token: String, scan: Scan) -> String {
        let mut book = self.book();
        let seq = book.next_seq;
        book.next_seq = seq.saturating_add(1);
        let id = seq.to_string();
        book.cursors.insert(
            id.clone(),
            Cursor {
                seq,
                room: room.clone(),
                server_token,
                scan,
            },
        );
        while book.cursors.len() > MAX_CURSORS {
            let oldest = book
                .cursors
                .iter()
                .min_by_key(|(_, cursor)| cursor.seq)
                .map(|(id, _)| id.clone());
            let Some(oldest) = oldest else { break };
            book.cursors.remove(&oldest);
        }
        id
    }

    /// The token and the scan of the walk `id` of `room`. They are copied, not taken: the cursor
    /// stays valid, so a call that fails can be retried.
    fn resume(&self, id: &str, room: &RoomId) -> Result<(String, Scan), ErrorKind> {
        match self.book().cursors.get(id) {
            Some(cursor) if cursor.room == *room => {
                Ok((cursor.server_token.clone(), cursor.scan.clone()))
            }
            _ => Err(invalid("unknown poll history cursor")),
        }
    }
}

/// A poll start read, resolved into a `PollSummary` when its call ends.
#[derive(Clone, Debug)]
struct Start {
    id: OwnedEventId,
    sender: OwnedUserId,
    /// When the poll was sent, in milliseconds since the Unix epoch.
    ts: u64,
    question: String,
    /// The thread root, when the poll is in a thread.
    thread: Option<OwnedEventId>,
}

/// What a walk of the poll history has read, newest events first. The edits and the ends are
/// kept across calls: a poll's edits and end are newer than its start, so a later call needs them.
#[derive(Clone, Debug, Default)]
struct Scan {
    /// The poll starts read by the current call, newest first. Drained into its answer.
    starts: Vec<Start>,
    /// The questions of the edits read, by the poll each one replaces, with the editor.
    edits: HashMap<OwnedEventId, Vec<(OwnedUserId, String)>>,
    /// The senders of the ends read, by the poll they end.
    ends: HashMap<OwnedEventId, Vec<OwnedUserId>>,
}

/// The question text of a stable poll: its plain text, else its first text representation.
fn text_of(block: &TextContentBlock) -> String {
    block
        .find_plain()
        .or_else(|| block.first().map(|text| text.body.as_str()))
        .unwrap_or_default()
        .to_owned()
}

impl Scan {
    /// Reads one page of events, newest first. An event older than `cutoff` (in milliseconds) is
    /// skipped, and a later one may still be inside the window: events are not always in time
    /// order. Returns whether any event is inside the window: an empty page, or one whose events
    /// are all older, ends the walk.
    fn page(&mut self, events: &[TimelineEvent], cutoff: u64) -> bool {
        let mut in_window = false;
        for event in events {
            if event.timestamp().is_some_and(|ts| millis(ts) < cutoff) {
                continue;
            }
            in_window = true;
            // An event that does not parse, or is still encrypted for the client, is no poll.
            if let Ok(AnySyncTimelineEvent::MessageLike(message)) = event.raw().deserialize() {
                self.message(message);
            }
        }
        in_window
    }

    /// Reads one message-like event: a poll start, an edit of a poll, or the end of a poll.
    fn message(&mut self, event: AnySyncMessageLikeEvent) {
        match event {
            AnySyncMessageLikeEvent::PollStart(SyncMessageLikeEvent::Original(ev)) => {
                match &ev.content.relates_to {
                    Some(Relation::Replacement(edit)) => {
                        let question = text_of(&edit.new_content.poll.question.text);
                        self.edit(&edit.event_id, &ev.sender, question);
                    }
                    relation => {
                        let thread = match relation {
                            Some(Relation::Thread(thread)) => Some(thread.event_id.clone()),
                            _ => None,
                        };
                        let question = text_of(&ev.content.poll.question.text);
                        self.start(
                            &ev.event_id,
                            &ev.sender,
                            ev.origin_server_ts,
                            question,
                            thread,
                        );
                    }
                }
            }
            AnySyncMessageLikeEvent::UnstablePollStart(SyncMessageLikeEvent::Original(ev)) => {
                match &ev.content {
                    UnstablePollStartEventContent::New(new) => {
                        let thread = match &new.relates_to {
                            Some(RelationWithoutReplacement::Thread(thread)) => {
                                Some(thread.event_id.clone())
                            }
                            _ => None,
                        };
                        let question = new.poll_start.question.text.clone();
                        self.start(
                            &ev.event_id,
                            &ev.sender,
                            ev.origin_server_ts,
                            question,
                            thread,
                        );
                    }
                    UnstablePollStartEventContent::Replacement(edit) => {
                        let question = edit.relates_to.new_content.poll_start.question.text.clone();
                        self.edit(&edit.relates_to.event_id, &ev.sender, question);
                    }
                    _ => {}
                }
            }
            AnySyncMessageLikeEvent::PollEnd(SyncMessageLikeEvent::Original(ev)) => {
                self.end(&ev.content.relates_to.event_id, &ev.sender);
            }
            AnySyncMessageLikeEvent::UnstablePollEnd(SyncMessageLikeEvent::Original(ev)) => {
                self.end(&ev.content.relates_to.event_id, &ev.sender);
            }
            _ => {}
        }
    }

    /// Records an end of the poll `poll` sent by `sender`. Whether it counts is decided by
    /// `take_polls`.
    fn end(&mut self, poll: &OwnedEventId, sender: &OwnedUserId) {
        self.ends
            .entry(poll.clone())
            .or_default()
            .push(sender.clone());
    }

    /// Records an edit of the poll `poll` by `editor`, with the question it gives.
    fn edit(&mut self, poll: &OwnedEventId, editor: &OwnedUserId, question: String) {
        self.edits
            .entry(poll.clone())
            .or_default()
            .push((editor.clone(), question));
    }

    /// Records the poll `id` sent by `sender` at `ts`. It is resolved by `take_polls` at the end
    /// of the call, once every event of the page is read, so that an edit or an end on the same
    /// page counts whatever its position.
    fn start(
        &mut self,
        id: &OwnedEventId,
        sender: &OwnedUserId,
        ts: MilliSecondsSinceUnixEpoch,
        question: String,
        thread: Option<OwnedEventId>,
    ) {
        self.starts.push(Start {
            id: id.clone(),
            sender: sender.clone(),
            ts: millis(ts),
            question,
            thread,
        });
    }

    /// The polls started since the last call, newest first. The question is the latest one
    /// their sender gave. `ended` tells whether an end counts: one sent by the sender of the
    /// poll, or by a user `may_redact` allows to redact others' events.
    fn take_polls(&mut self, may_redact: impl Fn(&SdkUserId) -> bool + Copy) -> Vec<PollSummary> {
        let starts = std::mem::take(&mut self.starts);
        let edits = &self.edits;
        let ends = &self.ends;
        starts
            .into_iter()
            .map(|start| {
                let question = edits
                    .get(&start.id)
                    .and_then(|edits| edits.iter().find(|(editor, _)| *editor == start.sender))
                    .map_or(start.question, |(_, text)| text.clone());
                let ended = ends.get(&start.id).is_some_and(|senders| {
                    senders.iter().any(|sender| {
                        poll_end::end_counts(sender, &start.sender, may_redact(sender))
                    })
                });
                PollSummary {
                    event: EventId::from(start.id.as_str()),
                    sender: UserId::from(start.sender.as_str()),
                    question,
                    ts: start.ts,
                    ended,
                    thread: start
                        .thread
                        .as_ref()
                        .map(|root| EventId::from(root.as_str())),
                }
            })
            .collect()
    }
}

/// The filter of the poll history: poll starts and ends. In an encrypted room the server cannot
/// see the types inside, so the encrypted events are asked for and read after decryption.
fn poll_filter(encrypted: bool) -> RoomEventFilter {
    let mut types: Vec<String> = POLL_TYPES.iter().map(|kind| (*kind).to_owned()).collect();
    if encrypted {
        types.push(ENCRYPTED_TYPE.to_owned());
    }
    let mut filter = RoomEventFilter::default();
    filter.types = Some(types);
    filter
}

/// Reads the polls of `room` sent within the last `days` days, in at most `max_pages` server
/// pages. `from` is the cursor of an earlier call (`None` starts at the live end of the room).
/// `now` is the current time.
async fn read_history(
    ctx: &CoreCtx,
    cursors: &PollCursors,
    room: &RoomId,
    days: u32,
    from: Option<String>,
    now: u64,
    max_pages: usize,
) -> Result<History, ErrorKind> {
    if days == 0 {
        return Err(invalid("the history covers at least one day"));
    }
    // A cursor is copied, not taken: a call that fails below can be retried with it.
    let (mut token, mut scan) = match from.as_deref() {
        Some(id) => {
            let (token, scan) = cursors.resume(id, room)?;
            (Some(token), scan)
        }
        None => (None, Scan::default()),
    };
    let found = room_lists::find_room(room, ctx).map_err(|err| err.kind())?;
    let encrypted = found.encryption_state().is_encrypted();
    let levels = found.power_levels_or_default().await;
    let may_redact = |user: &SdkUserId| levels.user_can_redact_event_of_other(user);
    let cutoff = now.saturating_sub(u64::from(days) * DAY_MS);
    for _ in 0..max_pages {
        let mut options = MessagesOptions::backward().from(token.as_deref());
        options.limit = uint!(50);
        options.filter = poll_filter(encrypted);
        let page = found
            .messages(options)
            .await
            .map_err(|err| TimelineError::from(err).kind())?;
        let in_window = scan.page(&page.chunk, cutoff);
        // The window ends with a page that has nothing inside it, and the room's start with a
        // page that names no older one.
        let end = page.end;
        if !in_window {
            return Ok(History {
                polls: scan.take_polls(may_redact),
                next: None,
                reached_start: end.is_none(),
            });
        }
        match end {
            None => {
                return Ok(History {
                    polls: scan.take_polls(may_redact),
                    next: None,
                    reached_start: true,
                });
            }
            // The token of the page just read: the server repeats itself, so the walk stops here.
            Some(end) if token.as_deref() == Some(end.as_str()) => {
                return Ok(History {
                    polls: scan.take_polls(may_redact),
                    next: None,
                    reached_start: false,
                });
            }
            Some(end) => token = Some(end),
        }
    }
    let polls = scan.take_polls(may_redact);
    // The page cap was hit: the walk resumes from the next older page.
    let next = token.map(|server_token| cursors.insert(room, server_token, scan));
    Ok(History {
        polls,
        next,
        reached_start: false,
    })
}

/// Handles `TimelineCmd::GetPollHistory`: answers `PollHistory`, or the error the read hit.
pub(super) async fn history(
    request: RequestId,
    room: RoomId,
    days: u32,
    from: Option<String>,
    cursors: &PollCursors,
    ctx: &CoreCtx,
) {
    match read_history(ctx, cursors, &room, days, from, now_ms(), MAX_HISTORY_PAGES).await {
        Ok(read) => ctx.emit(Event::Timeline(TimelineEvt::PollHistory {
            request,
            polls: read.polls,
            next: read.next,
            reached_start: read.reached_start,
        })),
        Err(kind) => ctx.error(Area::Timeline, Some(request), kind),
    }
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
}
