//! Threads: the page listing the threads of the open room, from the server, one page at a time.
//! Each row opens its thread in the timeline. The next page comes from the "Load more" button at
//! the end of the list.

use iced::widget::{column, container, scrollable, text};
use iced::{Element, Length};
use lattice_core::api::rooms::Member;
use lattice_core::api::timeline::ThreadRoot;

use super::{Message, Paged, back_button, display_name, paged_footer};
use crate::t;
use crate::theme::{self, fonts};
use crate::widgets::button;
use crate::widgets::separator;
use crate::widgets::time::{ClockFormat, local_zone, timeline_time};
use crate::widgets::tooltip::{self, Position};

/// Renders the threads page: the rows so far, the state of the page in flight, and the footer.
pub fn view<'a>(threads: &'a Paged<ThreadRoot>, members: &'a [Member]) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;

    let title = text(t!("w11-panel-threads"))
        .size(tokens.font.size_heading_sm)
        .font(fonts::weight(tokens.font.weight_semibold))
        .color(colors.text_primary);
    let mut page = column![back_button(), title]
        .spacing(tokens.space.x3)
        .width(Length::Fill)
        .height(Length::Fill);

    let rows = threads.rows();
    if rows.is_empty() {
        if threads.loading() {
            page = page.push(
                text(t!("w11-panel-threads-loading"))
                    .size(tokens.font.size_body_sm)
                    .color(colors.text_secondary),
            );
        } else if threads.loaded() && !threads.failed() && !threads.has_next() {
            page = page.push(
                column![
                    text(t!("w11-panel-threads-empty"))
                        .size(tokens.font.size_body_md)
                        .color(colors.text_primary),
                    text(t!("w11-panel-threads-empty-hint"))
                        .size(tokens.font.size_body_sm)
                        .color(colors.text_secondary),
                ]
                .spacing(tokens.space.x1),
            );
        }
    } else {
        let mut list = column![].spacing(tokens.space.x2).width(Length::Fill);
        for (index, thread) in rows.iter().enumerate() {
            list = list.push(row_view(thread, members));
            if index + 1 < rows.len() {
                list = list.push(separator::horizontal());
            }
        }
        page = page.push(scrollable(list).height(Length::Fill));
    }

    if let Some(footer) = paged_footer(
        threads,
        t!("w11-panel-threads-failed"),
        Message::OpenThreads,
        Message::LoadMoreThreads,
    ) {
        page = page.push(footer);
    }

    container(page)
        .padding(tokens.space.x4)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// One thread: the sender and the text of its root, the reply count and the time when known. The
/// whole row opens the thread.
fn row_view<'a>(thread: &'a ThreadRoot, members: &'a [Member]) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;

    let sender = members
        .iter()
        .find(|member| member.id == thread.sender)
        .map_or(thread.sender.as_str(), display_name);
    let body = thread
        .body
        .clone()
        .unwrap_or_else(|| t!("w6-panel-pinned-unavailable"));

    let mut details = column![
        text(sender)
            .size(tokens.font.size_body_md)
            .color(colors.text_primary),
        text(body)
            .size(tokens.font.size_body_sm)
            .color(colors.text_secondary),
    ]
    .spacing(tokens.space.x1)
    .width(Length::Fill);
    if let Some(replies) = thread.replies.filter(|replies| *replies > 0) {
        details = details.push(
            text(t!("w6-deco-thread-replies", count = replies))
                .size(tokens.font.size_body_xs)
                .color(colors.text_secondary),
        );
    }
    if let Some(timestamp) = thread.timestamp_ms {
        let when = timeline_time(timestamp, &local_zone(), ClockFormat::H24);
        if !when.is_empty() {
            details = details.push(
                text(when)
                    .size(tokens.font.size_body_xs)
                    .color(colors.text_secondary),
            );
        }
    }

    let row: Element<'_, Message> =
        button::content(details, Some(Message::OpenThreadRoot(thread.event.clone()))).into();
    tooltip::tooltip(row, &t!("w11-panel-threads-open"), Position::Left)
}
