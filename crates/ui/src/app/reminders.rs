//! The reminders that are due (17.5): the core of each account says when, and the app shows them,
//! as desktop notifications or as notices of the window. A click opens the message.

use core_api::extras::{MessageRemindersCmd, MessageRemindersEvt, ModEvt, Reminder};

use core_api::ExtrasEvt;

use super::accounts::NotificationParts;
use super::*;
use crate::screens::extras::mods::message_reminders::due_text;

impl App {
    /// Shows the reminder an event of account `key` says is due. It is shown whatever the window
    /// shows: as a notice of the window when desktop notifications are off, or when the user reads
    /// its room and chose not to be notified then.
    pub(super) fn show_due_reminder(&mut self, key: AccountKey, event: &Event) {
        let Event::Extras(ExtrasEvt::Mod(ModEvt::MessageReminders(MessageRemindersEvt::Due {
            reminder,
            missed,
            silent,
            notify_open_room,
        }))) = event
        else {
            return;
        };
        let in_window = !self.user_settings.desktop_notifications()
            || (!notify_open_room && self.reading_room(key, &reminder.room));
        // A notice of the window is behind the app lock: only the desktop needs the mask.
        let hidden = if in_window {
            self.hides_names_of(key)
        } else {
            self.desktop_hides(key)
        };
        let text = due_text(
            reminder,
            *missed,
            hidden,
            self.display_prefs.twelve_hour_timestamps,
        );
        if in_window {
            self.reminder_toast(key, reminder, &format!("{}\n{}", text.title, text.body));
            return;
        }
        self.post_notification(
            key,
            NotificationParts {
                room: &reminder.room,
                event: Some(&reminder.event),
                // One name for both: the body is shown as it is, with no sender before it.
                room_name: text.title.clone(),
                sender_name: text.title,
                body: text.body,
                noisy: !silent,
                highlight: false,
            },
        );
    }

    /// A notice that stays until the user closes it or opens the message.
    fn reminder_toast(&mut self, key: AccountKey, reminder: &Reminder, text: &str) {
        let account = self
            .accounts
            .slots
            .get(&key)
            .and_then(|slot| slot.user.as_ref())
            .map(ToString::to_string);
        let open = Message::Host(HostEvent::OpenRoom {
            account,
            room: reminder.room.as_str().to_owned(),
            event: Some(reminder.event.as_str().to_owned()),
        });
        let id = self.next_toast_id;
        self.next_toast_id = self.next_toast_id.wrapping_add(1);
        self.shell.push_toast(
            Toast::new(id, Kind::Info, text)
                .action(t!("mod-message-reminders-due-open"), open)
                .duration(None),
        );
    }

    /// Opens a room at the message of a reminder of the shown account.
    pub(super) fn open_reminder(&mut self, room: RoomId, event: EventId) -> Task<Message> {
        self.reminder_opened(self.shown_key(), &room, &event);
        self.open_event_when_listed(room, event)
    }

    /// Tells the core of `key` that a message was opened from a notification or the list: its
    /// reminder goes if it fired. Nothing happens for a message without one.
    pub(super) fn reminder_opened(&self, key: AccountKey, room: &RoomId, event: &EventId) {
        self.send_to(
            key,
            MessageRemindersCmd::Opened {
                request: RequestId::next(),
                room: room.clone(),
                event: event.clone(),
            }
            .into(),
        );
    }
}
