//! Back/forward history of the rooms and events the user visited (17.14), and the one funnel every
//! open goes through ([`App::go`]).
//!
//! Each account keeps its own stack, or each room tab its own while there are tabs (17.13): a step
//! stays in the tab, and skips the rooms that are open in another one. An entry is recorded where a room really opens (the room
//! view takes it: `open_selected_room` and the answer to a waiting summary), so every way of
//! opening a room lands in it, including the room-list rows. Going back or forward opens the
//! entry through the same funnel without recording it.

use super::*;

/// The most entries a stack keeps; the oldest go first.
pub(super) const MAX_HISTORY: usize = 50;

/// One visited place: a room, and the event it was opened at, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavEntry {
    pub room: RoomId,
    pub event: Option<EventId>,
}

/// Where an open goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavTarget {
    pub room: RoomId,
    pub event: Option<EventId>,
}

impl NavTarget {
    pub fn room(room: RoomId) -> Self {
        Self { room, event: None }
    }

    pub fn event(room: RoomId, event: EventId) -> Self {
        Self {
            room,
            event: Some(event),
        }
    }
}

/// How an open happens. Which room tab the room goes to does not depend on it (see
/// [`App::show_room`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenHow {
    /// A new navigation: replaces the room shown and is recorded in the history.
    Replace,
    /// A step back or forward in the history: replaces the room shown, records nothing.
    History,
}

/// The direction of a history step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavStep {
    Back,
    Forward,
}

/// The history stack of one account. `cursor` is the index of the current entry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NavHistory {
    entries: Vec<NavEntry>,
    cursor: usize,
}

impl NavHistory {
    /// Records a new navigation: the forward part goes, a repeat of the current entry collapses,
    /// and the stack keeps [`MAX_HISTORY`] entries.
    pub fn push(&mut self, entry: NavEntry) {
        if !self.entries.is_empty() {
            self.entries.truncate(self.cursor + 1);
        }
        if self.entries.last() == Some(&entry) {
            return;
        }
        // Opening the room shown again without an event (its row clicked again) is no new place.
        if entry.event.is_none()
            && self
                .entries
                .last()
                .is_some_and(|last| last.room == entry.room)
        {
            return;
        }
        self.entries.push(entry);
        if self.entries.len() > MAX_HISTORY {
            let extra = self.entries.len() - MAX_HISTORY;
            self.entries.drain(..extra);
        }
        self.cursor = self.entries.len() - 1;
    }

    /// Moves one usable entry back or forward and returns it. Entries `usable` refuses (a room
    /// left) are stepped over. `None`, with nothing moved, at the end of the stack.
    pub fn step(&mut self, step: NavStep, usable: impl Fn(&NavEntry) -> bool) -> Option<NavEntry> {
        let current = self
            .entries
            .get(self.cursor)
            .map(|entry| entry.room.clone());
        let mut index = self.cursor;
        loop {
            index = match step {
                NavStep::Back => index.checked_sub(1)?,
                NavStep::Forward if index + 1 < self.entries.len() => index + 1,
                NavStep::Forward => return None,
            };
            let entry = &self.entries[index];
            // A step to the same room without an event would show nothing new.
            let same = entry.event.is_none() && Some(&entry.room) == current.as_ref();
            if usable(entry) && !same {
                self.cursor = index;
                return Some(entry.clone());
            }
        }
    }

    /// Drops every entry of `room` (left or forgotten), then collapses the repeats it leaves.
    pub fn remove_room(&mut self, room: &RoomId) {
        let mut kept: Vec<NavEntry> = Vec::with_capacity(self.entries.len());
        let mut cursor = 0;
        for (index, entry) in self.entries.drain(..).enumerate() {
            if &entry.room == room {
                if index <= self.cursor && !kept.is_empty() {
                    cursor = kept.len() - 1;
                }
                continue;
            }
            if kept.last() != Some(&entry) {
                kept.push(entry);
            }
            if index <= self.cursor {
                cursor = kept.len() - 1;
            }
        }
        self.entries = kept;
        self.cursor = cursor.min(self.entries.len().saturating_sub(1));
    }

    /// The entry the user is at.
    pub fn current(&self) -> Option<&NavEntry> {
        self.entries.get(self.cursor)
    }

    #[cfg(test)]
    pub fn entries(&self) -> &[NavEntry] {
        &self.entries
    }

    #[cfg(test)]
    pub fn cursor(&self) -> usize {
        self.cursor
    }
}

impl App {
    /// The funnel every open goes through: a room, or an event of a room. A new navigation is
    /// recorded in the history once the room view takes it; a history step is not.
    pub(super) fn go(&mut self, target: NavTarget, how: OpenHow) -> Task<Message> {
        let room = target.room.clone();
        match how {
            OpenHow::Replace => self.nav_replay = None,
            OpenHow::History => self.nav_replay = Some(target.clone()),
        }
        self.nav_event = None;
        self.pending_event = None;
        let task = match target.event.clone() {
            // An unlisted room (a space or the filter hides it) cannot take a jump: a history
            // step still opens the room through the waiting path, so it lands somewhere.
            Some(_) if how == OpenHow::History && !self.room_is_listed(&target.room) => {
                self.open_room_now(&target.room)
            }
            Some(event) => {
                if !self.room_is_listed(&target.room) {
                    // Nothing opens: no mark may stay for a later open of the room.
                    self.nav_replay = None;
                    return self.open_event_now(target.room, event);
                }
                // A jump inside the room shown opens nothing: it is recorded here.
                if self.room.current() == Some(&target.room) {
                    self.record_history(&target.room, Some(event.clone()));
                } else {
                    self.nav_event = Some((target.room.clone(), event.clone()));
                }
                self.open_event_now(target.room, event)
            }
            None => self.open_room_now(&target.room),
        };
        // An open neither started (the selection opens a listed room at the next flush) nor
        // waiting leaves no mark behind.
        if self.room.current() != Some(&room)
            && !self.room_is_listed(&room)
            && self.pending_open.as_ref() != Some(&room)
        {
            self.nav_event = None;
            self.nav_replay = None;
        }
        task
    }

    /// Records that `room` is now shown (see the module doc). The event comes from the open that
    /// asked for it; a history step records nothing.
    pub(super) fn record_history(&mut self, room: &RoomId, event: Option<EventId>) {
        let event = event.or_else(|| match self.nav_event.take() {
            Some((pending, event)) if &pending == room => Some(event),
            _ => None,
        });
        self.nav_event = None;
        let entry = NavEntry {
            room: room.clone(),
            event,
        };
        if let Some(replay) = self.nav_replay.take()
            && replay.room == entry.room
        {
            return;
        }
        let key = self.shown_key();
        self.nav_history(key).push(entry);
    }

    /// Steps back or forward in the shown account's history, skipping rooms left since. Ignored
    /// outside the shell and while a dialog is open.
    pub(super) fn step_history(&mut self, step: NavStep) -> Task<Message> {
        if self.screen != Screen::Shell || self.overlay.is_some() {
            return Task::none();
        }
        let key = self.shown_key();
        let rooms = self.room_list.rooms();
        let usable = |entry: &NavEntry| {
            !rooms
                .iter()
                .any(|room| room.id == entry.room && room.membership == Membership::Left)
                && !self.in_another_tab(&entry.room)
        };
        // Stepped on a copy: what is usable reads the tabs.
        let mut history = self.nav_history_ref(key).cloned().unwrap_or_default();
        let Some(entry) = history.step(step, usable) else {
            return Task::none();
        };
        *self.nav_history(key) = history;
        self.close_explore();
        let target = NavTarget {
            room: entry.room,
            event: entry.event,
        };
        self.go(target, OpenHow::History)
    }

    /// The history of the tab shown, else the one of account `key`.
    fn nav_history(&mut self, key: AccountKey) -> &mut NavHistory {
        match self.tabs.get_mut(&key).and_then(tabs::Tabs::history_mut) {
            Some(history) => history,
            None => self.histories.entry(key).or_default(),
        }
    }

    /// [`Self::nav_history`], `None` when nothing was visited.
    fn nav_history_ref(&self, key: AccountKey) -> Option<&NavHistory> {
        self.tabs
            .get(&key)
            .and_then(tabs::Tabs::history)
            .or_else(|| self.histories.get(&key))
    }

    /// Drops `room` from the shown account's histories, and its tab: it was left or forgotten.
    pub(super) fn forget_history_room(&mut self, room: &RoomId) {
        let key = self.shown_key();
        if let Some(history) = self.histories.get_mut(&key) {
            history.remove_room(room);
        }
        self.forget_tab_room(room);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(room: &str) -> NavEntry {
        NavEntry {
            room: RoomId::from(room),
            event: None,
        }
    }

    fn at_event(room: &str, event: &str) -> NavEntry {
        NavEntry {
            room: RoomId::from(room),
            event: Some(EventId::from(event)),
        }
    }

    fn any(_: &NavEntry) -> bool {
        true
    }

    #[test]
    fn back_and_forward_walk_the_stack() {
        let mut history = NavHistory::default();
        for room in ["!a", "!b", "!c"] {
            history.push(at(room));
        }
        assert_eq!(history.step(NavStep::Back, any), Some(at("!b")));
        assert_eq!(history.step(NavStep::Back, any), Some(at("!a")));
        assert_eq!(history.step(NavStep::Back, any), None);
        assert_eq!(history.step(NavStep::Forward, any), Some(at("!b")));
        assert_eq!(history.step(NavStep::Forward, any), Some(at("!c")));
        assert_eq!(history.step(NavStep::Forward, any), None);
    }

    #[test]
    fn a_new_navigation_after_back_drops_the_forward_part() {
        let mut history = NavHistory::default();
        for room in ["!a", "!b", "!c"] {
            history.push(at(room));
        }
        history.step(NavStep::Back, any);
        history.step(NavStep::Back, any);
        history.push(at("!d"));
        assert_eq!(history.entries(), &[at("!a"), at("!d")]);
        assert_eq!(history.step(NavStep::Forward, any), None);
    }

    #[test]
    fn consecutive_duplicates_collapse_but_new_events_count() {
        let mut history = NavHistory::default();
        history.push(at("!a"));
        history.push(at("!a"));
        history.push(at_event("!a", "$1"));
        history.push(at_event("!a", "$1"));
        history.push(at("!a"));
        assert_eq!(history.entries(), &[at("!a"), at_event("!a", "$1")]);
    }

    #[test]
    fn the_stack_is_bounded() {
        let mut history = NavHistory::default();
        for index in 0..(MAX_HISTORY + 10) {
            history.push(at(&format!("!{index}")));
        }
        assert_eq!(history.entries().len(), MAX_HISTORY);
        assert_eq!(history.entries()[0], at("!10"));
        assert_eq!(history.cursor(), MAX_HISTORY - 1);
    }

    #[test]
    fn unusable_entries_are_stepped_over() {
        let mut history = NavHistory::default();
        for room in ["!a", "!left", "!c"] {
            history.push(at(room));
        }
        let usable = |entry: &NavEntry| entry.room.as_str() != "!left";
        assert_eq!(history.step(NavStep::Back, usable), Some(at("!a")));
        assert_eq!(history.step(NavStep::Forward, usable), Some(at("!c")));
    }

    #[test]
    fn removing_a_room_keeps_the_cursor_and_collapses_repeats() {
        let mut history = NavHistory::default();
        for room in ["!a", "!x", "!a", "!b", "!x", "!c"] {
            history.push(at(room));
        }
        history.step(NavStep::Back, any); // on !x
        history.step(NavStep::Back, any); // on !b
        history.remove_room(&RoomId::from("!x"));
        assert_eq!(history.entries(), &[at("!a"), at("!b"), at("!c")]);
        assert_eq!(history.cursor(), 1);
        assert_eq!(history.step(NavStep::Back, any), Some(at("!a")));
    }
}
