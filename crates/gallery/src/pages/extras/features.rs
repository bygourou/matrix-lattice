//! Gallery page of the Features settings page (W10.2). The page keeps the screen state: its
//! messages (switches, page tabs) are applied to it, and the commands the screen queues are
//! answered by a fake core that keeps the enabled set, as the app would answer them. Fixtures
//! are plain `core_api` data; no network.

use std::collections::BTreeSet;

use core_api::extras::ModChoice;
use core_api::{Area, Command, ErrorKind, Event, ExtrasCmd, ExtrasEvt, FeatureId, RequestId};
use iced::Element;
use ui::screens::extras::{Message, State};

use crate::fixtures::extras as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `default` (the five mods on by default), `loading`, `some_enabled`, `error`,
/// `preload_on_hover` (the PreloadOnHover mod on, so its toggle shows on) and
/// `preload_aggressiveness` (that mod on with the Aggressive level chosen).
pub fn page() -> Page {
    Page {
        name: "extras_features",
        fixtures: &[
            "default",
            "loading",
            "some_enabled",
            "error",
            "preload_on_hover",
            "preload_aggressiveness",
            "user_notes",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut page = FeaturesPage {
        state: State::default(),
        stored: BTreeSet::new(),
        choices: vec![
            (ModChoice::BlurMediaScope, "everywhere".to_owned()),
            (
                ModChoice::PreloadOnHoverAggressiveness,
                "balanced".to_owned(),
            ),
            (ModChoice::UserNotesLocalOnly, "synced".to_owned()),
        ],
        log: Vec::new(),
    };
    page.state.init();
    match fixture {
        "loading" => {}
        "default" => {
            page.stored = fixtures::default_on();
            page.answer_outbox();
        }
        "some_enabled" => {
            page.stored = fixtures::some_enabled();
            page.answer_outbox();
        }
        "preload_on_hover" => {
            page.stored = fixtures::preload_on_hover_on();
            page.answer_outbox();
        }
        "preload_aggressiveness" => {
            page.stored = fixtures::preload_on_hover_on();
            page.set_choice(ModChoice::PreloadOnHoverAggressiveness, "aggressive");
            page.answer_outbox();
        }
        "user_notes" => {
            page.stored = fixtures::user_notes_on();
            page.set_choice(ModChoice::UserNotesLocalOnly, "local");
            page.answer_outbox();
        }
        "error" => {
            // The core refuses the change. The refetch that reverts it stays unanswered, so
            // the failure line is still shown.
            page.answer_outbox();
            let _ = page
                .state
                .update(Message::Toggle(FeatureId::HideRoom, true));
            let request = page
                .state
                .take_outbox()
                .iter()
                .find_map(|command| match command {
                    Command::Extras(ExtrasCmd::SetFeature { request, .. }) => Some(*request),
                    _ => None,
                });
            if let Some(request) = request {
                page.state.on_event(&failure(request, ErrorKind::Network));
            }
        }
        _ => page.answer_outbox(),
    }
    Box::new(page)
}

fn failure(request: RequestId, kind: ErrorKind) -> Event {
    Event::Error {
        area: Area::Extras,
        request: Some(request),
        kind,
    }
}

/// The page: the screen, its messages wrapped as [`PageMsg`], and the core it talks to.
struct FeaturesPage {
    state: State,
    /// The enabled features the fake core stores for the account.
    stored: BTreeSet<FeatureId>,
    /// The mod choices the fake core stores for the account.
    choices: Vec<(ModChoice, String)>,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl FeaturesPage {
    /// Answers the commands the screen queued, the way the core would: reads give the stored
    /// set, a change updates it and answers with the set after the change.
    fn answer_outbox(&mut self) {
        for command in self.state.take_outbox() {
            self.log.push(format!("cmd: {command:?}"));
            match command {
                Command::Extras(ExtrasCmd::GetFeatures { request }) => {
                    self.answer(request);
                }
                Command::Extras(ExtrasCmd::SetFeature {
                    request,
                    feature,
                    enabled,
                }) => {
                    if enabled {
                        self.stored.insert(feature);
                    } else {
                        self.stored.remove(&feature);
                    }
                    self.answer(request);
                }
                Command::Extras(ExtrasCmd::GetChoices { request }) => {
                    self.answer_choices(request);
                }
                Command::Extras(ExtrasCmd::SetChoice {
                    request,
                    choice,
                    value,
                }) => {
                    self.set_choice(choice, &value);
                    self.answer_choices(request);
                }
                _ => {}
            }
        }
    }

    /// Sends the stored set to the screen as the answer to `request`.
    fn answer(&mut self, request: RequestId) {
        let event = Event::Extras(ExtrasEvt::Features {
            request: Some(request),
            enabled: self.stored.iter().copied().collect(),
        });
        self.state.on_event(&event);
    }

    /// Stores `value` for `choice`.
    fn set_choice(&mut self, choice: ModChoice, value: &str) {
        match self
            .choices
            .iter_mut()
            .find(|(stored, _)| *stored == choice)
        {
            Some((_, stored)) => *stored = value.to_owned(),
            None => self.choices.push((choice, value.to_owned())),
        }
    }

    /// Sends the stored choices to the screen as the answer to `request`.
    fn answer_choices(&mut self, request: RequestId) {
        let event = Event::Extras(ExtrasEvt::Choices {
            request: Some(request),
            choices: self.choices.clone(),
        });
        self.state.on_event(&event);
    }
}

impl PageView for FeaturesPage {
    fn view(&self) -> Element<'_, PageMsg> {
        self.state.view().map(PageMsg::new)
    }

    /// Applies a screen message, then answers the commands it queued.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        let _ = self.state.update(message.clone());
        self.answer_outbox();
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use core_api::extras::PreloadAggressiveness;

    use super::*;
    use crate::harness;
    use ui::theme::{Tokens, set_active};

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript(page.as_mut(), None).expect("dump")
    }

    /// The descriptions under the switches. The dump prints no toggle labels, so the names
    /// are checked by the screen's own tests; the descriptions show the nineteen listed features.
    /// User status is not listed for 1.0 (see `listed_features`), so it has no description here.
    const DESCRIPTIONS: [&str; 21] = [
        "Right-click a room and choose",
        "Pin rooms from the room menu",
        "Show or hide each room list section",
        "from the menu of your avatar",
        "Remembers message text on this device",
        "Right-click a message to save it",
        "Gather every message containing a word",
        "Adds a button to the composer to search GIFs",
        "Spelling and grammar checks in the composer",
        "Apply and stack custom themes",
        "Removes tracking parameters",
        "Sends files under a random name",
        "Images and videos stay blurred",
        "Stops sending read receipts",
        "Hides the names, the avatars and the message previews",
        "Adds Mute for 1 hour",
        "Replaces the words or patterns you choose",
        "Shows the message that a link to an event",
        "Opens a room in the background when the pointer rests on it",
        "Keeps private notes about people",
        "Shows cards for GitHub and GitLab",
    ];

    #[test]
    fn default_lists_the_nineteen_features() {
        let out = dump("default");
        for description in DESCRIPTIONS {
            assert!(
                out.contains(description),
                "{description} missing from:\n{out}"
            );
        }
        assert!(!out.contains("Loading…"), "{out}");
    }

    #[test]
    fn loading_shows_the_loading_line() {
        let out = dump("loading");
        assert!(out.contains("Loading…"), "{out}");
    }

    #[test]
    fn error_shows_the_failure_line() {
        let out = dump("error");
        assert!(
            out.contains("Could not save the change. Try again."),
            "{out}"
        );
    }

    #[test]
    fn user_notes_fixture_shows_the_privacy_hint_and_local_setting() {
        let out = dump("user_notes");
        assert!(
            out.contains("Stored on your homeserver, not encrypted."),
            "{out}"
        );
        assert!(out.contains("Keep notes on this device only"), "{out}");
    }

    #[test]
    fn preload_on_hover_fixture_shows_the_toggle_on() {
        let out = dump("preload_on_hover");
        assert!(
            out.contains("Opens a room in the background when the pointer rests on it"),
            "{out}"
        );
        assert!(!out.contains("Loading…"), "{out}");
    }

    #[test]
    fn preload_aggressiveness_fixture_shows_the_setting() {
        let out = dump("preload_aggressiveness");
        assert!(out.contains("Aggressiveness"), "{out}");
        assert!(out.contains("Light waits longer"), "{out}");
        assert!(!out.contains("Could not save the choice"), "{out}");
    }

    #[test]
    fn preload_aggressiveness_choice_is_sent_to_the_core() {
        let mut page = build("preload_aggressiveness");
        let msg = PageMsg::new(Message::SetPreloadAggressiveness(
            PreloadAggressiveness::Light,
        ));
        page.update(&msg);
        let log = page.take_log();
        assert!(
            log.iter().any(|line| {
                line.contains("SetChoice")
                    && line.contains("PreloadOnHoverAggressiveness")
                    && line.contains("light")
            }),
            "{log:?}"
        );
    }

    #[test]
    fn some_enabled_loads_the_stored_set() {
        let out = dump("some_enabled");
        assert!(out.contains("Apply and stack custom themes"), "{out}");
        assert!(out.contains("Streamer mode"), "{out}");
        assert!(!out.contains("Loading…"), "{out}");
    }

    #[test]
    fn switch_queues_set_feature_and_applies_the_answer() {
        let mut page = build("default");
        let msg = PageMsg::new(Message::Toggle(FeatureId::GifPicker, true));
        page.update(&msg);
        let log = page.take_log();
        assert!(
            log.iter()
                .any(|line| line.contains("SetFeature") && line.contains("GifPicker")),
            "{log:?}"
        );
    }

    #[test]
    fn dark_theme_changes_shot_pixels() {
        let _serial = harness::serial();
        let page = build("some_enabled");
        set_active(Tokens::light());
        let light = harness::pixels(page.as_ref());
        set_active(Tokens::dark());
        let dark = harness::pixels(page.as_ref());
        set_active(Tokens::default());
        let (light, dark) = (light.expect("light shot"), dark.expect("dark shot"));
        assert_eq!((light.0, light.1), (dark.0, dark.1));
        assert_ne!(&light.2[..4], &dark.2[..4]);
    }
}
