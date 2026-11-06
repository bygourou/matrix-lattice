//! The auth views: restoring, the login form, the server picker, the browser wait and the
//! re-auth page. Colours, spacing and sizes come from the active tokens ([`theme::active`]),
//! read once per frame.

use std::sync::Arc;

use iced::widget::{column, container, row, text};
use iced::{Color, Element, Length};
use lattice_core::api::ErrorKind;
use lattice_core::api::session::{Account, Password, ServerInfo, SsoProvider};

use super::{Message, Method, Picker, State, Step, methods};
use crate::t;
use crate::theme::{self, Tokens};
use crate::widgets::button;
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

/// The error of a failed attempt. `reauth` picks the wording for a wrong password.
fn error_text(kind: &ErrorKind, reauth: bool) -> String {
    match kind {
        ErrorKind::Auth if reauth => t!("auth-error-password"),
        ErrorKind::Auth => t!("auth-error-credentials"),
        ErrorKind::Network => t!("auth-error-network"),
        ErrorKind::RateLimited { .. } => t!("auth-error-rate-limit"),
        _ => t!("auth-error-other"),
    }
}

/// The error line of `kind`, in the critical colour; nothing when there is no error.
fn error_line<'a>(
    tokens: &Tokens,
    error: Option<&ErrorKind>,
    reauth: bool,
) -> Option<Element<'a, Message>> {
    error.map(|kind| {
        line(
            tokens,
            tokens.colors.text_critical_primary,
            error_text(kind, reauth),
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
    items.extend(error_line(tokens, state.error.as_ref(), false));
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
        return vec![continue_button.into()];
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
    items.extend(error_line(tokens, picker.error.as_ref(), false));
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
    items.extend(error_line(tokens, state.error.as_ref(), true));
    items.push(button::primary(&t!("auth-sign-in"), ready.then_some(Message::Submit)).into());
    column(items).spacing(tokens.space.x4).into()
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
}
