//! Entries contributed by W10. Owned by W10.

use crate::theme::fonts::text;
use core_api::FeatureId;
use core_api::extras::{DeletedMessage, MuteDuration, StatusMode};
use core_api::rooms::{RoomListFilter, RoomSort};
use iced::alignment::Horizontal;
use iced::widget::{column, container, row, space};
use iced::{Alignment, Background, Border, Color, Element, Length};

use super::{
    ComposerTarget, ExtCtx, ExtMessage, Extension, MenuItem, MessageTarget, RoomListTarget,
    RoomTarget, SettingsScope, SettingsTarget, SpaceBarTarget, TileTarget, UserMenuTarget,
};
use crate::screens::extras::{
    self, Message, gif_picker, notification_sounds, pinned_rooms, settings, status, subscriptions,
};
use crate::screens::room_list;
use crate::t;
use crate::theme::{self, Tokens};
use crate::widgets::accessible;
use crate::widgets::avatar;
use crate::widgets::button;
use crate::widgets::icon::{self, Icon};
use crate::widgets::menu::{self, Item};
use crate::widgets::tooltip::Position;

/// Side of the Saved messages button's icon, in logical pixels.
const SAVED_ICON_SIZE: f32 = 20.0;

/// Side of the own avatar in the user menu, which the presence dot is sized from.
const OWN_AVATAR_SIZE: f32 = 32.0;

/// Width of the canvas-coloured ring around the presence dot, in logical pixels.
const DOT_RING_WIDTH: f32 = 2.0;

/// The modes offered in the user menu, in menu order.
const MENU_MODES: [StatusMode; 5] = [
    StatusMode::Online,
    StatusMode::Away,
    StatusMode::Busy,
    StatusMode::Offline,
    StatusMode::Automatic,
];

/// Wraps a message of the extras screen as an extension message of the app.
fn ext(message: Message) -> ExtMessage {
    ExtMessage::new(crate::app::Message::Extras(message))
}

/// Registers the W10 entries in the extension registries.
pub fn register(extensions: &mut super::Extensions) {
    extensions.settings_tabs.register(Box::new(FeaturesTab));
    extensions.room_menu.register(Box::new(HideRoomEntry));
    extensions.room_menu.register(Box::new(PinRoomEntry));
    extensions.room_menu.register(Box::new(SubscribeEntry));
    extensions.room_menu.register(Box::new(MuteEntry));
    extensions.message_menu.register(Box::new(SaveMessageEntry));
    extensions.space_bar.register(Box::new(PinnedRoomsSlot));
    extensions.space_bar.register(Box::new(SavedMessagesButton));
    extensions.space_bar.register(Box::new(SubscriptionButtons));
    extensions.room_list_sections.register(Box::new(LatestChip));
    extensions.composer_buttons.register(Box::new(GifButton));
    extensions.user_menu.register(Box::new(StatusMenu));
    extensions.user_menu.register(Box::new(GhostMenu));
    extensions.user_menu.register(Box::new(StreamerMenu));
    extensions.user_avatar.register(Box::new(StatusDot));
    extensions.tile_overlays.register(Box::new(DeletedOverlay));
    extensions
        .room_notifications
        .register(Box::new(RoomNotificationSoundEntry));
}

/// The Features page of the user settings' Extensions tab.
struct FeaturesTab;

impl Extension<SettingsTarget> for FeaturesTab {
    fn key(&self) -> &'static str {
        "w10.features"
    }

    fn view<'a>(
        &'a self,
        ctx: &ExtCtx<'a>,
        target: &SettingsTarget,
    ) -> Option<Element<'a, ExtMessage>> {
        let extras = ctx.get::<extras::State>()?;
        match target.scope {
            SettingsScope::User => Some(settings::view(extras).map(ext)),
            SettingsScope::Room(_) => None,
        }
    }
}

/// The room's notification sound section in the room settings Notifications tab, with the
/// CustomNotificationSounds feature on.
struct RoomNotificationSoundEntry;

impl Extension<SettingsTarget> for RoomNotificationSoundEntry {
    fn key(&self) -> &'static str {
        "w10.notification-sounds"
    }

    fn view<'a>(
        &'a self,
        ctx: &ExtCtx<'a>,
        target: &SettingsTarget,
    ) -> Option<Element<'a, ExtMessage>> {
        let extras = ctx.get::<extras::State>()?;
        match &target.scope {
            SettingsScope::Room(room) => {
                let tokens = theme::active();
                notification_sounds::room_view(extras, room, &tokens)
                    .map(|view| view.map(|message| ext(Message::NotificationSounds(message))))
            }
            SettingsScope::User => None,
        }
    }
}

/// The Hide room entry of the room context menu, with the HideRoom feature on.
struct HideRoomEntry;

impl Extension<RoomTarget> for HideRoomEntry {
    fn key(&self) -> &'static str {
        "w10.hide-room"
    }

    fn menu_items(&self, ctx: &ExtCtx<'_>, target: &RoomTarget) -> Vec<MenuItem> {
        let Some(extras) = ctx.get::<extras::State>() else {
            return Vec::new();
        };
        if !extras.is_enabled(FeatureId::HideRoom) || extras.is_room_hidden(&target.room) {
            return Vec::new();
        }
        vec![Item::Action {
            label: t!("w10-hide-room"),
            icon: None,
            on_select: Some(ext(Message::HideRoom(target.room.clone()))),
            destructive: false,
        }]
    }
}

/// The Pin room or Unpin room entry of the room context menu, with the PinRooms feature on.
struct PinRoomEntry;

impl Extension<RoomTarget> for PinRoomEntry {
    fn key(&self) -> &'static str {
        "w10.pin-room"
    }

    fn menu_items(&self, ctx: &ExtCtx<'_>, target: &RoomTarget) -> Vec<MenuItem> {
        let Some(extras) = ctx.get::<extras::State>() else {
            return Vec::new();
        };
        if !extras.is_enabled(FeatureId::PinRooms) {
            return Vec::new();
        }
        let (label, message) = if extras.is_room_pinned(&target.room) {
            (
                t!("w10-unpin-room"),
                Message::UnpinRoom(target.room.clone()),
            )
        } else {
            (t!("w10-pin-room"), Message::PinRoom(target.room.clone()))
        };
        vec![Item::Action {
            label,
            icon: None,
            on_select: Some(ext(message)),
            destructive: false,
        }]
    }
}

/// The Subscribe to a word entry of the room context menu, with the MessageSubscriptions feature
/// on. It opens the add dialog for the room.
struct SubscribeEntry;

impl Extension<RoomTarget> for SubscribeEntry {
    fn key(&self) -> &'static str {
        "w10.subscribe"
    }

    fn menu_items(&self, ctx: &ExtCtx<'_>, target: &RoomTarget) -> Vec<MenuItem> {
        let Some(extras) = ctx.get::<extras::State>() else {
            return Vec::new();
        };
        if !extras.is_enabled(FeatureId::MessageSubscriptions) {
            return Vec::new();
        }
        vec![Item::Action {
            label: t!("w10-subs-add-entry"),
            icon: None,
            on_select: Some(ext(Message::OpenAddSubscription(target.room.clone()))),
            destructive: false,
        }]
    }
}

/// The Mute for a time entries of the room context menu, with the TimedMute feature on: three
/// durations and until the user turns it back on. Unmute is added while the room is timed-muted.
///
/// With the feature off, no entry is shown, but a timed mute made before still ends: the core
/// restores the room's mode at its end, whatever the feature state. Unmute is only offered while
/// the room is timed-muted, so it never shows for a room the user muted by hand.
struct MuteEntry;

impl Extension<RoomTarget> for MuteEntry {
    fn key(&self) -> &'static str {
        "w10.mute"
    }

    fn menu_items(&self, ctx: &ExtCtx<'_>, target: &RoomTarget) -> Vec<MenuItem> {
        let Some(extras) = ctx.get::<extras::State>() else {
            return Vec::new();
        };
        if !extras.is_enabled(FeatureId::TimedMute) {
            return Vec::new();
        }
        let durations = [
            (t!("w10-mute-one-hour"), MuteDuration::OneHour),
            (t!("w10-mute-eight-hours"), MuteDuration::EightHours),
            (
                t!("w10-mute-twenty-four-hours"),
                MuteDuration::TwentyFourHours,
            ),
            (t!("w10-mute-forever"), MuteDuration::Forever),
        ];
        let mut items: Vec<MenuItem> = durations
            .into_iter()
            .map(|(label, duration)| Item::Action {
                label,
                icon: None,
                on_select: Some(ext(Message::MuteRoom(target.room.clone(), duration))),
                destructive: false,
            })
            .collect();
        if extras.is_timed_muted(&target.room) {
            items.push(Item::Action {
                label: t!("w10-unmute-room"),
                icon: None,
                on_select: Some(ext(Message::UnmuteRoom(target.room.clone()))),
                destructive: false,
            });
        }
        items
    }
}

/// The pinned rooms, as buttons of the space bar below the spaces, with the PinRooms feature on.
struct PinnedRoomsSlot;

impl Extension<SpaceBarTarget> for PinnedRoomsSlot {
    fn key(&self) -> &'static str {
        "w10.pinned-rooms"
    }

    fn view<'a>(
        &'a self,
        ctx: &ExtCtx<'a>,
        _target: &SpaceBarTarget,
    ) -> Option<Element<'a, ExtMessage>> {
        let extras = ctx.get::<extras::State>()?;
        pinned_rooms::view(extras).map(|element| element.map(ext))
    }
}

/// The deleted message under a redacted tile, with the MessageLogger feature on: the text the
/// logger kept, its sender, and a button to dismiss it. Shown only when the logger kept the
/// message, in the room of the tile.
struct DeletedOverlay;

impl Extension<TileTarget> for DeletedOverlay {
    fn key(&self) -> &'static str {
        "w10.deleted-message"
    }

    fn view<'a>(
        &'a self,
        ctx: &ExtCtx<'a>,
        target: &TileTarget,
    ) -> Option<Element<'a, ExtMessage>> {
        let extras = ctx.get::<extras::State>()?;
        if !target.redacted || !extras.is_enabled(FeatureId::MessageLogger) {
            return None;
        }
        let message = extras.deleted_message(&target.room, &target.event)?;
        Some(deleted_overlay(message).map(ext))
    }
}

/// The overlay of a deleted message: the label and the dismiss button on top, the sender, then
/// the text the logger kept.
fn deleted_overlay(message: &DeletedMessage) -> Element<'_, Message> {
    let tokens = theme::active();
    let colours = &tokens.colors;
    let dismiss_label = t!("w10-logger-dismiss-label");
    let dismiss = button::labelled(
        button::tertiary(
            &t!("w10-logger-dismiss"),
            Some(Message::DismissDeleted(message.event.clone())),
        ),
        &dismiss_label,
    );
    let heading = row![
        text(t!("w10-logger-deleted"))
            .size(tokens.font.size_body_sm)
            .color(colours.text_secondary)
            .width(Length::Fill),
        dismiss,
    ]
    .spacing(tokens.space.x2)
    .align_y(Alignment::Center);
    column![
        heading,
        text(message.sender.as_str())
            .size(tokens.font.size_body_sm)
            .color(colours.text_secondary),
        text(message.body.as_str())
            .size(tokens.font.size_body_md)
            .color(colours.text_critical_primary)
            .width(Length::Fill),
    ]
    .spacing(tokens.space.x1)
    .width(Length::Fill)
    .into()
}

/// The Save message or Remove from saved messages entry of the message context menu, with the
/// SaveMessage feature on.
struct SaveMessageEntry;

impl Extension<MessageTarget> for SaveMessageEntry {
    fn key(&self) -> &'static str {
        "w10.save-message"
    }

    fn menu_items(&self, ctx: &ExtCtx<'_>, target: &MessageTarget) -> Vec<MenuItem> {
        let Some(extras) = ctx.get::<extras::State>() else {
            return Vec::new();
        };
        if !extras.is_enabled(FeatureId::SaveMessage) {
            return Vec::new();
        }
        let (label, message) = if extras.is_message_saved(&target.room, &target.event) {
            (
                t!("w10-unsave-message"),
                Message::RemoveSavedMessage(target.room.clone(), target.event.clone()),
            )
        } else {
            (
                t!("w10-save-message"),
                Message::SaveMessage(target.room.clone(), target.event.clone()),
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

/// The Saved messages button of the space bar, below the pinned rooms, with the SaveMessage
/// feature on. It opens the saved messages dialog.
struct SavedMessagesButton;

impl Extension<SpaceBarTarget> for SavedMessagesButton {
    fn key(&self) -> &'static str {
        "w10.saved-messages"
    }

    fn view<'a>(
        &'a self,
        ctx: &ExtCtx<'a>,
        _target: &SpaceBarTarget,
    ) -> Option<Element<'a, ExtMessage>> {
        let extras = ctx.get::<extras::State>()?;
        if !extras.is_enabled(FeatureId::SaveMessage) {
            return None;
        }
        let button: Element<'a, Message> = icon::icon_button_labelled_at(
            Icon::Favourite,
            SAVED_ICON_SIZE,
            Some(Message::OpenSavedMessages),
            &t!("w10-saved-messages"),
            Position::Right,
        );
        let centred: Element<'a, Message> = container(button)
            .width(Length::Fill)
            .align_x(Horizontal::Center)
            .into();
        Some(centred.map(ext))
    }
}

/// The message subscriptions, as round buttons of the space bar below the saved messages button,
/// with the MessageSubscriptions feature on and at least one subscription.
struct SubscriptionButtons;

impl Extension<SpaceBarTarget> for SubscriptionButtons {
    fn key(&self) -> &'static str {
        "w10.subscriptions"
    }

    fn view<'a>(
        &'a self,
        ctx: &ExtCtx<'a>,
        _target: &SpaceBarTarget,
    ) -> Option<Element<'a, ExtMessage>> {
        let extras = ctx.get::<extras::State>()?;
        subscriptions::space_bar(extras).map(|element| element.map(ext))
    }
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

/// The Latest chip at the end of the room list's chips, with the RoomListSections feature on and
/// Latest not hidden. It shows every room, newest first; it is selected while the query is that.
struct LatestChip;

impl Extension<RoomListTarget> for LatestChip {
    fn key(&self) -> &'static str {
        "w10.latest"
    }

    fn view<'a>(
        &'a self,
        ctx: &ExtCtx<'a>,
        target: &RoomListTarget,
    ) -> Option<Element<'a, ExtMessage>> {
        let extras = ctx.get::<extras::State>()?;
        if !extras.shows_latest_chip() {
            return None;
        }
        let query = &target.query;
        let selected = query.filter == RoomListFilter::All
            && query.sort == RoomSort::Activity
            && query.text.trim().is_empty();
        Some(room_list::chip(
            &t!("w10-section-latest"),
            selected,
            ExtMessage::new(crate::app::Message::RoomList(
                room_list::Message::ShowLatest,
            )),
        ))
    }
}

/// The Online, Away, Busy, Offline and Automatic choices of the user menu, with the current one
/// marked. A failed change adds a line saying so.
struct StatusMenu;

impl Extension<UserMenuTarget> for StatusMenu {
    fn key(&self) -> &'static str {
        "w10.status"
    }

    fn menu_items(&self, ctx: &ExtCtx<'_>, _target: &UserMenuTarget) -> Vec<MenuItem> {
        let Some(extras) = ctx.get::<extras::State>() else {
            return Vec::new();
        };
        if !extras.is_enabled(FeatureId::StatusControl) {
            return Vec::new();
        }
        let current = extras.status_mode();
        let mut items: Vec<MenuItem> = MENU_MODES
            .into_iter()
            .map(|mode| {
                let name = status::label(mode);
                let label = if mode == current {
                    format!("✓ {name}")
                } else {
                    name
                };
                Item::Action {
                    label,
                    icon: None,
                    on_select: Some(ext(Message::SetStatusMode(mode))),
                    destructive: false,
                }
            })
            .collect();
        if extras.status_failed() {
            items.push(Item::Header(t!("w10-status-failed")));
        }
        items
    }
}

/// The quick switch of the Ghost mode feature in the user menu: one entry, labelled with the state
/// it switches to. Hidden until the features are read, since the switch is then not usable.
struct GhostMenu;

impl Extension<UserMenuTarget> for GhostMenu {
    fn key(&self) -> &'static str {
        "w10.ghost"
    }

    fn menu_items(&self, ctx: &ExtCtx<'_>, _target: &UserMenuTarget) -> Vec<MenuItem> {
        let Some(extras) = ctx.get::<extras::State>() else {
            return Vec::new();
        };
        if !extras.features_loaded() {
            return Vec::new();
        }
        let on = extras.ghost_mode_on();
        let label = if on {
            t!("w10-ghost-menu-on")
        } else {
            t!("w10-ghost-menu-off")
        };
        vec![Item::Action {
            label,
            icon: None,
            on_select: Some(ext(Message::Toggle(FeatureId::GhostMode, !on))),
            destructive: false,
        }]
    }
}

/// The quick switch of the Streamer mode feature in the user menu, next to the Ghost mode one: one
/// entry, labelled with the state it switches to. Hidden until the features are read.
struct StreamerMenu;

impl Extension<UserMenuTarget> for StreamerMenu {
    fn key(&self) -> &'static str {
        "w10.streamer"
    }

    fn menu_items(&self, ctx: &ExtCtx<'_>, _target: &UserMenuTarget) -> Vec<MenuItem> {
        let Some(extras) = ctx.get::<extras::State>() else {
            return Vec::new();
        };
        if !extras.features_loaded() {
            return Vec::new();
        }
        let on = extras.streamer_mode_on();
        let label = if on {
            t!("w10-streamer-menu-on")
        } else {
            t!("w10-streamer-menu-off")
        };
        vec![Item::Action {
            label,
            icon: None,
            on_select: Some(ext(Message::Toggle(FeatureId::StreamerMode, !on))),
            destructive: false,
        }]
    }
}

/// The presence dot on the own avatar in the user menu, with the StatusControl feature on. No dot
/// for Automatic: the presence then follows the activity.
struct StatusDot;

impl Extension<UserMenuTarget> for StatusDot {
    fn key(&self) -> &'static str {
        "w10.status-dot"
    }

    fn view<'a>(
        &'a self,
        ctx: &ExtCtx<'a>,
        _target: &UserMenuTarget,
    ) -> Option<Element<'a, ExtMessage>> {
        let extras = ctx.get::<extras::State>()?;
        if !extras.is_enabled(FeatureId::StatusControl) {
            return None;
        }
        let mode = extras.status_mode();
        let tokens = theme::active();
        let fill = dot_colour(mode, &tokens)?;
        let ring = tokens.colors.bg_canvas_default;
        let radius = tokens.radius.full;
        let diameter = avatar::presence_diameter(OWN_AVATAR_SIZE);
        let dot: Element<'a, Message> = container(space())
            .width(diameter)
            .height(diameter)
            .style(move |_| container::Style {
                background: Some(Background::Color(fill)),
                border: Border {
                    color: ring,
                    width: DOT_RING_WIDTH,
                    radius: radius.into(),
                },
                ..container::Style::default()
            })
            .into();
        Some(accessible::labelled(dot, &status::label(mode)).map(ext))
    }
}

/// The colour of the presence dot of `mode`, as the avatar's presence colours. None for Automatic.
fn dot_colour(mode: StatusMode, tokens: &Tokens) -> Option<Color> {
    let colors = &tokens.colors;
    match mode {
        StatusMode::Automatic => None,
        StatusMode::Online => Some(colors.bg_success_rest),
        StatusMode::Away => Some(colors.text_warning_primary),
        StatusMode::Busy => Some(colors.text_critical_primary),
        StatusMode::Offline => Some(colors.icon_tertiary),
    }
}

#[cfg(test)]
mod tests;
