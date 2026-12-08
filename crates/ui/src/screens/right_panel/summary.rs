//! Room summary: the first page of the right panel. The room's avatar and name, its encryption
//! and topic, the people count (opens the people list) and the invite action.

use crate::theme::fonts::text;
use iced::alignment::{Horizontal, Vertical};
use iced::widget::{column, container, row};
use iced::{Element, Length};
use lattice_core::api::RoomId;
use lattice_core::api::rooms::{Membership, RoomSummary};

use super::{ICON_SIZE, Message};
use crate::screens::extras::streamer;
use crate::t;
use crate::theme::{self, fonts};
use crate::widgets::avatar::Avatar;
use crate::widgets::ellipsis::ellipsis;
use crate::widgets::icon::{self, Icon};
use crate::widgets::rich_text::emoji;
use crate::widgets::{menu, motion, scroll, separator};

/// Side of the room avatar, in logical pixels.
const AVATAR_SIZE: f32 = 80.0;

/// Height of a row of the summary, in logical pixels.
const ROW_HEIGHT: f32 = 48.0;

/// Side of the icon of a row of the summary, in logical pixels.
const ROW_ICON_SIZE: f32 = 24.0;

/// The topic as the panel shows it: masked in the streamer mode, since a topic often names people
/// or projects.
fn shown_topic(topic: &str) -> std::borrow::Cow<'_, str> {
    streamer::name(topic)
}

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
        .mxc(summary.and_then(|summary| summary.avatar.as_ref()))
        .size(AVATAR_SIZE)
        .view();
    // One line that ends with an ellipsis: a long name stays within the panel, centred.
    let title = ellipsis(streamer::name(name).into_owned())
        .width(Length::Shrink)
        .size(tokens.font.size_heading_md)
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
            emoji::text(&shown_topic(topic))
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
            Icon::History,
            t!("w11-panel-polls"),
            Message::OpenPolls,
        ))
        .push(row_button(
            Icon::Explore,
            t!("w6-panel-extensions"),
            Message::OpenExtensions,
        ))
        .push(row_button(
            Icon::Link,
            t!("w6-actions-copy-link"),
            Message::CopyLink,
        ))
        .push(row_button(
            Icon::Share,
            t!("w11-panel-share-room"),
            Message::ShareRoom,
        ));

    if summary.is_some_and(|summary| summary.membership == Membership::Joined) {
        content = content
            .push(row_button(
                Icon::UserAdd,
                t!("w6-panel-invite"),
                Message::Invite,
            ))
            .push(row_button(
                Icon::Download,
                t!("w11-panel-export-chat"),
                Message::ExportChat,
            ))
            .push(row_button(
                Icon::Settings,
                t!("w6-panel-settings"),
                Message::OpenSettings,
            ))
            .push(destructive_row_button(
                Icon::Warning,
                t!("w11-panel-report-room"),
                Message::ReportRoom,
            ));
    }

    // The rows are fixed-height: when the panel is shorter than the page, the page scrolls.
    scroll::vertical(
        container(content)
            .padding(tokens.space.x4)
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

/// A row of the summary: an icon and a label, pressed to send `message`. Full width, the menu
/// row look.
fn row_button<'a>(icon_name: Icon, label: String, message: Message) -> Element<'a, Message> {
    row_button_styled(icon_name, label, message, false)
}

/// A row of the summary that acts on the room destructively (a report): its label is drawn in
/// the critical colour.
fn destructive_row_button<'a>(
    icon_name: Icon,
    label: String,
    message: Message,
) -> Element<'a, Message> {
    row_button_styled(icon_name, label, message, true)
}

fn row_button_styled<'a>(
    icon_name: Icon,
    label: String,
    message: Message,
    destructive: bool,
) -> Element<'a, Message> {
    row_action(icon_name, label, Some(message), destructive)
}

/// A full-width row of an icon and a label, the menu row look shared with the member page. It is
/// pressed to send `message`; with no message it is disabled. A destructive row draws its label
/// in the critical colour.
pub(super) fn row_action<'a>(
    icon_name: Icon,
    label: String,
    message: Option<Message>,
    destructive: bool,
) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let ink = if destructive {
        colors.text_critical_primary
    } else {
        colors.text_primary
    };
    let row_content = row![
        icon::icon::<Message>(icon_name, ROW_ICON_SIZE, colors.icon_secondary),
        text(label)
            .size(tokens.font.size_body_md)
            .font(fonts::weight(tokens.font.weight_medium))
            .color(ink),
    ]
    .spacing(tokens.space.x3)
    .height(Length::Fill)
    .align_y(Vertical::Center);
    let style_tokens = tokens.clone();
    let trigger = iced::widget::button(row_content)
        .width(Length::Fill)
        .height(Length::Fixed(ROW_HEIGHT))
        .padding([0.0, tokens.space.x4])
        .on_press_maybe(message)
        .style(move |_, status| {
            let mut style = menu::row_style(&style_tokens, status, destructive);
            // The hover fill is drawn by `hover_bg`, so it can fade.
            if status == iced::widget::button::Status::Hovered {
                style.background = None;
            }
            style
        });
    motion::hover_bg(
        trigger,
        colors.transparent,
        colors.bg_action_tertiary_hovered,
        tokens.radius.sm,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::avatar::set_streamer_mode;

    #[test]
    fn topic_is_masked_in_streamer_mode() {
        set_streamer_mode(false);
        assert_eq!(shown_topic("Release planning"), "Release planning");
        set_streamer_mode(true);
        assert_eq!(shown_topic("Release planning"), streamer::MASK);
        set_streamer_mode(false);
    }
}
