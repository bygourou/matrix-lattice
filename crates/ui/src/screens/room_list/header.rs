//! Header of the room list (6.3a2): a row of icon buttons (the notifications bell, a room
//! options menu, a compose menu), then the filter chips. The chips wrap onto a new line when
//! they do not fit, so all of them stay visible. The state (the query, which menu is open)
//! belongs to the screen; this file draws it and maps each click to a screen message.

use iced::widget::button::{self, Status};
use iced::widget::{Button, Space, button as button_widget, column, container, row, text};
use iced::{Background, Border, Element, Length, Padding};
use lattice_core::api::rooms::{RoomListFilter, RoomListQuery, RoomSort};

use super::{Intent, Message};
use crate::app;
use crate::t;
use crate::theme::{self, fonts};
use crate::widgets::accessible;
use crate::widgets::icon::{self, Icon};
use crate::widgets::menu::{self, Item, Menu};
use crate::widgets::tooltip::{self, Position};

/// Side of the hit area of an icon button, in logical pixels.
const BUTTON_SIZE: f32 = 32.0;

/// Side of the icon of an icon button, in logical pixels.
const ICON_SIZE: f32 = 20.0;

/// The filter chips, in the order they are drawn.
pub const FILTERS: [RoomListFilter; 7] = [
    RoomListFilter::Unread,
    RoomListFilter::People,
    RoomListFilter::Rooms,
    RoomListFilter::Favourites,
    RoomListFilter::Mentions,
    RoomListFilter::Invites,
    RoomListFilter::LowPriority,
];

/// The label of a filter chip.
fn filter_label(filter: RoomListFilter) -> String {
    match filter {
        RoomListFilter::All => t!("w6-room-list-filter-all"),
        RoomListFilter::Unread => t!("w6-room-list-filter-unread"),
        RoomListFilter::People => t!("w6-room-list-filter-people"),
        RoomListFilter::Rooms => t!("w6-room-list-filter-rooms"),
        RoomListFilter::Favourites => t!("w6-room-list-filter-favourites"),
        RoomListFilter::Mentions => t!("w6-room-list-filter-mentions"),
        RoomListFilter::Invites => t!("w6-room-list-filter-invites"),
        RoomListFilter::LowPriority => t!("w6-room-list-filter-low-priority"),
    }
}

/// The filters whose chips are drawn, in order: [`FILTERS`] without the `hidden` ones. The active
/// filter is kept even when hidden, so the user can still clear it.
pub fn visible_filters(query: &RoomListQuery, hidden: &[RoomListFilter]) -> Vec<RoomListFilter> {
    FILTERS
        .into_iter()
        .filter(|filter| query.filter == *filter || !hidden.contains(filter))
        .collect()
}

/// Renders the header for `query`. `sort_open` and `compose_open` say which menus are shown.
/// `hidden` filters are not drawn (see [`visible_filters`]); `extra_chips` join the chip row
/// after the filter chips.
pub fn view<'a>(
    query: &RoomListQuery,
    sort_open: bool,
    compose_open: bool,
    hidden: &[RoomListFilter],
    extra_chips: Vec<Element<'a, app::Message>>,
) -> Element<'a, app::Message> {
    let tokens = theme::active();

    let mut chips: Vec<Element<'a, app::Message>> = visible_filters(query, hidden)
        .into_iter()
        .map(|filter| {
            // The selected chip is filled; a second click on it clears the filter (see update).
            chip(
                &filter_label(filter),
                query.filter == filter,
                Message::Filter(filter),
            )
            .map(app::Message::RoomList)
        })
        .collect();
    chips.extend(extra_chips);
    let chips = container(
        row(chips)
            .spacing(tokens.space.x2)
            .align_y(iced::Alignment::Center)
            .width(Length::Fill)
            .wrap()
            .vertical_spacing(tokens.space.x2),
    )
    .padding(Padding {
        top: 0.0,
        right: tokens.space.x4,
        bottom: tokens.space.x5,
        left: tokens.space.x3,
    })
    .width(Length::Fill);

    let bell = labelled(
        icon_button(Icon::Notifications, Some(Message::OpenNotifications)).into(),
        &t!("w11-notif-title"),
    );

    let sort = labelled(
        menu::menu_button(
            icon_button(
                Icon::OverflowHorizontal,
                Some(Message::SortMenu(!sort_open)),
            ),
            sort_menu(query.sort),
            sort_open,
            true,
            Message::SortMenu,
        ),
        &t!("w11-room-list-options"),
    );

    let compose = labelled(
        menu::menu_button(
            icon_button(Icon::Plus, Some(Message::ComposeMenu(!compose_open))),
            compose_menu(),
            compose_open,
            true,
            Message::ComposeMenu,
        ),
        &t!("w6-room-list-compose"),
    );

    let buttons: Element<'a, Message> = row![Space::new().width(Length::Fill), bell, sort, compose]
        .spacing(tokens.space.x2)
        .padding(Padding {
            top: tokens.space.x3,
            right: tokens.space.x4,
            bottom: tokens.space.x2,
            left: tokens.space.x3,
        })
        .align_y(iced::Alignment::Center)
        .into();

    column![buttons.map(app::Message::RoomList), chips].into()
}

/// One filter chip (Compound's ChatFilter): a pill with a 1 px outline. The selected chip is
/// filled with the primary action colour and has no outline; a hovered one is filled with the
/// tertiary hover colour. `on_press` is the message of a click, whatever the screen.
pub fn chip<'a, M: Clone + 'a>(label: &str, selected: bool, on_press: M) -> Element<'a, M> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let ink = if selected {
        colors.text_on_solid_primary
    } else {
        colors.text_primary
    };
    let outline = if selected {
        colors.transparent
    } else {
        colors.border_interactive_secondary
    };
    let filled = colors.bg_action_primary_rest;
    let hovered = colors.bg_action_tertiary_hovered;
    let pressed = colors.bg_action_tertiary_selected;
    let radius = tokens.radius.full;
    let label = text(label.to_owned())
        .size(tokens.font.size_body_sm)
        .font(fonts::weight(tokens.font.weight_medium))
        .color(ink);
    button_widget(label)
        .padding([tokens.space.x1, tokens.space.x3])
        .on_press(on_press)
        .style(move |_, status: Status| {
            let background = if selected {
                Some(filled)
            } else {
                match status {
                    Status::Hovered => Some(hovered),
                    Status::Pressed => Some(pressed),
                    Status::Active | Status::Disabled => None,
                }
            };
            button::Style {
                background: background.map(Background::Color),
                text_color: ink,
                border: Border {
                    color: outline,
                    width: 1.0,
                    radius: radius.into(),
                },
                ..button::Style::default()
            }
        })
        .into()
}

/// An icon button of the header (Element's icon button): a [`BUTTON_SIZE`] square hit area, the
/// icon in `icon_secondary`, a round transparent background that fills with the tertiary hover
/// colour on hover and the selected one on press, no border. It is a [`Button`] so it can be the
/// trigger of a menu.
fn icon_button<'a>(icon: Icon, on_press: Option<Message>) -> Button<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let glyph = colors.icon_secondary;
    let hovered = colors.bg_action_tertiary_hovered;
    let pressed = colors.bg_action_tertiary_selected;
    let radius = tokens.radius.full;
    button_widget(container(icon::icon(icon, ICON_SIZE, glyph)).center(Length::Fill))
        .width(BUTTON_SIZE)
        .height(BUTTON_SIZE)
        .padding(0)
        .on_press_maybe(on_press)
        .style(move |_, status: Status| {
            let background = match status {
                Status::Hovered => Some(Background::Color(hovered)),
                Status::Pressed => Some(Background::Color(pressed)),
                Status::Active | Status::Disabled => None,
            };
            button::Style {
                background,
                text_color: glyph,
                border: Border {
                    radius: radius.into(),
                    ..Border::default()
                },
                ..button::Style::default()
            }
        })
}

/// `content` with the accessible name `label`, and the label as its tooltip below it.
fn labelled<'a>(content: Element<'a, Message>, label: &str) -> Element<'a, Message> {
    tooltip::tooltip(
        accessible::labelled(content, label),
        label,
        Position::Bottom,
    )
}

/// The entries of the sort menu. The current sort is marked with a check.
fn sort_menu(current: RoomSort) -> Menu<Message> {
    let entry = |label: String, sort: RoomSort| Item::Action {
        label,
        icon: (current == sort).then_some(Icon::Check),
        on_select: Some(Message::Sort(sort)),
        destructive: false,
    };
    Menu::new(vec![
        entry(t!("w6-room-list-sort-activity"), RoomSort::Activity),
        entry(t!("w6-room-list-sort-name"), RoomSort::Name),
    ])
}

/// The entries of the compose menu.
fn compose_menu() -> Menu<Message> {
    let entry = |label: String, intent: Intent| Item::Action {
        label,
        icon: None,
        on_select: Some(Message::Compose(intent)),
        destructive: false,
    };
    Menu::new(vec![
        entry(t!("w6-room-list-compose-start-chat"), Intent::StartChat),
        entry(t!("w6-room-list-compose-new-room"), Intent::NewRoom),
        entry(t!("w6-room-list-compose-explore"), Intent::ExploreRooms),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_filters_are_not_drawn() {
        let query = RoomListQuery::default();
        let hidden = [RoomListFilter::People, RoomListFilter::Mentions];
        let visible = visible_filters(&query, &hidden);
        assert_eq!(visible.len(), FILTERS.len() - 2);
        assert!(!visible.contains(&RoomListFilter::People));
        assert!(!visible.contains(&RoomListFilter::Mentions));
        assert_eq!(visible_filters(&query, &[]), FILTERS.to_vec());
    }

    #[test]
    fn active_hidden_filter_is_still_drawn() {
        let query = RoomListQuery {
            filter: RoomListFilter::Mentions,
            ..RoomListQuery::default()
        };
        let visible = visible_filters(&query, &[RoomListFilter::Mentions]);
        assert!(visible.contains(&RoomListFilter::Mentions));
        assert_eq!(visible.len(), FILTERS.len());
    }
}
