//! The reading position of a room, kept while another tab is shown (the Room tabs mod). A room at
//! its newest message has none: it opens there anyway.
//!
//! The position is the message at the top of the view. Coming back, it is looked for in the list
//! the core sends; when it is not loaded any more, the core is asked for the messages around it.

use super::*;

/// How long a room shown by a change of tab stays unread: going past it with Ctrl+Tab does not
/// read it.
const GLANCE: Duration = Duration::from_millis(700);

/// Where the user was in a room.
#[derive(Debug, Clone, PartialEq)]
pub struct Position {
    /// The message at the top of the view.
    pub event: EventId,
    /// How much of it was above the view, in logical pixels.
    pub inset: f32,
    /// The message the timeline was focused on, after a jump to one that was not loaded.
    pub focus: Option<EventId>,
}

/// A position to come back to.
#[derive(Debug)]
pub(super) struct Resume {
    position: Position,
    /// The event the core was last asked to focus on for it.
    asked: Option<EventId>,
}

impl State {
    /// Where the user is in the open room, `None` at its newest message.
    pub fn position(&self) -> Option<Position> {
        self.timeline_room()?;
        if let Some(resume) = &self.resume {
            return Some(resume.position.clone());
        }
        if !self.focused && self.list.anchor() == Anchor::Bottom {
            return None;
        }
        let (row, inset) = match &self.layout_anchor {
            Some(anchor) => (anchor.row, anchor.inset),
            None => self.list.top_anchor(),
        };
        // The top row may be a day or a message being sent: the first message below it then.
        let items = self.list.items();
        let below = items
            .iter()
            .enumerate()
            .skip(row)
            .find_map(|(index, item)| Some((index, remote_id(item)?)));
        let (index, event) = below.or_else(|| {
            items
                .iter()
                .enumerate()
                .take(row)
                .rev()
                .find_map(|(index, item)| Some((index, remote_id(item)?)))
        })?;
        Some(Position {
            event: event.clone(),
            inset: if index == row { inset } else { 0.0 },
            focus: self.focused_at.clone().filter(|_| self.focused),
        })
    }

    /// Comes back to `position` in the room that was just opened, which a change of tab shows. The
    /// room is not marked read at once: only once it stayed shown for a moment, and only at its
    /// newest message. Does nothing when the room was opened at an event.
    pub fn resume(&mut self, position: Option<Position>) {
        let Some(room) = self.timeline_room().cloned() else {
            return;
        };
        if self.jump.is_some() {
            return;
        }
        self.glances = self.glances.wrapping_add(1);
        self.glance = Some(self.glances);
        let Some(position) = position else {
            return;
        };
        let asked = position.focus.clone();
        if let Some(event) = asked.clone() {
            self.request_focus(room, Target::Event(event));
        }
        self.resume = Some(Resume { position, asked });
    }

    /// Scrolls to the position to come back to once the list has it, and forgets it once no focus
    /// request can replace the list. When a list (`reset`: a whole new one) lacks it, asks the core
    /// for the messages around it; without them there, the room stays where it opened.
    pub(super) fn settle_resume(&mut self, reset: bool) -> Task<Message> {
        let Some(resume) = self.resume.as_ref() else {
            return Task::none();
        };
        if self.list.items().is_empty() {
            return Task::none();
        }
        let waiting = self.focus.in_flight.is_some();
        let Position { event, inset, .. } = resume.position.clone();
        if let Some(row) = self.event_index(&event) {
            if !waiting {
                self.resume = None;
            }
            // The rows are not measured yet: the anchor holds the place while they are.
            self.layout_anchor = Some(LayoutAnchor {
                row,
                inset,
                restored: false,
                event: Some(event),
            });
            return self.list.restore_anchor(row, inset).map(Message::Timeline);
        }
        if waiting || (resume.asked.is_some() && !reset) {
            return Task::none();
        }
        if resume.asked.as_ref() == Some(&event) {
            self.resume = None;
            return Task::none();
        }
        if let Some(resume) = self.resume.as_mut() {
            resume.asked = Some(event.clone());
        }
        if let Some(room) = self.timeline_room().cloned() {
            self.request_focus(room, Target::Event(event));
        }
        Task::none()
    }

    /// Keeps the row being restored on its message when diffs moved it.
    pub(super) fn follow_resumed_row(&mut self) {
        let Some(event) = self
            .layout_anchor
            .as_ref()
            .and_then(|anchor| anchor.event.clone())
        else {
            return;
        };
        let row = self.event_index(&event);
        match (row, self.layout_anchor.as_mut()) {
            (Some(row), Some(anchor)) => anchor.row = row,
            _ => self.layout_anchor = None,
        }
    }

    /// Whether the room was just shown by a change of tab, and was not looked at yet.
    pub fn glancing(&self) -> bool {
        self.glance.is_some()
    }

    /// The end of the glance that runs, if one does. Apart from [`State::subscription`]: the app
    /// lets it run only while the user can see the room.
    pub fn glance_end(&self) -> Subscription<Message> {
        match self.glance {
            // The number is part of the identity: each glance has a clock of its own.
            Some(glance) => iced::time::every(GLANCE)
                .with(glance)
                .map(|(glance, _)| Message::Looked(glance)),
            None => Subscription::none(),
        }
    }
}

/// The ID of the message of `item`, `None` for a divider or a message being sent.
fn remote_id(item: &TimelineItem) -> Option<&EventId> {
    match &item.kind {
        TimelineItemKind::Event(event) => match &event.key {
            EventKey::Remote(id) => Some(id),
            EventKey::Local(_) => None,
        },
        TimelineItemKind::Virtual(_) => None,
    }
}
