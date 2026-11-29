//! Member info: the page of one member of the people list. Its identity, its power (a dropdown
//! for the members below us, the role as text otherwise), and the actions: message, verify, and
//! for moderators remove and ban. A remove or a ban asks for a reason and a confirmation first.

use std::fmt;

use crate::theme::fonts::text;
use iced::widget::{column, container, row};
use iced::{Element, Length};
use lattice_core::api::rooms::{Member, MemberState};

use super::{ADMIN_POWER, Confirm, MODERATOR_POWER, Message, display_name, power_label};
use crate::screens::extras::streamer;
use crate::t;
use crate::theme;
use crate::widgets::avatar::Avatar;
use crate::widgets::button::{self, Kind, Size};
use crate::widgets::dropdown::dropdown;
use crate::widgets::error_text::error_text;
use crate::widgets::scroll;
use crate::widgets::text_field::text_field;

/// Side of the member's avatar, in logical pixels.
const AVATAR_SIZE: f32 = 64.0;

/// What the member page shows besides the member.
pub struct Actions<'a> {
    /// The own user: no message or verify for it.
    pub is_self: bool,
    /// Remove and ban are offered.
    pub can_moderate: bool,
    /// Our power level, when we may set the member's level: the member is not us and is below us.
    pub own_power: Option<i64>,
    /// The kick or ban asked for this member, waiting for its confirmation.
    pub confirm: Option<&'a Confirm>,
    /// The reason typed in the confirmation.
    pub reason: &'a str,
    /// The last action failed.
    pub failed: bool,
    /// The member is ignored: the button offers to stop ignoring them.
    pub ignored: bool,
    /// An ignore or unignore is in flight: the ignore button is disabled.
    pub ignore_busy: bool,
}

/// One choice of the power dropdown: a level and its label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PowerOption {
    /// The power level chosen.
    pub level: i64,
    label: String,
}

impl fmt::Display for PowerOption {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}

/// The choices of the power dropdown, and the selected one. The presets our level allows, in
/// level order; a level that is not a preset is shown as "Custom (N)" and selected.
fn power_options(own: i64, current: i64) -> (Vec<PowerOption>, PowerOption) {
    let presets = [
        (0, t!("w6-panel-power-default")),
        (MODERATOR_POWER, t!("w6-panel-power-moderator")),
        (ADMIN_POWER, t!("w6-panel-power-admin")),
    ];
    let mut options: Vec<PowerOption> = presets
        .into_iter()
        .filter(|(level, _)| *level <= own)
        .map(|(level, role)| PowerOption {
            level,
            label: t!("w6-panel-power-option", role = role, level = level),
        })
        .collect();
    let selected = match options.iter().find(|option| option.level == current) {
        Some(option) => option.clone(),
        None => {
            let custom = PowerOption {
                level: current,
                label: t!("w6-panel-power-custom", level = current),
            };
            let at = options
                .iter()
                .position(|option| option.level > current)
                .unwrap_or(options.len());
            options.insert(at, custom.clone());
            custom
        }
    };
    (options, selected)
}

/// Renders the info of `member`, with what `actions` asks to show.
pub fn view<'a>(member: &'a Member, actions: Actions<'a>) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let name = display_name(member);

    let avatar: Element<'_, Message> = Avatar::new(member.id.as_str(), Some(name))
        .mxc(member.avatar.as_ref())
        .size(AVATAR_SIZE)
        .view();
    let id = text(streamer::name(member.id.as_str()).into_owned())
        .size(tokens.font.size_body_sm)
        .color(colors.text_secondary);

    let mut content = column![avatar, id]
        .spacing(tokens.space.x2)
        .width(Length::Fill);
    if member.state == MemberState::Invited {
        content = content.push(
            text(t!("w6-panel-section-invited"))
                .size(tokens.font.size_body_sm)
                .color(colors.text_secondary),
        );
    }
    match actions.own_power {
        Some(own) => content = content.push(power_section(member, own)),
        None => {
            if let Some(label) = power_label(member.power_level) {
                content = content.push(
                    text(label)
                        .size(tokens.font.size_body_sm)
                        .color(colors.text_secondary),
                );
            }
        }
    }

    // The action buttons fill the panel's width, as the member list of Element's panel does.
    let joined = member.state == MemberState::Joined;
    if joined && !actions.is_self {
        content = content.push(button::wide(
            Kind::Secondary,
            &t!("w6-panel-send-message"),
            Some(Message::StartDm(member.id.clone())),
            Size::Medium,
        ));
        content = content.push(button::wide(
            Kind::Secondary,
            &t!("w6-panel-verify"),
            Some(Message::Verify(member.id.clone())),
            Size::Medium,
        ));
    }
    content = content.push(button::wide(
        Kind::Secondary,
        &t!("w11-panel-copy-user-id"),
        Some(Message::CopyUserId(member.id.clone())),
        Size::Medium,
    ));
    if actions.can_moderate {
        match actions.confirm {
            Some(confirm) => {
                content = content.push(confirm_section(member, confirm, actions.reason));
            }
            None => {
                content = content.push(button::wide(
                    Kind::DestructiveSecondary,
                    &t!("w6-panel-remove"),
                    Some(Message::AskKick(member.id.clone())),
                    Size::Medium,
                ));
                content = content.push(button::wide(
                    Kind::DestructiveSecondary,
                    &t!("w6-panel-ban"),
                    Some(Message::AskBan(member.id.clone())),
                    Size::Medium,
                ));
            }
        }
    }
    if !actions.is_self {
        let (label, message) = if actions.ignored {
            (
                t!("w11-panel-unignore"),
                Message::Unignore(member.id.clone()),
            )
        } else {
            (t!("w11-panel-ignore"), Message::Ignore(member.id.clone()))
        };
        let on_press = (!actions.ignore_busy).then_some(message);
        content = content.push(button::wide(
            Kind::Secondary,
            &label,
            on_press,
            Size::Medium,
        ));
        content = content.push(button::wide(
            Kind::DestructiveSecondary,
            &t!("w11-panel-report-user"),
            Some(Message::ReportUser(member.id.clone())),
            Size::Medium,
        ));
    }
    if actions.failed {
        content = content.push(error_text(t!("w6-panel-error-action")));
    }

    scroll::vertical(
        container(content)
            .padding(tokens.space.x4)
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

/// The power dropdown of `member`, for our level `own`.
fn power_section(member: &Member, own: i64) -> Element<'_, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let (options, selected) = power_options(own, member.power_level);
    let user = member.id.clone();
    let field = dropdown(
        options,
        Some(selected),
        &t!("w6-panel-power-level"),
        move |option: PowerOption| Message::SetPower(user.clone(), option.level),
    );
    column![
        text(t!("w6-panel-power-level"))
            .size(tokens.font.size_body_xs)
            .color(colors.text_secondary),
        field,
    ]
    .spacing(tokens.space.x1)
    .into()
}

/// The question of a kick or a ban, the reason field and the buttons to confirm or cancel.
fn confirm_section<'a>(
    member: &Member,
    confirm: &Confirm,
    reason: &'a str,
) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let name = streamer::name(display_name(member)).into_owned();
    let question = match confirm {
        Confirm::Kick(_) => t!("w6-panel-confirm-kick", name = name),
        Confirm::Ban(_) => t!("w6-panel-confirm-ban", name = name),
    };
    column![
        text(question)
            .size(tokens.font.size_body_md)
            .color(colors.text_primary),
        text_field(None, reason, &t!("w6-panel-reason"), Message::Reason),
        row![
            button::wide(
                Kind::DestructivePrimary,
                &t!("w6-panel-confirm"),
                Some(Message::ConfirmAction),
                Size::Medium,
            ),
            button::wide(
                Kind::Secondary,
                &t!("w6-panel-cancel"),
                Some(Message::CancelAction),
                Size::Medium,
            ),
        ]
        .spacing(tokens.space.x2),
    ]
    .spacing(tokens.space.x2)
    .into()
}
