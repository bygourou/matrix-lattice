//! Auth screens (6.1): restore at start, login with a password or in the browser, the server
//! picker, the browser wait, and the re-auth page after a soft logout (W6).
//!
//! The screen never talks to the core. `update` queues [`Command`]s, the app sends what
//! [`State::take_outbox`] returns, and the core's answers come back to [`State::on_event`].
//! When the session is up, [`State::take_outcome`] says who signed in.

mod forgot;
mod qr;
mod register;
mod view;

use std::fmt;

use iced::widget::qr_code;
use iced::{Element, Task};
use lattice_core::api::session::{
    Account, LoginFlow, Password, RegisterRefusal, RegisterStage, ServerInfo, SsoProvider,
};
use lattice_core::api::{Command, ErrorKind, Event, RequestId, SessionCmd, SessionEvt};

use forgot::ForgotStage;
use qr::QrStage;

/// The server the login form asks about before the user picks another one.
pub const DEFAULT_SERVER: &str = "matrix.org";

/// Screen state.
#[derive(Default)]
pub struct State {
    /// What the screen shows.
    step: Step,
    /// The request the screen waits for: restore, server info, login, browser login or
    /// re-auth. Answers to other requests are ignored.
    pending: Option<RequestId>,
    /// What the homeserver supports, once it answered.
    info: Option<ServerInfo>,
    /// The server picker, while it is open.
    picker: Option<Picker>,
    /// The username typed on the login form.
    username: String,
    /// The password typed on the login, registration, reset or re-auth form. Never printed (see
    /// `Debug`).
    password: String,
    /// The password typed again on the registration or reset form. Never printed.
    confirm: String,
    /// The email address typed on the registration or reset form.
    email: String,
    /// The registration token typed at the token stage. Never printed.
    token: String,
    /// The QR code of a QR sign-in, once the core sent it.
    qr: Option<qr_code::Data>,
    /// The check code typed in a QR sign-in: two digits at most.
    check_code: String,
    /// Whether the password reset also signs the other devices out.
    logout_devices: bool,
    /// Why the last registration or reset was refused, shown on its form.
    refusal: Option<RegisterRefusal>,
    /// Why the last attempt failed.
    error: Option<ErrorKind>,
    /// The account of the soft-logout page and whether it signs in through the browser, kept while
    /// a browser re-auth runs: cancelling or failing it comes back to that page, not to the login
    /// form.
    soft: Option<(Account, bool)>,
    /// The server ended the session for good: the login form says so, until the user acts.
    signed_out: bool,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
    /// Set once the session is up.
    outcome: Option<Outcome>,
    /// Whether the screen adds an account (see [`State::start_add`]): its heading says so, and Cancel
    /// hands the add back to the app.
    adding: bool,
}

/// What the screen shows. Its `Debug` hides the values the user typed (see the `Debug` impl).
#[derive(Default, Clone, PartialEq, Eq)]
enum Step {
    /// Asking the core for the saved session.
    #[default]
    Restoring,
    /// The login form, or the server picker over it.
    Login,
    /// A browser login started, the browser not opened yet: the server is being reached (it can
    /// take long on a slow one). Shows "Connecting…" and Cancel.
    Connecting,
    /// A browser login: waiting for the user, or the browser did not open and `url` is shown.
    Browser { url: Option<String> },
    /// The session was soft-logged-out: the password (or, with `oidc`, the browser) signs the same
    /// device in again.
    SoftLogout { account: Account, oidc: bool },
    /// The password registration form.
    Register,
    /// A registration stage the server asks for.
    RegisterStage(RegisterStage),
    /// The password reset, at the given step.
    Forgot(ForgotStage),
    /// The QR sign-in, at the given step.
    Qr(QrStage),
}

/// The server picker: a server name typed by the user and the check of it, if running.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Picker {
    /// The server name or URL typed by the user.
    server: String,
    /// The check of `server` in flight.
    request: Option<RequestId>,
    /// Why the last check failed.
    error: Option<ErrorKind>,
    /// Whether `server` is refused before any check: it does not look like a server address.
    invalid: bool,
}

/// The longest server name or URL the picker takes.
const MAX_SERVER_CHARS: usize = 255;

/// Whether `server` (trimmed) looks like a server address: an optional `http://` or `https://`, a
/// host of letters, digits, dots and hyphens (or a bracketed IPv6 address), an optional port and an
/// optional path. Nothing else (no spaces, no credentials, no query) and at most
/// [`MAX_SERVER_CHARS`] characters.
pub fn valid_server_address(server: &str) -> bool {
    if server.chars().count() > MAX_SERVER_CHARS || server.chars().any(char::is_whitespace) {
        return false;
    }
    let rest = server
        .strip_prefix("https://")
        .or_else(|| server.strip_prefix("http://"))
        .unwrap_or(server);
    let authority = rest.split('/').next().unwrap_or("");
    let port = match authority.strip_prefix('[') {
        // A bracketed IPv6 address, then an optional port.
        Some(inner) => {
            let Some((address, after)) = inner.split_once(']') else {
                return false;
            };
            let address_ok = !address.is_empty()
                && address
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.');
            if !address_ok {
                return false;
            }
            match after {
                "" => None,
                _ => match after.strip_prefix(':') {
                    Some(port) => Some(port),
                    None => return false,
                },
            }
        }
        None => {
            let (host, port) = match authority.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (authority, None),
            };
            let host_ok = !host.is_empty()
                && !host.starts_with(['.', '-'])
                && !host.ends_with(['.', '-'])
                && host
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.');
            if !host_ok {
                return false;
            }
            port
        }
    };
    port.is_none_or(|port| {
        !port.is_empty() && port.len() <= 5 && port.chars().all(|c| c.is_ascii_digit())
    })
}

/// The result of the auth flow, for the app to act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The session is up; the app shows the shell.
    SignedIn(Account),
    /// The session ended (logged out or soft-logged-out): the app shows the auth screen.
    ShowAuth,
    /// The user cancelled adding an account: the app goes back to the account it showed.
    CancelAdd,
}

/// A way to sign in that a homeserver offers, as the login form shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Method {
    /// Username and password.
    Password,
    /// Browser login with one identity provider, or with the server's default one (`None`).
    Sso(Option<SsoProvider>),
    /// Browser login with the homeserver's OIDC provider; it replaces every other method.
    Oidc,
}

/// Screen messages. Their `Debug` hides the typed values (see the `Debug` impl).
#[derive(Clone)]
pub enum Message {
    /// The user typed in the username field.
    UsernameChanged(String),
    /// The user typed in the password field.
    PasswordChanged(Password),
    /// The user pressed Sign in (or Enter in a field).
    Submit,
    /// The user chose an SSO provider, or the server's default SSO (`None`).
    Sso(Option<String>),
    /// The user pressed Continue for OIDC.
    Oidc,
    /// The user pressed Create account on an OIDC server: the browser opens the provider's
    /// account-creation page.
    OidcSignUp,
    /// The user pressed Sign in with QR code on an OIDC server.
    QrLogin,
    /// The user pressed Cancel while waiting for the browser or in a QR sign-in.
    CancelBrowser,
    /// The user pressed Cancel on the login form of an add: the add is cancelled.
    CancelAdd,
    /// The user typed in the check code of a QR sign-in.
    CheckCodeChanged(String),
    /// The user copied the URL the browser did not open.
    CopyUrl,
    /// The user pressed Edit next to the homeserver.
    OpenPicker,
    /// The user typed in the server picker.
    PickerChanged(String),
    /// The user pressed Continue in the server picker.
    PickerSubmit,
    /// The user closed the server picker.
    PickerCancel,
    /// The user pressed Create account on the login form.
    OpenRegister,
    /// The user pressed Forgotten your password? on the login form.
    OpenForgot,
    /// The user pressed Cancel or Go back on a registration or reset page, or the last button
    /// of a finished reset.
    Back,
    /// The user typed in the confirm field of the registration or reset form.
    ConfirmChanged(Password),
    /// The user typed in the email field of the registration or reset form.
    EmailChanged(String),
    /// The user typed the registration token.
    TokenChanged(String),
    /// The user ticked or unticked "sign out of all other sessions" on the reset form.
    LogoutDevicesChanged(bool),
    /// The user pressed Resend it at the email stage of a registration.
    ResendEmail,
    /// The user opened a link of a registration stage (a policy, the captcha page).
    OpenLink(String),
}

impl State {
    /// Starts the flow: asks the core to restore the saved session. Does nothing once started.
    pub fn init(&mut self) {
        if self.pending.is_some() || self.step != Step::Restoring {
            return;
        }
        let request = RequestId::next();
        self.start(SessionCmd::RestoreSession { request }, request);
    }

    /// Asks the core to restore its session again: the app switches to another account, or starts
    /// adding one (a fresh core answers `LoginRequired`, which shows the login form). The answer
    /// goes through the same path as at start-up.
    pub fn restore(&mut self) {
        self.cancel_running_login();
        self.soft = None;
        self.signed_out = false;
        self.step = Step::Restoring;
        self.picker = None;
        self.info = None;
        self.password.clear();
        self.qr_reset();
        self.adding = false;
        let request = RequestId::next();
        self.start(SessionCmd::RestoreSession { request }, request);
    }

    /// Starts adding an account: the app asked a fresh core, which answers `LoginRequired`, so the
    /// login form shows, with the heading "Add an account" and a Cancel button.
    pub fn start_add(&mut self) {
        self.restore();
        self.adding = true;
    }

    /// The Cancel button of an add: stops a running login, and hands the add back to the app.
    fn cancel_add(&mut self) {
        self.cancel_running_login();
        self.outcome = Some(Outcome::CancelAdd);
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::UsernameChanged(username) => self.username = username,
            Message::PasswordChanged(password) => self.password = password.0,
            Message::Submit => self.submit(),
            Message::Sso(provider_id) => {
                if let Some(homeserver_url) = self.login_server() {
                    let request = RequestId::next();
                    self.start(
                        SessionCmd::LoginSso {
                            request,
                            homeserver_url,
                            provider_id,
                        },
                        request,
                    );
                    self.step = Step::Connecting;
                }
            }
            Message::Oidc => self.oidc_login(false),
            Message::OidcSignUp => self.oidc_login(true),
            Message::QrLogin => self.qr_login(),
            Message::CancelBrowser => self.cancel_browser(),
            Message::CancelAdd => self.cancel_add(),
            Message::CheckCodeChanged(typed) => self.check_code_changed(typed),
            Message::CopyUrl => return self.copy_url(),
            Message::OpenPicker => self.open_picker(),
            Message::PickerChanged(server) => {
                if let Some(picker) = &mut self.picker {
                    picker.server = server;
                    picker.invalid = false;
                }
            }
            Message::PickerSubmit => self.picker_submit(),
            Message::PickerCancel => self.picker = None,
            Message::OpenRegister => self.open_register(),
            Message::OpenForgot => self.open_forgot(),
            Message::Back => self.back(),
            Message::ConfirmChanged(confirm) => self.confirm = confirm.0,
            Message::EmailChanged(email) => self.email = email,
            Message::TokenChanged(token) => self.token = token,
            Message::LogoutDevicesChanged(on) => self.logout_devices = on,
            Message::ResendEmail => self.resend_email(),
            Message::OpenLink(url) => self
                .outbox
                .push(Command::Session(SessionCmd::OpenUrl { url })),
        }
        Task::none()
    }

    /// Queues what the form asks for: a password login, a re-auth after a soft logout, or the
    /// next step of a registration or a password reset. Nothing happens for a blank field, a
    /// mismatch or while a request is running.
    fn submit(&mut self) {
        // The QR sign-in holds its request while it waits for the check code, so the code is
        // sent before the guard below.
        if self.step == Step::Qr(QrStage::Scanned) {
            self.qr_check_code();
            return;
        }
        if self.pending.is_some() {
            return;
        }
        match self.step.clone() {
            Step::Login => self.password_login(),
            Step::SoftLogout { oidc: true, .. } => self.reauth_oidc(),
            Step::SoftLogout { .. } => self.reauth(),
            Step::Register => self.register_submit(),
            Step::RegisterStage(stage) => self.stage_submit(&stage),
            Step::Forgot(stage) => self.forgot_submit(stage),
            Step::Restoring | Step::Connecting | Step::Browser { .. } | Step::Qr(_) => {}
        }
    }

    /// Queues a password login of the login form.
    fn password_login(&mut self) {
        let Some(homeserver_url) = self.login_server() else {
            return;
        };
        let username = self.username.trim().to_owned();
        if username.is_empty() || self.password.trim().is_empty() {
            return;
        }
        let request = RequestId::next();
        self.start(
            SessionCmd::LoginPassword {
                request,
                homeserver_url,
                username,
                password: Password(self.password.clone()),
            },
            request,
        );
    }

    /// Queues a browser login with the homeserver's OIDC provider. `sign_up` opens the provider's
    /// account-creation page first.
    fn oidc_login(&mut self, sign_up: bool) {
        if let Some(homeserver_url) = self.login_server() {
            let request = RequestId::next();
            self.start(
                SessionCmd::LoginOidc {
                    request,
                    homeserver_url,
                    sign_up,
                },
                request,
            );
            self.step = Step::Connecting;
        }
    }

    /// Queues the browser re-auth of the soft-logout page: the same device signs in again through
    /// the provider.
    fn reauth_oidc(&mut self) {
        let request = RequestId::next();
        self.start(SessionCmd::ReauthOidc { request }, request);
        self.step = Step::Connecting;
    }

    /// Queues the re-auth of the soft-logout page.
    fn reauth(&mut self) {
        if self.password.trim().is_empty() {
            return;
        }
        let request = RequestId::next();
        self.start(
            SessionCmd::ReauthPassword {
                request,
                password: Password(self.password.clone()),
            },
            request,
        );
    }

    /// The homeserver of a new login, when the form is open, its server is known, nothing is
    /// running and the server picker is closed.
    fn login_server(&self) -> Option<String> {
        match (&self.step, &self.info, self.pending) {
            (Step::Login, Some(info), None) if self.picker.is_none() => {
                Some(info.homeserver_url.clone())
            }
            _ => None,
        }
    }

    /// Queues `command` and marks `request` as the one the screen waits for.
    fn start(&mut self, command: SessionCmd, request: RequestId) {
        self.outbox.push(Command::Session(command));
        self.pending = Some(request);
        self.error = None;
        self.refusal = None;
    }

    /// The homeserver of the forms that are not the login form: the server the login form
    /// shows, when it is known.
    fn server(&self) -> Option<String> {
        self.info.as_ref().map(|info| info.homeserver_url.clone())
    }

    /// Whether the password and its repeat are the same.
    fn passwords_match(&self) -> bool {
        self.password == self.confirm
    }

    /// Back on a registration or reset page: a registration in progress is cancelled, then the
    /// login form comes back with the server it already showed. Nothing happens while a request
    /// runs: its answer would arrive after the screen moved on.
    fn back(&mut self) {
        if self.pending.is_some() {
            return;
        }
        match self.step {
            Step::Register | Step::RegisterStage(_) => self.cancel_register(),
            Step::Forgot(_) => self.back_to_login(),
            _ => {}
        }
    }

    /// The login form, as it was before the registration or the reset: no request is sent and
    /// the server it showed is kept.
    fn back_to_login(&mut self) {
        self.step = Step::Login;
        self.pending = None;
        self.password.clear();
        self.confirm.clear();
        self.email.clear();
        self.token.clear();
        self.logout_devices = false;
        self.refusal = None;
        self.error = None;
    }

    /// Whether a browser login or a QR sign-in runs, and its cancel is not sent yet.
    fn login_running(&self) -> bool {
        match &self.step {
            Step::Connecting | Step::Browser { .. } => self.pending.is_some(),
            Step::Qr(stage) => self.pending.is_some() && *stage != QrStage::Cancelling,
            _ => false,
        }
    }

    /// Asks the core to stop the running browser or QR login, once: a login that runs when the
    /// screen moves on (a logout, a soft logout) is not left behind. The core answers with
    /// `LoginCancelled`.
    fn cancel_running_login(&mut self) {
        if let (true, Some(login)) = (self.login_running(), self.pending) {
            self.outbox
                .push(Command::Session(SessionCmd::CancelLogin { login }));
        }
    }

    /// The Cancel button: stops the running login. A QR sign-in hides its code until the core
    /// answers; a late `LoggedIn` is still taken.
    fn cancel_browser(&mut self) {
        if !self.login_running() {
            return;
        }
        self.cancel_running_login();
        if let Step::Qr(stage) = &mut self.step {
            *stage = QrStage::Cancelling;
        }
    }

    /// Copies the URL the browser did not open. Nothing to copy otherwise.
    fn copy_url(&self) -> Task<Message> {
        match &self.step {
            Step::Browser { url: Some(url) } => iced::clipboard::write(url.clone()),
            _ => Task::none(),
        }
    }

    /// Opens the server picker over the login form, with the current server in it.
    fn open_picker(&mut self) {
        if self.pending.is_some() || self.step != Step::Login {
            return;
        }
        let server = self
            .info
            .as_ref()
            .map(|info| info.homeserver_url.clone())
            .unwrap_or_default();
        self.picker = Some(Picker {
            server,
            ..Picker::default()
        });
    }

    /// Queues a fetch of the trimmed server name. Nothing happens for a blank name or while
    /// a check is already running.
    fn picker_submit(&mut self) {
        let Some(picker) = &mut self.picker else {
            return;
        };
        let server = picker.server.trim().to_owned();
        if server.is_empty() || picker.request.is_some() {
            return;
        }
        // Refused here: nothing is sent, and the picker says why.
        if !valid_server_address(&server) {
            picker.invalid = true;
            picker.error = None;
            return;
        }
        picker.invalid = false;
        let request = RequestId::next();
        picker.request = Some(request);
        picker.error = None;
        self.outbox
            .push(Command::Session(SessionCmd::FetchServerInfo {
                request,
                server,
            }));
    }

    /// Takes the commands to send to the core. The app calls this after each update.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes the outcome of the flow, once: the app switches screen on `SignedIn`.
    pub fn take_outcome(&mut self) -> Option<Outcome> {
        let outcome = self.outcome.take();
        // A sign-in or a cancel ends the add: the screen is an ordinary login again.
        if matches!(outcome, Some(Outcome::SignedIn(_) | Outcome::CancelAdd)) {
            self.adding = false;
        }
        outcome
    }

    /// Applies a core event. Only the answer to the request the screen waits for counts; other
    /// events and answers to older requests are ignored.
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Session(SessionEvt::LoggedOut { request }) => {
                self.show_login();
                // Without a request the user did not ask: the server ended the session.
                self.signed_out = request.is_none();
                self.outcome = Some(Outcome::ShowAuth);
            }
            Event::Session(SessionEvt::SoftLogout {
                request,
                account,
                oidc,
            }) if request.is_none_or(|request| self.is_pending(request)) => {
                self.soft_logout(account.clone(), *oidc);
                self.outcome = Some(Outcome::ShowAuth);
            }
            Event::Session(SessionEvt::ServerInfo { request, info })
                if self.picker_request() == Some(*request) =>
            {
                self.picker = None;
                self.error = None;
                self.info = Some(info.clone());
            }
            Event::Session(evt) => self.on_session(evt),
            Event::Error {
                request: Some(request),
                kind,
                ..
            } if self.picker_request() == Some(*request) => {
                if let Some(picker) = &mut self.picker {
                    picker.request = None;
                    picker.error = Some(kind.clone());
                }
            }
            Event::Error {
                request: Some(request),
                kind,
                ..
            } if self.is_pending(*request) => self.fail(kind.clone()),
            _ => {}
        }
    }

    /// The answers to the request the screen waits for.
    fn on_session(&mut self, evt: &SessionEvt) {
        match evt {
            SessionEvt::Restored { request, account }
            | SessionEvt::LoggedIn { request, account }
                if self.is_pending(*request) =>
            {
                self.signed_in(account.clone());
            }
            SessionEvt::LoginRequired { request } if self.is_pending(*request) => {
                self.show_login();
            }
            SessionEvt::ServerInfo { request, info } if self.is_pending(*request) => {
                self.pending = None;
                self.info = Some(info.clone());
            }
            SessionEvt::LoginWaitingForBrowser { request } if self.is_pending(*request) => {
                self.step = Step::Browser { url: None };
            }
            SessionEvt::LoginBrowserOpenFailed { request, url } if self.is_pending(*request) => {
                self.step = Step::Browser {
                    url: Some(url.clone()),
                };
            }
            SessionEvt::QrLoginProgress { request, progress } if self.is_pending(*request) => {
                self.qr_progress(*request, progress.clone());
            }
            SessionEvt::LoginCancelled { request } if self.is_pending(*request) => {
                self.pending = None;
                self.qr_reset();
                self.step = self.step_after_login();
            }
            SessionEvt::RegisterStage { request, stage } if self.is_pending(*request) => {
                self.register_stage(stage.clone());
            }
            SessionEvt::RegisterRefused { request, reason } if self.is_pending(*request) => {
                self.register_refused(reason.clone());
            }
            SessionEvt::PasswordResetEmailSent { request } if self.is_pending(*request) => {
                self.reset_email_sent();
            }
            SessionEvt::PasswordResetRefused { request, reason } if self.is_pending(*request) => {
                self.reset_refused(reason.clone());
            }
            SessionEvt::PasswordResetDone { request } if self.is_pending(*request) => {
                self.reset_done();
            }
            _ => {}
        }
    }

    /// Whether `request` is the one the screen waits for.
    fn is_pending(&self, request: RequestId) -> bool {
        self.pending == Some(request)
    }

    /// The request of the server picker's check, if it runs.
    fn picker_request(&self) -> Option<RequestId> {
        self.picker.as_ref().and_then(|picker| picker.request)
    }

    /// A failed request: the screen goes back to the login form, with the error and the typed
    /// passwords cleared. A failed restore opens the login form as well (the default server is
    /// checked again). A failed re-auth stays on the soft-logout page. A failed registration or
    /// reset stays on its form, with what the user typed except the passwords.
    fn fail(&mut self, kind: ErrorKind) {
        self.pending = None;
        self.password.clear();
        self.confirm.clear();
        match self.step {
            Step::Restoring => self.show_login(),
            Step::Connecting | Step::Browser { .. } => self.step = self.step_after_login(),
            Step::Qr(_) => {
                self.qr_reset();
                self.step = Step::Login;
            }
            Step::Login
            | Step::SoftLogout { .. }
            | Step::Register
            | Step::RegisterStage(_)
            | Step::Forgot(_) => {}
        }
        // Set last: `show_login` starts a request, which clears the error.
        self.error = Some(kind);
    }

    /// The page a stopped or failed browser login goes back to: the soft-logout page when the login
    /// was its re-auth, else the login form.
    fn step_after_login(&self) -> Step {
        match &self.soft {
            Some((account, oidc)) => Step::SoftLogout {
                account: account.clone(),
                oidc: *oidc,
            },
            None => Step::Login,
        }
    }

    /// The session is up: the app takes the outcome.
    fn signed_in(&mut self, account: Account) {
        self.soft = None;
        self.signed_out = false;
        self.pending = None;
        self.password.clear();
        self.confirm.clear();
        self.email.clear();
        self.token.clear();
        self.qr_reset();
        self.outcome = Some(Outcome::SignedIn(account));
    }

    /// The login form, with the default server checked for its login methods. A running browser
    /// or QR login is cancelled first.
    fn show_login(&mut self) {
        self.cancel_running_login();
        self.soft = None;
        self.signed_out = false;
        self.step = Step::Login;
        self.picker = None;
        self.info = None;
        self.password.clear();
        self.qr_reset();
        let request = RequestId::next();
        self.start(
            SessionCmd::FetchServerInfo {
                request,
                server: DEFAULT_SERVER.to_owned(),
            },
            request,
        );
    }

    /// The re-auth page for `account`. A running browser or QR login is cancelled first.
    fn soft_logout(&mut self, account: Account, oidc: bool) {
        self.cancel_running_login();
        self.pending = None;
        self.picker = None;
        self.password.clear();
        self.error = None;
        self.signed_out = false;
        self.soft = Some((account.clone(), oidc));
        self.step = Step::SoftLogout { account, oidc };
    }

    /// Renders the screen.
    pub fn view(&self) -> Element<'_, Message> {
        view::view(self)
    }
}

/// The ways to sign in that `info` offers, in the order the server lists them. OIDC replaces
/// the others: the homeserver delegates all logins to its provider.
pub fn methods(info: &ServerInfo) -> Vec<Method> {
    if info.oidc_issuer.is_some() {
        return vec![Method::Oidc];
    }
    let mut offered = Vec::new();
    for flow in &info.login_flows {
        match flow {
            LoginFlow::Password => offered.push(Method::Password),
            LoginFlow::Sso { providers } if providers.is_empty() => {
                offered.push(Method::Sso(None));
            }
            LoginFlow::Sso { providers } => offered.extend(
                providers
                    .iter()
                    .map(|provider| Method::Sso(Some(provider.clone()))),
            ),
            LoginFlow::Token | LoginFlow::Other(_) => {}
        }
    }
    offered
}

impl fmt::Debug for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("State")
            .field("step", &self.step)
            .field("pending", &self.pending)
            .field("info", &self.info)
            .field("picker", &self.picker)
            .field("username", &self.username)
            .field("password", &"<redacted>")
            .field("confirm", &"<redacted>")
            .field("email", &"<redacted>")
            .field("token", &"<redacted>")
            .field("qr", &self.qr.as_ref().map(|_| REDACTED))
            .field("check_code", &REDACTED)
            .field("logout_devices", &self.logout_devices)
            .field("refusal", &self.refusal)
            .field("error", &self.error)
            .field("outbox", &self.outbox)
            .field("outcome", &self.outcome)
            .field("adding", &self.adding)
            .finish()
    }
}

/// What a `Debug` line shows in place of a value the user typed.
const REDACTED: &str = "<redacted>";

impl fmt::Debug for Message {
    /// The email address and the token are not printed; the passwords are not printed either
    /// (`Password` redacts itself).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Message::UsernameChanged(value) => {
                f.debug_tuple("UsernameChanged").field(value).finish()
            }
            Message::PasswordChanged(value) => {
                f.debug_tuple("PasswordChanged").field(value).finish()
            }
            Message::Submit => f.write_str("Submit"),
            Message::Sso(provider) => f.debug_tuple("Sso").field(provider).finish(),
            Message::Oidc => f.write_str("Oidc"),
            Message::OidcSignUp => f.write_str("OidcSignUp"),
            Message::QrLogin => f.write_str("QrLogin"),
            Message::CancelBrowser => f.write_str("CancelBrowser"),
            Message::CancelAdd => f.write_str("CancelAdd"),
            Message::CheckCodeChanged(_) => {
                f.debug_tuple("CheckCodeChanged").field(&REDACTED).finish()
            }
            Message::CopyUrl => f.write_str("CopyUrl"),
            Message::OpenPicker => f.write_str("OpenPicker"),
            Message::PickerChanged(server) => f.debug_tuple("PickerChanged").field(server).finish(),
            Message::PickerSubmit => f.write_str("PickerSubmit"),
            Message::PickerCancel => f.write_str("PickerCancel"),
            Message::OpenRegister => f.write_str("OpenRegister"),
            Message::OpenForgot => f.write_str("OpenForgot"),
            Message::Back => f.write_str("Back"),
            Message::ConfirmChanged(value) => f.debug_tuple("ConfirmChanged").field(value).finish(),
            Message::EmailChanged(_) => f.debug_tuple("EmailChanged").field(&REDACTED).finish(),
            Message::TokenChanged(_) => f.debug_tuple("TokenChanged").field(&REDACTED).finish(),
            Message::LogoutDevicesChanged(on) => {
                f.debug_tuple("LogoutDevicesChanged").field(on).finish()
            }
            Message::ResendEmail => f.write_str("ResendEmail"),
            Message::OpenLink(url) => f.debug_tuple("OpenLink").field(url).finish(),
        }
    }
}

impl fmt::Debug for Step {
    /// The email address of the email stage is not printed.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Step::Restoring => f.write_str("Restoring"),
            Step::Login => f.write_str("Login"),
            Step::Connecting => f.write_str("Connecting"),
            Step::Browser { url } => f.debug_struct("Browser").field("url", url).finish(),
            Step::SoftLogout { account, oidc } => f
                .debug_struct("SoftLogout")
                .field("account", account)
                .field("oidc", oidc)
                .finish(),
            Step::Register => f.write_str("Register"),
            Step::RegisterStage(RegisterStage::EmailSent { .. }) => {
                f.write_str("RegisterStage(EmailSent { email: <redacted> })")
            }
            Step::RegisterStage(stage) => f.debug_tuple("RegisterStage").field(stage).finish(),
            Step::Forgot(stage) => f.debug_tuple("Forgot").field(stage).finish(),
            Step::Qr(stage) => f.debug_tuple("Qr").field(stage).finish(),
        }
    }
}

#[cfg(test)]
mod tests;
