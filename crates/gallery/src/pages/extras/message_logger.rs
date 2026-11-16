//! Gallery page of the message logger (W10.8b): its settings page (the limits, Clear log) and the
//! overlay that shows a deleted message over its tile. The page keeps the screen state: its
//! messages are applied to it, and the commands the screen queues are answered by a fake core
//! that keeps the deleted messages and the limits, as the app would answer them. The overlay is
//! the one the registered extensions draw for the tile. Fixtures are plain `lattice_core::api`
//! data; no network.

use std::collections::BTreeSet;

use iced::Element;
use iced::widget::column;
use lattice_core::api::extras::{DeletedMessage, LOGGER_LIMIT_MAX, LOGGER_LIMIT_MIN};
use lattice_core::api::{
    Area, Command, ErrorKind, Event, EventId, ExtrasCmd, ExtrasEvt, FeatureId, RequestId, RoomId,
};
use ui::app;
use ui::extensions::{ExtCtx, Extensions, TileTarget};
use ui::screens::call;
use ui::screens::extras::{Message, SettingsPage, State};

use crate::fixtures::extras as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The room and event the overlay is drawn for: the first deleted message of the fixture.
const TARGET_ROOM: &str = "!ops:example.org";
const TARGET_EVENT: &str = "$deleted";

/// The page, with fixtures `off` (the feature is off: the Features page, no logger page), `overlay`
/// (the deleted message with a long body, drawn over its tile), `empty` (the log is empty: no
/// overlay is drawn over the tile), `settings` (the limits and Clear log), `settings_invalid` (a
/// limit that is not a number, applied), `confirm_clear` (Clear log chosen, waiting for the second
/// press) and `error` (the core fails the limits change and the clear: both error lines show).
pub fn page() -> Page {
    Page {
        name: "extras_message_logger",
        fixtures: &[
            "off",
            "overlay",
            "empty",
            "settings",
            "settings_invalid",
            "confirm_clear",
            "error",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut page = LoggerPage {
        state: State::default(),
        ext: Extensions::new(),
        call: call::State,
        features: fixtures::message_logger_on(),
        stored: if fixture == "empty" {
            fixtures::deleted_none()
        } else {
            fixtures::deleted_some()
        },
        limits: fixtures::logger_limits(),
        overlay: matches!(fixture, "overlay" | "empty"),
        fail_writes: fixture == "error",
        log: Vec::new(),
    };
    if fixture == "off" {
        page.features = fixtures::none();
    }
    page.state.init();
    page.answer_outbox();
    match fixture {
        "off" | "overlay" | "empty" => {}
        "settings" => screen(&mut page, Message::SelectPage(SettingsPage::MessageLogger)),
        "settings_invalid" => {
            screen(&mut page, Message::SelectPage(SettingsPage::MessageLogger));
            screen(&mut page, Message::LoggerEntriesInput("many".to_owned()));
            screen(&mut page, Message::ApplyLoggerLimits);
        }
        "confirm_clear" => {
            screen(&mut page, Message::SelectPage(SettingsPage::MessageLogger));
            screen(&mut page, Message::AskClearLog);
        }
        "error" => {
            screen(&mut page, Message::SelectPage(SettingsPage::MessageLogger));
            screen(&mut page, Message::LoggerEntriesInput("300".to_owned()));
            screen(&mut page, Message::ApplyLoggerLimits);
            screen(&mut page, Message::AskClearLog);
            screen(&mut page, Message::ConfirmClearLog);
        }
        _ => {}
    }
    Box::new(page)
}

/// Applies a screen message, then answers the commands it queued.
fn screen(page: &mut LoggerPage, message: Message) {
    let _ = page.state.update(message);
    page.answer_outbox();
}

/// The page: the screen, the overlay extensions, and the core it talks to.
struct LoggerPage {
    state: State,
    /// The extensions of the app: the overlay of a deleted message comes from them.
    ext: Extensions,
    /// The call state the extension context needs; no call is running in the gallery.
    call: call::State,
    /// The enabled features the fake core stores for the account.
    features: BTreeSet<FeatureId>,
    /// The deleted messages the fake core keeps, newest first.
    stored: Vec<DeletedMessage>,
    /// The limits the fake core keeps: the messages kept, and the characters per body.
    limits: (u32, u32),
    /// Whether the page shows the overlay of the deleted message instead of the settings.
    overlay: bool,
    /// Whether the fake core fails the limits change and the clear (the reads still answer).
    fail_writes: bool,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl LoggerPage {
    /// Answers the commands the screen queued, the way the core would. An answer can queue a
    /// command (a refetch), so answers go on until nothing is left.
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

    /// Answers one command: reads give the stored state, a dismiss or a clear changes the
    /// deleted messages and answers with the list after the change, and the limits are clamped
    /// to the allowed range before they are stored and answered. With `fail_writes`, a clear and
    /// a limits change fail instead, and nothing changes.
    fn answer(&mut self, command: ExtrasCmd) {
        match command {
            ExtrasCmd::GetFeatures { request } => {
                let enabled = self.features.iter().copied().collect();
                self.send(Event::Extras(ExtrasEvt::Features {
                    request: Some(request),
                    enabled,
                }));
            }
            ExtrasCmd::GetDeletedMessages { request } => self.send_deleted(request),
            ExtrasCmd::DismissDeleted { request, event } => {
                self.stored.retain(|message| message.event != event);
                self.send_deleted(request);
            }
            ExtrasCmd::ClearMessageLog { request } if self.fail_writes => {
                self.send_error(request);
            }
            ExtrasCmd::ClearMessageLog { request } => {
                self.stored.clear();
                self.send_deleted(request);
            }
            ExtrasCmd::GetLoggerLimits { request } => self.send_limits(request),
            ExtrasCmd::SetLoggerLimits { request, .. } if self.fail_writes => {
                self.send_error(request);
            }
            ExtrasCmd::SetLoggerLimits {
                request,
                max_entries,
                max_body,
            } => {
                self.limits = (
                    max_entries.clamp(LOGGER_LIMIT_MIN, LOGGER_LIMIT_MAX),
                    max_body.clamp(LOGGER_LIMIT_MIN, LOGGER_LIMIT_MAX),
                );
                self.send_limits(request);
            }
            _ => {}
        }
    }

    /// Sends the failure of `request` to the screen.
    fn send_error(&mut self, request: RequestId) {
        self.send(Event::Error {
            area: Area::Extras,
            request: Some(request),
            kind: ErrorKind::Network,
        });
    }

    /// Sends the deleted messages the core keeps as the answer to `request`.
    fn send_deleted(&mut self, request: RequestId) {
        self.send(Event::Extras(ExtrasEvt::DeletedMessages {
            request: Some(request),
            messages: self.stored.clone(),
        }));
    }

    /// Sends the limits the core keeps as the answer to `request`.
    fn send_limits(&mut self, request: RequestId) {
        let (max_entries, max_body) = self.limits;
        self.send(Event::Extras(ExtrasEvt::LoggerLimits {
            request: Some(request),
            max_entries,
            max_body,
        }));
    }

    fn send(&mut self, event: Event) {
        self.state.on_event(&event);
    }
}

impl PageView for LoggerPage {
    /// The settings page of the message logger, or the overlay of the deleted message.
    fn view(&self) -> Element<'_, PageMsg> {
        if !self.overlay {
            return self.state.view().map(PageMsg::new);
        }
        let ctx = ExtCtx {
            extras: &self.state,
            call: &self.call,
        };
        let target = TileTarget {
            room: RoomId::from(TARGET_ROOM),
            event: EventId::from(TARGET_EVENT),
            redacted: true,
        };
        let content: Element<'_, app::Message> =
            column(self.ext.tile_overlays.views(&ctx, &target)).into();
        content.map(PageMsg::new)
    }

    /// Applies a screen message (the settings page, or the overlay's dismiss button), then
    /// answers the commands it queued.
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

    /// The start and the end of the long body of the fixture's deleted message.
    const BODY_START: &str = "Sorry, I sent the wrong file earlier.";
    const BODY_END: &str = "the review on Friday.";

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript_capped(page.as_mut(), None, 0).expect("dump")
    }

    fn send(page: &mut Box<dyn PageView>, message: Message) {
        page.update(&PageMsg::new(message));
    }

    #[test]
    fn every_fixture_renders() {
        for fixture in page().fixtures {
            assert!(!dump(fixture).is_empty(), "{fixture}: empty");
        }
    }

    #[test]
    fn off_shows_the_features_page_without_the_logger() {
        let out = dump("off");
        // The dump prints no toggle labels: the logger's description shows its switch.
        assert!(
            out.contains("Remembers message text on this device"),
            "{out}"
        );
        assert!(!out.contains("Max messages kept"), "{out}");
        assert!(!out.contains(BODY_START), "{out}");
    }

    #[test]
    fn overlay_shows_the_long_body_and_the_dismiss_button() {
        let out = dump("overlay");
        assert!(out.contains(BODY_START), "{out}");
        assert!(out.contains(BODY_END), "{out}");
        assert!(out.contains("Deleted message"), "{out}");
        assert!(out.contains("×"), "{out}");
        assert!(out.contains("@marc:example.org"), "{out}");
    }

    #[test]
    fn dismiss_takes_the_overlay_away_and_queues_the_command() {
        let mut page = build("overlay");
        // The overlay's dismiss button sends the app message that wraps the screen message.
        page.update(&PageMsg::new(app::Message::Extras(
            Message::DismissDeleted(EventId::from(TARGET_EVENT)),
        )));
        let log = page.take_log();
        assert!(
            log.iter().any(|line| line.contains("DismissDeleted")),
            "{log:?}"
        );
        let out = harness::transcript_capped(page.as_mut(), None, 0).expect("dump");
        assert!(!out.contains(BODY_START), "{out}");
    }

    #[test]
    fn settings_shows_the_limits_and_clear_log() {
        let out = dump("settings");
        assert!(out.contains("Max messages kept"), "{out}");
        assert!(out.contains("Max characters per message"), "{out}");
        assert!(out.contains("Between 100 and 20000"), "{out}");
        assert!(out.contains("Clear log"), "{out}");
        assert!(!out.contains("Confirm clear"), "{out}");
    }

    #[test]
    fn invalid_limit_says_so_and_sends_nothing() {
        let out = dump("settings_invalid");
        assert!(out.contains("Enter a whole number in each field"), "{out}");
        let mut page = build("settings_invalid");
        let log = page.take_log();
        assert!(
            !log.iter().any(|line| line.contains("SetLoggerLimits")),
            "{log:?}"
        );
    }

    #[test]
    fn out_of_range_limit_is_sent_clamped_with_a_note() {
        let mut page = build("settings");
        send(&mut page, Message::LoggerBodyInput("99999".to_owned()));
        send(&mut page, Message::ApplyLoggerLimits);
        let log = page.take_log();
        assert!(
            log.iter()
                .any(|line| line.contains("SetLoggerLimits") && line.contains("max_body: 20000")),
            "{log:?}"
        );
        let out = harness::transcript_capped(page.as_mut(), None, 0).expect("dump");
        assert!(
            out.contains("Values out of range were set to the nearest limit"),
            "{out}"
        );
    }

    #[test]
    fn confirm_clear_asks_for_the_second_press() {
        let out = dump("confirm_clear");
        assert!(out.contains("Confirm clear"), "{out}");
        assert!(!out.contains("Clear log"), "{out}");
    }

    #[test]
    fn confirm_clear_empties_the_log() {
        let mut page = build("confirm_clear");
        send(&mut page, Message::ConfirmClearLog);
        let log = page.take_log();
        assert!(
            log.iter().any(|line| line.contains("ClearMessageLog")),
            "{log:?}"
        );
        let out = harness::transcript_capped(page.as_mut(), None, 0).expect("dump");
        assert!(out.contains("Clear log"), "{out}");
        assert!(!out.contains("Confirm clear"), "{out}");
    }

    #[test]
    fn empty_log_draws_no_overlay() {
        let out = dump("empty");
        assert!(!out.contains("Deleted message"), "{out}");
        assert!(!out.contains(BODY_START), "{out}");
        assert!(!out.contains("@marc:example.org"), "{out}");
    }

    #[test]
    fn error_fixture_shows_both_failures() {
        let out = dump("error");
        assert!(
            out.contains("Could not update the message log limits"),
            "{out}"
        );
        assert!(out.contains("Could not clear the message log"), "{out}");
    }

    #[test]
    fn error_fixture_reads_the_limits_and_the_log_again() {
        let mut page = build("error");
        let log = page.take_log();
        assert!(
            log.iter().any(|line| line.contains("SetLoggerLimits")),
            "{log:?}"
        );
        assert!(
            log.iter().any(|line| line.contains("ClearMessageLog")),
            "{log:?}"
        );
        assert!(
            log.iter().any(|line| line.contains("GetLoggerLimits")),
            "{log:?}"
        );
        assert!(
            log.iter().any(|line| line.contains("GetDeletedMessages")),
            "{log:?}"
        );
    }
}
