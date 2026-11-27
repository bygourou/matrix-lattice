//! Gallery page of the languages (W5.11a): the selected language and its direction, one button
//! per language (the pseudo-locale `en-XA` included, for QA), and sample strings that are
//! re-rendered after a switch. The language is process-wide, as in the app: pressing a button
//! switches it for the whole gallery process. The page logs "language: <tag>" or the error.
//!
//! Exception to the "no literal strings" rule: the headings and the log lines are gallery
//! scaffolding, not app UI, so they are literals and not `t!` strings.

use iced::Element;
use iced::widget::{column, row, text};
use ui::i18n::{self, Direction};
use ui::t;
use ui::widgets::button;

use crate::fixtures::widgets::i18n::{COUNTS, start_language};
use crate::registry::{Page, PageMsg, PageView};

/// Language buttons per row of the page.
const LANGUAGES_PER_ROW: usize = 6;

/// The page, with fixtures `default` (English) and `pseudo` (the pseudo-locale).
pub fn page() -> Page {
    Page {
        name: "i18n",
        fixtures: &["default", "pseudo"],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    // The fixtures name languages of the table, so this does not fail. If it does, the error
    // goes to the page's log (gallery has no tracing dependency), where it is shown.
    let log = i18n::set_language(start_language(fixture))
        .err()
        .map(|error| format!("error: {error}"))
        .into_iter()
        .collect();
    Box::new(I18nPage { log })
}

/// The messages of the page: switch to the language with this tag.
#[derive(Debug, Clone)]
enum Msg {
    Switch(&'static str),
}

/// The page: the state of the language, the buttons, then the samples.
struct I18nPage {
    /// Log lines not taken yet.
    log: Vec<String>,
}

impl PageView for I18nPage {
    fn view(&self) -> Element<'_, PageMsg> {
        let tag = i18n::current_language();
        let name = i18n::language_name(tag).unwrap_or(tag);
        let direction = match i18n::direction() {
            Direction::Ltr => "LTR",
            Direction::Rtl => "RTL",
        };
        // Rows of LANGUAGES_PER_ROW buttons: one long row squeezes the late buttons to 0 px.
        let mut buttons = i18n::languages_with_qa().into_iter().map(|language| {
            button::secondary(language.tag, Some(PageMsg::new(Msg::Switch(language.tag)))).into()
        });
        let mut rows: Vec<Element<'_, PageMsg>> = Vec::new();
        loop {
            let chunk: Vec<Element<'_, PageMsg>> =
                buttons.by_ref().take(LANGUAGES_PER_ROW).collect();
            if chunk.is_empty() {
                break;
            }
            rows.push(row(chunk).spacing(8).into());
        }

        let mut samples = column![
            text(format!("Language: {tag} ({name})")),
            text(format!("Direction: {direction}")),
            text(format!("Revision: {}", i18n::revision())),
            column(rows).spacing(8),
            text("Samples"),
            text(t!("w5-composer-placeholder")),
            text(t!("w5-emoji-search")),
            text(t!("w5-emoji-group-smileys")),
            text(t!("w5-test-greeting", name = "Ada")),
        ]
        .spacing(8);
        for count in COUNTS {
            samples = samples.push(text(t!("w5-test-count", count = count)));
        }
        samples.into()
    }

    fn update(&mut self, msg: &PageMsg) {
        let Some(Msg::Switch(tag)) = msg.downcast::<Msg>() else {
            return;
        };
        match i18n::set_language(tag) {
            Ok(()) => self
                .log
                .push(format!("language: {}", i18n::current_language())),
            Err(error) => self.log.push(format!("error: {error}")),
        }
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::transcript;

    fn dump(page: &mut dyn PageView) -> String {
        transcript(page, None).unwrap_or_else(|e| panic!("dump: {e}"))
    }

    fn switch(page: &mut dyn PageView, tag: &'static str) {
        page.update(&PageMsg::new(Msg::Switch(tag)));
    }

    #[test]
    fn every_fixture_renders() {
        let _isolation = i18n::isolate_for_tests();
        for fixture in ["default", "pseudo"] {
            let mut page = build(fixture);
            assert!(!dump(page.as_mut()).is_empty(), "fixture {fixture}");
        }
        assert!(i18n::set_language("en").is_ok());
    }

    #[test]
    fn switching_to_the_pseudo_locale_changes_the_samples_and_keeps_the_plurals() {
        let _isolation = i18n::isolate_for_tests();
        let mut page = build("default");
        let english = dump(page.as_mut());
        assert!(english.contains("Send a message…"), "{english}");
        assert!(english.contains("3 items"), "{english}");

        switch(page.as_mut(), "en-XA");
        let pseudo = dump(page.as_mut());
        assert!(!pseudo.contains("Send a message…"), "{pseudo}");
        assert!(pseudo.contains("[Šéñđ"), "{pseudo}");
        // Formatted by Fluent first, then accented: the plural form is still the right one.
        assert!(pseudo.contains("[3 íŧéḿš]"), "{pseudo}");
        assert!(pseudo.contains("[1 íŧéḿ]"), "{pseudo}");
        assert!(pseudo.contains("Language: en-XA"), "{pseudo}");

        switch(page.as_mut(), "en");
        let back = dump(page.as_mut());
        assert!(back.contains("Send a message…"), "{back}");
        assert!(back.contains("3 items"), "{back}");
        assert!(back.contains("Language: en (English)"), "{back}");
        assert_eq!(i18n::current_language(), "en");
    }

    #[test]
    fn a_switch_is_logged_once_and_taken_once() {
        let _isolation = i18n::isolate_for_tests();
        let mut page = build("default");
        switch(page.as_mut(), "en-XA");
        assert_eq!(page.take_log(), vec!["language: en-XA".to_owned()]);
        assert!(page.take_log().is_empty());
        switch(page.as_mut(), "en");
    }

    #[test]
    fn an_unknown_language_is_logged_and_changes_nothing() {
        let _isolation = i18n::isolate_for_tests();
        let mut page = build("default");
        let revision = i18n::revision();
        switch(page.as_mut(), "xx-YY");
        let log = page.take_log();
        assert_eq!(log.len(), 1);
        assert!(log[0].starts_with("error: "), "{log:?}");
        assert_eq!(i18n::current_language(), "en");
        assert_eq!(i18n::revision(), revision);
    }

    #[test]
    fn the_pseudo_fixture_starts_in_the_pseudo_locale() {
        let _isolation = i18n::isolate_for_tests();
        let mut page = build("pseudo");
        assert_eq!(i18n::current_language(), "en-XA");
        assert!(dump(page.as_mut()).contains("Language: en-XA"));
        assert!(i18n::set_language("en").is_ok());
    }
}
