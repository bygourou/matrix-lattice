//! Threads: the page listing the threads of the open room, from the server, one page at a time.
//! Each row opens its thread in the timeline. The next page comes from the "Load more" button at
//! the end of the list.

use iced::alignment::Vertical;
use iced::widget::{column, container, row, text};
use iced::{Element, Length};
use lattice_core::api::rooms::Member;
use lattice_core::api::timeline::{ThreadFilter, ThreadRoot};

use super::{Kind, Message, Paged, display_name, divided, is_last, paged_footer};
use crate::screens::extras::streamer;
use crate::t;
use crate::theme;
use crate::widgets::badge;
use crate::widgets::button;
use crate::widgets::tabs::{self, Tab};
use crate::widgets::time::{ClockFormat, local_zone, timeline_time};
use crate::widgets::tooltip::{self, Position};
use crate::widgets::virtual_list;

/// Renders the threads page: the filter tabs, the rows so far, the state of the page in flight,
/// and the footer.
pub fn view<'a>(
    threads: &'a Paged<ThreadRoot>,
    members: &'a [Member],
    filter: ThreadFilter,
) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;

    let all = t!("w11-panel-threads-all");
    let mine = t!("w11-panel-threads-mine");
    let filters = [
        Tab::new(ThreadFilter::All, &all, None),
        Tab::new(ThreadFilter::Mine, &mine, None),
    ];
    let mut page = column![tabs::tabs(&filters, &filter, Message::ThreadFilter)]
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
            page = page.push(match filter {
                ThreadFilter::All => column![
                    text(t!("w11-panel-threads-empty"))
                        .size(tokens.font.size_body_md)
                        .color(colors.text_primary),
                    text(t!("w11-panel-threads-empty-hint"))
                        .size(tokens.font.size_body_sm)
                        .color(colors.text_secondary),
                ]
                .spacing(tokens.space.x1),
                ThreadFilter::Mine => column![
                    text(t!("w11-panel-threads-mine-empty"))
                        .size(tokens.font.size_body_md)
                        .color(colors.text_primary),
                ],
            });
        }
    } else {
        page = page.push(
            container(virtual_list::virtual_list(
                threads.state(),
                move |thread| divided(row_view(thread, members), is_last(rows, thread)),
                |message| Message::List(Kind::Threads, message),
            ))
            .height(Length::Fill),
        );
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

/// One thread: the sender and the text of its root, the reply count and the time when known. An
/// unread thread has a dot after the sender. The whole row opens the thread.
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
    let sender = streamer::name(sender).into_owned();
    let body = streamer::preview(&body).into_owned();

    let mut sender_line = row![
        text(sender)
            .size(tokens.font.size_body_md)
            .color(colors.text_primary),
    ]
    .spacing(tokens.space.x2)
    .align_y(Vertical::Center);
    if thread.unread {
        sender_line = sender_line.push(tooltip::tooltip(
            badge::unread_dot(),
            &t!("w11-panel-threads-unread"),
            Position::Left,
        ));
    }

    let mut details = column![
        sender_line,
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
