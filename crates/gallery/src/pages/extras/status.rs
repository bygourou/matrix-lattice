//! Gallery page of the Status control (W10.6). The page keeps the screen state: its messages (a
//! status choice) are applied to it, and the commands the screen queues are answered by a fake
//! core that keeps the features and the stored mode, as the app would answer them. The page
//! shows the own avatar's presence dot and the user menu's status choices, both drawn from the
//! extension registries as the app draws them. Fixtures are plain `core_api` data; no
//! network.

use std::collections::BTreeSet;

use core_api::extras::StatusMode;
use core_api::{
    Area, Command, ErrorKind, Event, ExtrasCmd, ExtrasEvt, FeatureId, RequestId, UserId,
};
use iced::Element;
use iced::widget::{column, row};
use ui::app;
use ui::extensions::{ExtCtx, Extensions, UserMenuTarget};
use ui::screens::extras::{Message, SettingsPage, State};
use ui::widgets::{button, menu};

use crate::fixtures::extras as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `off` (the feature is off: no choice, no dot), `automatic` (the
/// default: Automatic ticked, no dot), `busy` (Busy ticked, with its dot), `failed` (the user
/// chose Busy and the core refused it: Automatic stays ticked, with the failure line) and `ghost`
/// (the Ghost mode switch is on: its entry says so, with the status choices).
pub fn page() -> Page {
    Page {
        name: "extras_status",
        fixtures: &["off", "automatic", "busy", "failed", "ghost"],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    Box::new(new_page(fixture))
}

/// The page for `fixture`, with the screen set up as the app sets it after login.
fn new_page(fixture: &str) -> StatusPage {
    let mut page = StatusPage {
        state: State::default(),
        extensions: ui::extensions::new(),
        features: fixtures::status_control_on(),
        stored: StatusMode::Automatic,
        refuse_changes: false,
        log: Vec::new(),
    };
    match fixture {
        "off" => page.features = fixtures::none(),
        "busy" => page.stored = StatusMode::Busy,
        "failed" => page.refuse_changes = true,
        "ghost" => page.features = fixtures::status_and_ghost_on(),
        _ => {}
    }
    page.state.init();
    page.answer_outbox();
    if fixture == "failed" {
        page.apply(Message::SetStatusMode(StatusMode::Busy));
    }
    page
}

/// The page: the screen, the registries it is drawn with, and the core it talks to.
struct StatusPage {
    state: State,
    extensions: Extensions,
    /// The enabled features the fake core stores for the account.
    features: BTreeSet<FeatureId>,
    /// The forced presence mode the fake core stores for the account.
    stored: StatusMode,
    /// Whether the fake core refuses the status changes.
    refuse_changes: bool,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl StatusPage {
    /// Applies a screen message, then answers the commands it queued.
    fn apply(&mut self, message: Message) {
        let _ = self.state.update(message);
        self.answer_outbox();
    }

    /// Answers the commands the screen queued, the way the core would. An answer can queue a
    /// command (a refetch): answers until nothing is left.
    fn answer_outbox(&mut self) {
        loop {
            let commands = self.state.take_outbox();
            if commands.is_empty() {
                break;
            }
            self.answer_commands(commands);
        }
    }

    /// Answers one batch of commands. The other extras reads are not answered: the status
    /// control does not show them.
    fn answer_commands(&mut self, commands: Vec<Command>) {
        for command in commands {
            self.log.push(format!("cmd: {command:?}"));
            let Command::Extras(command) = command else {
                continue;
            };
            match command {
                ExtrasCmd::GetFeatures { request } => {
                    self.state.on_event(&Event::Extras(ExtrasEvt::Features {
                        request: Some(request),
                        enabled: self.features.iter().copied().collect(),
                    }));
                }
                ExtrasCmd::GetStatusMode { request } => self.answer_mode(request),
                ExtrasCmd::SetStatusMode { request, mode } => {
                    if self.refuse_changes {
                        self.state.on_event(&Event::Error {
                            area: Area::Extras,
                            request: Some(request),
                            kind: ErrorKind::Network,
                        });
                    } else {
                        self.stored = mode;
                        self.answer_mode(request);
                    }
                }
                _ => {}
            }
        }
    }

    /// Sends the stored mode to the screen as the answer to `request`.
    fn answer_mode(&mut self, request: RequestId) {
        self.state.on_event(&Event::Extras(ExtrasEvt::StatusMode {
            request: Some(request),
            mode: self.stored,
        }));
    }
}

/// The message of the menu's trigger. The gallery keeps the menu open, so it is never a status
/// choice: it only changes the settings page, which this view does not show.
fn toggle_message(_open: bool) -> app::Message {
    app::Message::Extras(Message::SelectPage(SettingsPage::Features))
}

impl PageView for StatusPage {
    /// The presence dot of the own avatar above the user menu, open: the status choices, the
    /// current one ticked, and the failure line after a refused change.
    fn view(&self) -> Element<'_, PageMsg> {
        let ctx = ExtCtx::new(&self.state);
        let target = UserMenuTarget {
            user: UserId::from("@me:example.org"),
        };
        let dots: Vec<Element<'_, app::Message>> = self
            .extensions
            .user_avatar
            .views(&ctx, &target)
            .into_iter()
            .map(|dot| dot.map(app::Message::from))
            .collect();
        let items: Vec<_> = self
            .extensions
            .user_menu
            .menu_items(&ctx, &target)
            .into_iter()
            .map(|item| item.map(app::Message::from))
            .collect();
        let trigger = button::secondary("Me", None);
        let menu: Element<'_, app::Message> =
            menu::menu_button(trigger, menu::Menu::new(items), true, true, toggle_message);
        let content: Element<'_, app::Message> = column![row(dots), menu].into();
        content.map(PageMsg::new)
    }

    /// Applies a screen message, then answers the commands it queued.
    fn update(&mut self, msg: &PageMsg) {
        let Some(app::Message::Extras(message)) = msg.downcast::<app::Message>() else {
            return;
        };
        self.apply(message.clone());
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
            assert!(!out.is_empty(), "{fixture} drew nothing");
        }
    }

    #[test]
    fn off_offers_no_status_choice() {
        let out = dump("off");
        assert!(!out.contains("Busy"), "{out}");
        assert!(!out.contains("Online"), "{out}");
    }

    #[test]
    fn automatic_offers_the_five_choices_with_automatic_ticked() {
        let out = dump("automatic");
        for name in ["Online", "Away", "Busy", "Offline"] {
            assert!(out.contains(name), "{name} missing from:\n{out}");
        }
        assert!(out.contains("✓ Automatic"), "{out}");
        assert!(!out.contains("✓ Busy"), "{out}");
    }

    #[test]
    fn ghost_entry_says_its_state_and_offers_the_other_one() {
        let out = dump("automatic");
        assert!(
            out.contains("Ghost mode: off — click to turn on"),
            "the ghost entry is missing:\n{out}"
        );
        let out = dump("ghost");
        assert!(
            out.contains("Ghost mode: on — click to turn off"),
            "the ghost entry is missing:\n{out}"
        );
    }

    #[test]
    fn busy_ticks_busy() {
        let out = dump("busy");
        assert!(out.contains("✓ Busy"), "{out}");
        assert!(!out.contains("✓ Automatic"), "{out}");
    }

    #[test]
    fn failed_keeps_the_stored_mode_and_says_so() {
        let out = dump("failed");
        assert!(out.contains("✓ Automatic"), "{out}");
        assert!(!out.contains("✓ Busy"), "{out}");
        assert!(
            out.contains("Could not change your status."),
            "the failure line is missing:\n{out}"
        );
    }

    #[test]
    fn choosing_busy_queues_the_change_and_ticks_it() {
        let mut page = build("automatic");
        let msg = PageMsg::new(app::Message::Extras(Message::SetStatusMode(
            StatusMode::Busy,
        )));
        page.update(&msg);
        let log = page.take_log();
        assert!(
            log.iter()
                .any(|line| line.contains("SetStatusMode") && line.contains("Busy")),
            "{log:?}"
        );
        let out = harness::transcript(page.as_mut(), None).expect("dump");
        assert!(out.contains("✓ Busy"), "{out}");
    }
}
