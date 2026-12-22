//! Decorations of a message tile (6.4c2): reply preview above the body, edited marker and
//! shield next to it, reactions row, send status and read receipt avatars under it.
//!
//! The message tile calls `above`, `inline` and `below`; each returns `None` when the event
//! has nothing to show. Clicks produce a [`Message`], which the tiles turn into a core command
//! with [`command`].

use std::collections::HashMap;

use crate::theme::fonts::text;
use iced::alignment::Vertical;
use iced::widget::button::Status as ButtonStatus;
use iced::widget::image::Handle;
use iced::widget::text::{Shaping, Wrapping};
use iced::widget::{column, container, image, progress_bar, row, space};
use iced::{Alignment, Border, Color, Element, Length, Padding};
use lattice_core::api::crypto::{EventShield, ShieldReason};
use lattice_core::api::timeline::{
    EventItem, EventKey, MessageContent, MessageKind, ReactionGroup, ReplyMediaKind, ReplyPreview,
    SendState, ThreadSummary, TimelineCmd, TimelineContent,
};
use lattice_core::api::{Command, EventId, MxcUri, RequestId, RoomId, UserId};

use super::Message as TileMessage;
use super::media::Custom;
use crate::app;
use crate::screens::extras::streamer;
use crate::screens::room;
use crate::t;
use crate::theme::Tokens;
use crate::widgets::accessible;
use crate::widgets::avatar::{self, Avatar};
use crate::widgets::button;
use crate::widgets::ellipsis::ellipsis;
use crate::widgets::icon::{self, Icon};
use crate::widgets::rich_text::emoji;
use crate::widgets::tooltip::{self, Position};

/// Longest reply excerpt, in characters, before the ellipsis.
const EXCERPT_CHARS: usize = 80;
/// Read receipt avatars shown before the "+N".
const RECEIPT_AVATARS: usize = 3;

/// The number of readers a read receipt tooltip names before "and N others".
const RECEIPT_NAMES: usize = 5;
/// Senders listed in a reaction tooltip before "and N others".
const REACTION_SENDERS: usize = 5;
/// Size of the small status icons (shield) in px.
const ICON_SIZE: f32 = 16.0;
/// Size of the × that cancels an upload, in px.
const UPLOAD_CANCEL_SIZE: f32 = 14.0;
/// Width of the bar on the left of a reply quote in px.
const QUOTE_BAR: f32 = 2.0;
/// Height of a reaction pill in px (Element's reaction pill).
const REACTION_HEIGHT: f32 = 24.0;
/// Height of the emoji, or of the custom emoji image, in a reaction pill in px.
const REACTION_LINE: f32 = 16.0;
/// Corner radius of a reaction pill in px.
const REACTION_RADIUS: f32 = 10.0;

/// What a click on a decoration asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    /// Adds or removes the user's reaction `key` on the event.
    ToggleReaction(EventKey, String),
    /// Retries a failed local echo.
    RetrySend(EventKey),
    /// Cancels a failed local echo.
    CancelSend(EventKey),
    /// Opens the replied-to event (the reply preview was clicked). The room view takes it: it
    /// jumps to the event, focusing the timeline on it when the event is not loaded.
    JumpTo(EventId),
    /// Opens the thread of this root event (the thread summary link was clicked). The room
    /// view takes it as an intent: it is not a core command.
    OpenThread(EventId),
    /// Opens the edit history of this edited event (its "(edited)" marker was clicked). The
    /// room view takes it as an intent: it is not a core command.
    EditHistory(EventId),
}

/// The core command for `message` in `room`. `None` for the messages the room view handles
/// itself.
pub fn command(message: Message, room: &RoomId) -> Option<Command> {
    let request = RequestId::next();
    let room = room.clone();
    let timeline = match message {
        Message::ToggleReaction(key, reaction) => TimelineCmd::ToggleReaction {
            request,
            room,
            key,
            reaction,
        },
        Message::RetrySend(key) => TimelineCmd::RetrySend { request, room, key },
        Message::CancelSend(key) => TimelineCmd::CancelSend { request, room, key },
        Message::JumpTo(_) | Message::OpenThread(_) | Message::EditHistory(_) => return None,
    };
    Some(Command::Timeline(timeline))
}

/// Wraps a decoration message as an app message, the way the room view forwards it.
fn wrap(message: Message) -> app::Message {
    app::Message::Room(room::Message::Tile(TileMessage::Decoration(message)))
}

/// The reply preview, drawn above the body. A button: a click opens the replied-to event.
pub fn above<'a>(event: &EventItem, tokens: &Tokens) -> Option<Element<'a, app::Message>> {
    let reply = event.in_reply_to.as_ref()?;
    let content: Element<'a, app::Message> = match &reply.preview {
        Some(preview) => quote(preview, tokens),
        None => text(t!("w6-deco-reply-unloaded"))
            .size(tokens.font.size_body_xs)
            .color(tokens.colors.text_secondary)
            .into(),
    };
    let jump = button::content(content, Some(wrap(Message::JumpTo(reply.event.clone()))));
    Some(jump.into())
}

/// The quote of a loaded reply: a bar on the left, the sender and a one-line excerpt.
fn quote<'a>(preview: &ReplyPreview, tokens: &Tokens) -> Element<'a, app::Message> {
    let name = preview
        .sender_name
        .clone()
        .unwrap_or_else(|| preview.sender.as_str().to_owned());
    let lines = column![
        emoji::text(&streamer::name(&name))
            .size(tokens.font.size_body_xs)
            .color(tokens.colors.text_primary),
        emoji::text(&reply_excerpt(&streamer::preview(&preview.body)))
            .size(tokens.font.size_body_sm)
            .color(tokens.colors.text_secondary),
    ];
    let bar_colour = tokens.colors.border_interactive_primary;
    let bar =
        container(space().width(QUOTE_BAR).height(Length::Fill)).style(move |_| container::Style {
            background: Some(bar_colour.into()),
            ..container::Style::default()
        });
    let surface = tokens.colors.bg_subtle_secondary;
    let radius = tokens.radius.sm;
    let space_x2 = tokens.space.x2;
    container(row![bar, container(lines).padding([0.0, space_x2])].height(Length::Shrink))
        .style(move |_| container::Style {
            background: Some(surface.into()),
            border: Border {
                radius: radius.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into()
}

/// The edited marker and the shield, drawn on the line of the body. A click on a remote event's
/// marker opens its edit history; the marker keeps the look of plain text.
pub fn inline<'a>(event: &EventItem, tokens: &Tokens) -> Option<Element<'a, app::Message>> {
    let mut parts: Vec<Element<'a, app::Message>> = Vec::new();
    if event.edited {
        let marker = text(t!("w6-deco-edited"))
            .size(tokens.font.size_body_xs)
            .color(tokens.colors.text_secondary);
        parts.push(match &event.key {
            EventKey::Remote(id) => {
                button::content(marker, Some(wrap(Message::EditHistory(id.clone())))).into()
            }
            EventKey::Local(_) => marker.into(),
        });
    }
    if let Some((colour, reason)) = shield_look(event.shield, tokens) {
        parts.push(tooltip::tooltip(
            icon::icon(Icon::Shield, ICON_SIZE, colour),
            &shield_text(reason),
            Position::Top,
        ));
    }
    if parts.is_empty() {
        return None;
    }
    Some(
        row(parts)
            .spacing(tokens.space.x1)
            .align_y(Alignment::Center)
            .into(),
    )
}

/// The colour and the reason of the shield to draw, or `None` for no shield. A red shield is
/// untrusted, a grey one informational; both are drawn, the red one in the critical colour.
fn shield_look(shield: Option<EventShield>, tokens: &Tokens) -> Option<(Color, ShieldReason)> {
    match shield? {
        EventShield::Red(reason) => Some((tokens.colors.icon_critical_primary, reason)),
        EventShield::Grey(reason) => Some((tokens.colors.icon_secondary, reason)),
        EventShield::None => None,
    }
}

/// The tooltip text of a shield reason.
fn shield_text(reason: ShieldReason) -> String {
    match reason {
        ShieldReason::AuthenticityNotGuaranteed => t!("w6-deco-shield-authenticity"),
        ShieldReason::UnknownDevice => t!("w6-deco-shield-unknown-device"),
        ShieldReason::UnsignedDevice => t!("w6-deco-shield-unsigned-device"),
        ShieldReason::UnverifiedIdentity => t!("w6-deco-shield-unverified-identity"),
        ShieldReason::VerificationViolation => t!("w6-deco-shield-verification-violation"),
        ShieldReason::MismatchedSender => t!("w6-deco-shield-mismatched-sender"),
        ShieldReason::SentInClear => t!("w6-deco-shield-sent-in-clear"),
    }
}

/// The reactions row, the send status, the thread link and the read receipt avatars, drawn
/// under the body. `upload` is the percent of the attachment being uploaded, if any. `waiting` is
/// whether the event waits for an earlier message of the room that failed (see [`send_status`]).
/// `thread_link` is whether the thread summary link is drawn (not in the thread view).
/// `show_receipts` is whether the read receipt avatars are drawn (the account setting).
/// `emoji` is the image and the `:shortcode:` of a custom emoji, for the reaction keys that are
/// `mxc://` URIs.
#[allow(clippy::too_many_arguments)]
pub fn below<'a>(
    event: &EventItem,
    upload: Option<u32>,
    waiting: bool,
    thread_link: bool,
    show_receipts: bool,
    emoji: &dyn Fn(&str) -> Custom,
    avatars: &HashMap<String, MxcUri>,
    tokens: &Tokens,
) -> Option<Element<'a, app::Message>> {
    let mut lines: Vec<Element<'a, app::Message>> = Vec::new();
    if !event.reactions.is_empty() {
        lines.push(reactions(&event.key, &event.reactions, emoji, tokens));
    }
    if let Some(line) = visible_send_state(event)
        .and_then(|state| send_status(event, state, upload, waiting, tokens))
    {
        lines.push(line);
    }
    if let Some((root, summary)) = thread_summary_of(event, thread_link) {
        lines.push(thread_card(root, summary, avatars, tokens));
    }
    if show_receipts && !event.read_by.is_empty() {
        lines.push(receipts(&event.read_by, avatars, tokens));
    }
    if lines.is_empty() {
        return None;
    }
    Some(column(lines).spacing(tokens.space.x1).into())
}

/// The reactions row: one pill per group.
fn reactions<'a>(
    key: &EventKey,
    groups: &[ReactionGroup],
    emoji: &dyn Fn(&str) -> Custom,
    tokens: &Tokens,
) -> Element<'a, app::Message> {
    let pills: Vec<Element<'a, app::Message>> = groups
        .iter()
        .map(|group| reaction_pill(key, group, emoji, tokens))
        .collect();
    row(pills).spacing(tokens.space.x1).into()
}

/// One reaction: `key count`, highlighted when the user reacted with it. A custom emoji key is
/// drawn as its image while it is loaded, else as its `:shortcode:` when a pack names it, else as
/// a neutral placeholder: its key is never shown.
fn reaction_pill<'a>(
    key: &EventKey,
    group: &ReactionGroup,
    emoji: &dyn Fn(&str) -> Custom,
    tokens: &Tokens,
) -> Element<'a, app::Message> {
    let toggle = wrap(Message::ToggleReaction(key.clone(), group.key.clone()));
    let ink = tokens.colors.text_primary;
    let picture: Element<'a, app::Message> = if group.key.starts_with("mxc://") {
        match reaction_image(&group.key, emoji) {
            Some(handle) => image(handle).height(Length::Fixed(REACTION_LINE)).into(),
            None => match reaction_name(&group.key, emoji) {
                Some(name) => text(name)
                    .size(tokens.font.size_body_sm)
                    .color(ink)
                    .wrapping(Wrapping::None)
                    .into(),
                None => emoji_placeholder(tokens),
            },
        }
    } else {
        // The emoji in the emoji font (colour glyphs).
        text(group.key.clone())
            .font(crate::theme::fonts::EMOJI)
            .shaping(Shaping::Advanced)
            .size(tokens.font.size_body_sm)
            .color(ink)
            .into()
    };
    let content = row![
        picture,
        text(group.senders.len().to_string())
            .size(tokens.font.size_body_sm)
            .color(ink)
            .wrapping(Wrapping::None),
    ]
    .spacing(tokens.space.x1)
    .align_y(Alignment::Center);
    let pill = reaction_button(content, group.reacted_by_me, toggle, tokens);
    tooltip::tooltip(pill, &reactions_tooltip(&group.senders), Position::Top)
}

/// The image of a reaction whose key is a custom emoji (`mxc://`), once it is loaded. `None` for
/// a text key, and while the emoji loads or when it failed.
pub fn reaction_image(key: &str, emoji: &dyn Fn(&str) -> Custom) -> Option<Handle> {
    if key.starts_with("mxc://") {
        emoji(key).image
    } else {
        None
    }
}

/// The `:shortcode:` drawn for a custom emoji key that is not loaded, when a pack of the room
/// names it. `None` for a text key.
pub fn reaction_name(key: &str, emoji: &dyn Fn(&str) -> Custom) -> Option<String> {
    if key.starts_with("mxc://") {
        emoji(key).name
    } else {
        None
    }
}

/// The neutral stand-in of a custom emoji that is not loaded: a rounded square the size of the
/// image, on a subtle background, named "Custom emoji" for accessibility.
fn emoji_placeholder<'a>(tokens: &Tokens) -> Element<'a, app::Message> {
    let side = REACTION_LINE;
    let background = tokens.colors.bg_subtle_primary;
    let radius = tokens.radius.md;
    let square = container(space().width(side).height(side)).style(move |_| container::Style {
        background: Some(background.into()),
        border: Border {
            radius: radius.into(),
            ..Border::default()
        },
        ..container::Style::default()
    });
    accessible::labelled(square, &t!("w11-custom-emoji"))
}

/// The button of a reaction pill around `content`: 24 px high, 6 px sides, a 1 px outline and a
/// radius of 10. Another reaction sits on the subtle grey, the user's own on the success tint;
/// the hover strengthens the outline of the first, and keeps the tint of the second. A click
/// sends `on_press`.
fn reaction_button<'a>(
    content: impl Into<Element<'a, app::Message>>,
    reacted: bool,
    on_press: app::Message,
    tokens: &Tokens,
) -> Element<'a, app::Message> {
    let colours = &tokens.colors;
    let (rest_fill, rest_edge, hover_fill, hover_edge) = if reacted {
        (
            colours.bg_success_subtle,
            colours.border_success_primary,
            colours.bg_success_subtle,
            colours.border_success_primary,
        )
    } else {
        (
            colours.bg_subtle_secondary,
            colours.bg_subtle_primary,
            colours.bg_subtle_secondary,
            colours.border_interactive_secondary,
        )
    };
    let ink = colours.text_primary;
    let content = container(content)
        .height(Length::Fill)
        .align_y(Vertical::Center);
    iced::widget::button(content)
        .padding([1.0, tokens.space.x1_5])
        .height(Length::Fixed(REACTION_HEIGHT))
        .on_press(on_press)
        .style(move |_, status| {
            let (fill, edge) = match status {
                ButtonStatus::Hovered | ButtonStatus::Pressed => (hover_fill, hover_edge),
                ButtonStatus::Active | ButtonStatus::Disabled => (rest_fill, rest_edge),
            };
            iced::widget::button::Style {
                background: Some(fill.into()),
                text_color: ink,
                border: Border {
                    color: edge,
                    width: 1.0,
                    radius: REACTION_RADIUS.into(),
                },
                ..iced::widget::button::Style::default()
            }
        })
        .into()
}

/// The tooltip of a reaction: up to five senders, then "and N others".
pub fn reactions_tooltip(senders: &[UserId]) -> String {
    names_with_others(senders, REACTION_SENDERS)
}

/// The tooltip of a read receipt avatar: "Seen by" and the readers, as the reactions list them.
pub fn receipts_tooltip(readers: &[UserId]) -> String {
    let names = names_with_others(readers, RECEIPT_NAMES);
    t!("w11-receipts-seen-by", users = names.as_str())
}

/// Up to `limit` users by their display names, separated as the list of an element, then "and N
/// others" for the rest.
fn names_with_others(users: &[UserId], limit: usize) -> String {
    let separator = t!("w6-deco-separator");
    let shown: Vec<_> = users
        .iter()
        .take(limit)
        .map(|user| streamer::name(user.as_str()))
        .collect();
    let list = shown.join(separator.as_str());
    let more = users.len().saturating_sub(limit);
    if more == 0 {
        return list;
    }
    let others = t!("w6-deco-reactions-more", count = more);
    t!(
        "w6-deco-reactions-with-more",
        list = list.as_str(),
        others = others.as_str()
    )
}

/// The delivery state to show under an event: only for the user's own events, and only while
/// they are being sent or have failed.
fn visible_send_state(event: &EventItem) -> Option<&SendState> {
    if !event.is_own {
        return None;
    }
    match event.send_state.as_ref()? {
        SendState::Sent => None,
        state => Some(state),
    }
}

/// The actions of a failed send as `(retry, cancel)`: both always. A failure the SDK calls
/// unrecoverable (a refused or unauthorised request) blocks every later message of the room until
/// it is retried or cancelled, so Retry must stay: it is how the rest goes out, in order.
pub fn failed_actions() -> (bool, bool) {
    (true, true)
}

/// The send status line: "Sending…", the upload of an attachment with its progress and Cancel,
/// or "Failed to send" with Retry and Cancel. A message still sending while `waiting` for an
/// earlier failed one says so, instead of a "Sending…" that never ends.
fn send_status<'a>(
    event: &EventItem,
    state: &SendState,
    upload: Option<u32>,
    waiting: bool,
    tokens: &Tokens,
) -> Option<Element<'a, app::Message>> {
    match state {
        // An attachment shows its Cancel from the moment it is sent, before the first progress
        // update (the thumbnail upload, a slow start): the progress then reads 0%.
        SendState::Sending => Some(match upload.or(is_attachment(event).then_some(0)) {
            Some(progress) => uploading_row(event, progress, tokens),
            None if waiting => text(t!("rel-qa3-send-waiting"))
                .size(tokens.font.size_body_xs)
                .color(tokens.colors.text_secondary)
                .into(),
            None => text(t!("w6-deco-sending"))
                .size(tokens.font.size_body_xs)
                .color(tokens.colors.text_secondary)
                .into(),
        }),
        SendState::Failed { reason, .. } => {
            // The size of the links beside it, so the line reads as one.
            let failed = text(t!("w6-deco-failed"))
                .size(tokens.font.size_body_md)
                .color(tokens.colors.text_critical_primary);
            let failed: Element<'a, app::Message> = if reason.is_empty() {
                failed.into()
            } else {
                tooltip::tooltip(failed, reason, Position::Top)
            };
            let (retry, cancel) = failed_actions();
            let mut line: Vec<Element<'a, app::Message>> = vec![failed];
            if retry {
                line.push(
                    button::link(
                        &t!("w6-deco-retry"),
                        Some(wrap(Message::RetrySend(event.key.clone()))),
                    )
                    .into(),
                );
            }
            if cancel {
                line.push(
                    button::link(
                        &t!("w6-deco-cancel"),
                        Some(wrap(Message::CancelSend(event.key.clone()))),
                    )
                    .into(),
                );
            }
            Some(
                row(line)
                    .spacing(tokens.space.x2)
                    .align_y(Alignment::Center)
                    .into(),
            )
        }
        SendState::Sent => None,
    }
}

/// Whether the event is an attachment (a picture, a file, a sound, a voice message or a video),
/// which uploads before it is sent.
fn is_attachment(event: &EventItem) -> bool {
    matches!(
        &event.content,
        TimelineContent::Message(MessageContent {
            kind: MessageKind::Image(_)
                | MessageKind::File(_)
                | MessageKind::Audio(_)
                | MessageKind::Voice(_)
                | MessageKind::Video(_),
            ..
        })
    )
}

/// The upload of an attachment: a progress bar at `percent` (0 to 100), and Cancel.
fn uploading_row<'a>(
    event: &EventItem,
    percent: u32,
    tokens: &Tokens,
) -> Element<'a, app::Message> {
    let bar = progress_bar(0.0..=1.0, percent as f32 / 100.0)
        .length(Length::Fill)
        .girth(4.0);
    // A × beside the bar: the core aborts the upload, and the echo leaves the timeline.
    let cancel = icon::icon_button_labelled(
        Icon::Close,
        UPLOAD_CANCEL_SIZE,
        Some(wrap(Message::CancelSend(event.key.clone()))),
        &t!("rel-uxb-upload-cancel"),
    );
    row![
        bar,
        text(t!("w6-deco-uploading", percent = percent))
            .size(tokens.font.size_body_xs)
            .color(tokens.colors.text_secondary),
        cancel,
    ]
    .spacing(tokens.space.x2)
    .align_y(Alignment::Center)
    .into()
}

/// The thread of `event` to link to: the root's event ID and its replies. Only for a remote
/// event with replies, and only where the thread link is drawn (`thread_link`).
fn thread_summary_of(event: &EventItem, thread_link: bool) -> Option<(&EventId, &ThreadSummary)> {
    if !thread_link {
        return None;
    }
    let (EventKey::Remote(root), Some(summary)) = (&event.key, &event.thread_summary) else {
        return None;
    };
    (summary.replies > 0).then_some((root, summary))
}

/// The text of the thread summary link: "1 reply", "3 replies".
fn thread_link_label(replies: u32) -> String {
    t!("w6-deco-thread-replies", count = replies)
}

/// Widest the thread summary card grows, in logical pixels (Element's thread summary).
const THREAD_CARD_WIDTH: f32 = 600.0;
/// Height of the thread summary card, in logical pixels (Element's 40 px card).
const THREAD_CARD_HEIGHT: f32 = 40.0;
/// Side of the speech bubble icon of the thread summary, in logical pixels (Element's 24 px).
const THREAD_ICON_SIZE: f32 = 24.0;

/// The excerpt of the latest reply, with the localised media type prefix when it is media:
/// "Image: photo.png", as Element's event preview does.
fn thread_reply_text(preview: &ReplyPreview) -> String {
    let body = streamer::preview(&preview.body);
    let prefix = match preview.media {
        Some(ReplyMediaKind::Image) => Some(t!("w6-deco-media-image")),
        Some(ReplyMediaKind::Video) => Some(t!("w6-deco-media-video")),
        Some(ReplyMediaKind::Audio) => Some(t!("w6-deco-media-audio")),
        Some(ReplyMediaKind::File) => Some(t!("w6-deco-media-file")),
        None => None,
    };
    match prefix {
        Some(prefix) => t!(
            "w6-deco-media-prefix",
            prefix = prefix.as_str(),
            preview = body.as_ref()
        ),
        None => body.into_owned(),
    }
}

/// The thread summary under a thread root, as Element draws it: a rounded subtle box with a
/// speech bubble icon, "N replies", then the latest reply's avatar, sender and first line, once
/// known, ellipsised on one line. The whole box is a button; its outline shows on hover only.
fn thread_card<'a>(
    root: &EventId,
    summary: &ThreadSummary,
    avatars: &HashMap<String, MxcUri>,
    tokens: &Tokens,
) -> Element<'a, app::Message> {
    let colours = &tokens.colors;
    let semibold = crate::theme::fonts::weight(tokens.font.weight_semibold);
    let count = text(thread_link_label(summary.replies))
        .size(tokens.font.size_body_sm)
        .font(semibold)
        .color(colours.text_secondary)
        .wrapping(Wrapping::None);
    let mut line = row![
        icon::icon(Icon::Threads, THREAD_ICON_SIZE, colours.text_secondary),
        count,
    ]
    .spacing(tokens.space.x2)
    .align_y(Alignment::Center);
    if let Some(latest) = &summary.latest {
        let name = latest.sender_name.as_deref();
        let shown_name = streamer::name(name.unwrap_or(latest.sender.as_str())).into_owned();
        line = line
            .push(
                Avatar::new(latest.sender.as_str(), name)
                    .mxc(
                        latest
                            .sender_avatar
                            .as_ref()
                            .map(|media| &media.uri)
                            .or_else(|| avatars.get(latest.sender.as_str())),
                    )
                    .size(avatar::SM)
                    .view(),
            )
            .push(
                ellipsis(shown_name)
                    .width(Length::Shrink)
                    .size(tokens.font.size_body_sm)
                    .font(semibold)
                    .color(colours.text_primary)
                    .emoji(),
            )
            .push(
                ellipsis(thread_reply_text(latest))
                    .size(tokens.font.size_body_sm)
                    .color(colours.text_secondary)
                    .emoji(),
            );
    }
    let background = colours.bg_subtle_secondary;
    let hover_border = colours.border_interactive_secondary;
    let radius = tokens.radius.md;
    let content = container(line)
        .height(Length::Fill)
        .align_y(Vertical::Center);
    let card = iced::widget::button(content)
        .padding(
            Padding::new(0.0)
                .left(tokens.space.x3)
                .right(tokens.space.x4),
        )
        .width(Length::Fill)
        .height(Length::Fixed(THREAD_CARD_HEIGHT))
        .on_press(wrap(Message::OpenThread(root.clone())))
        .style(move |_, status| {
            let border = match status {
                ButtonStatus::Hovered | ButtonStatus::Pressed => hover_border,
                ButtonStatus::Active | ButtonStatus::Disabled => background,
            };
            iced::widget::button::Style {
                background: Some(background.into()),
                border: Border {
                    color: border,
                    width: 1.0,
                    radius: radius.into(),
                },
                ..iced::widget::button::Style::default()
            }
        });
    container(accessible::labelled(
        card,
        &thread_link_label(summary.replies),
    ))
    .width(Length::Fill)
    .max_width(THREAD_CARD_WIDTH)
    .into()
}

/// The read receipts: up to three small avatars, then "+N" for the others, right-aligned. Each
/// avatar has the tooltip of [`receipts_tooltip`].
fn receipts<'a>(
    readers: &[UserId],
    avatars: &HashMap<String, MxcUri>,
    tokens: &Tokens,
) -> Element<'a, app::Message> {
    let (shown, more) = receipt_overflow(readers.len());
    let tip = receipts_tooltip(readers);
    let mut line: Vec<Element<'a, app::Message>> = vec![space().width(Length::Fill).into()];
    for reader in readers.iter().take(shown) {
        let avatar = Avatar::new(reader.as_str(), None)
            .mxc(avatars.get(reader.as_str()))
            .size(avatar::XS)
            .view();
        line.push(tooltip::tooltip(avatar, &tip, Position::Top));
    }
    if more > 0 {
        line.push(
            text(t!("w6-deco-receipts-more", count = more))
                .size(tokens.font.size_body_xs)
                .color(tokens.colors.text_secondary)
                .into(),
        );
    }
    row(line)
        .spacing(tokens.space.x1)
        .padding([0.0, tokens.space.x2])
        .align_y(Alignment::Center)
        .into()
}

/// The text of a reply excerpt: the body on one line, cut to [`EXCERPT_CHARS`] characters
/// with an ellipsis when longer.
pub fn reply_excerpt(body: &str) -> String {
    let line = body.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= EXCERPT_CHARS {
        return line;
    }
    let mut excerpt: String = line.chars().take(EXCERPT_CHARS).collect();
    excerpt.truncate(excerpt.trim_end().len());
    excerpt.push('…');
    excerpt
}

/// How many read receipt avatars to show for `count` readers, and how many are left for "+N".
pub fn receipt_overflow(count: usize) -> (usize, usize) {
    let shown = count.min(RECEIPT_AVATARS);
    (shown, count - shown)
}

#[cfg(test)]
mod tests {
    use lattice_core::api::timeline::{ReplyDetails, TimelineItemKind};

    use super::super::testing::item;
    use super::*;

    /// A plain text message of alice, edited by the test as needed.
    fn event_with(configure: impl FnOnce(&mut EventItem)) -> EventItem {
        let row = item(
            "@alice:x",
            Some("Alice"),
            TimelineContent::Message(MessageContent {
                mentions_room: false,
                body: "Hello".to_owned(),
                formatted_html: None,
                kind: MessageKind::Text,
            }),
        );
        let TimelineItemKind::Event(mut event) = row.kind else {
            panic!("not an event");
        };
        configure(&mut event);
        *event
    }

    fn reply(preview: Option<ReplyPreview>) -> ReplyDetails {
        ReplyDetails {
            event: EventId::from("$original"),
            preview,
        }
    }

    #[test]
    fn above_none_without_reply() {
        let tokens = Tokens::light();
        let plain = event_with(|_| {});
        assert!(above(&plain, &tokens).is_none());
        let replying = event_with(|event| event.in_reply_to = Some(reply(None)));
        assert!(above(&replying, &tokens).is_some());
    }

    #[test]
    fn reply_excerpt_truncates_long_body() {
        let long = "a".repeat(200);
        let excerpt = reply_excerpt(&long);
        assert_eq!(excerpt.chars().count(), EXCERPT_CHARS + 1);
        assert!(excerpt.ends_with('…'));
        assert_eq!(reply_excerpt("short  body\nline"), "short body line");
        assert_eq!(
            reply_excerpt(&"b".repeat(EXCERPT_CHARS)).len(),
            EXCERPT_CHARS
        );
    }

    #[test]
    fn receipt_overflow_caps_at_three() {
        assert_eq!(receipt_overflow(0), (0, 0));
        assert_eq!(receipt_overflow(2), (2, 0));
        assert_eq!(receipt_overflow(3), (3, 0));
        assert_eq!(receipt_overflow(5), (3, 2));
    }

    #[test]
    fn send_status_only_for_own_events() {
        let own_sending = event_with(|event| {
            event.is_own = true;
            event.send_state = Some(SendState::Sending);
        });
        assert_eq!(visible_send_state(&own_sending), Some(&SendState::Sending));

        let own_failed = event_with(|event| {
            event.is_own = true;
            event.send_state = Some(SendState::Failed {
                recoverable: true,
                reason: "offline".to_owned(),
            });
        });
        assert!(visible_send_state(&own_failed).is_some());

        let own_sent = event_with(|event| {
            event.is_own = true;
            event.send_state = Some(SendState::Sent);
        });
        assert!(visible_send_state(&own_sent).is_none());

        let other_failed = event_with(|event| {
            event.send_state = Some(SendState::Failed {
                recoverable: false,
                reason: "offline".to_owned(),
            });
        });
        assert!(visible_send_state(&other_failed).is_none());

        let no_state = event_with(|event| event.is_own = true);
        assert!(visible_send_state(&no_state).is_none());
    }

    #[test]
    fn failed_unrecoverable_offers_no_retry() {
        assert_eq!(failed_actions(), (true, true));
    }

    #[test]
    fn reaction_image_is_only_for_a_loaded_custom_emoji_key() {
        let loaded = |mxc: &str| Custom {
            image: (mxc == "mxc://h/e").then(|| Handle::from_rgba(1, 1, vec![0; 4])),
            name: None,
        };
        assert!(reaction_image("mxc://h/e", &loaded).is_some());
        assert!(reaction_image("mxc://h/other", &loaded).is_none());
        assert!(reaction_image("👍", &loaded).is_none());
    }

    #[test]
    fn reaction_name_is_the_shortcode_of_a_custom_emoji_key_only() {
        let named = |mxc: &str| Custom {
            image: None,
            name: (mxc == "mxc://h/e").then(|| ":e:".to_owned()),
        };
        assert_eq!(reaction_name("mxc://h/e", &named).as_deref(), Some(":e:"));
        assert!(reaction_name("mxc://h/other", &named).is_none());
        assert!(reaction_name("👍", &named).is_none());
    }

    #[test]
    fn reactions_tooltip_hides_the_senders_in_streamer_mode() {
        use crate::widgets::avatar::set_streamer_mode;
        let senders = vec![UserId::from("@alice:x"), UserId::from("@bob:x")];
        set_streamer_mode(true);
        let masked = reactions_tooltip(&senders);
        set_streamer_mode(false);
        assert!(!masked.contains("@alice"), "{masked}");
        assert!(!masked.contains("@bob"), "{masked}");
        assert!(masked.contains(streamer::MASK), "{masked}");
    }

    #[test]
    fn reactions_tooltip_lists_five_then_others() {
        let senders: Vec<UserId> = (1..=7).map(|n| UserId::from(format!("@u{n}:x"))).collect();
        let tooltip = reactions_tooltip(&senders);
        for n in 1..=5 {
            assert!(tooltip.contains(&format!("@u{n}:x")), "{tooltip}");
        }
        assert!(!tooltip.contains("@u6:x"), "{tooltip}");
        assert!(tooltip.contains("and 2 others"), "{tooltip}");

        let few = reactions_tooltip(&senders[..2]);
        assert!(few.contains("@u2:x"), "{few}");
        assert!(!few.contains("others"), "{few}");
    }

    #[test]
    fn receipts_tooltip_says_seen_by_then_others() {
        let readers: Vec<UserId> = (1..=7).map(|n| UserId::from(format!("@u{n}:x"))).collect();
        let tooltip = receipts_tooltip(&readers);
        assert!(tooltip.starts_with("Seen by "), "{tooltip}");
        for n in 1..=5 {
            assert!(tooltip.contains(&format!("@u{n}:x")), "{tooltip}");
        }
        assert!(!tooltip.contains("@u6:x"), "{tooltip}");
        assert!(tooltip.ends_with("and 2 others"), "{tooltip}");

        let one = receipts_tooltip(&readers[..1]);
        assert!(one.starts_with("Seen by "), "{one}");
        assert!(!one.contains("others"), "{one}");
    }

    #[test]
    fn command_toggle_reaction_targets_event() {
        let key = EventKey::Remote(EventId::from("$event"));
        let room = RoomId::from("!room:x");
        let message = Message::ToggleReaction(key.clone(), "👍".to_owned());
        let Some(Command::Timeline(TimelineCmd::ToggleReaction {
            room: target,
            key: event,
            reaction,
            ..
        })) = command(message, &room)
        else {
            panic!("not a toggle reaction command");
        };
        assert_eq!(target, room);
        assert_eq!(event, key);
        assert_eq!(reaction, "👍");
    }

    #[test]
    fn open_thread_has_no_core_command() {
        let message = Message::OpenThread(EventId::from("$root"));
        assert!(command(message, &RoomId::from("!room:x")).is_none());
    }

    /// A message `$root` of alice with `replies` thread replies.
    fn root_with_replies(replies: u32) -> EventItem {
        event_with(|event| {
            event.key = EventKey::Remote(EventId::from("$root"));
            event.thread_summary = Some(ThreadSummary {
                replies,
                latest: None,
            });
        })
    }

    #[test]
    fn thread_link_shown_for_replies_in_the_room_view() {
        let root = root_with_replies(2);
        let (link, summary) = thread_summary_of(&root, true).expect("a thread link");
        assert_eq!(link, &EventId::from("$root"));
        assert_eq!(summary.replies, 2);
    }

    #[test]
    fn no_thread_link_in_the_thread_view() {
        assert!(thread_summary_of(&root_with_replies(2), false).is_none());
    }

    #[test]
    fn no_thread_link_without_replies() {
        assert!(thread_summary_of(&root_with_replies(0), true).is_none());
        assert!(thread_summary_of(&event_with(|_| {}), true).is_none());
    }

    #[test]
    fn no_thread_link_for_a_local_echo() {
        let echo = event_with(|event| {
            event.key = EventKey::Local("txn-1".to_owned());
            event.is_own = true;
            event.thread_summary = Some(ThreadSummary {
                replies: 2,
                latest: None,
            });
        });
        assert!(thread_summary_of(&echo, true).is_none());
    }

    #[test]
    fn thread_link_label_is_singular_for_one_reply() {
        assert_eq!(thread_link_label(1), "1 reply");
        assert_eq!(thread_link_label(3), "3 replies");
    }

    /// The accessible names an operation reports (as `tools/ui-dump` reads them).
    #[derive(Default)]
    struct Names(Vec<String>);

    impl iced::advanced::widget::Operation for Names {
        fn traverse(
            &mut self,
            operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation),
        ) {
            operate(self);
        }

        fn custom(
            &mut self,
            _id: Option<&iced::advanced::widget::Id>,
            _bounds: iced::Rectangle,
            state: &mut dyn std::any::Any,
        ) {
            if let Some(label) = state.downcast_ref::<crate::widgets::accessible::AccessibleLabel>()
            {
                self.0.push(label.0.clone());
            }
        }
    }

    /// The accessible labels of the send status line of `event` sending, with `upload` progress.
    fn status_labels(event: &EventItem, upload: Option<u32>) -> Vec<String> {
        use iced::advanced::renderer::Headless;
        use iced_test::runtime::user_interface::{Cache, UserInterface};

        let tokens = Tokens::light();
        let row =
            send_status(event, &SendState::Sending, upload, false, &tokens).expect("a status row");
        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            iced::Font::DEFAULT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("a tiny-skia renderer");
        let mut ui = UserInterface::build(
            row,
            iced::Size::new(400.0, 64.0),
            Cache::default(),
            &mut renderer,
        );
        let mut names = Names::default();
        ui.operate(&renderer, &mut names);
        names.0
    }

    /// A sending echo of a picture, a file, a sound, a voice message or a video.
    fn attachment_echo(kind: MessageKind) -> EventItem {
        event_with(|event| {
            event.send_state = Some(SendState::Sending);
            event.content = TimelineContent::Message(MessageContent {
                mentions_room: false,
                body: "photo.png".to_owned(),
                formatted_html: None,
                kind,
            });
        })
    }

    #[test]
    fn uploading_row_has_a_cancel_control() {
        let event = event_with(|event| event.send_state = Some(SendState::Sending));
        assert!(status_labels(&event, Some(40)).contains(&t!("rel-uxb-upload-cancel")));
    }

    #[test]
    fn attachment_without_progress_has_a_cancel_control() {
        let media = || lattice_core::api::media::MediaRef {
            uri: lattice_core::api::MxcUri::from("mxc://x/a"),
            source_json: "{}".to_owned(),
        };
        let file = || lattice_core::api::timeline::FileInfo {
            source: media(),
            filename: None,
            size: None,
            mimetype: None,
        };
        let image = MessageKind::Image(lattice_core::api::timeline::ImageInfo {
            source: media(),
            thumbnail: None,
            width: None,
            height: None,
            blurhash: None,
            mimetype: None,
        });
        for kind in [image, MessageKind::File(file()), MessageKind::Audio(file())] {
            let event = attachment_echo(kind);
            assert!(
                status_labels(&event, None).contains(&t!("rel-uxb-upload-cancel")),
                "{event:?}"
            );
        }
    }

    #[test]
    fn sending_text_has_no_upload_cancel() {
        let event = event_with(|event| event.send_state = Some(SendState::Sending));
        assert!(!status_labels(&event, None).contains(&t!("rel-uxb-upload-cancel")));
    }
}
