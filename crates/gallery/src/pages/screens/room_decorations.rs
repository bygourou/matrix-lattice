//! Gallery page of the message tile decorations (W6, task 6.4c2): the reply preview, the
//! edited marker, the shield, the reactions, the send status, the upload progress, the thread
//! summary and the read receipts. Each
//! fixture is one message drawn by the tile state, which places the decorations around its
//! body. The page keeps the tile state; the decoration clicks are logged, not sent to a core.
//! Fixtures are plain `lattice_core::api` rows; no network.

use iced::Element;
use iced::widget::column;
use lattice_core::api::RoomId;
use lattice_core::api::timeline::TimelineItem;
use ui::app;
use ui::display_prefs::{DisplayPrefs, MessageLayout};
use ui::extensions::{ExtCtx, Extensions};
use ui::screens::call;
use ui::screens::extras;
use ui::screens::room;
use ui::screens::room::tiles;

use crate::fixtures::screens::room_decorations as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `reply_loaded` (a quote with its body), `reply_unloaded` (the
/// replied-to event is not loaded), `edited`, `reactions` (two reactions, one of them the
/// user's), `sending` (own, being sent), `failed` (own, failed: Retry and Cancel), `receipts`
/// (five readers: three avatars and "+2"), `shield_warning` (a red shield), `uploading` (own,
/// being sent, 40% uploaded), `thread_summary` (a root with three replies),
/// `thread_summary_media` (one reply, an image with its type prefix) and
/// `thread_summary_bubble` (the thread summary in the bubble layout).
pub fn page() -> Page {
    Page {
        name: "room_decorations",
        fixtures: &[
            "reply_loaded",
            "reply_unloaded",
            "reply_continued",
            "edited",
            "reactions",
            "sending",
            "uploading",
            "failed",
            "thread_summary",
            "thread_summary_media",
            "thread_summary_bubble",
            "receipts",
            "shield_warning",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    Box::new(decorations_page(fixture))
}

/// The page of `fixture`, with the tile state of its rows.
fn decorations_page(fixture: &str) -> DecorationsPage {
    let items = fixtures::items(fixture);
    let mut state = tiles::State::default();
    state.regroup(&items);
    if fixture == "thread_summary_bubble" {
        state.set_prefs(
            DisplayPrefs {
                layout: MessageLayout::Bubble,
                ..DisplayPrefs::default()
            },
            &items,
        );
    }
    if let Some((key, sent, total)) = fixtures::upload(fixture) {
        state.set_upload(key, sent, total);
    }
    DecorationsPage {
        room: RoomId::from("!room:example.org"),
        items,
        state,
        ext: Extensions::new(),
        extras: extras::State::default(),
        call: call::State,
        log: Vec::new(),
    }
}

/// The page: the rows of the fixture drawn by the tile state, and the messages it receives.
struct DecorationsPage {
    room: RoomId,
    items: Vec<TimelineItem>,
    state: tiles::State,
    ext: Extensions,
    extras: extras::State,
    call: call::State,
    /// Messages received since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl PageView for DecorationsPage {
    fn view(&self) -> Element<'_, PageMsg> {
        let ctx = ExtCtx {
            extras: &self.extras,
            call: &self.call,
        };
        let rows: Vec<Element<'_, app::Message>> = self
            .items
            .iter()
            .map(|item| self.state.view(item, &self.room, &self.ext, &ctx))
            .collect();
        let content: Element<'_, app::Message> = column(rows).into();
        content.map(PageMsg::new)
    }

    /// Applies a tile message to the tile state and logs it.
    fn update(&mut self, msg: &PageMsg) {
        let Some(app::Message::Room(room::Message::Tile(message))) = msg.downcast::<app::Message>()
        else {
            return;
        };
        self.log.push(format!("tile: {message:?}"));
        let _ = self.state.update(message.clone());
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
        harness::transcript(page.as_mut(), None).expect("dump")
    }

    #[test]
    fn every_fixture_renders() {
        for fixture in page().fixtures {
            let out = dump(fixture);
            assert!(out.contains("Hello, see you there"), "{fixture}:\n{out}");
        }
    }

    #[test]
    fn reply_loaded_shows_the_quote() {
        let out = dump("reply_loaded");
        assert!(out.contains("Bob"), "{out}");
        assert!(out.contains("Shall we move the sync to Thursday?"), "{out}");
        assert!(out.contains("…"), "the long excerpt is cut: {out}");
    }

    #[test]
    fn reply_continuing_a_run_keeps_its_quote() {
        let out = dump("reply_continued");
        assert!(out.contains("Shall we move the sync to Thursday?"), "{out}");
    }

    #[test]
    fn reply_unloaded_shows_the_placeholder() {
        let out = dump("reply_unloaded");
        assert!(out.contains("In reply to a message"), "{out}");
    }

    #[test]
    fn edited_shows_the_marker() {
        assert!(dump("edited").contains("(edited)"));
        assert!(!dump("reply_unloaded").contains("(edited)"));
    }

    #[test]
    fn reactions_show_the_count_of_each_group() {
        let out = dump("reactions");
        // The emoji (emoji font) and the count are two texts of the pill.
        assert!(out.contains("text \"👍\""), "{out}");
        assert!(out.contains("text \"3\""), "{out}");
        assert!(out.contains("text \"🎉\""), "{out}");
    }

    #[test]
    fn sending_shows_the_status() {
        let out = dump("sending");
        assert!(out.contains("Sending…"), "{out}");
        assert!(!out.contains("Failed to send"), "{out}");
    }

    #[test]
    fn failed_shows_retry_and_cancel() {
        let out = dump("failed");
        assert!(out.contains("Failed to send"), "{out}");
        assert!(out.contains("Retry"), "{out}");
        assert!(out.contains("Cancel"), "{out}");
    }

    #[test]
    fn receipts_cap_the_avatars_with_a_count() {
        let out = dump("receipts");
        assert!(out.contains("+2"), "{out}");
    }

    #[test]
    fn uploading_shows_the_progress() {
        let out = dump("uploading");
        assert!(out.contains("Uploading 40%"), "{out}");
        assert!(out.contains("Cancel"), "{out}");
    }

    #[test]
    fn thread_summary_shows_the_replies() {
        let out = dump("thread_summary");
        assert!(out.contains("3 replies"), "{out}");
        assert!(out.contains("Bob"), "{out}");
        assert!(out.contains("Agreed, the smaller avatars"), "{out}");
    }

    #[test]
    fn thread_summary_media_shows_the_type_prefix() {
        let out = dump("thread_summary_media");
        assert!(out.contains("1 reply"), "{out}");
        assert!(
            out.contains("Image: les-nuls-cite-de-la-peur.gif"),
            "{out}"
        );
    }

    #[test]
    fn thread_summary_renders_in_the_bubble_layout() {
        let out = dump("thread_summary_bubble");
        assert!(out.contains("3 replies"), "{out}");
    }

    #[test]
    fn edited_message_has_no_send_status_nor_receipts() {
        let out = dump("edited");
        assert!(!out.contains("Failed to send"), "{out}");
        assert!(!out.contains("Retry"), "{out}");
        assert!(!out.contains("Sending…"), "{out}");
    }
}
