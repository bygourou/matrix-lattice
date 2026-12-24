use iced::widget::column;

use super::*;
use crate::widgets::rich_text::emoji;

/// The card header of the panel: a bar of 64 px with the back button (every page but the
/// summary), the title of the page and the close button, over a 1 px rule. The buttons are
/// Element's round icon buttons.
pub(super) fn card_header<'a>(title: String, back: bool) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let mut bar = row![].spacing(tokens.space.x3).align_y(Vertical::Center);
    if back {
        bar = bar.push(icon::round_icon_button_labelled(
            Icon::ChevronLeft,
            IconButtonSize::Small,
            Some(Message::Back),
            &t!("w6-panel-back"),
            Position::Bottom,
        ));
    }
    let bar = bar
        .push(
            emoji::text(&title)
                .size(tokens.font.size_heading_sm)
                .font(fonts::weight(tokens.font.weight_semibold))
                .color(colors.text_primary)
                .wrapping(iced::widget::text::Wrapping::None)
                .width(Length::Fill),
        )
        .push(icon::round_icon_button_labelled(
            Icon::Close,
            IconButtonSize::Small,
            Some(Message::Close),
            &t!("w5-action-close"),
            Position::Bottom,
        ));
    let bar = container(bar)
        .width(Length::Fill)
        .height(Length::Fixed(HEADER_HEIGHT - RULE_THICKNESS))
        .padding(Padding::from([0.0, tokens.space.x4]))
        .align_y(Vertical::Center);
    let rule_colour = colors.separator_primary;
    let rule = container(
        space()
            .width(Length::Fill)
            .height(Length::Fixed(RULE_THICKNESS)),
    )
    .width(Length::Fill)
    .style(move |_: &iced::Theme| container::Style {
        background: Some(Background::Color(rule_colour)),
        ..container::Style::default()
    });
    column![bar, rule].width(Length::Fill).into()
}

/// The extensions page: a placeholder until the extensions exist.
pub(super) fn extensions_view<'a>() -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let page = text(t!("w6-panel-extensions-placeholder"))
        .size(tokens.font.size_body_md)
        .color(colors.text_secondary);
    container(page)
        .padding(tokens.space.x4)
        .width(Length::Fill)
        .into()
}

/// Whether `item` is the last of `items`, by address: the row closure of a virtual list gets no
/// index, so the separator under each row but the last one is decided this way. It holds because
/// the closure gets references into the same `items` buffer (zero-sized `T` is not supported: all
/// zero-sized items share one address).
pub(super) fn is_last<T>(items: &[T], item: &T) -> bool {
    items.last().is_some_and(|last| std::ptr::eq(last, item))
}

/// A row of a list, with the separator and the gap under it unless it is the last row. The gap
/// is padding: the virtual list stacks its rows without spacing.
pub(super) fn divided<'a>(row: Element<'a, Message>, last: bool) -> Element<'a, Message> {
    if last {
        return row;
    }
    let tokens = theme::active();
    column![row, separator::horizontal()]
        .spacing(tokens.space.x2)
        .width(Length::Fill)
        .padding(Padding::ZERO.bottom(tokens.space.x2))
        .into()
}

/// The end of a paginated list: the page in flight (once there are rows), the failure of the
/// page asked with its retry, or the button of the next page. `open` starts the list again and
/// `more` asks the next page; a failed first page is retried with `open`, a failed next page with
/// `more`. `None` when there is nothing to show.
pub(super) fn paged_footer<'a, T>(
    list: &Paged<T>,
    failed_text: String,
    open: Message,
    more: Message,
) -> Option<Element<'a, Message>> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    if list.loading() {
        if list.rows().is_empty() {
            return None;
        }
        return Some(
            text(t!("w11-spaces-loading-more"))
                .size(tokens.font.size_body_sm)
                .color(colors.text_secondary)
                .into(),
        );
    }
    if list.failed() {
        let retry = if list.loaded() { more } else { open };
        let failure = error_text(failed_text);
        return Some(
            column![
                failure,
                button::secondary(&t!("w11-spaces-retry"), Some(retry)),
            ]
            .spacing(tokens.space.x2)
            .into(),
        );
    }
    if list.has_next() {
        return Some(button::secondary(&t!("w6-spaces-load-more"), Some(more)).into());
    }
    None
}

impl State {
    /// Renders the screen.
    /// `rooms_unread` says whether a room of the account has an unread badge or a mention (see
    /// [`notifications::view`]): the notifications page then has no "all caught up" heading.
    pub fn view(&self, rooms_unread: bool) -> Element<'_, Message> {
        let room = match self.room_id.as_ref() {
            Some(room) => room,
            // The notifications are the account's: their page shows without a room, under the
            // same card header.
            None if self.page == Page::Notifications => {
                return column![
                    card_header(self.page_title(), self.has_back()),
                    notifications::view(
                        &self.notifications,
                        self.notifications_mentions,
                        rooms_unread,
                    ),
                ]
                .width(Length::Fill)
                .height(Length::Fill)
                .into();
            }
            None => {
                let tokens = theme::active();
                return container(text(t!("w6-room-no-room")).color(tokens.colors.text_secondary))
                    .padding(tokens.space.x4)
                    .into();
            }
        };
        let page: Element<'_, Message> = match &self.page {
            Page::Summary => {
                // The count waits for the first diff: before it, the list is empty, not zero.
                let joined = self.members_loaded.then(|| self.joined_count());
                summary::view(room, self.summary.as_ref(), joined)
            }
            Page::People => people::view(
                &self.people,
                self.filter.as_str(),
                self.user_notes_on,
                &self.user_notes,
            ),
            Page::Pinned => pinned::view(&self.pinned, &self.members, self.failed),
            Page::Threads => threads::view(&self.threads, &self.members, self.thread_filter),
            Page::Files => files::view(&self.files, &self.members),
            Page::Polls => polls::view(&self.polls),
            Page::Notifications => notifications::view(
                &self.notifications,
                self.notifications_mentions,
                rooms_unread,
            ),
            Page::Extensions => extensions_view(),
            Page::Member(user) => match self.members.iter().find(|m| &m.id == user) {
                Some(member) => {
                    let actions = member::Actions {
                        is_self: self.is_self(&member.id),
                        can_moderate: self.can_moderate(member),
                        own_power: self.power_editor(member),
                        confirm: self.confirm.as_ref().filter(|c| c.user() == &member.id),
                        reason: self.reason.as_str(),
                        failed: self.failed,
                        ignored: self.is_ignored(&member.id),
                        ignore_busy: self.ignoring.is_some(),
                        note: self.user_notes_on.then(|| member::NoteView {
                            content: &self.note_draft,
                            saving: self.note_request.is_some(),
                            failed: self.note_error,
                            too_large: self.note_error_too_large,
                            too_long: self.note_too_long,
                        }),
                    };
                    member::view(member, actions)
                }
                None => people::view(
                    &self.people,
                    self.filter.as_str(),
                    self.user_notes_on,
                    &self.user_notes,
                ),
            },
        };
        column![card_header(self.page_title(), self.has_back()), page]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    /// The title of the page, in the card header. A member's page is titled with the member's
    /// name (the people list when the member is not listed any more).
    pub(super) fn page_title(&self) -> String {
        match &self.page {
            Page::Summary => t!("w6-room-info"),
            Page::People => t!("w6-panel-people"),
            Page::Member(user) => match self.members.iter().find(|m| &m.id == user) {
                Some(member) => streamer::name(display_name(member)).into_owned(),
                None => t!("w6-panel-people"),
            },
            Page::Pinned => t!("w6-panel-pinned"),
            Page::Threads => t!("w11-panel-threads"),
            Page::Files => t!("w11-panel-files"),
            Page::Polls => t!("w11-panel-polls"),
            Page::Notifications => t!("w11-notif-title"),
            Page::Extensions => t!("w6-panel-extensions"),
        }
    }

    /// Whether the card header shows a back button: every page but the summary has one.
    pub(super) fn has_back(&self) -> bool {
        self.page != Page::Summary
    }
}
