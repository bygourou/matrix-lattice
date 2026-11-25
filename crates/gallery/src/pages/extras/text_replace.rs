//! Gallery page of the Text replace settings (W10.6.10): the list of the rules, the switch, the
//! moves and the delete of a rule, the add form with its regular expression check, and the
//! failures. The page keeps the screen state; a fake core keeps the rules and answers the commands
//! the screen queues, as the app would answer them. Fixtures are `lattice_core::api` data; no
//! network.

use std::collections::BTreeSet;

use iced::Element;
use lattice_core::api::extras::{RuleText, TextRule};
use lattice_core::api::{
    Area, Command, ErrorKind, Event, ExtrasCmd, ExtrasEvt, FeatureId, RequestId,
};
use ui::app;
use ui::screens::extras::text_replace;
use ui::screens::extras::{Message, SettingsPage, State};

use crate::fixtures::extras as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `off` (the feature is off: the Features page, no Text replace tab),
/// `loading` (the rules are not read yet), `empty` (no rule), `rules` (three rules: a plain one on,
/// a regular expression on, a plain one off), `regex_error` (the add form holds a pattern that is
/// not a regular expression), `error` (the core refuses a change) and `add_queued` (a rule typed
/// and added, the core answers it).
pub fn page() -> Page {
    Page {
        name: "extras_text_replace",
        fixtures: &[
            "off",
            "loading",
            "empty",
            "rules",
            "regex_error",
            "error",
            "add_queued",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let rules = match fixture {
        "empty" => Vec::new(),
        _ => fixtures::text_rules(),
    };
    let mut page = TextReplacePage {
        state: State::default(),
        features: if fixture == "off" {
            fixtures::none()
        } else {
            fixtures::text_replace_on()
        },
        rules,
        answer_reads: fixture != "loading",
        fail_writes: fixture == "error",
        log: Vec::new(),
    };
    page.state.init();
    page.answer_outbox();
    if fixture != "off" {
        screen(&mut page, Message::SelectPage(SettingsPage::TextReplace));
    }
    let step = match fixture {
        "regex_error" => Some(text_replace::Message::RegexToggle(true)),
        "error" => Some(text_replace::Message::Toggle(1, false)),
        _ => None,
    };
    if let Some(step) = step {
        screen(&mut page, Message::TextReplace(step));
    }
    if fixture == "regex_error" {
        screen(
            &mut page,
            Message::TextReplace(text_replace::Message::PatternInput(RuleText(
                "(unclosed".to_owned(),
            ))),
        );
    }
    if fixture == "add_queued" {
        screen(
            &mut page,
            Message::TextReplace(text_replace::Message::PatternInput(RuleText(
                "colour".to_owned(),
            ))),
        );
        screen(
            &mut page,
            Message::TextReplace(text_replace::Message::ReplacementInput(RuleText(
                "color".to_owned(),
            ))),
        );
        screen(&mut page, Message::TextReplace(text_replace::Message::Add));
    }
    Box::new(page)
}

/// Applies a screen message, then answers the commands it queued.
fn screen(page: &mut TextReplacePage, message: Message) {
    let _ = page.state.update(message);
    page.answer_outbox();
}

/// The page: the screen, and the core it talks to.
struct TextReplacePage {
    state: State,
    /// The enabled features the fake core stores for the account.
    features: BTreeSet<FeatureId>,
    /// The rules the fake core keeps, in list order.
    rules: Vec<TextRule>,
    /// Whether the fake core answers the reads (`loading` leaves them pending).
    answer_reads: bool,
    /// Whether the fake core refuses the changes of the rules (`error`). The reads still answer.
    fail_writes: bool,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl TextReplacePage {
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

    /// Answers one command. With `fail_writes`, a change fails and nothing changes; otherwise a
    /// change stores it. Every answer to a change or a read carries the rules the core keeps.
    fn answer(&mut self, command: ExtrasCmd) {
        match command {
            ExtrasCmd::GetFeatures { request } => {
                let enabled = self.features.iter().copied().collect();
                self.send(Event::Extras(ExtrasEvt::Features {
                    request: Some(request),
                    enabled,
                }));
            }
            ExtrasCmd::GetTextRules { request } if self.answer_reads => {
                self.send_rules(request);
            }
            ExtrasCmd::AddTextRule { request, .. }
            | ExtrasCmd::UpdateTextRule { request, .. }
            | ExtrasCmd::RemoveTextRule { request, .. }
            | ExtrasCmd::MoveTextRule { request, .. }
                if self.fail_writes =>
            {
                self.send_error(request);
            }
            ExtrasCmd::AddTextRule {
                request,
                pattern,
                replacement,
                regex,
            } => {
                let id = self.rules.iter().map(|rule| rule.id).max().unwrap_or(0) + 1;
                self.rules.push(TextRule {
                    id,
                    pattern,
                    replacement,
                    regex,
                    enabled: true,
                });
                self.send_rules(request);
            }
            ExtrasCmd::UpdateTextRule {
                request,
                id,
                pattern,
                replacement,
                regex,
                enabled,
            } => {
                if let Some(rule) = self.rules.iter_mut().find(|rule| rule.id == id) {
                    rule.pattern = pattern;
                    rule.replacement = replacement;
                    rule.regex = regex;
                    rule.enabled = enabled;
                }
                self.send_rules(request);
            }
            ExtrasCmd::RemoveTextRule { request, id } => {
                self.rules.retain(|rule| rule.id != id);
                self.send_rules(request);
            }
            ExtrasCmd::MoveTextRule { request, id, up } => {
                if let Some(index) = self.rules.iter().position(|rule| rule.id == id) {
                    let other = if up {
                        index.checked_sub(1)
                    } else {
                        Some(index + 1).filter(|other| *other < self.rules.len())
                    };
                    if let Some(other) = other {
                        self.rules.swap(index, other);
                    }
                }
                self.send_rules(request);
            }
            _ => {}
        }
    }

    /// Sends the failure of `request` to the screen.
    fn send_error(&mut self, request: RequestId) {
        self.send(Event::Error {
            area: Area::Extras,
            request: Some(request),
            kind: ErrorKind::Network,
        });
    }

    /// Sends the rules the core keeps as the answer to `request`.
    fn send_rules(&mut self, request: RequestId) {
        self.send(Event::Extras(ExtrasEvt::TextRules {
            request: Some(request),
            rules: self.rules.clone(),
        }));
    }

    fn send(&mut self, event: Event) {
        self.state.on_event(&event);
    }
}

impl PageView for TextReplacePage {
    /// The Text replace settings page.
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
    fn off_shows_the_features_page_without_the_rules() {
        let out = dump("off");
        assert!(!out.contains("Each rule replaces the text"), "{out}");
    }

    #[test]
    fn loading_says_so_until_the_rules_are_read() {
        let out = dump("loading");
        assert!(out.contains("Loading the rules"), "{out}");
        assert!(!out.contains("teh → the"), "{out}");
    }

    #[test]
    fn empty_fixture_says_there_is_no_replacement() {
        let out = dump("empty");
        assert!(out.contains("No replacements yet."), "{out}");
        assert_eq!(out.matches("text \"Delete\"").count(), 0, "{out}");
    }

    #[test]
    fn rules_fixture_lists_the_three_rules_with_their_moves() {
        let out = dump("rules");
        assert!(out.contains("teh → the"), "{out}");
        assert!(out.contains("btw → by the way"), "{out}");
        assert_eq!(out.matches("text \"Move up\"").count(), 3, "{out}");
        assert_eq!(out.matches("text \"Delete\"").count(), 3, "{out}");
    }

    #[test]
    fn regex_error_fixture_says_the_expression_is_invalid() {
        let out = dump("regex_error");
        assert!(out.contains("Invalid expression:"), "{out}");
    }

    #[test]
    fn error_fixture_says_the_change_was_not_saved() {
        let out = dump("error");
        assert!(out.contains("The rules are shown as stored."), "{out}");
    }

    #[test]
    fn add_queued_fixture_sends_the_rule_to_the_core() {
        let mut page = build("add_queued");
        let log = page.take_log();
        assert!(
            log.iter().any(|line| line.contains("AddTextRule")),
            "{log:?}"
        );
    }

    #[test]
    fn switching_a_rule_is_sent_to_the_core() {
        let mut page = build("rules");
        let _ = page.take_log();
        page.update(&PageMsg::new(Message::TextReplace(
            text_replace::Message::Toggle(3, true),
        )));
        let log = page.take_log();
        assert!(
            log.iter().any(|line| line.contains("UpdateTextRule")),
            "{log:?}"
        );
    }
}
