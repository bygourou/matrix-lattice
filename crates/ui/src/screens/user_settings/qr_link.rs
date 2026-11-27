//! Link new device (MSC4108, F67b-2): this device, already signed in, shows a QR code that a new
//! device scans, then the check code the new device shows is typed here, then the approval in the
//! browser. The core sends each step as [`SessionEvt::QrGrantProgress`]; the tab keeps the step it
//! shows. Nothing is saved. Scanning a code shown by the new device with this device's camera is
//! not built here.

use std::fmt;

use iced::widget::{column, container, qr_code};
use iced::{Color, Element, Length};
use lattice_core::api::session::{
    QR_GRANT_NEEDS_CROSS_SIGNING, QR_LOGIN_UNSUPPORTED, QR_LOGIN_WRONG_CHECK_CODE, QrGrantProgress,
};
use lattice_core::api::{Command, ErrorKind, RequestId, SessionCmd};

use super::sessions::Message;
use super::{heading, line};
use crate::t;
use crate::theme::Tokens;
use crate::widgets::accessible::labelled;
use crate::widgets::button;
use crate::widgets::spinner::spinner_static;
use crate::widgets::text_field::text_field;

/// The size of one module of the QR code, in pixels.
const QR_CELL_SIZE: f32 = 4.0;

/// The check code typed in the field. Its `Debug` never prints it.
#[derive(Clone)]
pub struct CheckCode(pub String);

impl fmt::Debug for CheckCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CheckCode(<redacted>)")
    }
}

/// What the Link new device flow shows, step by step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stage {
    /// The grant has started; the core has no code yet.
    Starting,
    /// This device shows its QR code for the new device to scan. The code is in [`Grant::qr`].
    Ready,
    /// The new device scanned the code: the user types the check code it shows.
    Scanned,
    /// The check code is sent: the tab waits for the core, without the field.
    Checking,
    /// The check code matched: the user approves the new login on the page at `uri`.
    Approval { uri: String },
    /// The approval is given: the encryption secrets go to the new device.
    Syncing,
    /// Cancel is sent: the tab waits for the core to answer.
    Cancelling,
    /// The new device is signed in. This device stays signed in.
    Done,
    /// The grant failed, for the reason shown.
    Failed(Failure),
}

/// Why a grant failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// This device has no cross-signing keys to share.
    NeedsCrossSigning,
    /// The homeserver does not support linking a device by QR code.
    Unsupported,
    /// The check code typed does not match the one the new device shows.
    WrongCode,
    /// Anything else.
    Other,
}

/// One grant of this device to a new device. Not `Clone` nor `PartialEq`: the QR code data is
/// neither.
pub struct Grant {
    /// The request of the grant, the one every answer carries.
    request: RequestId,
    /// The step shown.
    pub(super) stage: Stage,
    /// The QR code to scan, once the core sent it.
    pub(super) qr: Option<qr_code::Data>,
    /// The check code being typed, two digits at most.
    pub(super) check_code: String,
    /// The approval page was opened: only then can the user confirm the approval.
    pub(super) opened: bool,
    /// The approval page was confirmed: the grant goes on, the button is gone.
    pub(super) continued: bool,
}

impl fmt::Debug for Grant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const REDACTED: &str = "<redacted>";
        f.debug_struct("Grant")
            .field("request", &self.request)
            .field("stage", &stage_name(&self.stage))
            .field("qr", &self.qr.as_ref().map(|_| REDACTED))
            .field("check_code", &REDACTED)
            .field("opened", &self.opened)
            .field("continued", &self.continued)
            .finish()
    }
}

/// The name of a step, for the `Debug` of a grant: the approval page is not printed.
fn stage_name(stage: &Stage) -> &'static str {
    match stage {
        Stage::Starting => "Starting",
        Stage::Ready => "Ready",
        Stage::Scanned => "Scanned",
        Stage::Checking => "Checking",
        Stage::Approval { .. } => "Approval",
        Stage::Syncing => "Syncing",
        Stage::Cancelling => "Cancelling",
        Stage::Done => "Done",
        Stage::Failed(_) => "Failed",
    }
}

impl Stage {
    /// The order of the steps: a progress event from the core only moves the screen forward.
    /// Cancelling, done and failed come after every step, so no progress moves them.
    fn order(&self) -> u8 {
        match self {
            Stage::Starting => 0,
            Stage::Ready => 1,
            Stage::Scanned => 2,
            Stage::Checking => 3,
            Stage::Approval { .. } => 4,
            Stage::Syncing => 5,
            Stage::Cancelling | Stage::Done | Stage::Failed(_) => 6,
        }
    }
}

impl Grant {
    /// A grant just started, waiting for the core's first step.
    pub fn new(request: RequestId) -> Self {
        Self {
            request,
            stage: Stage::Starting,
            qr: None,
            check_code: String::new(),
            opened: false,
            continued: false,
        }
    }

    /// Forgets what the grant showed: the QR code and the check code typed. Once the grant is
    /// over, cancelled or failed, neither is of any use.
    fn forget(&mut self) {
        self.qr = None;
        self.check_code.clear();
    }

    /// Whether `request` is the grant's request.
    pub fn is(&self, request: RequestId) -> bool {
        self.request == request
    }

    /// Whether the grant is over: it is done or it failed.
    pub fn finished(&self) -> bool {
        matches!(self.stage, Stage::Done | Stage::Failed(_))
    }

    /// Applies a step of the core. A step that is not ahead of the one shown is ignored, and so is
    /// every step once the cancel is sent. `ShowCheckCode` is the step of the scan flow (this device
    /// scans the new one), which is not built: it changes nothing here.
    pub fn progress(&mut self, progress: QrGrantProgress, outbox: &mut Vec<Command>) {
        let next = match &progress {
            QrGrantProgress::Starting => Stage::Starting,
            QrGrantProgress::QrReady { .. } => Stage::Ready,
            QrGrantProgress::QrScanned => Stage::Scanned,
            QrGrantProgress::ShowCheckCode { .. } => return,
            QrGrantProgress::WaitingForAuth { uri } => Stage::Approval { uri: uri.clone() },
            QrGrantProgress::SyncingSecrets => Stage::Syncing,
        };
        if next.order() <= self.stage.order() {
            return;
        }
        match progress {
            QrGrantProgress::QrReady { data } => match qr_code::Data::new(&data) {
                Ok(code) => {
                    self.qr = Some(code);
                    self.stage = Stage::Ready;
                }
                Err(_) => {
                    // The new device cannot read a code of this size: the grant is stopped.
                    outbox.push(Command::Session(SessionCmd::CancelLogin {
                        login: self.request,
                    }));
                    self.stage = Stage::Failed(Failure::Other);
                }
            },
            _ => self.stage = next,
        }
    }

    /// The grant is done: the new device is signed in. Its code is no longer shown.
    pub fn done(&mut self) {
        self.forget();
        self.stage = Stage::Done;
    }

    /// The core answered the grant with an error: the grant failed, for the reason of `kind`.
    pub fn fail(&mut self, kind: &ErrorKind) {
        self.forget();
        self.stage = Stage::Failed(failure_of(kind));
    }

    /// Sends the cancel once, unless the grant is over or the cancel is sent already.
    pub fn cancel(&mut self, outbox: &mut Vec<Command>) {
        if self.finished() || self.stage == Stage::Cancelling {
            return;
        }
        outbox.push(Command::Session(SessionCmd::CancelLogin {
            login: self.request,
        }));
        self.forget();
        self.stage = Stage::Cancelling;
    }

    /// Whether the cancel is on its way: the core answers it, the grant is then over.
    pub fn is_cancelling(&self) -> bool {
        self.stage == Stage::Cancelling
    }

    /// Keeps the digits typed in the check code, two at most. Only while the code is asked.
    pub fn check_code_changed(&mut self, typed: String) {
        if self.stage != Stage::Scanned {
            return;
        }
        self.check_code = typed.chars().filter(char::is_ascii_digit).take(2).collect();
    }

    /// Sends the check code typed, once: it needs exactly two digits (`07` is 7). The tab then
    /// waits for the core without the field, so a second submit sends nothing.
    pub fn submit_code(&mut self, outbox: &mut Vec<Command>) {
        if self.stage != Stage::Scanned || self.check_code.len() != 2 {
            return;
        }
        let Ok(code) = self.check_code.parse::<u8>() else {
            return;
        };
        outbox.push(Command::Session(SessionCmd::GrantQrCheckCode {
            login: self.request,
            code,
        }));
        self.check_code.clear();
        self.stage = Stage::Checking;
    }

    /// Opens the approval page in the system browser, once the grant waits for the approval.
    pub fn open_approval(&mut self, outbox: &mut Vec<Command>) {
        let Stage::Approval { uri } = &self.stage else {
            return;
        };
        if self.continued {
            return;
        }
        outbox.push(Command::Session(SessionCmd::OpenUrl { url: uri.clone() }));
        self.opened = true;
    }

    /// The approval page is open and the user approved: the grant goes on, once. Nothing is sent
    /// before the page was opened from this tab.
    pub fn approved(&mut self, outbox: &mut Vec<Command>) {
        if !matches!(self.stage, Stage::Approval { .. }) || !self.opened || self.continued {
            return;
        }
        self.continued = true;
        outbox.push(Command::Session(SessionCmd::GrantQrContinue {
            login: self.request,
        }));
    }
}

/// The failure an error of the core stands for: the QR grant messages, or a generic failure.
fn failure_of(kind: &ErrorKind) -> Failure {
    match kind {
        ErrorKind::Other(message) if message.as_str() == QR_GRANT_NEEDS_CROSS_SIGNING => {
            Failure::NeedsCrossSigning
        }
        ErrorKind::Other(message) if message.as_str() == QR_LOGIN_UNSUPPORTED => {
            Failure::Unsupported
        }
        ErrorKind::Other(message) if message.as_str() == QR_LOGIN_WRONG_CHECK_CODE => {
            Failure::WrongCode
        }
        _ => Failure::Other,
    }
}

/// The Link new device panel: the step shown, its text and its buttons. Cancel is always there
/// until the grant is over, then Close.
pub fn view<'a>(grant: &'a Grant, tokens: &Tokens) -> Element<'a, Message> {
    let secondary = tokens.colors.text_secondary;
    let mut items: Vec<Element<'a, Message>> = vec![heading(tokens, t!("w11-sessions-link-start"))];
    match &grant.stage {
        Stage::Starting => items.push(spinner_line(tokens, t!("w11-auth-qr-starting"))),
        Stage::Ready => {
            items.push(line(tokens, secondary, t!("w11-auth-qr-instructions")));
            items.push(qr_image(grant.qr.as_ref(), tokens));
        }
        Stage::Scanned => {
            items.push(heading(tokens, t!("w11-auth-qr-check-title")));
            items.push(line(tokens, secondary, t!("w11-auth-qr-check-explainer")));
            let label = t!("w11-auth-qr-check-label");
            let field = text_field(Some(label.as_str()), &grant.check_code, "", |typed| {
                Message::LinkCheckCode(CheckCode(typed))
            })
            .on_submit(Message::SubmitLinkCode);
            items.push(field.width(Length::Fill).into());
            let ready = grant.check_code.len() == 2;
            items.push(
                button::primary(
                    &t!("auth-continue"),
                    ready.then_some(Message::SubmitLinkCode),
                )
                .into(),
            );
        }
        Stage::Checking => {
            items.push(heading(tokens, t!("w11-auth-qr-check-title")));
            items.push(line(tokens, secondary, t!("w11-auth-qr-check-explainer")));
            items.push(spinner_line(tokens, t!("w11-auth-qr-waiting")));
        }
        Stage::Approval { .. } => {
            items.push(heading(tokens, t!("w11-sessions-link-approval-title")));
            items.push(line(
                tokens,
                secondary,
                t!("w11-sessions-link-approval-body"),
            ));
            let open = (!grant.continued).then_some(Message::OpenLinkApproval);
            items.push(button::secondary(&t!("w11-sessions-link-approval-open"), open).into());
            if grant.continued {
                items.push(spinner_line(tokens, t!("w11-auth-qr-waiting")));
            } else if grant.opened {
                items.push(
                    button::primary(
                        &t!("w11-sessions-link-approved"),
                        Some(Message::LinkApproved),
                    )
                    .into(),
                );
            }
        }
        Stage::Syncing => items.push(spinner_line(tokens, t!("w11-auth-qr-syncing"))),
        Stage::Cancelling => items.push(spinner_line(tokens, t!("w11-auth-working"))),
        Stage::Done => items.push(line(
            tokens,
            tokens.colors.text_primary,
            t!("w11-sessions-link-done"),
        )),
        Stage::Failed(failure) => items.push(line(
            tokens,
            tokens.colors.text_critical_primary,
            failure_text(*failure),
        )),
    }
    if grant.finished() {
        items.push(
            button::secondary(&t!("w11-sessions-link-close"), Some(Message::CloseLink)).into(),
        );
    } else {
        let cancel = (!grant.is_cancelling()).then_some(Message::CancelLink);
        // A link, not a tertiary button: its padding would indent the label off the column's edge.
        items.push(button::link(&t!("auth-cancel"), cancel).into());
    }
    column(items)
        .spacing(tokens.space.x2)
        .width(Length::Fill)
        .into()
}

/// The text of a failed grant.
fn failure_text(failure: Failure) -> String {
    match failure {
        Failure::NeedsCrossSigning => t!("w11-sessions-link-needs-cross-signing"),
        Failure::Unsupported => t!("w11-sessions-link-unsupported"),
        Failure::WrongCode => t!("w11-auth-qr-wrong-code"),
        Failure::Other => t!("w11-sessions-link-failed"),
    }
}

/// A spinner with a line of text beside it, while a step of the grant runs.
fn spinner_line<'a>(tokens: &Tokens, content: String) -> Element<'a, Message> {
    iced::widget::row![
        spinner_static(tokens.space.x4),
        line(tokens, tokens.colors.text_secondary, content),
    ]
    .spacing(tokens.space.x2)
    .into()
}

/// The QR code to scan, centred, dark modules on a light ground whichever way the theme runs.
/// Nothing when there is no code yet.
fn qr_image<'a>(data: Option<&'a qr_code::Data>, tokens: &Tokens) -> Element<'a, Message> {
    let Some(data) = data else {
        return column![].into();
    };
    let ink = tokens.colors.text_primary;
    let paper = tokens.colors.bg_canvas_default;
    let (cell, background) = if brightness(ink) < brightness(paper) {
        (ink, paper)
    } else {
        (paper, ink)
    };
    let code = qr_code(data)
        .cell_size(QR_CELL_SIZE)
        .style(move |_: &iced::Theme| qr_code::Style { cell, background });
    container(labelled(code, &t!("w11-auth-qr-code-label")))
        .width(Length::Fill)
        .center_x(Length::Fill)
        .into()
}

/// The sum of the channels of a colour: a rough measure of how light it is.
fn brightness(color: Color) -> f32 {
    color.r + color.g + color.b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_code_debug_is_redacted() {
        let code = CheckCode("42".to_owned());

        assert!(!format!("{code:?}").contains("42"));
    }

    #[test]
    fn failures_map_the_grant_messages() {
        let other = |text: &str| ErrorKind::Other(text.to_owned());

        assert_eq!(
            failure_of(&other(QR_GRANT_NEEDS_CROSS_SIGNING)),
            Failure::NeedsCrossSigning
        );
        assert_eq!(
            failure_of(&other(QR_LOGIN_UNSUPPORTED)),
            Failure::Unsupported
        );
        assert_eq!(
            failure_of(&other(QR_LOGIN_WRONG_CHECK_CODE)),
            Failure::WrongCode
        );
        assert_eq!(failure_of(&ErrorKind::Network), Failure::Other);
    }
}
