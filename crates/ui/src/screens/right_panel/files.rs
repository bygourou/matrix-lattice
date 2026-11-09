//! Files: the page listing the files of the open room, from the server, one page at a time. Each
//! row names the file, its sender and its size, and a button saves it. The next page comes from
//! the "Load more" button at the end of the list.

use iced::alignment::Vertical;
use iced::widget::{column, container, row, scrollable, text};
use iced::{Element, Length};
use lattice_core::api::EventId;
use lattice_core::api::media::MediaRef;
use lattice_core::api::rooms::Member;
use lattice_core::api::timeline::{MessageKind, RoomFile};

use super::{ICON_SIZE, Message, Paged, back_button, display_name, paged_footer};
use crate::t;
use crate::theme::{self, fonts};
use crate::widgets::icon::{self, Icon};
use crate::widgets::media::file_tile::size_label;
use crate::widgets::separator;
use crate::widgets::tooltip::{self, Position};

/// Renders the files page: the rows so far, the state of the page in flight, and the footer.
pub fn view<'a>(files: &'a Paged<RoomFile>, members: &'a [Member]) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;

    let title = text(t!("w11-panel-files"))
        .size(tokens.font.size_heading_sm)
        .font(fonts::weight(tokens.font.weight_semibold))
        .color(colors.text_primary);
    let mut page = column![back_button(), title]
        .spacing(tokens.space.x3)
        .width(Length::Fill)
        .height(Length::Fill);

    let rows = files.rows();
    if rows.is_empty() {
        if files.loading() {
            page = page.push(
                text(t!("w11-panel-files-loading"))
                    .size(tokens.font.size_body_sm)
                    .color(colors.text_secondary),
            );
        } else if files.loaded() && !files.failed() && !files.has_next() {
            page = page.push(
                column![
                    text(t!("w11-panel-files-empty"))
                        .size(tokens.font.size_body_md)
                        .color(colors.text_primary),
                    text(t!("w11-panel-files-empty-hint"))
                        .size(tokens.font.size_body_sm)
                        .color(colors.text_secondary),
                ]
                .spacing(tokens.space.x1),
            );
        }
    } else {
        let mut list = column![].spacing(tokens.space.x2).width(Length::Fill);
        for (index, file) in rows.iter().enumerate() {
            list = list.push(row_view(file, members));
            if index + 1 < rows.len() {
                list = list.push(separator::horizontal());
            }
        }
        page = page.push(scrollable(list).height(Length::Fill));
    }

    if let Some(footer) = paged_footer(
        files,
        t!("w11-panel-files-failed"),
        Message::OpenFiles,
        Message::LoadMoreFiles,
    ) {
        page = page.push(footer);
    }

    container(page)
        .padding(tokens.space.x4)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// The source to download and the name to save the file of `event` under, when the list has a
/// file for it with a source.
pub fn save_target(rows: &[RoomFile], event: &EventId) -> Option<(MediaRef, String)> {
    let file = rows.iter().find(|file| &file.event == event)?;
    let source = source_of(&file.kind)?.clone();
    Some((source, name_of(file)))
}

/// The source of the file of a message, when it has one.
fn source_of(kind: &MessageKind) -> Option<&MediaRef> {
    match kind {
        MessageKind::Image(info) => Some(&info.source),
        MessageKind::File(info) | MessageKind::Audio(info) => Some(&info.source),
        MessageKind::Video(info) => Some(&info.file.source),
        _ => None,
    }
}

/// The size of the file of a message, in bytes, when the event says it. Images have none.
fn size_of(kind: &MessageKind) -> Option<u64> {
    match kind {
        MessageKind::File(info) | MessageKind::Audio(info) => info.size,
        MessageKind::Video(info) => info.file.size,
        _ => None,
    }
}

/// The name of the file: the file name of the event when it has one, else the body.
fn name_of(file: &RoomFile) -> String {
    let filename = match &file.kind {
        MessageKind::File(info) | MessageKind::Audio(info) => info.filename.as_deref(),
        MessageKind::Video(info) => info.file.filename.as_deref(),
        _ => None,
    };
    filename
        .filter(|name| !name.is_empty())
        .map_or_else(|| file.body.clone(), str::to_owned)
}

/// One file: its name, the sender, and the size when known. The save button is shown when the
/// file has a source.
fn row_view<'a>(file: &'a RoomFile, members: &'a [Member]) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;

    let glyph = match file.kind {
        MessageKind::Image(_) => Icon::Image,
        _ => Icon::Document,
    };
    let sender = members
        .iter()
        .find(|member| member.id == file.sender)
        .map_or(file.sender.as_str(), display_name);

    let mut details = column![
        text(name_of(file))
            .size(tokens.font.size_body_md)
            .color(colors.text_primary),
        text(sender)
            .size(tokens.font.size_body_sm)
            .color(colors.text_secondary),
    ]
    .width(Length::Fill);
    let size = match size_of(&file.kind) {
        Some(bytes) => size_label(bytes),
        None => t!("w5-media-file-unknown-size"),
    };
    details = details.push(
        text(size)
            .size(tokens.font.size_body_xs)
            .color(colors.text_secondary),
    );

    let mut content = row![
        icon::icon::<Message>(glyph, ICON_SIZE, colors.icon_secondary),
        details
    ]
    .spacing(tokens.space.x2)
    .align_y(Vertical::Center)
    .width(Length::Fill);
    if source_of(&file.kind).is_some() {
        let save = tooltip::tooltip(
            icon::icon_button(
                Icon::Download,
                ICON_SIZE,
                Some(Message::SaveFile(file.event.clone())),
            ),
            &t!("w11-panel-files-save"),
            Position::Left,
        );
        content = content.push(save);
    }
    content.into()
}
