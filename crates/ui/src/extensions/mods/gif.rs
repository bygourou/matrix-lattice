//! The GIF picker: its button in the composer bar.

use core_api::FeatureId;
use iced::Element;
use iced::widget::space;

use super::super::{ComposerTarget, ExtCtx, ExtMessage, Extension, Extensions, MenuItem};
use super::ext;
use crate::screens::extras::{self, Message, gif_picker};
use crate::t;
use crate::widgets::button;
use crate::widgets::menu::{self, Item};

/// Registers the entries of the mod.
pub(super) fn register(extensions: &mut Extensions) {
    extensions.composer_buttons.register(Box::new(GifButton));
}

/// The GIF button of the composer bar, with the GifPicker feature on. It opens the GIF picker
/// as a popover of the button, for the room (and thread) the composer writes to, and closes it
/// again when clicked while open.
struct GifButton;

impl Extension<ComposerTarget> for GifButton {
    fn key(&self) -> &'static str {
        "w10.gif"
    }

    fn view<'a>(
        &'a self,
        ctx: &ExtCtx<'a>,
        target: &ComposerTarget,
    ) -> Option<Element<'a, ExtMessage>> {
        let extras = ctx.get::<extras::State>()?;
        if !extras.is_enabled(FeatureId::GifPicker) {
            return None;
        }
        let open = extras.gif_picker_open_for(&target.room, target.thread.as_ref());
        let button = button::labelled(
            button::tertiary(
                &t!("w10-gif-button"),
                Some(gif_button_message(target, open)),
            ),
            &t!("w10-gif-picker"),
        );
        let content: Element<'a, ExtMessage> = if open {
            gif_picker::view(extras).map(ext)
        } else {
            space().into()
        };
        Some(menu::popover_end(
            button,
            content,
            open,
            ext(Message::CloseGifPicker),
        ))
    }

    fn menu_items(&self, ctx: &ExtCtx<'_>, target: &ComposerTarget) -> Vec<MenuItem> {
        let Some(extras) = ctx.get::<extras::State>() else {
            return Vec::new();
        };
        if !extras.is_enabled(FeatureId::GifPicker) {
            return Vec::new();
        }
        let open = extras.gif_picker_open_for(&target.room, target.thread.as_ref());
        vec![Item::Action {
            label: t!("w10-gif-button").to_string(),
            icon: None,
            on_select: Some(gif_button_message(target, open)),
            destructive: false,
        }]
    }
}

/// The message of the GIF button: it closes the GIF picker while `open`, else opens it for the
/// composer `target`.
fn gif_button_message(target: &ComposerTarget, open: bool) -> ExtMessage {
    if open {
        ext(Message::CloseGifPicker)
    } else {
        open_gif_picker_message(target)
    }
}

/// The message that opens the GIF picker for the composer `target`.
fn open_gif_picker_message(target: &ComposerTarget) -> ExtMessage {
    ext(Message::OpenGifPicker(
        target.room.clone(),
        target.thread.clone(),
    ))
}

#[cfg(test)]
mod tests {
    use core_api::{Event, EventId, ExtrasEvt, RoomId};

    use super::*;

    #[test]
    fn gif_button_shown_only_when_the_feature_is_on() {
        let extensions = crate::extensions::new();
        assert!(extensions.composer_buttons.keys().contains(&"w10.gif"));
        let mut extras: extras::State = Default::default();
        let target = ComposerTarget {
            room: RoomId::from("!room:example.org"),
            thread: None,
            text: String::new(),
        };

        let ctx = ExtCtx::new(&extras);
        assert!(extensions.composer_buttons.views(&ctx, &target).is_empty());

        extras.on_event(&Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: vec![FeatureId::GifPicker],
        }));
        let ctx = ExtCtx::new(&extras);
        assert_eq!(extensions.composer_buttons.views(&ctx, &target).len(), 1);
    }

    #[test]
    fn gif_button_message_carries_the_composer_room_and_thread() {
        let thread = EventId::from("$root:example.org");
        let target = ComposerTarget {
            room: RoomId::from("!room:example.org"),
            thread: Some(thread.clone()),
            text: String::new(),
        };
        match crate::app::Message::from(open_gif_picker_message(&target)) {
            crate::app::Message::Extras(Message::OpenGifPicker(room, opened_thread)) => {
                assert_eq!(room, RoomId::from("!room:example.org"));
                assert_eq!(opened_thread, Some(thread));
            }
            _ => panic!("the GIF button must open the GIF picker"),
        }
    }

    #[test]
    fn gif_button_toggles_the_popover_of_its_composer() {
        let extensions = crate::extensions::new();
        let mut extras: extras::State = Default::default();
        extras.on_event(&Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: vec![FeatureId::GifPicker],
        }));
        let room = RoomId::from("!room:example.org");
        let target = ComposerTarget {
            room: room.clone(),
            thread: None,
            text: String::new(),
        };
        assert!(!extras.gif_picker_open_for(&room, None));
        assert!(matches!(
            crate::app::Message::from(gif_button_message(&target, false)),
            crate::app::Message::Extras(Message::OpenGifPicker(opened, None)) if opened == room
        ));

        let _ = extras.update(Message::OpenGifPicker(room.clone(), None));
        assert!(extras.gif_picker_open_for(&room, None));
        assert!(!extras.gif_picker_open_for(&RoomId::from("!other:example.org"), None));
        assert!(matches!(
            crate::app::Message::from(gif_button_message(&target, true)),
            crate::app::Message::Extras(Message::CloseGifPicker)
        ));
        let ctx = ExtCtx::new(&extras);
        assert_eq!(extensions.composer_buttons.views(&ctx, &target).len(), 1);
    }

    #[test]
    fn gif_button_is_offered_in_a_thread() {
        let extensions = crate::extensions::new();
        let mut extras: extras::State = Default::default();
        extras.on_event(&Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: vec![FeatureId::GifPicker],
        }));
        let room = RoomId::from("!room:example.org");
        let root = EventId::from("$root:example.org");
        let target = ComposerTarget {
            room: room.clone(),
            thread: Some(root.clone()),
            text: String::new(),
        };
        let ctx = ExtCtx::new(&extras);
        assert_eq!(extensions.composer_buttons.views(&ctx, &target).len(), 1);
        assert!(matches!(
            crate::app::Message::from(gif_button_message(&target, false)),
            crate::app::Message::Extras(Message::OpenGifPicker(opened, Some(opened_thread)))
                if opened == room && opened_thread == root
        ));
        let _ = extras.update(Message::OpenGifPicker(room.clone(), Some(root.clone())));
        assert!(extras.gif_picker_open_for(&room, Some(&root)));
        assert!(!extras.gif_picker_open_for(&room, None));
    }
}
