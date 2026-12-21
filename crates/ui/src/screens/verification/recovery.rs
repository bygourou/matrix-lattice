//! Recovery steps: enter the recovery key, the progress of enabling or changing it, showing
//! the new key once, the identity reset (password, or approval in the browser), and the
//! failure of those steps.

use crate::theme::fonts::text;
use iced::{Element, Font};
use lattice_core::api::crypto::{RecoveryStep, SecretString};

use super::{
    Finished, KeyProblem, Message, State, Step, actions, cancel, close, hint, line, warning,
};
use crate::t;
use crate::theme;
use crate::widgets::button;
use crate::widgets::copy_button::copy_button;
use crate::widgets::error_text::error_text;
use crate::widgets::text_field::text_field;

/// Renders the recovery step of `state`.
pub fn view(state: &State) -> Element<'_, Message> {
    let tokens = theme::active();
    let body: Vec<Element<'_, Message>> = match &state.step {
        Step::EnterKey { problem } => enter_key(state, *problem),
        Step::RecoveryWorking => vec![hint(progress_text(state.progress.as_ref()))],
        Step::ShowKey => show_key(state),
        Step::ResetWorking => vec![hint(t!("w6-verify-working")), actions(vec![cancel()])],
        // Element's reset page: what the reset keeps and loses, before the destructive button.
        Step::ResetConfirm => vec![
            line(t!("w11-reset-confirm-title")),
            hint(format!("• {}", t!("w11-reset-confirm-kept"))),
            warning(format!("• {}", t!("w11-reset-confirm-history"))),
            hint(format!("• {}", t!("w11-reset-confirm-others"))),
            hint(format!("• {}", t!("w11-reset-confirm-devices"))),
            actions(vec![
                button::destructive_primary(
                    &t!("w11-reset-confirm-action"),
                    Some(Message::ConfirmReset),
                )
                .into(),
                cancel(),
            ]),
        ],
        Step::ResetPassword { rejected } => {
            let field = text_field(
                None,
                &state.password_input,
                &t!("w6-recovery-password-placeholder"),
                |value| Message::PasswordChanged(SecretString(value)),
            )
            .secure()
            .on_submit(Message::SubmitPassword);
            let field = if *rejected {
                field.error(&t!("w6-recovery-wrong-password"))
            } else {
                field
            };
            vec![
                hint(t!("w6-recovery-reset-password-intro")),
                field.into(),
                actions(vec![
                    button::primary(&t!("w6-recovery-continue"), Some(Message::SubmitPassword))
                        .into(),
                    cancel(),
                ]),
            ]
        }
        // The core already opened the approval page through the URL opener (crypto.rs).
        Step::ResetBrowser => vec![
            hint(t!("w6-recovery-reset-browser-intro")),
            actions(vec![cancel()]),
        ],
        Step::Done(Finished::Recovered) => {
            vec![line(t!("w6-recovery-accepted")), actions(vec![close(true)])]
        }
        // The backup is unlocked, but this device is not cross-signed: the reset warning (the
        // same entry as "Can't confirm?") is the way out, before its destructive button.
        Step::Done(Finished::RecoveredUnverified) => vec![
            line(t!("w11-recovery-unverified")),
            actions(vec![
                button::secondary(
                    &t!("w11-recovery-unverified-reset"),
                    Some(Message::CantConfirm),
                )
                .into(),
                close(false),
            ]),
        ],
        Step::Done(Finished::Reset) => {
            vec![
                line(t!("w6-recovery-reset-done")),
                actions(vec![close(true)]),
            ]
        }
        Step::Failed => vec![
            error_text(t!("w6-recovery-failed")),
            actions(vec![close(false)]),
        ],
        // Verification steps are rendered by `device`; `Idle` shows nothing.
        Step::Idle
        | Step::Choose
        | Step::Waiting
        | Step::Working
        | Step::Sas { .. }
        | Step::Done(Finished::Verified)
        | Step::Mismatched
        | Step::Cancelled { .. }
        | Step::Ended => Vec::new(),
    };
    iced::widget::column(body)
        .spacing(tokens.space.x2)
        .width(iced::Length::Fill)
        .into()
}

/// The recovery key field, with an error line after a wrong key or a failed check.
fn enter_key(state: &State, problem: Option<KeyProblem>) -> Vec<Element<'_, Message>> {
    let field = text_field(
        None,
        &state.key_input,
        &t!("w6-recovery-key-placeholder"),
        |value| Message::RecoveryKeyChanged(SecretString(value)),
    )
    .on_submit(Message::SubmitRecoveryKey);
    let field = match problem {
        Some(KeyProblem::Wrong) => field.error(&t!("w6-recovery-key-invalid")),
        Some(KeyProblem::Other) => field.error(&t!("w6-recovery-key-other")),
        None => field,
    };
    // The SDK reports no counts while it unlocks the storage and imports the keys: the line is
    // indeterminate, and shows from the press of Continue to the answer.
    let restoring = state
        .pending
        .is_some()
        .then(|| hint(t!("w11-recovery-restoring")));
    let mut body = vec![hint(t!("w6-recovery-enter-intro")), field.into()];
    body.extend(restoring);
    body.extend([
        button::link(
            &t!("w11-forgot-recovery-key"),
            Some(Message::ForgotRecoveryKey),
        )
        .into(),
        actions(vec![
            button::primary(
                &t!("w6-recovery-continue"),
                Some(Message::SubmitRecoveryKey),
            )
            .into(),
            cancel(),
        ]),
    ]);
    body
}

/// The new recovery key in a monospace line, with Copy, Save and "I've saved it". Locked: the
/// key is only shown once, so the dialog closes from its button alone.
fn show_key(state: &State) -> Vec<Element<'_, Message>> {
    let Some(key) = &state.recovery_key else {
        return Vec::new();
    };
    vec![
        hint(t!("w6-recovery-key-intro")),
        text(key.expose().to_owned()).font(Font::MONOSPACE).into(),
        actions(vec![
            copy_button(key.expose().to_owned()),
            button::secondary(&t!("w6-recovery-save"), Some(Message::SaveRecoveryKey)).into(),
            button::primary(&t!("w6-recovery-done"), Some(Message::Close)).into(),
        ]),
    ]
}

/// The progress line of enabling recovery. The counts are arguments of the translated message.
fn progress_text(step: Option<&RecoveryStep>) -> String {
    match step {
        None | Some(RecoveryStep::Starting) => t!("w6-recovery-progress-starting"),
        Some(RecoveryStep::CreatingBackup) => t!("w6-recovery-progress-backup"),
        Some(RecoveryStep::CreatingRecoveryKey) => t!("w6-recovery-progress-key"),
        Some(RecoveryStep::BackingUp { uploaded, total }) => t!(
            "w6-recovery-progress-upload",
            uploaded = *uploaded,
            total = *total,
        ),
    }
}
