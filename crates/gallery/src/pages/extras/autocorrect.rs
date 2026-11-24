//! Gallery page of the Autocorrect settings (W10.12b): the form (server, language, user name,
//! API key, native spellcheck), the key notes, the disabled rules and the ignored matches. The
//! page keeps the screen state; a fake core answers the commands the screen queues, as the app
//! would answer them. The composer's underlines are not drawn here. Fixtures are plain
//! `lattice_core::api` data; no network.

use std::collections::BTreeSet;

use iced::Element;
use lattice_core::api::extras::{AutocorrectSettings, Secret};
use lattice_core::api::{Area, Command, ErrorKind, Event, ExtrasCmd, ExtrasEvt, FeatureId};
use ui::app;
use ui::screens::extras::autocorrect;
use ui::screens::extras::{Message, SettingsPage, State};

use crate::fixtures::extras as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `off` (the feature is off: the Features page, no Autocorrect tab),
/// `loading` (the settings are not read yet), `defaults` (the empty state: no key, no disabled
/// rule, no ignored match), `with_key` (a user name and a key), `disabled_rules` (disabled rules
/// and ignored matches), `long` (long values and many rules), `invalid` (the server refuses the
/// settings) and `error` (the core fails the save and the key change).
pub fn page() -> Page {
    Page {
        name: "extras_autocorrect",
        fixtures: &[
            "off",
            "loading",
            "defaults",
            "with_key",
            "disabled_rules",
            "long",
            "invalid",
            "error",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let stored = match fixture {
        "with_key" => fixtures::autocorrect_with_key(),
        "disabled_rules" => fixtures::autocorrect_disabled_rules(),
        "long" => fixtures::autocorrect_long(),
        _ => fixtures::autocorrect_defaults(),
    };
    let fail_writes = match fixture {
        "invalid" => Some(ErrorKind::Other(
            "invalid autocorrect setting: the server address".to_owned(),
        )),
        "error" => Some(ErrorKind::Network),
        _ => None,
    };
    let mut page = AutocorrectPage {
        state: State::default(),
        features: if fixture == "off" {
            fixtures::none()
        } else {
            fixtures::autocorrect_on()
        },
        stored,
        answer_reads: fixture != "loading",
        fail_writes,
        log: Vec::new(),
    };
    page.state.init();
    page.answer_outbox();
    match fixture {
        "off" => {}
        "invalid" => {
            screen(&mut page, Message::SelectPage(SettingsPage::Autocorrect));
            screen(
                &mut page,
                Message::Autocorrect(autocorrect::Message::ServerInput("nope".to_owned())),
            );
            screen(&mut page, Message::Autocorrect(autocorrect::Message::Save));
        }
        "error" => {
            screen(&mut page, Message::SelectPage(SettingsPage::Autocorrect));
            screen(
                &mut page,
                Message::Autocorrect(autocorrect::Message::ServerInput(
                    "https://languagetool.example.org".to_owned(),
                )),
            );
            screen(&mut page, Message::Autocorrect(autocorrect::Message::Save));
            screen(
                &mut page,
                Message::Autocorrect(autocorrect::Message::KeyInput(Secret(
                    "gallery-key".to_owned(),
                ))),
            );
            screen(
                &mut page,
                Message::Autocorrect(autocorrect::Message::SaveKey),
            );
        }
        _ => screen(&mut page, Message::SelectPage(SettingsPage::Autocorrect)),
    }
    Box::new(page)
}

/// Applies a screen message, then answers the commands it queued.
fn screen(page: &mut AutocorrectPage, message: Message) {
    let _ = page.state.update(message);
    page.answer_outbox();
}

/// The page: the screen, and the core it talks to.
struct AutocorrectPage {
    state: State,
    /// The enabled features the fake core stores for the account.
    features: BTreeSet<FeatureId>,
    /// The settings the fake core keeps.
    stored: AutocorrectSettings,
    /// Whether the fake core answers the reads (`loading` leaves them pending).
    answer_reads: bool,
    /// The failure the fake core gives the writes (the settings and the key), if any. The reads
    /// still answer.
    fail_writes: Option<ErrorKind>,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl AutocorrectPage {
    /// Answers the commands the screen queued, the way the core would. An answer can queue a
    /// command, so answers go on until nothing is left.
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

    /// Answers one command. With `fail_writes`, a save and a key change fail and nothing changes;
    /// otherwise a save stores the form and a key change stores whether a key is kept. Every
    /// answer carries the settings the core keeps.
    fn answer(&mut self, command: ExtrasCmd) {
        match command {
            ExtrasCmd::GetFeatures { request } => {
                let enabled = self.features.iter().copied().collect();
                self.send(Event::Extras(ExtrasEvt::Features {
                    request: Some(request),
                    enabled,
                }));
            }
            ExtrasCmd::GetAutocorrectSettings { request } if self.answer_reads => {
                self.send_settings(request);
            }
            ExtrasCmd::SetAutocorrectSettings { request, .. }
            | ExtrasCmd::SetAutocorrectApiKey { request, .. }
                if self.fail_writes.is_some() =>
            {
                self.send_error(request);
            }
            ExtrasCmd::SetAutocorrectSettings {
                request,
                server_url,
                language,
                username,
                native_spellcheck_off,
            } => {
                self.stored.server_url = server_url;
                self.stored.language = language;
                self.stored.username = username;
                self.stored.native_spellcheck_off = native_spellcheck_off;
                self.send_settings(request);
            }
            ExtrasCmd::SetAutocorrectApiKey { request, key } => {
                self.stored.has_api_key = key.is_some_and(|key| !key.0.is_empty());
                self.send_settings(request);
            }
            _ => {}
        }
    }

    /// Sends the failure of `request` to the screen, with the kind the page was built with.
    fn send_error(&mut self, request: lattice_core::api::RequestId) {
        let kind = self.fail_writes.clone().unwrap_or(ErrorKind::Network);
        self.send(Event::Error {
            area: Area::Extras,
            request: Some(request),
            kind,
        });
    }

    /// Sends the settings the core keeps as the answer to `request`.
    fn send_settings(&mut self, request: lattice_core::api::RequestId) {
        self.send(Event::Extras(ExtrasEvt::AutocorrectSettings {
            request,
            settings: self.stored.clone(),
        }));
    }

    fn send(&mut self, event: Event) {
        self.state.on_event(&event);
    }
}

impl PageView for AutocorrectPage {
    /// The Autocorrect settings page.
    fn view(&self) -> Element<'_, PageMsg> {
        self.state.view().map(PageMsg::new)
    }

    /// Applies a screen message, then answers the commands it queued.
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
    fn off_shows_the_features_page_without_autocorrect() {
        // The Features page is the only tab: the Autocorrect tab is not listed. Its feature
        // switch is labelled "Autocorrect" further down, so only the tab bar (before the
        // scrollable) is checked.
        let out = dump("off");
        let tab_bar = out.split("scrollable").next().unwrap_or_default();
        assert!(!tab_bar.contains("text \"Autocorrect\""), "{out}");
        assert!(
            !out.contains("Underlines spelling and grammar problems"),
            "{out}"
        );
    }

    #[test]
    fn defaults_show_the_form_and_the_empty_lists() {
        let out = dump("defaults");
        assert!(out.contains("LanguageTool server"), "{out}");
        assert!(out.contains("No API key is saved."), "{out}");
        assert!(out.contains("No rule is disabled."), "{out}");
        assert!(out.contains("Clear ignored matches (0)"), "{out}");
    }

    #[test]
    fn loading_says_so_until_the_settings_are_read() {
        let out = dump("loading");
        assert!(out.contains("Loading the Autocorrect settings"), "{out}");
        assert!(!out.contains("No API key is saved."), "{out}");
    }

    #[test]
    fn with_key_says_a_key_is_saved() {
        let out = dump("with_key");
        assert!(out.contains("An API key is saved."), "{out}");
        assert!(!out.contains("No API key is saved."), "{out}");
    }

    #[test]
    fn disabled_rules_fixture_counts_the_ignored_matches() {
        let out = dump("disabled_rules");
        assert!(out.contains("Clear ignored matches (2)"), "{out}");
        assert!(!out.contains("No rule is disabled."), "{out}");
    }

    #[test]
    fn long_fixture_counts_twelve_ignored_matches() {
        let out = dump("long");
        assert!(out.contains("Clear ignored matches (12)"), "{out}");
    }

    #[test]
    fn invalid_fixture_says_the_settings_were_refused() {
        let out = dump("invalid");
        assert!(
            out.contains("Check the server address, language and username."),
            "{out}"
        );
        assert!(!out.contains("The settings could not be saved"), "{out}");
    }

    #[test]
    fn error_fixture_shows_both_failures() {
        let out = dump("error");
        assert!(out.contains("The settings could not be saved"), "{out}");
        assert!(
            out.contains("The API key could not be saved or removed"),
            "{out}"
        );
    }

    #[test]
    fn save_is_sent_with_the_form_values() {
        let mut page = build("defaults");
        let _ = page.take_log();
        page.update(&PageMsg::new(Message::Autocorrect(
            autocorrect::Message::ServerInput("https://languagetool.example.org".to_owned()),
        )));
        page.update(&PageMsg::new(Message::Autocorrect(
            autocorrect::Message::Save,
        )));
        let log = page.take_log();
        assert!(
            log.iter()
                .any(|line| line.contains("SetAutocorrectSettings")),
            "{log:?}"
        );
    }
}
