//! Header of the room view: avatar, name, the encryption mark, and on the right the call
//! buttons (disabled until calls land, 6.10) and the room info button. Colours and sizes come
//! from the active tokens ([`theme::active`]).

use iced::alignment::Vertical;
use iced::widget::text::Wrapping;
use iced::widget::{container, row, space, text};
use iced::{Element, Length};
use lattice_core::api::rooms::RoomSummary;

use crate::t;
use crate::theme::{self, fonts};
use crate::widgets::avatar::Avatar;
use crate::widgets::icon::{self, Icon};
use crate::widgets::tooltip::{self, Position};

/// Side of the avatar in the header, in logical pixels.
const AVATAR_SIZE: f32 = 32.0;

/// Side of the header's icons, in logical pixels.
const ICON_SIZE: f32 = 20.0;

/// Renders the header of `room`. `on_info` is sent by the room info button.
//
// TODO(6.4a): the topic goes under the name once the contract carries it
// (plan/contract-requests/w6-1.md).
pub fn view<'a, M: Clone + 'a>(room: &'a RoomSummary, on_info: M) -> Element<'a, M> {
    let tokens = theme::active();
    let colors = &tokens.colors;

    let avatar: Element<'a, M> = Avatar::new(room.id.as_str(), Some(&room.name))
        .size(AVATAR_SIZE)
        .view();
    let name = text(room.name.as_str())
        .size(tokens.font.size_heading_sm)
        .font(fonts::weight(tokens.font.weight_semibold))
        .color(colors.text_primary)
        .wrapping(Wrapping::None);
    let name = container(name).width(Length::Fill).clip(true);

    let mut heading = row![name]
        .spacing(tokens.space.x2)
        .align_y(Vertical::Center);
    if room.is_encrypted {
        let lock = icon::icon::<M>(Icon::Lock, ICON_SIZE, colors.icon_secondary);
        heading = heading.push(tooltip::tooltip(
            container(lock),
            &t!("w6-room-encrypted"),
            Position::Bottom,
        ));
    }

    // Calls are not available yet: the buttons show and do nothing. The voice call uses the
    // microphone glyph until the set has a voice call icon.
    let voice = tooltip::tooltip(
        icon::icon_button::<M>(Icon::MicOn, ICON_SIZE, None),
        &t!("w6-room-calls-unavailable"),
        Position::Bottom,
    );
    let video = tooltip::tooltip(
        icon::icon_button::<M>(Icon::VideoCall, ICON_SIZE, None),
        &t!("w6-room-calls-unavailable"),
        Position::Bottom,
    );
    let info = tooltip::tooltip(
        icon::icon_button(Icon::Info, ICON_SIZE, Some(on_info)),
        &t!("w6-room-info"),
        Position::Bottom,
    );

    let content = row![
        avatar,
        heading,
        space().width(Length::Fill),
        voice,
        video,
        info
    ]
    .spacing(tokens.space.x3)
    .align_y(Vertical::Center);

    container(content)
        .padding([tokens.space.x2, tokens.space.x4])
        .width(Length::Fill)
        .into()
}
