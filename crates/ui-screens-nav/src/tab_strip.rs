//! The strip of the rooms open in tabs, above the room (the Room tabs mod). Only a view: the app
//! keeps the tabs, and does what the messages ask.
//!
//! The tabs share the width. When their names would no longer read, they show only their avatar,
//! and only the one shown keeps its close button. The strip scrolls when even that does not fit: the
//! tab shown comes into view when it changes, then the user scrolls freely.

use core_api::{MxcUri, RoomId};
use iced::alignment::Vertical;
use iced::widget::scrollable::{Direction, Scrollbar};
use iced::widget::tooltip::Position;
use iced::widget::{Row, Space, button, container, mouse_area, responsive, row, scrollable};
use iced::{Border, Element, Length, Padding};

use crate::screens::extras::streamer;
use crate::t;
use crate::theme::{self, fonts};
use crate::widgets::accessible;
use crate::widgets::avatar::Avatar;
use crate::widgets::badge::{self, Kind};
use crate::widgets::ellipsis::ellipsis;
use crate::widgets::icon::{Icon, icon_button_labelled};
use crate::widgets::motion;
use crate::widgets::reveal::reveal;
use crate::widgets::tooltip::user_tooltip;

/// Height of the strip, in logical pixels.
pub const HEIGHT: f32 = 44.0;
/// Height of a tab.
const TAB_HEIGHT: f32 = 36.0;
/// The widest a tab gets.
const WIDEST: f32 = 220.0;
/// The narrowest a tab with its name gets.
const NAMED: f32 = 120.0;
/// Width of a tab that shows only its avatar.
const COMPACT: f32 = 48.0;
/// Width of the shown tab when the tabs show only their avatar: it keeps its close button.
const COMPACT_SHOWN: f32 = 80.0;
const AVATAR: f32 = 20.0;
const CLOSE: f32 = 14.0;

/// What a tab shows.
#[derive(Clone, Copy)]
pub struct Tab<'a> {
    pub room: &'a RoomId,
    /// The name of the room, `None` while it is not known.
    pub name: Option<&'a str>,
    pub avatar: Option<&'a MxcUri>,
    pub unread: u64,
    pub highlights: u64,
    /// The user flagged the room unread.
    pub marked_unread: bool,
}

/// What the strip and its shortcuts ask for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    /// Shows the tab of the room.
    Show(RoomId),
    /// Closes the tab of the room.
    Close(RoomId),
    /// Closes the tab shown.
    CloseShown,
    /// Shows the next (`true`) or the previous tab, round the strip.
    Step(bool),
    /// Shows the tab at this place, from 1. The last one is 9, as in the browsers.
    Nth(usize),
}

/// The strip of `tabs`, which takes no height without a tab. `shown` is the index of the tab shown.
pub fn view<'a>(tabs: Vec<Tab<'a>>, shown: Option<usize>) -> Element<'a, Message> {
    if tabs.is_empty() {
        // Not a void element, which `Column` skips: the ones after it would move.
        return Space::new().width(Length::Fill).into();
    }
    let tokens = theme::active();
    let gap = tokens.space.x1;
    let side = tokens.space.x2;
    let strip = responsive(move |size| {
        let named = named_width(tabs.len(), size.width - 2.0 * side, gap);
        let room = shown.and_then(|index| tabs.get(index));
        let room = room.map(|tab| tab.room.as_str().to_owned());
        let tabs = tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| tab_view(*tab, shown == Some(index), named));
        let strip = Row::with_children(tabs)
            .spacing(gap)
            .padding([0.0, side])
            .height(HEIGHT)
            .align_y(Vertical::Center);
        if named.is_some() {
            strip.into()
        } else {
            let strip = scrollable(strip)
                .direction(Direction::Horizontal(
                    Scrollbar::new().width(3).scroller_width(3),
                ))
                .width(Length::Fill);
            // From one side space before the tab to one after.
            let start = shown.unwrap_or(0) as f32 * (COMPACT + gap);
            let end = start + 2.0 * side + COMPACT_SHOWN;
            reveal(strip, room.map(|room| (room, start..end)))
        }
    });
    let background = tokens.colors.bg_canvas_default;
    container(strip)
        .width(Length::Fill)
        .height(HEIGHT)
        .style(move |_| container::Style {
            background: Some(background.into()),
            ..container::Style::default()
        })
        .into()
}

/// The width of each of `count` tabs in `available`, `None` when their names would not read.
fn named_width(count: usize, available: f32, gap: f32) -> Option<f32> {
    let count = count.max(1) as f32;
    let width = (available - gap * (count - 1.0)) / count;
    (width >= NAMED).then(|| width.min(WIDEST))
}

/// One tab, `named` wide, or with only its avatar.
fn tab_view<'a>(tab: Tab<'a>, shown: bool, named: Option<f32>) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let name = match tab.name {
        Some(name) => streamer::name(name).into_owned(),
        None => t!("mod-room-tabs-unnamed"),
    };
    let unread = tab.unread > 0 || tab.highlights > 0 || tab.marked_unread;

    let avatar: Element<'a, Message> = Avatar::new(tab.room.as_str(), tab.name)
        .mxc(tab.avatar)
        .size(AVATAR)
        .view();
    let mut face = row![avatar]
        .spacing(tokens.space.x2)
        .align_y(Vertical::Center);
    if named.is_some() {
        let weight = if unread || shown {
            fonts::weight(tokens.font.weight_semibold)
        } else {
            fonts::text_font()
        };
        let colour = if unread || shown {
            colors.text_primary
        } else {
            colors.text_secondary
        };
        let title = ellipsis(name.as_str())
            .emoji()
            .size(tokens.font.size_body_sm)
            .font(weight)
            .color(colour);
        face = face.push(title);
        if tab.highlights > 0 {
            face = face.push(badge::badge(count(tab.highlights), Kind::Mention));
        } else if tab.unread > 0 {
            face = face.push(badge::badge(count(tab.unread), Kind::Highlight));
        } else if tab.marked_unread {
            face = face.push(badge::unread_dot());
        }
    } else if tab.highlights > 0 {
        face = face.spacing(tokens.space.x1);
        face = face.push(badge::dot(Kind::Mention));
    } else if unread {
        face = face.spacing(tokens.space.x1);
        face = face.push(badge::unread_dot());
    }

    let text_color = colors.text_primary;
    let open = button(
        container(face)
            .height(Length::Fill)
            .align_y(Vertical::Center),
    )
    .on_press(Message::Show(tab.room.clone()))
    .padding(Padding::ZERO.left(tokens.space.x2).right(tokens.space.x1))
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_: &iced::Theme, _| button::Style {
        background: None,
        text_color,
        ..button::Style::default()
    });
    let open = accessible::labelled(open, &label(&name, tab, shown));
    let open = user_tooltip(open, &name, Position::Bottom);

    let mut content = row![open].align_y(Vertical::Center);
    if named.is_some() || shown {
        content = content.push(icon_button_labelled(
            Icon::Close,
            CLOSE,
            Some(Message::Close(tab.room.clone())),
            &t!("mod-room-tabs-close-named", name = name.as_str()),
        ));
    }
    let width = match named {
        Some(width) => width,
        None if shown => COMPACT_SHOWN,
        None => COMPACT,
    };
    let radius = tokens.radius.md;
    let edge = if shown {
        colors.border_interactive_secondary
    } else {
        colors.transparent
    };
    let content = container(content)
        .width(width)
        .height(TAB_HEIGHT)
        .style(move |_| container::Style {
            border: Border {
                color: edge,
                width: 1.0,
                radius: radius.into(),
            },
            ..container::Style::default()
        });
    let rest = if shown {
        colors.bg_action_tertiary_selected
    } else {
        colors.transparent
    };
    let content = motion::hover_bg(content, rest, colors.bg_action_tertiary_hovered, radius);
    mouse_area(content)
        .on_middle_press(Message::Close(tab.room.clone()))
        .into()
}

/// The accessible name of a tab: the room, what is unread, and whether it is the tab shown.
fn label(name: &str, tab: Tab<'_>, shown: bool) -> String {
    let label = if tab.highlights > 0 || tab.unread > 0 {
        // Mentions are part of the unread messages, but not of a muted room's count.
        let count = tab.unread.max(tab.highlights);
        t!("mod-room-tabs-unread-named", name = name, count = count)
    } else if tab.marked_unread {
        t!("mod-room-tabs-marked-named", name = name)
    } else {
        name.to_owned()
    };
    if shown {
        t!("mod-room-tabs-shown-named", name = label.as_str())
    } else {
        label
    }
}

/// A count as the badges take it.
fn count(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::avatar::set_streamer_mode;

    fn tab<'a>(room: &'a RoomId, name: &'a str) -> Tab<'a> {
        Tab {
            room,
            name: Some(name),
            avatar: None,
            unread: 0,
            highlights: 0,
            marked_unread: false,
        }
    }

    #[test]
    fn tabs_share_the_width_until_their_names_would_not_read() {
        assert_eq!(named_width(1, 1000.0, 4.0), Some(WIDEST));
        assert_eq!(named_width(5, 1016.0, 4.0), Some(200.0));
        assert_eq!(named_width(10, 600.0, 4.0), None);
        assert_eq!(named_width(0, 0.0, 4.0), None);
    }

    #[test]
    fn a_tab_says_what_is_unread_and_that_it_is_shown() {
        let room = RoomId::from("!design:lattice.test");
        let mut tab = tab(&room, "Design");
        assert_eq!(label("Design", tab, false), "Design");
        assert_eq!(label("Design", tab, true), "Design, tab shown");
        tab.marked_unread = true;
        assert_eq!(label("Design", tab, false), "Design, unread");
        tab.unread = 3;
        assert_eq!(label("Design", tab, false), "Design, 3 unread messages");
    }

    #[test]
    fn a_click_shows_a_tab() {
        let rooms = [RoomId::from("!a:x"), RoomId::from("!b:x")];
        let tabs = vec![tab(&rooms[0], "Alpha"), tab(&rooms[1], "Beta")];
        let mut sim = iced_test::simulator(view(tabs, Some(0)));
        sim.click("Beta").expect("the tab is drawn");
        assert_eq!(
            sim.into_messages().collect::<Vec<_>>(),
            [Message::Show(rooms[1].clone())]
        );
    }

    /// The rooms of `tabs` that a middle click `x` from the left closes.
    fn middle_click(sim: &mut iced_test::Simulator<'_, Message>, x: f32) {
        sim.point_at(iced::Point::new(x, HEIGHT / 2.0));
        let button = iced::mouse::Button::Middle;
        let press = iced::mouse::Event::ButtonPressed(button);
        let _ = sim.simulate([iced::Event::Mouse(press)]);
    }

    #[test]
    fn the_tab_shown_is_in_view_when_the_strip_scrolls() {
        let rooms: Vec<RoomId> = (0..10).map(|i| RoomId::from(format!("!{i}:x"))).collect();
        for (shown, x) in [(Some(9), 270.0), (Some(0), 30.0), (None, 30.0)] {
            let tabs = rooms.iter().map(|room| tab(room, "Room")).collect();
            let size = iced::Size::new(300.0, 100.0);
            let settings = iced::Settings::default();
            let mut sim = iced_test::Simulator::with_size(settings, size, view(tabs, shown));
            middle_click(&mut sim, x);
            assert_eq!(
                sim.into_messages().collect::<Vec<_>>(),
                [Message::Close(rooms[shown.unwrap_or(0)].clone())]
            );
        }
    }

    #[test]
    fn streamer_mode_masks_the_names() {
        let room = RoomId::from("!a:x");
        set_streamer_mode(true);
        {
            let mut sim = iced_test::simulator(view(vec![tab(&room, "Divorce")], None));
            assert!(sim.find("Divorce").is_err(), "the name is hidden");
            assert!(sim.find(streamer::MASK).is_ok(), "the name is masked");
        }
        set_streamer_mode(false);
    }
}
