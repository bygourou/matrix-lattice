//! Member info: the page of one member of the people list, laid out after Element's user info
//! panel. A centred header (the avatar, the name, the user ID with a copy button, the invite
//! note), the flat action rows (message, share link, ignore), a security section with verify, the
//! admin tools for moderators (the power dropdown, remove, ban) and report last. The destructive actions are red text rows. A
//! kick or a ban asks for a reason and a confirmation first.

use std::fmt;

use crate::theme::fonts::text;
use crate::theme::{self, fonts};
use core_api::extras::USER_NOTE_MAX_CHARS;
use core_api::rooms::{Member, MemberState};
use iced::alignment::{Horizontal, Vertical};
use iced::widget::{column, container, row, text_editor};
use iced::{Element, Length};

use super::summary::row_action;
use super::{ADMIN_POWER, Confirm, MODERATOR_POWER, Message, display_name, power_label};
use crate::screens::extras::streamer;
use crate::t;
use crate::widgets::accessible;
use crate::widgets::avatar::Avatar;
use crate::widgets::button::{self, Kind, Size};
use crate::widgets::dropdown::dropdown;
use crate::widgets::error_text::error_text;
use crate::widgets::icon::{self, Icon, IconButtonSize};
use crate::widgets::rich_text::emoji;
use crate::widgets::scroll;
use crate::widgets::separator;
use crate::widgets::text_field::text_field;
use crate::widgets::tooltip::Position;

/// Side of the member's avatar, in logical pixels.
const AVATAR_SIZE: f32 = 80.0;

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
    /// The private note editor, when the UserNotes feature is on.
    pub note: Option<NoteView<'a>>,
}

/// The private note of a member, shown as a multi-line editor.
pub struct NoteView<'a> {
    /// The editor content.
    pub content: &'a text_editor::Content,
    /// A save is awaited.
    pub saving: bool,
    /// The last save failed.
    pub failed: bool,
    /// The last save failed because the notes are too large.
    pub too_large: bool,
    /// The draft is longer than the core accepts.
    pub too_long: bool,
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
    let joined = member.state == MemberState::Joined;

    // The header: centred, the avatar over the name and the user ID with its copy button.
    let avatar: Element<'_, Message> = Avatar::new(member.id.as_str(), Some(name))
        .mxc(member.avatar.as_ref())
        .size(AVATAR_SIZE)
        .view();
    let display = emoji::text(name)
        .size(tokens.font.size_heading_sm)
        .font(fonts::weight(tokens.font.weight_semibold))
        .color(colors.text_primary);
    let id_row = row![
        text(streamer::name(member.id.as_str()).into_owned())
            .size(tokens.font.size_body_sm)
            .color(colors.text_secondary),
        icon::round_icon_button_labelled(
            Icon::Copy,
            IconButtonSize::Small,
            Some(Message::CopyUserId(member.id.clone())),
            &t!("w11-panel-copy-user-id"),
            Position::Bottom,
        ),
    ]
    .spacing(tokens.space.x1)
    .align_y(Vertical::Center);
    let mut header = column![avatar, display, id_row]
        .spacing(tokens.space.x2)
        .align_x(Horizontal::Center)
        .width(Length::Fill);
    if member.state == MemberState::Invited {
        header = header.push(
            text(t!("w6-panel-section-invited"))
                .size(tokens.font.size_body_sm)
                .color(colors.text_secondary),
        );
    }
    // The role as text, when the dropdown does not show it.
    let role = match actions.own_power {
        Some(_) => None,
        None => power_label(member.power_level),
    };
    if let Some(label) = role {
        header = header.push(
            text(label)
                .size(tokens.font.size_body_sm)
                .color(colors.text_secondary),
        );
    }

    // The flat rows: message for a joined member, the link for anyone, ignore for anyone but us.
    let mut quick = column![].width(Length::Fill);
    if joined && !actions.is_self {
        quick = quick.push(row_action(
            Icon::Chat,
            t!("w6-panel-send-message"),
            Some(Message::StartDm(member.id.clone())),
            false,
        ));
    }
    quick = quick.push(row_action(
        Icon::Link,
        t!("w6-panel-share-link"),
        Some(Message::ShareLink(member.id.clone())),
        false,
    ));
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
        quick = quick.push(row_action(Icon::NotificationsOff, label, on_press, false));
    }

    let mut page = column![header, quick]
        .spacing(tokens.space.x4)
        .width(Length::Fill);

    // The private note: a multi-line plain-text field saved automatically.
    if let Some(note) = actions.note {
        let label = t!("w6-panel-note");
        let editor = accessible::labelled(
            text_editor(note.content)
                .on_action(Message::NoteEdit)
                .height(Length::Fixed(110.0)),
            &label,
        );
        let mut lines: Vec<Element<'a, Message>> = vec![
            heading(label),
            inset(editor),
            inset(
                text(t!("w6-panel-note-hint"))
                    .size(tokens.font.size_body_xs)
                    .color(colors.text_secondary),
            ),
        ];
        if note.too_long {
            lines.push(inset(error_text(t!(
                "w6-panel-note-too-long",
                max = USER_NOTE_MAX_CHARS
            ))));
        } else if note.failed {
            let line = if note.too_large {
                t!("w6-panel-note-too-large")
            } else {
                t!("w6-panel-note-failed")
            };
            lines.push(inset(error_text(line)));
        } else if note.saving {
            lines.push(inset(
                text(t!("w6-panel-note-saving"))
                    .size(tokens.font.size_body_xs)
                    .color(colors.text_secondary),
            ));
        }
        page = page
            .push(separator::horizontal())
            .push(column(lines).spacing(tokens.space.x2).width(Length::Fill));
    }

    // The security section: verify, for a joined member other than us.
    if joined && !actions.is_self {
        let verify = row_action(
            Icon::CheckCircle,
            t!("w6-panel-verify"),
            Some(Message::Verify(member.id.clone())),
            false,
        );
        page = page
            .push(separator::horizontal())
            .push(column![heading(t!("w6-panel-security")), verify].spacing(tokens.space.x2));
    }

    // The admin tools: the power dropdown for the members below us, remove and ban for the
    // moderators. A kick or a ban in question replaces its two rows with the confirmation.
    if actions.own_power.is_some() || actions.can_moderate {
        let mut admin = column![heading(t!("w6-panel-admin-tools"))]
            .spacing(tokens.space.x2)
            .width(Length::Fill);
        if let Some(own) = actions.own_power {
            admin = admin.push(inset(power_section(member, own)));
        }
        if actions.can_moderate {
            match actions.confirm {
                Some(confirm) => {
                    admin = admin.push(inset(confirm_section(member, confirm, actions.reason)));
                }
                None => {
                    admin = admin.push(row_action(
                        Icon::Leave,
                        t!("w6-panel-remove"),
                        Some(Message::AskKick(member.id.clone())),
                        true,
                    ));
                    admin = admin.push(row_action(
                        Icon::Lock,
                        t!("w6-panel-ban"),
                        Some(Message::AskBan(member.id.clone())),
                        true,
                    ));
                }
            }
        }
        page = page.push(separator::horizontal()).push(admin);
    }

    // Report is last, on its own rule, and it is a red text row like the other destructive ones.
    if !actions.is_self {
        page = page.push(separator::horizontal()).push(row_action(
            Icon::Warning,
            t!("w11-panel-report-user"),
            Some(Message::ReportUser(member.id.clone())),
            true,
        ));
    }
    if actions.failed {
        page = page.push(inset(error_text(t!("w6-panel-error-action"))));
    }

    scroll::vertical(
        container(page)
            .padding([tokens.space.x4, 0.0])
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

/// `content` inset from the panel's edges, as the flat rows are not: the dropdown, the
/// confirmation and the error text.
fn inset<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content)
        .padding([0.0, theme::active().space.x4])
        .width(Length::Fill)
        .into()
}

/// A section heading, inset like the dropdown: small, medium weight, in the secondary colour.
fn heading<'a>(label: String) -> Element<'a, Message> {
    let tokens = theme::active();
    inset(
        text(label)
            .size(tokens.font.size_body_sm)
            .font(fonts::weight(tokens.font.weight_medium))
            .color(tokens.colors.text_secondary),
    )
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
