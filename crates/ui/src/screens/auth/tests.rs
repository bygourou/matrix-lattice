use lattice_core::api::session::{
    QR_LOGIN_INVALID_CODE, QR_LOGIN_UNSUPPORTED, QR_LOGIN_WRONG_CHECK_CODE, QrLoginProgress,
    ServerCapabilities,
};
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
        capabilities: ServerCapabilities::default(),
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
            | SessionCmd::ReauthOidc { request }
            | SessionCmd::LoginSso { request, .. }
            | SessionCmd::LoginOidc { request, .. }
            | SessionCmd::LoginQrGenerate { request, .. }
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
        oidc: false,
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
fn add_mode_cancel_hands_the_add_back() {
    let mut state = State::default();
    state.start_add();
    let request = sent_request(&mut state);
    // A fresh core has no saved session: the login form, in add mode.
    state.on_event(&Event::Session(SessionEvt::LoginRequired { request }));
    assert!(state.adding);
    let _ = state.update(Message::CancelAdd);
    assert_eq!(state.take_outcome(), Some(Outcome::CancelAdd));
    assert!(!state.adding);
}

#[test]
fn restore_leaves_the_add_mode() {
    let mut state = State::default();
    state.start_add();
    state.restore();
    assert!(!state.adding);
}

#[test]
fn signing_in_ends_the_add_mode() {
    let mut state = State::default();
    state.start_add();
    let request = sent_request(&mut state);
    state.on_event(&Event::Session(SessionEvt::Restored {
        request,
        account: account(),
    }));
    assert_eq!(state.take_outcome(), Some(Outcome::SignedIn(account())));
    assert!(!state.adding);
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
fn server_addresses_that_look_right_are_accepted() {
    for server in [
        "matrix.org",
        "fail.example.org",
        "https://matrix.example.org:8448/",
        "http://127.0.0.1:8091",
        "[::1]:8448",
    ] {
        assert!(valid_server_address(server), "{server}");
    }
}

#[test]
fn server_addresses_that_do_not_are_refused() {
    let long = "a".repeat(300);
    for server in [
        long.as_str(),
        "bad host",
        "http://",
        "user:pass@example.org",
        "example.org?x=1",
        "example.org:",
        "example.org:99999999",
        "[::1",
    ] {
        assert!(!valid_server_address(server), "{server}");
    }
}

#[test]
fn a_300_character_server_is_refused_without_a_request() {
    let mut state = at_login(password_and_sso());
    let _ = state.update(Message::OpenPicker);
    let _ = state.update(Message::PickerChanged("a".repeat(300)));
    let _ = state.update(Message::PickerSubmit);
    assert!(state.take_outbox().is_empty());
    let picker = state.picker.as_ref().expect("picker stays open");
    assert!(picker.invalid);
    assert_eq!(picker.request, None);
    assert_eq!(picker.error, None);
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
    assert_eq!(state.step, Step::Connecting);
}

#[test]
fn browser_login_shows_connecting_until_the_browser_wait() {
    let mut state = at_login(info(
        vec![LoginFlow::Password],
        Some("https://auth.example.org"),
    ));
    let _ = state.update(Message::Oidc);
    let login = sent_request(&mut state);
    assert_eq!(state.step, Step::Connecting);
    assert!(state.login_running());

    state.on_event(&Event::Session(SessionEvt::LoginWaitingForBrowser {
        request: login,
    }));
    assert_eq!(state.step, Step::Browser { url: None });
}

#[test]
fn cancel_while_connecting_cancels_the_login_and_returns_to_the_form() {
    let mut state = at_login(info(
        vec![LoginFlow::Password],
        Some("https://auth.example.org"),
    ));
    let _ = state.update(Message::Oidc);
    let login = sent_request(&mut state);

    let _ = state.update(Message::CancelBrowser);
    assert_eq!(
        state.take_outbox(),
        vec![Command::Session(SessionCmd::CancelLogin { login })]
    );
    state.on_event(&Event::Session(SessionEvt::LoginCancelled {
        request: login,
    }));
    assert_eq!(state.step, Step::Login);
    assert_eq!(state.pending, None);
}

#[test]
fn picker_continue_shows_the_check_until_the_answer() {
    let mut state = at_login(password_and_sso());
    let _ = state.update(Message::OpenPicker);
    let _ = state.update(Message::PickerChanged("slow.example.org".to_owned()));
    let _ = state.update(Message::PickerSubmit);
    let request = sent_request(&mut state);
    assert_eq!(state.picker_request(), Some(request));

    // Cancel closes the picker; the late answer changes nothing.
    let before = state.info.clone();
    let _ = state.update(Message::PickerCancel);
    state.on_event(&Event::Session(SessionEvt::ServerInfo {
        request,
        info: info(vec![LoginFlow::Password], None),
    }));
    assert!(state.picker.is_none());
    assert_eq!(state.info, before);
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
    assert_eq!(
        state.step,
        Step::SoftLogout {
            account: account(),
            oidc: false
        }
    );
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
    assert_eq!(
        state.step,
        Step::SoftLogout {
            account: account(),
            oidc: false
        }
    );
    assert_eq!(state.error, Some(ErrorKind::Auth));
    assert!(state.password.is_empty());
}

/// A state at the re-auth page of an account that signs in through the browser.
fn soft_logged_out_oidc() -> State {
    let mut state = at_login(password_and_sso());
    state.on_event(&Event::Session(SessionEvt::SoftLogout {
        request: None,
        account: account(),
        oidc: true,
    }));
    state
}

#[test]
fn reauth_of_a_browser_account_queues_reauth_oidc_without_a_password() {
    let mut state = soft_logged_out_oidc();

    let _ = state.update(Message::Submit);

    assert!(matches!(
        sent(&mut state),
        Command::Session(SessionCmd::ReauthOidc { .. })
    ));
    assert_eq!(state.step, Step::Connecting);
}

#[test]
fn reauth_of_a_password_account_never_asks_the_browser() {
    let mut state = soft_logged_out();
    let _ = state.update(Message::PasswordChanged(Password("secret".to_owned())));

    let _ = state.update(Message::Submit);

    assert!(matches!(
        sent(&mut state),
        Command::Session(SessionCmd::ReauthPassword { .. })
    ));
}

#[test]
fn cancelled_browser_reauth_returns_to_the_soft_logout_page() {
    let mut state = soft_logged_out_oidc();
    let _ = state.update(Message::Submit);
    let login = sent_request(&mut state);
    state.on_event(&Event::Session(SessionEvt::LoginWaitingForBrowser {
        request: login,
    }));
    let _ = state.update(Message::CancelBrowser);
    state.on_event(&Event::Session(SessionEvt::LoginCancelled {
        request: login,
    }));

    assert_eq!(
        state.step,
        Step::SoftLogout {
            account: account(),
            oidc: true
        }
    );
    assert!(state.pending.is_none());
}

#[test]
fn failed_browser_reauth_returns_to_the_soft_logout_page_with_the_error() {
    let mut state = soft_logged_out_oidc();
    let _ = state.update(Message::Submit);
    let login = sent_request(&mut state);

    state.on_event(&Event::Error {
        area: Area::Session,
        request: Some(login),
        kind: ErrorKind::Network,
    });

    assert_eq!(
        state.step,
        Step::SoftLogout {
            account: account(),
            oidc: true
        }
    );
    assert_eq!(state.error, Some(ErrorKind::Network));
}

#[test]
fn browser_reauth_signs_in_with_the_answer() {
    let mut state = soft_logged_out_oidc();
    let _ = state.update(Message::Submit);
    let login = sent_request(&mut state);

    state.on_event(&Event::Session(SessionEvt::LoggedIn {
        request: login,
        account: account(),
    }));

    assert_eq!(state.take_outcome(), Some(Outcome::SignedIn(account())));
}

#[test]
fn logout_the_server_ended_says_so_on_the_sign_in_form() {
    let mut state = State::default();

    state.on_event(&Event::Session(SessionEvt::LoggedOut { request: None }));

    assert_eq!(state.step, Step::Login);
    assert!(state.signed_out);
    assert_eq!(state.take_outcome(), Some(Outcome::ShowAuth));
}

#[test]
fn logout_the_user_asked_for_has_no_notice() {
    let mut state = State::default();

    state.on_event(&Event::Session(SessionEvt::LoggedOut {
        request: Some(RequestId::next()),
    }));

    assert!(!state.signed_out);
}

#[test]
fn signed_in_again_clears_the_signed_out_notice() {
    let mut state = State::default();
    state.on_event(&Event::Session(SessionEvt::LoggedOut { request: None }));
    state.signed_in(account());

    assert!(!state.signed_out);
}

#[test]
fn soft_logout_answering_restore_shows_soft_logout() {
    let mut state = State::default();
    state.init();
    let restore = sent_request(&mut state);
    state.on_event(&Event::Session(SessionEvt::SoftLogout {
        request: Some(restore),
        account: account(),
        oidc: false,
    }));
    assert_eq!(
        state.step,
        Step::SoftLogout {
            account: account(),
            oidc: false
        }
    );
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

fn oidc_info() -> ServerInfo {
    info(vec![LoginFlow::Password], Some("https://auth.example.org"))
}

/// An OIDC login form with the QR sign-in started: the state and the request of the sign-in.
fn qr_started() -> (State, RequestId) {
    let mut state = at_login(oidc_info());
    let _ = state.update(Message::QrLogin);
    let login = sent_request(&mut state);
    (state, login)
}

fn progress(state: &mut State, request: RequestId, progress: QrLoginProgress) {
    state.on_event(&Event::Session(SessionEvt::QrLoginProgress {
        request,
        progress,
    }));
}

#[test]
fn qr_login_queues_generate_on_oidc() {
    let mut state = at_login(oidc_info());
    let _ = state.update(Message::QrLogin);
    match sent(&mut state) {
        Command::Session(SessionCmd::LoginQrGenerate { homeserver_url, .. }) => {
            assert_eq!(homeserver_url, "https://matrix.example.org");
        }
        other => panic!("expected a QR login, got {other:?}"),
    }
    assert_eq!(state.step, Step::Qr(QrStage::Starting));
}

#[test]
fn qr_code_is_kept_when_ready() {
    let (mut state, login) = qr_started();
    progress(
        &mut state,
        login,
        QrLoginProgress::QrReady {
            data: b"https://example.org/qr".to_vec(),
        },
    );
    assert_eq!(state.step, Step::Qr(QrStage::Ready));
    assert!(state.qr.is_some());
}

#[test]
fn qr_check_code_is_sent_with_the_login() {
    let (mut state, login) = qr_started();
    progress(&mut state, login, QrLoginProgress::QrScanned);
    assert_eq!(state.step, Step::Qr(QrStage::Scanned));
    let _ = state.update(Message::CheckCodeChanged("4x27".to_owned()));
    assert_eq!(state.check_code, "42");
    let _ = state.update(Message::Submit);
    match sent(&mut state) {
        Command::Session(SessionCmd::QrLoginCheckCode {
            login: sent_login,
            code,
        }) => {
            assert_eq!(sent_login, login);
            assert_eq!(code, 42);
        }
        other => panic!("expected a check code, got {other:?}"),
    }
}

#[test]
fn qr_blank_check_code_sends_nothing() {
    let (mut state, login) = qr_started();
    progress(&mut state, login, QrLoginProgress::QrScanned);
    let _ = state.update(Message::CheckCodeChanged("x".to_owned()));
    let _ = state.update(Message::Submit);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn qr_stale_progress_is_ignored() {
    let (mut state, _login) = qr_started();
    progress(&mut state, RequestId::next(), QrLoginProgress::QrScanned);
    assert_eq!(state.step, Step::Qr(QrStage::Starting));
}

#[test]
fn qr_approval_and_syncing_show_their_steps() {
    let (mut state, login) = qr_started();
    progress(
        &mut state,
        login,
        QrLoginProgress::WaitingForApproval {
            user_code: "ABCD-EFGH".to_owned(),
        },
    );
    assert_eq!(
        state.step,
        Step::Qr(QrStage::Approval {
            user_code: "ABCD-EFGH".to_owned()
        })
    );
    progress(&mut state, login, QrLoginProgress::SyncingSecrets);
    assert_eq!(state.step, Step::Qr(QrStage::Syncing));
}

#[test]
fn qr_cancel_queues_cancel_login_and_returns_to_login() {
    let (mut state, login) = qr_started();
    let _ = state.update(Message::CancelBrowser);
    match sent(&mut state) {
        Command::Session(SessionCmd::CancelLogin { login: cancelled }) => {
            assert_eq!(cancelled, login);
        }
        other => panic!("expected a cancel, got {other:?}"),
    }
    state.on_event(&Event::Session(SessionEvt::LoginCancelled {
        request: login,
    }));
    assert_eq!(state.step, Step::Login);
    assert!(state.qr.is_none());
}

#[test]
fn qr_unsupported_returns_to_login_with_error() {
    let (mut state, login) = qr_started();
    state.on_event(&Event::Error {
        area: Area::Session,
        request: Some(login),
        kind: ErrorKind::Other(QR_LOGIN_UNSUPPORTED.to_owned()),
    });
    assert_eq!(state.step, Step::Login);
    assert_eq!(
        state.error,
        Some(ErrorKind::Other(QR_LOGIN_UNSUPPORTED.to_owned()))
    );
    assert_eq!(state.pending, None);
}

#[test]
fn qr_wrong_check_code_returns_to_login_with_error() {
    let (mut state, login) = qr_started();
    progress(&mut state, login, QrLoginProgress::QrScanned);
    let _ = state.update(Message::CheckCodeChanged("00".to_owned()));
    let _ = state.update(Message::Submit);
    let _ = sent(&mut state);
    state.on_event(&Event::Error {
        area: Area::Session,
        request: Some(login),
        kind: ErrorKind::Other(QR_LOGIN_WRONG_CHECK_CODE.to_owned()),
    });
    assert_eq!(state.step, Step::Login);
    assert_eq!(
        state.error,
        Some(ErrorKind::Other(QR_LOGIN_WRONG_CHECK_CODE.to_owned()))
    );
    assert_eq!(state.pending, None);
}

#[test]
fn qr_code_too_long_cancels_the_login() {
    let (mut state, login) = qr_started();
    progress(
        &mut state,
        login,
        QrLoginProgress::QrReady {
            data: vec![0; 4000],
        },
    );
    assert_eq!(state.step, Step::Login);
    assert_eq!(
        state.error,
        Some(ErrorKind::Other(QR_LOGIN_INVALID_CODE.to_owned()))
    );
    match sent(&mut state) {
        Command::Session(SessionCmd::CancelLogin { login: cancelled }) => {
            assert_eq!(cancelled, login);
        }
        other => panic!("expected a cancel, got {other:?}"),
    }
}

#[test]
fn qr_single_digit_check_code_sends_nothing() {
    let (mut state, login) = qr_started();
    progress(&mut state, login, QrLoginProgress::QrScanned);
    let _ = state.update(Message::CheckCodeChanged("7".to_owned()));
    let _ = state.update(Message::Submit);
    assert!(state.take_outbox().is_empty());
    assert_eq!(state.step, Step::Qr(QrStage::Scanned));
}

#[test]
fn qr_check_code_with_leading_zero_is_seven() {
    let (mut state, login) = qr_started();
    progress(&mut state, login, QrLoginProgress::QrScanned);
    let _ = state.update(Message::CheckCodeChanged("07".to_owned()));
    let _ = state.update(Message::Submit);
    match sent(&mut state) {
        Command::Session(SessionCmd::QrLoginCheckCode { code, .. }) => assert_eq!(code, 7),
        other => panic!("expected a check code, got {other:?}"),
    }
}

#[test]
fn qr_check_code_is_sent_once() {
    let (mut state, login) = qr_started();
    progress(&mut state, login, QrLoginProgress::QrScanned);
    let _ = state.update(Message::CheckCodeChanged("42".to_owned()));
    let _ = state.update(Message::Submit);
    let _ = state.update(Message::Submit);
    assert_eq!(state.take_outbox().len(), 1);
    assert_eq!(state.step, Step::Qr(QrStage::Checking));
}

#[test]
fn qr_ready_after_scanned_is_ignored() {
    let (mut state, login) = qr_started();
    progress(&mut state, login, QrLoginProgress::QrScanned);
    progress(
        &mut state,
        login,
        QrLoginProgress::QrReady {
            data: b"https://example.org/qr".to_vec(),
        },
    );
    assert_eq!(state.step, Step::Qr(QrStage::Scanned));
    assert!(state.qr.is_none());
}

#[test]
fn qr_show_check_code_changes_nothing() {
    let (mut state, login) = qr_started();
    progress(
        &mut state,
        login,
        QrLoginProgress::ShowCheckCode { code: 42 },
    );
    assert_eq!(state.step, Step::Qr(QrStage::Starting));
    assert!(state.take_outbox().is_empty());
}

#[test]
fn qr_cancel_is_sent_once() {
    let (mut state, login) = qr_started();
    let _ = state.update(Message::CancelBrowser);
    let _ = state.update(Message::CancelBrowser);
    let outbox = state.take_outbox();
    assert_eq!(outbox.len(), 1, "{outbox:?}");
    assert!(
        matches!(
            &outbox[0],
            Command::Session(SessionCmd::CancelLogin { login: sent_login }) if *sent_login == login
        ),
        "{outbox:?}"
    );
    assert_eq!(state.step, Step::Qr(QrStage::Cancelling));
}

#[test]
fn qr_logged_in_after_cancel_is_taken() {
    let (mut state, login) = qr_started();
    let _ = state.update(Message::CancelBrowser);
    progress(
        &mut state,
        login,
        QrLoginProgress::QrReady {
            data: b"https://example.org/qr".to_vec(),
        },
    );
    assert_eq!(state.step, Step::Qr(QrStage::Cancelling));
    state.on_event(&Event::Session(SessionEvt::LoggedIn {
        request: login,
        account: account(),
    }));
    assert_eq!(state.take_outcome(), Some(Outcome::SignedIn(account())));
}

#[test]
fn qr_logged_out_cancels_the_running_sign_in() {
    let (mut state, login) = qr_started();
    state.on_event(&Event::Session(SessionEvt::LoggedOut { request: None }));
    let outbox = state.take_outbox();
    assert!(
        outbox.iter().any(|command| matches!(
            command,
            Command::Session(SessionCmd::CancelLogin { login: sent_login }) if *sent_login == login
        )),
        "{outbox:?}"
    );
}

#[test]
fn qr_soft_logout_cancels_the_running_sign_in() {
    let (mut state, login) = qr_started();
    state.on_event(&Event::Session(SessionEvt::SoftLogout {
        request: None,
        account: account(),
        oidc: false,
    }));
    let outbox = state.take_outbox();
    assert!(
        outbox.iter().any(|command| matches!(
            command,
            Command::Session(SessionCmd::CancelLogin { login: sent_login }) if *sent_login == login
        )),
        "{outbox:?}"
    );
    assert_eq!(
        state.step,
        Step::SoftLogout {
            account: account(),
            oidc: false
        }
    );
}

#[test]
fn check_code_is_redacted_in_debug() {
    let shown = format!("{:?}", Message::CheckCodeChanged("42".to_owned()));
    assert!(!shown.contains("42"), "{shown}");
}

#[test]
fn qr_logged_in_signs_in() {
    let (mut state, login) = qr_started();
    state.on_event(&Event::Session(SessionEvt::LoggedIn {
        request: login,
        account: account(),
    }));
    assert_eq!(state.take_outcome(), Some(Outcome::SignedIn(account())));
}
