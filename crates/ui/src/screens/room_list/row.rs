//! One row of the room list: avatar, name, time, last message and the unread badges. An invite
//! shows "Invited" in place of the message and no time. Colours and sizes come from the active
//! tokens ([`theme::active`]).
//!
//! The name and the preview take the free width and clip what does not fit; the time and the
//! badges keep their own width, so a long name never runs under them.

use chrono::TimeZone;
use iced::alignment::Vertical;
use iced::widget::button::{self, Status};
use iced::widget::text::Wrapping;
use iced::widget::{button as button_widget, column, container, row, text};
use iced::{Background, Border, Element, Font, Length};
use lattice_core::api::rooms::{Membership, RoomSummary};

use crate::t;
use crate::theme::{self, fonts};
use crate::widgets::avatar::Avatar;
use crate::widgets::badge::{self, Kind};
use crate::widgets::motion;
use crate::widgets::time::{self, ClockFormat};

/// The clock format of the times of the room list. Settings do not carry it yet, so 24 hours.
const CLOCK_FORMAT: ClockFormat = ClockFormat::H24;

/// Height of the content of a row, in logical pixels (Element's 44 px item). The two lines of
/// text and the 32 px avatar fit in it.
const ROW_HEIGHT: f32 = 44.0;

/// Renders the row of `room`. `selected` gives it the selection background; `now_ms` is the
/// clock the time is shown against. The whole row is a button that sends `on_press`.
pub fn view<'a, M: Clone + 'a>(
    room: &'a RoomSummary,
    selected: bool,
    now_ms: u64,
    on_press: M,
) -> Element<'a, M> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let invite = room.membership == Membership::Invited;
    let unread = room.unread_count > 0 || room.highlight_count > 0 || room.marked_unread;
    let emphasis = unread || invite;

    let name_font = if emphasis {
        fonts::weight(tokens.font.weight_semibold)
    } else {
        Font::DEFAULT
    };
    let name = text(room.name.as_str())
        .size(tokens.font.size_body_md)
        .font(name_font)
        .color(colors.text_primary)
        .wrapping(Wrapping::None);
    let name = container(name).width(Length::Fill).clip(true);

    let stamp = match room.timestamp_ms {
        Some(timestamp) if !invite => stamp_label(timestamp, now_ms, &time::local_zone()),
        _ => String::new(),
    };
    let stamp = text(stamp)
        .size(tokens.font.size_body_xs)
        .color(colors.text_secondary);
    let heading = row![name, stamp]
        .spacing(tokens.space.x2)
        .align_y(Vertical::Center);

    let (preview, preview_colour) = if invite {
        (text(t!("w6-room-list-invited")), colors.text_action_accent)
    } else {
        let last_message = room.last_message.as_deref().unwrap_or("");
        (text(last_message), colors.text_secondary)
    };
    let preview = preview
        .size(tokens.font.size_body_sm)
        .color(preview_colour)
        .wrapping(Wrapping::None);
    let preview = container(preview).width(Length::Fill).clip(true);
    let footer = row![preview, badges(room)]
        .spacing(tokens.space.x2)
        .align_y(Vertical::Center);

    // Without a preview line the name line is the whole text column: the badges move up beside
    // it, and the row centres the column on the avatar instead of keeping the name at the top.
    let has_preview = invite
        || room
            .last_message
            .as_deref()
            .is_some_and(|line| !line.is_empty());
    let body = if has_preview {
        column![heading, footer]
            .spacing(tokens.space.x1)
            .width(Length::Fill)
    } else {
        let line = row![container(heading).width(Length::Fill), badges(room)]
            .spacing(tokens.space.x2)
            .align_y(Vertical::Center);
        column![line].width(Length::Fill)
    };
    let avatar: Element<'a, M> = Avatar::new(room.id.as_str(), Some(&room.name)).view();
    let content = row![avatar, body]
        .spacing(tokens.space.x3)
        .align_y(Vertical::Center);
    // The content is 44 px high; the button is the rounded box around it, and the
    // outer container leaves the 4 px gap between rows and the 12 px margin on each side.
    let content = container(content)
        .height(ROW_HEIGHT)
        .align_y(Vertical::Center)
        .width(Length::Fill);

    let selected_background = selected.then_some(colors.bg_action_tertiary_selected);
    let hovered_background = colors.bg_action_tertiary_hovered;
    let pressed_background = colors.bg_subtle_primary;
    let text_color = colors.text_primary;
    let radius = tokens.radius.md;
    let boxed = button_widget(content)
        .on_press(on_press)
        .padding([0.0, tokens.space.x2])
        .width(Length::Fill)
        .style(move |_, status: Status| {
            // The fill at rest and on hover is drawn by `hover_bg`, so it can fade.
            let background = match status {
                Status::Pressed => Some(pressed_background),
                Status::Hovered | Status::Active | Status::Disabled => None,
            };
            button::Style {
                background: background.map(Background::Color),
                text_color,
                border: Border {
                    radius: radius.into(),
                    ..Border::default()
                },
                ..button::Style::default()
            }
        });
    let rest = selected_background.unwrap_or(colors.transparent);
    let boxed = motion::hover_bg(boxed, rest, hovered_background, radius);
    container(boxed)
        .padding([tokens.space.x1, tokens.space.x3])
        .width(Length::Fill)
        .into()
}

/// The time shown on a row whose last activity is at `timestamp`, seen at `now_ms`, in `zone`.
fn stamp_label<Tz: TimeZone>(timestamp: u64, now_ms: u64, zone: &Tz) -> String {
    time::room_list_label(timestamp, now_ms, zone, CLOCK_FORMAT)
}

/// The unread marker of `room`, as Element shows it: the highlight count (red) when there are
/// mentions, else the unread count (green), else a dot when the room is flagged unread.
/// Nothing otherwise.
fn badges<'a, M: 'a>(room: &RoomSummary) -> Element<'a, M> {
    if room.highlight_count > 0 {
        badge::badge(count(room.highlight_count), Kind::Mention)
    } else if room.unread_count > 0 {
        badge::badge(count(room.unread_count), Kind::Highlight)
    } else if room.marked_unread {
        badge::unread_dot()
    } else {
        badge::badge(0, Kind::Neutral)
    }
}

/// A count as the badges take it: saturates at `u32::MAX`, which the badge shows as `999+`.
fn count(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use chrono::Utc;

    use super::*;
    use crate::widgets::time::fixed_zone;

    #[test]
    fn room_list_label_is_local() {
        // 15 Oct 23:30 UTC is 16 Oct 01:30 in +02:00, seen at noon on 16 Oct UTC.
        let ts = 1_729_035_000_000;
        let now = 1_729_080_000_000;
        assert_eq!(stamp_label(ts, now, &fixed_zone(2)), "01:30");
        // In UTC the same message is from yesterday: the weekday.
        assert_eq!(stamp_label(ts, now, &Utc), "Tue");
    }
}
