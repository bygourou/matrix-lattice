//! Device verification steps: choose the method, wait for the other device, compare the SAS
//! (emoji, or decimals), and the outcome. Layout and colours come from the active tokens.

use crate::theme::fonts::text;
use iced::widget::{column, row};
use iced::{Element, Length};
use lattice_core::api::crypto::SasEmoji;

use super::{Entry, Finished, Message, State, Step, actions, cancel, close, hint, line, warning};
use crate::t;
use crate::theme;
use crate::widgets::button;
use crate::widgets::error_text::error_text;

/// Renders the verification step of `state`.
pub fn view(state: &State) -> Element<'_, Message> {
    let tokens = theme::active();
    let body: Vec<Element<'_, Message>> = match &state.step {
        Step::Choose => vec![
            line(t!("w6-verify-choose")),
            actions(vec![
                button::primary(
                    &t!("w6-verify-with-device"),
                    Some(Message::VerifyWithDevice),
                )
                .into(),
                button::secondary(&t!("w6-verify-with-key"), Some(Message::UseRecoveryKey)).into(),
                cancel(),
            ]),
            // The way out when no other device can answer: reset the identity instead.
            actions(vec![
                button::link(&t!("w6-verify-cant-confirm"), Some(Message::CantConfirm)).into(),
            ]),
        ],
        Step::Waiting | Step::Working => {
            let status = match state.step {
                Step::Waiting => waiting_text(state),
                _ => t!("w6-verify-working"),
            };
            vec![hint(status), actions(vec![cancel()])]
        }
        Step::Sas { emojis, decimals } => {
            let mut body = Vec::new();
            match emojis {
                Some(list) => {
                    body.push(hint(t!("w6-verify-emoji-intro")));
                    body.push(emoji_row(list));
                }
                None => {
                    body.push(hint(t!("w6-verify-decimals-intro")));
                    // Strings, not numbers: Fluent groups digits (1,234), and the user
                    // compares these numbers digit by digit.
                    body.push(line(t!(
                        "w6-verify-decimals",
                        first = decimals.0.to_string(),
                        second = decimals.1.to_string(),
                        third = decimals.2.to_string(),
                    )));
                }
            }
            body.push(actions(vec![
                button::primary(&t!("w6-verify-match"), Some(Message::SasMatch)).into(),
                button::destructive_secondary(
                    &t!("w6-verify-mismatch"),
                    Some(Message::SasMismatch),
                )
                .into(),
            ]));
            body
        }
        Step::Done(Finished::Verified) => {
            vec![line(done_text(state)), actions(vec![close(true)])]
        }
        Step::Mismatched => vec![
            warning(t!("w6-verify-mismatched")),
            actions(vec![close(false)]),
        ],
        Step::Cancelled {
            reason,
            code,
            by_us,
            by_user,
        } => vec![
            hint(cancelled_text(reason, code, *by_us, *by_user)),
            actions(vec![
                button::primary(&t!("w6-verify-try-again"), Some(Message::TryAgain)).into(),
                close(false),
            ]),
        ],
        Step::Ended => vec![
            hint(t!("w6-verify-ended")),
            actions(vec![
                button::primary(&t!("w6-verify-try-again"), Some(Message::TryAgain)).into(),
                close(false),
            ]),
        ],
        Step::Failed => vec![
            error_text(t!("w6-verify-failed")),
            actions(vec![close(false)]),
        ],
        // Recovery steps are rendered by `recovery`; `Idle` shows nothing.
        Step::Idle
        | Step::Done(Finished::Recovered | Finished::RecoveredUnverified | Finished::Reset)
        | Step::EnterKey { .. }
        | Step::RecoveryWorking
        | Step::ShowKey
        | Step::ResetWorking
        | Step::ResetPassword { .. }
        | Step::ResetBrowser
        | Step::ResetConfirm => Vec::new(),
    };
    column(body)
        .spacing(tokens.space.x2)
        .width(Length::Fill)
        .into()
}

/// Human wording of a cancelled flow: the SDK cancel code when known, else the SDK reason.
pub(super) fn cancelled_text(reason: &str, code: &str, by_us: bool, by_user: bool) -> String {
    match code {
        "m.user" => {
            if !by_us {
                t!("w6-verify-cancelled-by-them")
            } else if by_user {
                t!("w6-verify-cancelled-by-us")
            } else {
                t!("w6-verify-cancelled-simultaneous")
            }
        }
        "m.timeout" => t!("w6-verify-cancelled-timeout"),
        "m.unknown_transaction" => t!("w6-verify-cancelled-unknown-transaction"),
        "m.unknown_method" => t!("w6-verify-cancelled-unknown-method"),
        "m.unexpected_message" => t!("w6-verify-cancelled-unexpected-message"),
        "m.key_mismatch" => t!("w6-verify-cancelled-key-mismatch"),
        "m.user_mismatch" => t!("w6-verify-cancelled-user-mismatch"),
        "m.invalid_message" => t!("w6-verify-cancelled-invalid-message"),
        "m.accepted" => t!("w6-verify-cancelled-accepted"),
        "m.mismatched_commitment" => t!("w6-verify-cancelled-mismatched-commitment"),
        "m.mismatched_sas" => t!("w6-verify-cancelled-mismatched-sas"),
        _ if reason.trim().is_empty() => t!("w6-verify-ended"),
        _ => reason.to_owned(),
    }
}

/// The line of the waiting step: the other device, or the user the flow is with.
pub(super) fn waiting_text(state: &State) -> String {
    match &state.entry {
        Some(Entry::VerifyUser(user)) => t!("w11-verify-user-waiting", user = user.as_str()),
        Some(Entry::VerifyOtherDevice { name, .. }) => {
            t!("w11-verify-waiting-device", device = name.as_str())
        }
        _ => t!("w6-verify-waiting"),
    }
}

/// The line of a verified step: this session, or the user the flow was with.
pub(super) fn done_text(state: &State) -> String {
    match &state.entry {
        Some(Entry::VerifyUser(user)) => t!("w11-verify-user-done", user = user.as_str()),
        _ => t!("w6-verify-done"),
    }
}

/// The seven emoji of the SAS, each with its English name (untranslated for now).
fn emoji_row<'a>(list: &[SasEmoji]) -> Element<'a, Message> {
    let tokens = theme::active();
    let cells: Vec<Element<'a, Message>> = list
        .iter()
        .map(|emoji| {
            column![
                text(emoji.symbol.clone())
                    .size(tokens.font.size_heading_lg)
                    .font(theme::fonts::EMOJI),
                hint(emoji.description.clone()),
            ]
            .spacing(tokens.space.x1)
            .align_x(iced::Center)
            .into()
        })
        .collect();
    row(cells).spacing(tokens.space.x2).into()
}
