//! Header of the room view: avatar, name, the encryption mark, and on the right the call
//! buttons (disabled until calls land, 6.10) and the room info button. Colours and sizes come
//! from the active tokens ([`theme::active`]).

use iced::alignment::Vertical;
use iced::widget::text::Wrapping;
use iced::widget::{column, container, row, space, text};
use iced::{Element, Length};
use lattice_core::api::rooms::RoomSummary;

use crate::t;
use crate::theme::{self, fonts};
use crate::widgets::avatar::Avatar;
use crate::widgets::button;
use crate::widgets::icon::{self, Icon};
use crate::widgets::tooltip::{self, Position};

/// Side of the avatar in the header, in logical pixels.
const AVATAR_SIZE: f32 = 32.0;

/// Side of the header's icons, in logical pixels.
const ICON_SIZE: f32 = 20.0;

/// Longest topic shown in the header, in characters (the last one is the ellipsis).
const TOPIC_MAX_CHARS: usize = 120;

/// Renders the header of `room`: the name, and the topic under it when there is one.
/// `on_notifications` is sent by the bell, `on_search` by the search button, `on_info` by the
/// room info button.
pub fn view<'a, M: Clone + 'a>(
    room: &'a RoomSummary,
    on_notifications: M,
    on_search: M,
    on_info: M,
) -> Element<'a, M> {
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

    let mut title = row![name]
        .spacing(tokens.space.x2)
        .align_y(Vertical::Center);
    if room.is_encrypted {
        let lock = icon::icon::<M>(Icon::Lock, ICON_SIZE, colors.icon_secondary);
        title = title.push(tooltip::tooltip(
            container(lock),
            &t!("w6-room-encrypted"),
            Position::Bottom,
        ));
    }
    let mut heading = column![title];
    let topic = topic_line(room.topic.as_deref().unwrap_or_default());
    if !topic.is_empty() {
        let topic = text(topic)
            .size(tokens.font.size_body_sm)
            .color(colors.text_secondary)
            .wrapping(Wrapping::None);
        heading = heading.push(container(topic).width(Length::Fill).clip(true));
    }

    // Calls are not available yet: the buttons show and do nothing. The voice call uses the
    // microphone glyph until the set has a voice call icon. Their tooltip says why they are
    // disabled, so the label (D27) is not the tooltip here.
    let voice = tooltip::tooltip(
        button::labelled(
            icon::icon_trigger::<M>(Icon::MicOn, ICON_SIZE, None),
            &t!("w11-a11y-voice-call"),
        ),
        &t!("w6-room-calls-unavailable"),
        Position::Bottom,
    );
    let video = tooltip::tooltip(
        button::labelled(
            icon::icon_trigger::<M>(Icon::VideoCall, ICON_SIZE, None),
            &t!("w11-a11y-video-call"),
        ),
        &t!("w6-room-calls-unavailable"),
        Position::Bottom,
    );
    let notifications = icon::icon_button_labelled(
        Icon::Notifications,
        ICON_SIZE,
        Some(on_notifications),
        &t!("w11-notif-title"),
    );
    let search = icon::icon_button_labelled(
        Icon::Search,
        ICON_SIZE,
        Some(on_search),
        &t!("w11-search-open"),
    );
    let info =
        icon::icon_button_labelled(Icon::Info, ICON_SIZE, Some(on_info), &t!("w6-room-info"));

    let content = row![
        avatar,
        heading,
        space().width(Length::Fill),
        voice,
        video,
        notifications,
        search,
        info
    ]
    .spacing(tokens.space.x3)
    .align_y(Vertical::Center);

    container(content)
        .padding([tokens.space.x2, tokens.space.x4])
        .width(Length::Fill)
        .into()
}

/// The topic as one line: its whitespace (line breaks included) collapsed to single spaces,
/// cut to [`TOPIC_MAX_CHARS`] characters with an ellipsis. Empty for a blank topic.
pub fn topic_line(topic: &str) -> String {
    let line = topic.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= TOPIC_MAX_CHARS {
        return line;
    }
    let mut cut: String = line.chars().take(TOPIC_MAX_CHARS - 1).collect();
    cut.truncate(cut.trim_end().len());
    cut.push('…');
    cut
}

#[cfg(test)]
mod tests {
    use super::{TOPIC_MAX_CHARS, topic_line};

    #[test]
    fn header_topic_is_one_line_and_truncated() {
        assert_eq!(topic_line(""), "");
        assert_eq!(topic_line("  \n\t "), "");
        assert_eq!(topic_line("Weekly\nsync\n\n  team"), "Weekly sync team");

        let short = "x".repeat(TOPIC_MAX_CHARS);
        assert_eq!(topic_line(&short), short);

        let long = "word ".repeat(60);
        let line = topic_line(&long);
        assert!(!line.contains('\n'));
        assert_eq!(line.chars().count(), TOPIC_MAX_CHARS);
        assert!(line.ends_with('…'));
        assert!(!line.contains("  "));
    }
}
