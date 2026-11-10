//! The shell's view: the offline bar over the panes, the banner cards floating over them, the
//! space bar, the splitters and the right panel. Colours, spacing and sizes come from the active
//! tokens ([`theme::active`]), read once per frame.

use iced::alignment::{Horizontal, Vertical};
use iced::widget::{Space, column, container, mouse_area, opaque, row, stack, text};
use iced::{Border, Color, Element, Length, Padding, Shadow, Vector, mouse};

use super::{Banner, Message, Panes, Splitter, State};
use crate::app;
use crate::t;
use crate::theme::{self, Tokens, fonts};
use crate::widgets::button;
use crate::widgets::icon::{self, Icon};
use crate::widgets::tooltip::Position;

/// Width of the space bar column, in logical pixels (Element's space panel).
const SPACE_BAR_WIDTH: f32 = 68.0;
/// Width of the grab area of a splitter, in logical pixels.
const SPLITTER_WIDTH: f32 = 4.0;
/// Side of the settings glyph: with the button's padding it makes a 32 px button.
const SETTINGS_ICON_SIZE: f32 = 16.0;
/// Height of the offline bar, in logical pixels.
const OFFLINE_BAR_HEIGHT: f32 = 32.0;
/// Width of a banner card at most, in logical pixels.
const TOAST_WIDTH: f32 = 400.0;
/// Offset of the banner cards from the top left of the panes: they overlap the edge of the space
/// bar, as Element's toasts do (`_ToastContainer.pcss`: top 12 px, left 62 px).
const TOAST_TOP: f32 = 12.0;
const TOAST_LEFT: f32 = 62.0;
/// Side of the icon of a banner card, in logical pixels.
const TOAST_ICON_SIZE: f32 = 20.0;

/// The whole shell: the offline bar on top, then the space bar, the room list, the room and the
/// right panel when it is open, with a splitter between the resizable panes. The banner cards
/// float over the panes.
pub fn layout<'a>(state: &'a State, panes: Panes<'a>) -> Element<'a, app::Message> {
    let tokens = theme::active();
    let Panes {
        space_bar_slots,
        room_list,
        room,
        right_panel,
    } = panes;

    let mut items: Vec<Element<'a, app::Message>> = vec![
        space_bar(&tokens, space_bar_slots),
        container(room_list)
            .width(state.room_list_width)
            .height(Length::Fill)
            .into(),
        splitter(&tokens, Splitter::RoomList),
        container(room)
            .width(Length::Fill)
            .height(Length::Fill)
            .into(),
    ];
    if let Some(right_panel) = right_panel {
        items.push(splitter(&tokens, Splitter::RightPanel));
        items.push(
            container(right_panel)
                .width(state.right_panel_width)
                .height(Length::Fill)
                .into(),
        );
    }

    let mut offline = false;
    let mut card_banner = None;
    for banner in state.banners() {
        match banner {
            Banner::Offline => offline = true,
            other => {
                card_banner = card_banner.or(Some(other));
            }
        }
    }

    let body: Element<'a, app::Message> = row(items).height(Length::Fill).into();
    let body = match card_banner {
        Some(banner) => stack([body, banner_card(&tokens, banner)]).into(),
        None => body,
    };
    let mut column_items: Vec<Element<'a, app::Message>> = Vec::new();
    if offline {
        column_items.push(offline_bar(&tokens));
    }
    column_items.push(body);
    column(column_items).height(Length::Fill).into()
}

/// The left column: the slots of the space bar, then the settings button at the bottom. The
/// right panel toggle is in the room header.
fn space_bar<'a>(
    tokens: &Tokens,
    slots: Vec<Element<'a, app::Message>>,
) -> Element<'a, app::Message> {
    let mut items = slots;
    items.push(Space::new().height(Length::Fill).into());
    items.push(
        icon::icon_button_labelled_at(
            Icon::Settings,
            SETTINGS_ICON_SIZE,
            Some(Message::OpenSettings),
            &t!("shell-settings"),
            Position::Right,
        )
        .map(app::Message::Shell),
    );
    let background = tokens.colors.bg_canvas_default;
    let edge = tokens.colors.bg_subtle_primary;
    container(
        column(items)
            .spacing(tokens.space.x2)
            .padding(tokens.space.x2)
            .height(Length::Fill),
    )
    .width(SPACE_BAR_WIDTH)
    .height(Length::Fill)
    .style(move |_| container::Style {
        background: Some(background.into()),
        border: Border {
            color: edge,
            width: 1.0,
            ..Border::default()
        },
        ..container::Style::default()
    })
    .into()
}

/// The bar between two panes. A press starts the drag; the cursor is then followed by the
/// state's drag subscription.
fn splitter<'a>(tokens: &Tokens, splitter: Splitter) -> Element<'a, app::Message> {
    let colour = tokens.colors.border_interactive_secondary;
    let bar = container(Space::new())
        .width(SPLITTER_WIDTH)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(colour.into()),
            ..container::Style::default()
        });
    mouse_area(bar)
        .on_press(app::Message::Shell(Message::DragStart(splitter)))
        .interaction(mouse::Interaction::ResizingHorizontally)
        .into()
}

/// The offline bar: a slim full-width bar over the panes, its text centred.
fn offline_bar<'a>(tokens: &Tokens) -> Element<'a, app::Message> {
    let colors = &tokens.colors;
    let glyph = colors.text_critical_primary;
    let background = colors.bg_critical_subtle;
    container(
        text(t!("shell-banner-offline"))
            .size(tokens.font.size_body_sm)
            .color(glyph),
    )
    .width(Length::Fill)
    .height(OFFLINE_BAR_HEIGHT)
    .align_x(Horizontal::Center)
    .align_y(Vertical::Center)
    .style(move |_| container::Style {
        background: Some(background.into()),
        ..container::Style::default()
    })
    .into()
}

/// A banner card, floating over the panes at the top left like Element's toasts: a title with
/// its icon, the description when there is one, and the button, aligned right, when it has an
/// action. The layer around it takes no clicks, so the panes under it keep them.
fn banner_card<'a>(tokens: &Tokens, banner: Banner) -> Element<'a, app::Message> {
    let colors = &tokens.colors;
    let (glyph, title, description, action) = banner_text(banner);

    let heading = row![
        icon::icon(glyph, TOAST_ICON_SIZE, colors.icon_primary),
        text(title)
            .size(tokens.font.size_body_lg)
            .font(fonts::weight(tokens.font.weight_semibold))
            .color(colors.text_primary)
            .width(Length::Fill),
    ]
    .spacing(tokens.space.x3)
    .align_y(Vertical::Center);
    let mut items: Vec<Element<'a, app::Message>> = vec![heading.into()];
    if let Some(description) = description {
        items.push(
            text(description)
                .size(tokens.font.size_body_md)
                .color(colors.text_secondary)
                .width(Length::Fill)
                .into(),
        );
    }
    if let Some(action) = action {
        items.push(
            row![
                Space::new().width(Length::Fill),
                button::primary(
                    &action,
                    Some(app::Message::Shell(Message::BannerAction(banner))),
                ),
            ]
            .align_y(Vertical::Center)
            .into(),
        );
    }

    let canvas = colors.bg_canvas_default;
    let edge = colors.border_interactive_secondary;
    let shadow = Color {
        a: 0.2,
        ..colors.gray_1400
    };
    let radius = tokens.radius.md;
    let card = container(column(items).spacing(tokens.space.x2))
        .width(Length::Fill)
        .max_width(TOAST_WIDTH)
        .padding(tokens.space.x4)
        .style(move |_| container::Style {
            background: Some(canvas.into()),
            border: Border {
                color: edge,
                width: 1.0,
                radius: radius.into(),
            },
            shadow: Shadow {
                color: shadow,
                offset: Vector::new(0.0, 4.0),
                blur_radius: 24.0,
            },
            ..container::Style::default()
        });
    // The card takes the clicks on itself (they would reach the room list under it); the
    // layer around it stays transparent to the panes.
    container(opaque(card))
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding::ZERO.top(TOAST_TOP).left(TOAST_LEFT))
        .into()
}

/// The icon, title, description and button label of a banner. The offline bar is not a card:
/// its arm only keeps the match total.
fn banner_text(banner: Banner) -> (Icon, String, Option<String>, Option<String>) {
    match banner {
        Banner::Offline => (Icon::Warning, t!("shell-banner-offline"), None, None),
        Banner::VerifySession => (
            Icon::Shield,
            t!("shell-verify-device"),
            Some(t!("w11-banner-verify-description")),
            Some(t!("shell-banner-verify-action")),
        ),
        Banner::SetUpRecovery => (
            Icon::Shield,
            t!("shell-banner-set-up-backup"),
            Some(t!("w11-banner-set-up-description")),
            Some(t!("shell-banner-create-recovery-key")),
        ),
        Banner::EnterRecoveryKey => (
            Icon::Key,
            t!("w11-banner-enter-key-title"),
            Some(t!("shell-banner-enter-key-text")),
            Some(t!("shell-banner-enter-recovery-key")),
        ),
    }
}
