//! Gallery page of the Playback speed settings (W11): the default speed radio, the remember switch,
//! the hint while the feature is off, the loading line and the failure of a change. The page keeps
//! the screen state; a fake core keeps the features and the choices, and answers the commands the
//! screen queues, as the app would answer them. Fixtures are plain `core_api` data; no network.

use std::collections::BTreeSet;

use core_api::extras::ModChoice;
use core_api::{Area, Command, ErrorKind, Event, ExtrasCmd, ExtrasEvt, FeatureId, RequestId};
use iced::Element;
use ui::app;
use ui::screens::extras::playback_speed::PlaybackSpeed;
use ui::screens::extras::{Message, SettingsPage, State};

use crate::fixtures::extras as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `off` (the feature is off: the hint and disabled controls),
/// `loading` (the feature is on, the choices are not read yet), `default` (normal speed, remember
/// off), `remember` (fast by default, remembering the last speed), `fast` (1.5× set on the page)
/// and `error` (the core refuses a change).
pub fn page() -> Page {
    Page {
        name: "extras_playback_speed",
        fixtures: &["off", "loading", "default", "remember", "fast", "error"],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut page = PlaybackPage {
        state: State::default(),
        features: if fixture == "off" {
            fixtures::none()
        } else {
            fixtures::playback_speed_on()
        },
        speed: if fixture == "remember" {
            "1.5".to_owned()
        } else {
            "1".to_owned()
        },
        last: if fixture == "remember" {
            "2".to_owned()
        } else {
            "1".to_owned()
        },
        remember: if fixture == "remember" {
            "on".to_owned()
        } else {
            "off".to_owned()
        },
        answer_reads: fixture != "loading",
        fail_writes: fixture == "error",
        log: Vec::new(),
    };
    page.state.init();
    page.answer_outbox();
    screen(&mut page, Message::SelectPage(SettingsPage::PlaybackSpeed));
    match fixture {
        "fast" => screen(
            &mut page,
            Message::SetPlaybackSpeedDefault(PlaybackSpeed::Fast),
        ),
        "error" => {
            let _ = page
                .state
                .update(Message::SetPlaybackSpeedDefault(PlaybackSpeed::Double));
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
        _ => {}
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

fn screen(page: &mut PlaybackPage, message: Message) {
    let _ = page.state.update(message);
    page.answer_outbox();
}

struct PlaybackPage {
    state: State,
    features: BTreeSet<FeatureId>,
    speed: String,
    last: String,
    remember: String,
    answer_reads: bool,
    fail_writes: bool,
    log: Vec<String>,
}

impl PlaybackPage {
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
                self.send_choices(request);
            }
            ExtrasCmd::SetChoice { request, .. } if self.fail_writes => {
                self.send(failure(request));
            }
            ExtrasCmd::SetChoice {
                request,
                choice,
                value,
            } => {
                match choice {
                    ModChoice::PlaybackSpeedDefault => self.speed = value,
                    ModChoice::PlaybackSpeedRemember => self.remember = value,
                    ModChoice::PlaybackSpeedLast => self.last = value,
                    _ => {}
                }
                self.send_choices(request);
            }
            _ => {}
        }
    }

    fn send_choices(&mut self, request: RequestId) {
        self.send(Event::Extras(ExtrasEvt::Choices {
            request: Some(request),
            choices: vec![
                (ModChoice::PlaybackSpeedDefault, self.speed.clone()),
                (ModChoice::PlaybackSpeedRemember, self.remember.clone()),
                (ModChoice::PlaybackSpeedLast, self.last.clone()),
            ],
        }));
    }

    fn send(&mut self, event: Event) {
        self.state.on_event(&event);
    }
}

impl PageView for PlaybackPage {
    fn view(&self) -> Element<'_, PageMsg> {
        self.state.view().map(PageMsg::new)
    }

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
    fn off_and_loading_say_so() {
        // With the feature off the page is not listed: the Features page is shown instead.
        let off = dump("off");
        assert!(!off.contains("Remember the last speed"), "{off}");
        assert!(dump("loading").contains("Loading"));
    }

    #[test]
    fn remember_fixture_shows_fast_default() {
        let text = dump("remember");
        assert!(text.contains("1.5×"), "{text}");
    }
}
