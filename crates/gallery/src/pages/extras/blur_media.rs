//! Gallery page of the Blur media settings (W10.6): the scope radio, the hint while the feature is
//! off, the loading line and the failure of a change. The page keeps the screen state; a fake core
//! keeps the features and the scope, and answers the commands the screen queues, as the app would
//! answer them. Fixtures are plain `lattice_core::api` data; no network.

use std::collections::BTreeSet;

use iced::Element;
use lattice_core::api::extras::ModChoice;
use lattice_core::api::{
    Area, Command, ErrorKind, Event, ExtrasCmd, ExtrasEvt, FeatureId, RequestId,
};
use ui::app;
use ui::screens::extras::blur_media::BlurScope;
use ui::screens::extras::{Message, SettingsPage, State};

use crate::fixtures::extras as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `off` (the feature is off: the hint, and the radio disabled),
/// `loading` (the feature is on, the scope is not read yet), `everywhere` (the default scope),
/// `non_dm` (the scope leaves the direct messages alone) and `error` (the core refuses the change
/// of the scope, which the screen reverts).
pub fn page() -> Page {
    Page {
        name: "extras_blur_media",
        fixtures: &["off", "loading", "everywhere", "non_dm", "error"],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut page = BlurMediaPage {
        state: State::default(),
        features: if fixture == "off" {
            fixtures::none()
        } else {
            fixtures::blur_media_on()
        },
        scope: if fixture == "non_dm" {
            BlurScope::NonDm.value()
        } else {
            BlurScope::Everywhere.value()
        }
        .to_owned(),
        answer_reads: fixture != "loading",
        fail_writes: fixture == "error",
        log: Vec::new(),
    };
    page.state.init();
    page.answer_outbox();
    screen(&mut page, Message::SelectPage(SettingsPage::BlurMedia));
    if fixture == "error" {
        // The core refuses the change. The refetch that reverts it stays unanswered, so the
        // failure line is still shown.
        let _ = page
            .state
            .update(Message::SetBlurMediaScope(BlurScope::NonDm));
        let request = page
            .state
            .take_outbox()
            .iter()
            .find_map(|command| match command {
                Command::Extras(ExtrasCmd::SetChoice { request, .. }) => Some(*request),
                _ => None,
            });
        if let Some(request) = request {
            page.send(failure(request));
        }
    }
    Box::new(page)
}

fn failure(request: RequestId) -> Event {
    Event::Error {
        area: Area::Extras,
        request: Some(request),
        kind: ErrorKind::Network,
    }
}

/// Applies a screen message, then answers the commands it queued.
fn screen(page: &mut BlurMediaPage, message: Message) {
    let _ = page.state.update(message);
    page.answer_outbox();
}

/// The page: the screen, and the core it talks to.
struct BlurMediaPage {
    state: State,
    /// The enabled features the fake core stores for the account.
    features: BTreeSet<FeatureId>,
    /// The stored value of the scope choice.
    scope: String,
    /// Whether the fake core answers the choice reads (`loading` leaves them pending).
    answer_reads: bool,
    /// Whether the fake core refuses the changes of the scope (`error`).
    fail_writes: bool,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl BlurMediaPage {
    /// Answers the commands the screen queued, the way the core would. An answer can queue a
    /// command, so answers go on until nothing is left.
    fn answer_outbox(&mut self) {
        loop {
            let commands = self.state.take_outbox();
            if commands.is_empty() {
                break;
            }
            for command in commands {
                self.log.push(format!("cmd: {command:?}"));
                if let Command::Extras(command) = command {
                    self.answer(command);
                }
            }
        }
    }

    /// Answers one command: the features, the scope read, and the scope change (stored, or
    /// refused with `fail_writes`).
    fn answer(&mut self, command: ExtrasCmd) {
        match command {
            ExtrasCmd::GetFeatures { request } => {
                let enabled = self.features.iter().copied().collect();
                self.send(Event::Extras(ExtrasEvt::Features {
                    request: Some(request),
                    enabled,
                }));
            }
            ExtrasCmd::GetChoices { request } if self.answer_reads => {
                self.send_scope(request);
            }
            ExtrasCmd::SetChoice { request, .. } if self.fail_writes => {
                self.send(failure(request));
            }
            ExtrasCmd::SetChoice { request, value, .. } => {
                self.scope = value;
                self.send_scope(request);
            }
            _ => {}
        }
    }

    /// Sends the stored scope as the answer to `request`.
    fn send_scope(&mut self, request: RequestId) {
        self.send(Event::Extras(ExtrasEvt::Choices {
            request: Some(request),
            choices: vec![(ModChoice::BlurMediaScope, self.scope.clone())],
        }));
    }

    fn send(&mut self, event: Event) {
        self.state.on_event(&event);
    }
}

impl PageView for BlurMediaPage {
    /// The Blur media settings page.
    fn view(&self) -> Element<'_, PageMsg> {
        self.state.view().map(PageMsg::new)
    }

    /// Applies a screen message, then answers the commands it queued.
    fn update(&mut self, msg: &PageMsg) {
        let message = if let Some(app::Message::Extras(message)) = msg.downcast::<app::Message>() {
            message.clone()
        } else if let Some(message) = msg.downcast::<Message>() {
            message.clone()
        } else {
            return;
        };
        let _ = self.state.update(message);
        self.answer_outbox();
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
        harness::transcript_capped(page.as_mut(), None, 0).expect("dump")
    }

    #[test]
    fn every_fixture_renders() {
        for fixture in page().fixtures {
            assert!(!dump(fixture).is_empty(), "{fixture}: empty");
        }
    }

    #[test]
    fn off_says_the_feature_must_be_turned_on() {
        let out = dump("off");
        assert!(
            out.contains("Turn on Blur media in the Features tab"),
            "{out}"
        );
    }

    #[test]
    fn loading_says_so_until_the_scope_is_read() {
        let out = dump("loading");
        assert!(out.contains("Loading"), "{out}");
    }

    #[test]
    fn everywhere_fixture_shows_both_scopes() {
        let out = dump("everywhere");
        assert!(
            out.contains("Images and videos stay blurred until you click them."),
            "{out}"
        );
        // The radio labels are not text nodes of the dump: the hint is the check here.
        assert!(!out.contains("Turn on Blur media"), "{out}");
    }

    #[test]
    fn error_fixture_says_the_choice_was_not_saved() {
        let out = dump("error");
        assert!(
            out.contains("Could not save the choice. Try again."),
            "{out}"
        );
    }

    #[test]
    fn switching_the_scope_is_sent_to_the_core() {
        let mut page = build("everywhere");
        let _ = page.take_log();
        page.update(&PageMsg::new(Message::SetBlurMediaScope(BlurScope::NonDm)));
        let log = page.take_log();
        assert!(log.iter().any(|line| line.contains("SetChoice")), "{log:?}");
    }
}
