//! The server-info view: the address field, the Continue button and the status of the last
//! check. Spacing and sizes are constants here until the Tokens wiring (a later W5 task)
//! reads them from the active theme.

use iced::widget::{button, column, container, row, text, text_input};
use iced::{Element, Length};
use lattice_core::api::ErrorKind;
use lattice_core::api::session::{LoginFlow, ServerInfo};

use super::{Message, State, Status};
use crate::t;

/// Gap between the blocks of the screen.
const SPACING: f32 = 16.0;
/// Gap between the lines of a list.
const LINE_SPACING: f32 = 4.0;
/// Indent of the items under a login flow.
const INDENT: f32 = 16.0;
/// Title size.
const TITLE_SIZE: f32 = 24.0;
/// Body text size.
const TEXT_SIZE: f32 = 16.0;
/// Newest spec versions listed; the older ones are counted as "and N more".
const VERSIONS_SHOWN: usize = 6;

/// Renders the screen.
pub fn view(state: &State) -> Element<'_, Message> {
    let loading = matches!(state.status, Status::Loading { .. });
    let blank = state.server.trim().is_empty();

    let placeholder = t!("w5-server-info-placeholder");
    let field = text_input(&placeholder, &state.server)
        .on_input(Message::ServerChanged)
        .on_submit(Message::Submit);
    let continue_button = button(text(t!("w5-server-info-continue")).size(TEXT_SIZE))
        .on_press_maybe((!loading && !blank).then_some(Message::Submit));

    let body: Element<'_, Message> = match &state.status {
        Status::Idle => line(t!("w5-server-info-hint")),
        Status::Loading { .. } => line(t!("w5-server-info-checking")),
        Status::Failed(kind) => line(failure(kind)),
        Status::Loaded(info) => loaded(info),
    };

    column![
        text(t!("w5-server-info-title")).size(TITLE_SIZE),
        row![field.width(Length::Fill), continue_button].spacing(SPACING),
        body,
    ]
    .spacing(SPACING)
    .padding(SPACING)
    .into()
}

/// One line of body text.
fn line<'a>(content: impl Into<String>) -> Element<'a, Message> {
    text(content.into()).size(TEXT_SIZE).into()
}

/// The text of a failed check: a network failure gets its own message.
fn failure(kind: &ErrorKind) -> String {
    match kind {
        ErrorKind::Network => t!("w5-server-info-error-network"),
        _ => t!("w5-server-info-error-other"),
    }
}

/// What a homeserver answered: URL, spec versions and login flows.
fn loaded(info: &ServerInfo) -> Element<'_, Message> {
    let mut items: Vec<Element<'_, Message>> = vec![
        line(format!(
            "{}: {}",
            t!("w5-server-info-homeserver"),
            info.homeserver_url
        )),
        line(versions(&info.versions)),
        line(t!("w5-server-info-login-flows")),
    ];
    if info.login_flows.is_empty() {
        items.push(line(t!("w5-server-info-flows-none")));
    }
    items.extend(info.login_flows.iter().map(flow));
    column(items).spacing(LINE_SPACING).into()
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
fn flow(flow: &LoginFlow) -> Element<'_, Message> {
    match flow {
        LoginFlow::Password => line(t!("w5-server-info-flow-password")),
        LoginFlow::Token => line(t!("w5-server-info-flow-token")),
        LoginFlow::Other(name) => line(name.clone()),
        LoginFlow::Sso { providers } => {
            let names: Vec<Element<'_, Message>> = if providers.is_empty() {
                vec![line(t!("w5-server-info-sso-none"))]
            } else {
                providers
                    .iter()
                    .map(|provider| line(provider.name.clone()))
                    .collect()
            };
            column![
                line(t!("w5-server-info-flow-sso")),
                container(column(names).spacing(LINE_SPACING)).padding([0.0, INDENT]),
            ]
            .spacing(LINE_SPACING)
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
