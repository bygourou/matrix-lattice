//! Gallery page of the edit history dialog (W11, task F51): the dialog listing the versions of an
//! edited message, newest first. The page keeps the dialogs state: its messages are applied to it,
//! and the command it queues (the history request) is answered by a fake core, as the app would
//! answer it. Fixtures are plain `lattice_core::api` data; no network. The dark look is the
//! gallery's `--dark` flag.

use iced::Element;
use lattice_core::api::timeline::{EditRevision, TimelineCmd, TimelineEvt};
use lattice_core::api::{Area, Command, ErrorKind, Event};
use ui::screens::message_dialogs::{Message, State};

use crate::fixtures::screens::edit_history_dialog as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `loading` (the history request is not answered yet), `three_versions`
/// (the original and two edits), `rich` (the newest version is formatted), `mentions` (both
/// versions mention the room), `error` (the core refuses the request, and Retry asks again) and
/// `long` (twelve versions, which scroll).
pub fn page() -> Page {
    Page {
        name: "edit_history_dialog",
        fixtures: &[
            "loading",
            "three_versions",
            "rich",
            "mentions",
            "error",
            "long",
        ],
        build,
    }
}

/// What the fake core answers to the history request.
#[derive(Clone)]
enum Answer {
    /// The versions, oldest first.
    Versions(Vec<EditRevision>),
    /// The core refuses the request.
    Refused,
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let answer = match fixture {
        "rich" => Answer::Versions(fixtures::rich_versions()),
        "mentions" => Answer::Versions(fixtures::mention_versions()),
        "error" => Answer::Refused,
        "long" => Answer::Versions(fixtures::long_versions()),
        _ => Answer::Versions(fixtures::three_versions()),
    };
    let mut state = State::default();
    state.open_edit_history(fixtures::message(), false);
    let log = if fixture == "loading" {
        Vec::new()
    } else {
        settle(&mut state, &answer)
    };
    Box::new(EditHistoryPage { state, answer, log })
}

/// Answers the commands the dialog queued with `answer`, and returns their log.
fn settle(state: &mut State, answer: &Answer) -> Vec<String> {
    let mut log = Vec::new();
    for command in state.take_outbox() {
        log.push(format!("cmd: {command:?}"));
        if let Some(event) = respond(answer, &command) {
            state.on_event(&event);
        }
    }
    log
}

/// The core's answer to a history request, if `command` is one.
fn respond(answer: &Answer, command: &Command) -> Option<Event> {
    let Command::Timeline(TimelineCmd::FetchEditHistory { request, event, .. }) = command else {
        return None;
    };
    Some(match answer {
        Answer::Versions(revisions) => Event::Timeline(TimelineEvt::EditHistory {
            request: *request,
            event: event.clone(),
            revisions: revisions.clone(),
        }),
        Answer::Refused => Event::Error {
            area: Area::Timeline,
            request: Some(*request),
            kind: ErrorKind::Network,
        },
    })
}

/// The page: the dialog, its messages wrapped as [`PageMsg`], and the log of its commands.
struct EditHistoryPage {
    state: State,
    /// What the fake core answers to the history requests of this page.
    answer: Answer,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl PageView for EditHistoryPage {
    fn view(&self) -> Element<'_, PageMsg> {
        self.state.view().map(PageMsg::new)
    }

    /// Applies a dialog message, then answers the command it queued (as the core would) and logs
    /// it.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        self.state.update(message.clone());
        let log = settle(&mut self.state, &self.answer);
        self.log.extend(log);
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use ui::screens::message_dialogs::edit_history::{
        DiffOp, Message as HistoryMessage, word_diff,
    };

    use super::*;
    use crate::harness;

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript(page.as_mut(), None).expect("dump")
    }

    /// The position of `needle` in `out`, or a panic naming it.
    fn position(out: &str, needle: &str) -> usize {
        out.find(needle)
            .unwrap_or_else(|| panic!("{needle} missing from:\n{out}"))
    }

    #[test]
    fn loading_fixture_waits_for_the_versions() {
        let out = dump("loading");
        assert!(out.contains("Loading edits"), "{out}");
        assert!(!out.contains("Original"), "{out}");
    }

    #[test]
    fn three_versions_fixture_shows_the_original_last() {
        // The diffs are spans the dump does not print: the original, plain, is what it shows.
        let out = dump("three_versions");
        let label = position(&out, "Original");
        let original = position(&out, "Lunch at the usual place?");
        assert!(label < original, "{out}");
        assert!(!out.contains("Loading edits"), "{out}");
    }

    #[test]
    fn three_versions_fixture_labels_only_the_original() {
        let out = dump("three_versions");
        assert_eq!(out.matches("Original").count(), 1, "{out}");
    }

    #[test]
    fn three_versions_fixture_diffs_insert_and_delete_words() {
        let versions = fixtures::three_versions();
        let second = word_diff(&versions[0].body, &versions[1].body);
        assert!(second.contains(&DiffOp::Delete("place?")), "{second:?}");
        assert!(second.contains(&DiffOp::Insert("12:30?")), "{second:?}");
        let third = word_diff(&versions[1].body, &versions[2].body);
        assert!(third.contains(&DiffOp::Delete("usual")), "{third:?}");
        assert!(third.contains(&DiffOp::Insert("Ramen")), "{third:?}");
    }

    #[test]
    fn rich_fixture_shows_the_formatted_edit_newest_first() {
        // A formatted version keeps its formatting: its text is in the dump, and it is not diffed.
        let out = dump("rich");
        let edit = position(&out, "Bring the");
        let original = position(&out, "Original");
        assert!(out.contains("Ramen Ya"), "{out}");
        assert!(edit < original, "the newest comes first: {out}");
    }

    #[test]
    fn rich_fixture_diffs_the_plain_words_of_the_formatted_version() {
        // The word diff is the one a plain version gets: the formatted one is shown as it is.
        let versions = fixtures::rich_versions();
        let diff = word_diff(&versions[0].body, &versions[1].body);
        assert!(diff.contains(&DiffOp::Insert("Ramen")), "{diff:?}");
        assert!(diff.contains(&DiffOp::Insert("team.")), "{diff:?}");
    }

    #[test]
    fn mentions_fixture_shows_room_mentions() {
        let out = dump("mentions");
        assert!(out.contains("@room lunch at the usual place?"), "{out}");
        assert!(out.contains("Ramen Ya"), "{out}");
    }

    #[test]
    fn error_fixture_offers_a_retry() {
        let out = dump("error");
        assert!(out.contains("Failed to load the edit history"), "{out}");
        assert!(out.contains("Retry"), "{out}");
        assert!(!out.contains("Original"), "{out}");
    }

    #[test]
    fn long_fixture_lists_every_version() {
        let out = dump("long");
        assert!(out.contains("Original"), "{out}");
        // The original is plain, so the dump shows it; the later versions are diffed spans it does
        // not print.
        assert!(out.contains("Version 1:"), "{out}");
        // Each version differs from the one before by its number only: the diff shows it.
        let versions = fixtures::long_versions();
        assert_eq!(versions.len(), 12);
        let diff = word_diff(&versions[10].body, &versions[11].body);
        assert!(diff.contains(&DiffOp::Delete("11:")), "{diff:?}");
        assert!(diff.contains(&DiffOp::Insert("12:")), "{diff:?}");
    }

    #[test]
    fn retry_asks_for_the_versions_again() {
        let mut page = build("error");
        let _ = page.take_log();
        page.update(&PageMsg::new(Message::EditHistory(HistoryMessage::Retry)));
        let log = page.take_log();
        assert_eq!(
            log.iter()
                .filter(|line| line.starts_with("cmd: Timeline(FetchEditHistory"))
                .count(),
            1,
            "{log:?}"
        );
    }
}
