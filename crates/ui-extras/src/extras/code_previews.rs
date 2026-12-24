//! The Code link previews settings page: the built-in GitHub and GitLab hosts, the user-added
//! GitLab hosts, and a personal token per host stored in the keyring. The settings themselves are
//! in the extras store; the tokens never leave the core.

use crate::theme::fonts::text;
use core_api::extras::{CodeHost, Secret};
use core_api::{Command, ErrorKind, ExtrasCmd, RequestId};
use iced::widget::{column, row};
use iced::{Element, Length, Task};

use crate::t;
use crate::theme::Tokens;
use crate::widgets::button;
use crate::widgets::error_text::error_text;
use crate::widgets::scroll;
use crate::widgets::text_field::text_field;

/// Screen state of the Code link previews mod settings.
#[derive(Debug, Default)]
pub struct State {
    /// Whether the CodeLinkPreviews feature is on.
    feature_on: bool,
    /// The hosts, built-in first, as the core last answered. `None` until the first read.
    hosts: Option<Vec<CodeHost>>,
    /// The last settings request queued (read or change): only its answer replaces the hosts.
    latest: Option<RequestId>,
    /// The requests awaiting an answer.
    pending: Vec<RequestId>,
    /// Whether the last read or change failed.
    error: bool,
    /// Whether the send of a read failed: the page says it could not load.
    load_failed: bool,
    /// The new host field, as typed.
    host_input: String,
    /// Whether the host typed is not usable (a local check or the core refused it).
    host_error: bool,
    /// The add awaiting its answer, to know a refusal is about the host field.
    add_request: Option<RequestId>,
    /// The host whose token editor is open, if any.
    token_host: Option<String>,
    /// The token typed in the editor. Its `Debug` is redacted by `Secret`.
    token: Option<Secret>,
    /// The token change awaiting its answer.
    token_request: Option<RequestId>,
    /// Whether the last token change failed.
    token_error: bool,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
}

/// Messages of the Code link previews settings page.
#[derive(Clone, Debug)]
pub enum Message {
    /// The user typed a host to add.
    HostInput(String),
    /// The user chose Add host.
    AddHost,
    /// The user chose Remove on a custom host.
    RemoveHost(String),
    /// The user opened the token editor of a host.
    OpenToken(String),
    /// The user typed the personal token.
    TokenInput(Secret),
    /// The user chose Save token.
    SaveToken,
    /// The user chose Remove token.
    RemoveToken,
    /// The user chose Cancel in the token editor.
    CloseToken,
}

impl State {
    /// Whether the feature is on (for the parent).
    pub fn is_on(&self) -> bool {
        self.feature_on
    }

    /// Called when the feature switches on or off. On: reads the settings once.
    pub fn feature_changed(&mut self, on: bool) {
        self.feature_on = on;
        if on && self.hosts.is_none() && self.latest.is_none() {
            self.read_settings();
        }
    }

    /// Forgets the account: the hosts, the fields and the editor.
    pub fn reset(&mut self) {
        self.feature_on = false;
        self.hosts = None;
        self.latest = None;
        self.pending.clear();
        self.error = false;
        self.load_failed = false;
        self.host_input.clear();
        self.host_error = false;
        self.add_request = None;
        self.token_host = None;
        self.token = None;
        self.token_request = None;
        self.token_error = false;
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Queues the read of the settings.
    fn read_settings(&mut self) {
        self.error = false;
        self.load_failed = false;
        self.queue(|request| ExtrasCmd::GetCodePreviewSettings { request });
    }

    /// Queues a settings command with a new request, which becomes the latest one, and returns it.
    fn queue(&mut self, command: impl FnOnce(RequestId) -> ExtrasCmd) -> RequestId {
        let request = RequestId::next();
        self.pending.push(request);
        self.latest = Some(request);
        self.outbox.push(Command::Extras(command(request)));
        request
    }

    /// Handles a message of the settings page.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::HostInput(input) => {
                self.host_input = input;
                self.host_error = false;
            }
            Message::AddHost => {
                let host = self.host_input.trim().to_owned();
                if host.is_empty() {
                    self.host_error = true;
                    return Task::none();
                }
                self.host_error = false;
                self.error = false;
                let request = self.queue(|request| ExtrasCmd::AddCodePreviewHost { request, host });
                self.add_request = Some(request);
            }
            Message::RemoveHost(host) => {
                self.error = false;
                self.queue(|request| ExtrasCmd::RemoveCodePreviewHost { request, host });
            }
            Message::OpenToken(host) => {
                self.token_host = Some(host);
                self.token = Some(Secret(String::new()));
                self.token_error = false;
            }
            Message::TokenInput(token) => self.token = Some(token),
            Message::SaveToken => {
                let Some(host) = self.token_host.clone() else {
                    return Task::none();
                };
                let Some(token) = self
                    .token
                    .clone()
                    .filter(|token| !token.0.trim().is_empty())
                else {
                    return Task::none();
                };
                self.token_error = false;
                let request = self.queue(|request| ExtrasCmd::SetCodePreviewToken {
                    request,
                    host,
                    token: Some(token),
                });
                self.token_request = Some(request);
            }
            Message::RemoveToken => {
                let Some(host) = self.token_host.clone() else {
                    return Task::none();
                };
                self.token_error = false;
                let request = self.queue(|request| ExtrasCmd::SetCodePreviewToken {
                    request,
                    host,
                    token: None,
                });
                self.token_request = Some(request);
            }
            Message::CloseToken => {
                self.token_host = None;
                self.token = None;
                self.token_error = false;
            }
        }
        Task::none()
    }

    /// Applies the answer to a settings command.
    pub fn on_settings(&mut self, request: RequestId, hosts: &[CodeHost]) {
        self.pending.retain(|pending| *pending != request);
        if self.latest != Some(request) {
            return;
        }
        self.latest = None;
        self.error = false;
        self.load_failed = false;
        self.hosts = Some(hosts.to_vec());
        self.add_request = None;
        self.host_input.clear();
        self.host_error = false;
        if self.token_request == Some(request) {
            self.token_request = None;
            self.token = None;
            self.token_host = None;
            self.token_error = false;
        }
        if let Some(host) = &self.token_host {
            if !hosts.iter().any(|entry| &entry.host == host) {
                self.token_host = None;
                self.token = None;
            }
        }
    }

    /// Applies the error of a settings command.
    pub fn on_error(&mut self, request: RequestId, _kind: &ErrorKind) {
        if !self.pending.contains(&request) {
            return;
        }
        self.pending.retain(|pending| *pending != request);
        if self.token_request == Some(request) {
            self.token_request = None;
            self.token_error = true;
            return;
        }
        if self.add_request == Some(request) {
            self.add_request = None;
            self.host_error = true;
            return;
        }
        if self.latest == Some(request) {
            self.latest = None;
            if self.hosts.is_none() {
                self.load_failed = true;
            } else {
                self.error = true;
            }
        }
    }

    /// Whether `request` is one this page awaits.
    pub fn awaits(&self, request: RequestId) -> bool {
        self.pending.contains(&request)
    }

    /// Renders the settings page.
    pub fn view<'a>(&'a self, tokens: &Tokens) -> Element<'a, Message> {
        let colours = &tokens.colors;
        let mut lines: Vec<Element<'a, Message>> = vec![
            text(t!("w10-code-previews-intro"))
                .size(tokens.font.size_body_md)
                .color(colours.text_secondary)
                .into(),
            text(t!("w10-code-previews-privacy"))
                .size(tokens.font.size_body_sm)
                .color(colours.text_secondary)
                .into(),
        ];
        match &self.hosts {
            Some(hosts) => {
                lines.push(
                    text(t!("w10-code-previews-hosts"))
                        .size(tokens.font.size_body_md)
                        .color(colours.text_primary)
                        .into(),
                );
                for host in hosts {
                    lines.push(self.host_row(tokens, host));
                    if self.token_host.as_deref() == Some(host.host.as_str()) {
                        lines.push(self.token_editor(tokens, &host.host));
                    }
                }
            }
            None if self.load_failed => {
                lines.push(error_text(t!("w10-code-previews-action-failed")));
            }
            None => {
                lines.push(
                    text(t!("w10-code-previews-loading"))
                        .size(tokens.font.size_body_md)
                        .color(colours.text_secondary)
                        .into(),
                );
            }
        }
        let add_label = t!("w10-code-previews-add-label");
        let field = text_field(
            Some(add_label.as_str()),
            &self.host_input,
            &t!("w10-code-previews-add-placeholder"),
            Message::HostInput,
        );
        let field = if self.host_error {
            field.error(&t!("w10-code-previews-invalid-host"))
        } else {
            field
        };
        lines.push(field.into());
        lines.push(button::secondary(&t!("w10-code-previews-add"), Some(Message::AddHost)).into());
        if self.error {
            lines.push(error_text(t!("w10-code-previews-action-failed")));
        }
        scroll::vertical(
            column(lines)
                .spacing(tokens.space.x4)
                .padding([0.0, tokens.space.x4])
                .width(Length::Fill),
        )
        .width(Length::Fill)
        .into()
    }

    /// One host row: its name, a built-in label, the token state and the buttons.
    fn host_row<'a>(&'a self, tokens: &Tokens, host: &'a CodeHost) -> Element<'a, Message> {
        let colours = &tokens.colors;
        let mut title = column![
            text(host.host.clone())
                .size(tokens.font.size_body_md)
                .color(colours.text_primary),
        ]
        .spacing(tokens.space.x1)
        .width(Length::Fill);
        if host.built_in {
            title = title.push(
                text(t!("w10-code-previews-built-in"))
                    .size(tokens.font.size_body_xs)
                    .color(colours.text_secondary),
            );
        }
        let status = if host.has_token {
            t!("w10-code-previews-token-set")
        } else {
            t!("w10-code-previews-token-none")
        };
        title = title.push(
            text(status)
                .size(tokens.font.size_body_xs)
                .color(colours.text_secondary),
        );
        let token_label = if host.has_token {
            t!("w10-code-previews-change-token")
        } else {
            t!("w10-code-previews-set-token")
        };
        let mut actions = row![button::secondary(
            &token_label,
            Some(Message::OpenToken(host.host.clone())),
        )]
        .spacing(tokens.space.x2);
        if !host.built_in {
            actions = actions.push(button::destructive_secondary(
                &t!("w10-code-previews-remove"),
                Some(Message::RemoveHost(host.host.clone())),
            ));
        }
        row![title, actions].spacing(tokens.space.x2).into()
    }

    /// The token editor of `host`.
    fn token_editor<'a>(&'a self, tokens: &Tokens, host: &'a str) -> Element<'a, Message> {
        let label = t!("w10-code-previews-token-label", host = host);
        let value = self.token.as_ref().map_or("", |token| token.0.as_str());
        let field = text_field(Some(label.as_str()), value, &label, |text| {
            Message::TokenInput(Secret(text))
        })
        .secure()
        .help(&t!("w10-code-previews-token-help"));
        let save = t!("w10-code-previews-save-token");
        let remove = t!("w10-code-previews-remove-token");
        let cancel = t!("w10-code-previews-cancel");
        let busy = self.token_request.is_some();
        let can_save = !busy
            && self
                .token
                .as_ref()
                .is_some_and(|token| !token.0.trim().is_empty());
        let mut lines: Vec<Element<'a, Message>> = vec![
            field.into(),
            row![
                button::labelled(
                    button::primary(&save, can_save.then_some(Message::SaveToken)),
                    &save,
                ),
                button::labelled(
                    button::destructive_secondary(&remove, (!busy).then_some(Message::RemoveToken)),
                    &remove,
                ),
                button::labelled(
                    button::secondary(&cancel, Some(Message::CloseToken)),
                    &cancel,
                ),
            ]
            .spacing(tokens.space.x2)
            .into(),
        ];
        if self.token_error {
            lines.push(error_text(t!("w10-code-previews-token-failed")));
        }
        column(lines)
            .spacing(tokens.space.x2)
            .width(Length::Fill)
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_api::extras::CodeHost;

    #[test]
    fn feature_on_reads_the_settings_once() {
        let mut state = State::default();
        state.feature_changed(true);
        assert!(matches!(
            state.take_outbox().as_slice(),
            [Command::Extras(ExtrasCmd::GetCodePreviewSettings { .. })]
        ));
        state.feature_changed(true);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn add_host_and_token_queue_commands() {
        let mut state = State::default();
        state.feature_changed(true);
        let read = match state.take_outbox().as_slice() {
            [Command::Extras(ExtrasCmd::GetCodePreviewSettings { request })] => *request,
            other => panic!("expected a read, got {other:?}"),
        };
        let hosts = vec![CodeHost {
            host: "github.com".to_owned(),
            built_in: true,
            has_token: false,
        }];
        state.on_settings(read, &hosts);
        let _ = state.update(Message::HostInput("gitlab.example.org".to_owned()));
        let _ = state.update(Message::AddHost);
        match state.take_outbox().as_slice() {
            [Command::Extras(ExtrasCmd::AddCodePreviewHost { host, .. })] => {
                assert_eq!(host, "gitlab.example.org");
            }
            other => panic!("expected AddCodePreviewHost, got {other:?}"),
        }
        let _ = state.update(Message::OpenToken("github.com".to_owned()));
        let _ = state.update(Message::TokenInput(Secret("secret".to_owned())));
        let _ = state.update(Message::SaveToken);
        match state.take_outbox().as_slice() {
            [Command::Extras(ExtrasCmd::SetCodePreviewToken { host, token, .. })] => {
                assert_eq!(host, "github.com");
                assert_eq!(token.as_ref().map(|token| token.0.as_str()), Some("secret"));
            }
            other => panic!("expected SetCodePreviewToken, got {other:?}"),
        }
    }

    #[test]
    fn blank_host_is_refused_before_sending() {
        let mut state = State::default();
        let _ = state.update(Message::AddHost);
        assert!(state.host_error);
        assert!(state.take_outbox().is_empty());
    }
}
