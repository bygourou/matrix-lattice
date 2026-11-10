//! Gallery page of the tile actions: hover bar and context menu (W6, task 6.4c1). The page keeps
//! the actions state: its messages are applied to it, and the commands and intents they queue
//! are logged. The hover bar only shows while the pointer is over a tile, so the `bar` fixture
//! draws the bars above the tiles (through `bar_preview`) and the other fixtures show the menus.
//! Fixtures are plain `lattice_core::api` data; no network.

use iced::alignment::Horizontal;
use iced::widget::{column, container, stack, text};
use iced::{Element, Length, Point};
use lattice_core::api::RoomId;
use ui::app;
use ui::extensions::{ExtCtx, Extensions};
use ui::screens::call;
use ui::screens::extras;
use ui::screens::room::actions::Message as ActionMessage;
use ui::screens::room::actions::{State, Target};
use ui::theme;

use crate::fixtures::screens::room_actions::{self as fixtures, Tile};
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `default` (no menu open), `menu_open` (the context menu of the own
/// message), `remove_confirm` (the removal confirmation of the own message), `failed_echo`
/// (the context menu of the failed local echo, with retry and cancel) and `bar` (the hover bars
/// of every tile, drawn above them).
pub fn page() -> Page {
    Page {
        name: "room_actions",
        fixtures: &[
            "default",
            "menu_open",
            "remove_confirm",
            "failed_echo",
            "bar",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let scene = fixtures::scene(fixture);
    let target = |index: usize| Target {
        room: scene.room.clone(),
        key: scene.tiles[index].event.key.clone(),
    };
    let mut state = State::default();
    match fixture {
        "menu_open" => state.update(ActionMessage::OpenMenu {
            target: target(fixtures::OWN),
            at: Point::new(360.0, 180.0),
        }),
        "remove_confirm" => state.update(ActionMessage::AskRemove(target(fixtures::OWN))),
        "failed_echo" => state.update(ActionMessage::OpenMenu {
            target: target(fixtures::FAILED),
            at: Point::new(360.0, 260.0),
        }),
        _ => {}
    }
    Box::new(ActionsPage {
        state,
        extensions: Extensions::new(),
        extras: extras::State::default(),
        call: call::State,
        room: scene.room,
        tiles: scene.tiles,
        bars: fixture == "bar",
        log: Vec::new(),
    })
}

/// The page: the tiles of the room with their actions, the state of the actions, and the log
/// of the commands and intents they queue.
struct ActionsPage {
    state: State,
    extensions: Extensions,
    extras: extras::State,
    call: call::State,
    room: RoomId,
    tiles: Vec<Tile>,
    /// Whether the hover bars are drawn above every tile (the `bar` fixture).
    bars: bool,
    /// Commands and intents queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

/// The messages of the page: the actions' own, and the others the tiles can send (none here).
#[derive(Debug, Clone)]
enum Msg {
    Action(ActionMessage),
    Other,
}

impl PageView for ActionsPage {
    fn view(&self) -> Element<'_, PageMsg> {
        let ctx = ExtCtx {
            extras: &self.extras,
            call: &self.call,
        };
        let spacing = theme::active().space.x3;
        let rows: Vec<Element<'_, app::Message>> = self
            .tiles
            .iter()
            .map(|tile| {
                let body = tile_view(tile);
                if self.bars {
                    match self.state.bar_preview(&self.room, &tile.event) {
                        Some(bar) => column![
                            container(bar)
                                .width(Length::Fill)
                                .align_x(Horizontal::Right),
                            body
                        ]
                        .into(),
                        None => body,
                    }
                } else {
                    self.state
                        .decorate(&self.room, &tile.event, body, &self.extensions, &ctx)
                }
            })
            .collect();
        let timeline = column(rows)
            .spacing(spacing)
            .padding(spacing)
            .width(Length::Fill);
        let mut layers: Vec<Element<'_, app::Message>> = vec![timeline.into()];
        if let Some(overlay) = self.state.overlay() {
            layers.push(overlay);
        }
        Element::from(stack(layers)).map(map_message)
    }

    /// Applies an action message. The copy is not run (the gallery has no runtime), and the
    /// commands and intents it queued are logged.
    fn update(&mut self, msg: &PageMsg) {
        let Some(Msg::Action(message)) = msg.downcast::<Msg>() else {
            return;
        };
        self.state.update(message.clone());
        let _ = self.state.take_task();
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

/// A plain tile: the sender, the body and the send status. The actions wrap it.
fn tile_view(tile: &Tile) -> Element<'_, app::Message> {
    column![
        text(tile.sender.as_str()).size(13),
        text(tile.body.as_str()),
        text(tile.status.as_str()).size(12)
    ]
    .into()
}

/// Turns an app message of the page into a page message.
fn map_message(message: app::Message) -> PageMsg {
    match message {
        app::Message::Room(ui::screens::room::Message::Action(action)) => {
            PageMsg::new(Msg::Action(action))
        }
        _ => PageMsg::new(Msg::Other),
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
    fn default_draws_the_tiles_without_menu() {
        let out = dump("default");
        assert!(out.contains("Hi, how are you?"), "{out}");
        assert!(!out.contains("Remove"), "{out}");
    }

    #[test]
    fn menu_open_lists_the_own_message_entries() {
        let out = dump("menu_open");
        for wanted in ["Reply", "Copy text", "Copy link", "Remove"] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
    }

    #[test]
    fn remove_confirm_asks_before_removing() {
        let out = dump("remove_confirm");
        assert!(out.contains("Remove message?"), "{out}");
    }

    #[test]
    fn failed_echo_offers_retry() {
        let out = dump("failed_echo");
        assert!(out.contains("Retry"), "{out}");
        assert!(out.contains("Cancel"), "{out}");
    }

    #[test]
    fn bar_fixture_draws_the_quick_reactions_and_no_removal() {
        let out = dump("bar");
        assert!(out.contains("👍"), "{out}");
        assert!(!out.contains("Remove"), "{out}");
    }

    #[test]
    fn confirming_the_removal_logs_a_redact() {
        let mut page = build("remove_confirm");
        page.update(&PageMsg::new(Msg::Action(ActionMessage::ConfirmRemove)));
        let log = page.take_log();
        assert!(log.iter().any(|line| line.contains("Redact")), "{log:?}");
    }
}
