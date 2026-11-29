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
pub(super) fn text_of(block: &TextContentBlock) -> String {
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
mod tests;
