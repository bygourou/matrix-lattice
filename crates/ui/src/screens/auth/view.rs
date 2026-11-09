//! The auth views: restoring, the login form, the server picker, the browser wait, the re-auth
//! page, and the create-account and password-reset forms. Colours, spacing and sizes come from
//! the active tokens ([`theme::active`]), read once per frame.

use std::sync::Arc;

use iced::widget::{column, container, row, text};
use iced::{Color, Element, Length};
use lattice_core::api::ErrorKind;
use lattice_core::api::session::{
    Account, Password, RegisterRefusal, RegisterStage, ServerInfo, SsoProvider,
};

use super::forgot::{ForgotStage, forgot_offered};
use super::register::sign_up_offered;
use super::{Message, Method, Picker, State, Step, methods};
use crate::t;
use crate::theme::{self, Tokens};
use crate::widgets::button;
use crate::widgets::checkbox::checkbox;
use crate::widgets::spinner::spinner_static;
use crate::widgets::text_field::{TextField, text_field};

/// Renders the screen.
pub fn view(state: &State) -> Element<'_, Message> {
    let tokens: Arc<Tokens> = theme::active();
    let body: Element<'_, Message> = match &state.step {
        Step::Restoring => restoring(&tokens),
        Step::Login => match &state.picker {
            Some(picker) => picker_view(picker, &tokens),
            None => login(state, &tokens),
        },
        Step::Browser { url } => browser(url.as_deref(), &tokens),
        Step::SoftLogout { account } => soft_logout(state, account, &tokens),
        Step::Register => register_form(state, &tokens),
        Step::RegisterStage(stage) => stage_view(state, stage, &tokens),
        Step::Forgot(stage) => forgot_view(state, stage, &tokens),
    };
    let canvas = tokens.colors.bg_canvas_default;
    container(body)
        .padding(tokens.space.x4)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(canvas.into()),
            ..container::Style::default()
        })
        .into()
}

/// A heading at the heading size, in the primary colour.
fn heading<'a>(tokens: &Tokens, content: String) -> Element<'a, Message> {
    text(content)
        .size(tokens.font.size_heading_md)
        .color(tokens.colors.text_primary)
        .into()
}

/// One line of text in `color`, at the body size.
fn line<'a>(tokens: &Tokens, color: Color, content: impl Into<String>) -> Element<'a, Message> {
    text(content.into())
        .size(tokens.font.size_root)
        .color(color)
        .into()
}

/// The spinner with the "checking the server" text, while a check runs.
fn checking<'a>(tokens: &Tokens) -> Element<'a, Message> {
    row![
        spinner_static(tokens.space.x4),
        line(tokens, tokens.colors.text_secondary, t!("auth-checking")),
    ]
    .spacing(tokens.space.x2)
    .into()
}

/// The password field of the login and re-auth forms; Enter submits.
fn password_field<'a>(password: &str) -> TextField<'a, Message> {
    let label = t!("auth-password");
    text_field(Some(label.as_str()), password, "", |text| {
        Message::PasswordChanged(Password(text))
    })
    .secure()
    .on_submit(Message::Submit)
}

/// The form an error is shown on. It picks the wording of a wrong credential: the login form
/// names the username and password, the re-auth page the password, and the create-account and
/// reset forms say something went wrong.
#[derive(Clone, Copy)]
enum Form {
    Login,
    Reauth,
    Account,
}

/// The error of a failed attempt on `form`.
fn error_text(kind: &ErrorKind, form: Form) -> String {
    match (kind, form) {
        (ErrorKind::Auth, Form::Reauth) => t!("auth-error-password"),
        (ErrorKind::Auth, Form::Login) => t!("auth-error-credentials"),
        (ErrorKind::Network, _) => t!("auth-error-network"),
        (ErrorKind::RateLimited { .. }, _) => t!("auth-error-rate-limit"),
        _ => t!("auth-error-other"),
    }
}

/// The error line of `kind` on `form`, in the critical colour; nothing when there is no error.
fn error_line<'a>(
    tokens: &Tokens,
    error: Option<&ErrorKind>,
    form: Form,
) -> Option<Element<'a, Message>> {
    error.map(|kind| {
        line(
            tokens,
            tokens.colors.text_critical_primary,
            error_text(kind, form),
        )
    })
}

/// The page while the saved session is looked up.
fn restoring<'a>(tokens: &Tokens) -> Element<'a, Message> {
    column![
        spinner_static(tokens.space.x4),
        line(tokens, tokens.colors.text_secondary, t!("auth-restoring")),
    ]
    .spacing(tokens.space.x4)
    .into()
}

/// The login form: the homeserver with Edit, then the methods the server offers.
fn login<'a>(state: &'a State, tokens: &Tokens) -> Element<'a, Message> {
    let colors = &tokens.colors;
    let busy = state.pending.is_some();
    let homeserver = state
        .info
        .as_ref()
        .map(|info| info.homeserver_url.clone())
        .unwrap_or_default();
    let edit: Element<'a, Message> =
        button::link(&t!("auth-edit"), (!busy).then_some(Message::OpenPicker)).into();
    let mut items: Vec<Element<'a, Message>> = vec![
        heading(tokens, t!("auth-title")),
        row![
            column![
                line(tokens, colors.text_secondary, t!("auth-homeserver")),
                line(tokens, colors.text_primary, homeserver),
            ]
            .spacing(tokens.space.x1)
            .width(Length::Fill),
            edit,
        ]
        .spacing(tokens.space.x4)
        .into(),
    ];
    match &state.info {
        Some(info) => items.extend(methods_view(state, info, tokens)),
        None if busy => items.push(checking(tokens)),
        None => {}
    }
    items.extend(error_line(tokens, state.error.as_ref(), Form::Login));
    column(items).spacing(tokens.space.x4).into()
}

/// The controls of the methods `info` offers: OIDC alone, or the password form and the SSO
/// buttons.
fn methods_view<'a>(
    state: &'a State,
    info: &ServerInfo,
    tokens: &Tokens,
) -> Vec<Element<'a, Message>> {
    let busy = state.pending.is_some();
    let offered = methods(info);
    if offered.is_empty() {
        return vec![line(
            tokens,
            tokens.colors.text_secondary,
            t!("auth-no-flows"),
        )];
    }
    if offered.contains(&Method::Oidc) {
        let continue_button =
            button::primary(&t!("auth-continue"), (!busy).then_some(Message::Oidc));
        let mut buttons: Vec<Element<'a, Message>> = vec![continue_button.into()];
        // The provider's page offers the sign-up too: it goes through the same browser login.
        if sign_up_offered(info) {
            let create: Element<'a, Message> = button::secondary(
                &t!("w11-auth-create-account"),
                (!busy).then_some(Message::Oidc),
            )
            .into();
            buttons.push(create);
        }
        return buttons;
    }
    let mut items: Vec<Element<'a, Message>> = Vec::new();
    if offered.contains(&Method::Password) {
        let username_label = t!("auth-username");
        let username = text_field(
            Some(username_label.as_str()),
            &state.username,
            "",
            Message::UsernameChanged,
        )
        .on_submit(Message::Submit);
        let password = password_field(&state.password);
        let ready = !busy && !state.username.trim().is_empty() && !state.password.trim().is_empty();
        items.push(username.into());
        items.push(password.into());
        items.push(button::primary(&t!("auth-sign-in"), ready.then_some(Message::Submit)).into());
        if forgot_offered(info) {
            items.push(
                button::link(
                    &t!("w11-auth-forgot-password"),
                    (!busy).then_some(Message::OpenForgot),
                )
                .into(),
            );
        }
        if sign_up_offered(info) {
            items.push(
                button::link(
                    &t!("w11-auth-create-account"),
                    (!busy).then_some(Message::OpenRegister),
                )
                .into(),
            );
        }
    }
    for method in offered {
        if let Method::Sso(provider) = method {
            let (label, provider_id) = match provider {
                Some(provider) => (continue_with(&provider), Some(provider.id)),
                None => (t!("auth-sso-button"), None),
            };
            items.push(
                button::secondary(&label, (!busy).then_some(Message::Sso(provider_id))).into(),
            );
        }
    }
    items
}

/// The label of the button of an SSO `provider`: "Continue with GitHub".
fn continue_with(provider: &SsoProvider) -> String {
    t!("auth-continue-with", name = provider.name.as_str())
}

/// The server picker over the login form: a server name, Cancel and Continue.
fn picker_view<'a>(picker: &'a Picker, tokens: &Tokens) -> Element<'a, Message> {
    let busy = picker.request.is_some();
    let blank = picker.server.trim().is_empty();
    let label = t!("auth-picker-label");
    let field = text_field(
        Some(label.as_str()),
        &picker.server,
        "",
        Message::PickerChanged,
    )
    .on_submit(Message::PickerSubmit);
    let actions = row![
        button::secondary(&t!("auth-cancel"), Some(Message::PickerCancel)),
        button::primary(
            &t!("auth-continue"),
            (!busy && !blank).then_some(Message::PickerSubmit),
        ),
    ]
    .spacing(tokens.space.x4);
    let mut items: Vec<Element<'a, Message>> = vec![
        heading(tokens, t!("auth-picker-title")),
        line(tokens, tokens.colors.text_secondary, t!("auth-picker-hint")),
        field.width(Length::Fill).into(),
    ];
    if busy {
        items.push(checking(tokens));
    }
    items.extend(error_line(tokens, picker.error.as_ref(), Form::Login));
    items.push(actions.into());
    column(items).spacing(tokens.space.x4).into()
}

/// The browser wait, or, when the browser did not open, the URL to copy by hand. Cancel
/// stops the login either way.
fn browser<'a>(url: Option<&str>, tokens: &Tokens) -> Element<'a, Message> {
    let mut items: Vec<Element<'a, Message>> = match url {
        None => vec![
            heading(tokens, t!("auth-browser-title")),
            line(
                tokens,
                tokens.colors.text_secondary,
                t!("auth-browser-body"),
            ),
            spinner_static(tokens.space.x4),
        ],
        Some(url) => vec![
            heading(tokens, t!("auth-browser-failed-title")),
            line(
                tokens,
                tokens.colors.text_secondary,
                t!("auth-browser-failed-body"),
            ),
            line(tokens, tokens.colors.text_primary, url.to_owned()),
            button::secondary(&t!("auth-copy-link"), Some(Message::CopyUrl)).into(),
        ],
    };
    items.push(button::tertiary(&t!("auth-cancel"), Some(Message::CancelBrowser)).into());
    column(items).spacing(tokens.space.x4).into()
}

/// The re-auth page after a soft logout: the account, the password, Sign in.
fn soft_logout<'a>(state: &'a State, account: &Account, tokens: &Tokens) -> Element<'a, Message> {
    let busy = state.pending.is_some();
    let ready = !busy && !state.password.trim().is_empty();
    let field = password_field(&state.password);
    let mut items: Vec<Element<'a, Message>> = vec![
        heading(tokens, t!("auth-soft-logout-title")),
        line(
            tokens,
            tokens.colors.text_secondary,
            t!("auth-soft-logout-intro"),
        ),
        line(
            tokens,
            tokens.colors.text_primary,
            t!("auth-signed-in-as", user = account.user_id.as_str()),
        ),
        field.width(Length::Fill).into(),
    ];
    items.extend(error_line(tokens, state.error.as_ref(), Form::Reauth));
    items.push(button::primary(&t!("auth-sign-in"), ready.then_some(Message::Submit)).into());
    column(items).spacing(tokens.space.x4).into()
}

/// The text of a refusal of a registration or a password reset.
fn refusal_text(reason: &RegisterRefusal) -> String {
    match reason {
        RegisterRefusal::UserInUse => t!("w11-auth-refused-user-in-use"),
        RegisterRefusal::InvalidUsername => t!("w11-auth-refused-invalid-username"),
        RegisterRefusal::WeakPassword => t!("w11-auth-refused-weak-password"),
        RegisterRefusal::Exclusive => t!("w11-auth-refused-exclusive"),
        RegisterRefusal::Disabled => t!("w11-auth-refused-disabled"),
        RegisterRefusal::EmailInUse => t!("w11-auth-refused-email-in-use"),
        RegisterRefusal::EmailNotFound => t!("w11-auth-refused-email-not-found"),
        RegisterRefusal::NotConfirmed => t!("w11-auth-refused-not-confirmed"),
        RegisterRefusal::Other => t!("w11-auth-refused-other"),
    }
}

/// The refusal line, in the critical colour; nothing when the server did not refuse.
fn refusal_line<'a>(
    tokens: &Tokens,
    refusal: Option<&RegisterRefusal>,
) -> Option<Element<'a, Message>> {
    refusal.map(|reason| {
        line(
            tokens,
            tokens.colors.text_critical_primary,
            refusal_text(reason),
        )
    })
}

/// The spinner with "Working…", while a request runs on a registration or reset page.
fn working<'a>(tokens: &Tokens) -> Element<'a, Message> {
    row![
        spinner_static(tokens.space.x4),
        line(tokens, tokens.colors.text_secondary, t!("w11-auth-working")),
    ]
    .spacing(tokens.space.x2)
    .into()
}

/// The repeat of the password: it shows the mismatch once something is typed in it.
fn confirm_field<'a>(state: &'a State) -> TextField<'a, Message> {
    let label = t!("w11-auth-confirm-password");
    let field = text_field(Some(label.as_str()), &state.confirm, "", |confirm| {
        Message::ConfirmChanged(Password(confirm))
    })
    .secure()
    .on_submit(Message::Submit);
    if state.confirm.is_empty() || state.passwords_match() {
        field
    } else {
        field.error(&t!("w11-auth-passwords-mismatch"))
    }
}

/// The create-account form: username, password and its repeat, then Create account and Go back.
fn register_form<'a>(state: &'a State, tokens: &Tokens) -> Element<'a, Message> {
    let busy = state.pending.is_some();
    let username_label = t!("auth-username");
    let username = text_field(
        Some(username_label.as_str()),
        &state.username,
        "",
        Message::UsernameChanged,
    )
    .on_submit(Message::Submit);
    let ready = !busy
        && !state.username.trim().is_empty()
        && !state.password.trim().is_empty()
        && state.passwords_match();
    let mut items: Vec<Element<'a, Message>> = vec![
        heading(tokens, t!("w11-auth-create-account")),
        username.width(Length::Fill).into(),
        password_field(&state.password).width(Length::Fill).into(),
        confirm_field(state).width(Length::Fill).into(),
    ];
    items.extend(refusal_line(tokens, state.refusal.as_ref()));
    items.extend(error_line(tokens, state.error.as_ref(), Form::Account));
    if busy {
        items.push(working(tokens));
    }
    items.push(
        button::primary(
            &t!("w11-auth-create-account"),
            ready.then_some(Message::Submit),
        )
        .into(),
    );
    items.push(button::tertiary(&t!("w11-auth-back"), (!busy).then_some(Message::Back)).into());
    column(items).spacing(tokens.space.x4).into()
}

/// A registration stage the server asks for: its screen, the refusal and the errors, Go back.
fn stage_view<'a>(
    state: &'a State,
    stage: &'a RegisterStage,
    tokens: &Tokens,
) -> Element<'a, Message> {
    let busy = state.pending.is_some();
    let mut items = stage_body(state, stage, tokens, busy);
    items.extend(refusal_line(tokens, state.refusal.as_ref()));
    items.extend(error_line(tokens, state.error.as_ref(), Form::Account));
    if busy {
        items.push(working(tokens));
    }
    items.push(button::tertiary(&t!("w11-auth-back"), (!busy).then_some(Message::Back)).into());
    column(items).spacing(tokens.space.x4).into()
}

/// The content of one registration stage.
fn stage_body<'a>(
    state: &'a State,
    stage: &'a RegisterStage,
    tokens: &Tokens,
    busy: bool,
) -> Vec<Element<'a, Message>> {
    let secondary = tokens.colors.text_secondary;
    match stage {
        RegisterStage::Terms { policies } => {
            let mut items: Vec<Element<'a, Message>> = vec![
                heading(tokens, t!("w11-auth-terms-title")),
                line(tokens, secondary, t!("w11-auth-terms-intro")),
            ];
            for policy in policies {
                items.push(
                    button::link(&policy.name, Some(Message::OpenLink(policy.url.clone()))).into(),
                );
            }
            items.push(
                button::primary(&t!("w11-auth-accept"), (!busy).then_some(Message::Submit)).into(),
            );
            items
        }
        RegisterStage::Email => {
            let label = t!("w11-auth-email");
            let field = text_field(
                Some(label.as_str()),
                &state.email,
                "",
                Message::EmailChanged,
            )
            .on_submit(Message::Submit);
            let ready = !busy && !state.email.trim().is_empty();
            vec![
                heading(tokens, t!("w11-auth-email-stage-title")),
                field.width(Length::Fill).into(),
                button::primary(&t!("auth-continue"), ready.then_some(Message::Submit)).into(),
            ]
        }
        RegisterStage::EmailSent { email } => vec![
            heading(tokens, t!("w11-auth-email-sent-title")),
            line(
                tokens,
                secondary,
                t!("w11-auth-email-sent-body", email = email.as_str()),
            ),
            button::primary(
                &t!("w11-auth-email-verified"),
                (!busy).then_some(Message::Submit),
            )
            .into(),
            button::link(
                &t!("w11-auth-resend"),
                (!busy).then_some(Message::ResendEmail),
            )
            .into(),
        ],
        RegisterStage::Token => {
            let label = t!("w11-auth-token-title");
            let field = text_field(
                Some(label.as_str()),
                &state.token,
                "",
                Message::TokenChanged,
            )
            .on_submit(Message::Submit);
            let ready = !busy && !state.token.trim().is_empty();
            vec![
                heading(tokens, t!("w11-auth-token-title")),
                line(tokens, secondary, t!("w11-auth-token-prompt")),
                field.width(Length::Fill).into(),
                button::primary(&t!("auth-continue"), ready.then_some(Message::Submit)).into(),
            ]
        }
        RegisterStage::Captcha { fallback_url } => vec![
            heading(tokens, t!("w11-auth-captcha-title")),
            line(tokens, secondary, t!("w11-auth-captcha-body")),
            button::secondary(
                &t!("w11-auth-captcha-start"),
                Some(Message::OpenLink(fallback_url.clone())),
            )
            .into(),
            button::primary(&t!("auth-continue"), (!busy).then_some(Message::Submit)).into(),
        ],
        RegisterStage::Unsupported => vec![
            heading(tokens, t!("w11-auth-unsupported-title")),
            line(tokens, secondary, t!("w11-auth-unsupported-body")),
        ],
    }
}

/// The password reset at step `stage`, with the refusal and the errors of the step.
fn forgot_view<'a>(state: &'a State, stage: &ForgotStage, tokens: &Tokens) -> Element<'a, Message> {
    let busy = state.pending.is_some();
    let mut items = forgot_body(state, stage, tokens, busy);
    items.extend(refusal_line(tokens, state.refusal.as_ref()));
    items.extend(error_line(tokens, state.error.as_ref(), Form::Account));
    if busy {
        items.push(working(tokens));
    }
    if *stage != ForgotStage::Done {
        items.push(button::tertiary(&t!("w11-auth-back"), (!busy).then_some(Message::Back)).into());
    }
    column(items).spacing(tokens.space.x4).into()
}

/// The content of one step of the password reset.
fn forgot_body<'a>(
    state: &'a State,
    stage: &ForgotStage,
    tokens: &Tokens,
    busy: bool,
) -> Vec<Element<'a, Message>> {
    let secondary = tokens.colors.text_secondary;
    match stage {
        ForgotStage::Email => {
            let title = if state.refusal == Some(RegisterRefusal::EmailNotFound) {
                t!("w11-auth-reset-email-not-found-title")
            } else {
                t!("w11-auth-reset-title")
            };
            let homeserver = state.server().unwrap_or_default();
            let label = t!("w11-auth-email");
            let field = text_field(
                Some(label.as_str()),
                &state.email,
                "",
                Message::EmailChanged,
            )
            .on_submit(Message::Submit);
            let ready = !busy && !state.email.trim().is_empty();
            vec![
                heading(tokens, title),
                line(
                    tokens,
                    secondary,
                    t!("w11-auth-reset-intro", homeserver = homeserver.as_str()),
                ),
                field.width(Length::Fill).into(),
                button::primary(&t!("w11-auth-reset-send"), ready.then_some(Message::Submit))
                    .into(),
            ]
        }
        ForgotStage::EmailSent => vec![
            heading(tokens, t!("w11-auth-reset-sent-title")),
            line(
                tokens,
                secondary,
                t!("w11-auth-reset-sent-body", email = state.email.as_str()),
            ),
            button::primary(
                &t!("w11-auth-email-verified"),
                (!busy).then_some(Message::Submit),
            )
            .into(),
        ],
        ForgotStage::Reset => {
            let label = t!("w11-auth-reset-new-password");
            let password = text_field(Some(label.as_str()), &state.password, "", |text| {
                Message::PasswordChanged(Password(text))
            })
            .secure()
            .on_submit(Message::Submit);
            let ready = !busy && !state.password.trim().is_empty() && state.passwords_match();
            vec![
                heading(tokens, t!("w11-auth-reset-new-title")),
                password.width(Length::Fill).into(),
                confirm_field(state).width(Length::Fill).into(),
                checkbox(
                    t!("w11-auth-reset-logout-devices"),
                    state.logout_devices,
                    (!busy).then_some(Message::LogoutDevicesChanged),
                ),
                button::primary(
                    &t!("w11-auth-reset-submit"),
                    ready.then_some(Message::Submit),
                )
                .into(),
            ]
        }
        ForgotStage::Done => vec![
            heading(tokens, t!("w11-auth-reset-done-title")),
            button::primary(&t!("w11-auth-reset-return"), Some(Message::Back)).into(),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continue_with_names_the_provider() {
        let provider = SsoProvider {
            id: "github".to_owned(),
            name: "GitHub".to_owned(),
        };
        assert_eq!(continue_with(&provider), "Continue with GitHub");
    }

    #[test]
    fn account_forms_do_not_blame_the_password() {
        assert_eq!(
            error_text(&ErrorKind::Auth, Form::Account),
            t!("auth-error-other")
        );
        assert_eq!(
            error_text(&ErrorKind::Auth, Form::Login),
            t!("auth-error-credentials")
        );
    }
}
