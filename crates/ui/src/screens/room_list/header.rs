//! Header of the room list (6.3a2): a row of icon buttons (the notifications bell, a room
//! options menu, a compose menu), then the filter chips. The chips wrap onto a new line when
//! they do not fit, so all of them stay visible. The state (the query, which menu is open)
//! belongs to the screen; this file draws it and maps each click to a screen message.

use iced::widget::button::{self, Status};
use iced::widget::{Space, button as button_widget, column, container, row, text};
use iced::{Background, Border, Element, Length, Padding};
use lattice_core::api::rooms::{RoomListFilter, RoomListQuery, RoomSort};

use super::{Intent, Message};
use crate::t;
use crate::theme::{self, fonts};
use crate::widgets::accessible;
use crate::widgets::icon::{Icon, IconButtonSize, round_icon_button, round_icon_button_labelled};
use crate::widgets::menu::{self, Item, Menu};
use crate::widgets::tooltip::{self, Position};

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

/// Renders the header for `query`. `sort_open` and `compose_open` say which menus are shown.
pub fn view<'a>(
    query: &RoomListQuery,
    sort_open: bool,
    compose_open: bool,
) -> Element<'a, Message> {
    let tokens = theme::active();

    let chips: Vec<Element<'a, Message>> = FILTERS
        .iter()
        .map(|&filter| {
            // The selected chip is filled; a second click on it clears the filter (see update).
            chip(
                &filter_label(filter),
                query.filter == filter,
                Message::Filter(filter),
            )
        })
        .collect();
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

    let bell = round_icon_button_labelled(
        Icon::Notifications,
        IconButtonSize::Medium,
        Some(Message::OpenNotifications),
        &t!("w11-notif-title"),
        Position::Bottom,
    );

    let sort_label = t!("w11-room-list-options");
    let sort = tooltip::tooltip(
        accessible::labelled(
            menu::menu_button(
                round_icon_button(
                    Icon::OverflowHorizontal,
                    IconButtonSize::Medium,
                    Some(Message::SortMenu(!sort_open)),
                ),
                sort_menu(query.sort),
                sort_open,
                true,
                Message::SortMenu,
            ),
            &sort_label,
        ),
        &sort_label,
        Position::Bottom,
    );

    let compose_label = t!("w6-room-list-compose");
    let compose = tooltip::tooltip(
        accessible::labelled(
            menu::menu_button(
                round_icon_button(
                    Icon::Plus,
                    IconButtonSize::Medium,
                    Some(Message::ComposeMenu(!compose_open)),
                ),
                compose_menu(),
                compose_open,
                true,
                Message::ComposeMenu,
            ),
            &compose_label,
        ),
        &compose_label,
        Position::Bottom,
    );

    let buttons = row![Space::new().width(Length::Fill), bell, sort, compose]
        .spacing(tokens.space.x2)
        .padding(Padding {
            top: tokens.space.x3,
            right: tokens.space.x4,
            bottom: tokens.space.x2,
            left: tokens.space.x3,
        })
        .align_y(iced::Alignment::Center);

    column![buttons, chips].into()
}

/// One filter chip (Compound's ChatFilter): a pill with a 1 px outline. The selected chip is
/// filled with the primary action colour and has no outline; a hovered one is filled with the
/// tertiary hover colour.
fn chip<'a>(label: &str, selected: bool, on_press: Message) -> Element<'a, Message> {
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
