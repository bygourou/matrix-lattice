//! Fixtures of the polls page of the right panel (W11): the polls the history lists, active and
//! ended, newest first, and a poll with a long question. Plain `lattice_core::api` data; no network.

use lattice_core::api::EventId;
use lattice_core::api::timeline::PollSummary;

use crate::fixtures::screens::right_panel::{ALICE, BOB, CAROL};

/// A day, in milliseconds.
const DAY: u64 = 86_400_000;

/// The time of the newest poll of the fixtures, in milliseconds since the Unix epoch.
const NEWEST_TS: u64 = 1_700_000_000_000;

/// The question of the poll of [`long_question`].
pub const LONG_QUESTION: &str = "Should we move the sprint review? The client asked for an earlier \
demo, so the team has to agree on a slot that leaves time for the tiles and the notes before Friday, \
and say which of the three options we can keep.";

/// A poll of the history: its event, its sender, its question, when it was sent, and whether it
/// has ended.
fn poll(event: &str, sender: &str, question: &str, ts: u64, ended: bool) -> PollSummary {
    PollSummary {
        event: EventId::from(event),
        sender: lattice_core::api::UserId::from(sender),
        question: question.to_owned(),
        ts,
        ended,
        thread: None,
    }
}

/// The history of the room, newest first: two active polls and two ended ones, so both filters
/// have rows.
pub fn history() -> Vec<PollSummary> {
    vec![
        poll(
            "$poll-1",
            BOB,
            "Which day for the design review?",
            NEWEST_TS,
            false,
        ),
        poll(
            "$poll-2",
            ALICE,
            "Lunch on Thursday: pizza or sushi?",
            NEWEST_TS - DAY,
            true,
        ),
        poll(
            "$poll-3",
            CAROL,
            "Do we keep the weekly sync?",
            NEWEST_TS - 3 * DAY,
            false,
        ),
        poll(
            "$poll-4",
            BOB,
            "Which font for the release notes?",
            NEWEST_TS - 5 * DAY,
            true,
        ),
    ]
}

/// One active poll whose question is long: it wraps on several lines.
pub fn long_question() -> Vec<PollSummary> {
    vec![poll("$poll-long", ALICE, LONG_QUESTION, NEWEST_TS, false)]
}
