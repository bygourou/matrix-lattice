//! Gallery page of the Text replace settings (W10.6.10): the list of the rules, the switch, the
//! moves and the delete of a rule, the add form with its regular expression check, and the
//! failures. The fake core of `fake_core.rs` keeps the rules. Fixtures are `core_api` data; no
//! network. The worked example of a mod's page (`docs/rules/mods.md`).

use core_api::extras::{ModCmd, RuleText, TextReplaceCmd, TextReplaceEvt, TextRule};
use core_api::{Event, ExtrasCmd};
use ui::screens::extras::mods::{Page as ModPage, text_replace};

use super::fake_core::{FakeExtrasCore, refused};
use crate::fixtures::extras as fixtures;
use crate::registry::{Page, PageView};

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
    Box::new(screen(fixture))
}

fn screen(fixture: &str) -> FakeExtrasCore {
    let features = match fixture {
        "off" => fixtures::none(),
        _ => fixtures::text_replace_on(),
    };
    let mut rules = match fixture {
        "empty" => Vec::new(),
        _ => fixtures::text_rules(),
    };
    let (answers_reads, refuses_changes) = (fixture != "loading", fixture == "error");
    let mut page = FakeExtrasCore::new(features, move |command| match command {
        ExtrasCmd::Mod(ModCmd::TextReplace(command)) => {
            answer(command, &mut rules, answers_reads, refuses_changes)
        }
        _ => None,
    });
    if fixture != "off" {
        page.open(ModPage::TextReplace);
    }
    let text = |text: &str| RuleText(text.to_owned());
    match fixture {
        "regex_error" => {
            page.apply(text_replace::Message::RegexToggle(true));
            page.apply(text_replace::Message::PatternInput(text("(unclosed")));
        }
        "error" => page.apply(text_replace::Message::Toggle(1, false)),
        "add_queued" => {
            page.apply(text_replace::Message::PatternInput(text("colour")));
            page.apply(text_replace::Message::ReplacementInput(text("color")));
            page.apply(text_replace::Message::Add);
        }
        _ => {}
    }
    page
}

/// Answers one command the way the core would: a change is stored in `rules`, and every answer
/// carries them all.
fn answer(
    command: TextReplaceCmd,
    rules: &mut Vec<TextRule>,
    answers_reads: bool,
    refuses_changes: bool,
) -> Option<Event> {
    let request = match command {
        TextReplaceCmd::List { request } if answers_reads => request,
        TextReplaceCmd::List { .. } => return None,
        TextReplaceCmd::Add { request, .. }
        | TextReplaceCmd::Update { request, .. }
        | TextReplaceCmd::Remove { request, .. }
        | TextReplaceCmd::Move { request, .. }
            if refuses_changes =>
        {
            return Some(refused(request));
        }
        TextReplaceCmd::Add {
            request,
            pattern,
            replacement,
            regex,
        } => {
            let id = rules.iter().map(|rule| rule.id).max().unwrap_or(0) + 1;
            rules.push(TextRule {
                id,
                pattern,
                replacement,
                regex,
                enabled: true,
            });
            request
        }
        TextReplaceCmd::Update {
            request,
            id,
            pattern,
            replacement,
            regex,
            enabled,
        } => {
            if let Some(rule) = rules.iter_mut().find(|rule| rule.id == id) {
                rule.pattern = pattern;
                rule.replacement = replacement;
                rule.regex = regex;
                rule.enabled = enabled;
            }
            request
        }
        TextReplaceCmd::Remove { request, id } => {
            rules.retain(|rule| rule.id != id);
            request
        }
        TextReplaceCmd::Move { request, id, up } => {
            if let Some(index) = rules.iter().position(|rule| rule.id == id) {
                let other = if up {
                    index.checked_sub(1)
                } else {
                    Some(index + 1).filter(|other| *other < rules.len())
                };
                if let Some(other) = other {
                    rules.swap(index, other);
                }
            }
            request
        }
    };
    Some(
        TextReplaceEvt::Rules {
            request: Some(request),
            rules: rules.clone(),
        }
        .into(),
    )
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
            log.iter().any(|line| line.contains("TextReplace(Add")),
            "{log:?}"
        );
    }

    #[test]
    fn switching_a_rule_is_sent_to_the_core() {
        let mut page = screen("rules");
        let _ = page.take_log();
        page.apply(text_replace::Message::Toggle(3, true));
        let log = page.take_log();
        assert!(
            log.iter().any(|line| line.contains("TextReplace(Update")),
            "{log:?}"
        );
    }
}
