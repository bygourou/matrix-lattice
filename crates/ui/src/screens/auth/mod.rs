//! Auth screens (6.1): restore at start, login with a password or in the browser, the server
//! picker, the browser wait, and the re-auth page after a soft logout (W6).
//!
//! The screen never talks to the core. `update` queues [`Command`]s, the app sends what
//! [`State::take_outbox`] returns, and the core's answers come back to [`State::on_event`].
//! When the session is up, [`State::take_outcome`] says who signed in.

mod forgot;
mod register;
mod view;

use std::fmt;

use iced::{Element, Task};
use lattice_core::api::session::{
    Account, LoginFlow, Password, RegisterRefusal, RegisterStage, ServerInfo, SsoProvider,
};
use lattice_core::api::{Command, ErrorKind, Event, RequestId, SessionCmd, SessionEvt};

use forgot::ForgotStage;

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
    /// Whether the password reset also signs the other devices out.
    logout_devices: bool,
    /// Why the last registration or reset was refused, shown on its form.
    refusal: Option<RegisterRefusal>,
    /// Why the last attempt failed.
    error: Option<ErrorKind>,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
    /// Set once the session is up.
    outcome: Option<Outcome>,
}

/// What the screen shows. Its `Debug` hides the values the user typed (see the `Debug` impl).
#[derive(Default, Clone, PartialEq, Eq)]
enum Step {
    /// Asking the core for the saved session.
    #[default]
    Restoring,
    /// The login form, or the server picker over it.
    Login,
    /// A browser login: waiting for the user, or the browser did not open and `url` is shown.
    Browser { url: Option<String> },
    /// The session was soft-logged-out: the password signs the same device in again.
    SoftLogout { account: Account },
    /// The password registration form.
    Register,
    /// A registration stage the server asks for.
    RegisterStage(RegisterStage),
    /// The password reset, at the given step.
    Forgot(ForgotStage),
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
}

/// The result of the auth flow, for the app to act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The session is up; the app shows the shell.
    SignedIn(Account),
    /// The session ended (logged out or soft-logged-out): the app shows the auth screen.
    ShowAuth,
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
    /// The user pressed Cancel while waiting for the browser.
    CancelBrowser,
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
                    self.step = Step::Browser { url: None };
                }
            }
            Message::Oidc => self.oidc_login(false),
            Message::OidcSignUp => self.oidc_login(true),
            Message::CancelBrowser => self.cancel_browser(),
            Message::CopyUrl => return self.copy_url(),
            Message::OpenPicker => self.open_picker(),
            Message::PickerChanged(server) => {
                if let Some(picker) = &mut self.picker {
                    picker.server = server;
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
        if self.pending.is_some() {
            return;
        }
        match self.step.clone() {
            Step::Login => self.password_login(),
            Step::SoftLogout { .. } => self.reauth(),
            Step::Register => self.register_submit(),
            Step::RegisterStage(stage) => self.stage_submit(&stage),
            Step::Forgot(stage) => self.forgot_submit(stage),
            Step::Restoring | Step::Browser { .. } => {}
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
            self.step = Step::Browser { url: None };
        }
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

    /// Asks the core to stop the browser login. The core answers with `LoginCancelled`.
    fn cancel_browser(&mut self) {
        if let (Step::Browser { .. }, Some(login)) = (&self.step, self.pending) {
            self.outbox
                .push(Command::Session(SessionCmd::CancelLogin { login }));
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
        self.outcome.take()
    }

    /// Applies a core event. Only the answer to the request the screen waits for counts; other
    /// events and answers to older requests are ignored.
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Session(SessionEvt::LoggedOut { .. }) => {
                self.show_login();
                self.outcome = Some(Outcome::ShowAuth);
            }
            Event::Session(SessionEvt::SoftLogout { request, account })
                if request.is_none_or(|request| self.is_pending(request)) =>
            {
                self.soft_logout(account.clone());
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
            SessionEvt::LoginCancelled { request } if self.is_pending(*request) => {
                self.pending = None;
                self.step = Step::Login;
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
            Step::Browser { .. } => self.step = Step::Login,
            Step::Login
            | Step::SoftLogout { .. }
            | Step::Register
            | Step::RegisterStage(_)
            | Step::Forgot(_) => {}
        }
        // Set last: `show_login` starts a request, which clears the error.
        self.error = Some(kind);
    }

    /// The session is up: the app takes the outcome.
    fn signed_in(&mut self, account: Account) {
        self.pending = None;
        self.password.clear();
        self.confirm.clear();
        self.email.clear();
        self.token.clear();
        self.outcome = Some(Outcome::SignedIn(account));
    }

    /// The login form, with the default server checked for its login methods.
    fn show_login(&mut self) {
        self.step = Step::Login;
        self.picker = None;
        self.info = None;
        self.password.clear();
        let request = RequestId::next();
        self.start(
            SessionCmd::FetchServerInfo {
                request,
                server: DEFAULT_SERVER.to_owned(),
            },
            request,
        );
    }

    /// The re-auth page for `account`.
    fn soft_logout(&mut self, account: Account) {
        self.pending = None;
        self.picker = None;
        self.password.clear();
        self.error = None;
        self.step = Step::SoftLogout { account };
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
            .field("logout_devices", &self.logout_devices)
            .field("refusal", &self.refusal)
            .field("error", &self.error)
            .field("outbox", &self.outbox)
            .field("outcome", &self.outcome)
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
            Message::CancelBrowser => f.write_str("CancelBrowser"),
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
            Step::Browser { url } => f.debug_struct("Browser").field("url", url).finish(),
            Step::SoftLogout { account } => f
                .debug_struct("SoftLogout")
                .field("account", account)
                .finish(),
            Step::Register => f.write_str("Register"),
            Step::RegisterStage(RegisterStage::EmailSent { .. }) => {
                f.write_str("RegisterStage(EmailSent { email: <redacted> })")
            }
            Step::RegisterStage(stage) => f.debug_tuple("RegisterStage").field(stage).finish(),
            Step::Forgot(stage) => f.debug_tuple("Forgot").field(stage).finish(),
        }
    }
}

#[cfg(test)]
mod tests {
    use lattice_core::api::{Area, DeviceId, UserId};

    use super::*;

    pub(super) fn account() -> Account {
        Account {
            user_id: UserId::from("@alice:example.org"),
            device_id: DeviceId::from("LATTICE"),
            homeserver_url: "https://matrix.example.org".to_owned(),
        }
    }

    pub(super) fn info(flows: Vec<LoginFlow>, oidc_issuer: Option<&str>) -> ServerInfo {
        ServerInfo {
            homeserver_url: "https://matrix.example.org".to_owned(),
            versions: vec!["v1.11".to_owned()],
            login_flows: flows,
            oidc_issuer: oidc_issuer.map(str::to_owned),
        }
    }

    pub(super) fn github() -> SsoProvider {
        SsoProvider {
            id: "github".to_owned(),
            name: "GitHub".to_owned(),
        }
    }

    pub(super) fn password_and_sso() -> ServerInfo {
        info(
            vec![
                LoginFlow::Password,
                LoginFlow::Sso {
                    providers: vec![github()],
                },
            ],
            None,
        )
    }

    /// The only command in the outbox; the outbox must hold exactly one.
    pub(super) fn sent(state: &mut State) -> Command {
        let mut commands = state.take_outbox();
        assert_eq!(commands.len(), 1, "{commands:?}");
        commands.remove(0)
    }

    /// The request of a command that carries one.
    pub(super) fn request_of(command: &Command) -> RequestId {
        match command {
            Command::Session(
                SessionCmd::RestoreSession { request }
                | SessionCmd::FetchServerInfo { request, .. }
                | SessionCmd::LoginPassword { request, .. }
                | SessionCmd::ReauthPassword { request, .. }
                | SessionCmd::LoginSso { request, .. }
                | SessionCmd::LoginOidc { request, .. }
                | SessionCmd::Register { request, .. }
                | SessionCmd::RegisterContinue { request, .. }
                | SessionCmd::RequestPasswordReset { request, .. }
                | SessionCmd::ResetPassword { request, .. },
            ) => *request,
            other => panic!("no request in {other:?}"),
        }
    }

    /// The request of the single command queued so far.
    pub(super) fn sent_request(state: &mut State) -> RequestId {
        request_of(&sent(state))
    }

    /// A login form for `info`: restored with no saved session, then the default server
    /// answered.
    pub(super) fn at_login(info: ServerInfo) -> State {
        let mut state = State::default();
        state.init();
        let restore = sent_request(&mut state);
        state.on_event(&Event::Session(SessionEvt::LoginRequired {
            request: restore,
        }));
        let fetch = sent_request(&mut state);
        state.on_event(&Event::Session(SessionEvt::ServerInfo {
            request: fetch,
            info,
        }));
        state
    }

    /// A login form with a password typed, ready to submit.
    pub(super) fn filled_login() -> State {
        let mut state = at_login(password_and_sso());
        let _ = state.update(Message::UsernameChanged("alice".to_owned()));
        let _ = state.update(Message::PasswordChanged(Password("secret".to_owned())));
        state
    }

    /// A state at the re-auth page after a soft logout while running.
    pub(super) fn soft_logged_out() -> State {
        let mut state = at_login(password_and_sso());
        state.on_event(&Event::Session(SessionEvt::SoftLogout {
            request: None,
            account: account(),
        }));
        state
    }

    /// Submits the login form and returns the request of the password login.
    pub(super) fn submitted(state: &mut State) -> RequestId {
        let _ = state.update(Message::Submit);
        sent_request(state)
    }

    #[test]
    fn init_queues_restore() {
        let mut state = State::default();
        state.init();
        assert!(matches!(
            sent(&mut state),
            Command::Session(SessionCmd::RestoreSession { .. })
        ));
        assert_eq!(state.step, Step::Restoring);
    }

    #[test]
    fn restored_signs_in() {
        let mut state = State::default();
        state.init();
        let request = sent_request(&mut state);
        state.on_event(&Event::Session(SessionEvt::Restored {
            request,
            account: account(),
        }));
        assert_eq!(state.take_outcome(), Some(Outcome::SignedIn(account())));
    }

    #[test]
    fn login_required_fetches_default_server() {
        let mut state = State::default();
        state.init();
        let request = sent_request(&mut state);
        state.on_event(&Event::Session(SessionEvt::LoginRequired { request }));
        match sent(&mut state) {
            Command::Session(SessionCmd::FetchServerInfo { server, .. }) => {
                assert_eq!(server, DEFAULT_SERVER);
            }
            other => panic!("expected a fetch, got {other:?}"),
        }
        assert_eq!(state.step, Step::Login);
    }

    #[test]
    fn server_info_shows_login() {
        let state = at_login(password_and_sso());
        assert_eq!(state.step, Step::Login);
        assert_eq!(state.info, Some(password_and_sso()));
        assert_eq!(state.pending, None);
        let offered = methods(&password_and_sso());
        assert_eq!(offered, vec![Method::Password, Method::Sso(Some(github()))]);
    }

    #[test]
    fn server_fetch_error_shows_error() {
        let mut state = State::default();
        state.init();
        let request = sent_request(&mut state);
        state.on_event(&Event::Session(SessionEvt::LoginRequired { request }));
        let fetch = sent_request(&mut state);
        state.on_event(&Event::Error {
            area: Area::Session,
            request: Some(fetch),
            kind: ErrorKind::Network,
        });
        assert_eq!(state.step, Step::Login);
        assert_eq!(state.error, Some(ErrorKind::Network));
        assert_eq!(state.pending, None);
    }

    #[test]
    fn picker_submit_blank_sends_nothing() {
        let mut state = at_login(password_and_sso());
        let _ = state.update(Message::OpenPicker);
        let _ = state.update(Message::PickerChanged("   ".to_owned()));
        let _ = state.update(Message::PickerSubmit);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn picker_error_stays_in_picker() {
        let mut state = at_login(password_and_sso());
        let _ = state.update(Message::OpenPicker);
        let _ = state.update(Message::PickerChanged("fail.example.org".to_owned()));
        let _ = state.update(Message::PickerSubmit);
        let request = sent_request(&mut state);
        state.on_event(&Event::Error {
            area: Area::Session,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        let picker = state.picker.as_ref().expect("picker stays open");
        assert_eq!(picker.error, Some(ErrorKind::Network));
        assert_eq!(picker.request, None);
    }

    #[test]
    fn picker_cancel_keeps_previous_info() {
        let mut state = at_login(password_and_sso());
        let previous = state.info.clone();
        let _ = state.update(Message::OpenPicker);
        let _ = state.update(Message::PickerChanged("other.example.org".to_owned()));
        let _ = state.update(Message::PickerSubmit);
        let request = sent_request(&mut state);
        let _ = state.update(Message::PickerCancel);
        assert!(state.picker.is_none());
        state.on_event(&Event::Session(SessionEvt::ServerInfo {
            request,
            info: info(vec![LoginFlow::Token], None),
        }));
        assert_eq!(state.info, previous);
    }

    #[test]
    fn password_submit_queues_login_with_trimmed_username() {
        let mut state = at_login(password_and_sso());
        let _ = state.update(Message::UsernameChanged("  alice ".to_owned()));
        let _ = state.update(Message::PasswordChanged(Password("secret".to_owned())));
        let _ = state.update(Message::Submit);
        match sent(&mut state) {
            Command::Session(SessionCmd::LoginPassword {
                homeserver_url,
                username,
                password,
                ..
            }) => {
                assert_eq!(homeserver_url, "https://matrix.example.org");
                assert_eq!(username, "alice");
                assert_eq!(password, Password("secret".to_owned()));
            }
            other => panic!("expected a password login, got {other:?}"),
        }
    }

    #[test]
    fn password_submit_blank_sends_nothing() {
        let mut state = at_login(password_and_sso());
        let _ = state.update(Message::UsernameChanged("   ".to_owned()));
        let _ = state.update(Message::PasswordChanged(Password("secret".to_owned())));
        let _ = state.update(Message::Submit);
        assert!(state.take_outbox().is_empty());

        let _ = state.update(Message::UsernameChanged("alice".to_owned()));
        let _ = state.update(Message::PasswordChanged(Password(String::new())));
        let _ = state.update(Message::Submit);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn sso_provider_queues_login_sso() {
        let mut state = at_login(password_and_sso());
        let _ = state.update(Message::Sso(Some("github".to_owned())));
        match sent(&mut state) {
            Command::Session(SessionCmd::LoginSso {
                homeserver_url,
                provider_id,
                ..
            }) => {
                assert_eq!(homeserver_url, "https://matrix.example.org");
                assert_eq!(provider_id, Some("github".to_owned()));
            }
            other => panic!("expected an SSO login, got {other:?}"),
        }
        assert_eq!(state.step, Step::Browser { url: None });
    }

    #[test]
    fn sso_without_providers_sends_none_provider() {
        let sso_only = info(vec![LoginFlow::Sso { providers: vec![] }], None);
        assert_eq!(methods(&sso_only), vec![Method::Sso(None)]);
        let mut state = at_login(sso_only);
        let _ = state.update(Message::Sso(None));
        match sent(&mut state) {
            Command::Session(SessionCmd::LoginSso { provider_id, .. }) => {
                assert_eq!(provider_id, None);
            }
            other => panic!("expected an SSO login, got {other:?}"),
        }
    }

    #[test]
    fn oidc_server_shows_only_continue() {
        let oidc = info(
            vec![LoginFlow::Password, LoginFlow::Sso { providers: vec![] }],
            Some("https://auth.example.org"),
        );
        assert_eq!(methods(&oidc), vec![Method::Oidc]);
        let mut state = at_login(oidc);
        let _ = state.update(Message::Oidc);
        assert!(matches!(
            sent(&mut state),
            Command::Session(SessionCmd::LoginOidc { .. })
        ));
    }

    #[test]
    fn create_account_on_oidc_server_asks_sign_up() {
        let oidc = || info(vec![LoginFlow::Password], Some("https://auth.example.org"));
        let mut state = at_login(oidc());
        let _ = state.update(Message::OidcSignUp);
        match sent(&mut state) {
            Command::Session(SessionCmd::LoginOidc { sign_up, .. }) => assert!(sign_up),
            other => panic!("unexpected {other:?}"),
        }
        // Sign-in keeps asking for the plain login.
        let mut state = at_login(oidc());
        let _ = state.update(Message::Oidc);
        match sent(&mut state) {
            Command::Session(SessionCmd::LoginOidc { sign_up, .. }) => assert!(!sign_up),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn waiting_for_browser_cancel_queues_cancel_login() {
        let mut state = at_login(password_and_sso());
        let _ = state.update(Message::Sso(None));
        let login = sent_request(&mut state);
        state.on_event(&Event::Session(SessionEvt::LoginWaitingForBrowser {
            request: login,
        }));
        let _ = state.update(Message::CancelBrowser);
        match sent(&mut state) {
            Command::Session(SessionCmd::CancelLogin { login: cancelled }) => {
                assert_eq!(cancelled, login);
            }
            other => panic!("expected a cancel, got {other:?}"),
        }
    }

    #[test]
    fn browser_open_failed_keeps_url() {
        let mut state = at_login(password_and_sso());
        let _ = state.update(Message::Sso(None));
        let login = sent_request(&mut state);
        state.on_event(&Event::Session(SessionEvt::LoginBrowserOpenFailed {
            request: login,
            url: "https://auth.example.org/login".to_owned(),
        }));
        assert_eq!(
            state.step,
            Step::Browser {
                url: Some("https://auth.example.org/login".to_owned())
            }
        );
    }

    #[test]
    fn login_cancelled_returns_to_login() {
        let mut state = at_login(password_and_sso());
        let _ = state.update(Message::Sso(None));
        let login = sent_request(&mut state);
        state.on_event(&Event::Session(SessionEvt::LoginCancelled {
            request: login,
        }));
        assert_eq!(state.step, Step::Login);
        assert_eq!(state.pending, None);
    }

    #[test]
    fn logged_in_signs_in_and_clears_password() {
        let mut state = filled_login();
        let request = submitted(&mut state);
        state.on_event(&Event::Session(SessionEvt::LoggedIn {
            request,
            account: account(),
        }));
        assert_eq!(state.take_outcome(), Some(Outcome::SignedIn(account())));
        assert!(state.password.is_empty());
    }

    #[test]
    fn auth_error_returns_to_login_with_error() {
        let mut state = at_login(password_and_sso());
        let _ = state.update(Message::Sso(None));
        let login = sent_request(&mut state);
        state.on_event(&Event::Error {
            area: Area::Session,
            request: Some(login),
            kind: ErrorKind::Auth,
        });
        assert_eq!(state.step, Step::Login);
        assert_eq!(state.error, Some(ErrorKind::Auth));
        assert_eq!(state.pending, None);
        assert!(state.password.is_empty());
    }

    #[test]
    fn stale_answer_is_ignored() {
        let mut state = filled_login();
        let request = submitted(&mut state);
        let stale = RequestId::next();
        assert_ne!(stale, request);
        state.on_event(&Event::Session(SessionEvt::LoggedIn {
            request: stale,
            account: account(),
        }));
        state.on_event(&Event::Error {
            area: Area::Session,
            request: Some(stale),
            kind: ErrorKind::Auth,
        });
        assert_eq!(state.take_outcome(), None);
        assert_eq!(state.error, None);
        assert_eq!(state.pending, Some(request));
    }

    #[test]
    fn soft_logout_while_running_shows_auth() {
        let state = soft_logged_out();
        assert_eq!(state.step, Step::SoftLogout { account: account() });
    }

    #[test]
    fn reauth_queues_reauth_password() {
        let mut state = soft_logged_out();
        let _ = state.update(Message::Submit);
        assert!(state.take_outbox().is_empty());

        let _ = state.update(Message::PasswordChanged(Password("secret".to_owned())));
        let _ = state.update(Message::Submit);
        match sent(&mut state) {
            Command::Session(SessionCmd::ReauthPassword { password, .. }) => {
                assert_eq!(password, Password("secret".to_owned()));
            }
            other => panic!("expected a re-auth, got {other:?}"),
        }
    }

    #[test]
    fn reauth_error_stays_on_soft_logout() {
        let mut state = soft_logged_out();
        let _ = state.update(Message::PasswordChanged(Password("wrong".to_owned())));
        let _ = state.update(Message::Submit);
        let request = sent_request(&mut state);
        state.on_event(&Event::Error {
            area: Area::Session,
            request: Some(request),
            kind: ErrorKind::Auth,
        });
        assert_eq!(state.step, Step::SoftLogout { account: account() });
        assert_eq!(state.error, Some(ErrorKind::Auth));
        assert!(state.password.is_empty());
    }

    #[test]
    fn soft_logout_answering_restore_shows_soft_logout() {
        let mut state = State::default();
        state.init();
        let restore = sent_request(&mut state);
        state.on_event(&Event::Session(SessionEvt::SoftLogout {
            request: Some(restore),
            account: account(),
        }));
        assert_eq!(state.step, Step::SoftLogout { account: account() });
        assert_eq!(state.pending, None);
        assert_eq!(state.take_outcome(), Some(Outcome::ShowAuth));
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn restore_error_fetches_default_server() {
        let mut state = State::default();
        state.init();
        let restore = sent_request(&mut state);
        state.on_event(&Event::Error {
            area: Area::Session,
            request: Some(restore),
            kind: ErrorKind::Network,
        });
        assert_eq!(state.step, Step::Login);
        assert_eq!(state.error, Some(ErrorKind::Network));
        assert!(state.pending.is_some());
        match sent(&mut state) {
            Command::Session(SessionCmd::FetchServerInfo { server, .. }) => {
                assert_eq!(server, DEFAULT_SERVER);
            }
            other => panic!("expected a fetch, got {other:?}"),
        }
    }

    #[test]
    fn picker_success_clears_error() {
        let mut state = at_login(password_and_sso());
        let _ = state.update(Message::Sso(None));
        let login = sent_request(&mut state);
        state.on_event(&Event::Error {
            area: Area::Session,
            request: Some(login),
            kind: ErrorKind::Auth,
        });
        let _ = state.update(Message::OpenPicker);
        let _ = state.update(Message::PickerChanged("other.example.org".to_owned()));
        let _ = state.update(Message::PickerSubmit);
        let check = sent_request(&mut state);
        state.on_event(&Event::Session(SessionEvt::ServerInfo {
            request: check,
            info: password_and_sso(),
        }));
        assert_eq!(state.error, None);
        assert_eq!(state.picker, None);
    }

    #[test]
    fn submit_is_ignored_while_picker_is_open() {
        let mut state = filled_login();
        let _ = state.update(Message::OpenPicker);
        let _ = state.update(Message::Submit);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn logged_out_shows_auth() {
        let mut state = filled_login();
        state.on_event(&Event::Session(SessionEvt::LoggedOut { request: None }));
        assert_eq!(state.step, Step::Login);
        assert!(state.password.is_empty());
        assert_eq!(state.take_outcome(), Some(Outcome::ShowAuth));
        match sent(&mut state) {
            Command::Session(SessionCmd::FetchServerInfo { server, .. }) => {
                assert_eq!(server, DEFAULT_SERVER);
            }
            other => panic!("expected a fetch, got {other:?}"),
        }
    }

    #[test]
    fn debug_does_not_print_password() {
        let state = filled_login();
        let shown = format!("{state:?}");
        assert!(!shown.contains("secret"), "{shown}");
        assert!(shown.contains("alice"), "{shown}");
    }

    #[test]
    fn debug_hides_typed_values_of_messages_and_steps() {
        let messages = [
            Message::EmailChanged("alice@example.org".to_owned()),
            Message::TokenChanged("token-123".to_owned()),
            Message::ConfirmChanged(Password("hunter2".to_owned())),
            Message::PasswordChanged(Password("hunter2".to_owned())),
        ];
        let shown = format!("{messages:?}");
        for hidden in ["alice@example.org", "token-123", "hunter2"] {
            assert!(!shown.contains(hidden), "{shown}");
        }
        assert!(shown.contains("EmailChanged(\"<redacted>\")"), "{shown}");

        let step = Step::RegisterStage(RegisterStage::EmailSent {
            email: "alice@example.org".to_owned(),
        });
        let shown = format!("{step:?}");
        assert!(!shown.contains("alice@example.org"), "{shown}");
        assert!(shown.contains("EmailSent"), "{shown}");
    }
}
