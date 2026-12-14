//! Gallery page of the auth screens (W6, task 6.1). The page keeps the screen state: its
//! messages are applied to it, and the commands the screen queues are answered by a fake
//! core, as the app would answer them. Fixtures are plain `lattice_core::api` data; no
//! network.

use iced::Element;
use lattice_core::api::session::{
    Password, QrLoginProgress, RegisterAuth, RegisterRefusal, RegisterStage,
};
use lattice_core::api::{Area, Command, ErrorKind, Event, RequestId, SessionCmd, SessionEvt};
use ui::screens::auth::{Message, State};

use crate::fixtures::screens::auth as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `restoring` (the saved session is being looked up), `login`,
/// `login_long`, `login_oidc`, `login_empty`, `login_sso`, `login_offline` (the server cannot
/// be reached), `login_error` (wrong credentials), `picker` (the server picker is open),
/// `picker_busy` (the server check is slow: the button says "Connecting…"), `connecting` (Continue
/// pressed on an OIDC server, the browser not open yet: "Connecting…" and Cancel),
/// `browser` (waiting for the browser), `browser_failed` (the URL to copy), the sign-in hint
/// `login_hint_empty` (nothing typed), `login_hint_username` (the username only) and
/// `login_hint_password` (the password only),
/// `soft_logout` and `soft_logout_error` (re-auth after a soft logout), `soft_logout_oidc` (the
/// same for an account that signs in through the browser: no password), `soft_logout_oidc_waiting`
/// (its Sign in pressed: waiting for the browser), `signed_out` (the server ended the session for
/// good: the sign-in form says so), the create-account
/// fixtures `register` (empty form), `register_mismatch`, `register_terms`,
/// `register_email_sent`, `register_captcha`, `register_token`, `register_user_in_use`, and the
/// password reset fixtures `forgot` (email form), `forgot_email_sent` and `forgot_done`, and the
/// failures `register_error` (the request fails), `register_busy` (the request is waiting) and
/// `forgot_error` (the server refuses a weak password), and the QR sign-in fixtures `qr_waiting`
/// (the code is being made), `qr_code` (the code to scan), `qr_check_code` (the other device
/// scanned it: the check code), `qr_approval` (the check code is sent: the confirmation code)
/// and `qr_unsupported` (the server refuses the QR sign-in), and `add_account` (the login form of
/// adding an account: the heading "Add an account" and Cancel).
pub fn page() -> Page {
    Page {
        name: "auth",
        fixtures: &[
            "restoring",
            "add_account",
            "login",
            "login_long",
            "login_oidc",
            "login_oidc_no_qr",
            "login_empty",
            "login_sso",
            "login_offline",
            "login_error",
            "login_hint_empty",
            "login_hint_username",
            "login_hint_password",
            "picker",
            "picker_busy",
            "connecting",
            "browser",
            "browser_failed",
            "soft_logout",
            "soft_logout_error",
            "soft_logout_oidc",
            "soft_logout_oidc_waiting",
            "signed_out",
            "register",
            "register_mismatch",
            "register_terms",
            "register_email_sent",
            "register_captcha",
            "register_token",
            "register_user_in_use",
            "forgot",
            "forgot_email_sent",
            "forgot_done",
            "register_error",
            "register_busy",
            "forgot_error",
            "qr_waiting",
            "qr_code",
            "qr_check_code",
            "qr_approval",
            "qr_unsupported",
        ],
        build,
    }
}

/// The messages that fill in the registration form, with the repeat `confirm`.
fn register_form(confirm: &str) -> Vec<Message> {
    vec![
        Message::OpenRegister,
        Message::UsernameChanged("alice".to_owned()),
        Message::PasswordChanged(Password("secret".to_owned())),
        Message::ConfirmChanged(Password(confirm.to_owned())),
    ]
}

/// The messages that open the reset form and send the reset link to [`GALLERY_EMAIL`].
fn forgot_sent() -> Vec<Message> {
    vec![
        Message::OpenForgot,
        Message::EmailChanged(GALLERY_EMAIL.to_owned()),
        Message::Submit,
    ]
}

/// The messages that send the reset link, then the new password `password` (repeated once).
fn forgot_reset(password: &str) -> Vec<Message> {
    let mut messages = forgot_sent();
    messages.extend([
        Message::Submit,
        Message::PasswordChanged(Password(password.to_owned())),
        Message::ConfirmChanged(Password(password.to_owned())),
        Message::Submit,
    ]);
    messages
}

/// The messages a fixture applies after the screen started, to reach its state.
fn steps(fixture: &str) -> Vec<Message> {
    match fixture {
        "login_hint_username" => vec![Message::UsernameChanged("alice".to_owned())],
        "login_hint_password" => vec![Message::PasswordChanged(Password("secret".to_owned()))],
        "login_error" => vec![
            Message::UsernameChanged("alice".to_owned()),
            Message::PasswordChanged(Password("wrong".to_owned())),
            Message::Submit,
        ],
        "soft_logout_error" => vec![
            Message::PasswordChanged(Password("wrong".to_owned())),
            Message::Submit,
        ],
        "soft_logout_oidc_waiting" => vec![Message::Submit],
        "picker" => vec![
            Message::OpenPicker,
            Message::PickerChanged(GALLERY_SERVER.to_owned()),
        ],
        "picker_busy" => vec![
            Message::OpenPicker,
            Message::PickerChanged(GALLERY_SERVER.to_owned()),
            Message::PickerSubmit,
        ],
        "connecting" => vec![Message::Oidc],
        "browser" | "browser_failed" => vec![Message::Sso(None)],
        "register" => vec![Message::OpenRegister],
        "register_mismatch" => register_form("other"),
        "register_terms"
        | "register_captcha"
        | "register_token"
        | "register_user_in_use"
        | "register_error"
        | "register_busy" => {
            let mut messages = register_form("secret");
            messages.push(Message::Submit);
            messages
        }
        "register_email_sent" => {
            let mut messages = register_form("secret");
            messages.extend([
                Message::Submit,
                Message::EmailChanged(GALLERY_EMAIL.to_owned()),
                Message::Submit,
            ]);
            messages
        }
        "forgot" => vec![Message::OpenForgot],
        "forgot_email_sent" => forgot_sent(),
        "forgot_done" | "forgot_error" => forgot_reset("new-secret"),
        "qr_waiting" | "qr_code" | "qr_check_code" | "qr_unsupported" => vec![Message::QrLogin],
        "qr_approval" => vec![
            Message::QrLogin,
            Message::CheckCodeChanged("42".to_owned()),
            Message::Submit,
        ],
        _ => Vec::new(),
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut page = AuthPage {
        state: State::default(),
        fixture: fixture.to_owned(),
        log: Vec::new(),
    };
    if fixture == "add_account" {
        page.state.start_add();
    } else {
        page.state.init();
    }
    page.pump();
    // The server ended the session while the app ran: the core answers no request.
    if fixture == "signed_out" {
        page.state
            .on_event(&Event::Session(SessionEvt::LoggedOut { request: None }));
        page.pump();
    }
    for message in steps(fixture) {
        let _ = page.state.update(message);
        page.pump();
    }
    // The setup is not a user action: its commands are not logged.
    page.log.clear();
    Box::new(page)
}

/// The answer of the fake core to `command` in `fixture`. `None` leaves the request pending.
fn answer(command: &Command, fixture: &str) -> Option<Event> {
    let event = match command {
        Command::Session(SessionCmd::RestoreSession { request }) => match fixture {
            "restoring" => return None,
            "soft_logout" | "soft_logout_error" => SessionEvt::SoftLogout {
                request: Some(*request),
                account: fixtures::account(),
                oidc: false,
            },
            "soft_logout_oidc" | "soft_logout_oidc_waiting" => SessionEvt::SoftLogout {
                request: Some(*request),
                account: fixtures::account(),
                oidc: true,
            },
            _ => SessionEvt::LoginRequired { request: *request },
        },
        Command::Session(SessionCmd::FetchServerInfo { request, server }) => {
            // The slow server: the check of the typed server never answers.
            if fixture == "picker_busy" && server.contains(GALLERY_SERVER) {
                return None;
            }
            if fixture == "login_offline" || server.contains(UNREACHABLE_SERVER) {
                return Some(failure(*request, fixtures::unreachable()));
            }
            SessionEvt::ServerInfo {
                request: *request,
                info: fixtures::info(fixture),
            }
        }
        Command::Session(
            SessionCmd::LoginPassword { request, .. } | SessionCmd::ReauthPassword { request, .. },
        ) => return Some(failure(*request, fixtures::wrong_credentials())),
        Command::Session(
            SessionCmd::LoginSso { request, .. }
            | SessionCmd::LoginOidc { request, .. }
            | SessionCmd::ReauthOidc { request },
        ) => {
            // The slow server: the browser is not ready yet.
            if fixture == "connecting" {
                return None;
            }
            if fixture == "browser_failed" {
                SessionEvt::LoginBrowserOpenFailed {
                    request: *request,
                    url: BROWSER_URL.to_owned(),
                }
            } else {
                SessionEvt::LoginWaitingForBrowser { request: *request }
            }
        }
        Command::Session(SessionCmd::CancelLogin { login }) => {
            SessionEvt::LoginCancelled { request: *login }
        }
        Command::Session(SessionCmd::Register { request, .. }) => match fixture {
            "register_busy" => return None,
            "register_error" => return Some(failure(*request, fixtures::unreachable())),
            "register_user_in_use" => SessionEvt::RegisterRefused {
                request: *request,
                reason: RegisterRefusal::UserInUse,
            },
            "register_email_sent" => SessionEvt::RegisterStage {
                request: *request,
                stage: RegisterStage::Email,
            },
            "register_captcha" => SessionEvt::RegisterStage {
                request: *request,
                stage: RegisterStage::Captcha {
                    fallback_url: CAPTCHA_URL.to_owned(),
                },
            },
            "register_token" => SessionEvt::RegisterStage {
                request: *request,
                stage: RegisterStage::Token,
            },
            _ => SessionEvt::RegisterStage {
                request: *request,
                stage: RegisterStage::Terms {
                    policies: fixtures::terms(),
                },
            },
        },
        Command::Session(SessionCmd::RegisterContinue {
            request,
            auth: RegisterAuth::Email { email },
        }) => SessionEvt::RegisterStage {
            request: *request,
            stage: RegisterStage::EmailSent {
                email: email.clone(),
            },
        },
        Command::Session(SessionCmd::RequestPasswordReset { request, .. }) => {
            SessionEvt::PasswordResetEmailSent { request: *request }
        }
        Command::Session(SessionCmd::ResetPassword { request, .. }) => match fixture {
            "forgot_error" => SessionEvt::PasswordResetRefused {
                request: *request,
                reason: RegisterRefusal::WeakPassword,
            },
            _ => SessionEvt::PasswordResetDone { request: *request },
        },
        _ => return None,
    };
    Some(Event::Session(event))
}

/// The events the fake core sends back for `command`. Most commands get one event (see
/// [`answer`]); the QR sign-in sends its steps in turn.
fn answers(command: &Command, fixture: &str) -> Vec<Event> {
    match command {
        Command::Session(SessionCmd::LoginQrGenerate { request, .. }) => {
            qr_generate(*request, fixture)
        }
        Command::Session(SessionCmd::QrLoginCheckCode { login, .. }) => {
            vec![qr_progress(
                *login,
                QrLoginProgress::WaitingForApproval {
                    user_code: fixtures::QR_USER_CODE.to_owned(),
                },
            )]
        }
        _ => answer(command, fixture).into_iter().collect(),
    }
}

/// The steps of the QR sign-in `request` in `fixture`, as the core sends them. The `qr_waiting`
/// fixture leaves the code pending.
fn qr_generate(request: RequestId, fixture: &str) -> Vec<Event> {
    let ready = QrLoginProgress::QrReady {
        data: fixtures::qr_payload(),
    };
    match fixture {
        "qr_waiting" => Vec::new(),
        "qr_unsupported" => vec![failure(request, fixtures::qr_unsupported())],
        "qr_check_code" | "qr_approval" => vec![
            qr_progress(request, ready),
            qr_progress(request, QrLoginProgress::QrScanned),
        ],
        _ => vec![qr_progress(request, ready)],
    }
}

fn qr_progress(request: RequestId, progress: QrLoginProgress) -> Event {
    Event::Session(SessionEvt::QrLoginProgress { request, progress })
}

fn failure(request: RequestId, kind: ErrorKind) -> Event {
    Event::Error {
        area: Area::Session,
        request: Some(request),
        kind,
    }
}

/// The server name typed in the picker of the `picker` fixture.
const GALLERY_SERVER: &str = "matrix.example.org";

/// A server name that the fake core answers with a network error (matched as a substring: the
/// picker starts from the current server, so the typed name is appended to it).
const UNREACHABLE_SERVER: &str = "fail.example.org";

/// The URL of the `browser_failed` fixture.
const BROWSER_URL: &str =
    "https://matrix.org/_matrix/client/v3/login/sso/redirect?redirectUrl=lattice";

/// The address typed in the registration and reset fixtures.
const GALLERY_EMAIL: &str = "alice@example.org";

/// The captcha page of the `register_captcha` fixture.
const CAPTCHA_URL: &str = "https://matrix.org/_matrix/static/captcha";

/// The page: the screen, its messages wrapped as [`PageMsg`], and the core it talks to.
struct AuthPage {
    state: State,
    /// The fixture the fake core answers for.
    fixture: String,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl AuthPage {
    /// Answers the queued commands until none is left, as the core would.
    fn pump(&mut self) {
        loop {
            let commands = self.state.take_outbox();
            if commands.is_empty() {
                break;
            }
            for command in commands {
                self.log.push(format!("cmd: {command:?}"));
                for event in answers(&command, &self.fixture) {
                    self.state.on_event(&event);
                }
            }
        }
    }
}

impl PageView for AuthPage {
    fn view(&self) -> Element<'_, PageMsg> {
        self.state.view().map(PageMsg::new)
    }

    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        let _ = self.state.update(message.clone());
        self.pump();
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness;
    use ui::theme::{Tokens, set_active};

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript(page.as_mut(), None).expect("dump")
    }

    /// Runs `script` on the `fixture` page.
    fn scripted(fixture: &str, script: &str) -> String {
        let mut page = build(fixture);
        harness::transcript(page.as_mut(), Some(script)).expect("script")
    }

    #[test]
    fn login_shows_the_default_server() {
        let out = dump("login");
        assert!(out.contains(fixtures::HOMESERVER), "{out}");
        assert!(out.contains("Continue with GitHub"), "{out}");
    }

    #[test]
    fn add_account_shows_the_add_heading_and_cancel() {
        let out = dump("add_account");
        for wanted in ["Add an account", "Cancel"] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
    }

    #[test]
    fn restoring_shows_the_loading_text() {
        let out = dump("restoring");
        assert!(out.contains("Loading…"), "{out}");
    }

    #[test]
    fn login_shows_the_password_form_and_the_sso_buttons() {
        let out = dump("login");
        for wanted in [
            "Username",
            "Password",
            "Sign in",
            "Continue with GitHub",
            "Continue with Google",
        ] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
    }

    #[test]
    fn long_server_shows_its_url_and_providers() {
        let out = dump("login_long");
        assert!(out.contains("long-example-organisation"), "{out}");
        assert!(out.contains("Identity provider number 5"), "{out}");
    }

    #[test]
    fn oidc_shows_one_continue_button() {
        let out = dump("login_oidc");
        assert!(out.contains("Continue"), "{out}");
        assert!(!out.contains("Username"), "{out}");
    }

    #[test]
    fn empty_server_says_it_offers_no_method() {
        let out = dump("login_empty");
        assert!(out.contains("The server offers no login method."), "{out}");
    }

    #[test]
    fn sso_without_providers_shows_the_default_sso_button() {
        let out = dump("login_sso");
        assert!(out.contains("Sign in with single sign-on"), "{out}");
    }

    #[test]
    fn offline_server_shows_the_network_error() {
        let out = dump("login_offline");
        assert!(out.contains("Can't reach the server."), "{out}");
    }

    #[test]
    fn continue_on_a_slow_server_shows_connecting_and_cancel() {
        let out = dump("connecting");
        for wanted in ["Connecting…", "Cancel"] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
        assert!(!out.contains("Go to your browser"), "{out}");
    }

    #[test]
    fn cancel_while_connecting_returns_to_the_form() {
        let out = scripted("connecting", "click \"Cancel\"\n");
        assert!(out.contains("msg: CancelBrowser"), "{out}");
        assert!(out.contains("CancelLogin"), "{out}");
        let after = out.rsplit("CancelLogin").next().unwrap_or_default();
        assert!(after.contains("Continue"), "{out}");
        assert!(!after.contains("Connecting…"), "{out}");
    }

    #[test]
    fn slow_server_check_shows_connecting_on_the_picker_button() {
        let out = dump("picker_busy");
        for wanted in ["Checking the server…", "Connecting…", "Cancel"] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
    }

    #[test]
    fn wrong_credentials_show_the_error() {
        let out = dump("login_error");
        assert!(out.contains("Incorrect username and/or password."), "{out}");
    }

    #[test]
    fn sign_in_hint_empty_asks_for_both() {
        let out = dump("login_hint_empty");
        assert!(
            out.contains("Enter a username and a password to sign in."),
            "{out}"
        );
    }

    #[test]
    fn sign_in_hint_username_only_asks_for_the_password() {
        let out = dump("login_hint_username");
        assert!(out.contains("Enter a password to sign in."), "{out}");
        assert!(!out.contains("Enter a username"), "{out}");
    }

    #[test]
    fn sign_in_hint_password_only_asks_for_the_username() {
        let out = dump("login_hint_password");
        assert!(out.contains("Enter a username to sign in."), "{out}");
        assert!(!out.contains("Enter a password to sign in."), "{out}");
    }

    #[test]
    fn picker_shows_the_server_field() {
        let out = dump("picker");
        assert!(out.contains("Choose a server"), "{out}");
        assert!(out.contains(GALLERY_SERVER), "{out}");
    }

    #[test]
    fn browser_shows_the_wait() {
        let out = dump("browser");
        assert!(out.contains("Go to your browser"), "{out}");
        assert!(out.contains("Cancel"), "{out}");
    }

    #[test]
    fn browser_failure_shows_the_link_and_copy() {
        let out = dump("browser_failed");
        assert!(out.contains("Couldn't open your browser"), "{out}");
        assert!(out.contains(BROWSER_URL), "{out}");
        assert!(out.contains("Copy link"), "{out}");
    }

    #[test]
    fn soft_logout_shows_the_account_and_the_password() {
        let out = dump("soft_logout");
        assert!(out.contains("You're signed out"), "{out}");
        assert!(out.contains("@alice:matrix.org"), "{out}");
        assert!(out.contains("Password"), "{out}");
    }

    #[test]
    fn soft_logout_oidc_offers_the_browser_without_a_password() {
        let out = dump("soft_logout_oidc");
        assert!(out.contains("You're signed out"), "{out}");
        assert!(out.contains("@alice:matrix.org"), "{out}");
        assert!(
            out.contains("Sign in and regain access to your account."),
            "{out}"
        );
        assert!(out.contains("Sign in"), "{out}");
        assert!(!out.contains("Password"), "{out}");
    }

    #[test]
    fn soft_logout_oidc_sign_in_waits_for_the_browser() {
        let out = dump("soft_logout_oidc_waiting");
        assert!(out.contains("Go to your browser"), "{out}");
        assert!(out.contains("Cancel"), "{out}");
    }

    #[test]
    fn soft_logout_oidc_cancel_returns_to_the_sign_in_page() {
        let out = scripted("soft_logout_oidc_waiting", "click \"Cancel\"\n");
        assert!(out.contains("CancelLogin"), "{out}");
        let after = out.rsplit("CancelLogin").next().unwrap_or_default();
        assert!(after.contains("You're signed out"), "{out}");
        assert!(!after.contains("Go to your browser"), "{out}");
    }

    #[test]
    fn signed_out_says_the_server_ended_the_session() {
        let out = dump("signed_out");
        assert!(
            out.contains("You've been signed out. Sign in again to continue."),
            "{out}"
        );
        // The sign-in form is under the notice.
        assert!(out.contains("Homeserver"), "{out}");
        assert!(
            !dump("login").contains("You've been signed out"),
            "the notice shows on a plain sign-in form"
        );
    }

    #[test]
    fn soft_logout_wrong_password_shows_the_password_error() {
        let out = dump("soft_logout_error");
        assert!(out.contains("Incorrect password."), "{out}");
    }

    #[test]
    fn register_shows_the_form_and_the_back_link() {
        let out = dump("register");
        for wanted in ["Confirm password", "Create account", "Go back"] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
    }

    #[test]
    fn register_mismatch_shows_the_password_error() {
        let out = dump("register_mismatch");
        assert!(out.contains("Passwords don't match"), "{out}");
    }

    #[test]
    fn register_terms_shows_the_policies_to_accept() {
        let out = dump("register_terms");
        for wanted in ["Terms of service", "Privacy policy", "Accept"] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
    }

    #[test]
    fn register_email_sent_shows_the_address() {
        let out = dump("register_email_sent");
        assert!(out.contains("Check your email to continue"), "{out}");
        assert!(out.contains(GALLERY_EMAIL), "{out}");
        assert!(out.contains("I've verified my email"), "{out}");
    }

    #[test]
    fn register_captcha_shows_the_captcha_step() {
        let out = dump("register_captcha");
        assert!(out.contains("Complete the captcha"), "{out}");
        assert!(out.contains("Start authentication"), "{out}");
    }

    #[test]
    fn register_token_shows_the_token_field() {
        let out = dump("register_token");
        assert!(out.contains("Registration token"), "{out}");
    }

    #[test]
    fn register_user_in_use_returns_to_the_form_with_the_reason() {
        let out = dump("register_user_in_use");
        assert!(out.contains("Someone already has that username."), "{out}");
        assert!(out.contains("Confirm password"), "{out}");
    }

    #[test]
    fn register_error_shows_the_network_error() {
        let out = dump("register_error");
        assert!(out.contains("Can't reach the server."), "{out}");
        assert!(out.contains("Create account"), "{out}");
    }

    #[test]
    fn register_busy_shows_the_wait() {
        let out = dump("register_busy");
        assert!(out.contains("Working…"), "{out}");
    }

    #[test]
    fn forgot_shows_the_email_form() {
        let out = dump("forgot");
        assert!(out.contains("Reset your password"), "{out}");
        assert!(out.contains("Send email"), "{out}");
    }

    #[test]
    fn forgot_email_sent_shows_the_reset_link_mail() {
        let out = dump("forgot_email_sent");
        assert!(
            out.contains(&format!("We sent a reset link to {GALLERY_EMAIL}.")),
            "{out}"
        );
        assert!(out.contains("I've verified my email"), "{out}");
    }

    #[test]
    fn forgot_done_shows_the_return_to_login() {
        let out = dump("forgot_done");
        assert!(out.contains("Your password has been reset."), "{out}");
        assert!(out.contains("Return to login screen"), "{out}");
    }

    #[test]
    fn forgot_error_shows_the_weak_password_refusal() {
        let out = dump("forgot_error");
        assert!(
            out.contains("This password is too weak for this server."),
            "{out}"
        );
        assert!(out.contains("Confirm password"), "{out}");
    }

    #[test]
    fn oidc_login_offers_the_qr_sign_in() {
        let out = dump("login_oidc");
        assert!(out.contains("Sign in with QR code"), "{out}");
    }

    #[test]
    fn password_login_has_no_qr_sign_in() {
        let out = dump("login");
        assert!(!out.contains("Sign in with QR code"), "{out}");
    }

    #[test]
    fn oidc_without_the_device_grant_hides_the_qr_sign_in() {
        let out = dump("login_oidc_no_qr");
        assert!(out.contains("Continue"), "{out}");
        assert!(!out.contains("Sign in with QR code"), "{out}");
    }

    #[test]
    fn qr_waiting_shows_the_starting_step_and_cancel() {
        let out = dump("qr_waiting");
        assert!(out.contains("Starting…"), "{out}");
        assert!(out.contains("Cancel"), "{out}");
    }

    #[test]
    fn qr_code_shows_the_code_and_its_instructions() {
        let out = dump("qr_code");
        assert!(
            out.contains("Scan the QR code with another device"),
            "{out}"
        );
        assert!(out.contains("Follow the remaining instructions"), "{out}");
        assert!(out.contains("Cancel"), "{out}");
    }

    #[test]
    fn qr_check_code_shows_the_check_code_field() {
        let out = dump("qr_check_code");
        assert!(
            out.contains("Enter the number shown on your other device"),
            "{out}"
        );
        assert!(out.contains("2-digit code"), "{out}");
    }

    #[test]
    fn qr_approval_shows_the_confirmation_code() {
        let out = dump("qr_approval");
        assert!(out.contains("Your confirmation code"), "{out}");
        assert!(out.contains(fixtures::QR_USER_CODE), "{out}");
        assert!(out.contains("Waiting for your other device"), "{out}");
    }

    #[test]
    fn qr_unsupported_returns_to_login_with_the_refusal() {
        let out = dump("qr_unsupported");
        assert!(
            out.contains("This homeserver does not support QR code sign-in"),
            "{out}"
        );
        assert!(out.contains("Continue"), "{out}");
    }

    #[test]
    fn script_qr_button_starts_the_sign_in() {
        let out = scripted("login_oidc", "click \"Sign in with QR code\"\n");
        assert!(out.contains("msg: QrLogin"), "{out}");
        assert!(
            out.contains("Scan the QR code with another device"),
            "{out}"
        );
    }

    #[test]
    fn dark_theme_changes_register_shot_pixels() {
        let _serial = harness::serial();
        let page = build("register_terms");
        set_active(Tokens::light());
        let light = harness::pixels(page.as_ref());
        set_active(Tokens::dark());
        let dark = harness::pixels(page.as_ref());
        set_active(Tokens::default());
        let (light, dark) = (light.expect("light shot"), dark.expect("dark shot"));
        assert_eq!((light.0, light.1), (dark.0, dark.1));
        assert_ne!(&light.2[..4], &dark.2[..4]);
    }

    #[test]
    fn script_edit_opens_the_picker() {
        let out = scripted("login", "click \"Edit\"\n");
        assert!(out.contains("msg: OpenPicker"), "{out}");
        assert!(out.contains("Choose a server"), "{out}");
    }

    #[test]
    fn script_unreachable_picker_server_shows_network_error() {
        let out = scripted(
            "login",
            "click \"Edit\"\nclick \"text_input\"\ntype \"fail.example.org\"\nclick \"Continue\"\n",
        );
        assert!(out.contains("Can't reach the server."), "{out}");
        assert!(out.contains("Choose a server"), "{out}");
    }

    #[test]
    fn dark_theme_changes_shot_pixels() {
        let _serial = harness::serial();
        let page = build("login");
        set_active(Tokens::light());
        let light = harness::pixels(page.as_ref());
        set_active(Tokens::dark());
        let dark = harness::pixels(page.as_ref());
        set_active(Tokens::default());
        let (light, dark) = (light.expect("light shot"), dark.expect("dark shot"));
        assert_eq!((light.0, light.1), (dark.0, dark.1));
        // The top-left pixel is the screen canvas, painted from the active tokens.
        assert_ne!(&light.2[..4], &dark.2[..4]);
    }
}
