//! Call lines that depend on more than their own event, as Element's call tiles do: a group call
//! shows as started only while the room's call runs and while it is the room's latest one (else
//! "Group call ended"), and a 1:1 invite nobody answered or hung up shows as missed once its
//! lifetime has elapsed, or its caller hung up before anyone answered (missed for the callee, "No
//! answer" for the caller).

use std::collections::HashSet;

use lattice_core::api::timeline::{CallNotice, TimelineContent};

use super::{EventItem, TimelineItem, TimelineItemId, TimelineItemKind, call_line};
use crate::t;
use crate::widgets::time::now_ms;

/// What the call lines of a timeline need to know beyond their events.
#[derive(Debug, Default)]
pub(super) struct Calls {
    /// Whether the room's group call runs: `None` until the core said.
    group_live: Option<bool>,
    /// The latest group call start of the timeline.
    latest_group: Option<TimelineItemId>,
    /// Invites that still ring: the row and when its lifetime ends (ms since the epoch).
    pending: Vec<(TimelineItemId, u64)>,
    /// Invites whose lifetime elapsed with no answer, hangup or decline.
    expired: HashSet<TimelineItemId>,
    /// Hangups of the caller of an invite, sent before any answer or decline.
    cancelled: HashSet<TimelineItemId>,
}

impl Calls {
    /// Sets whether the room's group call runs.
    pub(super) fn set_group_live(&mut self, live: Option<bool>) {
        self.group_live = live;
    }

    /// Reads the call events of `items`.
    pub(super) fn sync(&mut self, items: &[TimelineItem]) {
        self.latest_group = None;
        let mut closed: HashSet<&str> = HashSet::new();
        let mut invites: Vec<(&TimelineItemId, &str, u64)> = Vec::new();
        // The caller of each invite, by call id; the calls answered or declined; the hangups.
        let mut callers: Vec<(&str, &str)> = Vec::new();
        let mut taken: HashSet<&str> = HashSet::new();
        let mut hangups: Vec<(&TimelineItemId, &str, &str)> = Vec::new();
        for item in items {
            let TimelineItemKind::Event(event) = &item.kind else {
                continue;
            };
            let TimelineContent::Call {
                notice,
                call_id,
                lifetime_ms,
            } = &event.content
            else {
                continue;
            };
            match notice {
                CallNotice::GroupStarted => self.latest_group = Some(item.id.clone()),
                CallNotice::Started => {
                    if let Some(id) = call_id {
                        callers.push((id, event.sender.as_str()));
                    }
                    if let (Some(id), Some(life)) = (call_id, lifetime_ms) {
                        invites.push((&item.id, id, event.timestamp_ms.saturating_add(*life)));
                    }
                }
                _ => {
                    if let Some(id) = call_id {
                        closed.insert(id);
                        match notice {
                            CallNotice::Answered | CallNotice::Declined => {
                                taken.insert(id);
                            }
                            CallNotice::Ended => {
                                hangups.push((&item.id, id, event.sender.as_str()))
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        self.cancelled = hangups
            .into_iter()
            .filter(|(_, call, sender)| {
                !taken.contains(call) && callers.contains(&(*call, *sender))
            })
            .map(|(row, _, _)| row.clone())
            .collect();
        self.pending.clear();
        self.expired.clear();
        let now = now_ms();
        for (row, call, end) in invites {
            if closed.contains(call) {
                continue;
            }
            if end <= now {
                self.expired.insert(row.clone());
            } else {
                self.pending.push((row.clone(), end));
            }
        }
    }

    /// Moves the invites whose lifetime ended by `now_ms` to the expired ones.
    pub(super) fn tick(&mut self, now_ms: u64) {
        let (done, pending) = std::mem::take(&mut self.pending)
            .into_iter()
            .partition(|(_, end)| *end <= now_ms);
        self.pending = pending;
        self.expired.extend(done.into_iter().map(|(id, _)| id));
    }

    /// Whether an invite still rings, so the clock must run.
    pub(super) fn waiting(&self) -> bool {
        !self.pending.is_empty()
    }

    /// The line of the call event `item`, `members` being the joined members known in the room.
    pub(super) fn line(
        &self,
        item: &TimelineItem,
        event: &EventItem,
        notice: CallNotice,
        members: usize,
    ) -> String {
        match notice {
            CallNotice::GroupStarted
                if self.group_live == Some(false)
                    || self.latest_group.as_ref() != Some(&item.id) =>
            {
                if members <= 2 && members > 0 {
                    t!("w16-call-ended")
                } else {
                    t!("rel-call-group-ended")
                }
            }
            CallNotice::Started if self.expired.contains(&item.id) => {
                call_line(event, CallNotice::Missed)
            }
            CallNotice::Ended if self.cancelled.contains(&item.id) => {
                call_line(event, CallNotice::Missed)
            }
            notice => call_line(event, notice),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::item;
    use super::*;

    fn call(sender: &str, notice: CallNotice, id: Option<&str>, life: Option<u64>) -> TimelineItem {
        item(
            sender,
            None,
            TimelineContent::Call {
                notice,
                call_id: id.map(str::to_owned),
                lifetime_ms: life,
            },
        )
    }

    fn event(item: &TimelineItem) -> &EventItem {
        match &item.kind {
            TimelineItemKind::Event(event) => event,
            TimelineItemKind::Virtual(_) => panic!("not an event"),
        }
    }

    fn line(calls: &Calls, item: &TimelineItem, notice: CallNotice, members: usize) -> String {
        calls.line(item, event(item), notice, members)
    }

    #[test]
    fn group_call_ended_when_nobody_is_in_it() {
        let start = call("@a:x", CallNotice::GroupStarted, None, None);
        let items = [start.clone()];
        let mut calls = Calls::default();
        calls.sync(&items);
        // Unknown state: shown as started.
        let started = line(&calls, &start, CallNotice::GroupStarted, 5);
        assert_eq!(started, "@a:x started a call");
        calls.set_group_live(Some(true));
        assert_eq!(line(&calls, &start, CallNotice::GroupStarted, 5), started);
        calls.set_group_live(Some(false));
        assert_eq!(
            line(&calls, &start, CallNotice::GroupStarted, 5),
            "Group call ended"
        );
        assert_eq!(
            line(&calls, &start, CallNotice::GroupStarted, 2),
            "Call ended"
        );
    }

    #[test]
    fn group_call_older_start_is_ended_while_the_latest_runs() {
        let old = call("@a:x", CallNotice::GroupStarted, None, None);
        let new = call("@b:x", CallNotice::GroupStarted, None, None);
        let items = [old.clone(), new.clone()];
        let mut calls = Calls::default();
        calls.sync(&items);
        calls.set_group_live(Some(true));
        assert_eq!(
            line(&calls, &old, CallNotice::GroupStarted, 4),
            "Group call ended"
        );
        assert_eq!(
            line(&calls, &new, CallNotice::GroupStarted, 4),
            "@b:x started a call"
        );
    }

    #[test]
    fn invite_past_its_lifetime_without_outcome_is_missed() {
        // Timestamp 0 and a 30 s lifetime: long elapsed.
        let invite = call("@a:x", CallNotice::Started, Some("c1"), Some(30_000));
        let items = [invite.clone()];
        let mut calls = Calls::default();
        calls.sync(&items);
        assert_eq!(line(&calls, &invite, CallNotice::Started, 2), "Missed call");
        assert!(!calls.waiting());
    }

    #[test]
    fn invite_with_an_outcome_keeps_its_line() {
        let invite = call("@a:x", CallNotice::Started, Some("c1"), Some(30_000));
        let hangup = call("@a:x", CallNotice::Ended, Some("c1"), None);
        let items = [invite.clone(), hangup];
        let mut calls = Calls::default();
        calls.sync(&items);
        assert_eq!(
            line(&calls, &invite, CallNotice::Started, 2),
            "@a:x started a call"
        );
    }

    #[test]
    fn invite_still_ringing_waits_then_expires_on_tick() {
        let mut invite = call("@a:x", CallNotice::Started, Some("c1"), Some(60_000));
        if let TimelineItemKind::Event(event) = &mut invite.kind {
            event.timestamp_ms = now_ms();
        }
        let items = [invite.clone()];
        let mut calls = Calls::default();
        calls.sync(&items);
        assert!(calls.waiting());
        assert_eq!(
            line(&calls, &invite, CallNotice::Started, 2),
            "@a:x started a call"
        );
        calls.tick(now_ms() + 61_000);
        assert!(!calls.waiting());
        assert_eq!(line(&calls, &invite, CallNotice::Started, 2), "Missed call");
    }

    #[test]
    fn own_expired_invite_reads_no_answer() {
        let mut invite = call("@me:x", CallNotice::Started, Some("c1"), Some(30_000));
        if let TimelineItemKind::Event(event) = &mut invite.kind {
            event.is_own = true;
        }
        let items = [invite.clone()];
        let mut calls = Calls::default();
        calls.sync(&items);
        assert_eq!(line(&calls, &invite, CallNotice::Started, 2), "No answer");
        let hangup = call("@a:x", CallNotice::Missed, Some("c1"), None);
        let mut own = hangup.clone();
        if let TimelineItemKind::Event(event) = &mut own.kind {
            event.is_own = true;
        }
        assert_eq!(line(&calls, &own, CallNotice::Missed, 2), "No answer");
        assert_eq!(line(&calls, &hangup, CallNotice::Missed, 2), "Missed call");
    }

    #[test]
    fn caller_hangup_before_an_answer_reads_missed_for_the_callee_and_no_answer_for_the_caller() {
        let invite = call("@a:x", CallNotice::Started, Some("c1"), Some(30_000));
        let hangup = call("@a:x", CallNotice::Ended, Some("c1"), None);
        let mut own = hangup.clone();
        if let TimelineItemKind::Event(event) = &mut own.kind {
            event.is_own = true;
        }
        let mut calls = Calls::default();
        calls.sync(&[invite, hangup.clone()]);
        assert_eq!(line(&calls, &hangup, CallNotice::Ended, 2), "Missed call");
        assert_eq!(line(&calls, &own, CallNotice::Ended, 2), "No answer");
    }

    #[test]
    fn hangup_after_an_answer_or_by_the_callee_stays_call_ended() {
        let invite = call("@a:x", CallNotice::Started, Some("c1"), Some(30_000));
        let answer = call("@b:x", CallNotice::Answered, Some("c1"), None);
        let hangup = call("@a:x", CallNotice::Ended, Some("c1"), None);
        let mut calls = Calls::default();
        calls.sync(&[invite.clone(), answer, hangup.clone()]);
        assert_eq!(line(&calls, &hangup, CallNotice::Ended, 2), "Call ended");
        let callee_hangup = call("@b:x", CallNotice::Ended, Some("c1"), None);
        calls.sync(&[invite, callee_hangup.clone()]);
        assert_eq!(
            line(&calls, &callee_hangup, CallNotice::Ended, 2),
            "Call ended"
        );
    }

    /// The timeline of a connected Lattice-to-Lattice call, as the core delivers it: the invite
    /// of the caller, the answer of the callee (kept by the core, it has no row), the caller's
    /// hangup. The candidates and the answer selection are filtered out by the core.
    #[test]
    fn connected_call_hung_up_by_the_caller_reads_call_ended_and_the_answer_has_no_row() {
        let invite = call("@a:x", CallNotice::Started, Some("c1"), Some(60_000));
        let answer = call("@b:x", CallNotice::Answered, Some("c1"), None);
        let hangup = call("@a:x", CallNotice::Ended, Some("c1"), None);
        let mut own = hangup.clone();
        if let TimelineItemKind::Event(event) = &mut own.kind {
            event.is_own = true;
        }
        let mut calls = Calls::default();
        calls.sync(&[invite, answer.clone(), hangup.clone()]);
        assert_eq!(line(&calls, &hangup, CallNotice::Ended, 2), "Call ended");
        assert_eq!(line(&calls, &own, CallNotice::Ended, 2), "Call ended");
        let prefs = crate::display_prefs::DisplayPrefs::default();
        assert!(super::super::hidden_by(&answer, &prefs));
        assert!(!super::super::hidden_by(&hangup, &prefs));
    }
}
