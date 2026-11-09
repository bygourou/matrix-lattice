//! The space bar (6.9a): the Home button, a separator, then the joined spaces as a tree. A row is
//! a square avatar (the space's first letter when it has no picture) with its unread badge; an
//! expandable space has a chevron that opens its children. A right click opens the context menu
//! of the row (Explore, Settings, Leave) or, on Home, the "Show all rooms" toggle and "Create a
//! space". A "+" tile at the foot of the bar also creates a space. Colours and
//! sizes come from the active tokens ([`theme::active`]).
//!
//! The rows are a plain scrollable column: a space bar holds a few dozen rows at most, so it is
//! not a virtual list (see the room list for one).

use std::collections::HashSet;

use iced::alignment::{Horizontal, Vertical};
use iced::widget::button::{self, Status};
use iced::widget::{
    Column, Space, button as button_widget, container, row, scrollable, stack, text,
};
use iced::{Background, Border, Element, Length};
use lattice_core::api::RoomId;
use lattice_core::api::rooms::{SpaceScope, SpaceSummary};

use super::{Message, OpenMenu, State};
use crate::t;
use crate::theme;
use crate::widgets::avatar::{self, Avatar};
use crate::widgets::badge::{self, Kind};
use crate::widgets::button as action;
use crate::widgets::icon::{self, Icon};
use crate::widgets::menu::{self, ContextMenuState, Item, Menu};
use crate::widgets::separator;
use crate::widgets::tooltip::{self, Position};

/// Side of the chevrons, in logical pixels (the icon button adds its own padding).
const CHEVRON_SIZE: f32 = 16.0;

/// Side of the Home icon, in logical pixels, inside the square of a tile.
const HOME_ICON_SIZE: f32 = 20.0;

/// One row of the bar: a joined space, at its depth in the tree.
#[derive(Debug, Clone, Copy)]
pub struct Row<'a> {
    /// The space of the row.
    pub space: &'a SpaceSummary,
    /// How deep the space is under a top-level space (0 for a top-level space).
    pub depth: usize,
    /// The space has children to show, so its row has a chevron.
    pub expandable: bool,
    /// The children of the space are shown below it.
    pub expanded: bool,
}

/// The rows of the bar: the top-level spaces in the core's order, each followed by its children
/// when it is expanded. A space listed under a parent is shown under it. A space that would show
/// up under itself is cut (the path guard), so a cycle cannot loop. A space no top-level space
/// leads to (its parents are all in a cycle) is shown as a top-level space, so it never vanishes.
pub fn rows<'a>(spaces: &'a [SpaceSummary], expanded: &HashSet<RoomId>) -> Vec<Row<'a>> {
    let mut out = Vec::new();
    let mut path = Vec::new();
    let mut reached = HashSet::new();
    let mut roots: Vec<&'a SpaceSummary> = Vec::new();
    for space in spaces.iter().filter(|space| is_top_level(space, spaces)) {
        reach(space, spaces, &mut reached);
        roots.push(space);
    }
    for space in spaces {
        if !reached.contains(&space.id) {
            reach(space, spaces, &mut reached);
            roots.push(space);
        }
    }
    for space in roots {
        push(space, spaces, expanded, 0, &mut path, &mut out);
    }
    out
}

/// Adds `space` and every space under it to `reached`.
fn reach(space: &SpaceSummary, spaces: &[SpaceSummary], reached: &mut HashSet<RoomId>) {
    let mut stack = vec![space];
    while let Some(next) = stack.pop() {
        if reached.insert(next.id.clone()) {
            stack.extend(
                spaces
                    .iter()
                    .filter(|child| child.parents.contains(&next.id)),
            );
        }
    }
}

/// Whether the space has no parent in the joined spaces (a top-level space).
fn is_top_level(space: &SpaceSummary, spaces: &[SpaceSummary]) -> bool {
    space
        .parents
        .iter()
        .all(|parent| !spaces.iter().any(|known| &known.id == parent))
}

/// Adds the row of `space` at `depth`, then, when it is expanded, the rows of its children.
/// `path` holds the spaces above it, so a child already above is skipped.
fn push<'a>(
    space: &'a SpaceSummary,
    spaces: &'a [SpaceSummary],
    expanded: &HashSet<RoomId>,
    depth: usize,
    path: &mut Vec<&'a RoomId>,
    out: &mut Vec<Row<'a>>,
) {
    path.push(&space.id);
    let children: Vec<&'a SpaceSummary> = spaces
        .iter()
        .filter(|child| child.parents.contains(&space.id))
        .filter(|child| !path.contains(&&child.id))
        .collect();
    let open = expanded.contains(&space.id) && !children.is_empty();
    out.push(Row {
        space,
        depth,
        expandable: !children.is_empty(),
        expanded: open,
    });
    if open {
        for child in children {
            push(child, spaces, expanded, depth + 1, path, out);
        }
    }
    path.pop();
}

/// The bar: the Home button, a separator, the rows of the spaces (from the cached rows), then the
/// status lines under them.
pub fn view(state: &State) -> Element<'_, Message> {
    let tokens = theme::active();
    let home = home_button(state);
    let mut column = Column::new().spacing(tokens.space.x2).push(home);
    if !state.spaces.is_empty() {
        column = column.push(separator::horizontal());
    }
    for shown in &state.rows {
        let Some(space) = state
            .index
            .get(&shown.id)
            .and_then(|&at| state.spaces.get(at))
        else {
            continue;
        };
        let row = Row {
            space,
            depth: shown.depth,
            expandable: shown.expandable,
            expanded: shown.expanded,
        };
        column = column.push(space_row(state, row));
    }
    let mut body = Column::new()
        .spacing(tokens.space.x2)
        .height(Length::Fill)
        .push(scrollable(column).height(Length::Fill))
        .push(create_button());
    if let Some(status) = status(state) {
        body = body.push(status);
    }
    container(body)
        .padding(tokens.space.x2)
        .height(Length::Fill)
        .into()
}

/// The status lines of the bar, also shown on the explore page: the question of a leave that
/// waits (`Leave {name}?` with Leave and Cancel), and the failure of the last leave. `None` when
/// there is neither.
pub fn status(state: &State) -> Option<Element<'_, Message>> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let mut lines = Column::new().spacing(tokens.space.x2);
    let mut any = false;
    if let Some(space) = &state.confirm_leave {
        let name = state
            .index
            .get(space)
            .and_then(|&at| state.spaces.get(at))
            .map_or_else(|| space.as_str().to_owned(), |space| space.name.clone());
        let question = text(t!("w6-spaces-leave-confirm", name = name.as_str()))
            .size(tokens.font.size_body_sm)
            .color(colors.text_primary);
        let answers = row![
            action::sized(
                action::Kind::DestructivePrimary,
                &t!("w6-spaces-leave-action"),
                Some(Message::ConfirmLeave),
                action::Size::Small,
            ),
            action::sized(
                action::Kind::Secondary,
                &t!("w6-spaces-cancel"),
                Some(Message::CancelLeave),
                action::Size::Small,
            ),
        ]
        .spacing(tokens.space.x2);
        lines = lines.push(question).push(answers);
        any = true;
    }
    if state.leave_failed {
        let failed = text(t!("w6-spaces-leave-failed"))
            .size(tokens.font.size_body_sm)
            .color(colors.text_critical_primary);
        lines = lines.push(failed);
        any = true;
    }
    any.then(|| container(lines).into())
}

/// The "+" tile at the foot of the bar: it opens the create form. Its tooltip is the label a
/// screen reader gets.
fn create_button() -> Element<'static, Message> {
    let tokens = theme::active();
    let icon = container(icon::icon(
        Icon::Plus,
        HOME_ICON_SIZE,
        tokens.colors.icon_primary,
    ))
    .width(Length::Fixed(avatar::MD))
    .height(Length::Fixed(avatar::MD))
    .center(Length::Fill);
    let tile = tile(icon.into(), false, Message::OpenCreateSpace);
    tooltip::tooltip(tile, &t!("w11-spaces-create-title"), Position::Right)
}

/// The Home button, selected while the home is shown, with its "Show all rooms" menu.
fn home_button(state: &State) -> Element<'_, Message> {
    let selected = matches!(state.scope, SpaceScope::Home { .. });
    let tokens = theme::active();
    let icon = container(icon::icon(
        Icon::Home,
        HOME_ICON_SIZE,
        tokens.colors.icon_primary,
    ))
    .width(Length::Fixed(avatar::MD))
    .height(Length::Fixed(avatar::MD))
    .center(Length::Fill);
    let tile = tile(icon.into(), selected, Message::SelectHome);
    let tile = tooltip::tooltip(tile, &t!("w6-spaces-home"), Position::Right);
    let open = menu_for(state, None);
    let items = if open.is_some() {
        home_menu(state.show_all_rooms)
    } else {
        Menu::new(Vec::new())
    };
    let menu_state = ContextMenuState {
        open_at: open.map(|menu| menu.at),
    };
    menu::context_menu(
        tile,
        items,
        &menu_state,
        |at| Message::OpenMenu(None, at),
        Message::CloseMenu,
    )
}

/// The row of a space: its indent, its chevron, its tile, with its context menu.
fn space_row<'a>(state: &'a State, row: Row<'a>) -> Element<'a, Message> {
    let tokens = theme::active();
    let space = row.space;
    let selected = matches!(&state.scope, SpaceScope::Space(id) if id == &space.id);
    let tile = tile(
        space_tile(space),
        selected,
        Message::SelectSpace(space.id.clone()),
    );
    let tile = tooltip::tooltip(tile, &space.name, Position::Right);
    let indent = tokens.space.x3 * row.depth as f32;
    let content = row![
        Space::new().width(Length::Fixed(indent)),
        chevron(&row),
        tile,
    ]
    .align_y(Vertical::Center);

    let open = menu_for(state, Some(&space.id));
    let items = if open.is_some() {
        space_menu(&space.id)
    } else {
        Menu::new(Vec::new())
    };
    let menu_state = ContextMenuState {
        open_at: open.map(|menu| menu.at),
    };
    let id = space.id.clone();
    menu::context_menu(
        content,
        items,
        &menu_state,
        move |at| Message::OpenMenu(Some(id.clone()), at),
        Message::CloseMenu,
    )
}

/// The chevron of an expandable row (open or closed), or a spacer of the same width.
fn chevron<'a>(row: &Row<'a>) -> Element<'a, Message> {
    if row.expandable {
        let glyph = if row.expanded {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        };
        let on_press = Message::ToggleExpand(row.space.id.clone());
        let label = if row.expanded {
            t!("w6-spaces-collapse")
        } else {
            t!("w6-spaces-expand")
        };
        let toggle = icon::icon_button(glyph, CHEVRON_SIZE, Some(on_press));
        tooltip::tooltip(toggle, &label, Position::Right)
    } else {
        let tokens = theme::active();
        let width = CHEVRON_SIZE + 2.0 * tokens.space.x2;
        Space::new().width(Length::Fixed(width)).into()
    }
}

/// The picture of a space: its square avatar, with the unread badge on its corner when it has
/// unread messages (mentions in red, else the count in green).
fn space_tile(space: &SpaceSummary) -> Element<'_, Message> {
    let avatar: Element<'_, Message> = Avatar::new(space.id.as_str(), Some(&space.name))
        .size(avatar::MD)
        .square()
        .view();
    match badge_for(space) {
        Some(badge) => {
            let corner = container(badge)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Horizontal::Right)
                .align_y(Vertical::Top);
            stack([avatar, corner.into()]).into()
        }
        None => avatar,
    }
}

/// The badge of a space: the highlight count when there are mentions, else the unread count,
/// else none.
fn badge_for(space: &SpaceSummary) -> Option<Element<'_, Message>> {
    if space.highlight_count > 0 {
        Some(badge::badge(count(space.highlight_count), Kind::Mention))
    } else if space.unread_count > 0 {
        Some(badge::badge(count(space.unread_count), Kind::Highlight))
    } else {
        None
    }
}

/// A count as the badges take it: saturates at `u32::MAX`.
fn count(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// A tile of the bar: `content` on a button that sends `on_press`. A selected tile has the
/// selection background; the hover and press backgrounds are the row ones of the room list.
fn tile<'a>(
    content: Element<'a, Message>,
    selected: bool,
    on_press: Message,
) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let selected_background = selected.then_some(colors.bg_subtle_secondary);
    let hovered_background = colors.bg_action_tertiary_hovered;
    let pressed_background = colors.bg_subtle_primary;
    let radius = tokens.radius.md;
    button_widget(content)
        .padding(tokens.space.x1)
        .on_press(on_press)
        .style(move |_: &iced::Theme, status: Status| {
            let background = match status {
                Status::Pressed => Some(pressed_background),
                Status::Hovered => Some(hovered_background),
                Status::Active | Status::Disabled => selected_background,
            };
            button::Style {
                background: background.map(Background::Color),
                border: Border {
                    radius: radius.into(),
                    ..Border::default()
                },
                ..button::Style::default()
            }
        })
        .into()
}

/// The menu open on `target` (`None` for Home), when there is one.
fn menu_for<'a>(state: &'a State, target: Option<&RoomId>) -> Option<&'a OpenMenu> {
    state
        .menu
        .as_ref()
        .filter(|menu| menu.target.as_ref() == target)
}

/// The entries of the Home menu: the "Show all rooms" toggle, checked when it is on, then the
/// "Create a space" action.
fn home_menu(show_all_rooms: bool) -> Menu<Message> {
    Menu::new(vec![
        Item::Action {
            label: t!("w6-spaces-show-all-rooms"),
            icon: show_all_rooms.then_some(Icon::Check),
            on_select: Some(Message::ToggleShowAll),
            destructive: false,
        },
        Item::Separator,
        Item::Action {
            label: t!("w11-spaces-create-title"),
            icon: Some(Icon::Plus),
            on_select: Some(Message::OpenCreateSpace),
            destructive: false,
        },
    ])
}

/// The entries of the menu of a space.
fn space_menu(space: &RoomId) -> Menu<Message> {
    Menu::new(vec![
        Item::Action {
            label: t!("w6-spaces-explore-rooms"),
            icon: Some(Icon::Explore),
            on_select: Some(Message::Explore(space.clone())),
            destructive: false,
        },
        Item::Action {
            label: t!("w6-spaces-settings"),
            icon: Some(Icon::Settings),
            on_select: Some(Message::Settings(space.clone())),
            destructive: false,
        },
        Item::Separator,
        Item::Action {
            label: t!("w6-spaces-leave"),
            icon: Some(Icon::Leave),
            on_select: Some(Message::Leave(space.clone())),
            destructive: true,
        },
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn space(id: &str, parents: &[&str]) -> SpaceSummary {
        SpaceSummary {
            id: RoomId::from(id),
            name: id.to_owned(),
            avatar: None,
            topic: None,
            parents: parents.iter().map(|parent| RoomId::from(*parent)).collect(),
            children_count: 0,
            unread_count: 0,
            highlight_count: 0,
        }
    }

    fn ids<'a>(rows: &[Row<'a>]) -> Vec<&'a str> {
        rows.iter().map(|row| row.space.id.as_str()).collect()
    }

    fn all_expanded(spaces: &[SpaceSummary]) -> HashSet<RoomId> {
        spaces.iter().map(|space| space.id.clone()).collect()
    }

    #[test]
    fn tree_nests_child_spaces() {
        let spaces = vec![
            space("!a:x", &[]),
            space("!b:x", &["!a:x"]),
            space("!c:x", &["!b:x"]),
        ];
        let collapsed = rows(&spaces, &HashSet::new());
        assert_eq!(ids(&collapsed), vec!["!a:x"]);
        assert!(collapsed[0].expandable);
        assert!(!collapsed[0].expanded);

        let open = rows(&spaces, &all_expanded(&spaces));
        assert_eq!(ids(&open), vec!["!a:x", "!b:x", "!c:x"]);
        let depths: Vec<usize> = open.iter().map(|row| row.depth).collect();
        assert_eq!(depths, vec![0, 1, 2]);
        assert!(!open[2].expandable);
    }

    #[test]
    fn tree_breaks_cycles() {
        // `!a` and `!b` are each other's parent: `!a` is shown under the top-level `!t`, and
        // the cycle is cut where `!a` would show up under itself.
        let spaces = vec![
            space("!t:x", &[]),
            space("!a:x", &["!t:x", "!b:x"]),
            space("!b:x", &["!a:x"]),
        ];
        let open = rows(&spaces, &all_expanded(&spaces));
        assert_eq!(ids(&open), vec!["!t:x", "!a:x", "!b:x"]);

        // Two spaces that are only each other's parent: the first becomes a top-level row, the
        // other shows under it, once.
        let loop_only = vec![space("!x:x", &["!y:x"]), space("!y:x", &["!x:x"])];
        let open = rows(&loop_only, &all_expanded(&loop_only));
        assert_eq!(ids(&open), vec!["!x:x", "!y:x"]);
        assert_eq!(ids(&rows(&loop_only, &HashSet::new())), vec!["!x:x"]);
    }

    #[test]
    fn home_menu_has_create_space() {
        // The Home menu ends with "Create a space", after the "Show all rooms" toggle.
        let menu = home_menu(false);
        let last = menu.items().last();
        assert!(matches!(
            last,
            Some(Item::Action {
                on_select: Some(Message::OpenCreateSpace),
                ..
            })
        ));
    }
}
