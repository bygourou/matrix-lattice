//! The folders above the filter chips (the Room folders & labels mod): one chip per folder with
//! its unread badge. The options menu of the header edits the folder shown, the compose menu
//! creates one: buttons in the row would take a line of a narrow list. The folders and their counts are the mod's (`extras::mods::room_folders`); the folder shown is part of the
//! query of the screen, so it filters in the core like the chips below.

use core_api::RoomId;
use core_api::extras::{Folder, FolderCount, FolderId};
use core_api::rooms::{RoomListFilter, RoomListQuery};
use iced::alignment::Horizontal;
use iced::widget::{Space, column, container, row};
use iced::{Alignment, Element, Length, Padding};

use super::header::{chip, pill};
use super::row::count;
use super::{MenuItem, Message};
use crate::screens::extras::mods::room_folders::{self, Message as ModMessage};
use crate::screens::extras::{self, streamer};
use crate::t;
use crate::theme;
use crate::theme::fonts::{self, text};
use crate::widgets::accessible;
use crate::widgets::badge::{self, Kind};
use crate::widgets::button;
use crate::widgets::ellipsis::ellipsis;
use crate::widgets::icon::{Icon, IconButtonSize, round_icon_button_labelled};
use crate::widgets::menu::Item;
use crate::widgets::tooltip::{self, Position};

/// How many folders the row shows while collapsed (the one shown is always among them).
const COLLAPSED: usize = 3;
/// The widest name on a chip, in logical pixels.
const NAME_WIDTH: f32 = 140.0;
/// The names longer than this may be cut on their chip: a tooltip gives them in full.
const SHORT_NAME: usize = 16;

/// The message that hands `message` to the mod, through the app.
fn to_mod(message: ModMessage) -> Message {
    Message::ToExtras(extras::Message::from(message))
}

/// The folders whose chips are drawn: all of them expanded, else the first [`COLLAPSED`], the last
/// of which gives its place to the folder shown when that one is further down.
fn shown(folders: &[Folder], open: Option<FolderId>, expanded: bool) -> Vec<&Folder> {
    if expanded || folders.len() <= COLLAPSED {
        return folders.iter().collect();
    }
    let (first, rest) = folders.split_at(COLLAPSED);
    let mut shown: Vec<&Folder> = first.iter().collect();
    if let Some(open) = rest.iter().find(|folder| Some(folder.id) == open) {
        shown.pop();
        shown.push(open);
    }
    shown
}

/// The folder after (`forward`) or before the one shown. Past the ends comes no folder at all.
pub(super) fn neighbour(
    folders: &[Folder],
    open: Option<FolderId>,
    forward: bool,
) -> Option<FolderId> {
    let at = open.and_then(|open| folders.iter().position(|folder| folder.id == open));
    let next = match (at, forward) {
        (None, true) => 0,
        (None, false) => folders.len().checked_sub(1)?,
        (Some(at), true) => at + 1,
        (Some(at), false) => at.checked_sub(1)?,
    };
    folders.get(next).map(|folder| folder.id)
}

/// The entry of the options menu that edits the folder shown.
pub(super) fn edit_entry(open: Option<FolderId>) -> Option<MenuItem> {
    let open = open?;
    Some(entry(
        t!("mod-room-folders-edit-shown"),
        ModMessage::Edit(Some(open)),
    ))
}

/// The entry of a room's menu: the folders and the labels of the room.
pub(super) fn room_entry(room: RoomId) -> MenuItem {
    entry(t!("mod-room-folders-entry"), ModMessage::OpenRoom(room))
}

/// The entry of the compose menu that creates a folder.
pub(super) fn new_entry(mod_state: &room_folders::State) -> Option<MenuItem> {
    mod_state
        .can_add()
        .then(|| entry(t!("mod-room-folders-new"), ModMessage::Edit(None)))
}

fn entry(label: String, message: ModMessage) -> MenuItem {
    Item::Action {
        label,
        icon: None,
        on_select: Some(to_mod(message)),
        destructive: false,
    }
}

/// The row of the folders. Without any, a chip to create the first one.
pub(super) fn view<'a>(
    mod_state: &room_folders::State,
    open: Option<FolderId>,
    expanded: bool,
) -> Element<'a, Message> {
    let tokens = theme::active();
    let folders = mod_state.folders();
    let new = to_mod(ModMessage::Edit(None));
    let mut items: Vec<Element<'a, Message>> = Vec::new();
    if folders.is_empty() {
        items.push(chip(&t!("mod-room-folders-new"), false, new));
    } else {
        let drawn = shown(folders, open, expanded);
        let hides_unread = folders.iter().any(|folder| {
            let count = mod_state.count(folder.id);
            count.is_some_and(is_unread) && drawn.iter().all(|other| other.id != folder.id)
        });
        items.extend(
            drawn
                .into_iter()
                .map(|folder| folder_chip(folder, mod_state.count(folder.id), open)),
        );
        if folders.len() > COLLAPSED {
            let (icon, label) = if expanded {
                (Icon::ChevronUp, t!("mod-room-folders-show-less"))
            } else {
                (Icon::ChevronDown, t!("mod-room-folders-show-all"))
            };
            items.push(round_icon_button_labelled(
                icon,
                IconButtonSize::Small,
                Some(Message::FoldersExpanded(!expanded)),
                &label,
                Position::Bottom,
            ));
            if hides_unread {
                items.push(badge::unread_dot());
            }
        }
    }
    container(
        row(items)
            .spacing(tokens.space.x2)
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .wrap()
            .vertical_spacing(tokens.space.x2),
    )
    .padding(Padding {
        top: 0.0,
        right: tokens.space.x4,
        bottom: tokens.space.x3,
        left: tokens.space.x3,
    })
    .width(Length::Fill)
    .into()
}

/// Whether the folder shows a badge.
fn is_unread(count: &FolderCount) -> bool {
    count.unread > 0 || count.highlights > 0 || count.dot
}

/// A folder: its name, then the badge its rooms would show, as on a room row. A click on the
/// folder shown leaves it.
fn folder_chip<'a>(
    folder: &Folder,
    counts: Option<&FolderCount>,
    open: Option<FolderId>,
) -> Element<'a, Message> {
    let tokens = theme::active();
    let selected = open == Some(folder.id);
    let ink = if selected {
        tokens.colors.text_on_solid_primary
    } else {
        tokens.colors.text_primary
    };
    let name = streamer::name(&folder.name.0).into_owned();
    let mut content = row![
        container(
            ellipsis(name.as_str())
                .emoji()
                .width(Length::Shrink)
                .size(tokens.font.size_body_sm)
                .font(fonts::weight(tokens.font.weight_medium))
                .color(ink)
        )
        .max_width(NAME_WIDTH)
    ]
    .spacing(tokens.space.x1_5)
    .align_y(Alignment::Center);
    let mut label = name.clone();
    if let Some(counts) = counts.filter(|counts| is_unread(counts)) {
        let named = |count: u64| {
            t!(
                "mod-room-folders-badge-named",
                name = name.as_str(),
                count = count
            )
        };
        if counts.highlights > 0 {
            label = named(counts.unread.max(counts.highlights));
            content = content.push(badge::badge(count(counts.highlights), Kind::Mention));
        } else if counts.unread > 0 {
            label = named(counts.unread);
            content = content.push(badge::badge(count(counts.unread), Kind::Highlight));
        } else {
            label = t!("mod-room-folders-dot-named", name = name.as_str());
            content = content.push(badge::unread_dot());
        }
    }
    let press = Message::Folder((!selected).then_some(folder.id));
    let chip = accessible::labelled(pill(content, selected, press), &label);
    if name.chars().count() > SHORT_NAME {
        tooltip::tooltip(chip, &name, Position::Bottom)
    } else {
        chip
    }
}

/// What an empty list says while `folder` is shown. `None` when rooms are expected: they are on
/// their way.
pub(super) fn empty<'a>(
    mod_state: &room_folders::State,
    folder: &Folder,
    query: &RoomListQuery,
) -> Option<Element<'a, Message>> {
    let tokens = theme::active();
    let counts = mod_state.count(folder.id)?;
    let (title, help) = if counts.rooms == 0 {
        (
            t!("mod-room-folders-empty"),
            Some(t!("mod-room-folders-empty-help")),
        )
    } else if query.filter != RoomListFilter::All || !query.text.trim().is_empty() {
        (t!("mod-room-folders-filtered"), None)
    } else if folder.fill.unread_only && !is_unread(counts) {
        (t!("mod-room-folders-all-read"), None)
    } else {
        return None;
    };
    let mut lines = column![
        text(title)
            .size(tokens.font.size_body_md)
            .font(fonts::weight(tokens.font.weight_semibold))
            .color(tokens.colors.text_primary)
            .align_x(Horizontal::Center),
    ]
    .spacing(tokens.space.x2)
    .align_x(Horizontal::Center)
    .width(Length::Fill);
    if let Some(help) = help {
        lines = lines
            .push(
                text(help)
                    .size(tokens.font.size_body_sm)
                    .color(tokens.colors.text_secondary)
                    .align_x(Horizontal::Center),
            )
            .push(Space::new().height(tokens.space.x1))
            .push(button::secondary(
                &t!("mod-room-folders-add-rooms"),
                Some(to_mod(ModMessage::Edit(Some(folder.id)))),
            ));
    }
    Some(
        container(lines)
            .padding(tokens.space.x4)
            .width(Length::Fill)
            .into(),
    )
}

#[cfg(test)]
mod tests;
