//! Header of the room list (6.3a2): the filter chips, the notifications bell, a sort menu and a
//! compose menu. The state (the query, which menu is open) belongs to the screen; this file draws
//! it and maps each click to a screen message.
//!
//! The chips scroll sideways when they do not fit, so the bell, the sort and compose menus stay
//! visible.

use iced::widget::{Row, row, scrollable};
use iced::{Alignment, Element, Length};
use lattice_core::api::rooms::{RoomListFilter, RoomListQuery, RoomSort};

use super::{Intent, Message};
use crate::t;
use crate::theme;
use crate::widgets::button::{self, Kind, Size};
use crate::widgets::icon::{self, Icon};
use crate::widgets::menu::{self, Item, Menu};
use crate::widgets::tooltip::{self, Position};

/// Side of the bell icon, in logical pixels.
const ICON_SIZE: f32 = 16.0;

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
            let label = filter_label(filter);
            let message = Some(Message::Filter(filter));
            // The selected chip is filled; a second click on it clears the filter (see update).
            if query.filter == filter {
                button::sized(Kind::Primary, &label, message, Size::Small).into()
            } else {
                button::sized(Kind::Secondary, &label, message, Size::Small).into()
            }
        })
        .collect();
    let chips = scrollable(
        Row::with_children(chips)
            .spacing(tokens.space.x1)
            .align_y(Alignment::Center),
    )
    .direction(scrollable::Direction::Horizontal(
        scrollable::Scrollbar::default(),
    ))
    .width(Length::Fill);

    let bell = icon::icon_button_labelled(
        Icon::Notifications,
        ICON_SIZE,
        Some(Message::OpenNotifications),
        &t!("w11-notif-title"),
    );

    let sort = menu::menu_button(
        button::secondary(
            &t!("w6-room-list-sort"),
            Some(Message::SortMenu(!sort_open)),
        ),
        sort_menu(query.sort),
        sort_open,
        true,
        Message::SortMenu,
    );

    let compose = tooltip::tooltip(
        menu::menu_button(
            button::primary("+", Some(Message::ComposeMenu(!compose_open))),
            compose_menu(),
            compose_open,
            true,
            Message::ComposeMenu,
        ),
        &t!("w6-room-list-compose"),
        Position::Bottom,
    );

    row![chips, bell, sort, compose]
        .spacing(tokens.space.x2)
        .padding([tokens.space.x2, tokens.space.x3])
        .align_y(Alignment::Center)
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
