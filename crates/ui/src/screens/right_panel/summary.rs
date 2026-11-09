//! Room summary: the first page of the right panel. The room's avatar and name, its encryption
//! and topic, the people count (opens the people list) and the invite action.

use iced::alignment::Horizontal;
use iced::widget::{column, container, row, text};
use iced::{Element, Length};
use lattice_core::api::RoomId;
use lattice_core::api::rooms::{Membership, RoomSummary};

use super::{ICON_SIZE, Message};
use crate::t;
use crate::theme::{self, fonts};
use crate::widgets::avatar::Avatar;
use crate::widgets::icon::{self, Icon};
use crate::widgets::{button, separator};

/// Side of the room avatar, in logical pixels.
const AVATAR_SIZE: f32 = 64.0;

/// Renders the summary of the room `room`. `summary` is the room's summary when the app has it:
/// without it the room id stands for the name, and the encryption, topic and invite are left
/// out. `joined` is the number of joined members, `None` until the member list is loaded.
pub fn view<'a>(
    room: &'a RoomId,
    summary: Option<&'a RoomSummary>,
    joined: Option<usize>,
) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let name = summary.map_or(room.as_str(), |summary| summary.name.as_str());

    let avatar: Element<'_, Message> = Avatar::new(room.as_str(), Some(name))
        .size(AVATAR_SIZE)
        .view();
    let title = text(name)
        .size(tokens.font.size_heading_sm)
        .font(fonts::weight(tokens.font.weight_semibold))
        .color(colors.text_primary);
    let mut heading = column![avatar, title]
        .spacing(tokens.space.x2)
        .align_x(Horizontal::Center)
        .width(Length::Fill);

    if summary.is_some_and(|summary| summary.is_encrypted) {
        let lock = icon::icon::<Message>(Icon::Lock, ICON_SIZE, colors.icon_secondary);
        let label = row![
            lock,
            text(t!("w6-room-encrypted"))
                .size(tokens.font.size_body_sm)
                .color(colors.text_secondary),
        ]
        .spacing(tokens.space.x1);
        heading = heading.push(label);
    }

    let mut content = column![heading]
        .spacing(tokens.space.x4)
        .width(Length::Fill);

    if let Some(topic) = summary
        .and_then(|summary| summary.topic.as_deref())
        .filter(|topic| !topic.trim().is_empty())
    {
        content = content.push(
            text(topic)
                .size(tokens.font.size_body_sm)
                .color(colors.text_secondary),
        );
    }

    let label = match joined {
        Some(count) => t!("w6-panel-members", count = count),
        None => t!("w6-panel-people"),
    };
    content = content
        .push(separator::horizontal())
        .push(row_button(Icon::User, label, Message::OpenPeople))
        .push(row_button(
            Icon::Pin,
            t!("w6-panel-pinned"),
            Message::OpenPinned,
        ))
        .push(row_button(
            Icon::Threads,
            t!("w11-panel-threads"),
            Message::OpenThreads,
        ))
        .push(row_button(
            Icon::Document,
            t!("w11-panel-files"),
            Message::OpenFiles,
        ))
        .push(row_button(
            Icon::Explore,
            t!("w6-panel-extensions"),
            Message::OpenExtensions,
        ));

    if summary.is_some_and(|summary| summary.membership == Membership::Joined) {
        content = content
            .push(row_button(
                Icon::Settings,
                t!("w6-panel-settings"),
                Message::OpenSettings,
            ))
            .push(button::secondary(
                &t!("w6-panel-invite"),
                Some(Message::Invite),
            ));
    }

    container(content)
        .padding(tokens.space.x4)
        .width(Length::Fill)
        .into()
}

/// A row of the summary: an icon and a label, pressed to send `message`.
fn row_button<'a>(icon_name: Icon, label: String, message: Message) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let row_content = row![
        icon::icon::<Message>(icon_name, ICON_SIZE, colors.icon_primary),
        text(label)
            .size(tokens.font.size_body_md)
            .color(colors.text_primary),
    ]
    .spacing(tokens.space.x2);
    button::content(row_content, Some(message)).into()
}
