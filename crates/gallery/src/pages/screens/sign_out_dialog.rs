//! Gallery page of the sign-out dialog (F64b). The page keeps the dialog state: its messages are
//! applied to it, and the commands and the outcome it hands out are logged, as the app would act
//! on them. The fixtures differ by the key backup state (the two variants of the dialog) and by
//! the sign-out in flight or failed. Fixtures are plain data; no network.

use iced::Element;
use iced::Length;
use iced::widget::Space;
use lattice_core::api::{Area, Command, ErrorKind, Event, SessionCmd};
use ui::screens::dialogs::sign_out::{Message, State};
use ui::widgets::modal;

use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `backup_on` (the plain confirmation), `backup_off` (the warning about
/// the encrypted messages), `signing_out` (the logout is in flight) and `error` (the logout
/// failed: the buttons are back).
pub fn page() -> Page {
    Page {
        name: "sign_out_dialog",
        fixtures: &["backup_on", "backup_off", "signing_out", "error"],
        build,
    }
}

/// Height of the base the dialog is centred over, in logical pixels.
const BASE_HEIGHT: f32 = 640.0;

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut state = State::default();
    state.open(fixture != "backup_off");
    match fixture {
        "signing_out" => state.update(Message::SignOut),
        "error" => {
            state.update(Message::SignOut);
            // The core answers the logout with an error for its request.
            for command in state.take_outbox() {
                if let Command::Session(SessionCmd::Logout { request }) = command {
                    state.on_event(&Event::Error {
                        area: Area::Session,
                        request: Some(request),
                        kind: ErrorKind::Network,
                    });
                }
            }
        }
        _ => {}
    }
    Box::new(SignOutPage {
        state,
        log: Vec::new(),
    })
}

/// The page: the dialog over an empty base, its messages wrapped as [`PageMsg`], and the log of
/// what the dialog asked the app to do.
struct SignOutPage {
    state: State,
    /// Log lines since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl PageView for SignOutPage {
    fn view(&self) -> Element<'_, PageMsg> {
        // The base gives the page its height: the dialog is centred over it.
        modal::modal(
            Space::new().width(Length::Fill).height(BASE_HEIGHT).into(),
            self.state.dialog(PageMsg::new),
            None,
        )
    }

    /// Applies a dialog message, then logs the commands it queued and how it ended.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        self.state.update(message.clone());
        for command in self.state.take_outbox() {
            self.log.push(format!("command: {command:?}"));
        }
        if let Some(outcome) = self.state.take_outcome() {
            self.log.push(format!("outcome: {outcome:?}"));
        }
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness;

    /// The whole tree of the page.
    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript_capped(page.as_mut(), None, 0).expect("dump")
    }

    #[test]
    fn backup_on_asks_to_confirm() {
        let out = dump("backup_on");
        assert!(out.contains("Sign out"), "{out}");
        assert!(out.contains("Cancel"), "{out}");
        assert!(!out.contains("Set up key backup"), "{out}");
    }

    #[test]
    fn backup_off_warns_and_offers_backup() {
        let out = dump("backup_off");
        assert!(out.contains("Set up key backup"), "{out}");
        assert!(out.contains("I don't want my encrypted messages"), "{out}");
    }

    #[test]
    fn signing_out_says_so() {
        let out = dump("signing_out");
        assert!(out.contains("Signing out"), "{out}");
    }

    #[test]
    fn error_shows_the_failure_and_the_buttons() {
        let out = dump("error");
        assert!(out.contains("Could not reach the server"), "{out}");
        assert!(!out.contains("Signing out"), "{out}");
    }
}
