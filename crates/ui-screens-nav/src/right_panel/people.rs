//! People list: the filter, then the joined members and the invited ones. A row opens the info
//! of its member. The rows are a virtualised list, rebuilt from the members and the filter.

use crate::theme::fonts::text;
use core_api::ListDiff;
use core_api::rooms::{Member, MemberState};
use iced::alignment::Vertical;
use iced::widget::{column, container, row};
use iced::{Element, Length, Task};

use super::{Kind, Message, display_name, is_last, power_label};
use crate::screens::extras::streamer;
use crate::t;
use crate::theme;
use crate::widgets::avatar::Avatar;
use crate::widgets::ellipsis::ellipsis;
use crate::widgets::icon::Icon;
use crate::widgets::text_field::text_field;
use crate::widgets::virtual_list::{self, State as ListState};
use crate::widgets::{accessible, button, icon, separator};
use core_api::UserId;
use std::collections::HashMap;

/// Side of a row's avatar, in logical pixels.
const AVATAR_SIZE: f32 = 32.0;

/// One row of the people list: the label of a section, or a member.
#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    /// The label of the joined or the invited section, above its first member.
    Section(MemberState),
    /// A member of the list.
    Member(Member),
}

/// The rows of the people list, on the virtualised list.
#[derive(Debug)]
pub struct Rows {
    /// The rows to show, in order.
    pub(super) list: ListState<Row>,
}

impl Default for Rows {
    fn default() -> Self {
        Self {
            list: ListState::new(Vec::new()),
        }
    }
}

impl Rows {
    /// Replaces the rows with `people` (the members to list, in order), with a section label
    /// above each run of members of one state. Rows equal to the current ones are not sent
    /// again, so the list keeps its measures and its offset.
    pub fn reset(&mut self, people: &[&Member]) {
        let mut rows = Vec::with_capacity(people.len() + 2);
        let mut section: Option<MemberState> = None;
        for member in people {
            if section != Some(member.state) {
                section = Some(member.state);
                rows.push(Row::Section(member.state));
            }
            rows.push(Row::Member((*member).clone()));
        }
        if self.list.items() == rows.as_slice() {
            return;
        }
        self.list.apply_diff(ListDiff::Reset(rows));
    }

    /// The virtualised list of the rows, for the view.
    pub fn state(&self) -> &ListState<Row> {
        &self.list
    }

    /// Handles a message of the rows' list (scroll, measures).
    pub fn update(&mut self, message: virtual_list::Message) -> Task<virtual_list::Message> {
        self.list.update(message)
    }
}

/// Renders the people list. `people` are the rows, in the order to show them, `filter` is
/// the text in the filter field, and `notes` are the user notes shown as an icon when the
/// UserNotes feature is `notes_on`.
pub fn view<'a>(
    people: &'a Rows,
    filter: &'a str,
    notes_on: bool,
    notes: &'a HashMap<UserId, String>,
) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;

    let search = row![
        text_field(None, filter, &t!("w6-panel-filter"), Message::Filter).width(Length::Fill),
        button::secondary(&t!("w6-panel-invite"), Some(Message::Invite)),
    ]
    .spacing(tokens.space.x2)
    .align_y(Vertical::Center);

    let rows = people.state().items();
    let list: Element<'a, Message> = if rows.is_empty() {
        text(t!("w6-panel-no-matches"))
            .size(tokens.font.size_body_sm)
            .color(colors.text_secondary)
            .into()
    } else {
        container(virtual_list::virtual_list(
            people.state(),
            move |item| row_view(item, is_last(rows, item), notes_on, notes),
            |message| Message::List(Kind::People, message),
        ))
        .height(Length::Fill)
        .into()
    };

    let content = column![search, separator::horizontal(), list,]
        .spacing(tokens.space.x3)
        .width(Length::Fill)
        .height(Length::Fill);

    container(content)
        .padding(tokens.space.x4)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// One row of the list: a section label or a member, with the gap under it unless it is the last
/// row. The gap is padding: the virtual list stacks its rows without spacing.
fn row_view<'a>(
    item: &'a Row,
    last: bool,
    notes_on: bool,
    notes: &'a HashMap<UserId, String>,
) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;

    let content: Element<'a, Message> = match item {
        Row::Section(state) => {
            let label = match state {
                MemberState::Invited => t!("w6-panel-section-invited"),
                _ => t!("w6-panel-section-joined"),
            };
            container(
                text(label)
                    .size(tokens.font.size_body_xs)
                    .color(colors.text_secondary),
            )
            .padding([tokens.space.x2, tokens.space.x2])
            .into()
        }
        Row::Member(member) => {
            let has_note = notes_on && notes.contains_key(&member.id);
            member_row(member, has_note)
        }
    };
    if last {
        return content;
    }
    container(content)
        .width(Length::Fill)
        .padding(iced::Padding::ZERO.bottom(tokens.space.x1))
        .into()
}

/// One row: the avatar, the name, the user ID under it, and the power label on the right when
/// the member has one.
fn member_row(member: &Member, has_note: bool) -> Element<'_, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let name = display_name(member);

    let avatar: Element<'_, Message> = Avatar::new(member.id.as_str(), Some(name))
        .mxc(member.avatar.as_ref())
        .size(AVATAR_SIZE)
        .view();
    let mut name_line = row![
        ellipsis(streamer::name(name).into_owned())
            .emoji()
            .size(tokens.font.size_body_md)
            .color(colors.text_primary),
    ]
    .spacing(tokens.space.x1)
    .align_y(Vertical::Center);
    if has_note {
        let note_label = t!("w6-panel-has-note");
        name_line = name_line.push(accessible::labelled(
            icon::icon(Icon::Edit, 14.0, colors.icon_secondary),
            &note_label,
        ));
    }
    let mut names = column![name_line];
    if name != member.id.as_str() {
        names = names.push(
            ellipsis(streamer::name(member.id.as_str()).into_owned())
                .size(tokens.font.size_body_xs)
                .color(colors.text_secondary),
        );
    }
    let mut content = row![avatar, names.width(Length::Fill)]
        .spacing(tokens.space.x2)
        .align_y(Vertical::Center)
        .width(Length::Fill);
    if let Some(label) = power_label(member.power_level) {
        content = content.push(
            text(label)
                .size(tokens.font.size_body_xs)
                .color(colors.text_secondary),
        );
    }

    button::content(content, Some(Message::OpenMember(member.id.clone()))).into()
}
