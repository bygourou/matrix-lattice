//! The pinned rooms of the space bar (W10.4b): one square button per pinned room, below the
//! spaces, in pin order, with its unread badge on the corner and its name as tooltip. Shown only
//! while the PinRooms feature is on and a room is pinned. Colours, spacing and the avatar size come
//! from the active tokens; only the divider has its own size. Avatar images are not loaded, as
//! for the spaces (initials only).

use core_api::FeatureId;
use core_api::extras::PinnedRoom;
use iced::alignment::{Horizontal, Vertical};
use iced::widget::button::{self, Status};
use iced::widget::{Space, button as button_widget, column, container, stack};
use iced::{Background, Border, Element, Length};

use super::{Message, State, streamer};
use crate::theme;
use crate::widgets::avatar::{self, Avatar};
use crate::widgets::badge::{self, Kind};
use crate::widgets::button as action;
use crate::widgets::tooltip::{self, Position};

/// Width of the divider between the spaces and the pinned rooms, in logical pixels.
const DIVIDER_WIDTH: f32 = 24.0;

/// Height of the divider, in logical pixels.
const DIVIDER_HEIGHT: f32 = 1.0;

/// Renders the pinned rooms as a column under a divider, centred. `None` when the PinRooms
/// feature is off or no room is pinned: the space bar then shows nothing.
pub fn view(state: &State) -> Option<Element<'_, Message>> {
    if !state.is_enabled(FeatureId::PinRooms) || state.pinned_rooms().is_empty() {
        return None;
    }
    let tokens = theme::active();
    let divider_colour = tokens.colors.border_disabled;
    let divider =
        container(Space::new().width(DIVIDER_WIDTH).height(DIVIDER_HEIGHT)).style(move |_| {
            container::Style {
                background: Some(Background::Color(divider_colour)),
                ..container::Style::default()
            }
        });
    let mut items: Vec<Element<'_, Message>> = vec![divider.into()];
    items.extend(state.pinned_rooms().iter().map(room_button));
    Some(
        column(items)
            .spacing(tokens.space.x2)
            .width(Length::Fill)
            .align_x(Horizontal::Center)
            .into(),
    )
}

/// One pinned room: its square avatar with the badge on its corner, as a button that opens the
/// room. Its name is the tooltip and the accessible name.
fn room_button(room: &PinnedRoom) -> Element<'_, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let hovered_background = colors.bg_action_tertiary_hovered;
    let pressed_background = colors.bg_subtle_primary;
    let radius = tokens.radius.md;
    let avatar: Element<'_, Message> = Avatar::new(room.room.as_str(), Some(&room.name))
        .mxc(room.avatar.as_ref())
        .size(avatar::MD)
        .square()
        .view();
    let content: Element<'_, Message> = match badge_for(room) {
        Some(badge) => {
            let corner = container(badge)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Horizontal::Right)
                .align_y(Vertical::Top);
            stack([avatar, corner.into()]).into()
        }
        None => avatar,
    };
    let button = button_widget(content)
        .padding(tokens.space.x1)
        .on_press(Message::OpenPinnedRoom(room.room.clone()))
        .style(move |_: &iced::Theme, status: Status| {
            let background = match status {
                Status::Pressed => Some(pressed_background),
                Status::Hovered => Some(hovered_background),
                Status::Active | Status::Disabled => None,
            };
            button::Style {
                background: background.map(Background::Color),
                border: Border {
                    radius: radius.into(),
                    ..Border::default()
                },
                ..button::Style::default()
            }
        });
    let name = streamer::name(&room.name);
    let button = action::labelled(button, &name);
    tooltip::tooltip(button, &name, Position::Right)
}

/// The badge of a pinned room: the highlight count when there are mentions, else the unread
/// count, else none.
fn badge_for(room: &PinnedRoom) -> Option<Element<'_, Message>> {
    if room.highlight_count > 0 {
        Some(badge::badge(count(room.highlight_count), Kind::Mention))
    } else if room.unread_count > 0 {
        Some(badge::badge(count(room.unread_count), Kind::Highlight))
    } else {
        None
    }
}

/// A count as the badges take it: saturates at `u32::MAX`.
fn count(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}
