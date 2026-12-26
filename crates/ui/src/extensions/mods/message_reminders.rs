//! The Message reminders mod: its entry in the message menu, and the button of the space bar that
//! opens the list.

use core_api::FeatureId;
use iced::alignment::Horizontal;
use iced::widget::container;
use iced::{Element, Length};

use super::super::{
    ExtCtx, ExtMessage, Extension, Extensions, MenuItem, MessageTarget, SpaceBarTarget,
};
use super::ext;
use crate::screens::extras;
use crate::screens::extras::mods::message_reminders::Message;
use crate::t;
use crate::widgets::icon::{self, Icon};
use crate::widgets::menu::Item;
use crate::widgets::tooltip::Position;

/// Side of the button's icon, in logical pixels, like the other buttons of the space bar.
const ICON_SIZE: f32 = 20.0;

/// Registers the entries of the mod.
pub(super) fn register(extensions: &mut Extensions) {
    extensions.message_menu.register(Box::new(MessageEntry));
    extensions.space_bar.register(Box::new(ListButton));
}

/// The extras state, while the feature is on.
fn enabled<'a>(ctx: &ExtCtx<'a>) -> Option<&'a extras::State> {
    ctx.get::<extras::State>()
        .filter(|extras| extras.is_enabled(FeatureId::MessageReminders))
}

/// "Remind me…" in the message menu, or "Change reminder…" on a message that has one.
struct MessageEntry;

impl Extension<MessageTarget> for MessageEntry {
    fn key(&self) -> &'static str {
        "mod.message-reminders"
    }

    fn menu_items(&self, ctx: &ExtCtx<'_>, target: &MessageTarget) -> Vec<MenuItem> {
        let Some(extras) = enabled(ctx) else {
            return Vec::new();
        };
        let reminders = &extras.mods().message_reminders;
        let label = if reminders.waiting(&target.room, &target.event).is_some() {
            t!("mod-message-reminders-entry-change")
        } else {
            t!("mod-message-reminders-entry")
        };
        vec![Item::Action {
            label,
            icon: Some(Icon::Time),
            on_select: Some(ext(Message::Pick(
                target.room.clone(),
                target.event.clone(),
            ))),
            destructive: false,
        }]
    }
}

/// The Reminders button of the space bar.
struct ListButton;

impl Extension<SpaceBarTarget> for ListButton {
    fn key(&self) -> &'static str {
        "mod.message-reminders-list"
    }

    fn view<'a>(
        &'a self,
        ctx: &ExtCtx<'a>,
        _target: &SpaceBarTarget,
    ) -> Option<Element<'a, ExtMessage>> {
        enabled(ctx)?;
        let button: Element<'a, Message> = icon::icon_button_labelled_at(
            Icon::Time,
            ICON_SIZE,
            Some(Message::OpenList),
            &t!("mod-message-reminders-list-title"),
            Position::Right,
        );
        let centred: Element<'a, Message> = container(button)
            .width(Length::Fill)
            .align_x(Horizontal::Center)
            .into();
        Some(centred.map(ext))
    }
}

#[cfg(test)]
mod tests {
    use core_api::extras::{MessageRemindersEvt, Reminder, ReminderText};
    use core_api::{Event, EventId, ExtrasEvt, RoomId};

    use super::*;

    /// The labels of the entries of the message menu.
    fn labels(extras: &extras::State) -> Vec<String> {
        let target = MessageTarget {
            room: RoomId::from("!room:example.org"),
            event: EventId::from("$event"),
            text: None,
        };
        MessageEntry
            .menu_items(&ExtCtx::new(extras), &target)
            .into_iter()
            .map(|item| match item {
                Item::Action { label, .. } => label,
                _ => panic!("expected an action"),
            })
            .collect()
    }

    #[test]
    fn entries_follow_the_feature_and_the_reminder_of_the_message() {
        let mut extras = extras::State::default();
        assert!(labels(&extras).is_empty());
        assert!(
            ListButton
                .view(&ExtCtx::new(&extras), &SpaceBarTarget)
                .is_none()
        );

        extras.on_event(&Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: vec![FeatureId::MessageReminders],
        }));
        assert_eq!(labels(&extras), ["Remind me…"]);
        assert!(
            ListButton
                .view(&ExtCtx::new(&extras), &SpaceBarTarget)
                .is_some()
        );

        extras.on_event(
            &MessageRemindersEvt::List {
                request: None,
                reminders: vec![Reminder {
                    room: RoomId::from("!room:example.org"),
                    event: EventId::from("$event"),
                    room_name: ReminderText::default(),
                    sender_name: ReminderText::default(),
                    preview: None,
                    gone: false,
                    due_ms: 1,
                    fired_ms: None,
                }],
            }
            .into(),
        );
        assert_eq!(labels(&extras), ["Change reminder…"]);
    }
}
