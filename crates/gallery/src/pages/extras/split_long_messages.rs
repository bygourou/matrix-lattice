//! Gallery page of the Split long messages settings (W11): the length field, its presets, the
//! format and counter switches. The page keeps the screen state; a fake core keeps the settings
//! and answers the commands the screen queues.

use std::collections::BTreeSet;

use core_api::extras::SplitSettings;
use core_api::{Area, Command, ErrorKind, Event, ExtrasCmd, ExtrasEvt, FeatureId, RequestId};
use iced::Element;
use ui::app;
use ui::screens::extras::split_long_messages;
use ui::screens::extras::{Message, SettingsPage, State};

use crate::fixtures::extras as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `off`, `loading`, `defaults`, `discord`, `invalid` (a length out of
/// range) and `error` (the core fails the save).
pub fn page() -> Page {
    Page {
        name: "extras_split_long_messages",
        fixtures: &["off", "loading", "defaults", "discord", "invalid", "error"],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut page = SplitPage {
        state: State::default(),
        features: if fixture == "off" {
            fixtures::none()
        } else {
            fixtures::split_long_messages_on()
        },
        stored: fixtures::split_settings(),
        answer_reads: fixture != "loading",
        fail_writes: fixture == "error",
        log: Vec::new(),
    };
    page.state.init();
    page.answer_outbox();
    if fixture != "off" {
        screen(
            &mut page,
            Message::SelectPage(SettingsPage::SplitLongMessages),
        );
    }
    match fixture {
        "invalid" => {
            screen(
                &mut page,
                Message::SplitLongMessages(split_long_messages::Message::MaxInput("50".to_owned())),
            );
            screen(
                &mut page,
                Message::SplitLongMessages(split_long_messages::Message::Save),
            );
        }
        "error" => {
            screen(
                &mut page,
                Message::SplitLongMessages(split_long_messages::Message::ShowCounter(true)),
            );
            screen(
                &mut page,
                Message::SplitLongMessages(split_long_messages::Message::Save),
            );
        }
        _ => {}
    }
    Box::new(page)
}

fn screen(page: &mut SplitPage, message: Message) {
    let _ = page.state.update(message);
    page.answer_outbox();
}

struct SplitPage {
    state: State,
    features: BTreeSet<FeatureId>,
    stored: SplitSettings,
    answer_reads: bool,
    fail_writes: bool,
    log: Vec<String>,
}

impl SplitPage {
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
            ExtrasCmd::GetSplitSettings { request } if self.answer_reads => {
                self.send_settings(request);
            }
            ExtrasCmd::SetSplitSettings { request, .. } if self.fail_writes => {
                self.send(Event::Error {
                    area: Area::Extras,
                    request: Some(request),
                    kind: ErrorKind::Network,
                });
            }
            ExtrasCmd::SetSplitSettings { request, settings } => {
                self.stored = settings;
                self.send_settings(request);
            }
            _ => {}
        }
    }

    fn send_settings(&mut self, request: RequestId) {
        self.send(Event::Extras(ExtrasEvt::SplitSettings {
            request,
            settings: self.stored,
        }));
    }

    fn send(&mut self, event: Event) {
        self.state.on_event(&event);
    }
}

impl PageView for SplitPage {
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
    fn defaults_fixture_shows_the_presets_and_switches() {
        let out = dump("defaults");
        assert!(out.contains("Maximum characters per message"), "{out}");
        assert!(out.contains("Discord (2000)"), "{out}");
        assert!(out.contains("Keep formatting"), "{out}");
    }

    #[test]
    fn invalid_fixture_explains_the_range() {
        let out = dump("invalid");
        assert!(out.contains("between 100 and 10000"), "{out}");
    }

    #[test]
    fn error_fixture_says_the_save_failed() {
        let out = dump("error");
        assert!(out.contains("Couldn't save the settings"), "{out}");
    }
}
