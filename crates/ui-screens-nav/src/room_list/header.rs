//! Header of the room list (6.3a2, as Element's room list top): a search field-looking button
//! that opens the quick switcher, then a title row (the selected space's name, then the
//! notifications bell, a room options menu and a compose menu), then the filter chips. The chips
//! take one row: collapsed, the first ones and the active one are drawn, then a chevron button
//! shows them all (and hides them again). The state (the query, which menu is open, whether the
//! chips are expanded) belongs to the screen; this file draws it and maps each click to a screen
//! message.

use crate::theme::fonts::text;
use core_api::rooms::{RoomListFilter, RoomListQuery, RoomSort};
use iced::widget::button::{self, Status};
use iced::widget::{Space, button as button_widget, column, container, row};
use iced::{Background, Border, Element, Length, Padding};

use super::{Intent, MenuItem, Message};
use crate::keymap::{self, Action};
use crate::model::AppRequest;
use crate::screens::extras::streamer;
use crate::screens::room_list;
use crate::t;
use crate::theme::{self, fonts};
use crate::widgets::accessible;
use crate::widgets::ellipsis::ellipsis;
use crate::widgets::icon::{
    self, Icon, IconButtonSize, round_icon_button, round_icon_button_labelled,
};
use crate::widgets::menu::{self, Item, Menu};
use crate::widgets::tooltip::{self, Position};

/// Side of the search button's icon, in logical pixels.
const SEARCH_ICON_SIZE: f32 = 16.0;

/// How many filter chips the row shows while collapsed (the active one is shown too).
const COLLAPSED_FILTERS: usize = 3;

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

/// Whether the chip row can be collapsed: more chips are drawn than fit the collapsed row.
pub fn collapsible(query: &RoomListQuery, hidden: &[RoomListFilter]) -> bool {
    visible_filters(query, hidden).len() > COLLAPSED_FILTERS
}

/// The filters whose chips are drawn in the row. Expanded, that is [`visible_filters`]. Collapsed,
/// it is the first [`COLLAPSED_FILTERS`] of them, plus the active filter when it is further down,
/// so the user always sees which filter is on.
pub fn shown_filters(
    query: &RoomListQuery,
    hidden: &[RoomListFilter],
    expanded: bool,
) -> Vec<RoomListFilter> {
    let visible = visible_filters(query, hidden);
    if expanded {
        return visible;
    }
    // An active filter past the first ones takes the last collapsed slot, so the row stays one
    // line: the first chips, then the active one.
    let active_hidden = visible
        .iter()
        .skip(COLLAPSED_FILTERS)
        .any(|filter| query.filter == *filter);
    let leading = if active_hidden {
        COLLAPSED_FILTERS - 1
    } else {
        COLLAPSED_FILTERS
    };
    visible
        .iter()
        .enumerate()
        .filter(|(index, filter)| {
            *index < leading || (active_hidden && *index >= leading && query.filter == **filter)
        })
        .map(|(_, filter)| *filter)
        .collect()
}

/// What the Room folders & labels mod adds to the header. Nothing while it is off.
#[derive(Default)]
pub struct Folders<'a> {
    /// The row of the folders, above the chips.
    pub(super) row: Option<Element<'a, Message>>,
    /// The last entry of the options menu.
    pub(super) edit: Option<MenuItem>,
    /// The last entry of the compose menu.
    pub(super) new: Option<MenuItem>,
}

/// Renders the header for `query`. `sort_open` and `compose_open` say which menus are shown.
/// `hidden` filters are not drawn (see [`visible_filters`]); `expanded` says whether all the
/// chips are drawn (see [`shown_filters`]), and when the row can collapse a chevron button
/// toggles it. `folders` is what [`Folders`] says. `extra_chips` join the chip row after the filter chips. `title` is the name of the
/// selected space, "Home" when none is.
pub fn view<'a>(
    query: &RoomListQuery,
    sort_open: bool,
    compose_open: bool,
    hidden: &[RoomListFilter],
    expanded: bool,
    folders: Folders<'a>,
    extra_chips: Vec<Element<'a, room_list::Message>>,
    title: String,
) -> Element<'a, room_list::Message> {
    let tokens = theme::active();

    let mut chips: Vec<Element<'a, room_list::Message>> = shown_filters(query, hidden, expanded)
        .into_iter()
        .map(|filter| {
            // The selected chip is filled; a second click on it clears the filter (see update).
            chip(
                &filter_label(filter),
                query.filter == filter,
                Message::Filter(filter),
            )
        })
        .collect();
    chips.extend(extra_chips);
    if collapsible(query, hidden) {
        let (icon, label) = if expanded {
            (Icon::ChevronUp, t!("w11-room-list-filters-hide"))
        } else {
            (Icon::ChevronDown, t!("w11-room-list-filters-show"))
        };
        chips.push(round_icon_button_labelled(
            icon,
            IconButtonSize::Small,
            Some(Message::FiltersExpanded(!expanded)),
            &label,
            Position::Bottom,
        ));
    }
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

    // An open menu is drawn without its tooltip: the bubble would cover the menu.
    let sort_label = t!("w11-room-list-options");
    let sort_trigger = accessible::labelled(
        menu::menu_button(
            round_icon_button(
                Icon::OverflowHorizontal,
                IconButtonSize::Medium,
                Some(Message::SortMenu(!sort_open)),
            ),
            sort_menu(query.sort, folders.edit),
            sort_open,
            true,
            Message::SortMenu,
        ),
        &sort_label,
    );
    let sort = if sort_open {
        sort_trigger
    } else {
        tooltip::tooltip(sort_trigger, &sort_label, Position::Bottom)
    };

    let compose_label = t!("w6-room-list-compose");
    let compose_trigger = accessible::labelled(
        menu::menu_button(
            round_icon_button(
                Icon::Plus,
                IconButtonSize::Medium,
                Some(Message::ComposeMenu(!compose_open)),
            ),
            compose_menu(folders.new),
            compose_open,
            true,
            Message::ComposeMenu,
        ),
        &compose_label,
    );
    let compose = if compose_open {
        compose_trigger
    } else {
        tooltip::tooltip(compose_trigger, &compose_label, Position::Bottom)
    };

    let title = ellipsis(streamer::name(&title).into_owned())
        .size(tokens.font.size_heading_sm)
        .font(fonts::weight(tokens.font.weight_semibold))
        .color(tokens.colors.text_primary);
    let title_row: Element<'a, Message> = row![title, bell, sort, compose]
        .spacing(tokens.space.x2)
        .padding(Padding {
            top: tokens.space.x2,
            right: tokens.space.x4,
            bottom: tokens.space.x2,
            left: tokens.space.x3,
        })
        .align_y(iced::Alignment::Center)
        .into();

    let search = container(search_button())
        .padding(Padding {
            top: tokens.space.x3,
            right: tokens.space.x4,
            bottom: 0.0,
            left: tokens.space.x3,
        })
        .width(Length::Fill);

    column![search, title_row].push(folders.row).push(chips).into()
}

/// The search row's button: a field-looking button with the shortcut of the quick switcher
/// (Ctrl+K, from the keymap). It opens the quick switcher.
fn search_button<'a>() -> Element<'a, room_list::Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let shortcut = keymap::defaults()
        .iter()
        .find(|binding| binding.action == Action::FilterRooms)
        .map(|binding| keymap::combo_text(binding.keys))
        .unwrap_or_default();
    let content = row![
        icon::icon::<room_list::Message>(Icon::Search, SEARCH_ICON_SIZE, colors.icon_secondary),
        text(t!("w11-room-list-search"))
            .size(tokens.font.size_body_md)
            .color(colors.text_secondary),
        Space::new().width(Length::Fill),
        text(shortcut)
            .size(tokens.font.size_body_sm)
            .color(colors.text_secondary),
    ]
    .spacing(tokens.space.x2)
    .align_y(iced::Alignment::Center);
    let background = colors.bg_canvas_default;
    let outline = colors.border_interactive_secondary;
    let outline_hovered = colors.border_interactive_hovered;
    let radius = tokens.radius.md;
    button_widget(content)
        .width(Length::Fill)
        .padding([tokens.space.x2, tokens.space.x3])
        .on_press(room_list::Message::App(AppRequest::OpenQuickSwitcher))
        .style(move |_, status: Status| {
            let border = match status {
                Status::Hovered | Status::Pressed => outline_hovered,
                Status::Active | Status::Disabled => outline,
            };
            button::Style {
                background: Some(Background::Color(background)),
                border: Border {
                    color: border,
                    width: 1.0,
                    radius: radius.into(),
                },
                ..button::Style::default()
            }
        })
        .into()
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
    let label = text(label.to_owned())
        .size(tokens.font.size_body_sm)
        .font(fonts::weight(tokens.font.weight_medium))
        .color(ink);
    pill(label, selected, on_press)
}

/// The shape of [`chip`], around any content.
pub(super) fn pill<'a, M: Clone + 'a>(
    content: impl Into<Element<'a, M>>,
    selected: bool,
    on_press: M,
) -> Element<'a, M> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let outline = if selected {
        colors.transparent
    } else {
        colors.border_interactive_secondary
    };
    let filled = colors.bg_action_primary_rest;
    let hovered = colors.bg_action_tertiary_hovered;
    let pressed = colors.bg_action_tertiary_selected;
    let radius = tokens.radius.full;
    button_widget(content)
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
fn sort_menu(current: RoomSort, edit_folder: Option<MenuItem>) -> Menu<Message> {
    let entry = |label: String, sort: RoomSort| Item::Action {
        label,
        icon: (current == sort).then_some(Icon::Check),
        on_select: Some(Message::Sort(sort)),
        destructive: false,
    };
    let mut items = vec![
        entry(t!("w6-room-list-sort-activity"), RoomSort::Activity),
        entry(t!("w6-room-list-sort-name"), RoomSort::Name),
    ];
    if let Some(edit_folder) = edit_folder {
        items.extend([Item::Separator, edit_folder]);
    }
    Menu::new(items)
}

/// The entries of the compose menu.
fn compose_menu(new_folder: Option<MenuItem>) -> Menu<Message> {
    let entry = |label: String, intent: Intent| Item::Action {
        label,
        icon: None,
        on_select: Some(Message::Compose(intent)),
        destructive: false,
    };
    let mut items = vec![
        entry(t!("w6-room-list-compose-start-chat"), Intent::StartChat),
        entry(t!("w6-room-list-compose-new-room"), Intent::NewRoom),
        entry(t!("w6-room-list-compose-explore"), Intent::ExploreRooms),
    ];
    items.extend(new_folder);
    Menu::new(items)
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

    #[test]
    fn collapsed_shows_the_first_chips_and_can_collapse() {
        let query = RoomListQuery::default();
        assert!(collapsible(&query, &[]));
        assert_eq!(
            shown_filters(&query, &[], false),
            [
                RoomListFilter::Unread,
                RoomListFilter::People,
                RoomListFilter::Rooms
            ]
        );
    }

    #[test]
    fn expanded_shows_all_the_chips() {
        let query = RoomListQuery::default();
        assert_eq!(shown_filters(&query, &[], true), FILTERS.to_vec());
    }

    #[test]
    fn active_hidden_filter_stays_visible_when_collapsed() {
        let query = RoomListQuery {
            filter: RoomListFilter::LowPriority,
            ..RoomListQuery::default()
        };
        // It takes the last collapsed slot, so the row keeps three chips and one line.
        assert_eq!(
            shown_filters(&query, &[], false),
            [
                RoomListFilter::Unread,
                RoomListFilter::People,
                RoomListFilter::LowPriority
            ]
        );
    }

    #[test]
    fn short_rows_have_no_toggle() {
        let query = RoomListQuery::default();
        let hidden = [
            RoomListFilter::Favourites,
            RoomListFilter::Mentions,
            RoomListFilter::Invites,
            RoomListFilter::LowPriority,
        ];
        assert!(!collapsible(&query, &hidden));
        assert_eq!(shown_filters(&query, &hidden, false).len(), 3);
    }
}
