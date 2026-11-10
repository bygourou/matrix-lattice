//! The home page of the room pane (D5b), shown while no room is open: Element's HomePage. The
//! app logo, "Welcome to <brand>" with its byline, then three buttons: a direct message, the room
//! directory, a new room. Each button sends its message; the room view turns it into the intent
//! the room list's compose menu asks for. Colours and sizes come from the active tokens.

use std::sync::LazyLock;

use iced::alignment::Horizontal;
use iced::widget::image::Handle;
use iced::widget::{column, container, image, row, text};
use iced::{Background, Border, Color, Element, Length};

use crate::t;
use crate::theme::{self, fonts};
use crate::widgets::button;
use crate::widgets::icon::{self, Icon};

/// The app icon (the same file as the auth card's logo).
const LOGO: &[u8] = include_bytes!("../../../assets/brand/logo.png");

/// The logo, built once: iced decodes it on first draw and keeps the texture by its id.
static LOGO_HANDLE: LazyLock<Handle> = LazyLock::new(|| Handle::from_bytes(LOGO));

/// Height of the logo, in logical pixels (Element's `img { height: 48px }`).
const LOGO_HEIGHT: f32 = 48.0;

/// Width of a home button, in logical pixels.
const BUTTON_WIDTH: f32 = 160.0;

/// Height of a home button, in logical pixels (Element's `min-height: 132px`).
const BUTTON_HEIGHT: f32 = 132.0;

/// Side of a home button's icon, in logical pixels.
const ICON_SIZE: f32 = 40.0;

/// Renders the home page. Each argument is the message its button sends.
pub fn view<'a, M: Clone + 'a>(on_send_dm: M, on_explore: M, on_new_room: M) -> Element<'a, M> {
    let tokens = theme::active();
    let colors = &tokens.colors;

    let title = text(t!("w11-home-welcome", brand = brand::APP_NAME))
        .size(tokens.font.size_heading_md)
        .font(fonts::weight(tokens.font.weight_semibold))
        .color(colors.text_primary)
        .align_x(Horizontal::Center);
    let byline = text(t!("w11-home-byline"))
        .size(tokens.font.size_body_lg)
        .color(colors.text_secondary)
        .align_x(Horizontal::Center);
    let logo = image(LOGO_HANDLE.clone()).height(Length::Fixed(LOGO_HEIGHT));
    let intro = column![logo, title, byline]
        .spacing(tokens.space.x1)
        .align_x(Horizontal::Center);

    let buttons = row![
        action::<M>(Icon::Chat, &t!("w11-home-send-dm"), on_send_dm,),
        action::<M>(Icon::Explore, &t!("w11-home-explore"), on_explore,),
        action::<M>(Icon::Room, &t!("w11-home-create-room"), on_new_room,),
    ]
    .spacing(tokens.space.x10);

    let page = column![intro, buttons]
        .spacing(tokens.space.x20)
        .align_x(Horizontal::Center);
    container(page)
        .width(Length::Fill)
        .height(Length::Fill)
        .center(Length::Fill)
        .into()
}

/// One home button: the icon over the label, on the subtle background. It is labelled for the
/// accessibility tree by its own text.
fn action<'a, M: Clone + 'a>(icon_kind: Icon, label: &str, on_press: M) -> Element<'a, M> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let text_color: Color = colors.text_primary;
    let glyph: Color = colors.icon_primary;
    let rest = colors.bg_subtle_secondary;
    let hovered = colors.bg_action_tertiary_hovered;
    let radius = tokens.radius.md;

    let content = column![
        icon::icon::<M>(icon_kind, ICON_SIZE, glyph),
        text(label.to_owned())
            .size(tokens.font.size_body_md)
            .font(fonts::weight(tokens.font.weight_semibold))
            .color(text_color)
            .align_x(Horizontal::Center),
    ]
    .spacing(tokens.space.x3)
    .align_x(Horizontal::Center);

    let tile = iced::widget::button(
        container(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .center(Length::Fill),
    )
    .width(Length::Fixed(BUTTON_WIDTH))
    .height(Length::Fixed(BUTTON_HEIGHT))
    .padding([tokens.space.x2, tokens.space.x4])
    .on_press(on_press)
    .style(move |_: &iced::Theme, status| {
        let background = match status {
            iced::widget::button::Status::Hovered | iced::widget::button::Status::Pressed => {
                hovered
            }
            iced::widget::button::Status::Active | iced::widget::button::Status::Disabled => rest,
        };
        iced::widget::button::Style {
            background: Some(Background::Color(background)),
            text_color,
            border: Border {
                radius: radius.into(),
                ..Border::default()
            },
            ..iced::widget::button::Style::default()
        }
    });

    button::labelled(tile, label)
}
