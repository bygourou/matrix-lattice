//! Gallery page of the Code link previews settings: the built-in and custom hosts, their tokens
//! and the add form. A fake core answers the commands the screen queues, as the app would.

use std::collections::BTreeSet;

use core_api::extras::{CodeHost, Secret};
use core_api::{Area, Command, ErrorKind, Event, ExtrasCmd, ExtrasEvt, FeatureId, RequestId};
use iced::Element;
use ui::app;
use ui::screens::extras::code_previews;
use ui::screens::extras::{Message, SettingsPage, State};

use crate::fixtures::extras as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `off` (the feature is off: the Features page, no tab), `loading`,
/// `default` (the two built-in hosts, no token), `custom` (a token on GitHub and a custom host),
/// `token_editor` (the token editor of GitHub open), `invalid_host` (the core refuses the host)
/// and `token_error` (the core refuses the token).
pub fn page() -> Page {
    Page {
        name: "extras_code_previews",
        fixtures: &[
            "off",
            "loading",
            "default",
            "custom",
            "token_editor",
            "invalid_host",
            "token_error",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let hosts = match fixture {
        "custom" | "token_editor" | "token_error" => fixtures::code_preview_hosts_custom(),
        _ => fixtures::code_preview_hosts_default(),
    };
    let mut page = CodePreviewsPage {
        state: State::default(),
        features: if fixture == "off" {
            fixtures::none()
        } else {
            fixtures::code_previews_on()
        },
        hosts,
        answer_reads: fixture != "loading",
        fail_writes: match fixture {
            "invalid_host" => Some(ErrorKind::Other("invalid code host".to_owned())),
            "token_error" => Some(ErrorKind::Network),
            _ => None,
        },
        log: Vec::new(),
    };
    page.state.init();
    page.answer_outbox();
    if fixture != "off" {
        screen(&mut page, Message::SelectPage(SettingsPage::CodePreviews));
    }
    match fixture {
        "token_editor" => {
            screen(
                &mut page,
                Message::CodePreviews(code_previews::Message::OpenToken("github.com".to_owned())),
            );
        }
        "token_error" => {
            screen(
                &mut page,
                Message::CodePreviews(code_previews::Message::OpenToken("github.com".to_owned())),
            );
            screen(
                &mut page,
                Message::CodePreviews(code_previews::Message::TokenInput(Secret(
                    "ghp_secret".to_owned(),
                ))),
            );
            screen(
                &mut page,
                Message::CodePreviews(code_previews::Message::SaveToken),
            );
        }
        "invalid_host" => {
            screen(
                &mut page,
                Message::CodePreviews(code_previews::Message::HostInput("bad host".to_owned())),
            );
            screen(
                &mut page,
                Message::CodePreviews(code_previews::Message::AddHost),
            );
        }
        _ => {}
    }
    Box::new(page)
}

fn screen(page: &mut CodePreviewsPage, message: Message) {
    let _ = page.state.update(message);
    page.answer_outbox();
}

struct CodePreviewsPage {
    state: State,
    features: BTreeSet<FeatureId>,
    hosts: Vec<CodeHost>,
    answer_reads: bool,
    fail_writes: Option<ErrorKind>,
    log: Vec<String>,
}

impl CodePreviewsPage {
    fn answer_outbox(&mut self) {
        loop {
            let commands = self.state.take_outbox();
            if commands.is_empty() {
                break;
            }
            for command in commands {
                self.log.push(format!("cmd: {command:?}"));
                if let Command::Extras(command) = command {
                    self.answer(command);
                }
            }
        }
    }

    fn answer(&mut self, command: ExtrasCmd) {
        match command {
            ExtrasCmd::GetFeatures { request } => {
                let enabled = self.features.iter().copied().collect();
                self.send(Event::Extras(ExtrasEvt::Features {
                    request: Some(request),
                    enabled,
                }));
            }
            ExtrasCmd::GetCodePreviewSettings { request } if self.answer_reads => {
                self.send_hosts(request);
            }
            ExtrasCmd::AddCodePreviewHost { request, .. }
            | ExtrasCmd::RemoveCodePreviewHost { request, .. }
            | ExtrasCmd::SetCodePreviewToken { request, .. }
                if self.fail_writes.is_some() =>
            {
                self.send_error(request);
            }
            ExtrasCmd::AddCodePreviewHost { request, host } => {
                let host = host
                    .trim()
                    .trim_start_matches("https://")
                    .trim_end_matches('/')
                    .to_ascii_lowercase();
                self.hosts.push(CodeHost {
                    host,
                    built_in: false,
                    has_token: false,
                });
                self.send_hosts(request);
            }
            ExtrasCmd::RemoveCodePreviewHost { request, host } => {
                self.hosts.retain(|entry| entry.host != host);
                self.send_hosts(request);
            }
            ExtrasCmd::SetCodePreviewToken {
                request,
                host,
                token,
            } => {
                if let Some(entry) = self.hosts.iter_mut().find(|entry| entry.host == host) {
                    entry.has_token = token.is_some_and(|token| !token.0.trim().is_empty());
                }
                self.send_hosts(request);
            }
            _ => {}
        }
    }

    fn send_error(&mut self, request: RequestId) {
        let kind = self.fail_writes.clone().unwrap_or(ErrorKind::Network);
        self.send(Event::Error {
            area: Area::Extras,
            request: Some(request),
            kind,
        });
    }

    fn send_hosts(&mut self, request: RequestId) {
        self.send(Event::Extras(ExtrasEvt::CodePreviewSettings {
            request,
            hosts: self.hosts.clone(),
        }));
    }

    fn send(&mut self, event: Event) {
        self.state.on_event(&event);
    }
}

impl PageView for CodePreviewsPage {
    fn view(&self) -> Element<'_, PageMsg> {
        self.state.view().map(PageMsg::new)
    }

    fn update(&mut self, msg: &PageMsg) {
        let message = if let Some(app::Message::Extras(message)) = msg.downcast::<app::Message>() {
            message.clone()
        } else if let Some(message) = msg.downcast::<Message>() {
            message.clone()
        } else {
            return;
        };
        let _ = self.state.update(message);
        self.answer_outbox();
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness;

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript_capped(page.as_mut(), None, 0).expect("dump")
    }

    #[test]
    fn every_fixture_renders() {
        for fixture in page().fixtures {
            assert!(!dump(fixture).is_empty(), "{fixture}: empty");
        }
    }

    #[test]
    fn default_lists_the_builtin_hosts() {
        let out = dump("default");
        assert!(out.contains("github.com"), "{out}");
        assert!(out.contains("gitlab.com"), "{out}");
        assert!(out.contains("No token"), "{out}");
    }

    #[test]
    fn custom_shows_the_added_host_and_its_token_state() {
        let out = dump("custom");
        assert!(out.contains("gitlab.example.org"), "{out}");
        assert!(out.contains("Token saved"), "{out}");
        assert!(out.contains("Remove"), "{out}");
    }

    #[test]
    fn token_editor_shows_the_field() {
        let out = dump("token_editor");
        assert!(out.contains("Personal token for github.com"), "{out}");
        assert!(out.contains("Save token"), "{out}");
    }

    #[test]
    fn invalid_host_shows_the_plain_error() {
        let out = dump("invalid_host");
        assert!(out.contains("Enter a host name"), "{out}");
    }
}
