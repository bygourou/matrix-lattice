//! Stable polls (`m.poll.start`, `m.poll.response`, `m.poll.end`, MSC3381 as merged).
//!
//! matrix-sdk-ui 0.19.1 only knows the unstable types (`event_handler.rs`
//! `TimelineAction::from_content` has arms for `UnstablePollStart/Response/End` only, and
//! `default_event_filter` in `controller/mod.rs` keeps only `UnstablePollStart::New`). A stable
//! start is thus dropped by the default filter, and a stable response or end never reaches a poll
//! state. The workaround: our event filter lets the stable start through (the SDK shows it as an
//! `Other` item with its raw event), the view of the poll is built here from that raw start, and
//! the votes and the end are read from the server's relations of the poll (as the poll end checks
//! do) and read again when a stable response or end arrives. The tally is ruma's
//! `compile_poll_results`. A stable poll can be shown and counted; voting, ending and editing one
//! still go through the SDK poll state, so they refuse it.

use std::collections::HashMap;

use matrix_sdk::Room;
use matrix_sdk::event_handler::EventHandlerDropGuard;
use matrix_sdk::ruma::events::poll::start::{PollContentBlock, PollKind as SdkPollKind};
use matrix_sdk::ruma::events::poll::{PollResponseData, compile_poll_results};
use matrix_sdk::ruma::events::poll::{
    end::OriginalSyncPollEndEvent, response::OriginalSyncPollResponseEvent,
};
use matrix_sdk::ruma::events::room::message::Relation;
use matrix_sdk::ruma::events::{
    AnySyncMessageLikeEvent, AnySyncTimelineEvent, SyncMessageLikeEvent,
};
use matrix_sdk::ruma::{
    EventId as SdkEventId, MilliSecondsSinceUnixEpoch, OwnedEventId, OwnedUserId,
    UserId as SdkUserId,
};
use matrix_sdk_ui::timeline::{EventTimelineItem, MsgLikeKind, TimelineItemContent};
use tokio::task::JoinSet;

use crate::api::timeline::{Poll, PollAnswer, PollKind, TimelineContent};

use super::poll::text_of;
use super::poll_end::{self, CheckError, EndChecks, PollEnds};

/// The type of a stable poll start.
const START_TYPE: &str = "m.poll.start";

/// Whether `event` is a new stable poll start, which the SDK would drop: not an edit of one
/// (edits are not applied, so they stay hidden) and not redacted.
pub(super) fn is_new_start(event: &AnySyncTimelineEvent) -> bool {
    matches!(
        event,
        AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::PollStart(
            SyncMessageLikeEvent::Original(start)
        )) if !matches!(start.content.relates_to, Some(Relation::Replacement(_)))
    )
}

/// A stable poll an item holds: its id, its sender and its content.
struct Start {
    id: OwnedEventId,
    creator: OwnedUserId,
    poll: PollContentBlock,
}

/// The stable poll start `event` is, once the filter let it through as an `Other` item.
fn start_of(event: &EventTimelineItem) -> Option<Start> {
    let TimelineItemContent::MsgLike(msg) = event.content() else {
        return None;
    };
    let MsgLikeKind::Other(other) = &msg.kind else {
        return None;
    };
    if other.event_type().to_string() != START_TYPE {
        return None;
    }
    let id = event.event_id()?.to_owned();
    let AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::PollStart(
        SyncMessageLikeEvent::Original(start),
    )) = event.original_json()?.deserialize().ok()?
    else {
        return None;
    };
    Some(Start {
        id,
        creator: start.sender,
        poll: start.content.poll,
    })
}

/// What the server holds for a stable poll: who chose what, and whether a counting end closed it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Tally {
    /// The voters of each answer id.
    votes: HashMap<String, Vec<OwnedUserId>>,
    /// Whether an end that counts closed the poll.
    ended: bool,
}

/// One response of a poll, as read from its relations.
pub(super) struct Response {
    pub sender: OwnedUserId,
    pub ts: MilliSecondsSinceUnixEpoch,
    pub selections: Vec<String>,
}

/// One end of a poll, as read from its relations.
pub(super) struct End {
    pub sender: OwnedUserId,
    pub ts: MilliSecondsSinceUnixEpoch,
}

/// The tally of `poll`, sent by `creator`, from its responses and ends. An end counts as in
/// `poll_end::end_counts`; the first one that counts closes the poll, and a response after it is
/// ignored. Several responses of a user, and invalid ones, are handled by ruma.
pub(super) fn fold(
    poll: &PollContentBlock,
    creator: &SdkUserId,
    responses: &[Response],
    ends: &[End],
    may_redact: impl Fn(&SdkUserId) -> bool,
) -> Tally {
    let closed_at = ends
        .iter()
        .filter(|end| poll_end::end_counts(&end.sender, creator, may_redact(&end.sender)))
        .map(|end| end.ts)
        .min();
    let counted = compile_poll_results(
        poll,
        responses.iter().map(|response| PollResponseData {
            sender: &response.sender,
            origin_server_ts: response.ts,
            selections: &response.selections,
        }),
        closed_at,
    );
    Tally {
        votes: counted
            .into_iter()
            .map(|(id, users)| {
                (
                    id.to_owned(),
                    users.into_iter().map(ToOwned::to_owned).collect(),
                )
            })
            .collect(),
        ended: closed_at.is_some(),
    }
}

/// The view of the stable poll `poll`. `tally` is `None` until the relations are read: the poll
/// shows open with no votes. `own_user` (when known) marks the answers they picked.
pub(super) fn to_vm(
    poll: &PollContentBlock,
    tally: Option<&Tally>,
    own_user: Option<&SdkUserId>,
) -> Poll {
    let empty = Tally::default();
    let tally = tally.unwrap_or(&empty);
    let voters = |id: &str| tally.votes.get(id).map_or(&[][..], Vec::as_slice);
    let answers: Vec<PollAnswer> = poll
        .answers
        .iter()
        .map(|answer| PollAnswer {
            id: answer.id.clone(),
            text: text_of(&answer.text),
            votes: u64::try_from(voters(&answer.id).len()).unwrap_or(u64::MAX),
        })
        .collect();
    let total_votes = tally
        .votes
        .values()
        .flatten()
        .collect::<std::collections::HashSet<_>>()
        .len();
    let own_votes = own_user.map_or_else(Vec::new, |me| {
        poll.answers
            .iter()
            .filter(|answer| voters(&answer.id).iter().any(|voter| voter == me))
            .map(|answer| answer.id.clone())
            .collect()
    });
    Poll {
        question: text_of(&poll.question.text),
        // A custom kind, which this client does not know, hides its votes like undisclosed.
        kind: if matches!(poll.kind, SdkPollKind::Disclosed) {
            PollKind::Disclosed
        } else {
            PollKind::Undisclosed
        },
        max_selections: u64::from(poll.max_selections),
        answers,
        total_votes: u64::try_from(total_votes).unwrap_or(u64::MAX),
        own_votes,
        ended: tally.ended,
        edited: false,
    }
}

/// The timeline content of `event` when it is a stable poll, with the tally the lists hold.
pub(super) fn line(
    event: &EventTimelineItem,
    own_user: &SdkUserId,
    ends: &PollEnds,
) -> Option<TimelineContent> {
    let start = start_of(event)?;
    let tally = ends.stable_tally(&start.id);
    Some(TimelineContent::Poll(to_vm(
        &start.poll,
        tally.as_ref(),
        Some(own_user),
    )))
}

/// The state of one stable poll in `PollEnds`.
#[derive(Debug)]
pub(super) struct Entry {
    creator: OwnedUserId,
    poll: PollContentBlock,
    tally: Option<Tally>,
    reading: Reading,
}

/// Whether the relations of a poll are being read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reading {
    No,
    /// A read runs. `again` is set when an event came in meanwhile: the read is repeated.
    Yes {
        again: bool,
    },
}

/// The stable polls of the lists of a registry.
pub(super) type Entries = HashMap<OwnedEventId, Entry>;

impl PollEnds {
    /// The tally of the stable poll `poll`, as last read.
    pub(super) fn stable_tally(&self, poll: &SdkEventId) -> Option<Tally> {
        self.book().stable.get(poll)?.tally.clone()
    }

    /// Takes the stable poll `start` for a read when no tally nor read exists for it.
    fn stable_track(&self, start: Start) -> Option<ReadClaim> {
        let mut book = self.book();
        if book.stable.contains_key(&start.id) {
            return None;
        }
        book.stable.insert(
            start.id.clone(),
            Entry {
                creator: start.creator,
                poll: start.poll,
                tally: None,
                reading: Reading::Yes { again: false },
            },
        );
        Some(ReadClaim {
            ends: self.clone(),
            poll: start.id,
        })
    }

    /// An event of the stable poll `poll` came in: takes it for a read, or asks the read that runs
    /// to repeat. `None` when the poll is not one of the registry or a read is running.
    fn stable_touch(&self, poll: &SdkEventId) -> Option<ReadClaim> {
        let mut book = self.book();
        let entry = book.stable.get_mut(poll)?;
        match entry.reading {
            Reading::Yes { .. } => {
                entry.reading = Reading::Yes { again: true };
                None
            }
            Reading::No => {
                entry.reading = Reading::Yes { again: false };
                Some(ReadClaim {
                    ends: self.clone(),
                    poll: poll.to_owned(),
                })
            }
        }
    }

    /// What a read of `poll` needs: the creator and the content.
    fn stable_subject(&self, poll: &SdkEventId) -> Option<(OwnedUserId, PollContentBlock)> {
        let book = self.book();
        let entry = book.stable.get(poll)?;
        Some((entry.creator.clone(), entry.poll.clone()))
    }

    /// Keeps the `tally` just read. Returns whether the read must be repeated, and whether the
    /// tally changes what the lists show.
    fn stable_store(&self, poll: &SdkEventId, tally: Tally) -> (bool, bool) {
        let mut book = self.book();
        let Some(entry) = book.stable.get_mut(poll) else {
            return (false, false);
        };
        let again = matches!(entry.reading, Reading::Yes { again: true });
        entry.reading = if again {
            Reading::Yes { again: false }
        } else {
            Reading::No
        };
        let shown = entry.tally.clone().unwrap_or_default();
        let changed = shown != tally;
        entry.tally = Some(tally);
        (again, changed)
    }

    /// Gives back a read that did not finish. A poll with no tally is forgotten, so the next scan
    /// reads it again.
    fn stable_release(&self, poll: &SdkEventId) {
        let mut book = self.book();
        let forget = match book.stable.get_mut(poll) {
            Some(entry) => {
                entry.reading = Reading::No;
                entry.tally.is_none()
            }
            None => false,
        };
        if forget {
            book.stable.remove(poll);
        }
    }
}

/// A stable poll taken for a read. Dropped before the read settled (aborted, failed), it gives
/// the poll back.
struct ReadClaim {
    ends: PollEnds,
    poll: OwnedEventId,
}

impl Drop for ReadClaim {
    fn drop(&mut self) {
        // After a finished read the poll is idle already, and this changes nothing.
        let idle = self
            .ends
            .book()
            .stable
            .get(&self.poll)
            .is_some_and(|entry| entry.reading == Reading::No);
        if !idle {
            self.ends.stable_release(&self.poll);
        }
    }
}

/// The responses and the ends of the poll `poll`, read from the server.
async fn read(room: &Room, poll: &SdkEventId) -> Result<(Vec<Response>, Vec<End>), CheckError> {
    let mut responses = Vec::new();
    let mut ends = Vec::new();
    for raw in poll_end::read_all(room, poll).await? {
        let Ok(AnySyncTimelineEvent::MessageLike(event)) = raw.deserialize() else {
            continue;
        };
        match event {
            AnySyncMessageLikeEvent::PollResponse(SyncMessageLikeEvent::Original(ev)) => {
                responses.push(Response {
                    sender: ev.sender,
                    ts: ev.origin_server_ts,
                    selections: ev.content.selections.to_vec(),
                });
            }
            AnySyncMessageLikeEvent::PollEnd(SyncMessageLikeEvent::Original(ev)) => {
                ends.push(End {
                    sender: ev.sender,
                    ts: ev.origin_server_ts,
                });
            }
            _ => {}
        }
    }
    Ok((responses, ends))
}

/// Reads the tally of the poll of `claim` until no event came in during the read, and restarts
/// the list when what it shows changed.
async fn refresh(checks: EndChecks, claim: ReadClaim) {
    let ends = checks.ends().clone();
    let mut changed_any = false;
    loop {
        let Some((creator, poll)) = ends.stable_subject(&claim.poll) else {
            return;
        };
        let (responses, closes) = match read(checks.room(), &claim.poll).await {
            Ok(read) => read,
            Err(err) => {
                tracing::warn!(error = ?err, "stable poll not read, it shows no votes");
                return;
            }
        };
        let levels = checks.room().power_levels_or_default().await;
        let tally = fold(&poll, &creator, &responses, &closes, |user| {
            levels.user_can_redact_event_of_other(user)
        });
        let (again, changed) = ends.stable_store(&claim.poll, tally);
        changed_any |= changed;
        if !again {
            break;
        }
    }
    if changed_any {
        checks.restart();
    }
}

impl EndChecks {
    /// Starts the read of `event` when it is a stable poll that no read has taken yet. Runs as one
    /// of `tasks`, which the caller holds.
    pub(super) fn track_stable(&self, event: &EventTimelineItem, tasks: &mut JoinSet<()>) {
        let Some(start) = start_of(event) else {
            return;
        };
        if let Some(claim) = self.ends().stable_track(start) {
            tasks.spawn(refresh(self.clone(), claim));
        }
    }

    /// Registers the handlers that read a stable poll again when a response or an end of it
    /// arrives in this room. Dropping the guards removes them.
    pub(super) fn watch_stable(&self) -> Vec<EventHandlerDropGuard> {
        let room = self.room();
        let client = room.client();
        let on_response = {
            let checks = self.clone();
            room.add_event_handler(move |event: OriginalSyncPollResponseEvent| {
                let checks = checks.clone();
                async move { checks.touch(&event.content.relates_to.event_id) }
            })
        };
        let on_end = {
            let checks = self.clone();
            room.add_event_handler(move |event: OriginalSyncPollEndEvent| {
                let checks = checks.clone();
                async move { checks.touch(&event.content.relates_to.event_id) }
            })
        };
        vec![
            client.event_handler_drop_guard(on_response),
            client.event_handler_drop_guard(on_end),
        ]
    }

    /// An event of `poll` arrived: read it again, if it is a stable poll of the lists.
    fn touch(&self, poll: &SdkEventId) {
        if let Some(claim) = self.ends().stable_touch(poll) {
            self.spawn(refresh(self.clone(), claim));
        }
    }
}

#[cfg(test)]
mod tests;
