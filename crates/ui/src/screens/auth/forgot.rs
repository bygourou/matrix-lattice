//! Password reset (W11, F31b): the email form, the link check, the new password, and the end.
//! The views are in [`super::view`].

use lattice_core::api::session::{Password, RegisterRefusal, ServerInfo};
use lattice_core::api::{RequestId, SessionCmd};

use super::{Method, State, Step, methods};

/// The steps of a password reset, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ForgotStage {
    /// The email address of the account, to send the reset link to.
    Email,
    /// The link is sent: the user opens it in the mail, then moves on.
    EmailSent,
    /// The new password, once the link was clicked.
    Reset,
    /// The password is changed. Nothing is logged in.
    Done,
}

/// Whether the login form offers Forgotten your password?: only with a password login. The other
/// ways to sign in keep their passwords elsewhere.
pub(super) fn forgot_offered(info: &ServerInfo) -> bool {
    methods(info).contains(&Method::Password)
}

impl State {
    /// Opens the reset from the login form. The login form's typed values are not carried over.
    pub(super) fn open_forgot(&mut self) {
        if self.pending.is_some() || self.step != Step::Login || self.picker.is_some() {
            return;
        }
        match &self.info {
            Some(info) if forgot_offered(info) => {}
            _ => return,
        }
        self.step = Step::Forgot(ForgotStage::Email);
        self.email.clear();
        self.password.clear();
        self.confirm.clear();
        self.logout_devices = false;
        self.refusal = None;
        self.error = None;
    }

    /// Does the step's action: sends the reset link, moves on from the mail, or sends the new
    /// password.
    pub(super) fn forgot_submit(&mut self, stage: ForgotStage) {
        match stage {
            ForgotStage::Email => self.request_reset(),
            ForgotStage::EmailSent => {
                self.refusal = None;
                self.step = Step::Forgot(ForgotStage::Reset);
            }
            ForgotStage::Reset => self.reset_password(),
            ForgotStage::Done => {}
        }
    }

    /// Queues the reset link request for the trimmed email address of the form.
    fn request_reset(&mut self) {
        let Some(homeserver_url) = self.server() else {
            return;
        };
        let email = self.email.trim().to_owned();
        if email.is_empty() {
            return;
        }
        let request = RequestId::next();
        self.start(
            SessionCmd::RequestPasswordReset {
                request,
                homeserver_url,
                email,
            },
            request,
        );
    }

    /// Queues the new password. Nothing happens for a blank password or a mismatch.
    fn reset_password(&mut self) {
        if self.password.trim().is_empty() || !self.passwords_match() {
            return;
        }
        let request = RequestId::next();
        self.start(
            SessionCmd::ResetPassword {
                request,
                new_password: Password(self.password.clone()),
                logout_devices: self.logout_devices,
            },
            request,
        );
    }

    /// The reset link is sent: the mail step is on screen.
    pub(super) fn reset_email_sent(&mut self) {
        self.pending = None;
        self.refusal = None;
        self.step = Step::Forgot(ForgotStage::EmailSent);
    }

    /// The server refused the request: the step that asked stays on screen, with the reason.
    pub(super) fn reset_refused(&mut self, reason: RegisterRefusal) {
        self.pending = None;
        self.refusal = Some(reason);
    }

    /// The password is changed: the done step is on screen, and the typed passwords are cleared.
    pub(super) fn reset_done(&mut self) {
        self.pending = None;
        self.password.clear();
        self.confirm.clear();
        self.refusal = None;
        self.step = Step::Forgot(ForgotStage::Done);
    }
}

#[cfg(test)]
mod tests {
    use lattice_core::api::session::{LoginFlow, Password, RegisterRefusal};
    use lattice_core::api::{Area, Command, ErrorKind, Event, SessionCmd, SessionEvt};

    use super::super::Message;
    use super::super::tests::{at_login, info, password_and_sso, sent, sent_request};
    use super::*;

    fn at_forgot() -> State {
        let mut state = at_login(password_and_sso());
        let _ = state.update(Message::OpenForgot);
        state
    }

    /// The reset form: the link was sent, the user moved on from the mail.
    fn at_reset_form() -> State {
        let mut state = at_forgot();
        let _ = state.update(Message::EmailChanged("alice@example.org".to_owned()));
        let _ = state.update(Message::Submit);
        let _ = state.take_outbox();
        let request = state.pending.expect("a reset is waiting");
        state.on_event(&Event::Session(SessionEvt::PasswordResetEmailSent {
            request,
        }));
        let _ = state.update(Message::Submit);
        state
    }

    /// The reset form with a matching new password submitted: the request is waiting.
    fn at_reset_sent() -> State {
        let mut state = at_reset_form();
        let _ = state.update(Message::PasswordChanged(Password("new-secret".to_owned())));
        let _ = state.update(Message::ConfirmChanged(Password("new-secret".to_owned())));
        let _ = state.update(Message::Submit);
        let _ = state.take_outbox();
        state
    }

    #[test]
    fn forgot_link_only_with_password_method() {
        assert!(forgot_offered(&password_and_sso()));
        let sso_only = info(vec![LoginFlow::Sso { providers: vec![] }], None);
        assert!(!forgot_offered(&sso_only));
        let oidc = info(vec![LoginFlow::Password], Some("https://auth.example.org"));
        assert!(!forgot_offered(&oidc));
    }

    #[test]
    fn forgot_sends_reset_email() {
        let mut state = at_forgot();
        let _ = state.update(Message::EmailChanged("  alice@example.org ".to_owned()));
        let _ = state.update(Message::Submit);
        match sent(&mut state) {
            Command::Session(SessionCmd::RequestPasswordReset {
                homeserver_url,
                email,
                ..
            }) => {
                assert_eq!(homeserver_url, "https://matrix.example.org");
                assert_eq!(email, "alice@example.org");
            }
            other => panic!("expected a reset request, got {other:?}"),
        }
        let request = state.pending.expect("a reset is waiting");
        state.on_event(&Event::Session(SessionEvt::PasswordResetEmailSent {
            request,
        }));
        assert_eq!(state.step, Step::Forgot(ForgotStage::EmailSent));
    }

    #[test]
    fn forgot_blank_email_sends_nothing() {
        let mut state = at_forgot();
        let _ = state.update(Message::EmailChanged("   ".to_owned()));
        let _ = state.update(Message::Submit);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn forgot_email_not_found_stays_on_email() {
        let mut state = at_forgot();
        let _ = state.update(Message::EmailChanged("nobody@example.org".to_owned()));
        let _ = state.update(Message::Submit);
        let request = state.pending.expect("a reset is waiting");
        state.on_event(&Event::Session(SessionEvt::PasswordResetRefused {
            request,
            reason: RegisterRefusal::EmailNotFound,
        }));
        assert_eq!(state.step, Step::Forgot(ForgotStage::Email));
        assert_eq!(state.refusal, Some(RegisterRefusal::EmailNotFound));
        assert_eq!(state.pending, None);
    }

    #[test]
    fn forgot_error_clears_busy_and_shows_error() {
        let mut state = at_forgot();
        let _ = state.update(Message::EmailChanged("alice@example.org".to_owned()));
        let _ = state.update(Message::Submit);
        let request = sent_request(&mut state);
        state.on_event(&Event::Error {
            area: Area::Session,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert_eq!(state.pending, None);
        assert_eq!(state.step, Step::Forgot(ForgotStage::Email));
        assert_eq!(state.error, Some(ErrorKind::Network));
        assert_eq!(state.email, "alice@example.org");
    }

    #[test]
    fn forgot_stale_answers_are_ignored() {
        let mut state = at_forgot();
        let _ = state.update(Message::EmailChanged("alice@example.org".to_owned()));
        let _ = state.update(Message::Submit);
        let request = sent_request(&mut state);
        let stale = RequestId::next();
        assert_ne!(stale, request);
        state.on_event(&Event::Session(SessionEvt::PasswordResetEmailSent {
            request: stale,
        }));
        assert_eq!(state.step, Step::Forgot(ForgotStage::Email));
        assert_eq!(state.pending, Some(request));

        let mut state = at_reset_sent();
        let request = state.pending.expect("a reset is waiting");
        let stale = RequestId::next();
        state.on_event(&Event::Session(SessionEvt::PasswordResetDone {
            request: stale,
        }));
        state.on_event(&Event::Session(SessionEvt::PasswordResetRefused {
            request: stale,
            reason: RegisterRefusal::WeakPassword,
        }));
        assert_eq!(state.step, Step::Forgot(ForgotStage::Reset));
        assert_eq!(state.pending, Some(request));
        assert_eq!(state.refusal, None);
        assert_eq!(state.password, "new-secret");
    }

    #[test]
    fn forgot_back_is_ignored_while_busy() {
        let mut state = at_forgot();
        let _ = state.update(Message::EmailChanged("alice@example.org".to_owned()));
        let _ = state.update(Message::Submit);
        let _ = state.take_outbox();
        let _ = state.update(Message::Back);
        assert!(state.take_outbox().is_empty());
        assert_eq!(state.step, Step::Forgot(ForgotStage::Email));
        assert!(state.pending.is_some());
    }

    #[test]
    fn forgot_reset_sends_reset_password() {
        let mut state = at_reset_form();
        assert_eq!(state.step, Step::Forgot(ForgotStage::Reset));
        let _ = state.update(Message::PasswordChanged(Password("new-secret".to_owned())));
        let _ = state.update(Message::ConfirmChanged(Password("new-secret".to_owned())));
        let _ = state.update(Message::LogoutDevicesChanged(true));
        let _ = state.update(Message::Submit);
        match sent(&mut state) {
            Command::Session(SessionCmd::ResetPassword {
                new_password,
                logout_devices,
                ..
            }) => {
                assert_eq!(new_password, Password("new-secret".to_owned()));
                assert!(logout_devices);
            }
            other => panic!("expected a password reset, got {other:?}"),
        }
    }

    #[test]
    fn forgot_reset_requires_matching_passwords() {
        let mut state = at_reset_form();
        let _ = state.update(Message::PasswordChanged(Password("new-secret".to_owned())));
        let _ = state.update(Message::ConfirmChanged(Password("other".to_owned())));
        let _ = state.update(Message::Submit);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn forgot_not_confirmed_shows_error() {
        let mut state = at_reset_sent();
        let request = state.pending.expect("a reset is waiting");
        state.on_event(&Event::Session(SessionEvt::PasswordResetRefused {
            request,
            reason: RegisterRefusal::NotConfirmed,
        }));
        assert_eq!(state.step, Step::Forgot(ForgotStage::Reset));
        assert_eq!(state.refusal, Some(RegisterRefusal::NotConfirmed));
        assert_eq!(state.pending, None);
    }

    #[test]
    fn forgot_weak_password_refusal_stays_on_reset() {
        let mut state = at_reset_sent();
        let request = state.pending.expect("a reset is waiting");
        state.on_event(&Event::Session(SessionEvt::PasswordResetRefused {
            request,
            reason: RegisterRefusal::WeakPassword,
        }));
        assert_eq!(state.step, Step::Forgot(ForgotStage::Reset));
        assert_eq!(state.refusal, Some(RegisterRefusal::WeakPassword));
        assert_eq!(state.pending, None);
    }

    #[test]
    fn forgot_done_returns_to_login() {
        let mut state = at_reset_sent();
        let request = state.pending.expect("a reset is waiting");
        state.on_event(&Event::Session(SessionEvt::PasswordResetDone { request }));
        assert_eq!(state.step, Step::Forgot(ForgotStage::Done));
        assert!(state.password.is_empty());

        let _ = state.update(Message::Back);
        assert_eq!(state.step, Step::Login);
        assert!(state.take_outbox().is_empty());
        assert!(state.take_outcome().is_none());
        assert!(state.info.is_some());
    }
}
