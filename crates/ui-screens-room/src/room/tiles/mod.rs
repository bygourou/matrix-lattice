//! Timeline tiles (W6): one element per timeline item.
//!
//! Membership and profile events in a row are grouped under one summary line with an
//! Expand / Collapse button (`summary`), and so are the events of a room's creation by its
//! creator. State events are one-line notices, indented to the text column of the messages
//! (`state`);
//! undecryptable and redacted events have their own notice (`notice`). Messages (`message`)
//! carry their rich text (`rich`) and their pictures and files (`media`). Every event tile is
//! followed by the W0.7 tile overlays. The room view calls `regroup` after each diff and `view`
//! for each visible row.

mod calls;
pub mod decorations;
mod link_preview;
pub mod location;
mod map;
mod media;
mod message;
mod notice;
mod poll;
mod quote_card;
mod request;
mod rich;
mod state;
mod summary;
mod update;
mod view;

/// The custom emoji cache, reusable by the composer (its own messages, see `media::EmojiMsg`).
pub use map::MapMsg;
pub use media::{Emoji, EmojiMsg};
/// The HTML a row's rich text is parsed from (see `rich`): the gallery parses the same source.
pub use rich::source as rich_source;
pub use rich::text_source as rich_text_source;

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::theme::fonts::text;
use core_api::crypto::CryptoEvt;
use core_api::media::MediaRef;
use core_api::rooms::Member;
use core_api::session::SessionCmd;
use core_api::timeline::{
    CallNotice, EventItem, EventKey, FileInfo as CoreFileInfo, LiveLocationInfo, MembershipKind,
    MessageKind, SendState, StateChange, TimelineCmd, TimelineContent, TimelineEvt, TimelineItem,
    TimelineItemId, TimelineItemKind, VirtualItem,
};
use core_api::{Command, Event, EventId, ExtrasEvt, MxcUri, RequestId, RoomId};
use iced::alignment::{Horizontal, Vertical};
use iced::widget::{Column, container, image as picture, mouse_area, row, stack};
use iced::{Background, Border, ContentFit, Element, Length, Subscription, Task};

use crate::display_prefs::DisplayPrefs;
use crate::message_ref::MessageRef;
use crate::model::extensions::{ExtCtx, Extensions, TileTarget};
use crate::screens::extras::streamer;
use crate::screens::room;
use crate::screens::room::jump;
use crate::t;
use crate::theme::{self, Tokens};
use crate::widgets::button;
use crate::widgets::icon::{Icon, icon};
use crate::widgets::media::audio_tile::audio_tile;
use crate::widgets::media::blurhash::placeholder as blurhash_placeholder;
use crate::widgets::media::file_tile::{FileInfo, file_tile};
use crate::widgets::media::image;
use crate::widgets::media::lightbox::Picture;
use crate::widgets::media::video_player::{SharedPlayer, VideoClip};
use crate::widgets::media::video_tile::{format_duration, video_tile_with_frame};
use crate::widgets::media::voice_tile::{VoiceProgress, voice_tile};
use crate::widgets::menu::{Item, Menu, menu_button};
use crate::widgets::rich_text::{Doc, Look, plain_selectable};
use crate::widgets::separator;
use crate::widgets::time::{ClockFormat, local_zone, now_ms, timeline_time};

/// Tile state: the membership groups and which of them are expanded, the rich text and the
/// pictures of the messages.
#[derive(Debug, Default)]
pub struct State {
    groups: summary::Groups,
    /// Ids of every row of the expanded groups. A group is expanded when its rows are in
    /// this set, so it stays expanded when a diff changes its extent (rows prepended,
    /// appended, or split by a message).
    expanded: HashSet<TimelineItemId>,
    /// The rows that continue a run of messages: no sender or time above them.
    continuations: HashSet<TimelineItemId>,
    /// The message row the pointer is over: its background and its time show. Reset by `clear`.
    hovered: Option<TimelineItemId>,
    /// The parsed formatted bodies and the revealed spoilers.
    rich: rich::Cache,
    /// The pictures of the messages.
    media: media::Media,
    /// The custom emoji of the messages and of their reactions, by `mxc://` URI. Bounded.
    emoji: media::Emoji,
    /// The map pictures of the location messages, by tile. Bounded. Kept by `clear`, which drops
    /// the tiles still loading (they are asked again).
    maps: map::Maps,
    /// The link previews under the messages.
    previews: link_preview::Previews,
    /// The quoted messages under the messages that link to an event (the MessageLinkPreviews
    /// mod). Kept by `clear`, which drops the answers of the previous room's rows.
    quotes: quote_card::Quotes,
    /// Whether the quote cards are on (the MessageLinkPreviews mod), set by the room view or the
    /// thread. Kept by `clear`.
    quote_links: bool,
    /// Whether the CodeLinkPreviews feature is on, set by the app. Kept by `clear`.
    code_previews: bool,
    /// The room's answer on link previews: `None` until the room settings (or their error) are
    /// known, and no preview is asked before. Reset by `clear`.
    room_previews: Option<bool>,
    /// Whether the room is encrypted. Set by the room view. Reset by `clear`.
    encrypted: bool,
    /// The display names of the open room's members, by user ID: the names of who removed a
    /// message. Set by the app with the member list.
    member_names: HashMap<String, String>,
    /// The avatars of the open room's members, by user ID: read receipts and membership runs.
    /// Set by the app with the member list.
    member_avatars: HashMap<String, MxcUri>,
    /// The verification requests seen: what their cards show.
    requests: request::Requests,
    /// The upload of the attachments being sent, by local echo: bytes sent (never more than the
    /// total) and bytes total.
    uploads: HashMap<EventKey, (u64, u64)>,
    /// The own echoes still sending behind an earlier own echo that failed: the send queue of
    /// the room does not send them before that one is retried or cancelled.
    waiting: HashSet<EventKey>,
    /// The votes of the user sent and not yet shown by their polls, by poll. Kept until the
    /// poll shows the choice sent, or until the core answers with an error. Reset by `clear`.
    votes: HashMap<EventKey, poll::Pending>,
    /// The voice message that plays and its progress, set by the app (see [`State::set_voice`]).
    /// Reset by `clear`.
    voice: Option<(EventKey, VoiceProgress)>,
    /// The day separator whose jump menu is open, by its timestamp. Reset by `clear`.
    day_menu: Option<u64>,
    /// The room of the timeline, set by `sync`.
    room: Option<RoomId>,
    /// Whether the tiles draw the thread view: its rows get no thread summary link. Kept by
    /// `clear`.
    thread_view: bool,
    /// The thread root the votes are sent in, `None` for the main timeline. Kept by `clear`.
    thread: Option<EventId>,
    /// The account display settings. Kept by `clear`.
    prefs: DisplayPrefs,
    /// The rows the settings hide (see [`hidden_by`]). They are left out of the groups and of
    /// the continuation runs, as if they were not in the timeline.
    hidden: HashSet<TimelineItemId>,
    /// Whether the pictures and videos are blurred until clicked (the BlurMedia mod), set by the
    /// app for the room. Kept by `clear`.
    blur: bool,
    /// The playback speed chip of the voice and audio tiles (the PlaybackSpeed mod), when the
    /// feature is on. Kept by `clear`.
    playback_speed: Option<f32>,
    /// The blurred pictures and videos the user clicked: they are shown from then on. Pruned by
    /// `sync` when their row is gone. Reset by `clear`.
    revealed_media: HashSet<TimelineItemId>,
    /// Commands to send to the core, taken by the room view after each update.
    outbox: Vec<Command>,
    /// When the frame clock last ticked: the animations move on by the time since. `None` while
    /// no animation moves.
    motion_clock: Option<Instant>,
    /// When each live location of the room that still runs ends, in milliseconds since the Unix
    /// epoch. Set by `sync`, trimmed by the clock tick, which stops when it is empty.
    live_ends: Vec<u64>,
    /// What the call lines need beyond their events (see [`calls::Calls`]).
    calls: calls::Calls,
    /// The number of rows and the last row the tiles were last synced with: an append to that
    /// list can be synced from its new rows only.
    synced: Option<(usize, TimelineItemId)>,
}

/// The step of the clock of the animated pictures: the shortest GIF frame (20 ms), so that no
/// frame is skipped by the clock.
const MOTION_TICK: Duration = Duration::from_millis(20);

/// The opacity of the canvas colour laid over a message whose redaction is being sent.
const PENDING_REDACTION_VEIL: f32 = 0.5;

/// The size, in pixels, a video without a poster is drawn at when its size is not declared.
const VIDEO_PLACEHOLDER_FALLBACK: (u32, u32) = (320, 180);

/// The largest frame, in logical pixels, of a video placeholder (see [`video_placeholder`]).
const VIDEO_PLACEHOLDER_MAX: (f32, f32) = (360.0, 360.0);

/// Glyph size of the play mark of a video placeholder (logical px).
const VIDEO_PLACEHOLDER_PLAY: f32 = 32.0;

/// The percent of an upload of `sent` out of `total` bytes. 100 only once everything is sent;
/// before that at most 99, so a finished upload shows 100 only when its last byte is sent. 0 for
/// an empty upload.
fn percent(sent: u64, total: u64) -> u32 {
    if total == 0 {
        return 0;
    }
    if sent >= total {
        return 100;
    }
    (sent as u128 * 100 / total as u128).min(99) as u32
}

/// Whether `url` is a matrix.to permalink (a pill or a link to an event), which opens in the app.
fn is_permalink(url: &str) -> bool {
    url.starts_with("https://matrix.to/") || url.starts_with("matrix:")
}

/// How often a tile of a running live location checks its end against the clock.
const LIVE_TICK: Duration = Duration::from_secs(5);

/// When a live location ends: its start plus its timeout, in milliseconds since the Unix epoch.
fn live_end_ms(info: &LiveLocationInfo) -> u64 {
    info.started_ms.saturating_add(info.timeout_ms)
}

/// Whether a live location still runs at `now_ms`: not stopped, and before its start plus its
/// timeout. The core's `live` is true at the moment the row was built, so the clock decides too.
fn live_at(info: &LiveLocationInfo, now_ms: u64) -> bool {
    info.live && now_ms < live_end_ms(info)
}

/// The status line of a live location at `now_ms`: `Live until 14:07` while it runs, `Live
/// location ended` once it is over. The end is shown in the local time zone.
fn live_status(info: &LiveLocationInfo, twelve_hour: bool, now_ms: u64) -> String {
    if !live_at(info, now_ms) {
        return t!("w10-live-ended");
    }
    let clock = if twelve_hour {
        ClockFormat::H12
    } else {
        ClockFormat::H24
    };
    let end = live_end_ms(info);
    t!(
        "w10-live-until",
        time = timeline_time(end, &local_zone(), clock).as_str()
    )
}

/// The ends of the live locations of `items` that still run at `now_ms`.
fn live_ends(items: &[TimelineItem], now_ms: u64) -> Vec<u64> {
    items
        .iter()
        .filter_map(|item| {
            let TimelineItemKind::Event(event) = &item.kind else {
                return None;
            };
            let TimelineContent::Message(message) = &event.content else {
                return None;
            };
            match &message.kind {
                MessageKind::LiveLocation(info) if live_at(info, now_ms) => Some(live_end_ms(info)),
                _ => None,
            }
        })
        .collect()
}

/// Whether the account settings hide `item` from the timeline (element-web's shouldHideEvent):
/// a join or a leave of the user, a display name or avatar change, a removed message. A kick
/// is always shown. A removed message that has a thread stays, as its thread still shows it.
/// The space relations (`m.space.child`, `m.space.parent`) are always hidden: they are state of
/// the space tree, and element-web draws no row for them. A call answer is kept in the timeline
/// for the call lines (see `calls`) but draws no row either.
fn hidden_by(item: &TimelineItem, prefs: &DisplayPrefs) -> bool {
    let TimelineItemKind::Event(event) = &item.kind else {
        return false;
    };
    match &event.content {
        TimelineContent::Membership(change) => {
            let joined = matches!(
                change.change,
                MembershipKind::Joined
                    | MembershipKind::InvitationAccepted
                    | MembershipKind::KnockAccepted
            );
            // Leaving on one's own: the state key is the sender.
            let left = change.user == event.sender
                && matches!(
                    change.change,
                    MembershipKind::Left
                        | MembershipKind::InvitationRejected
                        | MembershipKind::KnockRetracted
                );
            (joined || left) && !prefs.show_join_leaves
        }
        TimelineContent::ProfileChange(change) => {
            (change.display_name.is_some() && !prefs.show_displayname_changes)
                || (change.avatar.is_some() && !prefs.show_avatar_changes)
        }
        TimelineContent::Redacted => !prefs.show_redactions && event.thread_summary.is_none(),
        TimelineContent::Call { notice, .. } => *notice == CallNotice::Answered,
        TimelineContent::State(StateChange::Other(event_type))
        | TimelineContent::Invalid { event_type, .. }
        | TimelineContent::Unsupported {
            description: event_type,
        } => is_space_relation(event_type),
        _ => false,
    }
}

/// Whether `event_type` is one of the space relations, which the timeline does not show.
fn is_space_relation(event_type: &str) -> bool {
    matches!(event_type, "m.space.child" | "m.space.parent")
}

/// The custom emoji keys of the reactions of `items`, to ask the core for.
fn reaction_emoji(items: &[TimelineItem]) -> Vec<String> {
    items
        .iter()
        .filter_map(|item| match &item.kind {
            TimelineItemKind::Event(event) => Some(event.reactions.iter()),
            TimelineItemKind::Virtual(_) => None,
        })
        .flatten()
        .map(|group| group.key.clone())
        .collect()
}

/// Tile messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Expands or collapses the group whose first row has this id.
    ToggleGroup(TimelineItemId),
    /// A click on a decoration of a message tile (6.4c2).
    Decoration(decorations::Message),
    /// The Download button of a file: the room view (or the thread) saves the file of this event.
    Download(EventKey),
    /// A click on a picture or a sticker: the room view (or the thread) opens the lightbox of
    /// this event.
    OpenImage(EventKey),
    /// A click on the poster of a video: the room view (or the thread) opens the video view of
    /// this event.
    OpenVideo(EventKey),
    /// A click on the play button or on the waveform of a voice message, or on the play button or
    /// the seek bar of an audio file: the room view sends it to the app.
    Voice(EventKey, VoiceAction),
    /// A body was parsed. Kept only if the message still has this source.
    Parsed {
        id: TimelineItemId,
        source: rich::Source<'static>,
        doc: Arc<Doc>,
    },
    /// The user revealed spoiler `.1` of message `.0`.
    RevealSpoiler(TimelineItemId, u32),
    /// The toggle of code block `.1` of message `.0` was clicked: it is collapsed or expanded.
    ToggleCode(TimelineItemId, u32),
    /// A link of a message was clicked.
    OpenLink(String),
    /// A permalink (a pill or a link to an event) was clicked. The room view routes it.
    OpenPermalink(String),
    /// Accept of an in-room verification request (`m.key.verification.request`): the room view
    /// routes it to the verification screen.
    AcceptVerification(core_api::crypto::VerificationFlow),
    /// A decode of a picture answered.
    Image(TimelineItemId, image::Message),
    /// The cache file of a picture was read (empty when it could not be read).
    FileRead(TimelineItemId, media::Bytes),
    /// A message of the custom emoji cache (its file was read, or its first frame was decoded).
    Emoji(media::EmojiMsg),
    /// A map tile was decoded (or failed to decode).
    Map(map::MapMsg),
    /// A message of the link previews (close, show the others, picture decodes).
    Preview(link_preview::Message),
    /// A click on a quote card: the room and the event it quotes. The room view or the thread
    /// opens it before it reaches the tiles.
    Quote(RoomId, EventId),
    /// A click on a poll answer: the vote is sent to the core.
    Poll(poll::Message),
    /// Opens (`Some`, with the timestamp of the day separator) or closes (`None`) the jump menu
    /// of a day separator.
    DayMenu(Option<u64>),
    /// A choice of a day separator's jump menu. The room view (or the thread) runs it before it
    /// reaches the tiles.
    Jump(jump::Choice),
    /// The pointer entered the message row of this id.
    Hover(TimelineItemId),
    /// The pointer left the message row of this id.
    Unhover(TimelineItemId),
    /// The user clicked a blurred picture or video of this row: it is shown from now on.
    RevealMedia(TimelineItemId),
    /// A frame of the clock that moves the animated pictures on, at this time.
    Frame(Instant),
    /// The clock of the live locations that run: their tiles are drawn again against the time.
    LiveTick,
    /// The Stop button of the user's own live location: the room view stops the share.
    StopLiveLocation,
    /// The inline player of the video of this message is opened, or failed to open.
    InlineOpened(TimelineItemId, Result<SharedPlayer, String>),
}

/// What the user asked on a voice message.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum VoiceAction {
    /// The play button: play when paused, pause when playing.
    Toggle,
    /// A click on the waveform: the position, as a fraction of the recording from 0 to 1.
    Seek(f32),
    /// The speed chip: cycle the playback speed (1× → 1.5× → 2× → 0.5× → 1×).
    CycleSpeed,
}

impl State {}

/// The picture of an image or a sticker event, as the lightbox shows it: the full file, and the
/// name, sender and date of the event. `None` for the other events.
pub fn lightbox_of(event: &EventItem) -> Option<Picture> {
    let (source, name, declared, blurhash) = match &event.content {
        TimelineContent::Sticker { body, source } => (source.clone(), body.clone(), None, None),
        TimelineContent::Message(message) => match &message.kind {
            MessageKind::Image(info) => (
                info.source.clone(),
                message.body.clone(),
                info.width.zip(info.height),
                info.blurhash.clone(),
            ),
            _ => return None,
        },
        _ => return None,
    };
    Some(Picture {
        source,
        name,
        sender: streamer::name(
            &event
                .sender_name
                .clone()
                .unwrap_or_else(|| event.sender.as_str().to_owned()),
        )
        .into_owned(),
        timestamp_ms: event.timestamp_ms,
        declared,
        blurhash,
        preview: None,
        forward: None,
    })
}

/// The video of a video event, as the video view plays it: the full file, and the name, sender
/// and date of the event. `None` for the other events.
pub fn video_of(event: &EventItem) -> Option<VideoClip> {
    let TimelineContent::Message(message) = &event.content else {
        return None;
    };
    let MessageKind::Video(info) = &message.kind else {
        return None;
    };
    Some(VideoClip {
        source: info.file.source.clone(),
        name: info
            .file
            .filename
            .clone()
            .unwrap_or_else(|| message.body.clone()),
        sender: streamer::name(
            &event
                .sender_name
                .clone()
                .unwrap_or_else(|| event.sender.as_str().to_owned()),
        )
        .into_owned(),
        timestamp_ms: event.timestamp_ms,
    })
}

/// Wraps a tile message as an app message, the way the room view forwards it.
fn wrap(message: Message) -> room::Message {
    room::Message::Tile(message)
}

/// Whether the event is an image or a video message: the pictures the BlurMedia mod blurs.
/// Whether the event is a picture the blur covers: an image, a video or a sticker.
fn is_blur_target(event: &EventItem) -> bool {
    match &event.content {
        TimelineContent::Sticker { .. } => true,
        TimelineContent::Message(message) => {
            matches!(message.kind, MessageKind::Image(_) | MessageKind::Video(_))
        }
        _ => false,
    }
}

/// The blurhash of the picture of an image or a video event, when it has one.
fn blurhash_of(event: &EventItem) -> Option<&str> {
    match &event.content {
        TimelineContent::Message(message) => match &message.kind {
            MessageKind::Image(info) => info.blurhash.as_deref(),
            MessageKind::Video(info) => info.blurhash.as_deref(),
            _ => None,
        },
        _ => None,
    }
}

/// The frame of a blurred picture, video or sticker: its blurhash placeholder scaled to the
/// picture's size when it has one, else a neutral block. The click to show stays readable over
/// it. The click sends [`Message::RevealMedia`], and the picture is then drawn as usual.
fn blurred_frame<'a>(
    size: (f32, f32),
    id: &TimelineItemId,
    tokens: &Tokens,
    blurhash: Option<&str>,
) -> Element<'a, Message> {
    let colours = &tokens.colors;
    let surface = colours.bg_subtle_primary;
    let radius = tokens.radius.md;
    let label = container(
        text(t!("w10-blur-media-click-to-show"))
            .size(tokens.font.size_body_sm)
            .color(colours.text_secondary),
    )
    .padding(tokens.space.x2)
    .style(move |_: &iced::Theme| container::Style {
        background: Some(Background::Color(surface)),
        border: Border {
            radius: radius.into(),
            ..Border::default()
        },
        ..container::Style::default()
    });
    let centred: Element<'a, Message> = container(label)
        .width(Length::Fixed(size.0))
        .height(Length::Fixed(size.1))
        .align_x(Horizontal::Center)
        .align_y(Vertical::Center)
        .into();
    let layers: Element<'a, Message> = match blurhash.and_then(blurhash_placeholder) {
        Some(handle) => {
            let picture_layer: Element<'a, Message> = picture(handle)
                .width(Length::Fixed(size.0))
                .height(Length::Fixed(size.1))
                .content_fit(ContentFit::Fill)
                .into();
            stack([picture_layer, centred]).into()
        }
        None => centred,
    };
    let frame = container(layers)
        .width(Length::Fixed(size.0))
        .height(Length::Fixed(size.1))
        .clip(true)
        .style(move |_: &iced::Theme| container::Style {
            background: Some(Background::Color(surface)),
            border: Border {
                radius: radius.into(),
                ..Border::default()
            },
            ..container::Style::default()
        });
    iced::widget::button(frame)
        .on_press(Message::RevealMedia(id.clone()))
        .padding(0)
        .style(|_: &iced::Theme, _| iced::widget::button::Style::default())
        .into()
}

/// The frame a video without a poster is drawn in, when its size is `declared` (pixels): the
/// declared size scaled down to fit, else 16:9. A dark block with a play mark, and the duration
/// in its corner when it is known. The block is a button sending `on_play` when given.
fn video_placeholder<'a>(
    declared: Option<(u32, u32)>,
    duration: Option<Duration>,
    on_play: Option<Message>,
    tokens: &Tokens,
) -> Element<'a, Message> {
    let size = image::fit(
        declared.unwrap_or(VIDEO_PLACEHOLDER_FALLBACK),
        VIDEO_PLACEHOLDER_MAX,
    );
    let colours = &tokens.colors;
    let fill = colours.bg_action_primary_rest;
    let on_fill = colours.text_on_solid_primary;
    let radius = tokens.radius.md;
    let mark: Element<'a, Message> =
        container(icon::<Message>(Icon::Play, VIDEO_PLACEHOLDER_PLAY, on_fill))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Horizontal::Center)
            .align_y(Vertical::Center)
            .into();
    let mut layers: Vec<Element<'a, Message>> = vec![mark];
    if let Some(duration) = duration {
        let label = container(
            text(format_duration(duration))
                .size(tokens.font.size_body_sm)
                .color(on_fill),
        )
        .padding(tokens.space.x2)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Horizontal::Right)
        .align_y(Vertical::Bottom);
        layers.push(label.into());
    }
    let frame = container(stack(layers))
        .width(Length::Fixed(size.0))
        .height(Length::Fixed(size.1))
        .clip(true)
        .style(move |_: &iced::Theme| container::Style {
            background: Some(Background::Color(fill)),
            border: Border {
                radius: radius.into(),
                ..Border::default()
            },
            ..container::Style::default()
        });
    match on_play {
        Some(message) => iced::widget::button(frame)
            .on_press(message)
            .padding(0)
            .style(|_: &iced::Theme, _| iced::widget::button::Style::default())
            .into(),
        None => frame.into(),
    }
}

/// The file tile of a file: its name from the event, else `fallback`, and its size. The
/// Download button, for the event `download`, is offered when it is given.
fn file_row<'a>(
    info: &CoreFileInfo,
    fallback: &str,
    download: Option<&EventKey>,
) -> Element<'a, Message> {
    let name = info.filename.clone().unwrap_or_else(|| fallback.to_owned());
    let download = download.map(|key| Message::Download(key.clone()));
    file_tile(
        &FileInfo {
            name,
            size: info.size,
        },
        None,
        download,
    )
}

/// The file of a message and the name it is saved under: its file name from the event, else
/// its body. `None` for the messages that are not files. The room view and the thread resolve
/// a [`Message::Download`] with it.
pub fn download_of(event: &EventItem) -> Option<(MediaRef, String)> {
    let TimelineContent::Message(message) = &event.content else {
        return None;
    };
    let file = match &message.kind {
        MessageKind::File(info) | MessageKind::Audio(info) => info,
        MessageKind::Video(info) => &info.file,
        MessageKind::Voice(info) => &info.file,
        _ => return None,
    };
    let name = file
        .filename
        .clone()
        .unwrap_or_else(|| message.body.clone());
    Some((file.source.clone(), name))
}

/// The recording of a voice message or the file of an audio message, which the app plays. `None`
/// for the other events. The room view sends it with a [`VoiceAction`] to the app.
pub fn voice_of(event: &EventItem) -> Option<MediaRef> {
    let TimelineContent::Message(message) = &event.content else {
        return None;
    };
    match &message.kind {
        MessageKind::Voice(info) => Some(info.file.source.clone()),
        MessageKind::Audio(info) => Some(info.source.clone()),
        _ => None,
    }
}

/// The text of a message as one plain line: its body, or the label of its media. Selectable
/// like the rich text bodies, so every message text can be copied.
fn plain_body<'a>(event: &EventItem, tokens: &Tokens) -> Element<'a, Message> {
    plain_selectable(&message::body(event), tokens.colors.text_primary)
}

/// The "New messages" divider. The room draws it above the first unread message, the thread
/// view where its read marker is.
pub(super) fn read_marker_divider<'a>(tokens: &Tokens) -> Element<'a, room::Message> {
    container(separator::with_label(t!("w6-tile-read-marker")))
        .padding(tokens.space.x1)
        .into()
}

/// The row of a timeline separator: a day, the read marker or the beginning of the room.
/// `open_day` is the day separator whose jump menu is open, if any.
fn virtual_row<'a>(
    marker: &VirtualItem,
    open_day: Option<u64>,
    jumps: bool,
    tokens: &Tokens,
) -> Element<'a, room::Message> {
    match marker {
        VirtualItem::DayDivider { timestamp_ms } => day_divider(
            *timestamp_ms,
            open_day == Some(*timestamp_ms),
            jumps,
            tokens,
        ),
        VirtualItem::ReadMarker => read_marker_divider(tokens),
        VirtualItem::TimelineStart => notice::centred(t!("w6-tile-timeline-start"), tokens),
    }
}

/// A day separator: the day, as a button that opens the menu of the jumps in the timeline
/// (`open` when that menu is open). The button is disabled when `jumps` is off (the thread
/// view), and the menu's entries are only built while it is open.
fn day_divider<'a>(
    timestamp_ms: u64,
    open: bool,
    jumps: bool,
    tokens: &Tokens,
) -> Element<'a, room::Message> {
    let label = notice::day_label(timestamp_ms, now_ms(), &local_zone());
    let items = if open {
        jump::Choice::MENU
            .iter()
            .map(|choice| Item::Action {
                label: choice.label(),
                icon: None,
                on_select: Some(wrap(Message::Jump(*choice))),
                destructive: false,
            })
            .collect()
    } else {
        Vec::new()
    };
    let trigger = button::tertiary(&label, None);
    let menu = menu_button(trigger, Menu::new(items), open, jumps, move |open| {
        wrap(Message::DayMenu(open.then_some(timestamp_ms)))
    });
    // Element's date separator: a rule on each side of the label, the label in the middle.
    container(
        row![
            separator::horizontal::<room::Message>(),
            menu,
            separator::horizontal::<room::Message>(),
        ]
        .spacing(tokens.space.x6)
        .align_y(iced::Alignment::Center)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding(tokens.space.x2)
    .into()
}

/// The width of the left gutter of a message row: the avatar and the time sit in it, and the
/// text column starts after it. The state and summary lines are indented to it too.
pub(super) const GUTTER: f32 = 64.0;

/// The indent of the state lines and of the summary lines: the gutter of a message, so that
/// their text starts in the text column of the messages.
fn indent<'a, M: 'a>(_tokens: &Tokens) -> Element<'a, M> {
    container(iced::widget::Space::new())
        .width(Length::Fixed(GUTTER))
        .into()
}

/// Whether `event` is a membership, profile, state or call event: a one-line state row.
fn is_state(event: &EventItem) -> bool {
    matches!(
        event.content,
        TimelineContent::Membership(_)
            | TimelineContent::ProfileChange(_)
            | TimelineContent::State(_)
            | TimelineContent::Call { .. }
    )
}

/// The line of a legacy call event: who started the call, or what became of it.
fn call_line(event: &EventItem, notice: CallNotice) -> String {
    let name = event
        .sender_name
        .clone()
        .unwrap_or_else(|| event.sender.as_str().to_owned());
    let name = streamer::name(&name);
    match notice {
        CallNotice::Started | CallNotice::GroupStarted => {
            t!("w16-call-started", name = name.as_ref())
        }
        CallNotice::Answered => t!("w16-call-answered", name = name.as_ref()),
        CallNotice::Declined => t!("w16-call-declined", name = name.as_ref()),
        // Element: only the other side's events make a call missed; our own call nobody took is
        // "No answer".
        CallNotice::Missed if event.is_own => t!("rel-call-no-answer"),
        CallNotice::Missed => t!("w16-call-missed"),
        CallNotice::Ended => t!("w16-call-ended"),
    }
}

/// The text of an event drawn as a notice: its line and its optional detail. `None` for the
/// messages, which `message` draws.
fn notice_text(
    event: &EventItem,
    names: &HashMap<String, String>,
) -> Option<(String, Option<String>)> {
    let notice = match &event.content {
        TimelineContent::Message(_)
        | TimelineContent::Sticker { .. }
        | TimelineContent::Poll(_) => {
            return None;
        }
        TimelineContent::Redacted => (redacted_line(event, names), None),
        TimelineContent::UnableToDecrypt { reason, cause } => notice::utd(cause, reason),
        TimelineContent::Membership(_)
        | TimelineContent::ProfileChange(_)
        | TimelineContent::State(_) => (state::line(event, names), state::detail(event)),
        TimelineContent::Call { notice, .. } => (call_line(event, *notice), None),
        TimelineContent::Unsupported { description } => {
            (t!("w6-tile-unsupported"), notice::detail_of(description))
        }
        TimelineContent::Invalid { event_type, .. } => {
            (t!("w6-tile-unsupported"), notice::detail_of(event_type))
        }
    };
    Some(notice)
}

/// The line of a redacted event, in Element's wording. "Message deleted" when no redaction is
/// known, or when the sender removed it without a reason. Otherwise who removed it, and the reason.
fn redacted_line(event: &EventItem, names: &HashMap<String, String>) -> String {
    let Some(redaction) = &event.redaction else {
        return t!("w6-tile-redacted");
    };
    let by_sender = redaction.by == event.sender;
    match &redaction.reason {
        None if by_sender => t!("w6-tile-redacted"),
        reason => {
            let who = redaction
                .by_name
                .as_deref()
                .or_else(|| names.get(redaction.by.as_str()).map(String::as_str))
                .unwrap_or(redaction.by.as_str());
            let who = streamer::name(who);
            match reason {
                Some(reason) => t!(
                    "w16-redacted-by-reason",
                    name = who.as_ref(),
                    reason = reason.as_str()
                ),
                None => t!("w16-redacted-by", name = who.as_ref()),
            }
        }
    }
}

fn is_redacted(event: &EventItem) -> bool {
    matches!(event.content, TimelineContent::Redacted)
}

/// The message of a redaction being sent, under a veil of the canvas colour: it reads as removed
/// until the server confirms. The veil only covers the row, not the overlays under it.
fn dimmed<'a>(main: Element<'a, room::Message>, tokens: &Tokens) -> Element<'a, room::Message> {
    let veil = pending_veil(tokens.colors.bg_canvas_default);
    let layer = container(iced::widget::Space::new())
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_: &iced::Theme| container::Style {
            background: Some(Background::Color(veil)),
            ..container::Style::default()
        });
    stack![main, layer].into()
}

/// The canvas colour at the opacity of a pending redaction's veil.
fn pending_veil(canvas: iced::Color) -> iced::Color {
    iced::Color {
        a: PENDING_REDACTION_VEIL,
        ..canvas
    }
}

/// Adds the W0.7 tile overlays of the event below its tile. Local echoes have no event id yet
/// and get no overlays.
fn with_overlays<'a>(
    main: Element<'a, room::Message>,
    event: &EventItem,
    room: &RoomId,
    ext: &'a Extensions,
    ctx: &ExtCtx<'a>,
    redacted: bool,
) -> Element<'a, room::Message> {
    let EventKey::Remote(id) = &event.key else {
        return main;
    };
    let target = TileTarget {
        room: room.clone(),
        event: id.clone(),
        redacted,
    };
    let mut column = Column::new().push(main);
    for overlay in ext.tile_overlays.views(ctx, &target) {
        column = column.push(overlay.map(room::Message::Ext));
    }
    column.into()
}

/// The tile overlays of an event, without its tile: the first row of a collapsed group.
fn overlays_only<'a>(
    event: &EventItem,
    room: &RoomId,
    ext: &'a Extensions,
    ctx: &ExtCtx<'a>,
) -> Element<'a, room::Message> {
    with_overlays(
        Column::new().into(),
        event,
        room,
        ext,
        ctx,
        is_redacted(event),
    )
}

#[cfg(test)]
pub(crate) mod testing {
    //! Timeline rows for the tests of the tiles.

    use std::sync::atomic::{AtomicUsize, Ordering};

    use core_api::timeline::{
        EventItem, EventKey, TimelineContent, TimelineItem, TimelineItemId, TimelineItemKind,
    };
    use core_api::{EventId, UserId};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    /// A row of `sender` (display name `sender_name`) with a fresh id.
    pub fn item(sender: &str, sender_name: Option<&str>, content: TimelineContent) -> TimelineItem {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        item_with_id(&format!("item-{n}"), sender, sender_name, content)
    }

    /// A row of `sender` with the given id.
    pub fn item_with_id(
        id: &str,
        sender: &str,
        sender_name: Option<&str>,
        content: TimelineContent,
    ) -> TimelineItem {
        TimelineItem {
            id: TimelineItemId(id.to_owned()),
            kind: TimelineItemKind::Event(Box::new(EventItem {
                key: EventKey::Remote(EventId::from(format!("${id}"))),
                sender: UserId::from(sender),
                sender_name: sender_name.map(str::to_owned),
                sender_avatar: None,
                timestamp_ms: 0,
                is_own: false,
                content,
                reactions: Vec::new(),
                read_by: Vec::new(),
                send_state: None,
                edited: false,
                in_reply_to: None,
                thread_root: None,
                thread_summary: None,
                shield: None,
                can_edit: false,
                can_reply: false,
                redaction_pending: false,
                redaction: None,
            })),
        }
    }
}

#[cfg(test)]
mod tests;
