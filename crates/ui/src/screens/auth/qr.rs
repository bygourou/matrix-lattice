//! The QR sign-in (MSC4108, F67b): this device shows a QR code that another device scans, then
//! the check code the other device shows, then the approval. The core sends each step as
//! [`SessionEvt::QrLoginProgress`]; the screen keeps the step it shows. Session level only: nothing
//! is saved. Scanning another device's code with this device's camera is not built yet.

use iced::widget::qr_code;
use lattice_core::api::session::{QR_LOGIN_INVALID_CODE, QrLoginProgress};
use lattice_core::api::{Command, ErrorKind, RequestId, SessionCmd};

use super::{State, Step};

/// What the QR sign-in shows, step by step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum QrStage {
    /// The login has started; the core has no code yet.
    Starting,
    /// This device shows its QR code for the other device to scan. The code is in `State::qr`.
    Ready,
    /// The other device scanned the code: the user types the check code it shows.
    Scanned,
    /// The check code is sent: the screen waits for the core, without the field.
    Checking,
    /// The other device approves the sign-in; `user_code` is the code to enter there.
    Approval { user_code: String },
    /// The approval is given: the encryption secrets come from the other device.
    Syncing,
    /// Cancel is sent: the QR code is hidden until the core answers with `LoginCancelled`.
    Cancelling,
}

impl QrStage {
    /// The order of the steps: a progress event from the core only moves the screen forward.
    fn order(&self) -> u8 {
        match self {
            QrStage::Starting => 0,
            QrStage::Ready => 1,
            QrStage::Scanned => 2,
            QrStage::Checking => 3,
            QrStage::Approval { .. } => 4,
            QrStage::Syncing => 5,
            QrStage::Cancelling => 6,
        }
    }
}

impl State {
    /// Queues a QR sign-in from the login form. The core answers with the progress of the login.
    pub(super) fn qr_login(&mut self) {
        let Some(homeserver_url) = self.login_server() else {
            return;
        };
        let request = RequestId::next();
        self.start(
            SessionCmd::LoginQrGenerate {
                request,
                homeserver_url,
            },
            request,
        );
        self.step = Step::Qr(QrStage::Starting);
    }

    /// Applies a step of the QR sign-in `login`. A step that is not ahead of the one shown is
    /// ignored, and so is every step once the cancel is sent. `ShowCheckCode` is the step of the
    /// scan flow (this device scans the other one), which is not built: it changes nothing here.
    pub(super) fn qr_progress(&mut self, login: RequestId, progress: QrLoginProgress) {
        let Step::Qr(current) = self.step.clone() else {
            return;
        };
        let next = match &progress {
            QrLoginProgress::Starting => QrStage::Starting,
            QrLoginProgress::QrReady { .. } => QrStage::Ready,
            QrLoginProgress::QrScanned => QrStage::Scanned,
            QrLoginProgress::ShowCheckCode { .. } => return,
            QrLoginProgress::WaitingForApproval { user_code } => QrStage::Approval {
                user_code: user_code.clone(),
            },
            QrLoginProgress::SyncingSecrets => QrStage::Syncing,
        };
        if current == QrStage::Cancelling || next.order() < current.order() {
            return;
        }
        match progress {
            QrLoginProgress::QrReady { data } => match qr_code::Data::new(&data) {
                Ok(code) => {
                    self.qr = Some(code);
                    self.step = Step::Qr(next);
                }
                Err(_) => self.qr_invalid(login),
            },
            QrLoginProgress::QrScanned => {
                if current != QrStage::Scanned {
                    self.check_code.clear();
                }
                self.step = Step::Qr(next);
            }
            _ => self.step = Step::Qr(next),
        }
    }

    /// The core sent a code that does not fit in a QR code. The login is cancelled and the login
    /// form shows the generic error.
    fn qr_invalid(&mut self, login: RequestId) {
        self.outbox
            .push(Command::Session(SessionCmd::CancelLogin { login }));
        self.fail(ErrorKind::Other(QR_LOGIN_INVALID_CODE.to_owned()));
    }

    /// Keeps the digits typed in the check code, two at most.
    pub(super) fn check_code_changed(&mut self, typed: String) {
        self.check_code = typed.chars().filter(char::is_ascii_digit).take(2).collect();
    }

    /// Queues the check code typed by the user, once: it needs exactly two digits (`07` is 7).
    /// The screen then waits for the core without the field, so a second submit sends nothing.
    pub(super) fn qr_check_code(&mut self) {
        let Some(login) = self.pending else {
            return;
        };
        if self.step != Step::Qr(QrStage::Scanned) || self.check_code.len() != 2 {
            return;
        }
        let Ok(code) = self.check_code.parse::<u8>() else {
            return;
        };
        self.outbox
            .push(Command::Session(SessionCmd::QrLoginCheckCode {
                login,
                code,
            }));
        self.step = Step::Qr(QrStage::Checking);
    }

    /// Forgets the QR code and the check code: the QR sign-in is over.
    pub(super) fn qr_reset(&mut self) {
        self.qr = None;
        self.check_code.clear();
    }
}
