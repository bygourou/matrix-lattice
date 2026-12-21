//! Context menu of a room row (6.3a2): the entries that act on the room. Each entry sends
//! [`Message::MenuAction`] with the room and what to do; the screen queues the command (or,
//! for Leave, asks for confirmation first).
//!
//! The entries are data (a [`Menu`]). Only joined rooms have entries: an invite, a knock, a
//! room left or a ban gets no menu, so its row gets none either.

use lattice_core::api::rooms::{Membership, NotifyMode, RoomSummary};

use super::Message;
use crate::app;
use crate::extensions::MenuItem;
use crate::t;
use crate::widgets::icon::Icon;
use crate::widgets::menu::{Item, Menu};

/// What an entry of a room's context menu does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Marks the room read (`false`) or flags it unread (`true`).
    SetUnread(bool),
    /// Adds (`true`) or removes the favourite tag.
    SetFavourite(bool),
    /// Adds (`true`) or removes the low-priority tag.
    SetLowPriority(bool),
    /// Sets our notification mode for the room (the Notifications group of the menu).
    SetNotifications(NotifyMode),
    /// Opens the "Add to space" dialog: the room joins a space we can edit.
    AddToSpace,
    /// Opens the "Move to space" dialog: the room joins a space, and leaves the list's space.
    MoveToSpace,
    /// Copies the room's matrix.to link to the clipboard (F54).
    CopyLink,
    /// Opens the room settings dialog.
    Settings,
    /// Opens the report dialog of the room (it can also leave the room).
    Report,
    /// Opens the developer tools dialog of the room. Offered in developer mode only.
    DevTools,
    /// Leaves the room, after a confirmation.
    Leave,
}

/// Whether `room` has a context menu at all. Cheap: the rows call it on every view, and only
/// the open row builds its [`items`].
pub(super) fn offers_menu(room: &RoomSummary) -> bool {
    room.membership == Membership::Joined
}

/// The Notifications group of `room`'s menu: a heading, then the four modes of the room settings
/// tab, the one in effect checked (`notify`, `None` while the core has not answered).
fn notification_group(room: &RoomSummary, notify: Option<NotifyMode>) -> Vec<Item<Message>> {
    let modes = [
        (NotifyMode::Default, t!("w6-room-notif-default")),
        (NotifyMode::AllMessages, t!("w6-room-notif-all")),
        (NotifyMode::MentionsOnly, t!("w6-room-notif-mentions")),
        (NotifyMode::Mute, t!("w6-room-notif-off")),
    ];
    let mut group = vec![Item::Header(t!("w6-room-list-menu-notifications"))];
    group.extend(modes.into_iter().map(|(mode, label)| Item::Action {
        label,
        icon: (notify == Some(mode)).then_some(Icon::Check),
        on_select: Some(Message::MenuAction(
            room.id.clone(),
            Action::SetNotifications(mode),
        )),
        destructive: false,
    }));
    group.push(Item::Separator);
    group
}

/// The menu of `room`, `None` when the room has no entries (see [`offers_menu`]). The developer
/// tools entry is listed when `developer_mode` is on (the Developer mode switch). `notify` is the
/// room's notification mode once the core answered (see [`notification_group`]).
#[cfg(test)]
pub(super) fn items(
    room: &RoomSummary,
    developer_mode: bool,
    notify: Option<NotifyMode>,
) -> Option<Menu<Message>> {
    items_with_threads(room, false, developer_mode, notify)
}

/// The menu of `room`, with `threads_unread` when the room has unread threads: its row
/// shows the unread dot then, so the menu must offer "Mark as read" as well.
pub(super) fn items_with_threads(
    room: &RoomSummary,
    threads_unread: bool,
    developer_mode: bool,
    notify: Option<NotifyMode>,
) -> Option<Menu<Message>> {
    if !offers_menu(room) {
        return None;
    }
    let unread =
        room.unread_count > 0 || room.highlight_count > 0 || room.marked_unread || threads_unread;
    let (read_label, read_action) = if unread {
        (t!("w6-room-list-menu-mark-read"), Action::SetUnread(false))
    } else {
        (t!("w6-room-list-menu-mark-unread"), Action::SetUnread(true))
    };
    let (favourite_label, favourite_action) = if room.is_favourite {
        (
            t!("w6-room-list-menu-remove-favourite"),
            Action::SetFavourite(false),
        )
    } else {
        (
            t!("w6-room-list-menu-favourite"),
            Action::SetFavourite(true),
        )
    };
    let (low_label, low_action) = if room.is_low_priority {
        (
            t!("w6-room-list-menu-remove-low-priority"),
            Action::SetLowPriority(false),
        )
    } else {
        (
            t!("w6-room-list-menu-low-priority"),
            Action::SetLowPriority(true),
        )
    };

    let entry = |label: String, action: Action, destructive: bool| Item::Action {
        label,
        icon: None,
        on_select: Some(Message::MenuAction(room.id.clone(), action)),
        destructive,
    };
    let mut items = vec![
        entry(read_label, read_action, false),
        entry(favourite_label, favourite_action, false),
        entry(low_label, low_action, false),
        entry(t!("w16-space-menu-add"), Action::AddToSpace, false),
        entry(t!("w16-space-menu-move"), Action::MoveToSpace, false),
        entry(t!("w11-room-list-menu-copy-link"), Action::CopyLink, false),
        entry(t!("w11-room-list-menu-settings"), Action::Settings, false),
        entry(t!("w11-room-list-menu-report"), Action::Report, true),
    ];
    // The Notifications group follows the tag entries, before the space entries.
    items.splice(3..3, notification_group(room, notify));
    if developer_mode {
        items.push(entry(t!("w11-devtools-title"), Action::DevTools, false));
    }
    items.push(Item::Separator);
    items.push(entry(t!("w6-room-list-menu-leave"), Action::Leave, true));
    Some(Menu::new(items))
}

/// The entries of `menu` as entries of the app: each message is wrapped as
/// [`app::Message::RoomList`], so they can sit next to the extension entries.
pub(super) fn to_app(menu: Menu<Message>) -> Vec<MenuItem> {
    menu.items()
        .iter()
        .cloned()
        .map(|item| match item {
            Item::Action {
                label,
                icon,
                on_select,
                destructive,
            } => Item::Action {
                label,
                icon,
                on_select: on_select.map(app::Message::RoomList),
                destructive,
            },
            // The room list never builds account rows; if one arrives it keeps its shape and
            // only its message is wrapped like the others.
            Item::Account {
                avatar,
                label,
                sub,
                dot,
                checked,
                enabled,
                hint,
                on_select,
            } => Item::Account {
                avatar,
                label,
                sub,
                dot,
                checked,
                enabled,
                hint,
                on_select: on_select.map(app::Message::RoomList),
            },
            Item::Separator => Item::Separator,
            Item::Header(label) => Item::Header(label),
            Item::UserId(label) => Item::UserId(label),
        })
        .collect()
}
