//! Whether the end of a poll counts. Only the sender of the poll, and a user who may redact
//! others' events in the room, can end it. The SDK takes the ends at face value, so the ends
//! the server holds are read here, and a list whose poll an end refused is restarted to show
//! the poll open.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use eyeball_im::VectorDiff;
use matrix_sdk::Room;
use matrix_sdk::deserialized_responses::{TimelineEvent, TimelineEventKind};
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

/// Why the ends of a poll could not be read.
#[derive(Debug, thiserror::Error)]
pub(super) enum CheckError {
    #[error("the relations of the poll are not read")]
    Read(#[source] matrix_sdk::Error),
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

/// Whether the ends among `relations`, for a poll sent by `creator`, close the poll.
fn verdict<'a>(
    relations: impl IntoIterator<Item = &'a TimelineEventKind>,
    creator: &SdkUserId,
    may_redact: impl Fn(&SdkUserId) -> bool,
) -> bool {
    let counts: Vec<bool> = relations
        .into_iter()
        .filter_map(|kind| relation_counts(kind, creator, &may_redact))
        .collect();
    closes(&counts)
}

/// Every relation of `poll` the server holds, page by page, newest first. Pages follow
/// `next_batch`, as the SDK's own relations walk does.
async fn read_relations(room: &Room, poll: &SdkEventId) -> Result<Vec<TimelineEvent>, CheckError> {
    let mut relations = Vec::new();
    let mut from = None;
    for _ in 0..MAX_PAGES {
        let options = RelationsOptions {
            from: from.take(),
            include_relations: IncludeRelations::RelationsOfType(RelationType::Reference),
            ..RelationsOptions::default()
        };
        let page = room
            .relations(poll.to_owned(), options)
            .await
            .map_err(CheckError::Read)?;
        relations.extend(page.chunk);
        match page.next_batch_token {
            Some(token) => from = Some(token),
            None => return Ok(relations),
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
    let relations = read_relations(room, poll).await?;
    let levels = room.power_levels_or_default().await;
    Ok(verdict(
        relations.iter().map(|event| &event.kind),
        creator,
        |user| levels.user_can_redact_event_of_other(user),
    ))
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

/// The verdicts on the polls of the lists of a registry. A poll is checked once: its verdict
/// is kept, and every snapshot and diff after it reads it.
#[derive(Clone, Debug, Default)]
pub(super) struct PollEnds(Arc<Mutex<HashMap<OwnedEventId, Check>>>);

#[derive(Clone, Copy, Debug)]
enum Check {
    /// The check is running. `previous` is the verdict shown before it, `None` when none was.
    Running { previous: Option<bool> },
    /// The check is done: whether the ends of the poll count.
    Done(bool),
}

impl PollEnds {
    fn book(&self) -> MutexGuard<'_, HashMap<OwnedEventId, Check>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the ends of `poll` count, as last checked. While a check runs, the verdict
    /// shown before it. `None` when there is none.
    pub(super) fn verdict(&self, poll: &SdkEventId) -> Option<bool> {
        match self.book().get(poll) {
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
        let previous = match book.get(poll) {
            None => None,
            Some(Check::Done(false)) if recheck => Some(false),
            Some(Check::Done(_) | Check::Running { .. }) => return None,
        };
        book.insert(poll.to_owned(), Check::Running { previous });
        Some(previous)
    }

    /// Keeps `valid` as the verdict on `poll`.
    pub(super) fn store(&self, poll: &SdkEventId, valid: bool) {
        self.book().insert(poll.to_owned(), Check::Done(valid));
    }

    /// Gives back the claim on `poll` without a new verdict. The verdict shown before it stays;
    /// with none, the poll has no verdict and the next snapshot or diff checks it again.
    fn release(&self, poll: &SdkEventId, previous: Option<bool>) {
        let mut book = self.book();
        match previous {
            Some(valid) => {
                book.insert(poll.to_owned(), Check::Done(valid));
            }
            None => {
                book.remove(poll);
            }
        }
    }
}

/// A check of one poll, taken by `PollEnds::claim`. Settled with a verdict, it keeps the
/// verdict. Dropped unsettled (the read failed, or the task was aborted), it gives the claim back.
struct Claim {
    ends: PollEnds,
    poll: OwnedEventId,
    previous: Option<bool>,
    settled: bool,
}

impl Claim {
    /// Keeps `valid` as the verdict. Returns whether the poll as the list shows it changes.
    fn settle(mut self, valid: bool) -> bool {
        self.settled = true;
        self.ends.store(&self.poll, valid);
        self.previous.unwrap_or(true) != valid
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        if !self.settled {
            self.ends.release(&self.poll, self.previous);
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
            let claim = Claim {
                ends: self.ends.clone(),
                poll: poll.to_owned(),
                previous,
                settled: false,
            };
            tasks.spawn(check(
                self.reg.clone(),
                self.key.clone(),
                self.room.clone(),
                event.sender().to_owned(),
                claim,
            ));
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

/// Reads the ends of the poll of `claim` and keeps the verdict. A verdict that changes the
/// poll as the list shows it restarts the list. A failed read gives the claim back.
async fn check(reg: Registry, key: ListKey, room: Room, creator: OwnedUserId, claim: Claim) {
    match server_verdict(&room, &claim.poll, &creator).await {
        Ok(valid) => {
            if claim.settle(valid) {
                reg.restart(&key);
            }
        }
        Err(err) => tracing::warn!(error = ?err, "poll ends not read, no verdict is kept"),
    }
}

#[cfg(test)]
mod tests {
    use matrix_sdk::deserialized_responses::{UnableToDecryptInfo, UnableToDecryptReason};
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
        assert!(verdict([&by_creator], creator, |_| false));
        assert!(!verdict([&by_stranger], creator, |_| false));
    }

    #[test]
    fn undecryptable_end_does_not_close_the_poll() {
        let creator = user_id!("@alice:localhost");
        let encrypted = undecryptable(encrypted_end());
        assert!(!verdict([&encrypted], creator, |_| true));
    }

    #[test]
    fn relations_that_are_not_ends_are_ignored() {
        let creator = user_id!("@alice:localhost");
        let message = plain(json!({
            "type": "m.room.message",
            "event_id": "$message:localhost",
            "sender": "@bob:localhost",
            "origin_server_ts": 1,
            "content": { "msgtype": "m.text", "body": "hi" }
        }));
        assert!(verdict([&message], creator, |_| false));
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
        let claim = Claim {
            ends: ends.clone(),
            poll: poll.to_owned(),
            previous: Some(false),
            settled: false,
        };
        assert!(!claim.settle(false));
        assert_eq!(ends.verdict(poll), Some(false));
    }

    #[test]
    fn a_settled_check_that_closes_the_shown_poll_changes_it() {
        let ends = PollEnds::default();
        let poll = event_id!("$poll:localhost");
        let claim = Claim {
            ends: ends.clone(),
            poll: poll.to_owned(),
            previous: None,
            settled: false,
        };
        assert!(claim.settle(false));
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
        drop(Claim {
            ends: ends.clone(),
            poll: poll.to_owned(),
            previous,
            settled: false,
        });
        assert_eq!(ends.verdict(poll), None);
        assert_eq!(ends.claim(poll, false), Some(None));
    }
}
