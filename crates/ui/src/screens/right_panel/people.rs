//! People list: the filter, then the joined members and the invited ones. A row opens the info
//! of its member.

use iced::widget::{column, container, row, scrollable, text};
use iced::{Element, Length};
use lattice_core::api::rooms::{Member, MemberState};

use super::{Message, back_button, display_name, power_label};
use crate::t;
use crate::theme;
use crate::widgets::avatar::Avatar;
use crate::widgets::text_field::text_field;
use crate::widgets::{button, separator};

/// Side of a row's avatar, in logical pixels.
const AVATAR_SIZE: f32 = 32.0;

/// Renders the people list. `people` are the rows, in the order to show them, and `filter` is
/// the text in the filter field.
pub fn view<'a>(people: Vec<&'a Member>, filter: &'a str) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;

    let title = text(t!("w6-panel-people"))
        .size(tokens.font.size_heading_sm)
        .font(theme::fonts::weight(tokens.font.weight_semibold))
        .color(colors.text_primary);
    let search = text_field(None, filter, &t!("w6-panel-filter"), Message::Filter);

    let mut list = column![].spacing(tokens.space.x1).width(Length::Fill);
    if people.is_empty() {
        list = list.push(
            text(t!("w6-panel-no-matches"))
                .size(tokens.font.size_body_sm)
                .color(colors.text_secondary),
        );
    }
    let mut section: Option<MemberState> = None;
    for member in people {
        if section != Some(member.state) {
            section = Some(member.state);
            let label = match member.state {
                MemberState::Invited => t!("w6-panel-section-invited"),
                _ => t!("w6-panel-section-joined"),
            };
            list = list.push(
                container(
                    text(label)
                        .size(tokens.font.size_body_xs)
                        .color(colors.text_secondary),
                )
                .padding([tokens.space.x2, tokens.space.x2]),
            );
        }
        list = list.push(member_row(member));
    }

    let content = column![
        back_button(),
        title,
        search,
        separator::horizontal(),
        scrollable(list).height(Length::Fill),
    ]
    .spacing(tokens.space.x3)
    .width(Length::Fill)
    .height(Length::Fill);

    container(content)
        .padding(tokens.space.x4)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// One row: the avatar, the name, the user ID under it, and the power label on the right when
/// the member has one.
fn member_row(member: &Member) -> Element<'_, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let name = display_name(member);

    let avatar: Element<'_, Message> = Avatar::new(member.id.as_str(), Some(name))
        .size(AVATAR_SIZE)
        .view();
    let mut names = column![
        text(name)
            .size(tokens.font.size_body_md)
            .color(colors.text_primary),
    ];
    if name != member.id.as_str() {
        names = names.push(
            text(member.id.as_str())
                .size(tokens.font.size_body_xs)
                .color(colors.text_secondary),
        );
    }
    let mut content = row![avatar, names.width(Length::Fill)]
        .spacing(tokens.space.x2)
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
