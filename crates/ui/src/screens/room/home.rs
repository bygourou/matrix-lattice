//! The home page of the room pane (D5b), shown while no room is open: Element's HomePage. With a
//! session, the own avatar and "Welcome <name>" (F64a); without one, the app logo and "Welcome to
//! <brand>". Then the byline, then three buttons: a direct message, the room directory, a new
//! room. Each button sends its message; the room view turns it into the intent the room list's
//! compose menu asks for. Colours and sizes come from the active tokens.

use crate::theme::fonts::text;
use iced::alignment::{Horizontal, Vertical};
use iced::widget::{Space, column, container, image, row, stack};
use iced::{Background, Border, Color, Element, Length};
use lattice_core::api::{MxcUri, UserId};

use crate::screens::extras::streamer;
use crate::t;
use crate::theme::{self, fonts};
use crate::widgets::avatar::Avatar;
use crate::widgets::button;
use crate::widgets::icon::{self, Icon};
use crate::widgets::logo;

/// Height of the logo, in logical pixels (Element's `img { height: 48px }`).
const LOGO_HEIGHT: f32 = 48.0;

/// Side of the own avatar, in logical pixels (Element's home page avatar).
const AVATAR_SIZE: f32 = 80.0;

/// Width of a home button, in logical pixels.
const BUTTON_WIDTH: f32 = 160.0;

/// Height of a home button, in logical pixels (Element's `min-height: 132px`).
const BUTTON_HEIGHT: f32 = 132.0;

/// Side of a home button's icon, in logical pixels.
const ICON_SIZE: f32 = 40.0;

/// The session the home page greets: the own user, and the display name once it is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Me {
    /// The own user ID.
    pub user_id: UserId,
    /// The own display name, `None` when unset or not read yet.
    pub name: Option<String>,
    /// The own avatar, `None` when unset or not read yet.
    pub avatar: Option<MxcUri>,
}

/// The greeting: "Welcome <name>", with the display name when set, else the localpart of the user
/// ID; "Welcome to <brand>" when no session is known.
pub fn greeting(me: Option<&Me>) -> String {
    match me.and_then(greeting_name) {
        Some(name) => t!(
            "w11-home-welcome-user",
            name = streamer::name(name).as_ref()
        ),
        None => t!("w11-home-welcome", brand = brand::APP_NAME),
    }
}

/// The name the greeting uses: the display name when it is not blank, else the localpart.
fn greeting_name(me: &Me) -> Option<&str> {
    let name = me
        .name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty());
    name.or_else(|| localpart(me.user_id.as_str()))
}

/// The localpart of a user ID: `alice` for `@alice:example.org`.
fn localpart(user_id: &str) -> Option<&str> {
    let local = user_id
        .strip_prefix('@')
        .unwrap_or(user_id)
        .split(':')
        .next()?;
    (!local.is_empty()).then_some(local)
}

/// Renders the home page. Each button argument is the message its button sends; `me` is the
/// session, `None` while it is not known.
pub fn view<'a, M: Clone + 'a>(
    on_send_dm: M,
    on_explore: M,
    on_new_room: M,
    me: Option<&Me>,
) -> Element<'a, M> {
    let tokens = theme::active();
    let colors = &tokens.colors;

    let title = text(greeting(me))
        .size(tokens.font.size_heading_md)
        .font(fonts::weight(tokens.font.weight_semibold))
        .color(colors.text_primary)
        .align_x(Horizontal::Center);
    let byline = text(t!("w11-home-byline"))
        .size(tokens.font.size_body_lg)
        .color(colors.text_secondary)
        .align_x(Horizontal::Center);
    let head: Element<'a, M> = match me {
        Some(me) => Avatar::new(me.user_id.as_str(), me.name.as_deref())
            .mxc(me.avatar.as_ref())
            .size(AVATAR_SIZE)
            .view(),
        None => image(logo::handle())
            .height(Length::Fixed(LOGO_HEIGHT))
            .into(),
    };
    let intro = column![head, title, byline]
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
            .width(Length::Fill)
            .align_x(Horizontal::Center),
    ]
    .spacing(tokens.space.x3)
    .width(Length::Fill)
    .align_x(Horizontal::Center);

    // At least BUTTON_HEIGHT high, but it grows with its text at a large font scale: the stack
    // is as tall as its tallest layer, so the label is never clipped.
    let sizing = Space::new()
        .width(Length::Fill)
        .height(Length::Fixed(BUTTON_HEIGHT));
    let body = container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Horizontal::Center)
        .align_y(Vertical::Center);
    let tile = iced::widget::button(stack![sizing, body])
        .width(Length::Fixed(BUTTON_WIDTH))
        .height(Length::Shrink)
        .padding([tokens.space.x2, tokens.space.x4])
        .on_press(on_press)
        .style(move |_: &iced::Theme, status| {
            let background =
                match status {
                    iced::widget::button::Status::Hovered
                    | iced::widget::button::Status::Pressed => hovered,
                    iced::widget::button::Status::Active
                    | iced::widget::button::Status::Disabled => rest,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn alice(name: Option<&str>) -> Me {
        Me {
            user_id: UserId::from("@alice:lattice.test"),
            name: name.map(str::to_owned),
            avatar: None,
        }
    }

    #[test]
    fn home_greets_display_name() {
        assert_eq!(
            greeting(Some(&alice(Some("Alice Martin")))),
            "Welcome Alice Martin"
        );
    }

    #[test]
    fn home_greeting_hides_the_name_in_streamer_mode() {
        crate::widgets::avatar::set_streamer_mode(true);
        let masked = greeting(Some(&alice(Some("Alice Martin"))));
        crate::widgets::avatar::set_streamer_mode(false);
        assert!(!masked.contains("Alice"), "{masked}");
        assert!(masked.contains(streamer::MASK), "{masked}");
    }

    #[test]
    fn home_falls_back_to_localpart() {
        assert_eq!(greeting(Some(&alice(None))), "Welcome alice");
        assert_eq!(greeting(Some(&alice(Some("   ")))), "Welcome alice");
        assert_eq!(greeting(None), "Welcome to Lattice");
    }

    /// Selector of the tile button, by its fixed width.
    struct TileBounds;

    impl iced_test::Selector for TileBounds {
        type Output = iced::Rectangle;

        fn select(
            &mut self,
            candidate: iced_test::selector::Candidate<'_>,
        ) -> Option<Self::Output> {
            let bounds = candidate.bounds();
            (bounds.width == BUTTON_WIDTH && bounds.height >= BUTTON_HEIGHT).then_some(bounds)
        }

        fn description(&self) -> String {
            "the tile button".to_owned()
        }
    }

    /// Selector of the label's own text (not the tile's accessible name, which spans the
    /// tile): the text candidate with this content narrower than the tile. The icon is an
    /// SVG widget, which reports no candidate to select; it shares the label's column, so
    /// centering the column centers both (see the test below).
    struct LabelBounds(String);

    impl iced_test::Selector for LabelBounds {
        type Output = iced::Rectangle;

        fn select(
            &mut self,
            candidate: iced_test::selector::Candidate<'_>,
        ) -> Option<Self::Output> {
            match candidate {
                iced_test::selector::Candidate::Text {
                    content, bounds, ..
                } if content == self.0.as_str() && bounds.width < BUTTON_WIDTH => Some(bounds),
                _ => None,
            }
        }

        fn description(&self) -> String {
            format!("the label text {:?}", self.0)
        }
    }

    #[test]
    fn home_action_label_is_centered_in_the_tile() {
        // The three home actions, plus a label long enough to wrap in the tile (as at a
        // large font scale): the icon and the label stay centered in the tile.
        let actions = [
            (Icon::Chat, "Send a Direct Message"),
            (Icon::Explore, "Explore Public Rooms"),
            (Icon::Room, "Create a Group Chat"),
            (Icon::Chat, "A very long label that wraps inside the tile"),
        ];
        for (icon_kind, label) in actions {
            let mut sim = iced_test::simulator(action::<()>(icon_kind, label, ()));
            let tile = sim.find(TileBounds).expect("the tile is shown");
            let text = sim
                .find(LabelBounds(label.to_owned()))
                .expect("the label is shown");
            let drift = (text.center().x - tile.center().x).abs();
            assert!(
                drift <= 1.0,
                "{label}: the label is {drift}px off the tile center"
            );
        }
    }
}
