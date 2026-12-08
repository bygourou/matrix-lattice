//! Notifications: the page listing the account's past notifications, newest first, from the
//! server, one page at a time. The list is account-wide, not tied to the open room. Each row
//! names the room, the sender and the body, and shows its time; a click opens the room at the
//! event. The next page comes from the "Load more" button at the end of the list. The "All" and
//! "Mentions" chips show every notification, or the highlights only.

use crate::theme::fonts::text;
use iced::widget::text::Wrapping;
use iced::widget::{column, container, row, space};
use iced::{Element, Length};
use lattice_core::api::rooms::NotificationEntry;

use super::{Kind, Message, Paged, divided, is_last, paged_footer};
use crate::screens::extras::streamer;
use crate::t;
use crate::theme::{self, fonts};
use crate::widgets::badge;
use crate::widgets::button;
use crate::widgets::rich_text::emoji;
use crate::widgets::time::{ClockFormat, local_zone, timeline_time};
use crate::widgets::virtual_list;

/// Width of the slot the unread dot takes at the start of a row (the dot is 8 px wide).
const UNREAD_DOT_SLOT: f32 = 8.0;

/// Renders the notifications page: the filter chips, the rows so far, the state of the page in
/// flight, and the footer. `mentions` says whether the rows are the highlights only.
pub fn view<'a>(
    notifications: &'a Paged<NotificationEntry>,
    mentions: bool,
    rooms_unread: bool,
) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;

    let mut page = column![filter_chips(mentions)]
        .spacing(tokens.space.x3)
        .width(Length::Fill)
        .height(Length::Fill);

    let rows = notifications.rows();
    if rows.is_empty() {
        if notifications.loading() {
            page = page.push(
                text(t!("w11-notif-loading"))
                    .size(tokens.font.size_body_sm)
                    .color(colors.text_secondary),
            );
        } else if notifications.loaded() && !notifications.failed() && !notifications.has_next() {
            let heading = empty_heading(mentions, rooms_unread);
            let mut empty = column![].spacing(tokens.space.x1);
            if let Some(heading) = heading {
                empty = empty.push(
                    text(heading)
                        .size(tokens.font.size_body_md)
                        .color(colors.text_primary),
                );
            }
            page = page.push(
                empty.push(
                    text(if mentions {
                        t!("w11-notif-empty-mentions")
                    } else {
                        t!("w11-notif-empty-description")
                    })
                    .size(tokens.font.size_body_sm)
                    .color(colors.text_secondary),
                ),
            );
        }
    } else {
        page = page.push(
            container(virtual_list::virtual_list(
                notifications.state(),
                move |entry| {
                    let index = index_of(rows, entry);
                    divided(row_view(entry, index), is_last(rows, entry))
                },
                |message| Message::List(Kind::Notifications, message),
            ))
            .height(Length::Fill),
        );
    }

    if let Some(footer) = paged_footer(
        notifications,
        t!("w11-notif-failed"),
        Message::OpenNotifications,
        Message::LoadMoreNotifications,
    ) {
        page = page.push(footer);
    }

    container(page)
        .padding(tokens.space.x4)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// The heading of the empty page. "You're all caught up" is only true of the full list, and only
/// when no room has an unread badge or a mention: the Mentions filter is empty when no highlight
/// is on the server, and the server list says nothing about the rooms' badges, so neither gets
/// the heading while a room is unread (`rooms_unread`).
fn empty_heading(mentions: bool, rooms_unread: bool) -> Option<String> {
    (!mentions && !rooms_unread).then(|| t!("w11-notif-empty-heading").to_string())
}

/// The filter chips: "All" and "Mentions" (the highlights only). The chip of the filter in use is
/// filled; a click on either one sets the filter to its value.
fn filter_chips<'a>(mentions: bool) -> Element<'a, Message> {
    let tokens = theme::active();
    let chip = |label: String, selected: bool, filter: bool| {
        let kind = if selected {
            button::Kind::Primary
        } else {
            button::Kind::Secondary
        };
        button::sized(
            kind,
            &label,
            Some(Message::NotificationsFilter(filter)),
            button::Size::Small,
        )
    };
    row![
        chip(t!("w11-notif-filter-all"), !mentions, false),
        chip(t!("w11-notif-filter-mentions"), mentions, true),
    ]
    .spacing(tokens.space.x1)
    .into()
}

/// The position of `item` in `items`, by address: the row closure of a virtual list gets no
/// index (see [`super::is_last`]). `None` when `item` is not in `items`.
fn index_of<T>(items: &[T], item: &T) -> Option<usize> {
    items
        .iter()
        .position(|candidate| std::ptr::eq(candidate, item))
}

/// One notification: the room name (in the accent colour when it highlights), the time, a dot
/// while it is unread, the sender, and the body on one line. The whole row opens the event; it
/// is disabled when its position in the list is not known.
fn row_view<'a>(entry: &'a NotificationEntry, index: Option<usize>) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;

    let room_colour = if entry.is_highlight {
        colors.text_action_accent
    } else {
        colors.text_primary
    };
    let room = container(
        emoji::text(&streamer::name(&entry.room_name))
            .size(tokens.font.size_body_md)
            .font(fonts::weight(tokens.font.weight_semibold))
            .color(room_colour)
            .wrapping(Wrapping::None),
    )
    .width(Length::Fill)
    .clip(true);

    let mut heading = row![]
        .spacing(tokens.space.x2)
        .align_y(iced::alignment::Vertical::Center);
    // The dot's slot is kept on read rows too, so the room names of all the rows line up.
    if entry.read {
        heading = heading.push(space().width(Length::Fixed(UNREAD_DOT_SLOT)));
    } else {
        heading = heading.push(badge::dot::<Message>(badge::Kind::Highlight));
    }
    heading = heading.push(room);
    let when = timeline_time(entry.ts, &local_zone(), ClockFormat::H24);
    if !when.is_empty() {
        heading = heading.push(
            text(when)
                .size(tokens.font.size_body_xs)
                .color(colors.text_secondary),
        );
    }

    let body = container(
        emoji::text(&streamer::preview(&entry.body))
            .size(tokens.font.size_body_sm)
            .color(colors.text_secondary)
            .wrapping(Wrapping::None),
    )
    .width(Length::Fill)
    .clip(true);
    let details = column![
        heading,
        emoji::text(&streamer::name(&entry.sender_name))
            .size(tokens.font.size_body_sm)
            .color(colors.text_secondary),
        body,
    ]
    .spacing(tokens.space.x1)
    .width(Length::Fill);

    let label = t!(
        "w11-notif-row-label",
        room = streamer::name(&entry.room_name).into_owned(),
        sender = streamer::name(&entry.sender_name).into_owned(),
        body = streamer::preview(&entry.body).into_owned()
    );
    button::labelled(
        button::content(details, index.map(Message::OpenNotification)),
        &label,
    )
}

#[cfg(test)]
mod tests {
    use super::empty_heading;

    #[test]
    fn mentions_empty_page_has_no_caught_up_heading() {
        assert!(empty_heading(true, false).is_none());
    }

    #[test]
    fn full_empty_page_keeps_caught_up_heading() {
        assert!(empty_heading(false, false).is_some_and(|heading| !heading.is_empty()));
    }

    #[test]
    fn unread_room_hides_caught_up_heading() {
        assert!(empty_heading(false, true).is_none());
        assert!(empty_heading(true, true).is_none());
    }
}
