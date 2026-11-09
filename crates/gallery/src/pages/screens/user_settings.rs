//! Gallery page of the user settings dialog (W6, task 6.12a). The page keeps the dialog state: it
//! opens the dialog as the fixture's user, selects the tab the fixture shows, and applies the
//! messages of the view to it. The intents the state queues are logged. Fixtures are plain
//! `lattice_core::api` data; no network.

use iced::Element;
use ui::app;
use ui::extensions::{ExtCtx, Extensions};
use ui::screens::call;
use ui::screens::extras;
use ui::screens::user_settings::{Intent, Message, Section, State};

use crate::fixtures::screens::user_settings as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `account` (the user ID of Alice, with the copy button), `account_no_user`
/// (the user ID not known yet), `notifications` and `appearance` (the stub tabs), `keyboard` (the
/// shortcuts) and `closed` (no dialog open).
pub fn page() -> Page {
    Page {
        name: "user_settings",
        fixtures: &[
            "account",
            "account_no_user",
            "notifications",
            "appearance",
            "keyboard",
            "closed",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut state = State::default();
    match fixture {
        "closed" => {}
        "account_no_user" => state.open(None),
        _ => state.open(Some(fixtures::own_user())),
    }
    let section = match fixture {
        "notifications" => Some(Section::Notifications),
        "appearance" => Some(Section::Appearance),
        "keyboard" => Some(Section::Keyboard),
        _ => None,
    };
    if let Some(section) = section {
        let _ = state.update(Message::Select(section));
    }
    let mut page = SettingsPage {
        state,
        ext: Extensions::new(),
        extras: extras::State,
        call: call::State,
        log: Vec::new(),
    };
    page.drain();
    Box::new(page)
}

/// The page: the dialog state, and the log of the intents it queues.
struct SettingsPage {
    state: State,
    ext: Extensions,
    extras: extras::State,
    call: call::State,
    /// Intents queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl SettingsPage {
    /// Moves the commands and intents of the state to the log.
    fn drain(&mut self) {
        for command in self.state.take_outbox() {
            self.log.push(format!("cmd: {command:?}"));
        }
        for intent in self.state.take_intents() {
            let line = match intent {
                Intent::Copy(text) => format!("intent: copy {text}"),
            };
            self.log.push(line);
        }
    }
}

impl PageView for SettingsPage {
    fn view(&self) -> Element<'_, PageMsg> {
        let ctx = ExtCtx {
            extras: &self.extras,
            call: &self.call,
        };
        let element: Element<'_, app::Message> = self.state.view(&self.ext, &ctx);
        element.map(PageMsg::new)
    }

    /// Applies one of the dialog's messages and logs it. The task it returns is not run (the
    /// gallery has no runtime).
    fn update(&mut self, msg: &PageMsg) {
        let Some(app::Message::UserSettings(message)) = msg.downcast::<app::Message>() else {
            return;
        };
        self.log.push(format!("user settings: {message:?}"));
        let _ = self.state.update(message.clone());
        self.drain();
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
    fn tabs_are_listed_without_extensions() {
        let out = dump("account");
        assert!(out.contains("Account"), "{out}");
        assert!(out.contains("Notifications"), "{out}");
        assert!(out.contains("Appearance"), "{out}");
        assert!(out.contains("Keyboard"), "{out}");
        assert!(!out.contains("Extensions"), "{out}");
    }

    #[test]
    fn account_shows_the_user_id() {
        let out = dump("account");
        assert!(out.contains(fixtures::USER_ID), "{out}");
        assert!(out.contains("not available yet"), "{out}");
    }

    #[test]
    fn account_no_user_shows_no_user_id() {
        let out = dump("account_no_user");
        assert!(!out.contains(fixtures::USER_ID), "{out}");
    }

    #[test]
    fn keyboard_lists_the_shortcuts() {
        let out = dump("keyboard");
        assert!(out.contains("Quick switcher"), "{out}");
        assert!(out.contains("Ctrl+K / ⌘K"), "{out}");
        assert!(out.contains("Alt+↑"), "{out}");
        assert!(out.contains("Alt+↓"), "{out}");
        assert!(!out.contains(fixtures::USER_ID), "{out}");
    }

    #[test]
    fn closed_dialog_draws_no_tab() {
        let out = dump("closed");
        assert!(!out.contains("Keyboard"), "{out}");
    }
}
