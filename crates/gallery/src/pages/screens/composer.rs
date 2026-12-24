//! Gallery page of the composer (W6, task 6.5a): the reply and edit banners over the composer
//! widget, the emoji and send buttons. The page keeps the composer state: its messages are
//! applied to it, and the commands and intents they queue are logged. Fixtures are plain
//! `core_api` data; no network.

use std::sync::Arc;

use core_api::{Event, ExtrasEvt};
use iced::widget::text_editor::{Action, Edit, Motion};
use iced::{Element, Point, Rectangle, Size};
use ui::app;
use ui::extensions::{ExtCtx, Extensions};
use ui::host::{SpellChecker, SpellSuggester};
use ui::screens::composer::{Message as ComposerMessage, State};
use ui::screens::extras;
use ui::widgets::composer::{Message as EditorMessage, RichAction};

use crate::fixtures::extras as extras_fixtures;
use crate::fixtures::screens::composer as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `empty` (an open room, nothing typed), `with_text` (a draft),
/// `replying` (the banner of a reply to another user's message), `editing` (the banner of an
/// edit, with the message in the editor), `attach_open` (the attach menu shown), `thread` (the
/// composer of a thread: the attach menu offers only a poll), `formatting` (the format bar shown, with "hello"
/// selected in "say hello"), `no_room` (no joined room open: nothing shown), `spelling` (the
/// spelling popover open on the misspelled "Teh", with its replacements) and `spelling_none` (the
/// same, for a word with no replacement), `recording` (a voice message recorded: the recording bar
/// shows in place of the field), `rich_toolbar` (rich mode, the rich format bar shown, "hello"
/// selected and in bold), `rich_editing` (an edit of a formatted message, in rich mode) and
/// `rich_replying` (a reply, typed in rich mode), `rich_lists` (rich mode, the bar shown, the
/// caret in a bulleted list item with "hello" in bold: the list and bold buttons active),
/// `rich_link` (rich mode, the link dialog open on "docs" with the text not in a link),
/// `scheduled` (the "2 scheduled" banner of the room), `schedule_menu` (the schedule menu
/// open beside Send, over a typed message) and `thread_gif` (the thread composer with the GIF
/// button, the GifPicker mod on).
pub fn page() -> Page {
    Page {
        name: "composer_area",
        fixtures: &[
            "empty",
            "with_text",
            "replying",
            "editing",
            "attach_open",
            "thread",
            "formatting",
            "no_room",
            "spelling",
            "spelling_none",
            "recording",
            "rich_toolbar",
            "rich_editing",
            "rich_replying",
            "rich_lists",
            "rich_link",
            "scheduled",
            "schedule_menu",
            "thread_gif",
            "split_parts",
            "split_edit",
            "custom_autocomplete",
            "narrow",
            "thread_narrow",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut state = State::default();
    if fixture != "no_room" {
        state.set_room(Some(fixtures::room()));
    }
    match fixture {
        "spelling" => spelling(&mut state, true),
        "spelling_none" => spelling(&mut state, false),
        "recording" => state.set_recording(Some(fixtures::recording())),
        "with_text" => type_text(&mut state, "Draft, not sent yet"),
        "replying" => {
            let _ = state.reply_to(&fixtures::alice_message());
        }
        "editing" => {
            let _ = state.edit(&fixtures::own_message());
        }
        "attach_open" => {
            let _ = state.update(ComposerMessage::ToggleAttachMenu);
        }
        "scheduled" => state.set_scheduled(2),
        "schedule_menu" => {
            type_text(&mut state, "lunch at noon?");
            let _ = state.update(ComposerMessage::ToggleScheduleMenu);
        }
        "thread" | "thread_narrow" => {
            state.set_thread(Some(fixtures::room()), Some(fixtures::thread_root()));
        }
        "thread_gif" => state.set_thread(Some(fixtures::room()), Some(fixtures::thread_root())),
        "split_parts" => {
            state.set_split_settings(Some(core_api::extras::SplitSettings {
                max_chars: 100,
                keep_formatting: true,
                show_counter: true,
            }));
            type_text(
                &mut state,
                "This is a deliberately long draft that will be split into several messages, with enough words to pass the hundred character limit chosen in the fixture.",
            );
        }
        "custom_autocomplete" => {
            state.set_custom_commands(vec![core_api::extras::CustomCommand {
                id: 1,
                name: "greet".to_owned(),
                expansion: core_api::extras::CommandText("Hi {args}".to_owned()),
                send_immediately: true,
            }]);
            type_text(&mut state, "/gre");
        }
        "split_edit" => {
            state.set_split_settings(Some(core_api::extras::SplitSettings {
                max_chars: 100,
                keep_formatting: true,
                show_counter: false,
            }));
            let _ = state.edit(&fixtures::own_message());
            type_text(
                &mut state,
                "This is a deliberately long edit that passes the hundred character limit chosen in the fixture, so the composer explains that edits are not split.",
            );
        }
        "formatting" => {
            type_text(&mut state, "say hello");
            for _ in 0..5 {
                let _ = state.update(ComposerMessage::Editor(EditorMessage::Edit(
                    Action::Select(Motion::Left),
                )));
            }
            let _ = state.update(ComposerMessage::ToggleFormatting);
        }
        "rich_toolbar" => {
            let _ = state.update(ComposerMessage::ToggleRich);
            type_text(&mut state, "say hello");
            for _ in 0..5 {
                let _ = state.update(ComposerMessage::Editor(EditorMessage::Edit(
                    Action::Select(Motion::Left),
                )));
            }
            let _ = state.update(ComposerMessage::RichFormat(RichAction::Bold));
            let _ = state.update(ComposerMessage::ToggleFormatting);
        }
        "rich_editing" => {
            let _ = state.update(ComposerMessage::ToggleRich);
            let _ = state.edit(&fixtures::own_formatted_message());
        }
        "rich_replying" => {
            let _ = state.update(ComposerMessage::ToggleRich);
            let _ = state.reply_to(&fixtures::alice_message());
            type_text(&mut state, "Doing well, thanks");
            for _ in 0..6 {
                let _ = state.update(ComposerMessage::Editor(EditorMessage::Edit(
                    Action::Select(Motion::Left),
                )));
            }
            let _ = state.update(ComposerMessage::RichFormat(RichAction::Italic));
        }
        "rich_lists" => {
            let _ = state.update(ComposerMessage::ToggleRich);
            type_text(&mut state, "hello");
            for _ in 0..5 {
                let _ = state.update(ComposerMessage::Editor(EditorMessage::Edit(
                    Action::Select(Motion::Left),
                )));
            }
            let _ = state.update(ComposerMessage::RichFormat(RichAction::Bold));
            let _ = state.update(ComposerMessage::Editor(EditorMessage::Edit(Action::Move(
                Motion::End,
            ))));
            let _ = state.update(ComposerMessage::RichFormat(RichAction::UnorderedList));
            type_text(&mut state, "\nsecond item");
            let _ = state.update(ComposerMessage::ToggleFormatting);
        }
        "rich_link" => {
            let _ = state.update(ComposerMessage::ToggleRich);
            type_text(&mut state, "see docs");
            for _ in 0..4 {
                let _ = state.update(ComposerMessage::Editor(EditorMessage::Edit(
                    Action::Select(Motion::Left),
                )));
            }
            let _ = state.update(ComposerMessage::LinkOpen);
        }
        _ => {}
    }
    // The setup is not a user action: its commands are not logged.
    let _ = state.take_outbox();
    let _ = state.take_intents();
    let mut extras = extras::State::default();
    if matches!(fixture, "thread_gif" | "narrow" | "thread_narrow") {
        extras.on_event(&Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: extras_fixtures::default_on().into_iter().collect(),
        }));
    }
    // The narrow fixtures are as wide as the composer's pane in the app: the room pane at the
    // 600 px window minimum, and the 320 px thread panel.
    let pane_width = match fixture {
        "narrow" => Some(308.0),
        "thread_narrow" => Some(320.0),
        _ => None,
    };
    Box::new(ComposerPage {
        state,
        extensions: ui::extensions::new(),
        extras,
        log: Vec::new(),
        pane_width,
    })
}

/// Fills the composer with `text`, as a paste does.
fn type_text(state: &mut State, text: &str) {
    let _ = state.update(ComposerMessage::Editor(EditorMessage::Edit(Action::Edit(
        Edit::Paste(Arc::new(text.to_owned())),
    ))));
}

/// The spelling fixtures: "Teh cat" with "Teh" underlined, and a click on it, as the editor sends
/// it, opens the popover. The popover offers three replacements, or none when `suggest` is false.
fn spelling(state: &mut State, suggest: bool) {
    type_text(state, "Teh cat");
    let checker: Arc<SpellChecker> = Arc::new(|text: &str| {
        text.find("Teh")
            .map(|at| at..at + "Teh".len())
            .into_iter()
            .collect()
    });
    state.set_spell_checker(Some(checker));
    let suggester: Arc<SpellSuggester> = Arc::new(move |_: &str, limit: usize| {
        if !suggest {
            return Vec::new();
        }
        ["The", "Ten", "Tea"]
            .iter()
            .take(limit)
            .map(|word| (*word).to_owned())
            .collect()
    });
    state.set_spell_suggester(Some(suggester));
    let anchor = Rectangle::new(Point::new(40.0, 120.0), Size::new(28.0, 16.0));
    let _ = state.update(ComposerMessage::Editor(EditorMessage::DecorationClicked {
        source: "spelling",
        id: 0,
        anchor,
    }));
}

/// The page: the composer, the extension registry it draws with, and the log of the commands
/// and intents the composer queued.
struct ComposerPage {
    state: State,
    extensions: Extensions,
    extras: extras::State,
    /// Commands and intents queued since the last [`PageView::take_log`].
    log: Vec<String>,
    /// The width of the composer's pane, for the narrow fixtures; full width otherwise.
    pane_width: Option<f32>,
}

/// The messages of the page: the composer's own, and the others the page can receive (none).
#[derive(Debug, Clone)]
enum Msg {
    Composer(ComposerMessage),
    Other,
}

impl PageView for ComposerPage {
    fn view(&self) -> Element<'_, PageMsg> {
        let ctx = ExtCtx::new(&self.extras);
        let view: Element<'_, app::Message> = self
            .state
            .view(&self.extensions, &ctx)
            .map(app::Message::from);
        let view: Element<'_, app::Message> = match self.pane_width {
            Some(width) => iced::widget::container(view)
                .width(iced::Length::Fixed(width))
                .into(),
            None => view,
        };
        view.map(map_message)
    }

    /// Applies a composer message. The copy and the uploads are not run (the gallery has no
    /// runtime); the commands and intents the composer queued are logged.
    fn update(&mut self, msg: &PageMsg) {
        let Some(Msg::Composer(message)) = msg.downcast::<Msg>() else {
            return;
        };
        let _ = self.state.update(message.clone());
        for command in self.state.take_outbox() {
            self.log.push(format!("cmd: {command:?}"));
        }
        for intent in self.state.take_intents() {
            self.log.push(format!("intent: {intent:?}"));
        }
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

/// Turns an app message of the page into a page message.
fn map_message(message: app::Message) -> PageMsg {
    match message {
        app::Message::Composer(message) => PageMsg::new(Msg::Composer(message)),
        _ => PageMsg::new(Msg::Other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness;
    use ui::widgets::composer::FormatAction;

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript(page.as_mut(), None).expect("dump")
    }

    #[test]
    fn empty_shows_the_composer_without_banner() {
        // Send and emoji are icon buttons: their labels are tooltips, not in the transcript.
        let out = dump("empty");
        assert!(!out.contains("Replying to"), "{out}");
        assert!(!out.contains("Editing message"), "{out}");
    }

    #[test]
    fn with_text_has_the_draft_in_the_editor() {
        // The editor draws as a canvas, so the transcript does not show its text: sending it
        // shows what the composer holds.
        let mut page = build("with_text");
        page.update(&PageMsg::new(Msg::Composer(ComposerMessage::Send)));
        let log = page.take_log();
        assert!(
            log.iter().any(|line| line.contains("Draft, not sent yet")),
            "{log:?}"
        );
    }

    #[test]
    fn recording_shows_the_bar_with_the_time() {
        let out = dump("recording");
        assert!(out.contains("0:12"), "{out}");
        assert!(out.contains("Cancel"), "{out}");
        assert!(out.contains("Send"), "{out}");
    }

    #[test]
    fn replying_shows_the_banner_with_the_excerpt() {
        let out = dump("replying");
        assert!(out.contains("Replying to"), "{out}");
        assert!(out.contains("Hi, how are you?"), "{out}");
    }

    #[test]
    fn editing_shows_the_banner_and_sends_the_edit() {
        let out = dump("editing");
        assert!(out.contains("Editing message"), "{out}");
        // The message body is in the editor (a canvas, not in the transcript): sending it
        // shows the edit the composer queues.
        let mut page = build("editing");
        page.update(&PageMsg::new(Msg::Composer(ComposerMessage::Send)));
        let log = page.take_log();
        assert!(
            log.iter()
                .any(|line| line.contains("Edit") && line.contains("Fine, thanks! And you?")),
            "{log:?}"
        );
    }

    #[test]
    fn attach_open_shows_the_attach_menu() {
        let out = dump("attach_open");
        assert!(out.contains("Poll"), "{out}");
        assert!(out.contains("Voice message"), "{out}");
    }

    #[test]
    fn thread_attach_menu_offers_a_poll() {
        let mut page = build("thread");
        let out = harness::transcript(page.as_mut(), None).expect("dump");
        assert!(!out.contains("Poll"), "{out}");
        // The attach button is there: the menu offers the poll in a thread. The file entry is
        // drawn disabled (files cannot be sent in a thread), so it is not checked here.
        page.update(&PageMsg::new(Msg::Composer(
            ComposerMessage::ToggleAttachMenu,
        )));
        let out = harness::transcript(page.as_mut(), None).expect("dump");
        assert!(out.contains("Poll"), "{out}");
    }

    #[test]
    fn thread_gif_fixture_shows_the_gif_button() {
        let out = dump("thread_gif");
        assert!(out.contains("GIF"), "{out}");
    }

    #[test]
    fn formatting_shows_the_bar_and_formats_the_selection() {
        // The format buttons are icons: their labels are tooltips, not in the transcript.
        let mut page = build("formatting");
        page.update(&PageMsg::new(Msg::Composer(ComposerMessage::Format(
            FormatAction::Bold,
        ))));
        page.update(&PageMsg::new(Msg::Composer(ComposerMessage::Send)));
        let log = page.take_log();
        assert!(
            log.iter().any(|line| line.contains("say **hello**")),
            "{log:?}"
        );
    }

    #[test]
    fn markdown_fixtures_keep_the_markdown_bar() {
        // The rich bar has text buttons ("1.", "{ }"); the Markdown bar has only icons.
        for fixture in ["empty", "with_text", "replying", "editing", "formatting"] {
            let out = dump(fixture);
            assert!(!out.contains("1."), "{fixture}:\n{out}");
        }
    }

    #[test]
    fn rich_toolbar_shows_the_rich_bar_and_bolds_the_selection() {
        let out = dump("rich_toolbar");
        assert!(out.contains("{ }"), "{out}");
        assert!(out.contains("1."), "{out}");
        let mut page = build("rich_toolbar");
        page.update(&PageMsg::new(Msg::Composer(ComposerMessage::Send)));
        let log = page.take_log();
        assert!(
            log.iter()
                .any(|line| line.contains("<strong>hello</strong>")),
            "{log:?}"
        );
    }

    #[test]
    fn rich_lists_shows_the_list_and_sends_the_bold_item_and_the_list() {
        let out = dump("rich_lists");
        assert!(out.contains("•"), "{out}");
        let mut page = build("rich_lists");
        page.update(&PageMsg::new(Msg::Composer(ComposerMessage::Send)));
        let log = page.take_log();
        assert!(
            // Typing at the end of the bold "hello" carries the bold on, as the model does.
            log.iter().any(|line| line.contains(
                "<ul><li><strong>hello</strong></li><li><strong>second item</strong></li></ul>"
            )),
            "{log:?}"
        );
    }

    #[test]
    fn rich_link_shows_the_link_dialog_with_its_text_and_url_fields() {
        let out = dump("rich_link");
        assert!(out.contains("Save"), "{out}");
        assert!(out.contains("Cancel"), "{out}");
        assert!(!out.contains("Remove"), "a new link has no Remove: {out}");
    }

    #[test]
    fn rich_editing_shows_the_banner_and_sends_the_formatted_edit() {
        let out = dump("rich_editing");
        assert!(out.contains("Editing message"), "{out}");
        let mut page = build("rich_editing");
        page.update(&PageMsg::new(Msg::Composer(ComposerMessage::Send)));
        let log = page.take_log();
        assert!(
            log.iter()
                .any(|line| line.contains("Edit") && line.contains("<strong>Fine</strong>")),
            "{log:?}"
        );
    }

    #[test]
    fn rich_replying_shows_the_banner_and_sends_the_reply_as_html() {
        let out = dump("rich_replying");
        assert!(out.contains("Replying to"), "{out}");
        assert!(out.contains("Hi, how are you?"), "{out}");
        let mut page = build("rich_replying");
        page.update(&PageMsg::new(Msg::Composer(ComposerMessage::Send)));
        let log = page.take_log();
        assert!(
            log.iter().any(|line| line.contains("<em>thanks</em>")),
            "{log:?}"
        );
    }

    #[test]
    fn no_room_shows_nothing() {
        let out = dump("no_room");
        assert!(!out.contains("Send"), "{out}");
    }

    #[test]
    fn spelling_shows_the_replacements_of_the_word() {
        let out = dump("spelling");
        for word in ["The", "Ten", "Tea"] {
            assert!(out.contains(word), "{out}");
        }
        assert!(!out.contains("No suggestions"), "{out}");
    }

    #[test]
    fn spelling_none_says_there_is_no_suggestion() {
        let out = dump("spelling_none");
        assert!(out.contains("No suggestions"), "{out}");
    }

    #[test]
    fn picking_a_replacement_replaces_the_word_and_closes_the_popover() {
        let mut page = build("spelling");
        page.update(&PageMsg::new(Msg::Composer(ComposerMessage::SpellingPick(
            0,
        ))));
        let out = harness::transcript(page.as_mut(), None).expect("dump");
        assert!(!out.contains("Ten"), "{out}");
        page.update(&PageMsg::new(Msg::Composer(ComposerMessage::Send)));
        let log = page.take_log();
        assert!(log.iter().any(|line| line.contains("The cat")), "{log:?}");
    }

    #[test]
    fn narrow_fixtures_fold_the_toolbar_into_more_options() {
        for fixture in ["narrow", "thread_narrow"] {
            let out = dump(fixture);
            assert!(out.contains("label \"More options\""), "{fixture}:\n{out}");
            assert!(
                !out.contains("label \"Show formatting\""),
                "{fixture}:\n{out}"
            );
            assert!(out.contains("text \"Send a message"), "{fixture}:\n{out}");
        }
        let wide = dump("empty");
        assert!(wide.contains("label \"Show formatting\""), "{wide}");
        assert!(!wide.contains("label \"More options\""), "{wide}");
    }

    #[test]
    fn opening_more_options_offers_the_secondary_actions() {
        for fixture in ["narrow", "thread_narrow"] {
            let mut page = build(fixture);
            page.update(&PageMsg::new(Msg::Composer(ComposerMessage::MoreMenu(
                true,
            ))));
            let out = harness::transcript(page.as_mut(), None).expect("dump");
            for label in [
                "Show formatting",
                "Rich text editor",
                "Attachment",
                "Poll",
                "GIF",
            ] {
                assert!(out.contains(label), "{fixture}: missing {label}:\n{out}");
            }
        }
        let mut page = build("narrow");
        page.update(&PageMsg::new(Msg::Composer(ComposerMessage::MoreMenu(
            true,
        ))));
        let out = harness::transcript(page.as_mut(), None).expect("dump");
        assert!(out.contains("Schedule message"), "{out}");
    }

    #[test]
    fn sending_logs_a_send_text() {
        let mut page = build("with_text");
        page.update(&PageMsg::new(Msg::Composer(ComposerMessage::Send)));
        let log = page.take_log();
        assert!(log.iter().any(|line| line.contains("SendText")), "{log:?}");
    }
}
