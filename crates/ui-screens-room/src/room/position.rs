//! The reading position of a room, kept while another tab is shown (the Room tabs mod). A room at
//! its newest message has none: it opens there anyway.
//!
//! The position is the message at the top of the view. Coming back, it is looked for in the list
//! the core sends; when it is not loaded any more, older messages are loaded until it is there. The
//! timeline stays the live one: this is no jump. Anything the user does to move cancels it.

use super::*;

/// How long a room shown by a change of tab stays unread: going past it with Ctrl+Tab does not
/// read it.
const GLANCE: Duration = Duration::from_millis(700);

/// How many pages of older messages are loaded to find a position. Past them the room stays at its
/// newest message.
const RESUME_PAGES: u8 = 10;

/// Where the user was in a room.
#[derive(Debug, Clone, PartialEq)]
pub struct Position {
    /// The message at the top of the view.
    pub event: EventId,
    /// How much of it was above the view, in logical pixels.
    pub inset: f32,
}

/// A position to come back to.
#[derive(Debug)]
pub(super) struct Resume {
    position: Position,
    /// How many pages of older messages may still be loaded for it.
    pages: u8,
    /// Whether the user pressed or scrolled something since: a move of the list is then theirs.
    touched: bool,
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
        })
    }

    /// Comes back to `position` in the room that was just opened, which a change of tab shows, and
    /// takes it. The room is not marked read at once: only once it stayed shown for a moment, and
    /// only at its newest message. Does nothing when the room was opened at an event.
    pub fn resume(&mut self, position: &mut Option<Position>) {
        if self.timeline_room().is_none() || self.jump.is_some() {
            return;
        }
        self.start_glance();
        self.resume = position.take().map(|position| Resume {
            position,
            pages: RESUME_PAGES,
            touched: false,
        });
    }

    fn start_glance(&mut self) {
        self.glances = self.glances.wrapping_add(1);
        self.glance = Some(self.glances);
    }

    /// The glance `glance` ends: the room was looked at. A position no page brought is given up
    /// then: the rows of the last page had the time to come.
    pub(super) fn looked(&mut self, glance: u64) {
        if self.glance != Some(glance) {
            return;
        }
        self.glance = None;
        if self.paginate_request.is_none()
            && self.resume.as_ref().is_some_and(|resume| resume.pages == 0)
        {
            self.resume = None;
        }
        self.mark_read();
    }

    /// Scrolls to the position to come back to once the list has it, and forgets it. Asks for a
    /// page of older messages while the list lacks it.
    pub(super) fn settle_resume(&mut self) -> Task<Message> {
        if self.list.items().is_empty() {
            return Task::none();
        }
        let Some(Position { event, inset }) = self.resume.as_ref().map(|r| r.position.clone())
        else {
            return Task::none();
        };
        if let Some(row) = self.event_index(&event) {
            self.resume = None;
            // The rows are not measured yet: the anchor holds the place while they are.
            self.layout_anchor = Some(LayoutAnchor {
                row,
                inset,
                restored: false,
                event: Some(event),
                touched: false,
            });
            return self.list.restore_anchor(row, inset).map(Message::Timeline);
        }
        if self.paginate_request.is_some() {
            return Task::none();
        }
        let more = self.resume.as_mut().is_some_and(|resume| {
            let more = resume.pages > 0;
            resume.pages = resume.pages.saturating_sub(1);
            more
        });
        if more {
            self.request_edge(Edge::Start);
        } else if self.glance.is_none() {
            self.start_glance();
        }
        Task::none()
    }

    /// The core answered a request of older messages: there are no more when `last`.
    pub(super) fn resume_page_done(&mut self, last: bool) -> Task<Message> {
        let Some(resume) = self.resume.as_mut() else {
            return Task::none();
        };
        if last {
            resume.pages = 0;
        }
        let task = self.settle_resume();
        self.after_list_change(task)
    }

    /// Forgets the position to come back to, and the row held in place: the view moves elsewhere.
    pub(super) fn cancel_resume(&mut self) {
        self.resume = None;
        self.layout_anchor = None;
    }

    /// The user scrolled (`wheel`) or pressed something, anywhere in the window. The list may have
    /// moved for it already, or moves next (see [`State::list_moved`]).
    pub(super) fn user_moved(&mut self, wheel: bool) {
        if let Some(resume) = self.resume.as_mut() {
            resume.touched = true;
            self.list_moved();
        } else if self.restoring() {
            if wheel {
                self.layout_anchor = None;
            } else if let Some(anchor) = self.layout_anchor.as_mut() {
                anchor.touched = true;
            }
        }
    }

    /// The list may have scrolled: when the user moved it, they are not brought back. Until its
    /// position is found the list follows its end, so it is elsewhere only by them.
    pub(super) fn list_moved(&mut self) {
        let touched = self.resume.as_ref().is_some_and(|resume| resume.touched);
        if touched && self.list.anchor() == Anchor::Free {
            self.resume = None;
        }
    }

    /// Whether a row is held in place for a position just found.
    fn restoring(&self) -> bool {
        self.layout_anchor
            .as_ref()
            .is_some_and(|anchor| anchor.event.is_some())
    }

    /// What the user does with the mouse or by touch, while a position comes back.
    pub(super) fn user_moves(&self) -> Subscription<Message> {
        if self.resume.is_some() || self.restoring() {
            event::listen_with(user_move)
        } else {
            Subscription::none()
        }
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

/// The scroll or the press `event` is. The scrollable takes them, so the status does not count.
fn user_move(event: iced::Event, _: event::Status, _: window::Id) -> Option<Message> {
    use iced::{mouse, touch};
    match event {
        iced::Event::Mouse(mouse::Event::WheelScrolled { .. }) => Some(Message::Moved(true)),
        iced::Event::Mouse(mouse::Event::ButtonPressed(_))
        | iced::Event::Touch(touch::Event::FingerPressed { .. }) => Some(Message::Moved(false)),
        _ => None,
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
