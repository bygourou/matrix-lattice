//! Member info: the page of one member of the people list. Its identity, its power label, and
//! the actions: message, verify, and for moderators remove and ban.

use iced::widget::{column, container, text};
use iced::{Element, Length};
use lattice_core::api::rooms::{Member, MemberState};

use super::{Message, back_button, display_name, power_label};
use crate::t;
use crate::theme::{self, fonts};
use crate::widgets::avatar::Avatar;
use crate::widgets::button;

/// Side of the member's avatar, in logical pixels.
const AVATAR_SIZE: f32 = 64.0;

/// Renders the info of `member`. `is_self` is the own user: no message or verify for it.
/// `can_moderate` shows remove and ban; `failed` shows that the last action failed.
pub fn view(
    member: &Member,
    is_self: bool,
    can_moderate: bool,
    failed: bool,
) -> Element<'_, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let name = display_name(member);

    let avatar: Element<'_, Message> = Avatar::new(member.id.as_str(), Some(name))
        .size(AVATAR_SIZE)
        .view();
    let title = text(name)
        .size(tokens.font.size_heading_sm)
        .font(fonts::weight(tokens.font.weight_semibold))
        .color(colors.text_primary);
    let id = text(member.id.as_str())
        .size(tokens.font.size_body_sm)
        .color(colors.text_secondary);

    let mut content = column![avatar, title, id]
        .spacing(tokens.space.x2)
        .width(Length::Fill);
    if let Some(label) = power_label(member.power_level) {
        content = content.push(
            text(label)
                .size(tokens.font.size_body_sm)
                .color(colors.text_secondary),
        );
    }

    let joined = member.state == MemberState::Joined;
    if joined && !is_self {
        content = content.push(button::secondary(
            &t!("w6-panel-send-message"),
            Some(Message::StartDm(member.id.clone())),
        ));
        content = content.push(button::secondary(
            &t!("w6-panel-verify"),
            Some(Message::Verify(member.id.clone())),
        ));
    }
    if can_moderate {
        content = content.push(button::destructive_secondary(
            &t!("w6-panel-remove"),
            Some(Message::Kick(member.id.clone())),
        ));
        content = content.push(button::destructive_secondary(
            &t!("w6-panel-ban"),
            Some(Message::Ban(member.id.clone())),
        ));
    }
    if failed {
        content = content.push(
            text(t!("w6-panel-error-action"))
                .size(tokens.font.size_body_sm)
                .color(colors.text_critical_primary),
        );
    }

    let page = column![back_button(), content]
        .spacing(tokens.space.x4)
        .width(Length::Fill);

    container(page)
        .padding(tokens.space.x4)
        .width(Length::Fill)
        .into()
}
