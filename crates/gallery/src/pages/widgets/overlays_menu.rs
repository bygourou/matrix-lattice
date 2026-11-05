//! Gallery page of the menu, context menu and tooltip (W5.3c). The page keeps the open
//! state: a click on the menu button toggles its list, a right click on the area opens the
//! context menu at the pointer, and a chosen action is logged. Fixtures are plain data (see
//! `fixtures::widgets::overlays_menu`); no network.

use iced::alignment::Horizontal;
use iced::widget::{column, container, row, text};
use iced::{Element, Length, Point};
use ui::widgets::button;
use ui::widgets::menu::{ContextMenuState, Item, Menu, context_menu, menu_button};
use ui::widgets::tooltip::{Position, tooltip};

use crate::fixtures::widgets::overlays_menu::{Entry, Scene, scene};
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `closed` (default), `menu_open`, `context_open` and `long`.
pub fn page() -> Page {
    Page {
        name: "overlays_menu",
        fixtures: &["closed", "menu_open", "context_open", "long"],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let Scene {
        menu_open,
        context_at,
        entries,
    } = scene(fixture);
    let mut context = ContextMenuState::default();
    if let Some((x, y)) = context_at {
        context.open(Point::new(x, y));
    }
    Box::new(MenusPage {
        menu_open,
        context,
        entries,
        log: Vec::new(),
    })
}

/// A message of the page, as its controls send it.
#[derive(Debug, Clone)]
enum Msg {
    /// The menu button asks for its list to be shown (`true`) or hidden (`false`).
    Toggle(bool),
    /// A right click on the context area, at this window position.
    Open(Point),
    /// The context menu asks to close.
    Close,
    /// An action of a menu was chosen.
    Choose(&'static str),
}

/// The page: the open state of both menus, the entries, and what the user did.
struct MenusPage {
    menu_open: bool,
    context: ContextMenuState,
    entries: Vec<Entry>,
    /// Events since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl MenusPage {
    /// The entries as menu items. Only enabled actions carry a message.
    fn items(&self) -> Menu<Msg> {
        Menu::new(
            self.entries
                .iter()
                .map(|entry| match entry {
                    Entry::Action {
                        label,
                        destructive,
                        enabled,
                    } => Item::Action {
                        label: (*label).to_owned(),
                        icon: None,
                        on_select: enabled.then_some(Msg::Choose(label)),
                        destructive: *destructive,
                    },
                    Entry::Separator => Item::Separator,
                    Entry::Header(label) => Item::Header((*label).to_owned()),
                })
                .collect(),
        )
    }
}

impl PageView for MenusPage {
    fn view(&self) -> Element<'_, PageMsg> {
        let trigger = button::secondary("Room options", Some(Msg::Toggle(!self.menu_open)));
        let menu = menu_button(trigger, self.items(), self.menu_open, true, Msg::Toggle);

        let area = container(text("Right-click this area for the context menu"))
            .padding(16)
            .width(Length::Fill)
            .height(Length::Fixed(120.0));
        let context = context_menu(area, self.items(), &self.context, Msg::Open, Msg::Close);

        let help = tooltip(
            button::tertiary::<Msg>("Help", None),
            "Explains the room settings",
            Position::Bottom,
        );

        // A label clear of the menus, to press outside them.
        let outside = container(text("Outside area"))
            .width(Length::Fill)
            .align_x(Horizontal::Right);
        let controls = column![menu, context, help]
            .spacing(24)
            .width(Length::Fixed(280.0));
        let content: Element<'_, Msg> = row![controls, outside].spacing(24).into();
        content.map(PageMsg::new)
    }

    /// Applies a message to the open state; logs a chosen action.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Msg>() else {
            return;
        };
        match message {
            Msg::Toggle(open) => self.menu_open = *open,
            Msg::Open(at) => self.context.open(*at),
            Msg::Close => self.context.close(),
            Msg::Choose(label) => self.log.push(format!("chosen: {label}")),
        }
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        crate::harness::transcript(page.as_mut(), None).expect("dump")
    }

    fn scripted(fixture: &str, script: &str) -> String {
        let mut page = build(fixture);
        crate::harness::transcript(page.as_mut(), Some(script)).expect("script")
    }

    #[test]
    fn click_on_the_trigger_opens_the_menu() {
        let out = scripted("closed", "click \"Room options\"\ndump\n");
        assert!(out.contains("msg: Toggle(true)"), "{out}");
        assert!(out.contains("Rename"), "{out}");
        assert!(out.contains("Leave room"), "{out}");
    }

    #[test]
    fn choosing_an_action_logs_it_and_closes_the_menu() {
        let out = scripted("menu_open", "click \"Copy link\"\ndump\n");
        assert!(out.contains("msg: Choose(\"Copy link\")"), "{out}");
        assert!(out.contains("chosen: Copy link"), "{out}");
        assert!(out.contains("msg: Toggle(false)"), "{out}");
    }

    #[test]
    fn escape_closes_the_menu() {
        let out = scripted("menu_open", "key escape\n");
        assert!(out.contains("msg: Toggle(false)"), "{out}");
    }

    #[test]
    fn menu_open_shows_the_items_and_the_disabled_one_sends_nothing() {
        let out = dump("menu_open");
        for wanted in ["Rename", "Copy link", "Mute notifications", "Delete room"] {
            assert!(out.contains(wanted), "{wanted} missing:\n{out}");
        }
        let out = scripted("menu_open", "click \"Mute notifications\"\n");
        assert!(!out.contains("chosen:"), "{out}");
    }

    #[test]
    fn context_open_shows_the_context_menu() {
        let out = dump("context_open");
        assert!(out.contains("Leave room"), "{out}");
        assert!(out.contains("Right-click this area"), "{out}");
    }

    #[test]
    fn press_outside_closes_the_menu() {
        let out = scripted("menu_open", "click \"Outside area\"\n");
        assert!(out.contains("msg: Toggle(false)"), "{out}");
    }

    #[test]
    fn press_on_the_trigger_while_open_closes_it_once() {
        let out = scripted("menu_open", "click \"Room options\"\n");
        assert!(out.contains("msg: Toggle(false)"), "{out}");
        assert!(!out.contains("msg: Toggle(true)"), "{out}");
    }

    /// The harness cannot send a right click, so the context menu is driven at the state
    /// level: the same `update` a right click would call, then the rendered transcript.
    #[test]
    fn right_click_reopens_the_context_menu_at_the_new_point() {
        let mut page = build("closed");
        page.update(&PageMsg::new(Msg::Open(Point::new(160.0, 260.0))));
        let out = crate::harness::transcript(page.as_mut(), Some("dump\n")).expect("dump");
        assert!(out.contains("Leave room"), "{out}");

        page.update(&PageMsg::new(Msg::Close));
        let out = crate::harness::transcript(page.as_mut(), Some("dump\n")).expect("dump");
        assert!(!out.contains("Leave room"), "{out}");

        page.update(&PageMsg::new(Msg::Open(Point::new(40.0, 300.0))));
        let out = crate::harness::transcript(page.as_mut(), Some("dump\n")).expect("dump");
        assert!(out.contains("Leave room"), "{out}");
    }

    #[test]
    fn every_fixture_builds() {
        for fixture in ["closed", "menu_open", "context_open", "long"] {
            let out = dump(fixture);
            assert!(out.contains("Room options"), "{fixture}:\n{out}");
        }
    }
}
