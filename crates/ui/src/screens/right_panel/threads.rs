//! Threads: the page listing the threads of the open room, from the server, one page at a time.
//! Each row opens its thread in the timeline. The next page comes from the "Load more" button at
//! the end of the list.

use crate::theme::fonts::text;
use iced::alignment::Vertical;
use iced::widget::{column, container, row};
use iced::{Element, Length};
use lattice_core::api::rooms::Member;
use lattice_core::api::timeline::{ThreadFilter, ThreadRoot};

use super::{Kind, Message, Paged, display_name, divided, is_last, paged_footer};
use crate::screens::extras::streamer;
use crate::t;
use crate::theme;
use crate::widgets::badge;
use crate::widgets::button;
use crate::widgets::ellipsis::ellipsis;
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

/// The sender's name and the text of the latest reply of `thread`, when the server sent both.
fn latest_reply<'a>(thread: &'a ThreadRoot, members: &'a [Member]) -> Option<(&'a str, &'a str)> {
    let (sender, body) = (
        thread.latest_sender.as_ref()?,
        thread.latest_body.as_deref()?,
    );
    let who = members
        .iter()
        .find(|member| member.id == *sender)
        .map_or(sender.as_str(), display_name);
    Some((who, body))
}

/// The text of a thread's root: its preview, "Message deleted" for a removed root, and "Message
/// unavailable" for a root that cannot be shown (not a message, or not decryptable).
fn root_text(thread: &ThreadRoot) -> String {
    match (&thread.body, thread.redacted) {
        (_, true) => t!("w6-tile-redacted"),
        (Some(body), false) => body.clone(),
        (None, false) => t!("w6-panel-pinned-unavailable"),
    }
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
    let body = root_text(thread);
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
    // The latest reply, as Element's thread list shows it: its sender, then one line of its text.
    if let Some((who, latest)) = latest_reply(thread, members) {
        details = details.push(
            row![
                text(streamer::name(who).into_owned())
                    .size(tokens.font.size_body_xs)
                    .color(colors.text_secondary),
                ellipsis(streamer::preview(latest).into_owned())
                    .size(tokens.font.size_body_sm)
                    .color(colors.text_secondary),
            ]
            .spacing(tokens.space.x1)
            .width(Length::Fill),
        );
    }
    // The time of the latest activity: the latest reply's, when the server sent it.
    if let Some(timestamp) = thread.latest_timestamp_ms.or(thread.timestamp_ms) {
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

#[cfg(test)]
mod tests {
    use lattice_core::api::rooms::{Member, MemberState};
    use lattice_core::api::timeline::ThreadRoot;
    use lattice_core::api::{EventId, UserId};

    use super::{latest_reply, root_text};

    fn thread(latest: Option<(&str, &str)>) -> ThreadRoot {
        ThreadRoot {
            event: EventId::from("$root"),
            sender: UserId::from("@alice:lattice.test"),
            body: Some("root".to_owned()),
            redacted: false,
            timestamp_ms: Some(1_700_000_000_000),
            replies: latest.map(|_| 2),
            latest_sender: latest.map(|(sender, _)| UserId::from(sender)),
            latest_body: latest.map(|(_, body)| body.to_owned()),
            latest_event: None,
            latest_timestamp_ms: None,
            unread: false,
        }
    }

    #[test]
    fn root_of_a_removed_thread_reads_message_deleted() {
        let mut thread = thread(None);
        thread.body = None;
        thread.redacted = true;
        assert_eq!(root_text(&thread), "Message deleted");
    }

    #[test]
    fn root_without_a_preview_reads_message_unavailable() {
        let mut thread = thread(None);
        thread.body = None;
        assert_eq!(root_text(&thread), "Message unavailable");
    }

    fn member(id: &str, name: Option<&str>) -> Member {
        Member {
            id: UserId::from(id),
            display_name: name.map(str::to_owned),
            avatar: None,
            power_level: 0,
            state: MemberState::Joined,
        }
    }

    #[test]
    fn latest_reply_names_its_sender_with_their_display_name() {
        let members = [member("@bob:lattice.test", Some("Bob"))];
        let thread = thread(Some(("@bob:lattice.test", "thread one")));
        assert_eq!(latest_reply(&thread, &members), Some(("Bob", "thread one")));
    }

    #[test]
    fn latest_reply_falls_back_to_the_user_id_of_an_unknown_sender() {
        let thread = thread(Some(("@carol:lattice.test", "hi")));
        assert_eq!(
            latest_reply(&thread, &[]),
            Some(("@carol:lattice.test", "hi"))
        );
    }

    #[test]
    fn no_latest_reply_without_the_server_summary() {
        assert_eq!(latest_reply(&thread(None), &[]), None);
    }
}
