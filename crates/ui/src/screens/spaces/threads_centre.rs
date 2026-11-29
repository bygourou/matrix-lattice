//! The threads activity centre (W16.3), as the space bar shows it: a button at the foot of the bar
//! with a badge for its unread threads, and the popup listing the rooms that have unread threads
//! (Element's ThreadsActivityCentre is the reference). The rooms come from the `UnreadThreads` list,
//! kept as a list of diffs and shown in the order the core sends (strongest level, then latest reply).

use crate::theme::fonts::text;
use iced::widget::{button, column, container, row, scrollable};
use iced::{Alignment, Element, Length};
use lattice_core::api::ListDiff;
#[cfg(test)]
use lattice_core::api::RoomId;
use lattice_core::api::rooms::{ThreadLevel, UnreadThreadRoom};

use super::Message;
use crate::screens::extras::streamer;
use crate::t;
use crate::theme;
use crate::widgets::accessible;
use crate::widgets::avatar::{self, Avatar};
use crate::widgets::badge::{self, Kind};
use crate::widgets::menu;

/// Width of the popup, in logical pixels.
const POPUP_WIDTH: f32 = 320.0;

/// Height above which the popup scrolls, in logical pixels.
const POPUP_MAX_HEIGHT: f32 = 420.0;

/// What the badge of the button shows: a dot when the strongest unread thread is only activity, or
/// the number of unread threads at the strongest level, in the colour of that level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Indicator {
    /// Unread replies, no notification.
    Dot,
    /// A count, green for notifications, red for mentions.
    Count {
        /// Unread threads at the strongest level, saturating at `u32::MAX`.
        count: u32,
        /// The badge colour of that level.
        kind: Kind,
    },
}

/// The badge of the rooms: `None` when no room has unread threads.
pub fn indicator(rooms: &[UnreadThreadRoom]) -> Option<Indicator> {
    let level = rooms.iter().map(|room| room.level).max()?;
    let kind = match level {
        ThreadLevel::Activity => return Some(Indicator::Dot),
        ThreadLevel::Notification => Kind::Highlight,
        ThreadLevel::Highlight => Kind::Mention,
    };
    let count: u64 = rooms
        .iter()
        .filter(|room| room.level == level)
        .map(|room| room.unread_threads)
        .sum();
    Some(Indicator::Count {
        count: u32::try_from(count).unwrap_or(u32::MAX),
        kind,
    })
}

/// The text under a room's name: how many of its threads are unread.
fn subtitle(unread: u64) -> String {
    let count = u32::try_from(unread).unwrap_or(u32::MAX);
    t!("w16-threads-count", count = count)
}

/// The badge element of an indicator, as the bar lays it over the button.
pub fn badge_element<'a>(indicator: Indicator) -> Element<'a, Message> {
    match indicator {
        Indicator::Dot => badge::unread_dot(),
        Indicator::Count { count, kind } => badge::badge(count, kind),
    }
}

/// The mark of a room's level in its row: a dot in the colour of the level.
fn level_mark<'a>(level: ThreadLevel) -> Element<'a, Message> {
    match level {
        ThreadLevel::Activity => badge::unread_dot(),
        ThreadLevel::Notification => badge::dot(Kind::Highlight),
        ThreadLevel::Highlight => badge::dot(Kind::Mention),
    }
}

/// The threads centre of the bar: the rooms with unread threads, and whether the popup is open.
#[derive(Debug, Default)]
pub struct ThreadsCentre {
    /// The rooms with unread threads, in the core's order.
    rooms: Vec<UnreadThreadRoom>,
    /// Whether the popup is open.
    open: bool,
}

impl ThreadsCentre {
    /// Applies a diff of the `UnreadThreads` list. A diff that does not apply empties the list.
    pub fn on_diff(&mut self, diff: ListDiff<UnreadThreadRoom>) {
        if let Err(error) = diff.apply(&mut self.rooms) {
            tracing::warn!(%error, "unread threads diff did not apply");
            self.rooms.clear();
        }
    }

    /// Whether the popup is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Opens the popup when it is closed, closes it otherwise.
    pub fn toggle(&mut self) {
        self.open = !self.open;
    }

    /// Closes the popup.
    pub fn close(&mut self) {
        self.open = false;
    }

    /// The badge of the button, see [`indicator`].
    pub fn indicator(&self) -> Option<Indicator> {
        indicator(&self.rooms)
    }

    /// The popup: a title, then one row per room (avatar, name, unread count, level mark), or the
    /// empty caption. A row opens the room with its threads panel.
    pub fn panel(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let colors = &tokens.colors;
        let body: Element<'_, Message> = if self.rooms.is_empty() {
            text(t!("w16-threads-empty"))
                .size(tokens.font.size_body_sm)
                .color(colors.text_secondary)
                .into()
        } else {
            column(self.rooms.iter().map(room_row).collect::<Vec<_>>())
                .width(Length::Fill)
                .into()
        };
        let content = column![
            text(t!("w16-threads-title"))
                .size(tokens.font.size_body_md)
                .color(colors.text_primary),
            scrollable(body).width(Length::Fill),
        ]
        .spacing(tokens.space.x2)
        .padding(tokens.space.x2);
        container(content)
            .width(Length::Fixed(POPUP_WIDTH))
            .max_height(POPUP_MAX_HEIGHT)
            .into()
    }
}

/// The row of a room in the popup: its avatar, its name over its unread count, its level mark. It
/// sends [`Message::ThreadsOpen`] when pressed.
fn room_row(room: &UnreadThreadRoom) -> Element<'_, Message> {
    let tokens = theme::active();
    let name = streamer::name(&room.name).into_owned();
    let face = Avatar::new(room.room.as_str(), Some(&name))
        .mxc(room.avatar.as_ref())
        .size(avatar::MD)
        .square()
        .view();
    let count = subtitle(room.unread_threads);
    let lines = column![
        text(name.clone()).size(tokens.font.size_body_md),
        text(count.clone())
            .size(tokens.font.size_body_sm)
            .color(tokens.colors.text_secondary),
    ]
    .width(Length::Fill);
    let content = row![face, lines, level_mark(room.level)]
        .spacing(tokens.space.x2)
        .align_y(Alignment::Center);
    let style_tokens = tokens.clone();
    let pressed = button(content)
        .width(Length::Fill)
        .padding(tokens.space.x2)
        .on_press(Message::ThreadsOpen(room.room.clone()))
        .style(move |_, status| menu::row_style(&style_tokens, status, false));
    accessible::labelled(Element::from(pressed), &format!("{name}, {count}"))
}

/// The room IDs of a list, in order (tests).
#[cfg(test)]
fn row_rooms(rooms: &[UnreadThreadRoom]) -> Vec<&RoomId> {
    rooms.iter().map(|room| &room.room).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(id: &str, level: ThreadLevel, unread: u64) -> UnreadThreadRoom {
        UnreadThreadRoom {
            room: RoomId::from(id),
            name: id.to_owned(),
            avatar: None,
            level,
            unread_threads: unread,
        }
    }

    #[test]
    fn no_indicator_without_unread_threads() {
        assert_eq!(indicator(&[]), None);
        assert_eq!(ThreadsCentre::default().indicator(), None);
    }

    #[test]
    fn activity_only_shows_a_dot() {
        let rooms = [room("!a:x", ThreadLevel::Activity, 3)];
        assert_eq!(indicator(&rooms), Some(Indicator::Dot));
    }

    #[test]
    fn highlight_shows_the_mention_count_of_its_level() {
        let rooms = [
            room("!a:x", ThreadLevel::Highlight, 2),
            room("!b:x", ThreadLevel::Notification, 5),
            room("!c:x", ThreadLevel::Highlight, 1),
        ];
        assert_eq!(
            indicator(&rooms),
            Some(Indicator::Count {
                count: 3,
                kind: Kind::Mention,
            })
        );
    }

    #[test]
    fn notification_shows_the_green_count_of_its_level() {
        let rooms = [
            room("!a:x", ThreadLevel::Notification, 2),
            room("!b:x", ThreadLevel::Activity, 9),
        ];
        assert_eq!(
            indicator(&rooms),
            Some(Indicator::Count {
                count: 2,
                kind: Kind::Highlight,
            })
        );
    }

    #[test]
    fn diffs_fill_and_empty_the_popup_list() {
        let mut centre = ThreadsCentre::default();
        centre.on_diff(ListDiff::Reset(vec![room(
            "!a:x",
            ThreadLevel::Activity,
            1,
        )]));
        centre.on_diff(ListDiff::PushBack(room("!b:x", ThreadLevel::Highlight, 1)));
        assert_eq!(
            row_rooms(&centre.rooms),
            vec![&RoomId::from("!a:x"), &RoomId::from("!b:x")]
        );
        // A diff that does not apply (a removal from an empty list) empties the list.
        centre.on_diff(ListDiff::Clear);
        centre.on_diff(ListDiff::PopBack);
        assert!(centre.rooms.is_empty());
    }

    #[test]
    fn a_row_closes_the_popup_and_asks_for_its_room() {
        let mut state = super::super::State::default();
        let _ = state.update(super::super::Message::ThreadsToggle);
        assert!(state.threads_open());
        let room = RoomId::from("!a:x");
        let _ = state.update(super::super::Message::ThreadsOpen(room.clone()));
        assert!(!state.threads_open());
        assert_eq!(
            state.take_intents(),
            vec![super::super::Intent::OpenThread(room)]
        );
    }

    #[test]
    fn toggle_and_close_drive_the_popup() {
        let mut centre = ThreadsCentre::default();
        assert!(!centre.is_open());
        centre.toggle();
        assert!(centre.is_open());
        centre.close();
        assert!(!centre.is_open());
    }
}
