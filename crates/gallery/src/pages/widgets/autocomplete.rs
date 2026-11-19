//! Gallery page of the autocomplete popup (W5 5.8): a composer with the popup drawn under it. The
//! page plays the app: it feeds the composer's text and caret to the popup, answers its queries
//! from the fixture (users, rooms, commands; emoji come from the built-in provider), applies the
//! accepted choice to the composer, and logs what happened. Keys go through the composer, as in
//! the app. Fixtures are plain data (see `fixtures::widgets::autocomplete`); no network.
//!
//! Exception to the "no literal strings" rule: the log lines ("Query: ...", "Accepted: ...",
//! "Sent: ...") and the "Caret: ..." label are gallery scaffolding, not app UI, so they are
//! literals and not `t!` strings.

use iced::Element;
use iced::widget::{column, text};
use ui::theme;
use ui::widgets::autocomplete::{self, Item, Kind, Out, Suggestions};
use ui::widgets::composer::{self, Message as ComposerMessage};

use crate::fixtures::widgets::autocomplete::{Start, start};
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `users` (default), `rooms`, `emoji`, `custom` (a `:` query with
/// custom emoji after the standard ones), `commands`, `commands_long` (a `/` alone: more commands
/// than the popup shows), `empty` (no match) and `long` (more matches than the popup shows).
pub fn page() -> Page {
    Page {
        name: "autocomplete",
        fixtures: &[
            "users",
            "rooms",
            "emoji",
            "custom",
            "commands",
            "commands_long",
            "empty",
            "long",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    Box::new(AutocompletePage::new(fixture))
}

/// The page: the composer, the popup, the completions the fixture answers with, and the log.
struct AutocompletePage {
    composer: composer::State,
    popup: autocomplete::State,
    data: Start,
    /// Events since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl AutocompletePage {
    fn new(fixture: &str) -> Self {
        let data = start(fixture);
        let mut composer = composer::State::new();
        composer.set_text(&data.text);
        let mut popup = autocomplete::State::default();
        popup.set_custom_emoji(data.custom.clone());
        let mut page = Self {
            composer,
            popup,
            data,
            log: Vec::new(),
        };
        page.settle();
        page
    }

    /// Brings the popup and the composer up to date until neither has anything left to say.
    fn settle(&mut self) {
        loop {
            self.popup
                .on_text(&self.composer.text(), self.composer.caret_byte());
            for key in self.composer.take_autocomplete_keys() {
                self.popup.update(autocomplete::Message::Key(key));
            }
            let from_composer = self.composer.take_outbox();
            let from_popup = self.popup.take_outbox();
            if from_composer.is_empty() && from_popup.is_empty() {
                break;
            }
            for out in from_composer {
                self.on_composer(out);
            }
            for out in from_popup {
                self.on_popup(out);
            }
        }
        self.composer.set_autocomplete(self.popup.routing());
    }

    fn on_composer(&mut self, out: composer::Out) {
        if let composer::Out::Submit { text, .. } = out {
            self.log.push(format!("Sent: {text}"));
            self.composer.clear();
        }
    }

    fn on_popup(&mut self, out: Out) {
        match out {
            Out::Query { kind, query } => {
                self.log.push(format!(
                    "Query: {}/{query}",
                    format!("{kind:?}").to_lowercase()
                ));
                let items = self.answer(kind, &query);
                self.popup
                    .set_suggestions(Suggestions { kind, query, items });
            }
            Out::Accepted { trigger, item } => {
                self.log.push(format!("Accepted: {}", item.text));
                let _ = autocomplete::apply(&mut self.composer, &trigger, &item);
            }
        }
    }

    /// The fixture's completions of `query` for `kind`: those whose text or label contains it,
    /// ignoring case. Emoji are never asked for.
    fn answer(&self, kind: Kind, query: &str) -> Vec<Item> {
        let pool = match kind {
            Kind::User => &self.data.users,
            Kind::Room => &self.data.rooms,
            Kind::Command => &self.data.commands,
            Kind::Emoji => return Vec::new(),
        };
        let needle = query.to_lowercase();
        pool.iter()
            .filter(|item| {
                item.text.to_lowercase().contains(&needle)
                    || item.label.to_lowercase().contains(&needle)
            })
            .cloned()
            .collect()
    }
}

impl PageView for AutocompletePage {
    fn view(&self) -> Element<'_, PageMsg> {
        let spacing = theme::active().space.x3;
        let editor = composer::view(&self.composer, theme::active()).map(PageMsg::new);
        let popup = autocomplete::view(&self.popup, theme::active()).map(PageMsg::new);
        column![
            editor,
            popup,
            text(format!("Caret: {}", self.composer.caret_byte()))
        ]
        .spacing(spacing)
        .into()
    }

    /// Applies a composer message or a popup message, then the events it caused.
    fn update(&mut self, msg: &PageMsg) {
        if let Some(message) = msg.downcast::<ComposerMessage>() {
            // The task of a decoded thumbnail is dropped: the gallery has no runtime to run it.
            let _ = self.composer.update(message.clone());
            self.settle();
        } else if let Some(message) = msg.downcast::<autocomplete::Message>() {
            self.popup.update(message.clone());
            self.settle();
        }
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use ui::widgets::autocomplete::{Key, MAX_ROWS};

    use super::*;

    const FIXTURES: [&str; 8] = [
        "users",
        "rooms",
        "emoji",
        "custom",
        "commands",
        "commands_long",
        "empty",
        "long",
    ];

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        crate::harness::transcript(page.as_mut(), None).expect("dump")
    }

    /// A key of the composer, as the composer sends it while the popup is open.
    fn composer_key(page: &mut AutocompletePage, key: Key) {
        page.update(&PageMsg::new(ComposerMessage::Autocomplete(key)));
    }

    fn type_text(page: &mut AutocompletePage, text: &str) {
        for c in text.chars() {
            let msg = ComposerMessage::Edit(iced::widget::text_editor::Action::Edit(
                iced::widget::text_editor::Edit::Insert(c),
            ));
            page.update(&PageMsg::new(msg));
        }
    }

    #[test]
    fn every_fixture_builds_and_draws_its_popup() {
        for fixture in FIXTURES {
            let out = dump(fixture);
            assert!(out.contains("Caret:"), "{fixture}:\n{out}");
        }
        assert!(dump("users").contains("Alice Martin"));
        assert!(dump("rooms").contains("General"));
        assert!(dump("emoji").contains("Emoji"));
        assert!(dump("commands").contains("shrug"));
        assert!(dump("empty").contains("No results"));
    }

    #[test]
    fn the_users_fixture_opens_with_its_matches() {
        let page = AutocompletePage::new("users");
        assert!(page.popup.wants_keys());
        assert_eq!(page.popup.items().len(), 3);
        assert_eq!(page.composer.caret_byte(), "hello @al".len());
        assert!(page.log.contains(&"Query: user/al".to_owned()));
    }

    #[test]
    fn the_empty_fixture_shows_no_results_and_keeps_the_keys() {
        let page = AutocompletePage::new("empty");
        assert!(page.popup.is_open());
        assert!(!page.popup.wants_keys());
    }

    #[test]
    fn escape_closes_a_popup_with_no_rows_and_keeps_the_text() {
        let mut page = AutocompletePage::new("empty");
        assert!(page.popup.is_open());
        assert!(!page.popup.wants_keys());
        composer_key(&mut page, Key::Dismiss);
        assert!(!page.popup.is_open());
        assert_eq!(page.composer.text(), "hello @zz");
    }

    #[test]
    fn long_user_answers_are_cut_to_the_popup_rows() {
        let page = AutocompletePage::new("long");
        assert_eq!(page.popup.items().len(), MAX_ROWS);
        assert_eq!(page.popup.visible().len(), MAX_ROWS);
        assert!(!dump("long").contains("Julia Costa"));
    }

    #[test]
    fn commands_long_keeps_every_command_and_shows_a_window() {
        let page = AutocompletePage::new("commands_long");
        assert!(page.popup.items().len() > MAX_ROWS);
        assert_eq!(page.popup.visible().len(), MAX_ROWS);
        let out = dump("commands_long");
        assert!(out.contains("shrug"), "{out}");
        assert!(
            !out.contains("Invite a user"),
            "the last command is below the window:\n{out}"
        );
    }

    #[test]
    fn the_keys_wrap_around_the_rows() {
        let mut page = AutocompletePage::new("users");
        composer_key(&mut page, Key::Up);
        assert_eq!(page.popup.selected(), 2);
        composer_key(&mut page, Key::Down);
        assert_eq!(page.popup.selected(), 0);
    }

    #[test]
    fn accepting_applies_the_user_with_a_trailing_space() {
        let mut page = AutocompletePage::new("users");
        composer_key(&mut page, Key::Accept);
        assert_eq!(page.composer.text(), "hello @alice:example.org ");
        assert_eq!(page.composer.caret_byte(), page.composer.text().len());
        assert!(!page.popup.is_open());
        assert!(
            page.log
                .contains(&"Accepted: @alice:example.org".to_owned())
        );
    }

    #[test]
    fn down_then_accept_applies_the_chosen_row() {
        let mut page = AutocompletePage::new("users");
        composer_key(&mut page, Key::Down);
        composer_key(&mut page, Key::Accept);
        assert_eq!(page.composer.text(), "hello @alfred:example.org ");
    }

    #[test]
    fn escape_closes_the_popup_and_keeps_the_text() {
        let mut page = AutocompletePage::new("users");
        composer_key(&mut page, Key::Dismiss);
        assert!(!page.popup.is_open());
        assert_eq!(page.composer.text(), "hello @al");
        assert!(!page.popup.wants_keys());
        type_text(&mut page, "i");
        assert!(!page.popup.is_open(), "the same token stays closed");
    }

    #[test]
    fn typing_a_new_query_reopens_the_popup() {
        let mut page = AutocompletePage::new("users");
        composer_key(&mut page, Key::Dismiss);
        type_text(&mut page, " @ju");
        assert!(page.popup.wants_keys());
        assert_eq!(page.popup.items().len(), 1);
    }

    #[test]
    fn an_emoji_is_inserted_as_its_glyph() {
        let mut page = AutocompletePage::new("emoji");
        assert!(page.popup.wants_keys());
        composer_key(&mut page, Key::Accept);
        let text = page.composer.text();
        assert!(text.starts_with("ok "), "{text:?}");
        assert!(text.ends_with(' '), "{text:?}");
        assert!(!text.contains(":wa"), "{text:?}");
    }

    #[test]
    fn custom_rows_follow_the_standard_ones() {
        let page = AutocompletePage::new("custom");
        let items = page.popup.items();
        let first_custom = items
            .iter()
            .position(|item| item.emoticon.is_some())
            .expect("a custom row");
        assert!(first_custom > 0, "the standard emoji come first");
        assert!(
            items[..first_custom]
                .iter()
                .all(|item| item.emoticon.is_none())
        );
        assert!(
            items[first_custom..]
                .iter()
                .all(|item| item.emoticon.is_some())
        );
        assert!(dump("custom").contains("hedgehogwave"));
    }

    #[test]
    fn accepting_a_custom_row_inserts_its_shortcode() {
        let mut page = AutocompletePage::new("custom");
        let first_custom = page
            .popup
            .items()
            .iter()
            .position(|item| item.emoticon.is_some())
            .expect("a custom row");
        for _ in 0..first_custom {
            composer_key(&mut page, Key::Down);
        }
        composer_key(&mut page, Key::Accept);
        assert!(
            page.composer.text().starts_with("ok :hedgehogwave:"),
            "{:?}",
            page.composer.text()
        );
        assert!(page.log.contains(&"Accepted: :hedgehogwave:".to_owned()));
    }

    #[test]
    fn enter_sends_when_the_popup_has_no_rows() {
        let mut page = AutocompletePage::new("empty");
        let _ = page.take_log();
        page.update(&PageMsg::new(ComposerMessage::Submit));
        assert_eq!(page.take_log(), vec!["Sent: hello @zz".to_owned()]);
    }

    #[test]
    fn a_space_after_the_query_closes_the_popup() {
        let mut page = AutocompletePage::new("users");
        type_text(&mut page, " ");
        assert!(!page.popup.is_open());
        assert_eq!(page.composer.caret_byte(), page.composer.text().len());
    }
}
