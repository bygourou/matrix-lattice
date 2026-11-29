//! Whether the end of a poll counts. Only the sender of the poll, and a user who may redact
//! others' events in the room, can end it. The SDK takes the ends at face value, so the ends
//! the server holds are read here, and a list whose poll an end refused is restarted to show
//! the poll open.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eyeball_im::VectorDiff;
use matrix_sdk::Room;
use matrix_sdk::deserialized_responses::TimelineEventKind;
use matrix_sdk::room::{IncludeRelations, RelationsOptions};
use matrix_sdk::ruma::events::relation::RelationType;
use matrix_sdk::ruma::events::{
    AnySyncMessageLikeEvent, AnySyncTimelineEvent, SyncMessageLikeEvent,
};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{EventId as SdkEventId, OwnedEventId, OwnedUserId, UserId as SdkUserId};
use matrix_sdk_ui::timeline::TimelineItem as SdkItem;
use tokio::task::JoinSet;

use crate::api::ListKey;

use super::registry::Registry;

/// The most pages of relations read for one poll. A poll with more is not checked.
const MAX_PAGES: usize = 20;
/// How long one read of the relations may take. A read past it counts as a failed read.
const READ_TIMEOUT: Duration = Duration::from_secs(20);

/// Why the ends of a poll could not be read.
#[derive(Debug, thiserror::Error)]
pub(super) enum CheckError {
    #[error("the relations of the poll are not read")]
    Read(#[source] matrix_sdk::Error),
    #[error("the relations of the poll did not arrive in time")]
    Timeout,
    #[error("the relations of the poll go on past {MAX_PAGES} pages")]
    TooManyPages,
}

/// Whether an end sent by `sender` counts for a poll sent by `creator`: the sender of the poll
/// itself, or a user who may redact others' events in the room (`may_redact`).
pub(super) fn end_counts(sender: &SdkUserId, creator: &SdkUserId, may_redact: bool) -> bool {
    sender == creator || may_redact
}

/// Whether a poll is closed, given for each end the server holds whether it counts. With no
/// end to judge, the SDK's view stands; otherwise one end that counts closes the poll.
pub(super) fn closes(counts: &[bool]) -> bool {
    counts.is_empty() || counts.contains(&true)
}

/// The sender of `raw` when it is a poll end that is not redacted.
fn end_sender(raw: &Raw<AnySyncTimelineEvent>) -> Option<OwnedUserId> {
    match raw.deserialize() {
        Ok(AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::PollEnd(
            SyncMessageLikeEvent::Original(end),
        ))) => Some(end.sender),
        Ok(AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::UnstablePollEnd(
            SyncMessageLikeEvent::Original(end),
        ))) => Some(end.sender),
        _ => None,
    }
}

/// Whether one relation of a poll sent by `creator` counts as an end: `None` when it is not a
/// poll end. An undecryptable relation may be an end, and it does not count.
fn relation_counts(
    kind: &TimelineEventKind,
    creator: &SdkUserId,
    may_redact: impl Fn(&SdkUserId) -> bool,
) -> Option<bool> {
    if kind.is_utd() {
        return Some(false);
    }
    let sender = end_sender(kind.raw())?;
    Some(end_counts(&sender, creator, may_redact(&sender)))
}

/// Whether each poll end among `relations`, for a poll sent by `creator`, counts: one entry per
/// end, in order. The relations that are not ends are skipped.
fn page_counts<'a>(
    relations: impl IntoIterator<Item = &'a TimelineEventKind>,
    creator: &SdkUserId,
    may_redact: impl Fn(&SdkUserId) -> bool,
) -> Vec<bool> {
    relations
        .into_iter()
        .filter_map(|kind| relation_counts(kind, creator, &may_redact))
        .collect()
}

/// One page of the relations of a poll, as the walk reads it.
struct Page {
    /// The events of the page.
    chunk: Vec<TimelineEventKind>,
    /// The token of the next page, `None` on the last one.
    next: Option<String>,
}

/// Walks the pages of the relations of a poll and returns whether their ends close the poll.
/// `fetch` gives the page of a token (`None`: the first page). The walk stops at the first end
/// that counts, since the pages after it cannot change the verdict. A poll whose relations go
/// past `MAX_PAGES` pages is not judged.
async fn walk<F, Fut>(
    mut fetch: F,
    creator: &SdkUserId,
    may_redact: impl Fn(&SdkUserId) -> bool,
) -> Result<bool, CheckError>
where
    F: FnMut(Option<String>) -> Fut,
    Fut: Future<Output = Result<Page, CheckError>>,
{
    let mut counts = Vec::new();
    let mut from = None;
    for _ in 0..MAX_PAGES {
        let page = fetch(from.take()).await?;
        let found = page_counts(&page.chunk, creator, &may_redact);
        if found.contains(&true) {
            return Ok(true);
        }
        counts.extend(found);
        match page.next {
            Some(token) => from = Some(token),
            None => return Ok(closes(&counts)),
        }
    }
    Err(CheckError::TooManyPages)
}

/// The page of `from` (`None`: the first) of the relations of `poll`, read from the server.
async fn read_page(
    room: &Room,
    poll: &SdkEventId,
    from: Option<String>,
) -> Result<Page, CheckError> {
    let options = RelationsOptions {
        from,
        include_relations: IncludeRelations::RelationsOfType(RelationType::Reference),
        // The default page is 10: votes are relations too, so a bigger page keeps popular polls
        // under the page cap (a server may still send fewer).
        limit: Some(100u32.into()),
        ..RelationsOptions::default()
    };
    let relations = tokio::time::timeout(READ_TIMEOUT, room.relations(poll.to_owned(), options))
        .await
        .map_err(|_| CheckError::Timeout)?
        .map_err(CheckError::Read)?;
    Ok(Page {
        chunk: relations
            .chunk
            .into_iter()
            .map(|event| event.kind)
            .collect(),
        next: relations.next_batch_token,
    })
}

/// Every relation of `poll` that is a reference, as the server holds them, read page by page.
/// Undecryptable ones are left out.
pub(super) async fn read_all(
    room: &Room,
    poll: &SdkEventId,
) -> Result<Vec<Raw<AnySyncTimelineEvent>>, CheckError> {
    let mut events = Vec::new();
    let mut from = None;
    for _ in 0..MAX_PAGES {
        let page = read_page(room, poll, from.take()).await?;
        events.extend(
            page.chunk
                .iter()
                .filter(|kind| !kind.is_utd())
                .map(|kind| kind.raw().clone()),
        );
        match page.next {
            Some(token) => from = Some(token),
            None => return Ok(events),
        }
    }
    Err(CheckError::TooManyPages)
}

/// Whether the ends of `poll`, sent by `creator`, close it, as the server holds them.
async fn server_verdict(
    room: &Room,
    poll: &SdkEventId,
    creator: &SdkUserId,
) -> Result<bool, CheckError> {
    let levels = room.power_levels_or_default().await;
    walk(
        move |from| read_page(room, poll, from),
        creator,
        |user| levels.user_can_redact_event_of_other(user),
    )
    .await
}

/// Whether the ends of `poll` close it, for a read that may fail: a failed read keeps the SDK's
/// view, so a poll is not refused on a read that did not happen.
pub(super) async fn end_is_valid(room: &Room, poll: &SdkEventId, creator: &SdkUserId) -> bool {
    match server_verdict(room, poll, creator).await {
        Ok(valid) => valid,
        Err(err) => {
            tracing::warn!(error = ?err, "poll ends not read, the SDK view is kept");
            true
        }
    }
}

/// The most restarts one poll may cause through checks dropped unsettled. Past it, the poll keeps
/// the verdict shown and is not checked again, so a check that panics cannot loop the list.
const MAX_DROP_RESTARTS: u32 = 3;

/// The verdicts on the polls of the lists of a registry. A poll is checked once: its verdict
/// is kept, and every snapshot and diff after it reads it.
#[derive(Clone, Debug, Default)]
pub(super) struct PollEnds(Arc<Mutex<Book>>);

/// The verdicts, and the checks dropped unsettled per poll.
#[derive(Debug, Default)]
pub(super) struct Book {
    checks: HashMap<OwnedEventId, Check>,
    /// How many checks of each poll were dropped unsettled.
    dropped: HashMap<OwnedEventId, u32>,
    /// The stable polls and their tallies (see `stable_poll`).
    pub(super) stable: super::stable_poll::Entries,
}

#[derive(Clone, Copy, Debug)]
enum Check {
    /// The check is running. `previous` is the verdict shown before it, `None` when none was.
    Running { previous: Option<bool> },
    /// The check is done: whether the ends of the poll count.
    Done(bool),
}

impl PollEnds {
    pub(super) fn book(&self) -> MutexGuard<'_, Book> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the ends of `poll` count, as last checked. While a check runs, the verdict
    /// shown before it. `None` when there is none.
    pub(super) fn verdict(&self, poll: &SdkEventId) -> Option<bool> {
        match self.book().checks.get(poll) {
            Some(Check::Running { previous }) => *previous,
            Some(Check::Done(valid)) => Some(*valid),
            None => None,
        }
    }

    /// Takes `poll` for a check, and returns the verdict shown before it (`None`: none yet).
    /// A poll is taken when it has no verdict, or when its verdict refuses the end and
    /// `recheck` is set. A taken poll is not taken again until its claim is settled or released.
    fn claim(&self, poll: &SdkEventId, recheck: bool) -> Option<Option<bool>> {
        let mut book = self.book();
        let previous = match book.checks.get(poll) {
            None => None,
            Some(Check::Done(false)) if recheck => Some(false),
            Some(Check::Done(_) | Check::Running { .. }) => return None,
        };
        book.checks
            .insert(poll.to_owned(), Check::Running { previous });
        Some(previous)
    }

    /// Keeps `valid` as the verdict on `poll`.
    pub(super) fn store(&self, poll: &SdkEventId, valid: bool) {
        self.book()
            .checks
            .insert(poll.to_owned(), Check::Done(valid));
    }

    /// Gives back the claim on `poll` without a new verdict. The verdict shown before it stays;
    /// with none, the poll has no verdict and the next snapshot or diff checks it again.
    fn release(&self, poll: &SdkEventId, previous: Option<bool>) {
        give_back(&mut self.book(), poll, previous);
    }

    /// Records a check of `poll` dropped unsettled and returns whether the list should restart.
    /// The claim is given back and the list restarts, up to `MAX_DROP_RESTARTS` times. After
    /// that the poll keeps the verdict shown, as an unreadable end does, and is not checked again.
    fn dropped(&self, poll: &SdkEventId, previous: Option<bool>) -> bool {
        let mut book = self.book();
        let drops = {
            let count = book.dropped.entry(poll.to_owned()).or_insert(0);
            *count += 1;
            *count
        };
        if drops > MAX_DROP_RESTARTS {
            book.checks
                .insert(poll.to_owned(), Check::Done(previous.unwrap_or(true)));
            return false;
        }
        give_back(&mut book, poll, previous);
        true
    }
}

/// Puts back the verdict shown before a check of `poll`, or none when there was none.
fn give_back(book: &mut Book, poll: &SdkEventId, previous: Option<bool>) {
    match previous {
        Some(valid) => {
            book.checks.insert(poll.to_owned(), Check::Done(valid));
        }
        None => {
            book.checks.remove(poll);
        }
    }
}

/// A check of one poll, taken by `PollEnds::claim`. Settled with a verdict, it keeps the
/// verdict. Dropped unsettled (the task was aborted or panicked), it gives the claim back and asks
/// the list to scan again, so the poll is checked by the producer that replaces the aborted one;
/// `PollEnds::dropped` bounds how often.
struct Claim {
    ends: PollEnds,
    poll: OwnedEventId,
    previous: Option<bool>,
    settled: bool,
    /// Asks the list of the check to scan its polls again.
    restart: Box<dyn Fn() + Send>,
}

impl Claim {
    /// Keeps `valid` as the verdict. A verdict that changes the poll as the list shows it
    /// restarts the list.
    fn settle(mut self, valid: bool) {
        self.settled = true;
        self.ends.store(&self.poll, valid);
        if self.previous.unwrap_or(true) != valid {
            (self.restart)();
        }
    }

    /// Gives the claim back after a failed read. The list is not restarted: the read would
    /// fail again.
    fn fail(mut self) {
        self.settled = true;
        self.ends.release(&self.poll, self.previous);
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        if !self.settled && self.ends.dropped(&self.poll, self.previous) {
            (self.restart)();
        }
    }
}

/// The checks running for the lists of a producer. They belong to the producer: dropping the
/// set aborts them, and their claims are given back.
pub(super) type CheckTasks = Arc<Mutex<JoinSet<()>>>;

/// The checks of the polls one list shows. A poll whose SDK view says it ended is checked
/// once; a refused end restarts the list, so the next snapshot shows the poll open.
#[derive(Clone)]
pub(super) struct EndChecks {
    reg: Registry,
    key: ListKey,
    room: Room,
    ends: PollEnds,
    tasks: CheckTasks,
}

impl EndChecks {
    /// The checks of the list `key`, whose timeline is in `room`, run as `tasks`.
    pub(super) fn new(reg: &Registry, key: &ListKey, room: Room, tasks: &CheckTasks) -> Self {
        Self {
            reg: reg.clone(),
            key: key.clone(),
            room,
            ends: reg.ends(),
            tasks: tasks.clone(),
        }
    }

    /// The verdicts of the registry.
    pub(super) fn ends(&self) -> &PollEnds {
        &self.ends
    }

    /// The room of the list.
    pub(super) fn room(&self) -> &Room {
        &self.room
    }

    /// Asks the list to open its timeline again.
    pub(super) fn restart(&self) {
        self.reg.restart(&self.key);
    }

    /// Runs `task` as one of the checks of the list.
    pub(super) fn spawn(&self, task: impl Future<Output = ()> + Send + 'static) {
        let mut tasks = self.tasks.lock().unwrap_or_else(PoisonError::into_inner);
        tasks.spawn(task);
    }

    /// Starts the check of each poll in `items` that its SDK view says ended and that has no
    /// verdict. With `recheck`, a poll whose verdict refuses the end is checked again too.
    pub(super) fn scan<'a>(&self, items: impl IntoIterator<Item = &'a SdkItem>, recheck: bool) {
        let mut tasks = self.tasks.lock().unwrap_or_else(PoisonError::into_inner);
        // Finished checks are reaped, so the set holds the running ones only.
        while tasks.try_join_next().is_some() {}
        for item in items {
            let Some(event) = item.as_event() else {
                continue;
            };
            self.track_stable(event, &mut tasks);
            let Some(poll) = event.event_id() else {
                continue;
            };
            let Some(state) = event.content().as_poll() else {
                continue;
            };
            if state.results().end_time.is_none() {
                continue;
            }
            let Some(previous) = self.ends.claim(poll, recheck) else {
                continue;
            };
            let reg = self.reg.clone();
            let key = self.key.clone();
            let claim = Claim {
                ends: self.ends.clone(),
                poll: poll.to_owned(),
                previous,
                settled: false,
                restart: Box::new(move || reg.restart(&key)),
            };
            tasks.spawn(check(self.room.clone(), event.sender().to_owned(), claim));
        }
    }

    /// Starts the checks of the polls a diff brings in. A set item may be a poll whose refused
    /// end changed, so it is checked again.
    pub(super) fn scan_diff(&self, diff: &VectorDiff<Arc<SdkItem>>) {
        match diff {
            VectorDiff::Append { values } | VectorDiff::Reset { values } => {
                self.scan(values.iter().map(|item| item.as_ref()), false);
            }
            VectorDiff::PushFront { value }
            | VectorDiff::PushBack { value }
            | VectorDiff::Insert { value, .. } => {
                self.scan(std::iter::once(value.as_ref()), false);
            }
            VectorDiff::Set { value, .. } => self.scan(std::iter::once(value.as_ref()), true),
            _ => {}
        }
    }
}

/// Reads the ends of the poll of `claim` and keeps the verdict.
async fn check(room: Room, creator: OwnedUserId, claim: Claim) {
    let outcome = server_verdict(&room, &claim.poll, &creator).await;
    conclude(claim, outcome);
}

/// Keeps the verdict of a finished read, or gives the claim back when the read failed. A poll
/// past `MAX_PAGES` is not judged: it keeps the verdict shown, so it is not checked again.
fn conclude(claim: Claim, outcome: Result<bool, CheckError>) {
    match outcome {
        Ok(valid) => claim.settle(valid),
        Err(CheckError::TooManyPages) => {
            tracing::warn!("poll ends not judged, the verdict shown is kept");
            let shown = claim.previous.unwrap_or(true);
            claim.settle(shown);
        }
        Err(err) => {
            tracing::warn!(error = ?err, "poll ends not read, no verdict is kept");
            claim.fail();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use matrix_sdk::deserialized_responses::{
        TimelineEvent, UnableToDecryptInfo, UnableToDecryptReason,
    };
    use matrix_sdk::ruma::{event_id, user_id};
    use serde_json::{Value, json};

    use super::*;

    const POLL: &str = "$poll:localhost";

    /// A plaintext relation of the poll, as the server returns it.
    fn plain(value: Value) -> TimelineEventKind {
        let raw: Raw<AnySyncTimelineEvent> = serde_json::from_value(value).expect("raw event");
        TimelineEvent::from_plaintext(raw).kind
    }

    /// An undecryptable relation, as the SDK returns an encrypted one it cannot read.
    fn undecryptable(value: Value) -> TimelineEventKind {
        TimelineEventKind::UnableToDecrypt {
            event: serde_json::from_value(value).expect("raw event"),
            utd_info: UnableToDecryptInfo {
                session_id: None,
                reason: UnableToDecryptReason::Unknown,
            },
        }
    }

    fn end_by(sender: &str) -> Value {
        json!({
            "type": "org.matrix.msc3381.poll.end",
            "event_id": "$end:localhost",
            "sender": sender,
            "origin_server_ts": 1,
            "content": {
                "org.matrix.msc1767.text": "Poll ended",
                "org.matrix.msc3381.poll.end": {},
                "m.relates_to": { "rel_type": "m.reference", "event_id": POLL }
            }
        })
    }

    fn message_by(sender: &str) -> Value {
        json!({
            "type": "m.room.message",
            "event_id": "$message:localhost",
            "sender": sender,
            "origin_server_ts": 1,
            "content": { "msgtype": "m.text", "body": "hi" }
        })
    }

    fn encrypted_end() -> Value {
        json!({
            "type": "m.room.encrypted",
            "event_id": "$end:localhost",
            "sender": "@alice:localhost",
            "origin_server_ts": 1,
            "content": {
                "algorithm": "m.megolm.v1.aes-sha2",
                "ciphertext": "AAAA",
                "sender_key": "abc",
                "session_id": "session",
                "device_id": "DEVICE"
            }
        })
    }

    fn page(chunk: Vec<TimelineEventKind>, next: Option<&str>) -> Page {
        Page {
            chunk,
            next: next.map(str::to_owned),
        }
    }

    /// A claim on `poll` taken from `ends` with `previous`, and the count of its restarts.
    fn counted_claim(
        ends: &PollEnds,
        poll: &SdkEventId,
        previous: Option<bool>,
    ) -> (Claim, Arc<AtomicUsize>) {
        let restarts = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&restarts);
        let claim = Claim {
            ends: ends.clone(),
            poll: poll.to_owned(),
            previous,
            settled: false,
            restart: Box::new(move || {
                counter.fetch_add(1, Ordering::SeqCst);
            }),
        };
        (claim, restarts)
    }

    #[test]
    fn poll_keeps_sdk_view_when_no_end_is_known() {
        assert!(closes(&[]));
    }

    #[test]
    fn poll_is_open_when_every_end_is_refused() {
        assert!(!closes(&[false, false]));
    }

    #[test]
    fn poll_is_closed_when_one_end_counts() {
        assert!(closes(&[false, true]));
    }

    #[test]
    fn end_counts_for_the_creator_only_without_redaction_rights() {
        let creator = user_id!("@alice:localhost");
        let stranger = user_id!("@bob:localhost");
        assert!(end_counts(creator, creator, false));
        assert!(!end_counts(stranger, creator, false));
        assert!(end_counts(stranger, creator, true));
    }

    #[test]
    fn creator_end_closes_the_poll_and_a_stranger_end_does_not() {
        let creator = user_id!("@alice:localhost");
        let by_creator = plain(end_by("@alice:localhost"));
        let by_stranger = plain(end_by("@bob:localhost"));
        assert!(closes(&page_counts([&by_creator], creator, |_| false)));
        assert!(!closes(&page_counts([&by_stranger], creator, |_| false)));
    }

    #[test]
    fn undecryptable_end_does_not_close_the_poll() {
        let creator = user_id!("@alice:localhost");
        let encrypted = undecryptable(encrypted_end());
        assert!(!closes(&page_counts([&encrypted], creator, |_| true)));
    }

    #[test]
    fn relations_that_are_not_ends_are_ignored() {
        let creator = user_id!("@alice:localhost");
        let message = plain(message_by("@bob:localhost"));
        assert!(closes(&page_counts([&message], creator, |_| false)));
    }

    #[tokio::test]
    async fn walk_stops_at_first_counting_end() {
        let creator = user_id!("@alice:localhost");
        let mut pages = vec![
            page(vec![plain(end_by("@bob:localhost"))], Some("2")),
            page(vec![plain(end_by("@alice:localhost"))], Some("3")),
            page(vec![plain(end_by("@alice:localhost"))], None),
        ];
        let calls = Cell::new(0);
        let closed = walk(
            |_from| {
                calls.set(calls.get() + 1);
                let next = pages.remove(0);
                async move { Ok(next) }
            },
            creator,
            |_| false,
        )
        .await;
        assert!(matches!(closed, Ok(true)));
        // The refused end on page 1 is passed; page 2 counts, so page 3 is not read.
        assert_eq!(calls.get(), 2);
    }

    #[tokio::test]
    async fn walk_threads_the_next_token_through_the_pages() {
        let creator = user_id!("@alice:localhost");
        let requested = RefCell::new(Vec::new());
        let closed = walk(
            |from| {
                let next = match from.as_deref() {
                    None => page(vec![plain(end_by("@bob:localhost"))], Some("2")),
                    Some("2") => page(vec![plain(end_by("@bob:localhost"))], Some("3")),
                    Some("3") => page(vec![plain(end_by("@bob:localhost"))], None),
                    Some(other) => unreachable!("token {other} was not handed out"),
                };
                requested.borrow_mut().push(from);
                async move { Ok(next) }
            },
            creator,
            |_| false,
        )
        .await;
        // Every end is refused, so the walk reads to the last page and keeps the refusal.
        assert!(matches!(closed, Ok(false)));
        assert_eq!(
            *requested.borrow(),
            vec![None, Some("2".to_owned()), Some("3".to_owned())]
        );
    }

    #[tokio::test]
    async fn walk_returns_a_read_error_at_once() {
        let creator = user_id!("@alice:localhost");
        let calls = Cell::new(0);
        let result = walk(
            |from| {
                calls.set(calls.get() + 1);
                let next = if from.is_none() {
                    Ok(page(vec![plain(end_by("@bob:localhost"))], Some("2")))
                } else {
                    Err(CheckError::Timeout)
                };
                async move { next }
            },
            creator,
            |_| false,
        )
        .await;
        assert!(matches!(result, Err(CheckError::Timeout)));
        assert_eq!(calls.get(), 2);
    }

    #[tokio::test]
    async fn walk_gives_up_past_max_pages() {
        let creator = user_id!("@alice:localhost");
        let calls = Cell::new(0);
        let result = walk(
            |_from| {
                calls.set(calls.get() + 1);
                async {
                    Ok(page(
                        vec![plain(message_by("@bob:localhost"))],
                        Some("next"),
                    ))
                }
            },
            creator,
            |_| false,
        )
        .await;
        assert!(matches!(result, Err(CheckError::TooManyPages)));
        assert_eq!(calls.get(), MAX_PAGES);
    }

    #[test]
    fn a_check_is_taken_once_until_released() {
        let ends = PollEnds::default();
        let poll = event_id!("$poll:localhost");
        assert_eq!(ends.claim(poll, false), Some(None));
        assert_eq!(ends.claim(poll, false), None);
        ends.release(poll, None);
        assert_eq!(ends.verdict(poll), None);
        assert_eq!(ends.claim(poll, false), Some(None));
    }

    #[test]
    fn a_refused_poll_is_rechecked_only_when_set_again() {
        let ends = PollEnds::default();
        let poll = event_id!("$poll:localhost");
        ends.store(poll, false);
        assert_eq!(ends.claim(poll, false), None);
        assert_eq!(ends.claim(poll, true), Some(Some(false)));
        // While the recheck runs, the verdict shown stays.
        assert_eq!(ends.verdict(poll), Some(false));
        assert_eq!(ends.claim(poll, true), None);
    }

    #[test]
    fn a_settled_recheck_that_still_refuses_changes_nothing() {
        let ends = PollEnds::default();
        let poll = event_id!("$poll:localhost");
        ends.store(poll, false);
        let (claim, restarts) = counted_claim(&ends, poll, Some(false));
        claim.settle(false);
        assert_eq!(restarts.load(Ordering::SeqCst), 0);
        assert_eq!(ends.verdict(poll), Some(false));
    }

    #[test]
    fn a_settled_check_that_closes_the_shown_poll_changes_it() {
        let ends = PollEnds::default();
        let poll = event_id!("$poll:localhost");
        let (claim, restarts) = counted_claim(&ends, poll, None);
        claim.settle(false);
        assert_eq!(restarts.load(Ordering::SeqCst), 1);
        assert_eq!(ends.verdict(poll), Some(false));
    }

    #[test]
    fn a_released_recheck_keeps_the_verdict_shown() {
        let ends = PollEnds::default();
        let poll = event_id!("$poll:localhost");
        ends.store(poll, false);
        assert_eq!(ends.claim(poll, true), Some(Some(false)));
        ends.release(poll, Some(false));
        assert_eq!(ends.verdict(poll), Some(false));
        assert_eq!(ends.claim(poll, true), Some(Some(false)));
    }

    #[test]
    fn a_dropped_claim_is_given_back() {
        let ends = PollEnds::default();
        let poll = event_id!("$poll:localhost");
        let previous = ends.claim(poll, false).expect("taken");
        let (claim, _restarts) = counted_claim(&ends, poll, previous);
        drop(claim);
        assert_eq!(ends.verdict(poll), None);
        assert_eq!(ends.claim(poll, false), Some(None));
    }

    #[test]
    fn dropped_unsettled_claim_requests_restart() {
        let ends = PollEnds::default();
        let poll = event_id!("$poll:localhost");
        let previous = ends.claim(poll, false).expect("taken");
        let (claim, restarts) = counted_claim(&ends, poll, previous);
        drop(claim);
        assert_eq!(restarts.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn too_many_pages_keeps_the_shown_verdict_and_is_not_retried() {
        let ends = PollEnds::default();
        let poll = event_id!("$poll:localhost");
        let previous = ends.claim(poll, false).expect("taken");
        let (claim, restarts) = counted_claim(&ends, poll, previous);
        conclude(claim, Err(CheckError::TooManyPages));
        assert_eq!(restarts.load(Ordering::SeqCst), 0);
        assert_eq!(ends.verdict(poll), Some(true));
        assert_eq!(ends.claim(poll, false), None);
        assert_eq!(ends.claim(poll, true), None);
    }

    #[test]
    fn repeated_drops_stop_restarting_the_list() {
        let ends = PollEnds::default();
        let poll = event_id!("$poll:localhost");
        let mut restarts = 0;
        // Four checks dropped unsettled, as a check that panics on every run would.
        for _ in 0..4 {
            let previous = ends.claim(poll, false).expect("taken");
            let (claim, counter) = counted_claim(&ends, poll, previous);
            drop(claim);
            restarts += counter.load(Ordering::SeqCst);
        }
        // Three drops restart the list; the fourth keeps the SDK view and is not claimed again.
        assert_eq!(restarts, 3);
        assert_eq!(ends.verdict(poll), Some(true));
        assert_eq!(ends.claim(poll, false), None);
    }

    #[test]
    fn repeated_drops_keep_a_refused_verdict_shown() {
        let ends = PollEnds::default();
        let poll = event_id!("$poll:localhost");
        ends.store(poll, false);
        for _ in 0..=MAX_DROP_RESTARTS {
            let previous = ends.claim(poll, true).expect("taken");
            let (claim, _restarts) = counted_claim(&ends, poll, previous);
            drop(claim);
        }
        assert_eq!(ends.verdict(poll), Some(false));
        // A scan of a snapshot does not recheck a refused poll.
        assert_eq!(ends.claim(poll, false), None);
    }

    #[test]
    fn read_error_does_not_restart() {
        let ends = PollEnds::default();
        let poll = event_id!("$poll:localhost");
        let previous = ends.claim(poll, false).expect("taken");
        let (claim, restarts) = counted_claim(&ends, poll, previous);
        conclude(claim, Err(CheckError::Timeout));
        assert_eq!(restarts.load(Ordering::SeqCst), 0);
        // The claim is given back, so the poll is checked again by the next scan.
        assert_eq!(ends.claim(poll, false), Some(None));
    }
}
