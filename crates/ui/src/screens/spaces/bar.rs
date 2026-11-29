//! The space bar (6.9a): the Home button, a separator, then the joined spaces as a tree. A row is
//! a square avatar (the space's first letter when it has no picture) with its unread badge; an
//! expandable space has a chevron that opens its children. A right click opens the context menu
//! of the row (Explore, Settings, Leave) or, on Home, the "Show all rooms" toggle and "Create a
//! space". A "+" tile at the foot of the bar also creates a space. Colours and
//! sizes come from the active tokens ([`theme::active`]).
//!
//! The rows are a virtual list (see [`virtual_list`]): only the rows in view are built, and a drop
//! line is drawn over a row, not as an item of its own.

use std::collections::HashSet;

use crate::theme::fonts::text;
use iced::alignment::{Horizontal, Vertical};
use iced::widget::button::{self, Status};
use iced::widget::{Column, Space, button as button_widget, container, responsive, row, stack};
use iced::{Background, Border, Element, Length, Padding};
use lattice_core::api::RoomId;
use lattice_core::api::rooms::{SpaceScope, SpaceSummary};

use super::{Message, OpenMenu, Shown, State, drag, threads_centre};
use crate::screens::extras::streamer;
use crate::t;
use crate::theme::{self, Tokens};
use crate::widgets::accessible;
use crate::widgets::avatar::{self, Avatar};
use crate::widgets::badge::{self, Kind};
use crate::widgets::button as action;
use crate::widgets::icon::{self, Icon};
use crate::widgets::menu::{self, ContextMenuState, Item, Menu};
use crate::widgets::separator;
use crate::widgets::tooltip::{self, Position};
use crate::widgets::virtual_list;

/// Side of the chevron glyph, in logical pixels. Its button is a tile tall and the glyph wide, and it
/// is laid over the left edge of the row, beside the tile.
const CHEVRON_SIZE: f32 = 12.0;

/// Inner width of the bar, in logical pixels: the space bar column (68 px, see the shell) less its
/// padding on each side.
const BAR_WIDTH: f32 = 52.0;

/// Width of the scrollbar of the virtual list, in logical pixels (see [`column_width`]).
const SCROLLBAR_WIDTH: f32 = 6.0;

/// Height of an unread badge, in logical pixels (the pill of [`badge::badge`]).
const BADGE_HEIGHT: f32 = 20.0;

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

/// The rows of the bar: the top-level spaces, each followed by its children when it is expanded.
/// The top-level spaces are in `root_order` when it names them (the order being shown while a move
/// waits), then in the core's order. A space listed under a parent is shown under it. A space that
/// would show up under itself is cut (the path guard), so a cycle cannot loop. A space no top-level
/// space leads to (its parents are all in a cycle) is shown as a top-level space, so it never
/// vanishes.
pub fn rows<'a>(
    spaces: &'a [SpaceSummary],
    expanded: &HashSet<RoomId>,
    root_order: &[RoomId],
) -> Vec<Row<'a>> {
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
    // A stable sort: the spaces `root_order` does not name keep the core's order, after the named.
    roots.sort_by_key(|space| {
        root_order
            .iter()
            .position(|id| id == &space.id)
            .unwrap_or(usize::MAX)
    });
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

/// Side of the tile of a row, in logical pixels: the avatar (32 px) with the tile's padding (`x1`)
/// around it. The chevron and the badge are laid over the tile, they do not make it bigger.
fn tile_size(tokens: &Tokens) -> f32 {
    avatar::MD + 2.0 * tokens.space.x1
}

/// How far the unread badge hangs out of an avatar of `avatar` px, in logical pixels. The centre of
/// the badge sits `x0_5` inside the corner of the avatar, so this is the part of its half that is
/// outside the avatar, and therefore outside the tile too: the room it needs above and right of it.
fn badge_overhang(avatar: f32, tokens: &Tokens) -> f32 {
    let inset = (tile_size(tokens) - avatar) / 2.0;
    (BADGE_HEIGHT / 2.0 - tokens.space.x0_5 - inset).max(0.0)
}

/// Height of a row of the bar, in logical pixels: the tile, with the room its badge needs above it
/// (the badge of a full-size avatar, see [`badge_overhang`]). Home and "+" are rows too.
fn row_height(tokens: &Tokens) -> f32 {
    tile_size(tokens) + badge_overhang(avatar::MD, tokens)
}

/// Width of the rows of the bar, in logical pixels: the bar's inner width, less the gutter of the
/// virtual list while the rows overflow (its scrollbar and the `x1` spacing after it).
fn column_width(tokens: &Tokens, overflowing: bool) -> f32 {
    if overflowing {
        BAR_WIDTH - SCROLLBAR_WIDTH - tokens.space.x1
    } else {
        BAR_WIDTH
    }
}

/// Whether `rows` rows of `row` pixels each do not fit in a list of `list` pixels: the list then
/// scrolls, and it takes its gutter (see [`column_width`]).
fn overflows(rows: usize, row: f32, list: f32) -> bool {
    rows as f32 * row > list
}

/// Where a row sits across the bar: the `width` of its column, the side of the avatar of its tile
/// and the `indent` of its depth. The tile is centred after the indent.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Lane {
    width: f32,
    avatar: f32,
    indent: f32,
}

/// The lane of a row at `depth`. When the rows overflow, the avatars are smaller (`avatar::SM`), so
/// that their badges stay inside the narrower column. A child is indented `x1` per depth.
fn lane_for(depth: usize, overflowing: bool, tokens: &Tokens) -> Lane {
    let width = column_width(tokens, overflowing);
    let avatar = if overflowing { avatar::SM } else { avatar::MD };
    let wanted = tokens.space.x1 * depth as f32;
    let indent = wanted.min(max_indent(width, avatar, tokens));
    Lane {
        width,
        avatar,
        indent,
    }
}

/// The most a row can be indented in a column of `width`: its tile, centred after the indent, and
/// the badge hanging over the right of the tile must still fit in the column.
fn max_indent(width: f32, avatar: f32, tokens: &Tokens) -> f32 {
    (width - tile_size(tokens) - 2.0 * badge_overhang(avatar, tokens)).max(0.0)
}

/// Estimated height of the status lines of the bar. They wrap in the narrow bar, so their height
/// is not known before the layout; the rows give this much room when they are shown.
const STATUS_HEIGHT: f32 = 120.0;

/// Height of the separator under Home, in logical pixels (a 1 px rule, see [`separator`]).
const SEPARATOR_HEIGHT: f32 = 1.0;

/// Height of the parts of the bar that are not rows, in logical pixels: its padding, the Home
/// tile, the "+" tile and the Threads tile, the separator under Home (`has_spaces`), the status
/// lines (`has_status`, see [`STATUS_HEIGHT`]), and the spacings between the parts.
fn chrome_height(tokens: &Tokens, has_spaces: bool, has_status: bool) -> f32 {
    let spacing = tokens.space.x2;
    let tile = row_height(tokens);
    let mut height = 2.0 * spacing + 3.0 * tile + 3.0 * spacing;
    if has_spaces {
        height += spacing + SEPARATOR_HEIGHT;
    }
    if has_status {
        height += spacing + STATUS_HEIGHT;
    }
    height
}

/// Height of the rows of the bar in a bar of `available` height, in logical pixels: all the rows
/// (`rows` of `row` each) when they fit beside the other parts of the bar (`chrome`), else the
/// room left, so the list scrolls and the "+" tile stays under it.
fn rows_height(rows: usize, row: f32, chrome: f32, available: f32) -> f32 {
    (rows as f32 * row).min((available - chrome).max(0.0))
}

/// The bar: the Home button and a separator above the rows of the spaces (a virtual list of the
/// cached rows, see [`State::bar_list`]), then the "+" tile and the status lines under them. The
/// bar is as tall as its content: the rows take the height the shell leaves it ([`rows_height`]),
/// so the "+" tile follows the last row and the list scrolls when it does not fit.
pub fn view(state: &State) -> Element<'_, Message> {
    responsive(move |size| bar_content(state, size.height))
        .height(Length::Shrink)
        .into()
}

/// The bar of `available` height, see [`view`].
fn bar_content(state: &State, available: f32) -> Element<'_, Message> {
    let tokens = theme::active();
    let status = status(state);
    let chrome = chrome_height(&tokens, !state.spaces.is_empty(), status.is_some());
    let shown_rows = state.bar_list.items().len();
    let list = rows_height(shown_rows, row_height(&tokens), chrome, available);
    let overflowing = overflows(shown_rows, row_height(&tokens), list);
    // Home and the "+" tile share the lane of the rows: their centre is the rows' centre line.
    let lane = lane_for(0, overflowing, &tokens);
    let home = home_button(state, lane);
    let mut head = Column::new()
        .width(Length::Fill)
        .spacing(tokens.space.x2)
        .push(home);
    if !state.spaces.is_empty() {
        head = head.push(separator::horizontal());
    }
    let drop = state.drop_slot();
    let drag_slot = state.drag.as_ref().map(|drag| drag.slot);
    let dragged = state.drag.as_ref().map(|drag| drag.space.clone());
    let count = state.rows.iter().filter(|shown| shown.depth == 0).count();
    let last = state.bar_list.items().last();
    let rows = virtual_list::virtual_list(
        &state.bar_list,
        move |shown| {
            let is_last = last.is_some_and(|last| std::ptr::eq(last, shown));
            let lines = drop_lines(shown, is_last, drop, count);
            bar_row(
                state,
                shown,
                dragged.as_ref(),
                drag_slot,
                lines,
                count,
                overflowing,
            )
        },
        Message::BarList,
    );
    let mut body = Column::new()
        .width(Length::Fill)
        .spacing(tokens.space.x2)
        .push(head)
        .push(
            container(rows)
                .width(Length::Fill)
                .height(Length::Fixed(list)),
        )
        .push(create_button(lane))
        .push(threads_button(state, lane));
    if let Some(status) = status {
        body = body.push(status);
    }
    let bar = container(body)
        .width(Length::Fill)
        .padding([tokens.space.x2, 0.0]);
    drag::bar(bar.into(), drag_slot.is_some())
}

/// The drop lines a row of the bar draws, as `(above, below)`. A drop in slot `drop` draws the
/// line above the top-level row of that place. A drop in the last slot (`count`, after the last
/// top-level row) draws the line below the last row of the list, `last` (a top-level row or its
/// last child). The lines are drawn over the row, so the row keeps its size.
fn drop_lines(shown: &Shown, last: bool, drop: Option<usize>, count: usize) -> (bool, bool) {
    let above = shown.depth == 0 && drop == Some(shown.place);
    let below = last && drop == Some(count);
    (above, below)
}

/// The row of the bar at index `shown` of the list: the row of its space, with the drop lines
/// `lines` drawn on it, as a drag source and target. A top-level row takes the place `count`
/// counts from; a child row drops after its top-level row, see [`drag::Part`].
fn bar_row<'a>(
    state: &'a State,
    shown: &'a Shown,
    dragged: Option<&RoomId>,
    drag_slot: Option<usize>,
    lines: (bool, bool),
    count: usize,
    overflowing: bool,
) -> Element<'a, Message> {
    let Some(space) = state
        .index
        .get(&shown.id)
        .and_then(|&at| state.spaces.get(at))
    else {
        return Space::new()
            .width(Length::Fill)
            .height(Length::Fixed(0.0))
            .into();
    };
    let row = Row {
        space,
        depth: shown.depth,
        expandable: shown.expandable,
        expanded: shown.expanded,
    };
    let root = shown.depth == 0;
    let place = root.then_some(Place {
        at: shown.place,
        count,
    });
    let lane = lane_for(shown.depth, overflowing, &theme::active());
    let content = with_drop_lines(space_row(state, row, place, lane), lines);
    let part = if root {
        drag::Part::Root {
            space: space.id.clone(),
            dragging: dragged == Some(&space.id),
        }
    } else {
        drag::Part::Child
    };
    drag::area(content, part, shown.place, drag_slot)
}

/// The row `content` with the drop lines `lines` drawn over its top and bottom edges. They are
/// overlays, so the row keeps its height and the drag bounds of the other rows do not move. A row
/// with a line fills the width of the bar, so that the line spans the bar as before.
fn with_drop_lines(content: Element<'_, Message>, lines: (bool, bool)) -> Element<'_, Message> {
    let (above, below) = lines;
    if !above && !below {
        return content;
    }
    let mut layers = vec![content];
    if above {
        layers.push(edge_line(Vertical::Top));
    }
    if below {
        layers.push(edge_line(Vertical::Bottom));
    }
    stack(layers).width(Length::Fill).into()
}

/// The drop line laid over the top or the bottom edge of a row.
fn edge_line<'a>(edge: Vertical) -> Element<'a, Message> {
    container(drop_line())
        .width(Length::Fill)
        .height(Length::Fill)
        .align_y(edge)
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
        let question = text(t!(
            "w6-spaces-leave-confirm",
            name = streamer::name(&name).into_owned()
        ))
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
fn create_button(lane: Lane) -> Element<'static, Message> {
    let tokens = theme::active();
    let icon = container(icon::icon(
        Icon::Plus,
        HOME_ICON_SIZE,
        tokens.colors.icon_primary,
    ))
    .width(Length::Fixed(avatar::MD))
    .height(Length::Fixed(avatar::MD))
    .align_x(Horizontal::Center)
    .align_y(Vertical::Center);
    let tile = tile(icon.into(), false, Message::OpenCreateSpace);
    let tile = tooltip::tooltip(tile, &t!("w11-spaces-create-title"), Position::Right);
    lane_row(tile, lane, None, None)
}

/// The Threads button at the foot of the bar: the threads icon, its badge (see
/// [`threads_centre::indicator`]) and the popup of the rooms with unread threads, which opens
/// above the button's right side (a popover, closed by a press outside it).
fn threads_button(state: &State, lane: Lane) -> Element<'_, Message> {
    let tokens = theme::active();
    let icon = container(icon::icon(
        Icon::Threads,
        HOME_ICON_SIZE,
        tokens.colors.icon_primary,
    ))
    .width(Length::Fixed(avatar::MD))
    .height(Length::Fixed(avatar::MD))
    .align_x(Horizontal::Center)
    .align_y(Vertical::Center);
    let open = state.threads.is_open();
    let tile = tile(icon.into(), open, Message::ThreadsToggle);
    let tile = tooltip::tooltip(tile, &t!("w16-threads-title"), Position::Right);
    let badge = state.threads.indicator().map(threads_centre::badge_element);
    let trigger = lane_row(tile, lane, badge, None);
    menu::popover(trigger, state.threads.panel(), open, Message::ThreadsClose)
}

/// The Home button, selected while the home is shown, with its "Show all rooms" menu.
fn home_button(state: &State, lane: Lane) -> Element<'_, Message> {
    let selected = matches!(state.scope, SpaceScope::Home { .. });
    let tokens = theme::active();
    let icon = container(icon::icon(
        Icon::Home,
        HOME_ICON_SIZE,
        tokens.colors.icon_primary,
    ))
    .width(Length::Fixed(avatar::MD))
    .height(Length::Fixed(avatar::MD))
    .align_x(Horizontal::Center)
    .align_y(Vertical::Center);
    let tile = tile(icon.into(), selected, Message::SelectHome);
    let tile = tooltip::tooltip(tile, &t!("w6-spaces-home"), Position::Right);
    let content = lane_row(tile, lane, None, None);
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
        content,
        items,
        &menu_state,
        |at| Message::OpenMenu(None, at),
        Message::CloseMenu,
    )
}

/// A top-level row of the bar: its place among the top-level rows, and how many there are.
#[derive(Debug, Clone, Copy)]
struct Place {
    /// The place of the row, from the top.
    at: usize,
    /// The top-level rows of the bar.
    count: usize,
}

/// The line that marks where a dragged space lands: a 2 px bar in the focus colour.
fn drop_line() -> Element<'static, Message> {
    let color = theme::active().colors.border_focused;
    container(Space::new())
        .width(Length::Fill)
        .height(Length::Fixed(2.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(color)),
            ..container::Style::default()
        })
        .into()
}

/// The row of a space: its tile in its `lane`, with its badge and its chevron, and its context menu.
/// `place` is the place of a top-level row (`None` for a child, which does not move).
fn space_row<'a>(
    state: &'a State,
    row: Row<'a>,
    place: Option<Place>,
    lane: Lane,
) -> Element<'a, Message> {
    let space = row.space;
    let selected = matches!(&state.scope, SpaceScope::Space(id) if id == &space.id);
    let tile = tile(
        space_tile(space, lane.avatar),
        selected,
        Message::SelectSpace(space.id.clone()),
    );
    let label = streamer::name(&space.name).into_owned();
    let tile = accessible::labelled(tile, &label);
    let tile = tooltip::tooltip(tile, &label, Position::Right);
    let content = lane_row(tile, lane, badge_for(space), chevron(&row));

    let open = menu_for(state, Some(&space.id));
    let items = if open.is_some() {
        space_menu(&space.id, place)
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

/// The chevron of an expandable row, open or closed: a button a tile tall, at the left edge of the
/// row, with its label as tooltip. `None` for a row with no children.
fn chevron<'a>(row: &Row<'a>) -> Option<Element<'a, Message>> {
    if !row.expandable {
        return None;
    }
    let tokens = theme::active();
    let colors = &tokens.colors;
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
    let hovered = colors.bg_action_tertiary_hovered;
    let radius = tokens.radius.md;
    let glyph = container(icon::icon(glyph, CHEVRON_SIZE, colors.icon_primary))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Horizontal::Center)
        .align_y(Vertical::Center);
    let button = button_widget(glyph)
        .width(Length::Fixed(CHEVRON_SIZE))
        .height(Length::Fixed(tile_size(&tokens)))
        .padding(Padding::ZERO)
        .on_press(on_press)
        .style(move |_: &iced::Theme, status: Status| {
            let background = match status {
                Status::Hovered | Status::Pressed => Some(Background::Color(hovered)),
                Status::Active | Status::Disabled => None,
            };
            button::Style {
                background,
                border: Border {
                    radius: radius.into(),
                    ..Border::default()
                },
                ..button::Style::default()
            }
        });
    Some(tooltip::tooltip(
        accessible::labelled(button, &label),
        &label,
        Position::Right,
    ))
}

/// The picture of a space: its square avatar of `size` px. Its unread badge is laid over it by
/// [`lane_row`].
fn space_tile(space: &SpaceSummary, size: f32) -> Element<'_, Message> {
    Avatar::new(space.id.as_str(), Some(&space.name))
        .mxc(space.avatar.as_ref())
        .size(size)
        .square()
        .view()
}

/// A row of the bar in its `lane`: the tile, centred after the indent and at the foot of the row,
/// with the unread `badge` over its top right corner and the `chevron` over its left edge (both
/// optional, the chevron is laid over the gap beside the tile).
fn lane_row<'a>(
    tile: Element<'a, Message>,
    lane: Lane,
    badge: Option<Element<'a, Message>>,
    chevron: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let tokens = theme::active();
    let mut layers: Vec<Element<'a, Message>> = vec![
        container(tile)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(Padding::ZERO.left(lane.indent))
            .align_x(Horizontal::Center)
            .align_y(Vertical::Bottom)
            .into(),
    ];
    if let Some(badge) = badge {
        layers.push(badge_layer(badge, lane, &tokens));
    }
    if let Some(chevron) = chevron {
        layers.push(
            container(chevron)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Horizontal::Left)
                .align_y(Vertical::Bottom)
                .into(),
        );
    }
    stack(layers)
        .width(Length::Fixed(lane.width))
        .height(Length::Fixed(row_height(&tokens)))
        .into()
}

/// The layer of the unread badge of a row: the badge over the top right corner of its tile, its
/// centre inside the corner, so that about half of it hangs out of the avatar (see
/// [`badge_overhang`]). The offsets are measured from the edges of the row.
fn badge_layer<'a>(
    badge: Element<'a, Message>,
    lane: Lane,
    tokens: &Tokens,
) -> Element<'a, Message> {
    let overhang = badge_overhang(lane.avatar, tokens);
    // The tile sits at the foot of the row, so its top is `badge_overhang(MD)` below the top.
    let top = (badge_overhang(avatar::MD, tokens) - overhang).max(0.0);
    // The tile is centred after the indent: its right edge is half a column past the centre.
    let right = ((lane.width - lane.indent) / 2.0 - tile_size(tokens) / 2.0 - overhang).max(0.0);
    container(badge)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding::ZERO.top(top).right(right))
        .align_x(Horizontal::Right)
        .align_y(Vertical::Top)
        .into()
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

/// A tile of the bar: `content` centred on a square button that sends `on_press`, with a radius.
/// A selected tile has the selection background and a ring; hovering any tile shows the hover
/// background, the press one while it is pressed. The button gives the pointer cursor.
fn tile<'a>(
    content: Element<'a, Message>,
    selected: bool,
    on_press: Message,
) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let side = tile_size(&tokens);
    let selected_background = selected.then_some(colors.bg_action_tertiary_selected);
    let hovered_background = colors.bg_action_tertiary_hovered;
    let pressed_background = colors.bg_subtle_primary;
    let ring = colors.border_focused;
    let ring_width = if selected { tokens.space.x0_5 } else { 0.0 };
    let radius = tokens.radius.md;
    let body = container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Horizontal::Center)
        .align_y(Vertical::Center);
    button_widget(body)
        .width(Length::Fixed(side))
        .height(Length::Fixed(side))
        .padding(Padding::ZERO)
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
                    color: ring,
                    width: ring_width,
                    radius: radius.into(),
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

/// The entries of the Home menu: "Mark all as read", then the "Show all rooms" toggle, checked
/// when it is on, then the "Create a space" action.
fn home_menu(show_all_rooms: bool) -> Menu<Message> {
    Menu::new(vec![
        Item::Action {
            label: t!("w10-spaces-mark-all-read"),
            icon: None,
            on_select: Some(Message::MarkAllRead(None)),
            destructive: false,
        },
        Item::Separator,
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

/// The entries of the menu of a space: "Mark all as read", Explore, Settings, then for a top-level
/// space Move up and Move down (the keyboard way to reorder it; a move past either end is
/// disabled), then Leave.
fn space_menu(space: &RoomId, place: Option<Place>) -> Menu<Message> {
    let mut items = vec![
        Item::Action {
            label: t!("w10-spaces-mark-all-read"),
            icon: None,
            on_select: Some(Message::MarkAllRead(Some(space.clone()))),
            destructive: false,
        },
        Item::Separator,
        Item::Action {
            label: t!("w6-spaces-explore-rooms"),
            icon: Some(Icon::Explore),
            on_select: Some(Message::Explore(space.clone())),
            destructive: false,
        },
        Item::Action {
            label: t!("w16-spaces-invite"),
            icon: Some(Icon::UserAdd),
            on_select: Some(Message::Invite(space.clone())),
            destructive: false,
        },
        Item::Action {
            label: t!("w6-spaces-settings"),
            icon: Some(Icon::Settings),
            on_select: Some(Message::Settings(space.clone())),
            destructive: false,
        },
    ];
    if let Some(place) = place {
        items.push(Item::Action {
            label: t!("w11-spaces-move-up"),
            icon: Some(Icon::ChevronUp),
            on_select: (place.at > 0).then(|| Message::Move(space.clone(), place.at - 1)),
            destructive: false,
        });
        items.push(Item::Action {
            label: t!("w11-spaces-move-down"),
            icon: Some(Icon::ChevronDown),
            on_select: (place.at + 1 < place.count)
                .then(|| Message::Move(space.clone(), place.at + 1)),
            destructive: false,
        });
    }
    items.push(Item::Separator);
    items.push(Item::Action {
        label: t!("w6-spaces-leave"),
        icon: Some(Icon::Leave),
        on_select: Some(Message::Leave(space.clone())),
        destructive: true,
    });
    Menu::new(items)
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
            order: None,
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
        let collapsed = rows(&spaces, &HashSet::new(), &[]);
        assert_eq!(ids(&collapsed), vec!["!a:x"]);
        assert!(collapsed[0].expandable);
        assert!(!collapsed[0].expanded);

        let open = rows(&spaces, &all_expanded(&spaces), &[]);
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
        let open = rows(&spaces, &all_expanded(&spaces), &[]);
        assert_eq!(ids(&open), vec!["!t:x", "!a:x", "!b:x"]);

        // Two spaces that are only each other's parent: the first becomes a top-level row, the
        // other shows under it, once.
        let loop_only = vec![space("!x:x", &["!y:x"]), space("!y:x", &["!x:x"])];
        let open = rows(&loop_only, &all_expanded(&loop_only), &[]);
        assert_eq!(ids(&open), vec!["!x:x", "!y:x"]);
        assert_eq!(ids(&rows(&loop_only, &HashSet::new(), &[])), vec!["!x:x"]);
    }

    #[test]
    fn root_order_puts_named_spaces_first() {
        let spaces = vec![space("!a:x", &[]), space("!b:x", &[]), space("!c:x", &[])];
        // The named spaces come in their order; the others keep the core's order after them.
        let order = [
            RoomId::from("!c:x"),
            RoomId::from("!a:x"),
            RoomId::from("!gone:x"),
        ];
        let shown = rows(&spaces, &HashSet::new(), &order);
        assert_eq!(ids(&shown), vec!["!c:x", "!a:x", "!b:x"]);
    }

    /// The action of `menu` labelled `label`: its `on_select`, `None` when it is disabled.
    fn action<'a>(menu: &'a Menu<Message>, label: &str) -> Option<&'a Option<Message>> {
        menu.items().iter().find_map(|item| match item {
            Item::Action {
                label: text,
                on_select,
                ..
            } if text.as_str() == label => Some(on_select),
            _ => None,
        })
    }

    #[test]
    fn top_level_menu_moves_within_the_bar() {
        let id = RoomId::from("!a:x");
        let first = space_menu(&id, Some(Place { at: 0, count: 2 }));
        let up = t!("w11-spaces-move-up");
        let down = t!("w11-spaces-move-down");
        assert!(matches!(action(&first, &up), Some(None)));
        assert!(matches!(
            action(&first, &down),
            Some(Some(Message::Move(_, 1)))
        ));

        let last = space_menu(&id, Some(Place { at: 1, count: 2 }));
        assert!(matches!(
            action(&last, &up),
            Some(Some(Message::Move(_, 0)))
        ));
        assert!(matches!(action(&last, &down), Some(None)));
    }

    #[test]
    fn home_menu_has_mark_all_read() {
        let menu = home_menu(false);
        let label = t!("w10-spaces-mark-all-read");
        assert!(matches!(
            menu.items().first(),
            Some(Item::Action {
                label: text,
                on_select: Some(Message::MarkAllRead(None)),
                ..
            }) if text.as_str() == label
        ));
    }

    #[test]
    fn space_menu_has_mark_all_read() {
        let id = RoomId::from("!b:x");
        let menu = space_menu(&id, None);
        let label = t!("w10-spaces-mark-all-read");
        assert!(matches!(
            action(&menu, &label),
            Some(Some(Message::MarkAllRead(Some(space)))) if *space == id
        ));
    }

    #[test]
    fn space_menu_has_invite() {
        let id = RoomId::from("!b:x");
        let menu = space_menu(&id, None);
        assert!(matches!(
            action(&menu, &t!("w16-spaces-invite")),
            Some(Some(Message::Invite(space))) if *space == id
        ));
    }

    #[test]
    fn child_menu_has_no_move() {
        let menu = space_menu(&RoomId::from("!b:x"), None);
        assert!(action(&menu, &t!("w11-spaces-move-up")).is_none());
        assert!(action(&menu, &t!("w11-spaces-move-down")).is_none());
        assert!(action(&menu, &t!("w6-spaces-leave")).is_some());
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

    fn shown(id: &str, depth: usize, place: usize) -> Shown {
        Shown {
            id: RoomId::from(id),
            depth,
            expandable: false,
            expanded: false,
            place,
        }
    }

    #[test]
    fn rows_height_fits_every_row_when_room_allows() {
        // Three rows of 40 px beside 100 px of other parts, in 1000 px: all of them.
        assert_eq!(rows_height(3, 40.0, 100.0, 1000.0), 120.0);
        assert_eq!(rows_height(0, 40.0, 100.0, 1000.0), 0.0);
    }

    #[test]
    fn rows_height_takes_the_room_left_when_rows_do_not_fit() {
        // Thirty rows do not fit in 500 px beside 100 px: the list gets the 400 px left.
        assert_eq!(rows_height(30, 40.0, 100.0, 500.0), 400.0);
        // No room at all, or less than the other parts: no row height, never negative.
        assert_eq!(rows_height(30, 40.0, 100.0, 50.0), 0.0);
        assert_eq!(rows_height(30, 40.0, 100.0, 0.0), 0.0);
    }

    #[test]
    fn row_height_is_the_tile_and_the_room_of_its_badge() {
        let tokens = theme::active();
        assert_eq!(
            row_height(&tokens),
            tile_size(&tokens) + badge_overhang(avatar::MD, &tokens)
        );
        // The chevron is laid over the tile, so it is no taller than the tile.
        assert!(CHEVRON_SIZE <= tile_size(&tokens));
    }

    #[test]
    fn column_width_takes_the_scrollbar_gutter_only_when_rows_overflow() {
        let tokens = theme::active();
        assert_eq!(column_width(&tokens, false), BAR_WIDTH);
        assert_eq!(
            column_width(&tokens, true),
            BAR_WIDTH - SCROLLBAR_WIDTH - tokens.space.x1
        );
        // Even with the gutter, a tile fits in the column.
        assert!(column_width(&tokens, true) >= tile_size(&tokens));
    }

    #[test]
    fn overflows_only_when_the_rows_do_not_fit_the_list() {
        assert!(!overflows(3, 44.0, 132.0));
        assert!(overflows(4, 44.0, 132.0));
        assert!(!overflows(0, 44.0, 0.0));
    }

    /// The horizontal span of the tile of `lane`: centred after its indent.
    fn tile_span(lane: Lane, tokens: &Tokens) -> (f32, f32) {
        let left = lane.indent + (lane.width - lane.indent - tile_size(tokens)) / 2.0;
        (left, left + tile_size(tokens))
    }

    #[test]
    fn every_row_keeps_its_tile_and_badge_in_the_column() {
        let tokens = theme::active();
        for overflowing in [false, true] {
            for depth in 0..=8 {
                let lane = lane_for(depth, overflowing, &tokens);
                let (left, right) = tile_span(lane, &tokens);
                assert!(lane.indent >= 0.0, "depth {depth}: negative indent");
                assert!(left >= lane.indent, "depth {depth}: tile under its indent");
                let badge_right = right + badge_overhang(lane.avatar, &tokens);
                assert!(
                    badge_right <= lane.width + 0.001,
                    "depth {depth}, overflowing {overflowing}: badge leaves the column"
                );
            }
        }
    }

    #[test]
    fn top_level_tiles_share_the_centre_line_of_home() {
        let tokens = theme::active();
        for overflowing in [false, true] {
            let lane = lane_for(0, overflowing, &tokens);
            let (left, right) = tile_span(lane, &tokens);
            assert!(((left + right) / 2.0 - lane.width / 2.0).abs() < 0.001);
        }
    }

    #[test]
    fn child_rows_indent_a_little_then_stop_at_the_room_left() {
        let tokens = theme::active();
        assert_eq!(lane_for(0, false, &tokens).indent, 0.0);
        assert_eq!(lane_for(1, false, &tokens).indent, tokens.space.x1);
        // Deep children stop at the most the column allows, so they stay visible.
        let deep = lane_for(9, false, &tokens);
        assert_eq!(deep.indent, max_indent(BAR_WIDTH, avatar::MD, &tokens));
        let deep = lane_for(9, true, &tokens);
        assert_eq!(deep.avatar, avatar::SM);
        assert_eq!(
            deep.indent,
            max_indent(column_width(&tokens, true), avatar::SM, &tokens)
        );
    }

    #[test]
    fn drop_line_on_last_slot_is_drawn_on_last_row() {
        // Two top-level rows, the second with a child: the rows in list order.
        let rows = [
            shown("!a:x", 0, 0),
            shown("!b:x", 0, 1),
            shown("!c:x", 1, 1),
        ];
        let count = 2;
        let decide = |drop: Option<usize>| -> Vec<(bool, bool)> {
            rows.iter()
                .enumerate()
                .map(|(at, row)| drop_lines(row, at + 1 == rows.len(), drop, count))
                .collect()
        };
        // No drag: no line.
        assert_eq!(decide(None), vec![(false, false); 3]);
        // Before the second top-level row: its top edge only.
        assert_eq!(
            decide(Some(1)),
            vec![(false, false), (true, false), (false, false)]
        );
        // After the last top-level row: the bottom of the last row, its child, and nothing else.
        assert_eq!(
            decide(Some(2)),
            vec![(false, false), (false, false), (false, true)]
        );
    }
}
