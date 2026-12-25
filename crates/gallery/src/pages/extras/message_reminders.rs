//! Gallery page of the Message reminders mod: its settings page, the list, and the choice of a time.
//! The times follow the clock, so the tests check the labels.

use core_api::extras::{
    MessageRemindersCmd, MessageRemindersEvt, MessageRemindersSettings, ModCmd, Reminder,
    ReminderText,
};
use core_api::{Event, EventId, ExtrasCmd, FeatureId, RoomId};
use ui::screens::extras::mods::Page as ModPage;
use ui::screens::extras::mods::message_reminders::{Message, Preset};
use ui::widgets::time::now_ms;

use super::fake_core::{FakeExtrasCore, refused};
use crate::registry::{Page, PageView};

const HOUR_MS: u64 = 3_600_000;
const ROOM: &str = "!design:lattice.test";

/// The page. `settings` is the settings page, the others are the dialog: the `list` (waiting ones,
/// one of a deleted message, one that fired), `empty`, `loading` (the core does not answer),
/// `error` (the list cannot be read), `long` texts, then the choice of a time: `picker`, `custom`
/// (typed), `unreadable` (typed wrong), `change` (a message that has one), `refused` (by the core).
pub fn page() -> Page {
    Page {
        name: "extras_message_reminders",
        fixtures: &[
            "settings",
            "list",
            "empty",
            "loading",
            "error",
            "long",
            "picker",
            "custom",
            "unreadable",
            "change",
            "refused",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut settings = MessageRemindersSettings::default();
    let mut reminders = match fixture {
        "empty" => Vec::new(),
        "long" => vec![long()],
        _ => stored(),
    };
    let (answers, unread) = (fixture != "loading", fixture == "error");
    let refuses = fixture == "refused";
    let mut page = FakeExtrasCore::new([FeatureId::MessageReminders], move |command| {
        let ExtrasCmd::Mod(ModCmd::MessageReminders(command)) = command else {
            return None;
        };
        answers.then(|| match command {
            MessageRemindersCmd::List { request } if unread => refused(request),
            MessageRemindersCmd::Set { request, .. } if refuses => refused(request),
            command => answer(command, &mut settings, &mut reminders),
        })
    });
    let new = || Message::Pick(RoomId::from(ROOM), EventId::from("$new:lattice.test"));
    let messages = match fixture {
        "settings" => {
            page.open(ModPage::MessageReminders);
            Vec::new()
        }
        "picker" => vec![new()],
        "refused" => vec![new(), Message::Save],
        "custom" | "unreadable" => vec![
            new(),
            Message::Preset(Preset::Custom),
            Message::Day("2099-12-01".to_owned()),
            Message::Clock(
                if fixture == "custom" {
                    "9:30"
                } else {
                    "half nine"
                }
                .to_owned(),
            ),
        ],
        "change" => vec![Message::Pick(
            RoomId::from(ROOM),
            EventId::from("$plan:lattice.test"),
        )],
        _ => vec![Message::OpenList],
    };
    for message in messages {
        page.apply(message);
    }
    Box::new(page)
}

fn reminder(event: &str, room: &str, sender: &str, preview: Option<&str>, due_ms: u64) -> Reminder {
    Reminder {
        room: RoomId::from(ROOM),
        event: EventId::from(event),
        room_name: ReminderText(room.to_owned()),
        sender_name: ReminderText(sender.to_owned()),
        preview: preview.map(|text| ReminderText(text.to_owned())),
        gone: false,
        due_ms,
        fired_ms: None,
    }
}

fn stored() -> Vec<Reminder> {
    let now = now_ms();
    let plan = "Can you look at the new plan before the meeting?";
    let gone = reminder(
        "$gone:lattice.test",
        "Random",
        "Bob",
        None,
        now + 30 * HOUR_MS,
    );
    let fired = reminder(
        "$fired:lattice.test",
        "Carol",
        "Carol",
        Some("Call me back"),
        now,
    );
    vec![
        reminder(
            "$plan:lattice.test",
            "Design",
            "Alice",
            Some(plan),
            now + HOUR_MS,
        ),
        Reminder { gone: true, ..gone },
        Reminder {
            due_ms: now.saturating_sub(HOUR_MS),
            fired_ms: Some(now.saturating_sub(HOUR_MS)),
            ..fired
        },
    ]
}

fn long() -> Reminder {
    let words = "A long message that goes on ".repeat(7);
    let name = "Averyveryverylongname".repeat(5);
    reminder(
        "$long:lattice.test",
        &name,
        &name,
        Some(&words),
        now_ms() + 90 * 24 * HOUR_MS,
    )
}

/// Answers one command the way the core would.
fn answer(
    command: MessageRemindersCmd,
    settings: &mut MessageRemindersSettings,
    reminders: &mut Vec<Reminder>,
) -> Event {
    let request = match command {
        MessageRemindersCmd::GetSettings { request } => {
            return MessageRemindersEvt::Settings {
                request: Some(request),
                settings: settings.clone(),
            }
            .into();
        }
        MessageRemindersCmd::SetSettings {
            request,
            settings: changed,
        } => {
            *settings = changed;
            return MessageRemindersEvt::Settings {
                request: Some(request),
                settings: settings.clone(),
            }
            .into();
        }
        MessageRemindersCmd::Set {
            request,
            event,
            due_ms,
            ..
        } => {
            reminders.retain(|reminder| reminder.event != event);
            let new = reminder(
                event.as_str(),
                "Design",
                "Alice",
                Some("See you there"),
                due_ms,
            );
            reminders.insert(0, new);
            request
        }
        MessageRemindersCmd::Remove { request, event, .. } => {
            reminders.retain(|reminder| reminder.event != event);
            request
        }
        MessageRemindersCmd::ClearFired { request } => {
            reminders.retain(|reminder| reminder.fired_ms.is_none());
            request
        }
        MessageRemindersCmd::List { request } | MessageRemindersCmd::Opened { request, .. } => {
            request
        }
    };
    MessageRemindersEvt::List {
        request: Some(request),
        reminders: reminders.clone(),
    }
    .into()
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
        for (fixture, shown) in [
            ("settings", "Notify even if the room is open"),
            ("list", "Past reminders"),
            ("list", "This message was deleted or can no longer be read."),
            ("empty", "No reminders"),
            ("loading", "Loading…"),
            ("error", "Couldn't load your reminders"),
            ("picker", "Tomorrow morning"),
            ("custom", "1 Dec 2099 at 09:30"),
            ("unreadable", "Type a day like"),
            ("change", "Remove reminder"),
            ("refused", "Couldn't save the change"),
        ] {
            let dump = dump(fixture);
            assert!(dump.contains(shown), "{fixture}: {dump}");
        }
    }
}
