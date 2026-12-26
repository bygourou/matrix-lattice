//! The Translate mod: its entry in the message menu, the translation under a message, and its
//! button in the composer bar.

use core_api::FeatureId;
use core_api::extras::TranslateText;
use iced::Element;
use iced::widget::container;

use super::super::{
    ComposerTarget, ExtCtx, ExtMessage, Extension, Extensions, MenuItem, MessageTarget, TileTarget,
};
use super::ext;
use crate::screens::extras;
use crate::screens::extras::mods::translate::{Message, State, draft_ready};
use crate::t;
use crate::theme;
use crate::widgets::icon::{self, Icon};
use crate::widgets::menu::Item;

/// Side of the icon of the composer button, in logical pixels, as its neighbours.
const ICON_SIZE: f32 = 20.0;
/// Width of the avatar column of the timeline: the translation lines up with the message.
const TILE_GUTTER: f32 = 64.0;

/// Registers the entries of the mod.
pub(super) fn register(extensions: &mut Extensions) {
    extensions.message_menu.register(Box::new(MessageEntry));
    extensions.tile_overlays.register(Box::new(Translation));
    extensions
        .composer_buttons
        .register(Box::new(ComposerButton));
}

/// The state of the mod, while the feature is on.
fn state<'a>(ctx: &ExtCtx<'a>) -> Option<&'a State> {
    let extras = ctx.get::<extras::State>()?;
    extras
        .is_enabled(FeatureId::Translate)
        .then(|| &extras.mods().translate)
}

/// Translate, or Show original once translated, in the menu of a text message.
struct MessageEntry;

impl Extension<MessageTarget> for MessageEntry {
    fn key(&self) -> &'static str {
        "mod.translate"
    }

    fn menu_items(&self, ctx: &ExtCtx<'_>, target: &MessageTarget) -> Vec<MenuItem> {
        let Some(state) = state(ctx).filter(|state| state.in_message_menu()) else {
            return Vec::new();
        };
        let Some(text) = target
            .text
            .as_ref()
            .filter(|text| !text.0.trim().is_empty())
        else {
            return Vec::new();
        };
        let (room, event) = (target.room.clone(), target.event.clone());
        let (label, message) = if state.is_shown(&room, &event) {
            (
                t!("mod-translate-show-original"),
                Message::ShowOriginal(room, event),
            )
        } else {
            (
                t!("mod-translate-entry"),
                Message::Translate(room, event, TranslateText(text.0.clone())),
            )
        };
        vec![Item::Action {
            label,
            icon: None,
            on_select: Some(ext(message)),
            destructive: false,
        }]
    }
}

/// The translation under its message.
struct Translation;

impl Extension<TileTarget> for Translation {
    fn key(&self) -> &'static str {
        "mod.translate"
    }

    fn view<'a>(
        &'a self,
        ctx: &ExtCtx<'a>,
        target: &TileTarget,
    ) -> Option<Element<'a, ExtMessage>> {
        if target.redacted {
            return None;
        }
        let view = state(ctx)?.message_view(&target.room, &target.event)?;
        let space = &theme::active().space;
        let view = container(view.map(ext)).padding(iced::Padding {
            top: space.x1,
            right: space.x4,
            bottom: space.x2,
            left: TILE_GUTTER,
        });
        Some(view.into())
    }
}

/// The button that opens the dialog of the draft. Disabled without a text to translate.
struct ComposerButton;

impl ComposerButton {
    /// `None` when the button is not offered, else its message, `None` when it is disabled.
    fn action(ctx: &ExtCtx<'_>, target: &ComposerTarget) -> Option<Option<ExtMessage>> {
        state(ctx).filter(|state| state.in_composer())?;
        Some(draft_ready(&target.text).then(|| {
            ext(Message::OpenDraft(
                target.room.clone(),
                target.thread.clone(),
                TranslateText(target.text.clone()),
            ))
        }))
    }
}

impl Extension<ComposerTarget> for ComposerButton {
    fn key(&self) -> &'static str {
        "mod.translate"
    }

    fn view<'a>(
        &'a self,
        ctx: &ExtCtx<'a>,
        target: &ComposerTarget,
    ) -> Option<Element<'a, ExtMessage>> {
        Some(icon::icon_button_labelled(
            Icon::Public,
            ICON_SIZE,
            Self::action(ctx, target)?,
            &t!("mod-translate-composer"),
        ))
    }

    fn menu_items(&self, ctx: &ExtCtx<'_>, target: &ComposerTarget) -> Vec<MenuItem> {
        let item = |on_select| Item::Action {
            label: t!("mod-translate-composer"),
            icon: Some(Icon::Public),
            on_select,
            destructive: false,
        };
        Self::action(ctx, target).map(item).into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use core_api::extras::{TranslateEvt, TranslateSettings};
    use core_api::{Event, EventId, ExtrasEvt, RoomId};

    use super::*;
    use crate::extensions::MessageText;

    fn target(text: Option<&str>) -> MessageTarget {
        MessageTarget {
            room: RoomId::from("!room:example.org"),
            event: EventId::from("$event"),
            text: text.map(|text| MessageText(text.to_owned())),
        }
    }

    fn draft(text: &str) -> ComposerTarget {
        ComposerTarget {
            room: RoomId::from("!room:example.org"),
            thread: None,
            text: text.to_owned(),
        }
    }

    fn turn_on(extras: &mut extras::State) {
        extras.on_event(&Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: vec![FeatureId::Translate],
        }));
        let request = serde_json::to_value(extras.take_outbox())
            .ok()
            .and_then(|sent| find_request(&sent))
            .expect("the settings are read");
        extras.on_event(
            &TranslateEvt::Settings {
                request: Some(request),
                settings: TranslateSettings::default(),
            }
            .into(),
        );
    }

    /// The first `request` in a serialised command.
    fn find_request(value: &serde_json::Value) -> Option<core_api::RequestId> {
        match value {
            serde_json::Value::Object(fields) => match fields.get("request") {
                Some(request) => serde_json::from_value(request.clone()).ok(),
                None => fields.values().find_map(find_request),
            },
            serde_json::Value::Array(items) => items.iter().find_map(find_request),
            _ => None,
        }
    }

    #[test]
    fn entries_show_with_the_feature_on_for_a_text() {
        let extensions = crate::extensions::new();
        let mut extras = extras::State::default();
        let menu = |extras: &extras::State, text| {
            let ctx = ExtCtx::new(extras);
            extensions
                .message_menu
                .menu_items(&ctx, &target(text))
                .len()
        };
        let buttons = |extras: &extras::State, text| {
            let ctx = ExtCtx::new(extras);
            extensions.composer_buttons.menu_items(&ctx, &draft(text))
        };
        assert_eq!(menu(&extras, Some("Hello")), 0);
        assert!(buttons(&extras, "Hello").is_empty());

        turn_on(&mut extras);
        assert_eq!(menu(&extras, Some("Hello")), 1);
        // An image, a sticker: there is no text.
        assert_eq!(menu(&extras, None), 0);
        for (text, enabled) in [("Hello", true), ("", false), ("/leave", false)] {
            match buttons(&extras, text).as_slice() {
                [Item::Action { on_select, .. }] => {
                    assert_eq!(on_select.is_some(), enabled, "{text}");
                }
                other => panic!("expected one button, got {}", other.len()),
            }
        }
    }

    #[test]
    fn a_translation_shows_under_its_message_only() {
        let extensions = crate::extensions::new();
        let mut extras = extras::State::default();
        turn_on(&mut extras);
        let (room, event) = (RoomId::from("!room:example.org"), EventId::from("$event"));
        let text = TranslateText("Hello".to_owned());
        let _ = extras.update(Message::Translate(room.clone(), event.clone(), text).into());
        let views = |event: EventId, redacted| {
            let ctx = ExtCtx::new(&extras);
            let room = room.clone();
            let target = TileTarget {
                room,
                event,
                redacted,
            };
            extensions.tile_overlays.views(&ctx, &target).len()
        };
        assert_eq!(views(event.clone(), false), 1);
        assert_eq!(views(event, true), 0);
        assert_eq!(views(EventId::from("$other"), false), 0);
    }
}
