//! Gallery page of the Translate mod: its settings, what shows under a message, the question on the
//! consent, and the dialog of a draft. The fake core translates to a fixed text; no network.

use core_api::extras::{
    ModCmd, TranslateAddress, TranslateCmd, TranslateConsent, TranslateEvt, TranslateFailure,
    TranslateOptions, TranslateProvider, TranslateService, TranslateSettings, TranslateText,
};
use core_api::timeline::{EventKey, TimelineItem, TimelineItemKind};
use core_api::{Event, EventId, ExtrasCmd, FeatureId, RoomId};
use iced::Element;
use iced::widget::column;
use ui::app;
use ui::extensions::{ExtCtx, Extensions};
use ui::screens::extras::mods::{Page as ModPage, translate};
use ui::screens::room::tiles;

use super::fake_core::FakeExtrasCore;
use crate::fixtures::screens::room_tiles as rows;
use crate::registry::{Page, PageMsg, PageView};

const HOST: &str = "translate.example.org";
const DRAFT: &str = "Bonjour ! La réunion est décalée à demain, 10 h.";

/// The page. `settings…`: no service yet, a LibreTranslate server with a key, DeepL, a local
/// model, a refused address, and the core not answering. `message…`: the translation under a
/// message, awaited, long, failed (one to retry, one that opens the settings), and waiting for the
/// consent. `consent` and `consent_encrypted`: the question. `draft…`: the dialog of a draft,
/// before a language is chosen, translated, and failed.
pub fn page() -> Page {
    Page {
        name: "extras_translate",
        fixtures: &[
            "settings_empty",
            "settings",
            "settings_deepl",
            "settings_model",
            "settings_refused",
            "settings_loading",
            "message",
            "message_loading",
            "message_long",
            "message_failed",
            "message_not_configured",
            "message_waiting",
            "consent",
            "consent_encrypted",
            "draft_language",
            "draft",
            "draft_failed",
        ],
        build,
    }
}

fn service(provider: TranslateProvider, address: &str, model: &str) -> TranslateService {
    TranslateService {
        provider,
        address: TranslateAddress(address.to_owned()),
        model: TranslateAddress(model.to_owned()),
    }
}

/// The settings the fake core starts with.
fn stored(fixture: &str) -> TranslateSettings {
    let service = match fixture {
        "settings_empty" | "message_not_configured" => TranslateService::default(),
        "settings_deepl" => service(TranslateProvider::DeepL, "https://api-free.deepl.com", ""),
        "settings_model" => service(
            TranslateProvider::OpenAiCompatible,
            "http://localhost:11434/v1",
            "gemma3:12b",
        ),
        _ => service(
            TranslateProvider::LibreTranslate,
            "https://translate.example.org",
            "",
        ),
    };
    TranslateSettings {
        has_key: matches!(fixture, "settings" | "settings_deepl"),
        service,
        options: TranslateOptions {
            draft_target: if fixture == "draft_language" {
                ""
            } else {
                "en"
            }
            .to_owned(),
            ..TranslateOptions::default()
        },
    }
}

/// What the fake core answers. `None` leaves the command without an answer.
fn answer(fixture: &str, command: TranslateCmd, stored: &mut TranslateSettings) -> Option<Event> {
    let event = match command {
        TranslateCmd::Translate {
            request, consent, ..
        } => match fixture {
            "message_loading" => return None,
            "message_failed" | "draft_failed" => TranslateEvt::Failed {
                request,
                failure: TranslateFailure::Unreachable,
            },
            "message_not_configured" => TranslateEvt::Failed {
                request,
                failure: TranslateFailure::NotConfigured,
            },
            "consent" | "consent_encrypted" | "message_waiting" if consent.is_none() => {
                TranslateEvt::ConsentNeeded {
                    request,
                    consent: TranslateConsent {
                        host: TranslateAddress(HOST.to_owned()),
                        server: TranslateAddress(HOST.to_owned()),
                        encrypted: fixture != "consent",
                    },
                }
            }
            _ => TranslateEvt::Translation {
                request,
                text: TranslateText(translation(fixture)),
                source: Some("de".to_owned()),
                host: TranslateAddress(HOST.to_owned()),
            },
        },
        TranslateCmd::GetSettings { .. } if fixture == "settings_loading" => return None,
        TranslateCmd::SetService { request, .. } if fixture == "settings_refused" => {
            TranslateEvt::Failed {
                request,
                failure: TranslateFailure::InsecureAddress,
            }
        }
        TranslateCmd::GetSettings { request } => settings(request, stored),
        TranslateCmd::SetService {
            request, service, ..
        } => {
            stored.service = service;
            settings(request, stored)
        }
        TranslateCmd::ForgetService { request } => {
            stored.service = TranslateService::default();
            stored.has_key = false;
            settings(request, stored)
        }
        TranslateCmd::SetOptions { request, options } => {
            stored.options = options;
            settings(request, stored)
        }
    };
    Some(event.into())
}

fn settings(request: core_api::RequestId, stored: &TranslateSettings) -> TranslateEvt {
    TranslateEvt::Settings {
        request: Some(request),
        settings: stored.clone(),
    }
}

fn translation(fixture: &str) -> String {
    let text =
        "Good morning! The meeting is moved to tomorrow, 10 a.m. **Not** markup: <b>plain</b>.";
    match fixture {
        "message_long" => [text; 8].join("\n"),
        _ => text.to_owned(),
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut kept = stored(fixture);
    let name = fixture.to_owned();
    let mut core = FakeExtrasCore::new([FeatureId::Translate], move |command| match command {
        ExtrasCmd::Mod(ModCmd::Translate(command)) => answer(&name, command, &mut kept),
        _ => None,
    });
    let room = RoomId::from("!room:example.org");
    if fixture.starts_with("draft") {
        let draft = TranslateText(DRAFT.to_owned());
        core.apply(translate::Message::OpenDraft(room, None, draft));
        return Box::new(core);
    }
    if fixture.starts_with("settings") {
        core.open(ModPage::Translate);
        if fixture == "settings_refused" {
            let address = TranslateAddress("http://translate.example.org".to_owned());
            core.apply(translate::Message::Address(address));
            core.apply(translate::Message::Save);
        }
        return Box::new(core);
    }
    let items = rows::items("messages");
    let (event, text) = first_text(&items);
    let click = translate::Message::Translate(room.clone(), event, text);
    core.apply(click);
    if fixture.starts_with("consent") {
        return Box::new(core);
    }
    let mut state = tiles::State::default();
    let _ = state.sync(&items, &room);
    state.set_on_screen(&items, 0..items.len());
    Box::new(MessagePage {
        core,
        items,
        state,
        room,
        ext: ui::extensions::new(),
    })
}

/// The first message with a text to translate.
fn first_text(items: &[TimelineItem]) -> (EventId, TranslateText) {
    items
        .iter()
        .find_map(|item| {
            let TimelineItemKind::Event(event) = &item.kind else {
                return None;
            };
            let EventKey::Remote(id) = &event.key else {
                return None;
            };
            let text = translate::text_of(event)?;
            Some((id.clone(), TranslateText(text.to_owned())))
        })
        .expect("the fixture has a text message")
}

/// The first messages of a timeline, the first one with its translation.
struct MessagePage {
    core: FakeExtrasCore,
    items: Vec<TimelineItem>,
    state: tiles::State,
    room: RoomId,
    ext: Extensions,
}

impl PageView for MessagePage {
    fn view(&self) -> Element<'_, PageMsg> {
        let ctx = ExtCtx::new(self.core.state());
        let rows = self.items.iter().take(3).map(|item| {
            self.state
                .view(item, &self.room, &self.ext, &ctx)
                .map(app::Message::from)
        });
        Element::from(column(rows)).map(PageMsg::new)
    }

    fn update(&mut self, msg: &PageMsg) {
        self.core.update(msg);
    }

    fn take_log(&mut self) -> Vec<String> {
        self.core.take_log()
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
    fn each_fixture_shows_its_state() {
        for (fixture, words) in [
            ("settings_empty", "Server address"),
            ("settings", "Remove key"),
            ("settings_deepl", "Your DeepL key tells"),
            ("settings_model", "gemma3:12b"),
            ("settings_refused", "must start with https://"),
            ("settings_loading", "Loading…"),
            (
                "message",
                "Translated by translate.example.org (original: Deutsch)",
            ),
            ("message_loading", "Translating…"),
            ("message_long", "Show original"),
            ("message_failed", "Try again"),
            ("message_not_configured", "Open settings"),
            ("message_waiting", "Review"),
            ("consent", "will be sent to translate.example.org"),
            ("consent_encrypted", "from an encrypted room"),
            ("draft_language", "Translate drafts to"),
            ("draft", "Replace my draft"),
            ("draft_failed", "Couldn't reach"),
        ] {
            let out = dump(fixture);
            assert!(out.contains(words), "{fixture}: {out}");
        }
    }

    #[test]
    fn a_translation_is_shown_as_plain_text() {
        let out = dump("message");
        assert!(out.contains("**Not** markup: <b>plain</b>"), "{out}");
    }
}
