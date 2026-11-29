//! The server-info view: the address field, the Continue button and the status of the last
//! check. Colours, spacing and sizes come from the active tokens ([`theme::active`]), read
//! once per frame.

use std::sync::Arc;

use crate::theme::fonts::text;
use iced::widget::{column, container, row};
use iced::{Color, Element, Length};
use lattice_core::api::ErrorKind;
use lattice_core::api::session::{LoginFlow, ServerInfo};

use super::{Message, State, Status};
use crate::t;
use crate::theme::{self, Tokens};
use crate::widgets::button;
use crate::widgets::text_field::text_field;

/// Newest spec versions listed; the older ones are counted as "and N more".
const VERSIONS_SHOWN: usize = 6;

/// Renders the screen.
pub fn view(state: &State) -> Element<'_, Message> {
    let tokens: Arc<Tokens> = theme::active();
    let colors = &tokens.colors;
    let loading = matches!(state.status, Status::Loading { .. });
    let blank = state.server.trim().is_empty();

    let placeholder = t!("w5-server-info-placeholder");
    let field = text_field(None, &state.server, &placeholder, Message::ServerChanged)
        .on_submit(Message::Submit);
    let continue_button = button::primary(
        &t!("w5-server-info-continue"),
        (!loading && !blank).then_some(Message::Submit),
    );

    let body: Element<'_, Message> = match &state.status {
        Status::Idle => line(&tokens, colors.text_secondary, t!("w5-server-info-hint")),
        Status::Loading { .. } => line(
            &tokens,
            colors.text_secondary,
            t!("w5-server-info-checking"),
        ),
        Status::Failed(kind) => line(&tokens, colors.text_critical_primary, failure(kind)),
        Status::Loaded(info) => loaded(info, &tokens),
    };

    let canvas = colors.bg_canvas_default;
    let screen = column![
        text(t!("w5-server-info-title"))
            .size(tokens.font.size_heading_md)
            .color(colors.text_primary),
        row![field.width(Length::Fill), continue_button].spacing(tokens.space.x4),
        body,
    ]
    .spacing(tokens.space.x4);
    container(screen)
        .padding(tokens.space.x4)
        .style(move |_| container::Style {
            background: Some(canvas.into()),
            ..container::Style::default()
        })
        .into()
}

/// One line of text in `color`, at the body size.
fn line<'a>(tokens: &Tokens, color: Color, content: impl Into<String>) -> Element<'a, Message> {
    text(content.into())
        .size(tokens.font.size_root)
        .color(color)
        .into()
}

/// The text of a failed check: a network failure gets its own message.
fn failure(kind: &ErrorKind) -> String {
    match kind {
        ErrorKind::Network => t!("w5-server-info-error-network"),
        _ => t!("w5-server-info-error-other"),
    }
}

/// What a homeserver answered: URL, spec versions and login flows.
fn loaded<'a>(info: &'a ServerInfo, tokens: &Tokens) -> Element<'a, Message> {
    let primary = tokens.colors.text_primary;
    let mut items: Vec<Element<'a, Message>> = vec![
        line(
            tokens,
            primary,
            format!(
                "{}: {}",
                t!("w5-server-info-homeserver"),
                info.homeserver_url
            ),
        ),
        line(tokens, primary, versions(&info.versions)),
        line(tokens, primary, t!("w5-server-info-login-flows")),
    ];
    if info.login_flows.is_empty() {
        items.push(line(tokens, primary, t!("w5-server-info-flows-none")));
    }
    items.extend(info.login_flows.iter().map(|item| flow(item, tokens)));
    column(items).spacing(tokens.space.x1).into()
}

/// The spec versions, newest last, with the older ones counted as "and N more".
fn versions(versions: &[String]) -> String {
    if versions.is_empty() {
        return t!("w5-server-info-versions-none");
    }
    let hidden = versions.len().saturating_sub(VERSIONS_SHOWN);
    let shown = versions
        .iter()
        .skip(hidden)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    let heading = t!("w5-server-info-versions");
    if hidden == 0 {
        format!("{heading} {shown}")
    } else {
        format!(
            "{heading} {shown} {} {hidden} {}",
            t!("w5-server-info-and"),
            t!("w5-server-info-more")
        )
    }
}

/// One login flow. SSO lists its identity providers under it.
fn flow<'a>(flow: &'a LoginFlow, tokens: &Tokens) -> Element<'a, Message> {
    let primary = tokens.colors.text_primary;
    match flow {
        LoginFlow::Password => line(tokens, primary, t!("w5-server-info-flow-password")),
        LoginFlow::Token => line(tokens, primary, t!("w5-server-info-flow-token")),
        LoginFlow::Other(name) => line(tokens, primary, name.clone()),
        LoginFlow::Sso { providers } => {
            let names: Vec<Element<'a, Message>> = if providers.is_empty() {
                vec![line(tokens, primary, t!("w5-server-info-sso-none"))]
            } else {
                providers
                    .iter()
                    .map(|provider| line(tokens, primary, provider.name.clone()))
                    .collect()
            };
            column![
                line(tokens, primary, t!("w5-server-info-flow-sso")),
                container(column(names).spacing(tokens.space.x1)).padding([0.0, tokens.space.x4]),
            ]
            .spacing(tokens.space.x1)
            .into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::versions;

    #[test]
    fn versions_truncates_to_six_with_and_n_more() {
        let all: Vec<String> = (1..=20).map(|minor| format!("v1.{minor}")).collect();
        let text = versions(&all);
        assert!(
            text.ends_with("v1.15, v1.16, v1.17, v1.18, v1.19, v1.20 and 14 more"),
            "{text}"
        );
        assert!(!text.contains("v1.14"), "{text}");
    }

    #[test]
    fn few_versions_are_listed_without_a_count() {
        let text = versions(&["v1.10".to_owned(), "v1.11".to_owned()]);
        assert!(text.ends_with("v1.10, v1.11"), "{text}");
        assert!(!text.contains("more"), "{text}");
    }
}
