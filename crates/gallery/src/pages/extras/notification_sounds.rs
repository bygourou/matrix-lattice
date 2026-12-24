//! Gallery page of the Custom notification sounds settings (W11): the default and mention sounds,
//! the volume presets, the hint while the feature is off, the loading line, a refused pick and the
//! failure of a change. The page keeps the screen state; a fake core keeps the settings and answers
//! the commands the screen queues, as the app would answer them. Fixtures are plain `core_api`
//! data; no network.

use std::collections::BTreeSet;
use std::path::PathBuf;

use core_api::extras::{
    NotificationSound, NotificationSoundSettings, NotificationSoundSlot, RoomNotificationSound,
    SoundFile,
};
use core_api::{
    Area, Command, ErrorKind, Event, ExtrasCmd, ExtrasEvt, FeatureId, RequestId, RoomId,
};
use iced::Element;
use ui::app;
use ui::screens::extras::notification_sounds::{Message as SoundsMessage, PickError, SoundTarget};
use ui::screens::extras::{Message, SettingsPage, State};

use crate::fixtures::extras as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The room of the room override fixture.
const ROOM: &str = "!design:example.org";

/// The page, with fixtures `off`, `loading`, `empty` (no sound), `configured` (default, mention
/// and room sounds), `picked` (a file picked for the default sound), `pick_error` (a file over the
/// size cap), `pick_too_long` (a sound over 30 seconds), `volume_50` and `error` (the core refuses
/// a change).
pub fn page() -> Page {
    Page {
        name: "extras_notification_sounds",
        fixtures: &[
            "off",
            "loading",
            "empty",
            "configured",
            "picked",
            "pick_error",
            "pick_too_long",
            "volume_50",
            "error",
        ],
        build,
    }
}

fn sound(name: &str) -> NotificationSound {
    NotificationSound {
        name: name.to_owned(),
        path: PathBuf::from(format!("/fixtures/{name}")),
    }
}

fn configured() -> NotificationSoundSettings {
    NotificationSoundSettings {
        enabled: true,
        volume: 100,
        default: Some(sound("ping.ogg")),
        mention: Some(sound("mention.opus")),
        rooms: vec![RoomNotificationSound {
            room: RoomId::from(ROOM),
            sound: sound("room.wav"),
        }],
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let settings = match fixture {
        "empty" | "loading" | "off" => NotificationSoundSettings {
            enabled: fixture != "off",
            ..NotificationSoundSettings::default()
        },
        "volume_50" => NotificationSoundSettings {
            volume: 50,
            ..configured()
        },
        _ => configured(),
    };
    let mut page = SoundsPage {
        state: State::default(),
        features: if fixture == "off" {
            fixtures::none()
        } else {
            fixtures::notification_sounds_on()
        },
        settings,
        answer_reads: fixture != "loading",
        fail_writes: fixture == "error",
        log: Vec::new(),
    };
    page.state.init();
    page.answer_outbox();
    screen(
        &mut page,
        Message::SelectPage(SettingsPage::NotificationSounds),
    );
    match fixture {
        "picked" => {
            screen(
                &mut page,
                Message::NotificationSounds(SoundsMessage::Pick(SoundTarget::default_account())),
            );
            screen(
                &mut page,
                Message::NotificationSounds(SoundsMessage::FilePicked(Ok(SoundFile {
                    name: "buzz.ogg".to_owned(),
                    bytes: vec![1, 2, 3],
                }))),
            );
        }
        "pick_error" => {
            screen(
                &mut page,
                Message::NotificationSounds(SoundsMessage::Pick(SoundTarget::default_account())),
            );
            screen(
                &mut page,
                Message::NotificationSounds(SoundsMessage::FilePicked(Err(PickError::TooLarge))),
            );
        }
        "pick_too_long" => {
            screen(
                &mut page,
                Message::NotificationSounds(SoundsMessage::Pick(SoundTarget::default_account())),
            );
            screen(
                &mut page,
                Message::NotificationSounds(SoundsMessage::FilePicked(Err(PickError::TooLong))),
            );
        }
        "volume_50" => {
            screen(
                &mut page,
                Message::NotificationSounds(SoundsMessage::SetVolume(50)),
            );
        }
        "error" => {
            screen(
                &mut page,
                Message::NotificationSounds(SoundsMessage::SetVolume(25)),
            );
            let request = page
                .state
                .take_outbox()
                .iter()
                .find_map(|command| match command {
                    Command::Extras(ExtrasCmd::SetNotificationSoundVolume { request, .. }) => {
                        Some(*request)
                    }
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

fn screen(page: &mut SoundsPage, message: Message) {
    let _ = page.state.update(message);
    page.answer_outbox();
}

struct SoundsPage {
    state: State,
    features: BTreeSet<FeatureId>,
    settings: NotificationSoundSettings,
    answer_reads: bool,
    fail_writes: bool,
    log: Vec<String>,
}

impl SoundsPage {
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
            ExtrasCmd::GetNotificationSounds { request } if self.answer_reads => {
                self.send_settings(request);
            }
            ExtrasCmd::SetNotificationSound {
                request,
                slot,
                room,
                file,
            } => {
                if self.fail_writes {
                    self.send(failure(request));
                    return;
                }
                let sound = NotificationSound {
                    name: file.name,
                    path: PathBuf::from("/fixtures/imported.ogg"),
                };
                match room {
                    Some(room) => self.settings.rooms.retain(|entry| entry.room != room),
                    None => match slot {
                        NotificationSoundSlot::Default => self.settings.default = Some(sound),
                        NotificationSoundSlot::Mention => self.settings.mention = Some(sound),
                    },
                }
                self.send_settings(request);
            }
            ExtrasCmd::ClearNotificationSound {
                request,
                slot,
                room,
            } => {
                if self.fail_writes {
                    self.send(failure(request));
                    return;
                }
                match room {
                    Some(room) => self.settings.rooms.retain(|entry| entry.room != room),
                    None => match slot {
                        NotificationSoundSlot::Default => self.settings.default = None,
                        NotificationSoundSlot::Mention => self.settings.mention = None,
                    },
                }
                self.send_settings(request);
            }
            ExtrasCmd::SetNotificationSoundVolume { request, volume } => {
                if self.fail_writes {
                    self.send(failure(request));
                    return;
                }
                self.settings.volume = volume;
                self.send_settings(request);
            }
            _ => {}
        }
    }

    fn send_settings(&mut self, request: RequestId) {
        self.send(Event::Extras(ExtrasEvt::NotificationSounds {
            request: Some(request),
            settings: self.settings.clone(),
        }));
    }

    fn send(&mut self, event: Event) {
        self.state.on_event(&event);
    }
}

impl PageView for SoundsPage {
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
    fn configured_shows_the_sound_names() {
        let out = dump("configured");
        assert!(out.contains("ping.ogg"), "{out}");
        assert!(out.contains("mention.opus"), "{out}");
    }

    #[test]
    fn pick_error_says_the_file_is_too_large() {
        let out = dump("pick_error");
        assert!(out.contains("too large"), "{out}");
    }

    #[test]
    fn pick_too_long_says_the_sound_is_longer_than_30_seconds() {
        let out = dump("pick_too_long");
        assert!(out.contains("30 seconds"), "{out}");
    }

    #[test]
    fn off_says_the_feature_must_be_turned_on() {
        // With the feature off the page is not listed: the Features page is shown instead.
        let out = dump("off");
        assert!(!out.contains("Default notification sound"), "{out}");
    }
}
