//! The shell's view: the offline bar over the panes, the banner cards floating over them, the
//! space bar, the splitters and the right panel. Colours, spacing and sizes come from the active
//! tokens ([`theme::active`]), read once per frame.

use iced::alignment::{Horizontal, Vertical};
use iced::widget::button as iced_button;
use iced::widget::{Space, column, container, mouse_area, opaque, row, stack, text};
use iced::{Background, Border, Color, Element, Length, Padding, mouse};
use lattice_core::api::MxcUri;

use super::{Banner, Message, Panes, Splitter, State};
use crate::app;
use crate::extensions::MenuItem;
use crate::screens::extras::streamer;
use crate::screens::user_settings::Section as SettingsSection;
use crate::t;
use crate::theme::{self, Tokens, fonts};
use crate::widgets::accessible;
use crate::widgets::avatar::Avatar;
use crate::widgets::button;
use crate::widgets::icon::{self, Icon};
use crate::widgets::menu::{self, Item, Menu};
use crate::widgets::tooltip::{self, Position};

/// Width of the space bar column, in logical pixels (Element's space panel).
const SPACE_BAR_WIDTH: f32 = 68.0;
/// Side of the own avatar that opens the user menu, in logical pixels.
const USER_MENU_AVATAR_SIZE: f32 = 32.0;
/// Width of the grab area of a splitter, in logical pixels.
const SPLITTER_WIDTH: f32 = 4.0;
/// Side of the settings glyph (Element's quick settings button): with the button's padding it
/// makes a 40 px button, centred in the space bar like the avatars above it.
const SETTINGS_ICON_SIZE: f32 = 24.0;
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
        user_menu,
        space_bar_slots,
        room_list,
        room,
        right_panel,
    } = panes;

    let mut items: Vec<Element<'a, app::Message>> = vec![
        space_bar(&tokens, user_menu, space_bar_slots),
        pane(&tokens, room_list).width(state.room_list_width).into(),
        splitter(&tokens, Splitter::RoomList),
        pane(&tokens, room).width(Length::Fill).into(),
    ];
    if let Some(right_panel) = right_panel {
        items.push(splitter(&tokens, Splitter::RightPanel));
        items.push(
            pane(&tokens, right_panel)
                .width(state.right_panel_width)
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

/// A pane of the body: its content on the canvas colour, as the space bar is. A glass theme makes
/// that colour translucent, so the backdrop shows through every pane alike, not only the space bar.
fn pane<'a>(
    tokens: &Tokens,
    content: Element<'a, app::Message>,
) -> iced::widget::Container<'a, app::Message> {
    let canvas = tokens.colors.bg_canvas_default;
    container(content)
        .height(Length::Fill)
        .style(move |_| pane_style(canvas))
}

/// The style of a pane: its canvas colour as the background, with its alpha.
fn pane_style(canvas: Color) -> container::Style {
    container::Style {
        background: Some(canvas.into()),
        ..container::Style::default()
    }
}

/// The left column: the user menu at the top, then the slots of the space bar, then the settings
/// button at the bottom. The right panel toggle is in the room header.
fn space_bar<'a>(
    tokens: &Tokens,
    user_menu: Element<'a, app::Message>,
    slots: Vec<Element<'a, app::Message>>,
) -> Element<'a, app::Message> {
    let mut items = vec![user_menu];
    items.extend(slots);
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
            .align_x(Horizontal::Center)
            .width(Length::Fill)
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

/// The user menu: the own avatar as its trigger, with `badges` drawn over it at the bottom right
/// (in order), and the menu of the account, then `extra_items` after a separator. Closing the
/// menu (Escape, a press outside, a chosen item) is sent by the menu itself.
pub(super) fn user_menu<'a>(
    open: bool,
    user_id: &str,
    name: Option<&str>,
    avatar: Option<&MxcUri>,
    extra_items: Vec<MenuItem>,
    badges: Vec<Element<'a, app::Message>>,
) -> Element<'a, app::Message> {
    let tokens = theme::active();
    let hovered = tokens.colors.bg_action_tertiary_hovered;
    let pressed = tokens.colors.bg_action_tertiary_selected;
    let radius = tokens.radius.full;

    let avatar: Element<'a, app::Message> = Avatar::new(user_id, name)
        .mxc(avatar)
        .size(USER_MENU_AVATAR_SIZE)
        .view();
    let face: Element<'a, app::Message> = if badges.is_empty() {
        avatar
    } else {
        let layer = container(row(badges))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Horizontal::Right)
            .align_y(Vertical::Bottom);
        stack([avatar, layer.into()])
            .width(USER_MENU_AVATAR_SIZE)
            .height(USER_MENU_AVATAR_SIZE)
            .into()
    };
    let trigger = iced_button(face)
        .width(USER_MENU_AVATAR_SIZE)
        .height(USER_MENU_AVATAR_SIZE)
        .padding(0)
        .style(move |_: &iced::Theme, status| {
            let background = match status {
                iced_button::Status::Hovered => Some(Background::Color(hovered)),
                iced_button::Status::Pressed => Some(Background::Color(pressed)),
                iced_button::Status::Active | iced_button::Status::Disabled => None,
            };
            iced_button::Style {
                background,
                border: Border {
                    radius: radius.into(),
                    ..Border::default()
                },
                ..iced_button::Style::default()
            }
        });

    let label = t!("w11-user-menu");
    let items = user_menu_items(user_id, name, extra_items);
    tooltip::tooltip(
        accessible::labelled(
            menu::menu_button(trigger, Menu::new(items), open, true, |open| {
                app::Message::Shell(Message::UserMenu(open))
            }),
            &label,
        ),
        &label,
        Position::Right,
    )
}

/// The entries of the user menu: the name (or the user ID), the user ID under a name, the settings
/// pages, then `extra_items` after a separator when there are any, and last, after a separator,
/// Sign out (destructive).
pub(super) fn user_menu_items(
    user_id: &str,
    name: Option<&str>,
    extra_items: Vec<MenuItem>,
) -> Vec<MenuItem> {
    let mut items = vec![Item::Header(
        streamer::name(name.unwrap_or(user_id)).into_owned(),
    )];
    if name.is_some() {
        // Shown without an action: drawn as a disabled line.
        items.push(Item::Action {
            label: streamer::name(user_id).into_owned(),
            icon: None,
            on_select: None,
            destructive: false,
        });
    }
    items.push(settings_item(
        t!("w11-user-menu-all-settings"),
        Icon::Settings,
        Message::OpenSettings,
    ));
    items.push(settings_item(
        t!("w11-user-menu-notifications"),
        Icon::Notifications,
        Message::OpenSettingsAt(SettingsSection::Notifications),
    ));
    items.push(settings_item(
        t!("w11-user-menu-security"),
        Icon::Shield,
        Message::OpenSettingsAt(SettingsSection::Security),
    ));
    items.push(settings_item(
        t!("w11-user-menu-feedback"),
        Icon::Help,
        Message::OpenFeedback,
    ));
    if !extra_items.is_empty() {
        items.push(Item::Separator);
        items.extend(extra_items);
    }
    items.push(Item::Separator);
    items.push(Item::Action {
        label: t!("w11-user-menu-sign-out"),
        icon: Some(Icon::SignOut),
        on_select: Some(app::Message::Shell(Message::OpenSignOut)),
        destructive: true,
    });
    items
}

/// A user menu entry that asks the shell for `message`.
fn settings_item(label: String, icon: Icon, message: Message) -> MenuItem {
    Item::Action {
        label,
        icon: Some(icon),
        on_select: Some(app::Message::Shell(message)),
        destructive: false,
    }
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
                button::secondary(
                    &t!("w11-banner-later"),
                    Some(app::Message::Shell(Message::DismissBanner(banner))),
                ),
                button::primary(
                    &action,
                    Some(app::Message::Shell(Message::BannerAction(banner))),
                ),
            ]
            .spacing(tokens.space.x2)
            .align_y(Vertical::Center)
            .into(),
        );
    }

    let canvas = colors.bg_canvas_default;
    let edge = colors.border_interactive_secondary;
    let shadow = tokens.shadow.floating;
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
            shadow,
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A translucent canvas (a glass theme's panel) stays translucent in a pane: the backdrop shows
    /// through the room list, the room and the right panel as through the space bar.
    #[test]
    fn a_pane_keeps_the_alpha_of_the_canvas() {
        let mut tokens = Tokens::light();
        tokens.colors.bg_canvas_default.a = 0.5;
        let canvas = tokens.colors.bg_canvas_default;
        let style = pane_style(canvas);
        match style.background {
            Some(Background::Color(color)) => assert_eq!(color, canvas),
            other => panic!("a pane is a colour, got {other:?}"),
        }
    }

    /// An opaque canvas (any theme but a glass one) gives an opaque pane, as before.
    #[test]
    fn a_pane_of_an_opaque_canvas_is_opaque() {
        let canvas = Tokens::light().colors.bg_canvas_default;
        assert!((canvas.a - 1.0).abs() < f32::EPSILON);
        assert!(matches!(
            pane_style(canvas).background,
            Some(Background::Color(color)) if (color.a - 1.0).abs() < f32::EPSILON
        ));
    }

    #[test]
    fn user_menu_hides_the_name_and_the_id_in_streamer_mode() {
        use crate::widgets::avatar::set_streamer_mode;
        set_streamer_mode(true);
        let items = user_menu_items("@me:example.org", Some("Me"), Vec::new());
        set_streamer_mode(false);
        // The header, then the user ID line under the name; the settings follow.
        let labels: Vec<String> = match items.as_slice() {
            [Item::Header(name), Item::Action { label, .. }, ..] => {
                vec![name.clone(), label.clone()]
            }
            _ => Vec::new(),
        };
        assert_eq!(
            labels,
            vec![streamer::MASK.to_owned(), streamer::MASK.to_owned()]
        );
    }
}
