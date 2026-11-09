//! Password registration (W11, F31b): the form, the server's user-interactive stages, and the
//! answers that keep or end the registration. The views are in [`super::view`].

use lattice_core::api::session::{
    Password, RegisterAuth, RegisterRefusal, RegisterStage, Registration, ServerInfo,
};
use lattice_core::api::{Command, RequestId, SessionCmd};

use super::{State, Step};

/// Whether the login form offers Create account: the server takes a password, or it signs up
/// in its OIDC provider's page.
pub(super) fn sign_up_offered(info: &ServerInfo) -> bool {
    info.registration() != Registration::Disabled
}

/// Whether a refusal ends the registration: the form is filled in again, from the start.
/// Other refusals keep the stage on screen, so the user can retry it.
fn ends_registration(reason: &RegisterRefusal) -> bool {
    matches!(
        reason,
        RegisterRefusal::UserInUse
            | RegisterRefusal::InvalidUsername
            | RegisterRefusal::WeakPassword
            | RegisterRefusal::Exclusive
    )
}

impl State {
    /// Opens the registration form from the login form. The login form's typed values are not
    /// carried over.
    pub(super) fn open_register(&mut self) {
        if self.pending.is_some() || self.step != Step::Login || self.picker.is_some() {
            return;
        }
        match &self.info {
            Some(info) if sign_up_offered(info) => {}
            _ => return,
        }
        self.step = Step::Register;
        self.email.clear();
        self.password.clear();
        self.confirm.clear();
        self.token.clear();
        self.refusal = None;
        self.error = None;
    }

    /// Queues the registration of the form: the trimmed username and the password. Nothing
    /// happens for a blank username or password, or when the repeat does not match.
    pub(super) fn register_submit(&mut self) {
        let Some(homeserver_url) = self.server() else {
            return;
        };
        let username = self.username.trim().to_owned();
        if username.is_empty() || self.password.trim().is_empty() || !self.passwords_match() {
            return;
        }
        let request = RequestId::next();
        self.start(
            SessionCmd::Register {
                request,
                homeserver_url,
                username,
                password: Password(self.password.clone()),
            },
            request,
        );
    }

    /// Answers the stage on screen with what the user did there. Nothing is sent when the stage
    /// needs input that is blank, or when it has no answer (the unsupported stage).
    pub(super) fn stage_submit(&mut self, stage: &RegisterStage) {
        let auth = match stage {
            RegisterStage::Terms { .. } => RegisterAuth::AcceptTerms,
            RegisterStage::Email => match self.typed_email() {
                Some(email) => RegisterAuth::Email { email },
                None => return,
            },
            RegisterStage::EmailSent { .. } => RegisterAuth::EmailConfirmed,
            RegisterStage::Token => {
                let token = self.token.trim();
                if token.is_empty() {
                    return;
                }
                RegisterAuth::Token {
                    token: token.to_owned(),
                }
            }
            RegisterStage::Captcha { .. } => RegisterAuth::CaptchaDone,
            RegisterStage::Unsupported => return,
        };
        self.send_register_answer(auth);
    }

    /// Asks the server to send the verification link again, to the address of the stage.
    pub(super) fn resend_email(&mut self) {
        let Step::RegisterStage(RegisterStage::EmailSent { email }) = self.step.clone() else {
            return;
        };
        self.send_register_answer(RegisterAuth::Email { email });
    }

    /// Cancels the registration in progress and returns to the login form. The login form
    /// keeps the server it showed: it is not asked again.
    pub(super) fn cancel_register(&mut self) {
        self.outbox
            .push(Command::Session(SessionCmd::RegisterCancel));
        self.back_to_login();
    }

    /// The email address typed on the form, trimmed; `None` when it is blank.
    fn typed_email(&self) -> Option<String> {
        let email = self.email.trim();
        (!email.is_empty()).then(|| email.to_owned())
    }

    /// Queues the answer to the stage on screen.
    fn send_register_answer(&mut self, auth: RegisterAuth) {
        if self.pending.is_some() {
            return;
        }
        let request = RequestId::next();
        self.start(SessionCmd::RegisterContinue { request, auth }, request);
    }

    /// The server asks for `stage`: the stage is on screen, and no request is waiting.
    pub(super) fn register_stage(&mut self, stage: RegisterStage) {
        self.pending = None;
        self.refusal = None;
        self.step = Step::RegisterStage(stage);
    }

    /// The server refused the registration. A refusal that ends it brings the form back with the
    /// reason; any other refusal keeps the stage on screen with the reason.
    pub(super) fn register_refused(&mut self, reason: RegisterRefusal) {
        self.pending = None;
        if ends_registration(&reason) {
            self.step = Step::Register;
        }
        self.refusal = Some(reason);
    }
}

#[cfg(test)]
mod tests {
    use lattice_core::api::session::{LoginFlow, TermsPolicy};
    use lattice_core::api::{Area, ErrorKind, Event, SessionEvt};

    use super::super::tests::{account, at_login, info, password_and_sso, sent, submitted};
    use super::super::{Message, Outcome};
    use super::*;

    fn at_register() -> State {
        let mut state = at_login(password_and_sso());
        let _ = state.update(Message::OpenRegister);
        state
    }

    /// The registration form, filled in and matching.
    fn filled_register() -> State {
        let mut state = at_register();
        let _ = state.update(Message::UsernameChanged("alice".to_owned()));
        let _ = state.update(Message::PasswordChanged(Password("secret".to_owned())));
        let _ = state.update(Message::ConfirmChanged(Password("secret".to_owned())));
        state
    }

    /// The registration sent, with the stage `stage` answered by the server.
    fn at_stage(stage: RegisterStage) -> State {
        let mut state = filled_register();
        let request = submitted(&mut state);
        state.on_event(&Event::Session(SessionEvt::RegisterStage {
            request,
            stage,
        }));
        state
    }

    fn continued(state: &mut State) -> RegisterAuth {
        match sent(state) {
            Command::Session(SessionCmd::RegisterContinue { auth, .. }) => auth,
            other => panic!("expected a stage answer, got {other:?}"),
        }
    }

    #[test]
    fn create_account_link_only_when_registration_possible() {
        assert!(sign_up_offered(&password_and_sso()));
        let oidc = info(Vec::new(), Some("https://auth.example.org"));
        assert!(sign_up_offered(&oidc));
        let sso_only = info(vec![LoginFlow::Sso { providers: vec![] }], None);
        assert!(!sign_up_offered(&sso_only));
        assert!(!sign_up_offered(&info(Vec::new(), None)));
    }

    #[test]
    fn register_requires_matching_passwords() {
        let mut state = at_register();
        let _ = state.update(Message::UsernameChanged("alice".to_owned()));
        let _ = state.update(Message::PasswordChanged(Password("secret".to_owned())));
        let _ = state.update(Message::ConfirmChanged(Password("other".to_owned())));
        let _ = state.update(Message::Submit);
        assert!(state.take_outbox().is_empty());

        let _ = state.update(Message::ConfirmChanged(Password("secret".to_owned())));
        let _ = state.update(Message::Submit);
        assert!(matches!(
            sent(&mut state),
            Command::Session(SessionCmd::Register { .. })
        ));
    }

    #[test]
    fn register_sends_register() {
        let mut state = filled_register();
        let _ = state.update(Message::UsernameChanged("  alice ".to_owned()));
        let _ = state.update(Message::Submit);
        match sent(&mut state) {
            Command::Session(SessionCmd::Register {
                homeserver_url,
                username,
                password,
                ..
            }) => {
                assert_eq!(homeserver_url, "https://matrix.example.org");
                assert_eq!(username, "alice");
                assert_eq!(password, Password("secret".to_owned()));
            }
            other => panic!("expected a registration, got {other:?}"),
        }
        assert_eq!(state.step, Step::Register);
    }

    #[test]
    fn terms_stage_accept_sends_accept_terms() {
        let terms = RegisterStage::Terms {
            policies: vec![TermsPolicy {
                name: "Privacy".to_owned(),
                url: "https://example.org/privacy".to_owned(),
            }],
        };
        let mut state = at_stage(terms.clone());
        assert_eq!(state.step, Step::RegisterStage(terms));
        let _ = state.update(Message::Submit);
        assert_eq!(continued(&mut state), RegisterAuth::AcceptTerms);
    }

    #[test]
    fn email_stage_sends_email_then_confirmed() {
        let mut state = at_stage(RegisterStage::Email);
        let _ = state.update(Message::EmailChanged("alice@example.org".to_owned()));
        let _ = state.update(Message::Submit);
        assert_eq!(
            continued(&mut state),
            RegisterAuth::Email {
                email: "alice@example.org".to_owned()
            }
        );

        let request = state.pending.expect("an answer is waiting");
        state.on_event(&Event::Session(SessionEvt::RegisterStage {
            request,
            stage: RegisterStage::EmailSent {
                email: "alice@example.org".to_owned(),
            },
        }));
        let _ = state.update(Message::Submit);
        assert_eq!(continued(&mut state), RegisterAuth::EmailConfirmed);
    }

    #[test]
    fn email_stage_blank_sends_nothing() {
        let mut state = at_stage(RegisterStage::Email);
        let _ = state.update(Message::EmailChanged("   ".to_owned()));
        let _ = state.update(Message::Submit);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn captcha_opens_fallback_url() {
        let url = "https://matrix.example.org/_matrix/static/captcha".to_owned();
        let mut state = at_stage(RegisterStage::Captcha {
            fallback_url: url.clone(),
        });
        let _ = state.update(Message::OpenLink(url.clone()));
        match sent(&mut state) {
            Command::Session(SessionCmd::OpenUrl { url: opened }) => assert_eq!(opened, url),
            other => panic!("expected an open, got {other:?}"),
        }
        let _ = state.update(Message::Submit);
        assert_eq!(continued(&mut state), RegisterAuth::CaptchaDone);
    }

    #[test]
    fn token_stage_sends_token() {
        let mut state = at_stage(RegisterStage::Token);
        let _ = state.update(Message::TokenChanged("  abc123 ".to_owned()));
        let _ = state.update(Message::Submit);
        assert_eq!(
            continued(&mut state),
            RegisterAuth::Token {
                token: "abc123".to_owned()
            }
        );
    }

    #[test]
    fn user_in_use_returns_to_form_with_error() {
        let mut state = filled_register();
        let request = submitted(&mut state);
        state.on_event(&Event::Session(SessionEvt::RegisterRefused {
            request,
            reason: RegisterRefusal::UserInUse,
        }));
        assert_eq!(state.step, Step::Register);
        assert_eq!(state.refusal, Some(RegisterRefusal::UserInUse));
        assert_eq!(state.pending, None);
        assert_eq!(state.username, "alice");
    }

    #[test]
    fn refused_stage_keeps_the_stage() {
        let mut state = at_stage(RegisterStage::Email);
        let _ = state.update(Message::EmailChanged("alice@example.org".to_owned()));
        let _ = state.update(Message::Submit);
        let request = state.pending.expect("an answer is waiting");
        state.on_event(&Event::Session(SessionEvt::RegisterRefused {
            request,
            reason: RegisterRefusal::EmailInUse,
        }));
        assert_eq!(state.step, Step::RegisterStage(RegisterStage::Email));
        assert_eq!(state.refusal, Some(RegisterRefusal::EmailInUse));
    }

    #[test]
    fn disabled_refusal_keeps_the_stage() {
        let mut state = at_stage(RegisterStage::Token);
        let _ = state.update(Message::TokenChanged("abc123".to_owned()));
        let _ = state.update(Message::Submit);
        let request = state.pending.expect("an answer is waiting");
        state.on_event(&Event::Session(SessionEvt::RegisterRefused {
            request,
            reason: RegisterRefusal::Disabled,
        }));
        assert_eq!(state.step, Step::RegisterStage(RegisterStage::Token));
        assert_eq!(state.refusal, Some(RegisterRefusal::Disabled));
        assert_eq!(state.pending, None);
    }

    #[test]
    fn register_error_clears_busy_and_shows_error() {
        let mut state = filled_register();
        let request = submitted(&mut state);
        state.on_event(&Event::Error {
            area: Area::Session,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert_eq!(state.pending, None);
        assert_eq!(state.step, Step::Register);
        assert_eq!(state.error, Some(ErrorKind::Network));
        assert_eq!(state.username, "alice");
        assert!(state.password.is_empty());
    }

    #[test]
    fn stage_error_clears_busy_and_keeps_the_stage() {
        let mut state = at_stage(RegisterStage::Token);
        let _ = state.update(Message::TokenChanged("abc123".to_owned()));
        let _ = state.update(Message::Submit);
        let request = state.pending.expect("an answer is waiting");
        state.on_event(&Event::Error {
            area: Area::Session,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert_eq!(state.pending, None);
        assert_eq!(state.step, Step::RegisterStage(RegisterStage::Token));
        assert_eq!(state.error, Some(ErrorKind::Network));
        assert_eq!(state.token, "abc123");
    }

    #[test]
    fn stale_register_stage_is_ignored() {
        let mut state = filled_register();
        let request = submitted(&mut state);
        let stale = RequestId::next();
        assert_ne!(stale, request);
        state.on_event(&Event::Session(SessionEvt::RegisterStage {
            request: stale,
            stage: RegisterStage::Token,
        }));
        assert_eq!(state.step, Step::Register);
        assert_eq!(state.pending, Some(request));
    }

    #[test]
    fn back_is_ignored_while_busy() {
        let mut state = filled_register();
        let _ = submitted(&mut state);
        let _ = state.update(Message::Back);
        assert!(state.take_outbox().is_empty());
        assert_eq!(state.step, Step::Register);
        assert!(state.pending.is_some());

        let mut state = at_stage(RegisterStage::Token);
        let _ = state.update(Message::TokenChanged("abc123".to_owned()));
        let _ = state.update(Message::Submit);
        let _ = state.take_outbox();
        let _ = state.update(Message::Back);
        assert!(state.take_outbox().is_empty());
        assert_eq!(state.step, Step::RegisterStage(RegisterStage::Token));
        assert!(state.pending.is_some());
    }

    #[test]
    fn back_cancels_registration() {
        let mut state = at_stage(RegisterStage::Token);
        let _ = state.update(Message::Back);
        let commands = state.take_outbox();
        assert_eq!(
            commands,
            vec![Command::Session(SessionCmd::RegisterCancel)],
            "back sends only the cancel, no new server check"
        );
        assert_eq!(state.step, Step::Login);
        assert!(state.info.is_some());
        assert!(state.password.is_empty());
    }

    #[test]
    fn open_register_clears_email() {
        let mut state = at_login(password_and_sso());
        let _ = state.update(Message::EmailChanged("alice@example.org".to_owned()));
        let _ = state.update(Message::OpenRegister);
        assert!(state.email.is_empty());
    }

    #[test]
    fn register_logged_in_signs_in() {
        let mut state = filled_register();
        let request = submitted(&mut state);
        state.on_event(&Event::Session(SessionEvt::LoggedIn {
            request,
            account: account(),
        }));
        assert_eq!(state.take_outcome(), Some(Outcome::SignedIn(account())));
        assert!(state.password.is_empty());
        assert!(state.confirm.is_empty());
    }

    #[test]
    fn register_logged_in_clears_email() {
        let mut state = filled_register();
        let _ = state.update(Message::EmailChanged("alice@example.org".to_owned()));
        let request = submitted(&mut state);
        state.on_event(&Event::Session(SessionEvt::LoggedIn {
            request,
            account: account(),
        }));
        assert!(state.email.is_empty());
    }
}
