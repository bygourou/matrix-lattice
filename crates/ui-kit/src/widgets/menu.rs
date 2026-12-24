//! Menus (W5.3c): a list of actions that opens from a trigger ([`menu_button`]) or from a
//! right click on a region ([`context_menu`]). Both draw the same list, as an overlay on
//! top of the page, with the active tokens ([`theme::active`], read when the menu is built).
//!
//! - [`Menu`] is the data: [`Item::Action`] (label, optional icon, `on_select`, destructive),
//!   [`Item::Separator`] and [`Item::Header`]. An action with `on_select: None` is disabled:
//!   it is drawn with `text_disabled` and sends nothing.
//! - The caller owns the open state. [`menu_button`] takes `open` and sends `on_toggle`;
//!   [`context_menu`] takes a [`ContextMenuState`] and sends `on_open` with the pointer
//!   position, then `on_close`.
//! - The list closes on Escape, on a press outside the list and the trigger, and after an
//!   action is chosen (the action's message is sent first, then the close message).
//! - The list is placed below its trigger (or at the pointer), flipped above when it would
//!   leave the window, kept [`EDGE_MARGIN`] from every window edge and [`ANCHOR_GAP`] from its
//!   trigger (see [`place`]). It scrolls when it is taller than [`MAX_HEIGHT`].
//! - [`popover`] opens any content in the same panel, anchored to its trigger (the reaction
//!   picker). Its content is laid out at its own size, up to the window.
//!
//! Keyboard gap (D24): in iced 0.14 a button cannot take keyboard focus, so a menu cannot be
//! opened with Tab and Enter, and the arrow keys do not move between items. Escape does close
//! an open menu. Tracked in plan W5 5.13.

use std::time::Duration;

use crate::theme::fonts::text;
use iced::advanced::layout::{self, Layout};
use iced::advanced::text::Wrapping;
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{Clipboard, Shell, Widget, mouse, overlay, renderer};
use iced::keyboard::{self, Key, key::Named};
use iced::widget::button::{self as button_style, Status};
use iced::widget::{Button, Space, button, column, container, row, scrollable};
use iced::{
    Alignment, Border, Element, Event, Length, Padding, Point, Rectangle, Renderer, Size, Theme,
    Vector,
};

use core_api::MxcUri;

use super::avatar::Avatar;
use super::badge;
use super::ellipsis::ellipsis;
use super::icon::{self, Icon};
use super::input_shield;
use super::motion;
use super::rich_text::emoji;
use super::separator;
use super::shadow::shadowed;
use super::tooltip::{self, Position};
use crate::theme::{self, Tokens, fonts};

/// How far an open list starts below its place, in logical pixels: it slides up into it.
const OPEN_OFFSET: f32 = 4.0;

/// How long an open list takes to slide into place.
const OPEN_DURATION: Duration = Duration::from_millis(120);

/// Width of the list, in logical pixels.
pub const MENU_WIDTH: f32 = 240.0;

/// Height above which the list scrolls, in logical pixels.
pub const MAX_HEIGHT: f32 = 360.0;

/// Height of an action row, in logical pixels (Element's context menu item).
/// The minimum height of an action row, in logical pixels. A label that wraps makes its row
/// taller, so the rows never overlap.
pub const ITEM_HEIGHT: f32 = 36.0;

/// Gap kept between a list and the window edges, in logical pixels (`tokens.space.x2`).
pub const EDGE_MARGIN: f32 = 8.0;

/// Gap between a list and its trigger, in logical pixels (`tokens.space.x1`).
pub const ANCHOR_GAP: f32 = 4.0;

/// Size of an action's icon, in logical pixels.
const ICON_SIZE: f32 = 16.0;

/// Side of an account's avatar in its row, in logical pixels.
const ACCOUNT_AVATAR_SIZE: f32 = 24.0;

/// One entry of a menu.
#[derive(Clone)]
pub enum Item<M> {
    /// An action. `on_select: None` disables it. `destructive` draws it in the critical
    /// colour (delete, leave).
    Action {
        label: String,
        icon: Option<Icon>,
        on_select: Option<M>,
        destructive: bool,
    },
    /// An account of the account switcher: its avatar, its label with its user id under it, its
    /// dot, and a check mark on the account shown. Disabled (`enabled: false`), it is drawn with
    /// `text_disabled` and `hint` is its tooltip; `on_select` is sent when it is chosen while
    /// enabled.
    Account {
        avatar: AccountAvatar,
        label: String,
        sub: String,
        dot: Dot,
        checked: bool,
        enabled: bool,
        hint: Option<String>,
        on_select: Option<M>,
    },
    /// A thin rule between groups of actions.
    Separator,
    /// A non-interactive heading above a group of actions.
    Header(String),
    /// A single-line identifier under a heading (the own user ID): ellipsized at the right
    /// edge, unlike the descriptive labels that wrap.
    UserId(String),
}

impl<M> Item<M> {
    /// The same item, with its message turned by `f` (the screens build their items in their
    /// own message type, the host of the menu may draw them in another).
    pub fn map<N>(self, f: impl FnOnce(M) -> N) -> Item<N> {
        match self {
            Item::Action {
                label,
                icon,
                on_select,
                destructive,
            } => Item::Action {
                label,
                icon,
                on_select: on_select.map(f),
                destructive,
            },
            Item::Account {
                avatar,
                label,
                sub,
                dot,
                checked,
                enabled,
                hint,
                on_select,
            } => Item::Account {
                avatar,
                label,
                sub,
                dot,
                checked,
                enabled,
                hint,
                on_select: on_select.map(f),
            },
            Item::Separator => Item::Separator,
            Item::Header(text) => Item::Header(text),
            Item::UserId(text) => Item::UserId(text),
        }
    }
}

/// The entries of a menu, in order.
#[derive(Clone)]
pub struct Menu<M> {
    items: Vec<Item<M>>,
    /// Whether the list may grow to the window's height instead of [`MAX_HEIGHT`].
    fit_window: bool,
}

impl<M> Menu<M> {
    /// A menu of `items`, in order.
    pub fn new(items: Vec<Item<M>>) -> Self {
        Self {
            items,
            fit_window: false,
        }
    }

    /// Lets the list grow to the window's height before it scrolls, instead of [`MAX_HEIGHT`].
    /// For a menu whose last entries must stay in view on a short window (the user menu).
    pub fn fit_window(mut self) -> Self {
        self.fit_window = true;
        self
    }

    /// Whether the list may grow to the window's height (see [`Menu::fit_window`]).
    pub fn fits_window(&self) -> bool {
        self.fit_window
    }

    /// The largest size of the list: the menu width, and the height above which it scrolls
    /// (`None`: the window's height).
    fn max_size(&self) -> Option<Size> {
        if self.fit_window {
            None
        } else {
            Some(MENU_SIZE)
        }
    }

    /// The entries of the menu.
    pub fn items(&self) -> &[Item<M>] {
        &self.items
    }
}

/// Whether an item can be chosen: an action with a message, or an enabled account with one.
pub fn item_enabled<M>(item: &Item<M>) -> bool {
    match item {
        Item::Action { on_select, .. } => on_select.is_some(),
        Item::Account {
            enabled, on_select, ..
        } => *enabled && on_select.is_some(),
        Item::Separator | Item::Header(_) | Item::UserId(_) => false,
    }
}

/// The dot of an account: unread messages, a highlight (a mention or a keyword), or none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Dot {
    /// Nothing unread.
    #[default]
    None,
    /// Unread messages, and no highlight.
    Unread,
    /// A highlight: a mention or a keyword.
    Highlight,
}

impl Dot {
    /// The dot of `unread` messages, with `highlight` when one of them is a highlight.
    pub fn of(unread: u32, highlight: bool) -> Self {
        if highlight {
            Self::Highlight
        } else if unread > 0 {
            Self::Unread
        } else {
            Self::None
        }
    }
}

/// The dot drawn for `dot`: 8 px, as the room list draws its unread dots. `None` for no dot.
pub fn dot_element<'a, M: 'a>(dot: Dot) -> Option<Element<'a, M>> {
    match dot {
        Dot::None => None,
        Dot::Unread => Some(badge::unread_dot()),
        Dot::Highlight => Some(badge::dot(badge::Kind::Mention)),
    }
}

/// What the avatar of an account row is drawn from: the user id, the display name, the picture.
#[derive(Debug, Clone)]
pub struct AccountAvatar {
    /// The user id of the account.
    pub user_id: String,
    /// The display name of the account, if known.
    pub name: Option<String>,
    /// The picture of the account, if known.
    pub mxc: Option<MxcUri>,
}

/// The row of an account: its avatar, its label with `sub` under it, its dot, and a check mark
/// when it is the account shown. `on_press` is sent when the row is pressed (`None` disables it).
fn account_row<'a, M: Clone + 'a>(
    avatar: AccountAvatar,
    label: String,
    sub: String,
    dot: Dot,
    checked: bool,
    on_press: Option<M>,
) -> Element<'a, M> {
    let tokens = theme::active();
    let c = &tokens.colors;
    let has_name = avatar.name.as_deref().is_some_and(|name| !name.is_empty());
    let face: Element<'a, M> = Avatar::new(&avatar.user_id, avatar.name.as_deref())
        .mxc(avatar.mxc.as_ref())
        .size(ACCOUNT_AVATAR_SIZE)
        .view();
    // A display name is descriptive and wraps; a user ID shown in its place is ellipsized.
    let main: Element<'a, M> = if has_name {
        emoji::text(&label)
            .size(tokens.font.size_body_md)
            .width(Length::Fill)
            .wrapping(Wrapping::WordOrGlyph)
            .into()
    } else {
        ellipsis(label)
            .size(tokens.font.size_body_md)
            .width(Length::Fill)
            .into()
    };
    let mut lines: Vec<Element<'a, M>> = vec![main];
    if !sub.is_empty() {
        lines.push(
            ellipsis(sub)
                .size(tokens.font.size_body_sm)
                .color(c.text_secondary)
                .width(Length::Fill)
                .into(),
        );
    }
    let mut parts: Vec<Element<'a, M>> = vec![face, column(lines).width(Length::Fill).into()];
    parts.extend(dot_element(dot));
    if checked {
        parts.push(icon::icon(Icon::Check, ICON_SIZE, c.icon_primary));
    }
    let content = row(parts)
        .spacing(tokens.space.x2)
        .width(Length::Fill)
        .align_y(Alignment::Center);
    // The same minimum height as an action row (see `list`).
    let content = row![content, Space::new().height(ITEM_HEIGHT)]
        .width(Length::Fill)
        .align_y(Alignment::Center);
    let padding = Padding {
        top: tokens.space.x1,
        right: tokens.space.x4,
        bottom: tokens.space.x1,
        left: tokens.space.x3,
    };
    let style_tokens = tokens.clone();
    button(content)
        .width(Length::Fill)
        .height(Length::Shrink)
        .padding(padding)
        .on_press_maybe(on_press)
        .style(move |_, status| row_style(&style_tokens, status, false))
        .into()
}

/// The open state of a context menu: the window position it opened at, if open.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ContextMenuState {
    /// Where the menu opened: the point a popover published, in the space of its layout (the
    /// window, moved by the scroll of any list around it). `None` when closed.
    pub open_at: Option<Point>,
}

impl ContextMenuState {
    /// Opens the menu at `at`, replacing any position it had.
    pub fn open(&mut self, at: Point) {
        self.open_at = Some(at);
    }

    /// Closes the menu.
    pub fn close(&mut self) {
        self.open_at = None;
    }

    /// Whether the menu is open.
    pub fn is_open(&self) -> bool {
        self.open_at.is_some()
    }
}

/// The edge of the anchor a list lines up with, horizontally.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    /// The list's left edge is the anchor's left edge (menus, the default).
    Start,
    /// The list's right edge is the anchor's right edge (a trigger at the right of a bar).
    End,
}

/// Where a list of `size` goes in a window of `viewport`, for an `anchor` rectangle (the
/// trigger, or a zero-size rectangle at the pointer), lined up at the start of the anchor.
///
/// See [`place_aligned`].
pub fn place(anchor: Rectangle, size: Size, viewport: Size) -> Point {
    place_aligned(anchor, size, viewport, Align::Start)
}

/// Where a list of `size` goes in a window of `viewport`, for an `anchor` rectangle, lined up at
/// `align` with it.
///
/// Vertically: [`ANCHOR_GAP`] below the anchor when it fits; otherwise [`ANCHOR_GAP`] above it
/// when that fits; otherwise at the bottom of the window. Horizontally: at the anchor's left edge
/// ([`Align::Start`]) or with its right edge on the anchor's right edge ([`Align::End`]), moved
/// back inside the window when it would leave it. Every edge keeps [`EDGE_MARGIN`] from the
/// window, so the list never touches it.
pub fn place_aligned(anchor: Rectangle, size: Size, viewport: Size, align: Align) -> Point {
    let max_x = viewport.width - size.width - EDGE_MARGIN;
    let left = match align {
        Align::Start => anchor.x,
        Align::End => anchor.x + anchor.width - size.width,
    };
    let x = left.min(max_x).max(EDGE_MARGIN);
    let below = (anchor.y + anchor.height + ANCHOR_GAP).max(EDGE_MARGIN);
    let fits_below = below + size.height + EDGE_MARGIN <= viewport.height;
    let above = anchor.y - ANCHOR_GAP - size.height;
    let y = if fits_below {
        below
    } else if above >= EDGE_MARGIN {
        above
    } else {
        (viewport.height - EDGE_MARGIN - size.height).max(EDGE_MARGIN)
    };
    Point::new(x, y)
}

/// The style of a row in `status`. Hover and press fill the row with a visible token (the
/// secondary hover is too faint on dark); a destructive action is drawn in the critical text
/// colour; a disabled one in `text_disabled`.
pub fn row_style(tokens: &Tokens, status: Status, destructive: bool) -> button_style::Style {
    let c = &tokens.colors;
    let ink = if destructive {
        c.text_critical_primary
    } else {
        c.text_primary
    };
    let (background, text_color) = match status {
        Status::Disabled => (c.transparent, c.text_disabled),
        Status::Pressed => (c.bg_action_secondary_pressed, ink),
        Status::Hovered => (c.bg_action_tertiary_hovered, ink),
        Status::Active => (c.transparent, ink),
    };
    button_style::Style {
        background: Some(background.into()),
        text_color,
        border: Border {
            radius: tokens.radius.sm.into(),
            ..Border::default()
        },
        ..button_style::Style::default()
    }
}

/// The surface of the list: opaque canvas fill, an outline, rounded corners. Its raised shadow is
/// drawn by [`shadowed`], not by the style.
fn panel_style(tokens: &Tokens) -> container::Style {
    container::Style {
        background: Some(tokens.opaque_canvas().into()),
        text_color: Some(tokens.colors.text_primary),
        border: Border {
            color: tokens.colors.border_interactive_secondary,
            width: 1.0,
            radius: tokens.radius.lg.into(),
        },
        ..container::Style::default()
    }
}

/// Menu button: `trigger` opens and closes the list of `items`. `open` says whether the list
/// is shown; `on_toggle(open)` is sent to ask for the new state.
///
/// `enabled: false` disables the trigger (it sends nothing and the list cannot open). The
/// trigger is drawn from its own build: build it with the same `enabled` (for example
/// `button::secondary(label, enabled.then_some(..))`), because a button fixes its look when it
/// is built and this function cannot change it.
pub fn menu_button<'a, M: Clone + 'a>(
    trigger: Button<'a, M>,
    items: Menu<M>,
    open: bool,
    enabled: bool,
    on_toggle: impl Fn(bool) -> M,
) -> Element<'a, M> {
    let open = open && enabled;
    let trigger = trigger.on_press_maybe(enabled.then(|| on_toggle(!open)));
    let max = items.max_size();
    Element::new(Popover {
        base: trigger.into(),
        list: list_or_space(open, items),
        open: open.then_some(Anchor::Trigger),
        dismiss: on_toggle(false),
        on_open: None,
        max,
        align: Align::Start,
        close_on_release: true,
    })
}

/// Popover: `content` opens in a panel below `trigger` while `open` is set (flipped above it
/// when it would leave the window), lined up with the trigger's left edge. Escape, a press
/// outside the panel and the trigger send `on_dismiss`; the trigger itself is the caller's to
/// handle (its press may toggle `open`). A press in the panel does not close it: its content
/// closes it (see [`popover_end`]).
///
/// The panel has the look of the menus. The content is laid out at its own size, up to the
/// window, so it may be larger than a menu. While `open` is not set, `content` is not drawn.
pub fn popover<'a, M: Clone + 'a>(
    trigger: impl Into<Element<'a, M>>,
    content: impl Into<Element<'a, M>>,
    open: bool,
    on_dismiss: M,
) -> Element<'a, M> {
    popover_aligned(trigger, content, open, on_dismiss, Align::Start)
}

/// [`popover`], with the panel's right edge on the trigger's right edge: for a trigger at the
/// right of a bar (the composer's emoji button). Past the window's left edge, the panel is moved
/// back inside it.
pub fn popover_end<'a, M: Clone + 'a>(
    trigger: impl Into<Element<'a, M>>,
    content: impl Into<Element<'a, M>>,
    open: bool,
    on_dismiss: M,
) -> Element<'a, M> {
    popover_aligned(trigger, content, open, on_dismiss, Align::End)
}

/// The popover of [`popover`] and [`popover_end`], lined up at `align`.
fn popover_aligned<'a, M: Clone + 'a>(
    trigger: impl Into<Element<'a, M>>,
    content: impl Into<Element<'a, M>>,
    open: bool,
    on_dismiss: M,
    align: Align,
) -> Element<'a, M> {
    let list = if open {
        motion::appear_from(panel(content.into()), OPEN_OFFSET, OPEN_DURATION)
    } else {
        Space::new().into()
    };
    Element::new(Popover {
        base: trigger.into(),
        list,
        open: open.then_some(Anchor::Trigger),
        dismiss: on_dismiss,
        on_open: None,
        max: None,
        align,
        // A popover's content closes it itself (a pick sends its close message): a press in
        // the panel, on a tab or a swatch, must not close it.
        close_on_release: false,
    })
}

/// Context menu: a right click on `content` sends `on_open(position)`. While `state` is open,
/// the list of `items` shows at that position. Closing (Escape, a press outside, a chosen
/// action) sends `on_close`.
pub fn context_menu<'a, M: Clone + 'a>(
    content: impl Into<Element<'a, M>>,
    items: Menu<M>,
    state: &ContextMenuState,
    on_open: impl Fn(Point) -> M + 'a,
    on_close: M,
) -> Element<'a, M> {
    // The list's own limit, as a menu button's: a fitted list grows to the window's height.
    let max = items.max_size();
    Element::new(Popover {
        base: content.into(),
        list: list_or_space(state.is_open(), items),
        open: state.open_at.map(Anchor::Point),
        dismiss: on_close,
        on_open: Some(Box::new(on_open)),
        max,
        align: Align::Start,
        close_on_release: true,
    })
}

/// The largest size of a menu's list: its width, and the height above which it scrolls.
const MENU_SIZE: Size = Size::new(MENU_WIDTH, MAX_HEIGHT);

/// The list when open, an empty element when closed (the list keeps its tree slot).
fn list_or_space<'a, M: Clone + 'a>(open: bool, items: Menu<M>) -> Element<'a, M> {
    if open {
        motion::appear_from(list(items), OPEN_OFFSET, OPEN_DURATION)
    } else {
        Space::new().into()
    }
}

/// `content` in the panel of the menus: canvas fill, outline, radius, shadow, no padding (the
/// content keeps its own inset).
fn panel<'a, M: 'a>(content: Element<'a, M>) -> Element<'a, M> {
    let tokens = theme::active();
    let shadow = tokens.shadow.raised;
    let radius = tokens.radius.lg;
    // The whole panel takes the pointer: a gap between its children must not reach the screen
    // under the popover (the timeline behind the GIF picker, say).
    input_shield::shield(shadowed(
        container(content).style(move |_| panel_style(&tokens)),
        shadow,
        radius,
    ))
}

/// The list of `menu`, drawn with the active tokens. Shared by [`menu_button`] and
/// [`context_menu`].
fn list<'a, M: Clone + 'a>(menu: Menu<M>) -> Element<'a, M> {
    let tokens = theme::active();
    let c = &tokens.colors;
    let rows: Vec<Element<'a, M>> = menu
        .items
        .into_iter()
        .map(|item| match item {
            Item::Action {
                label,
                icon: glyph,
                on_select,
                destructive,
            } => {
                let enabled = on_select.is_some();
                let icon_tint = if !enabled {
                    c.text_disabled
                } else if destructive {
                    c.text_critical_primary
                } else {
                    c.icon_secondary
                };
                let mut parts: Vec<Element<'a, M>> = Vec::new();
                if let Some(glyph) = glyph {
                    parts.push(icon::icon(glyph, ICON_SIZE, icon_tint));
                }
                parts.push(
                    text(label)
                        .size(tokens.font.size_body_md)
                        .width(Length::Fill)
                        .wrapping(Wrapping::WordOrGlyph)
                        .into(),
                );
                let style_tokens = tokens.clone();
                let padding = Padding {
                    top: 0.0,
                    right: tokens.space.x4,
                    bottom: 0.0,
                    left: tokens.space.x3,
                };
                let content = row(parts)
                    .width(Length::Fill)
                    .spacing(tokens.space.x2)
                    .align_y(Alignment::Center);
                // The spacer is as tall as the minimum, so the row is at least ITEM_HEIGHT and
                // grows with a label that wraps (the content is centred on the row).
                let content = row![content, Space::new().height(ITEM_HEIGHT)]
                    .width(Length::Fill)
                    .align_y(Alignment::Center);
                button(content)
                    .width(Length::Fill)
                    .height(Length::Shrink)
                    .padding(padding)
                    .on_press_maybe(on_select)
                    .style(move |_, status| row_style(&style_tokens, status, destructive))
                    .into()
            }
            Item::Account {
                avatar,
                label,
                sub,
                dot,
                checked,
                enabled,
                hint,
                on_select,
            } => {
                let on_press = if enabled { on_select } else { None };
                let row = account_row(avatar, label, sub, dot, checked, on_press);
                match (enabled, hint) {
                    (false, Some(hint)) => tooltip::tooltip(row, &hint, Position::Right),
                    _ => row,
                }
            }
            Item::Separator => container(separator::horizontal())
                .width(Length::Fill)
                .padding([tokens.space.x1, tokens.space.x0])
                .into(),
            Item::Header(label) => container(
                emoji::text(&label)
                    .size(tokens.font.size_body_sm)
                    .font(fonts::weight(tokens.font.weight_semibold))
                    .color(tokens.colors.text_secondary)
                    .width(Length::Fill)
                    .wrapping(Wrapping::WordOrGlyph),
            )
            .padding([tokens.space.x2, tokens.space.x3])
            .into(),
            Item::UserId(label) => {
                let padding = Padding {
                    top: 0.0,
                    right: tokens.space.x4,
                    bottom: 0.0,
                    left: tokens.space.x3,
                };
                let content = row![
                    ellipsis(label)
                        .size(tokens.font.size_body_md)
                        .color(c.text_secondary)
                        .width(Length::Fill),
                    Space::new().height(ITEM_HEIGHT),
                ]
                .width(Length::Fill)
                .align_y(Alignment::Center);
                container(content)
                    .width(Length::Fill)
                    .padding(padding)
                    .into()
            }
        })
        .collect();
    let panel = tokens.clone();
    let padding = tokens.space.x1;
    let shadow = panel.shadow.raised;
    let radius = panel.radius.lg;
    input_shield::shield(shadowed(
        container(scrollable(column(rows).width(Length::Fill)))
            .width(MENU_WIDTH)
            .padding(padding)
            .style(move |_| panel_style(&panel)),
        shadow,
        radius,
    ))
}

/// Where the list opens: below the trigger, or at a point.
#[derive(Clone, Copy)]
enum Anchor {
    Trigger,
    Point(Point),
}

/// A base control with a list that is shown as an overlay while `open` is set. The list is
/// always a child of the widget, so its state survives while it is open.
struct Popover<'a, M> {
    base: Element<'a, M>,
    list: Element<'a, M>,
    open: Option<Anchor>,
    /// Sent when the list asks to close (Escape, a press outside, an action chosen).
    dismiss: M,
    /// Sent with the pointer position on a right click on the base (context menus only).
    on_open: Option<Box<dyn Fn(Point) -> M + 'a>>,
    /// The largest size the list is laid out in; `None` for the window.
    max: Option<Size>,
    /// The edge of the anchor the list lines up with.
    align: Align,
    /// Whether a left release inside the list closes it. True for menus, whose chosen action
    /// closes them; false for popovers, whose content decides when it closes.
    close_on_release: bool,
}

impl<'a, M: Clone + 'a> Widget<M, Theme, Renderer> for Popover<'a, M> {
    fn size(&self) -> Size<Length> {
        self.base.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let base = self
            .base
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        layout::Node::with_children(base.size(), vec![base])
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.base.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout.child(0),
            cursor,
            viewport,
        );
    }

    fn children(&self) -> Vec<Tree> {
        vec![
            Tree::new(self.base.as_widget()),
            Tree::new(self.list.as_widget()),
        ]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[self.base.as_widget(), self.list.as_widget()]);
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.base.as_widget_mut().operate(
            &mut tree.children[0],
            layout.child(0),
            renderer,
            operation,
        );
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        self.base.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout.child(0),
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        if shell.is_event_captured() {
            return;
        }
        if let (Some(on_open), Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right))) =
            (&self.on_open, event)
            && let Some(position) = cursor.position_over(layout.bounds())
        {
            shell.publish(on_open(position));
            shell.capture_event();
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.base.as_widget().mouse_interaction(
            &tree.children[0],
            layout.child(0),
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        let (base_tree, list_tree) = tree.children.split_at_mut(1);
        let Some(anchor) = self.open else {
            return self.base.as_widget_mut().overlay(
                &mut base_tree[0],
                layout.child(0),
                renderer,
                viewport,
                translation,
            );
        };
        let anchor = match anchor {
            Anchor::Trigger => layout.bounds() + translation,
            // A point a popover published is in its layout's space, as a trigger's bounds are:
            // the translation (a scroll's) takes it to the window.
            Anchor::Point(point) => Rectangle::new(point + translation, Size::ZERO),
        };
        Some(overlay::Element::new(Box::new(PopoverOverlay {
            list: &mut self.list,
            tree: &mut list_tree[0],
            anchor,
            dismiss: self.dismiss.clone(),
            max: self.max,
            align: self.align,
            close_on_release: self.close_on_release,
        })))
    }
}

/// The open list: laid out at [`place`] next to its anchor, and handling the events that
/// close it.
struct PopoverOverlay<'a, 'b, M> {
    list: &'b mut Element<'a, M>,
    tree: &'b mut Tree,
    /// The trigger's bounds, or a zero-size rectangle at the pointer.
    anchor: Rectangle,
    dismiss: M,
    /// The largest size of the list; `None` for the window.
    max: Option<Size>,
    /// The edge of the anchor the list lines up with.
    align: Align,
    /// Whether a left release inside the list closes it (see [`Popover::close_on_release`]).
    close_on_release: bool,
}

impl<M: Clone> overlay::Overlay<M, Theme, Renderer> for PopoverOverlay<'_, '_, M> {
    fn layout(&mut self, renderer: &Renderer, bounds: Size) -> layout::Node {
        let limits = layout::Limits::new(Size::ZERO, self.max.unwrap_or(bounds));
        let node = self
            .list
            .as_widget_mut()
            .layout(self.tree, renderer, &limits);
        let position = place_aligned(self.anchor, node.size(), bounds, self.align);
        layout::Node::with_children(bounds, vec![node.move_to(position)])
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        self.list.as_widget().draw(
            &*self.tree,
            renderer,
            theme,
            style,
            layout.child(0),
            cursor,
            &layout.bounds(),
        );
    }

    fn operate(&mut self, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        // The drive reaches only the topmost overlay: an open menu is one (not drawn).
        operation.custom(
            None,
            layout.bounds(),
            &mut crate::widgets::accessible::OverlayLayer,
        );
        self.list
            .as_widget_mut()
            .operate(self.tree, layout.child(0), renderer, operation);
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
    ) {
        if let Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(Named::Escape),
            ..
        }) = event
        {
            shell.publish(self.dismiss.clone());
            shell.capture_event();
            return;
        }
        let list_bounds = layout.child(0).bounds();
        if let Event::Mouse(mouse::Event::ButtonPressed(_)) = event
            && !cursor.is_over(list_bounds)
            && !cursor.is_over(self.anchor)
        {
            shell.publish(self.dismiss.clone());
        }
        self.list.as_widget_mut().update(
            self.tree,
            event,
            layout.child(0),
            cursor,
            renderer,
            clipboard,
            shell,
            &layout.bounds(),
        );
        // The list captures the release of a chosen action: a menu closes after its message. A
        // popover stays open: its tabs and swatches capture the release too.
        if self.close_on_release
            && let Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) = event
            && shell.is_event_captured()
            && cursor.is_over(list_bounds)
        {
            shell.publish(self.dismiss.clone());
        }
    }

    /// The list's own overlays (a pick list's menu, say) sit above the panel. Without this they
    /// are never built: the list's first press only opens them, and the press on the list's
    /// rows would close the popover as a press outside it.
    fn overlay<'b>(
        &'b mut self,
        layout: Layout<'b>,
        renderer: &Renderer,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        let viewport = layout.bounds();
        self.list.as_widget_mut().overlay(
            &mut *self.tree,
            layout.child(0),
            renderer,
            &viewport,
            Vector::ZERO,
        )
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.list.as_widget().mouse_interaction(
            &*self.tree,
            layout.child(0),
            cursor,
            &layout.bounds(),
            renderer,
        )
    }
}

#[cfg(test)]
mod tests {
    use iced::Background;
    use iced::Color;
    use iced::advanced::renderer::Headless;
    use iced_test::runtime::user_interface::{Cache, UserInterface};

    use super::*;

    /// The fill of a style, when it is a plain colour.
    fn fill(style: &button_style::Style) -> Option<Color> {
        match style.background {
            Some(Background::Color(colour)) => Some(colour),
            _ => None,
        }
    }

    fn action(on_select: Option<u8>) -> Item<u8> {
        Item::Action {
            label: "Rename".to_owned(),
            icon: None,
            on_select,
            destructive: false,
        }
    }

    #[test]
    fn item_enabled_follows_message() {
        assert!(item_enabled(&action(Some(1))));
        assert!(!item_enabled(&action(None)));
        assert!(!item_enabled::<u8>(&Item::Separator));
        assert!(!item_enabled::<u8>(&Item::Header("Room".to_owned())));
    }

    #[test]
    fn menus_are_opaque_on_a_glass_canvas() {
        let mut tokens = Tokens::dark();
        tokens.colors.bg_canvas_default.a = 0.5;
        let style = panel_style(&tokens);
        match style.background {
            Some(Background::Color(colour)) => assert_eq!(colour.a, 1.0),
            other => panic!("expected a colour, got {other:?}"),
        }
    }

    #[test]
    fn menu_hover_and_destructive_colours_use_tokens() {
        let tokens = Tokens::default();
        let c = &tokens.colors;

        let hovered = row_style(&tokens, Status::Hovered, false);
        assert_eq!(fill(&hovered), Some(c.bg_action_tertiary_hovered));
        assert_eq!(hovered.text_color, c.text_primary);

        let destructive = row_style(&tokens, Status::Active, true);
        assert_eq!(destructive.text_color, c.text_critical_primary);
        assert_eq!(fill(&destructive), Some(c.transparent));

        let disabled = row_style(&tokens, Status::Disabled, true);
        assert_eq!(disabled.text_color, c.text_disabled);
    }

    fn account_row_item(checked: bool, enabled: bool, on_select: Option<u8>) -> Item<u8> {
        Item::Account {
            avatar: AccountAvatar {
                user_id: "@bob:example.org".to_owned(),
                name: Some("Bob".to_owned()),
                mxc: None,
            },
            label: "Bob".to_owned(),
            sub: "@bob:example.org".to_owned(),
            dot: Dot::Unread,
            checked,
            enabled,
            hint: Some("End the call first".to_owned()),
            on_select,
        }
    }

    fn account(enabled: bool, on_select: Option<u8>) -> Item<u8> {
        account_row_item(false, enabled, on_select)
    }

    #[test]
    fn account_is_chosen_only_when_enabled_and_sending() {
        assert!(item_enabled(&account(true, Some(1))));
        assert!(
            !item_enabled(&account(false, Some(1))),
            "disabled stays disabled"
        );
        assert!(
            !item_enabled(&account(true, None)),
            "no message, nothing to send"
        );
    }

    #[test]
    fn dot_follows_unread_and_highlight() {
        assert_eq!(Dot::of(0, false), Dot::None);
        assert_eq!(Dot::of(3, false), Dot::Unread);
        assert_eq!(Dot::of(0, true), Dot::Highlight);
        assert_eq!(Dot::of(3, true), Dot::Highlight);
        assert!(dot_element::<u8>(Dot::None).is_none());
        assert!(dot_element::<u8>(Dot::Unread).is_some());
        assert!(dot_element::<u8>(Dot::Highlight).is_some());
    }

    /// The account rows build with and without a check mark, and disabled with a tooltip: the list
    /// is laid out from them without a panic.
    #[test]
    fn account_rows_build_checked_and_disabled() {
        let shown = account_row_item(true, true, Some(1));
        let menu = Menu::new(vec![shown, Item::Separator, account(false, Some(2))]);
        let _list: Element<'_, u8> = list(menu);
    }

    #[test]
    fn menu_item_height_is_36() {
        assert_eq!(ITEM_HEIGHT, 36.0);
    }

    #[test]
    fn menus_scroll_at_max_height_unless_they_fit_the_window() {
        let plain: Menu<()> = Menu::new(Vec::new());
        assert_eq!(plain.max_size(), Some(MENU_SIZE));
        let fitted: Menu<()> = Menu::new(Vec::new()).fit_window();
        assert_eq!(
            fitted.max_size(),
            None,
            "the window bounds the list instead"
        );
    }

    #[test]
    fn context_menu_state_open_close() {
        let mut state = ContextMenuState::default();
        assert!(!state.is_open());
        state.open(Point::new(12.0, 34.0));
        assert!(state.is_open());
        assert_eq!(state.open_at, Some(Point::new(12.0, 34.0)));
        state.open(Point::new(5.0, 6.0));
        assert_eq!(state.open_at, Some(Point::new(5.0, 6.0)));
        state.close();
        assert!(!state.is_open());
        assert_eq!(state, ContextMenuState::default());
    }

    #[test]
    fn popover_position_flips_when_it_would_overflow() {
        let viewport = Size::new(800.0, 600.0);
        let list = Size::new(200.0, 300.0);

        // Room below the trigger: the list opens under it, one gap down.
        let trigger = Rectangle::new(Point::new(100.0, 20.0), Size::new(80.0, 30.0));
        assert_eq!(place(trigger, list, viewport), Point::new(100.0, 54.0));

        // No room below, room above: the list flips above the trigger, one gap up.
        let low = Rectangle::new(Point::new(100.0, 500.0), Size::new(80.0, 30.0));
        assert_eq!(place(low, list, viewport), Point::new(100.0, 196.0));

        // Right edge: the list moves left to keep the margin from the window.
        let right = Rectangle::new(Point::new(700.0, 20.0), Size::new(80.0, 30.0));
        assert_eq!(place(right, list, viewport), Point::new(592.0, 54.0));

        // A pointer where neither side fits in a short window: pinned to the bottom, kept
        // inside the margin.
        let pointer = Rectangle::new(Point::new(10.0, 150.0), Size::ZERO);
        let short = Size::new(800.0, 200.0);
        assert_eq!(place(pointer, list, short), Point::new(10.0, 8.0));
    }

    /// The source dropdown of the GIF picker, in the popover it opens in (the composer's GIF
    /// button). The dropdown is labelled "Source", as the picker labels it.
    fn source_popover() -> Element<'static, String> {
        let trigger: Element<'static, String> = Space::new().width(80.0).height(30.0).into();
        let sources = crate::widgets::accessible::labelled(
            crate::widgets::dropdown::dropdown(
                vec!["Giphy".to_owned(), "Klipy".to_owned()],
                Some("Klipy".to_owned()),
                "Source",
                |choice: String| choice,
            ),
            "Source",
        );
        popover(trigger, sources, true, "dismissed".to_owned())
    }

    /// The bounds of the accessible label "Source", as an operation reports them (overlays too).
    struct SourceBounds(Option<Rectangle>);

    impl Operation for SourceBounds {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
            operate(self);
        }

        fn custom(
            &mut self,
            _id: Option<&iced::advanced::widget::Id>,
            bounds: Rectangle,
            state: &mut dyn std::any::Any,
        ) {
            if let Some(label) = state.downcast_ref::<crate::widgets::accessible::AccessibleLabel>()
                && label.0 == "Source"
            {
                self.0 = Some(bounds);
            }
        }
    }

    /// One press and release at `at` on the source popover, built fresh so the overlays are laid
    /// out. The messages sent go to `messages`.
    fn press(
        cache: Cache,
        renderer: &mut iced::Renderer,
        window: Size,
        at: Point,
        messages: &mut Vec<String>,
    ) -> Cache {
        let mut ui = UserInterface::build(source_popover(), window, cache, renderer);
        let events = [
            Event::Mouse(mouse::Event::CursorMoved { position: at }),
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ];
        let _ = ui.update(
            &events,
            mouse::Cursor::Available(at),
            renderer,
            &mut iced::advanced::clipboard::Null,
            messages,
        );
        ui.into_cache()
    }

    #[test]
    fn a_pick_list_in_a_popover_opens_its_menu_and_sends_the_pick() {
        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            iced::Font::DEFAULT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("a tiny-skia renderer");
        let window = Size::new(400.0, 300.0);

        let mut ui =
            UserInterface::build(source_popover(), window, Cache::default(), &mut renderer);
        let mut bounds = SourceBounds(None);
        ui.operate(&renderer, &mut bounds);
        let field = bounds.0.expect("the source dropdown is labelled");
        let cache = ui.into_cache();

        // The first press on the field opens the list: it sends nothing. The second press is on
        // the first row, just under the field, and picks Giphy (Klipy is the selected one).
        let mut messages = Vec::new();
        let cache = press(cache, &mut renderer, window, field.center(), &mut messages);
        assert!(messages.is_empty(), "opening the list sends nothing");
        // The list hangs 4px below the field and its first row is 36.8px tall: aim at its middle.
        let row = Point::new(field.center().x, field.y + field.height + 20.0);
        let _ = press(cache, &mut renderer, window, row, &mut messages);
        assert_eq!(messages, vec!["Giphy".to_owned()]);
    }

    #[test]
    fn a_popover_over_tiles_takes_the_pointer_over_its_whole_panel() {
        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            iced::Font::DEFAULT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("a tiny-skia renderer");
        let window = Size::new(400.0, 300.0);
        let base: Element<'static, String> =
            iced::widget::mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
                .on_move(|point| format!("base {point:?}"))
                .into();
        let content: Element<'static, String> =
            container(Space::new().width(100.0).height(100.0)).into();
        let popover: Element<'static, String> = Element::new(Popover {
            base,
            list: panel(content),
            open: Some(Anchor::Point(Point::new(100.0, 100.0))),
            dismiss: "dismissed".to_owned(),
            on_open: None,
            max: None,
            align: Align::Start,
            close_on_release: false,
        });
        let mut ui = UserInterface::build(popover, window, Cache::default(), &mut renderer);
        let mut messages = Vec::new();
        // The pointer is over the empty panel (placed at the point): its gap must not reach the
        // base under it.
        let at = Point::new(150.0, 150.0);
        let _ = ui.update(
            &[Event::Mouse(mouse::Event::CursorMoved { position: at })],
            mouse::Cursor::Available(at),
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        assert!(messages.is_empty(), "{messages:?}");
    }

    /// A context menu in a scrolled list opens at the pointer, on screen. The popover publishes
    /// its point in the space of its layout, which the scroll moves: the pointer at window y 100,
    /// in a list scrolled by 400, is at layout y 500. The overlay adds the scroll back, as it does
    /// for a trigger's bounds, so the list lies under the pointer, not 400 pixels below it.
    #[test]
    fn a_context_menu_in_a_scrolled_list_opens_under_the_pointer() {
        let renderer = iced::futures::executor::block_on(iced::Renderer::new(
            iced::Font::DEFAULT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("a tiny-skia renderer");
        let window = Size::new(800.0, 600.0);
        let scroll = 400.0;
        let pointer = Point::new(100.0, 100.0);
        let mut popover: Element<'static, u8> = Element::new(Popover {
            base: Space::new().width(200.0).height(20.0).into(),
            list: Space::new().width(120.0).height(200.0).into(),
            open: Some(Anchor::Point(Point::new(pointer.x, pointer.y + scroll))),
            dismiss: 0,
            on_open: None,
            max: None,
            align: Align::Start,
            close_on_release: true,
        });
        let mut tree = iced::advanced::widget::Tree::new(popover.as_widget());
        let node = popover.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &iced::advanced::layout::Limits::new(Size::ZERO, window),
        );
        let viewport = Rectangle::with_size(window);
        let mut overlay = popover
            .as_widget_mut()
            .overlay(
                &mut tree,
                iced::advanced::layout::Layout::new(&node),
                &renderer,
                &viewport,
                Vector::new(0.0, -scroll),
            )
            .expect("an open popover has its list as an overlay");
        let list = overlay.as_overlay_mut().layout(&renderer, window);
        let placed = list.children()[0].bounds();
        let expected = place(Rectangle::new(pointer, Size::ZERO), placed.size(), window);
        assert_eq!(
            placed.position(),
            expected,
            "the list opens at {:?}, not under the pointer at {pointer:?}",
            placed.position()
        );
    }

    #[test]
    fn place_keeps_a_margin_from_every_window_edge() {
        let tokens = Tokens::default();
        assert_eq!(EDGE_MARGIN, tokens.space.x2);
        assert_eq!(ANCHOR_GAP, tokens.space.x1);

        let viewport = Size::new(800.0, 600.0);
        let list = Size::new(200.0, 300.0);
        let margin = EDGE_MARGIN;
        // Anchors at each corner and at the middle of each side, as a trigger or a pointer.
        for &(x, y) in &[
            (0.0, 0.0),
            (790.0, 0.0),
            (0.0, 590.0),
            (790.0, 590.0),
            (400.0, 0.0),
            (400.0, 590.0),
            (0.0, 300.0),
            (790.0, 300.0),
        ] {
            for size in [Size::ZERO, Size::new(10.0, 10.0)] {
                let anchor = Rectangle::new(Point::new(x, y), size);
                let at = place(anchor, list, viewport);
                assert!(at.x >= margin, "left of {anchor:?}: {at:?}");
                assert!(
                    at.x + list.width <= viewport.width - margin,
                    "right of {anchor:?}"
                );
                assert!(at.y >= margin, "top of {anchor:?}: {at:?}");
                assert!(
                    at.y + list.height <= viewport.height - margin,
                    "bottom of {anchor:?}"
                );
            }
        }
    }

    #[test]
    fn end_alignment_puts_the_right_edge_on_the_anchor() {
        let viewport = Size::new(800.0, 600.0);
        let list = Size::new(200.0, 300.0);
        let trigger = Rectangle::new(Point::new(400.0, 500.0), Size::new(80.0, 30.0));

        // The panel's right edge is the trigger's right edge (480), so its left edge is 280.
        // The trigger is low in the window: the panel flips above it, one gap up.
        assert_eq!(
            place_aligned(trigger, list, viewport, Align::End),
            Point::new(280.0, 196.0)
        );
        // Start alignment is unchanged: the panel's left edge is the trigger's.
        assert_eq!(
            place_aligned(trigger, list, viewport, Align::Start),
            Point::new(400.0, 196.0)
        );
        assert_eq!(place(trigger, list, viewport), Point::new(400.0, 196.0));

        // Near the left edge, the panel would leave the window: it is moved back inside the margin.
        let left = Rectangle::new(Point::new(10.0, 20.0), Size::new(30.0, 30.0));
        assert_eq!(
            place_aligned(left, list, viewport, Align::End),
            Point::new(EDGE_MARGIN, 54.0)
        );

        // A pointer (zero width): the right edge of the list is at the pointer.
        let pointer = Rectangle::new(Point::new(300.0, 20.0), Size::ZERO);
        assert_eq!(
            place_aligned(pointer, list, viewport, Align::End),
            Point::new(100.0, 24.0)
        );

        // The end alignment keeps the margin from every window edge, as the start one does.
        for &(x, y) in &[
            (0.0, 0.0),
            (790.0, 0.0),
            (0.0, 590.0),
            (790.0, 590.0),
            (400.0, 300.0),
        ] {
            for size in [Size::ZERO, Size::new(10.0, 10.0), Size::new(400.0, 40.0)] {
                let anchor = Rectangle::new(Point::new(x, y), size);
                let at = place_aligned(anchor, list, viewport, Align::End);
                assert!(at.x >= EDGE_MARGIN, "left of {anchor:?}: {at:?}");
                assert!(
                    at.x + list.width <= viewport.width - EDGE_MARGIN,
                    "right of {anchor:?}"
                );
                assert!(at.y >= EDGE_MARGIN, "top of {anchor:?}: {at:?}");
                assert!(
                    at.y + list.height <= viewport.height - EDGE_MARGIN,
                    "bottom of {anchor:?}"
                );
            }
        }
    }
}
