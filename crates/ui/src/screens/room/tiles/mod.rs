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

pub mod decorations;
mod link_preview;
pub mod location;
mod map;
mod media;
mod message;
mod notice;
mod poll;
mod quote_card;
mod rich;
mod state;
mod summary;

/// The custom emoji cache, reusable by the composer (its own messages, see `media::EmojiMsg`).
pub use map::MapMsg;
pub use media::{Emoji, EmojiMsg};
/// The HTML a row's rich text is parsed from (see `rich`): the gallery parses the same source.
pub use rich::source as rich_source;

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::alignment::{Horizontal, Vertical};
use iced::widget::{Column, column, container, image as picture, mouse_area, row, stack, text};
use iced::{Background, Border, ContentFit, Element, Length, Subscription, Task};
use lattice_core::api::media::MediaRef;
use lattice_core::api::session::SessionCmd;
use lattice_core::api::timeline::{
    EventItem, EventKey, FileInfo as CoreFileInfo, LiveLocationInfo, MembershipKind, MessageKind,
    SendState, TimelineCmd, TimelineContent, TimelineEvt, TimelineItem, TimelineItemId,
    TimelineItemKind, VirtualItem,
};
use lattice_core::api::{Command, Event, EventId, RequestId, RoomId};

use crate::app;
use crate::display_prefs::DisplayPrefs;
use crate::extensions::{ExtCtx, Extensions, TileTarget};
use crate::screens::extras::streamer;
use crate::screens::message_dialogs::MessageRef;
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
use crate::widgets::rich_text::{Doc, Look};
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
    /// The room's answer on link previews: `None` until the room settings (or their error) are
    /// known, and no preview is asked before. Reset by `clear`.
    room_previews: Option<bool>,
    /// Whether the room is encrypted. Set by the room view. Reset by `clear`.
    encrypted: bool,
    /// The upload of the attachments being sent, by local echo: bytes sent (never more than the
    /// total) and bytes total.
    uploads: HashMap<EventKey, (u64, u64)>,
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
    /// The blurred pictures and videos the user clicked: they are shown from then on. Pruned by
    /// `sync` when their row is gone. Reset by `clear`.
    revealed_media: HashSet<TimelineItemId>,
    /// Commands to send to the core, taken by the room view after each update.
    outbox: Vec<Command>,
    /// When the frame clock last ticked: the animations move on by the time since. `None` while
    /// no animation moves.
    motion_clock: Option<Instant>,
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

/// The status line of a live location: `Live until 14:07` while it runs, `Live location ended`
/// once it is over. The end is the start plus the timeout, shown in the local time zone.
fn live_status(info: &LiveLocationInfo, twelve_hour: bool) -> String {
    if !info.live {
        return t!("w10-live-ended");
    }
    let clock = if twelve_hour {
        ClockFormat::H12
    } else {
        ClockFormat::H24
    };
    let end = info.started_ms.saturating_add(info.timeout_ms);
    t!(
        "w10-live-until",
        time = timeline_time(end, &local_zone(), clock).as_str()
    )
}

/// Whether the account settings hide `item` from the timeline (element-web's shouldHideEvent):
/// a join or a leave of the user, a display name or avatar change, a removed message. A kick
/// is always shown. A removed message that has a thread stays, as its thread still shows it.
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
        _ => false,
    }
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
    /// A formatted body was parsed. Kept only if the message still has this body.
    Parsed {
        id: TimelineItemId,
        html: String,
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
}

impl State {
    /// Handles a message. The task is the decode of a picture read from the cache.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Decoration(m) => {
                if let Some(room) = &self.room
                    && let Some(command) = decorations::command(m, room)
                {
                    self.outbox.push(command);
                }
            }
            // The room view (or the thread) takes the download before it reaches the tiles.
            Message::Download(_) => {}
            // The room view (or the thread) takes the click before it reaches the tiles.
            Message::OpenImage(_) => {}
            // The room view (or the thread) takes the click before it reaches the tiles.
            Message::OpenVideo(_) => {}
            // The room view (or the thread) takes the click before it reaches the tiles.
            Message::Voice(..) => {}
            Message::ToggleGroup(first) => {
                let Some(run) = self
                    .groups
                    .group_of(&first)
                    .filter(|run| run.first == first)
                else {
                    return Task::none();
                };
                if self.expanded.contains(&first) {
                    for id in &run.ids {
                        self.expanded.remove(id);
                    }
                } else {
                    self.expanded.extend(run.ids.iter().cloned());
                }
            }
            Message::Parsed { id, html, doc } => {
                self.outbox.extend(self.emoji.want(doc.emoji_mxc_uris()));
                self.rich.parsed(id, html, doc);
            }
            Message::RevealSpoiler(id, spoiler) => self.rich.reveal(id, spoiler),
            Message::ToggleCode(id, code) => self.rich.toggle_code(id, code),
            Message::OpenLink(url) => {
                if is_permalink(&url) {
                    // Pills and permalinks stay in the app; navigation to them comes later.
                    tracing::debug!(%url, "permalink clicked: in-app navigation not wired yet");
                } else {
                    self.outbox
                        .push(Command::Session(SessionCmd::OpenUrl { url }));
                }
            }
            // The room view routes the permalink before it reaches the tiles.
            Message::OpenPermalink(_) => {}
            Message::Image(id, message) => self.media.update(&id, message),
            Message::FileRead(id, bytes) => return self.media.decode(id, bytes.0),
            Message::Emoji(message) => return self.emoji.update(message).map(Message::Emoji),
            Message::Map(message) => self.maps.update(message),
            Message::Preview(message) => {
                return self.previews.update(message).map(Message::Preview);
            }
            // The room view or the thread opens the quoted event before it reaches the tiles.
            Message::Quote(..) => {}
            Message::Poll(poll::Message::Vote { poll, answers }) => self.vote(poll, answers),
            Message::DayMenu(open) => self.day_menu = open,
            // The room view (or the thread) takes the choice before it reaches the tiles, and
            // closes the menu.
            Message::Jump(_) => {}
            Message::Hover(id) => {
                self.hovered = Some(id);
                self.sync_motion();
            }
            Message::RevealMedia(id) => {
                self.revealed_media.insert(id);
            }
            // Leaving a row after entering the next one must not clear the next one.
            Message::Unhover(id) => {
                if self.hovered.as_ref() == Some(&id) {
                    self.hovered = None;
                    self.sync_motion();
                }
            }
            Message::Frame(now) => self.frame(now),
            Message::InlineOpened(id, result) => self.media.inline_opened(&id, result),
        }
        Task::none()
    }

    /// Sends the user's vote in a poll (`answers` is the new choice) and shows it until the poll
    /// shows it. Nothing is sent for a local echo, which the core cannot vote on, nor before the
    /// room of the timeline is known.
    pub fn vote(&mut self, poll: EventKey, answers: Vec<String>) {
        let EventKey::Remote(_) = &poll else {
            return;
        };
        let Some(room) = self.room.clone() else {
            return;
        };
        let request = RequestId::next();
        self.outbox.push(Command::Timeline(TimelineCmd::VotePoll {
            request,
            room,
            thread: self.thread.clone(),
            poll: poll.clone(),
            answers: answers.clone(),
        }));
        self.votes.insert(poll, poll::Pending { request, answers });
    }

    /// Updates the tiles after the timeline of `room` changed: the groups, the pictures and
    /// the rich text of the new rows, and the work they need. The room view calls it after each
    /// diff with the whole list.
    pub fn sync(&mut self, items: &[TimelineItem], room: &RoomId) -> Task<Message> {
        self.room = Some(room.clone());
        self.regroup(items);
        self.prune_revealed(items);
        self.outbox.extend(self.media.sync(items));
        self.outbox.extend(self.media.sync_inline());
        self.outbox.extend(self.emoji.want(reaction_emoji(items)));
        self.outbox
            .extend(self.maps.sync(items.iter().filter_map(map::location_uri)));
        self.rich.sync(items)
    }

    /// Forgets the revealed pictures whose row is not in `items` any more.
    fn prune_revealed(&mut self, items: &[TimelineItem]) {
        if self.revealed_media.is_empty() {
            return;
        }
        let ids: HashSet<&TimelineItemId> = items.iter().map(|item| &item.id).collect();
        self.revealed_media.retain(|id| ids.contains(id));
    }

    /// Applies a core event: the answers of the media fetches.
    pub fn on_event(&mut self, event: &Event) -> Task<Message> {
        match event {
            Event::Media(evt) => Task::batch([
                self.media.on_evt(evt),
                self.emoji.on_evt(evt).map(Message::Emoji),
                self.maps.on_evt(evt).map(Message::Map),
                self.previews.on_evt(evt).map(Message::Preview),
            ]),
            Event::Timeline(TimelineEvt::Quote { request, preview }) => {
                self.quotes.on_quote(request, preview);
                Task::none()
            }
            Event::Error {
                request: Some(request),
                kind,
                ..
            } => {
                // A vote the core could not send is no longer shown as the user's choice.
                self.votes.retain(|_, vote| vote.request != *request);
                self.emoji.on_error(request);
                self.maps.on_error(request);
                self.quotes.on_error(request, kind);
                Task::batch([
                    self.media.on_error(request),
                    self.previews.on_error(request).map(Message::Preview),
                ])
            }
            _ => Task::none(),
        }
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        let mut commands = std::mem::take(&mut self.outbox);
        commands.extend(self.previews.take_outbox());
        commands.extend(self.quotes.take_outbox());
        commands
    }

    /// Tells the tiles whether the quote cards are on (the MessageLinkPreviews mod). Kept by
    /// `clear`.
    pub fn set_quote_links(&mut self, on: bool) {
        self.quote_links = on;
        self.quotes.set_enabled(on);
    }

    /// Tells the tiles the room's answer on link previews: `allowed` is false when the room
    /// turns them off. Nothing is asked before this answer, nor while the previews are off.
    pub fn set_room_previews(&mut self, allowed: bool) {
        self.room_previews = Some(allowed);
        self.previews.set_enabled(self.previews_on());
    }

    /// Tells the tiles whether the room is encrypted: its previews follow the E2EE setting.
    pub fn set_encrypted(&mut self, encrypted: bool) {
        self.encrypted = encrypted;
        self.quotes.set_into_encrypted(encrypted);
        self.previews.set_enabled(self.previews_on());
    }

    /// Whether link previews are drawn: on in the account settings, allowed by the room (the
    /// answer is known), and in an unencrypted room or with the E2EE setting on.
    fn previews_on(&self) -> bool {
        self.prefs.url_previews
            && self.room_previews == Some(true)
            && (!self.encrypted || self.prefs.url_previews_e2ee)
    }

    /// Forgets everything of the previous room (the room view switched rooms). The thread view
    /// flag and the display settings are kept, and the link previews already fetched.
    pub fn clear(&mut self) {
        let thread_view = self.thread_view;
        let thread = self.thread.clone();
        let prefs = self.prefs;
        let blur = self.blur;
        let quote_links = self.quote_links;
        // The inline players are stopped before the pictures are dropped with the rest.
        self.media.stop_inline();
        let mut previews = std::mem::take(&mut self.previews);
        previews.clear_room();
        let mut quotes = std::mem::take(&mut self.quotes);
        quotes.clear_room();
        let mut maps = std::mem::take(&mut self.maps);
        maps.clear_room();
        *self = Self {
            thread_view,
            thread,
            prefs,
            blur,
            quote_links,
            previews,
            quotes,
            maps,
            ..Self::default()
        };
    }

    /// Tells the tiles whether the pictures and videos are blurred until clicked. Kept by `clear`.
    pub fn set_blur(&mut self, on: bool) {
        if on && !self.blur {
            // Turning the blur on hides the pictures again, even those clicked before.
            self.revealed_media.clear();
        }
        self.blur = on;
    }

    /// Whether the picture or the video of this row is drawn blurred: the tiles blur them, and
    /// the user did not click it. Stickers and the other events are never blurred.
    fn is_blurred(&self, item: &TimelineItem, event: &EventItem) -> bool {
        self.blur && !self.revealed_media.contains(&item.id) && is_blur_target(event)
    }

    /// Tells the tiles whether they draw the thread view, where rows get no thread summary link.
    pub fn set_thread_view(&mut self, on: bool) {
        self.thread_view = on;
    }

    /// Tells the tiles the thread root the votes are sent in (`None` for the main timeline).
    /// Kept by `clear`.
    pub fn set_thread(&mut self, root: Option<EventId>) {
        self.thread = root;
    }

    /// Closes the jump menu of the day separators. The room view calls it when a choice is run.
    pub fn close_day_menu(&mut self) {
        self.day_menu = None;
    }

    /// The timestamp of the day separator whose jump menu is open, for the tests of the screens
    /// that hold the tiles.
    #[cfg(test)]
    pub fn day_menu(&self) -> Option<u64> {
        self.day_menu
    }

    /// Sets the account display settings and recomputes the hidden rows, the groups and the
    /// runs of `items` (the whole timeline) with them.
    pub fn set_prefs(&mut self, prefs: DisplayPrefs, items: &[TimelineItem]) {
        self.prefs = prefs;
        self.media.set_autoplay(prefs.autoplay_gifs);
        self.media.set_autoplay_video(prefs.autoplay_video);
        self.outbox.extend(self.media.sync_inline());
        self.sync_motion();
        self.regroup(items);
    }

    /// Tells the pictures which messages are on screen (`items[range]`). The animated ones play
    /// there when autoplay is on. The room and the thread call it after each change of the list
    /// and each scroll. A blurred picture or video does not count: it is not drawn, so it does not
    /// play (an inline video would be fetched and decoded for nothing).
    pub fn set_on_screen(&mut self, items: &[TimelineItem], range: Range<usize>) {
        let on_screen = items
            .get(range)
            .unwrap_or_default()
            .iter()
            .filter(|item| match &item.kind {
                TimelineItemKind::Event(event) => !self.is_blurred(item, event),
                TimelineItemKind::Virtual(_) => true,
            })
            .map(|item| item.id.clone())
            .collect();
        self.media.set_on_screen(on_screen);
        self.outbox.extend(self.media.sync_inline());
        self.sync_motion();
    }

    /// The frame clock of the animated pictures: runs while one moves, `Subscription::none()`
    /// otherwise.
    pub fn subscription(&self) -> Subscription<Message> {
        if self.media.wants_ticks() {
            iced::time::every(MOTION_TICK).map(Message::Frame)
        } else {
            Subscription::none()
        }
    }

    /// Brings the motion of the pictures in line with the pointer and the screen (see
    /// [`Media::set_motion`]). The clock stops when no picture moves.
    fn sync_motion(&mut self) {
        self.media.set_motion(self.hovered.as_ref());
        if !self.media.wants_ticks() {
            self.motion_clock = None;
        }
    }

    /// Moves the animated pictures on by the time since the last frame of the clock.
    fn frame(&mut self, now: Instant) {
        let elapsed = self
            .motion_clock
            .map_or(Duration::ZERO, |last| now.saturating_duration_since(last));
        self.motion_clock = Some(now);
        self.media.tick(elapsed);
        if !self.media.wants_ticks() {
            self.motion_clock = None;
        }
    }

    /// Recomputes the groups of consecutive membership / profile events and the runs of
    /// messages from the whole list, without the rows the display settings hide. The room view
    /// calls it after each diff. A group stays expanded when any of its rows was in an expanded
    /// group before; the expanded set is rebuilt from the groups found.
    pub fn regroup(&mut self, items: &[TimelineItem]) {
        let hidden: HashSet<TimelineItemId> = items
            .iter()
            .filter(|item| hidden_by(item, &self.prefs))
            .map(|item| item.id.clone())
            .collect();
        let shown = || items.iter().filter(|item| !hidden.contains(&item.id));
        let groups = summary::Groups::new(shown());
        let previous = std::mem::take(&mut self.expanded);
        for run in groups.runs() {
            if run.ids.iter().any(|id| previous.contains(id)) {
                self.expanded.extend(run.ids.iter().cloned());
            }
        }
        self.groups = groups;
        self.continuations = message::continuations(shown());
        self.hidden = hidden;
        self.previews.sync(items, self.previews_on());
        self.quotes.sync(items, self.quote_links);
        // An upload ends with its local echo: its progress is kept while the echo is sending.
        if !self.uploads.is_empty() {
            let sending: HashSet<&EventKey> = items
                .iter()
                .filter_map(|item| match &item.kind {
                    TimelineItemKind::Event(event)
                        if event.send_state == Some(SendState::Sending) =>
                    {
                        Some(&event.key)
                    }
                    _ => None,
                })
                .collect();
            self.uploads.retain(|key, _| sending.contains(key));
        }
        if self.votes.is_empty() {
            return;
        }
        // A vote ends once its poll shows the choice sent (as a set, in any order), or when the
        // poll is gone or has ended. A vote sent after an earlier one is kept while that earlier
        // echo shows another choice.
        self.votes.retain(|key, vote| {
            items.iter().any(|item| match &item.kind {
                TimelineItemKind::Event(event) if &event.key == key => matches!(
                    &event.content,
                    TimelineContent::Poll(poll)
                        if !poll.ended && !poll::same_choice(&poll.own_votes, &vote.answers)
                ),
                _ => false,
            })
        });
    }

    /// Records the upload progress of the attachment whose local echo is `key`: `sent` of
    /// `total` bytes uploaded. `sent` is clamped to `total`.
    pub fn set_upload(&mut self, key: EventKey, sent: u64, total: u64) {
        self.uploads.insert(key, (sent.min(total), total));
    }

    /// The upload percent of the local echo `key`, if it is uploading. See [`percent`].
    pub fn upload(&self, key: &EventKey) -> Option<u32> {
        self.uploads
            .get(key)
            .map(|&(sent, total)| percent(sent, total))
    }

    /// Tells the tiles which voice message plays and its progress (`None` when nothing plays).
    /// Only the tile of that message shows the progress. The app sends it as the playback moves,
    /// and it is reset by `clear`.
    pub fn set_voice(&mut self, voice: Option<(EventKey, VoiceProgress)>) {
        self.voice = voice;
    }

    /// Sets the tile server of the map pictures of the location messages, from config.json. Set
    /// once when the app starts: `None` draws the locations without a picture.
    pub fn set_map_tiles(&mut self, tiles: Option<crate::host::MapTiles>) {
        self.maps.set_config(tiles);
    }

    /// The progress of the voice message `key`, when it is the one that plays.
    fn voice_progress(&self, key: &EventKey) -> Option<VoiceProgress> {
        self.voice
            .as_ref()
            .filter(|(playing, _)| playing == key)
            .map(|(_, progress)| *progress)
    }

    /// Whether the row is hidden: by the display settings, or a row of a collapsed group other
    /// than its first row.
    fn is_hidden(&self, item: &TimelineItem) -> bool {
        if self.hidden.contains(&item.id) {
            return true;
        }
        match self.groups.group_of(&item.id) {
            Some(run) => run.first != item.id && !self.expanded.contains(&run.first),
            None => false,
        }
    }

    /// Renders the tile of `item` in `room`, with the W0.7 tile overlays. Returns an empty
    /// element for a row hidden in a collapsed group.
    pub fn view<'a>(
        &'a self,
        item: &'a TimelineItem,
        room: &'a RoomId,
        ext: &'a Extensions,
        ctx: &ExtCtx<'a>,
    ) -> Element<'a, app::Message> {
        if self.is_hidden(item) {
            return Column::new().into();
        }
        let tokens = theme::active();
        match &item.kind {
            TimelineItemKind::Virtual(separator) => {
                // The thread view offers the jumps too: a choice moves the room's timeline.
                virtual_row(separator, self.day_menu, true, &tokens)
            }
            TimelineItemKind::Event(event) => match self.groups.group_of(&item.id) {
                None => self.own_row(item, event, room, ext, ctx, &tokens),
                Some(run) if run.first == item.id => {
                    let open = self.expanded.contains(&item.id);
                    let header = summary::header(run, open, &tokens);
                    if open {
                        column![header, self.own_row(item, event, room, ext, ctx, &tokens)].into()
                    } else {
                        // Only the overlays of the first row are drawn under the header. The
                        // rows hidden by the collapsed group get no tile, so their overlays
                        // are not drawn either.
                        column![header, overlays_only(event, room, ext, ctx)].into()
                    }
                }
                Some(_) => self.own_row(item, event, room, ext, ctx, &tokens),
            },
        }
    }

    /// One event drawn on its own, followed by the tile overlays of its target.
    fn own_row<'a>(
        &'a self,
        item: &'a TimelineItem,
        event: &'a EventItem,
        room: &'a RoomId,
        ext: &'a Extensions,
        ctx: &ExtCtx<'a>,
        tokens: &Tokens,
    ) -> Element<'a, app::Message> {
        let main = match notice_text(event) {
            Some((line, detail)) if is_state(event) => state::view(line, detail, tokens),
            Some((line, detail)) => notice::view(line, detail, tokens),
            None => {
                let place = message::Place {
                    continuation: self.continuations.contains(&item.id),
                    hovered: self.hovered.as_ref() == Some(&item.id),
                    thread_link: !self.thread_view,
                };
                let mut body = self.body(item, event, tokens);
                // The link previews go inside the body: message::view keeps its arguments. Their
                // pictures are not drawn while the media are blurred.
                if let Some(cards) = self.previews.view(&item.id, tokens, self.blur) {
                    body = column![body, cards].into();
                }
                // The quoted messages go after the link cards: the text of a quote is not blurred.
                if let Some(quotes) = self.quotes.view(&item.id, self.room.as_ref(), tokens) {
                    body = column![body, quotes].into();
                }
                let body = body.map(wrap);
                let upload = self.upload(&event.key);
                let main = message::view(
                    event,
                    place,
                    body,
                    upload,
                    &self.prefs,
                    &|mxc| self.emoji.image(mxc),
                    tokens,
                );
                // The whole row, its top padding included, reports the pointer.
                mouse_area(main)
                    .on_enter(wrap(Message::Hover(item.id.clone())))
                    .on_exit(wrap(Message::Unhover(item.id.clone())))
                    .into()
            }
        };
        let main = if event.redaction_pending {
            dimmed(main, tokens)
        } else {
            main
        };
        with_overlays(main, event, room, ext, ctx, is_redacted(event))
    }

    /// The body of a message tile: its rich text, its picture or its file. Without a picture
    /// yet, the label of the media.
    fn body<'a>(
        &'a self,
        item: &'a TimelineItem,
        event: &'a EventItem,
        tokens: &Tokens,
    ) -> Element<'a, Message> {
        if let TimelineContent::Poll(poll) = &event.content {
            let pending = self.votes.get(&event.key);
            return poll::view(poll, &event.key, pending, tokens).map(Message::Poll);
        }
        let TimelineContent::Message(message) = &event.content else {
            return self.picture_or_label(item, event, tokens);
        };
        // A local echo has no file on the server yet: nothing to download.
        let downloadable = matches!(event.key, EventKey::Remote(_));
        match &message.kind {
            MessageKind::Text | MessageKind::Notice | MessageKind::Emote => rich::body(
                &self.rich,
                item,
                event,
                &|mxc| self.emoji.image(mxc),
                Look {
                    big_emoji: self.prefs.big_emoji,
                    line_numbers: self.prefs.show_code_line_numbers,
                    syntax_detection: self.prefs.syntax_highlight_detection,
                    collapse_code: true,
                    expand_code: self.prefs.expand_code_by_default,
                    pill_avatar: self.prefs.show_pill_avatar,
                },
                tokens,
            ),
            MessageKind::Image(_) => self.picture_or_label(item, event, tokens),
            MessageKind::LiveLocation(info) => {
                let status = live_status(info, self.prefs.twelve_hour_timestamps);
                let name = event
                    .sender_name
                    .clone()
                    .unwrap_or_else(|| event.sender.as_str().to_owned());
                let name = streamer::name(&name);
                let header = t!("w10-live-header", name = name.as_ref());
                let latest = info.latest_geo_uri.as_deref();
                location::live_view(
                    header,
                    status,
                    info.live,
                    latest,
                    latest.and_then(|geo_uri| self.maps.picture(geo_uri)),
                    tokens,
                )
            }
            // A video without a poster is drawn as a placeholder frame, and a click plays it.
            MessageKind::Video(info) => match self.media.view(&item.id) {
                Some(poster) if self.is_blurred(item, event) => blurred_frame(
                    poster.frame_size(),
                    &item.id,
                    tokens,
                    info.blurhash.as_deref(),
                ),
                Some(poster) => {
                    let on_play = downloadable.then(|| Message::OpenVideo(event.key.clone()));
                    video_tile_with_frame(
                        poster,
                        self.media.frame(&item.id),
                        info.duration_ms.map(Duration::from_millis),
                        on_play,
                    )
                }
                None => {
                    let on_play = downloadable.then(|| Message::OpenVideo(event.key.clone()));
                    video_placeholder(
                        info.width.zip(info.height),
                        info.duration_ms.map(Duration::from_millis),
                        on_play,
                        tokens,
                    )
                }
            },
            MessageKind::File(info) => {
                file_row(info, &message.body, downloadable.then_some(&event.key))
            }
            MessageKind::Audio(info) => {
                let key = event.key.clone();
                let on_toggle =
                    downloadable.then(|| Message::Voice(event.key.clone(), VoiceAction::Toggle));
                let download = downloadable.then(|| Message::Download(event.key.clone()));
                let name = info
                    .filename
                    .clone()
                    .unwrap_or_else(|| message.body.clone());
                audio_tile(
                    &name,
                    info.size,
                    self.voice_progress(&event.key),
                    on_toggle,
                    move |fraction| Message::Voice(key.clone(), VoiceAction::Seek(fraction)),
                    download,
                )
            }
            MessageKind::Voice(info) => {
                let key = event.key.clone();
                let on_toggle =
                    downloadable.then(|| Message::Voice(event.key.clone(), VoiceAction::Toggle));
                let download = downloadable.then(|| Message::Download(event.key.clone()));
                voice_tile(
                    &info.waveform,
                    info.duration_ms,
                    self.voice_progress(&event.key),
                    on_toggle,
                    move |fraction| Message::Voice(key.clone(), VoiceAction::Seek(fraction)),
                    download,
                )
            }
            MessageKind::Location {
                geo_uri,
                description,
            } => location::view(
                message::body(event),
                geo_uri,
                description.as_deref(),
                self.maps.picture(geo_uri),
                tokens,
            ),
            MessageKind::Other { .. } => plain_body(event, tokens),
        }
    }

    /// The picture of a row, or its text when it has none (yet).
    /// The picture of the image event `key` among `items`, as the lightbox opens it: the full
    /// file, and the frame the timeline shows as its preview.
    pub fn picture_of(&self, items: &[TimelineItem], key: &EventKey) -> Option<Picture> {
        items.iter().find_map(|item| match &item.kind {
            TimelineItemKind::Event(event) if &event.key == key => {
                let mut picture = lightbox_of(event)?;
                picture.preview = self
                    .media
                    .view(&item.id)
                    .and_then(image::ImageView::preview);
                picture.forward = self.forward_of(event);
                Some(picture)
            }
            _ => None,
        })
    }

    /// The message a forward of `event` sends: its room, its event and, in a thread, the thread
    /// root. `None` for a local echo, which the server does not know yet, and before the room of
    /// the timeline is known.
    fn forward_of(&self, event: &EventItem) -> Option<MessageRef> {
        let EventKey::Remote(id) = &event.key else {
            return None;
        };
        Some(MessageRef {
            room: self.room.clone()?,
            event: id.clone(),
            thread: self.thread.clone(),
        })
    }

    fn picture_or_label<'a>(
        &'a self,
        item: &'a TimelineItem,
        event: &'a EventItem,
        tokens: &Tokens,
    ) -> Element<'a, Message> {
        match self.media.view(&item.id) {
            Some(view) if self.is_blurred(item, event) => {
                blurred_frame(view.frame_size(), &item.id, tokens, blurhash_of(event))
            }
            // A local echo has no full file on the server yet: nothing to open.
            Some(view) => {
                let on_press = matches!(event.key, EventKey::Remote(_))
                    .then(|| Message::OpenImage(event.key.clone()));
                view.view(on_press)
            }
            None => plain_body(event, tokens),
        }
    }
}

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
fn wrap(message: Message) -> app::Message {
    app::Message::Room(room::Message::Tile(message))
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

/// The text of a message as one plain line: its body, or the label of its media.
fn plain_body<'a>(event: &EventItem, tokens: &Tokens) -> Element<'a, Message> {
    text(message::body(event))
        .size(tokens.font.size_body_md)
        .color(tokens.colors.text_primary)
        .into()
}

/// The row of a timeline separator: a day, the read marker or the beginning of the room.
/// `open_day` is the day separator whose jump menu is open, if any.
fn virtual_row<'a>(
    marker: &VirtualItem,
    open_day: Option<u64>,
    jumps: bool,
    tokens: &Tokens,
) -> Element<'a, app::Message> {
    match marker {
        VirtualItem::DayDivider { timestamp_ms } => day_divider(
            *timestamp_ms,
            open_day == Some(*timestamp_ms),
            jumps,
            tokens,
        ),
        VirtualItem::ReadMarker => container(separator::with_label(t!("w6-tile-read-marker")))
            .padding(tokens.space.x1)
            .into(),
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
) -> Element<'a, app::Message> {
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
            separator::horizontal::<app::Message>(),
            menu,
            separator::horizontal::<app::Message>(),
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

/// Whether `event` is a membership, profile or state event: a one-line state row.
fn is_state(event: &EventItem) -> bool {
    matches!(
        event.content,
        TimelineContent::Membership(_)
            | TimelineContent::ProfileChange(_)
            | TimelineContent::State(_)
    )
}

/// The text of an event drawn as a notice: its line and its optional detail. `None` for the
/// messages, which `message` draws.
fn notice_text(event: &EventItem) -> Option<(String, Option<String>)> {
    let notice = match &event.content {
        TimelineContent::Message(_)
        | TimelineContent::Sticker { .. }
        | TimelineContent::Poll(_) => {
            return None;
        }
        TimelineContent::Redacted => (t!("w6-tile-redacted"), None),
        TimelineContent::UnableToDecrypt { reason, cause } => notice::utd(cause, reason),
        TimelineContent::Membership(_)
        | TimelineContent::ProfileChange(_)
        | TimelineContent::State(_) => (state::line(event), state::detail(event)),
        TimelineContent::Unsupported { description } => {
            (t!("w6-tile-unsupported"), notice::detail_of(description))
        }
        TimelineContent::Invalid { event_type, .. } => {
            (t!("w6-tile-unsupported"), notice::detail_of(event_type))
        }
    };
    Some(notice)
}

fn is_redacted(event: &EventItem) -> bool {
    matches!(event.content, TimelineContent::Redacted)
}

/// The message of a redaction being sent, under a veil of the canvas colour: it reads as removed
/// until the server confirms. The veil only covers the row, not the overlays under it.
fn dimmed<'a>(main: Element<'a, app::Message>, tokens: &Tokens) -> Element<'a, app::Message> {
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
    main: Element<'a, app::Message>,
    event: &EventItem,
    room: &RoomId,
    ext: &'a Extensions,
    ctx: &ExtCtx<'a>,
    redacted: bool,
) -> Element<'a, app::Message> {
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
        column = column.push(overlay);
    }
    column.into()
}

/// The tile overlays of an event, without its tile: the first row of a collapsed group.
fn overlays_only<'a>(
    event: &EventItem,
    room: &RoomId,
    ext: &'a Extensions,
    ctx: &ExtCtx<'a>,
) -> Element<'a, app::Message> {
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

    use lattice_core::api::timeline::{
        EventItem, EventKey, TimelineContent, TimelineItem, TimelineItemId, TimelineItemKind,
    };
    use lattice_core::api::{EventId, UserId};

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
            })),
        }
    }
}

#[cfg(test)]
mod tests {
    use lattice_core::api::media::MediaRef;
    use lattice_core::api::timeline::{
        FileInfo, ImageInfo, MembershipChange, MembershipKind, MessageContent, MessageKind, Poll,
        PollAnswer, PollKind, ProfileChange, TimelineContent, VirtualItem,
    };
    use std::path::PathBuf;

    use lattice_core::api::{Area, ErrorKind, MediaCmd, MediaEvt, MxcUri, RequestId, UserId};

    use super::testing::{item, item_with_id};
    use super::*;
    use crate::widgets::media::image::Status;

    fn joined(user: &str) -> TimelineItem {
        item(
            "@actor:x",
            None,
            TimelineContent::Membership(MembershipChange {
                user: UserId::from(user),
                change: MembershipKind::Joined,
                reason: None,
                user_name: None,
            }),
        )
    }

    fn items() -> Vec<TimelineItem> {
        vec![joined("@a:x"), joined("@b:x"), joined("@c:x")]
    }

    fn message() -> TimelineItem {
        item("@carol:x", None, TimelineContent::Redacted)
    }

    /// A membership change of `user` made by `sender`.
    fn membership(sender: &str, user: &str, change: MembershipKind) -> TimelineItem {
        item(
            sender,
            None,
            TimelineContent::Membership(MembershipChange {
                user: UserId::from(user),
                change,
                reason: None,
                user_name: None,
            }),
        )
    }

    /// A display name change of `user`.
    fn renamed(user: &str) -> TimelineItem {
        item(
            user,
            None,
            TimelineContent::ProfileChange(ProfileChange {
                user: UserId::from(user),
                display_name: Some((Some("Old".to_owned()), Some("New".to_owned()))),
                avatar: None,
            }),
        )
    }

    /// A state of the timeline with the display settings `prefs`.
    fn with_prefs(prefs: DisplayPrefs, rows: &[TimelineItem]) -> State {
        let mut state = State::default();
        state.set_prefs(prefs, rows);
        state
    }

    #[test]
    fn join_leave_hidden_when_switch_off() {
        let rows = vec![
            joined("@a:x"),
            membership("@b:x", "@b:x", MembershipKind::Left),
            message(),
            membership("@mod:x", "@c:x", MembershipKind::Kicked),
        ];
        let state = with_prefs(DisplayPrefs::default(), &rows);
        assert!(!state.is_hidden(&rows[0]));
        assert!(!state.is_hidden(&rows[3]));

        let off = DisplayPrefs {
            show_join_leaves: false,
            ..DisplayPrefs::default()
        };
        let state = with_prefs(off, &rows);
        assert!(state.is_hidden(&rows[0]));
        assert!(state.is_hidden(&rows[1]));
        // Another user's leave (a kick) is always shown.
        assert!(!state.is_hidden(&rows[3]));
    }

    #[test]
    fn knock_accepted_is_hidden_as_a_join() {
        let rows = vec![membership("@mod:x", "@c:x", MembershipKind::KnockAccepted)];
        let off = DisplayPrefs {
            show_join_leaves: false,
            ..DisplayPrefs::default()
        };
        assert!(!with_prefs(DisplayPrefs::default(), &rows).is_hidden(&rows[0]));
        assert!(with_prefs(off, &rows).is_hidden(&rows[0]));
    }

    #[test]
    fn redacted_hidden_when_switch_off() {
        let rows = vec![message()];
        let off = DisplayPrefs {
            show_redactions: false,
            ..DisplayPrefs::default()
        };
        assert!(!with_prefs(DisplayPrefs::default(), &rows).is_hidden(&rows[0]));
        assert!(with_prefs(off, &rows).is_hidden(&rows[0]));
    }

    #[test]
    fn profile_changes_hidden_by_their_own_switch() {
        let rows = vec![renamed("@a:x")];
        let no_names = DisplayPrefs {
            show_displayname_changes: false,
            ..DisplayPrefs::default()
        };
        let no_avatars = DisplayPrefs {
            show_avatar_changes: false,
            ..DisplayPrefs::default()
        };
        assert!(with_prefs(no_names, &rows).is_hidden(&rows[0]));
        assert!(!with_prefs(no_avatars, &rows).is_hidden(&rows[0]));
    }

    #[test]
    fn clear_keeps_the_display_prefs() {
        let rows = vec![message()];
        let off = DisplayPrefs {
            show_redactions: false,
            ..DisplayPrefs::default()
        };
        let mut state = with_prefs(off, &rows);
        state.clear();
        state.regroup(&rows);
        assert!(state.is_hidden(&rows[0]));
    }

    /// A text row of `id` with `body`, from alice.
    fn text_row(id: &str, body: &str) -> TimelineItem {
        item_with_id(
            id,
            "@alice:x",
            None,
            TimelineContent::Message(MessageContent {
                body: body.to_owned(),
                formatted_html: None,
                kind: MessageKind::Text,
            }),
        )
    }

    /// The link preview requests the tiles queued since the last call.
    fn preview_requests(state: &mut State) -> usize {
        state
            .take_outbox()
            .iter()
            .filter(|command| {
                matches!(
                    command,
                    Command::Media(lattice_core::api::MediaCmd::UrlPreview { .. })
                )
            })
            .count()
    }

    #[test]
    fn previews_asked_when_the_settings_and_the_room_allow() {
        let rows = vec![text_row("a", "https://a.example/x")];
        let mut state = with_prefs(DisplayPrefs::default(), &rows);
        state.set_room_previews(true);
        assert_eq!(preview_requests(&mut state), 1);
    }

    #[test]
    fn previews_not_asked_when_the_account_turns_them_off() {
        let rows = vec![text_row("a", "https://a.example/x")];
        let off = DisplayPrefs {
            url_previews: false,
            ..DisplayPrefs::default()
        };
        let mut state = with_prefs(off, &rows);
        state.set_room_previews(true);
        assert_eq!(preview_requests(&mut state), 0);
    }

    #[test]
    fn previews_in_an_encrypted_room_need_the_e2ee_setting() {
        let rows = vec![text_row("a", "https://a.example/x")];
        let mut state = State::default();
        state.set_room_previews(true);
        state.set_encrypted(true);
        state.set_prefs(DisplayPrefs::default(), &rows);
        assert_eq!(preview_requests(&mut state), 0);
        let e2ee = DisplayPrefs {
            url_previews_e2ee: true,
            ..DisplayPrefs::default()
        };
        state.set_prefs(e2ee, &rows);
        assert_eq!(preview_requests(&mut state), 1);
    }

    #[test]
    fn no_preview_asked_before_the_room_settings_answer() {
        let rows = vec![text_row("a", "https://a.example/x")];
        let mut state = with_prefs(DisplayPrefs::default(), &rows);
        assert_eq!(preview_requests(&mut state), 0);
        state.set_room_previews(false);
        assert_eq!(preview_requests(&mut state), 0);
        state.set_room_previews(true);
        assert_eq!(preview_requests(&mut state), 1);
    }

    #[test]
    fn clear_resets_the_room_answer_but_keeps_the_fetched_previews() {
        let rows = vec![text_row("a", "https://a.example/x")];
        let mut state = with_prefs(DisplayPrefs::default(), &rows);
        state.set_room_previews(true);
        assert_eq!(preview_requests(&mut state), 1);
        state.clear();
        state.set_prefs(DisplayPrefs::default(), &rows);
        assert_eq!(preview_requests(&mut state), 0);
        state.set_room_previews(true);
        assert_eq!(preview_requests(&mut state), 0);
    }

    /// An image of `sender`, 640 by 480 pixels, with no thumbnail.
    fn image(id: &str) -> TimelineItem {
        item_with_id(
            id,
            "@alice:x",
            Some("Alice"),
            TimelineContent::Message(MessageContent {
                body: "photo.png".to_owned(),
                formatted_html: None,
                kind: MessageKind::Image(ImageInfo {
                    source: MediaRef {
                        uri: MxcUri::from("mxc://example.org/photo"),
                        source_json: "{}".to_owned(),
                    },
                    thumbnail: None,
                    width: Some(640),
                    height: Some(480),
                    blurhash: None,
                    mimetype: None,
                }),
            }),
        )
    }

    fn event_of(item: &TimelineItem) -> &EventItem {
        match &item.kind {
            TimelineItemKind::Event(event) => event,
            TimelineItemKind::Virtual(_) => panic!("not an event"),
        }
    }

    fn room() -> RoomId {
        RoomId::from("!room:example.org")
    }

    #[test]
    fn open_link_pushes_open_url() {
        let mut state = State::default();
        let _ = state.update(Message::OpenLink("https://example.org/a".into()));
        assert!(matches!(
            state.take_outbox().as_slice(),
            [Command::Session(SessionCmd::OpenUrl { url })] if url == "https://example.org/a"
        ));
    }

    #[test]
    fn open_link_keeps_permalinks_in_app() {
        let mut state = State::default();
        let _ = state.update(Message::OpenLink("https://matrix.to/#/@a:b.c".into()));
        let _ = state.update(Message::OpenLink("matrix:u/a:b.c".into()));
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn toggle_expands_then_collapses() {
        let items = items();
        let mut state = State::default();
        state.regroup(&items);
        let first = items[0].id.clone();
        let _ = state.update(Message::ToggleGroup(first.clone()));
        assert!(state.expanded.contains(&first));
        let _ = state.update(Message::ToggleGroup(first.clone()));
        assert!(!state.expanded.contains(&first));
    }

    #[test]
    fn collapsed_group_hides_all_but_its_first_row() {
        let items = items();
        let mut state = State::default();
        state.regroup(&items);
        assert!(!state.is_hidden(&items[0]));
        assert!(state.is_hidden(&items[1]));
        assert!(state.is_hidden(&items[2]));
        let _ = state.update(Message::ToggleGroup(items[0].id.clone()));
        assert!(!state.is_hidden(&items[1]));
        assert!(!state.is_hidden(&items[2]));
    }

    #[test]
    fn regroup_drops_the_expanded_groups_that_are_gone() {
        let items = items();
        let mut state = State::default();
        state.regroup(&items);
        let _ = state.update(Message::ToggleGroup(items[0].id.clone()));
        // None of the rows is left: the group no longer exists.
        state.regroup(&[message()]);
        assert!(state.expanded.is_empty());
    }

    #[test]
    fn regroup_keeps_an_expanded_group_that_grew() {
        let items = items();
        let mut state = State::default();
        state.regroup(&items[..2]);
        let _ = state.update(Message::ToggleGroup(items[0].id.clone()));
        state.regroup(&items);
        assert!(state.expanded.contains(&items[0].id));
        assert!(state.expanded.contains(&items[2].id));
    }

    #[test]
    fn prepend_to_an_expanded_run_keeps_it_expanded() {
        // Back-pagination adds a row above the expanded run.
        let items = items();
        let mut state = State::default();
        state.regroup(&items[1..]);
        let _ = state.update(Message::ToggleGroup(items[1].id.clone()));
        state.regroup(&items);
        assert!(state.expanded.contains(&items[0].id));
        assert!(!state.is_hidden(&items[0]));
        assert!(!state.is_hidden(&items[1]));
        assert!(!state.is_hidden(&items[2]));
    }

    #[test]
    fn a_message_splitting_an_expanded_run_keeps_both_parts_expanded() {
        let items = vec![
            joined("@a:x"),
            joined("@b:x"),
            joined("@c:x"),
            joined("@d:x"),
        ];
        let mut state = State::default();
        state.regroup(&items);
        let _ = state.update(Message::ToggleGroup(items[0].id.clone()));
        let split = vec![
            items[0].clone(),
            items[1].clone(),
            message(),
            items[2].clone(),
            items[3].clone(),
        ];
        state.regroup(&split);
        for row in [&items[0], &items[1], &items[2], &items[3]] {
            assert!(!state.is_hidden(row), "{:?} hidden", row.id);
        }
    }

    #[test]
    fn notice_text_dispatches_the_non_message_contents() {
        let unsupported = item(
            "@a:x",
            None,
            TimelineContent::Unsupported {
                description: "m.custom".to_owned(),
            },
        );
        let invalid = item(
            "@a:x",
            None,
            TimelineContent::Invalid {
                event_type: "m.broken".to_owned(),
                error: "bad json".to_owned(),
            },
        );
        let utd = item(
            "@a:x",
            None,
            TimelineContent::UnableToDecrypt {
                reason: "no key".to_owned(),
                cause: lattice_core::api::crypto::UtdReason::Unknown,
            },
        );
        let text_message = item(
            "@a:x",
            None,
            TimelineContent::Message(MessageContent {
                body: "hi".to_owned(),
                formatted_html: None,
                kind: MessageKind::Text,
            }),
        );
        assert_eq!(
            notice_text(event_of(&unsupported)),
            Some((t!("w6-tile-unsupported"), Some("m.custom".to_owned())))
        );
        assert_eq!(
            notice_text(event_of(&invalid)),
            Some((t!("w6-tile-unsupported"), Some("m.broken".to_owned())))
        );
        assert_eq!(
            notice_text(event_of(&utd)),
            Some((t!("w6-tile-utd"), Some("no key".to_owned())))
        );
        assert_eq!(notice_text(event_of(&text_message)), None);
    }

    #[test]
    fn a_separator_is_not_grouped_and_not_hidden() {
        let separator = TimelineItem {
            id: TimelineItemId("start".to_owned()),
            kind: TimelineItemKind::Virtual(VirtualItem::TimelineStart),
        };
        let items = vec![joined("@a:x"), separator, joined("@b:x")];
        let mut state = State::default();
        state.regroup(&items);
        assert!(!state.is_hidden(&items[1]));
    }

    #[test]
    fn sync_queues_one_fetch_per_image() {
        let items = vec![image("img")];
        let mut state = State::default();
        let _ = state.sync(&items, &room());
        let _ = state.sync(&items, &room());
        let commands = state.take_outbox();
        assert_eq!(commands.len(), 1, "{commands:?}");
        assert!(matches!(
            &commands[0],
            Command::Media(MediaCmd::Fetch {
                thumbnail: Some(_),
                ..
            })
        ));
    }

    #[test]
    fn fetched_bytes_for_unknown_request_is_ignored() {
        let items = vec![image("img")];
        let mut state = State::default();
        let _ = state.sync(&items, &room());
        let unknown = Event::Media(MediaEvt::FetchedBytes {
            request: RequestId(u64::MAX),
            bytes: b"not a picture".to_vec(),
        });
        let _ = state.on_event(&unknown);
        let id = TimelineItemId("img".to_owned());
        assert_eq!(
            state.media.view(&id).map(|view| view.status()),
            Some(Status::Loading)
        );
    }

    #[test]
    fn run_of_messages_shows_the_sender_on_its_first_row_only() {
        let items = vec![
            item_with_id(
                "a",
                "@alice:x",
                Some("Alice"),
                TimelineContent::Message(MessageContent {
                    body: "one".to_owned(),
                    formatted_html: None,
                    kind: MessageKind::Text,
                }),
            ),
            item_with_id(
                "b",
                "@alice:x",
                Some("Alice"),
                TimelineContent::Message(MessageContent {
                    body: "two".to_owned(),
                    formatted_html: None,
                    kind: MessageKind::Text,
                }),
            ),
        ];
        let mut state = State::default();
        state.regroup(&items);
        assert!(!state.continuations.contains(&items[0].id));
        assert!(state.continuations.contains(&items[1].id));
    }

    /// The request of the first fetch in `commands`.
    fn fetch_request(commands: &[Command]) -> RequestId {
        match commands.first() {
            Some(Command::Media(MediaCmd::Fetch { request, .. })) => *request,
            other => panic!("no fetch: {other:?}"),
        }
    }

    #[test]
    fn error_for_a_media_request_shows_the_failed_frame() {
        let items = vec![image("img")];
        let mut state = State::default();
        let _ = state.sync(&items, &room());
        let request = fetch_request(&state.take_outbox());
        assert_eq!(state.media.counts(), (1, 1));
        let error = Event::Error {
            area: Area::Media,
            request: Some(request),
            kind: ErrorKind::Network,
        };
        let _ = state.on_event(&error);
        // The failed fetch is no longer in flight: its picture is the failed frame.
        assert_eq!(state.media.counts(), (1, 0));
        // A second answer for the same request changes nothing.
        let _ = state.on_event(&error);
        assert_eq!(state.media.counts(), (1, 0));
    }

    #[test]
    fn fetched_path_answer_is_routed_once() {
        let items = vec![image("img")];
        let mut state = State::default();
        let _ = state.sync(&items, &room());
        let request = fetch_request(&state.take_outbox());
        let fetched = Event::Media(MediaEvt::Fetched {
            request,
            path: PathBuf::from("/nonexistent/cache-file"),
        });
        let _ = state.on_event(&fetched);
        assert_eq!(state.media.counts().1, 0);
        // The same answer again is ignored: the request is already answered.
        let _ = state.on_event(&fetched);
        assert_eq!(state.media.counts().1, 0);
    }

    #[test]
    fn clear_forgets_requests_and_tiles() {
        let items = vec![image("img")];
        let mut state = State::default();
        let _ = state.sync(&items, &room());
        assert_eq!(state.media.counts(), (1, 1));
        state.clear();
        assert_eq!(state.media.counts(), (0, 0));
    }

    fn notes_source() -> MediaRef {
        MediaRef {
            uri: MxcUri::from("mxc://example.org/notes"),
            source_json: "{}".to_owned(),
        }
    }

    /// A file message of alice with the event ID `id`, named `filename` when given.
    fn file(id: &str, filename: Option<&str>) -> TimelineItem {
        item_with_id(
            id,
            "@alice:x",
            Some("Alice"),
            TimelineContent::Message(MessageContent {
                body: "notes".to_owned(),
                formatted_html: None,
                kind: MessageKind::File(FileInfo {
                    source: notes_source(),
                    filename: filename.map(str::to_owned),
                    size: Some(12),
                    mimetype: None,
                }),
            }),
        )
    }

    /// An audio file message of alice, named `filename` when given.
    fn audio(id: &str, filename: Option<&str>) -> TimelineItem {
        item_with_id(
            id,
            "@alice:x",
            Some("Alice"),
            TimelineContent::Message(MessageContent {
                body: "interview".to_owned(),
                formatted_html: None,
                kind: MessageKind::Audio(FileInfo {
                    source: notes_source(),
                    filename: filename.map(str::to_owned),
                    size: Some(4_404_019),
                    mimetype: Some("audio/mpeg".to_owned()),
                }),
            }),
        )
    }

    #[test]
    fn audio_toggle_becomes_voice_message() {
        // The app plays an audio file from its source, as a voice message: the same source, and
        // the same download name as a file.
        let track = audio("a1", Some("interview.mp3"));
        assert_eq!(voice_of(event_of(&track)), Some(notes_source()));
        assert_eq!(
            download_of(event_of(&track)),
            Some((notes_source(), "interview.mp3".to_owned()))
        );
        assert!(voice_of(event_of(&file("f1", None))).is_none());
    }

    #[test]
    fn download_of_a_file_is_its_source_and_name() {
        let named = file("f1", Some("report.pdf"));
        assert_eq!(
            download_of(event_of(&named)),
            Some((notes_source(), "report.pdf".to_owned()))
        );
        // Without a file name, the body names the file.
        let unnamed = file("f2", None);
        assert_eq!(
            download_of(event_of(&unnamed)),
            Some((notes_source(), "notes".to_owned()))
        );
        assert!(download_of(event_of(&image("img"))).is_none());
    }

    #[test]
    fn lightbox_of_an_image_is_its_full_file_and_declared_size() {
        let picture = lightbox_of(event_of(&image("img"))).expect("an image opens");
        assert_eq!(picture.source.uri, MxcUri::from("mxc://example.org/photo"));
        assert_eq!(picture.declared, Some((640, 480)));
        assert_eq!(picture.sender, "Alice");
        assert_eq!(picture.name, "photo.png");
        assert!(lightbox_of(event_of(&file("f1", None))).is_none());
    }

    #[test]
    fn lightbox_of_a_sticker_is_its_image_named_by_its_alt_text() {
        let sticker = item_with_id(
            "st1",
            "@alice:x",
            Some("Alice"),
            TimelineContent::Sticker {
                body: "wave".to_owned(),
                source: MediaRef {
                    uri: MxcUri::from("mxc://example.org/wave"),
                    source_json: "{}".to_owned(),
                },
            },
        );
        let picture = lightbox_of(event_of(&sticker)).expect("a sticker opens");
        assert_eq!(picture.source.uri, MxcUri::from("mxc://example.org/wave"));
        assert_eq!(picture.name, "wave");
        assert_eq!(picture.declared, None);
    }

    #[test]
    fn upload_percent_is_99_until_everything_is_sent() {
        let key = EventKey::Local("txn-1".to_owned());
        let mut state = State::default();
        state.set_upload(key.clone(), 995, 1000);
        assert_eq!(state.upload(&key), Some(99));
        state.set_upload(key.clone(), 1000, 1000);
        assert_eq!(state.upload(&key), Some(100));
        // Sent is clamped to the total.
        state.set_upload(key.clone(), 2000, 1000);
        assert_eq!(state.upload(&key), Some(100));
        state.set_upload(key.clone(), 0, 0);
        assert_eq!(state.upload(&key), Some(0));
    }

    #[test]
    fn clear_keeps_the_thread_view_flag() {
        let mut state = State::default();
        state.set_thread_view(true);
        state.clear();
        assert!(state.thread_view);
    }

    #[test]
    fn clear_keeps_the_map_config_and_asks_the_loading_tiles_again() {
        let mut state = State::default();
        state.set_map_tiles(Some(crate::host::MapTiles {
            url_template: "https://tiles.example.org/{z}/{x}/{y}.png".to_owned(),
            attribution: "© Example".to_owned(),
        }));
        let place = "geo:48.8566,2.3522";
        assert_eq!(state.maps.sync([place]).len(), 1);
        state.clear();
        assert_eq!(
            state.maps.sync([place]).len(),
            1,
            "the config is kept and the loading tile is asked again"
        );
        assert!(state.maps.picture(place).is_some());
    }

    #[test]
    fn blurred_tile_hides_picture_until_revealed() {
        let mut state = State::default();
        state.set_blur(true);
        let picture = image("$photo");
        assert!(state.is_blurred(&picture, event_of(&picture)));
        let _ = state.update(Message::RevealMedia(picture.id.clone()));
        assert!(!state.is_blurred(&picture, event_of(&picture)));
    }

    #[test]
    fn blur_off_draws_the_picture() {
        let state = State::default();
        let picture = image("$photo");
        assert!(!state.is_blurred(&picture, event_of(&picture)));
    }

    #[test]
    fn reveal_pruned_when_item_gone() {
        let mut state = State::default();
        state.set_blur(true);
        let picture = image("$photo");
        let _ = state.update(Message::RevealMedia(picture.id.clone()));
        let _ = state.sync(std::slice::from_ref(&picture), &room());
        assert!(state.revealed_media.contains(&picture.id));
        let _ = state.sync(&[], &room());
        assert!(state.revealed_media.is_empty());
    }

    #[test]
    fn clear_keeps_the_blur_and_forgets_the_reveals() {
        let mut state = State::default();
        state.set_blur(true);
        let picture = image("$photo");
        let _ = state.update(Message::RevealMedia(picture.id.clone()));
        state.clear();
        assert!(state.blur);
        assert!(state.is_blurred(&picture, event_of(&picture)));
    }

    #[test]
    fn text_is_never_blurred_but_stickers_are() {
        let mut state = State::default();
        state.set_blur(true);
        let text_item = item_with_id(
            "$text",
            "@alice:x",
            Some("Alice"),
            TimelineContent::Message(MessageContent {
                body: "hello".to_owned(),
                formatted_html: None,
                kind: MessageKind::Text,
            }),
        );
        assert!(!state.is_blurred(&text_item, event_of(&text_item)));
        let sticker = item_with_id(
            "$sticker",
            "@alice:x",
            Some("Alice"),
            TimelineContent::Sticker {
                body: "wave".to_owned(),
                source: MediaRef {
                    uri: MxcUri::from("mxc://example.org/wave"),
                    source_json: "{}".to_owned(),
                },
            },
        );
        assert!(state.is_blurred(&sticker, event_of(&sticker)));
    }

    #[test]
    fn turning_the_blur_on_hides_the_clicked_pictures_again() {
        let mut state = State::default();
        let picture = image("$photo");
        state.set_blur(true);
        let _ = state.update(Message::RevealMedia(picture.id.clone()));
        state.set_blur(true);
        assert!(!state.is_blurred(&picture, event_of(&picture)));
        state.set_blur(false);
        state.set_blur(true);
        assert!(state.is_blurred(&picture, event_of(&picture)));
    }

    /// A poll of three answers (`a`, `b`, `c`) with the user's `own` choice.
    fn poll_of(own: &[&str]) -> Poll {
        let answer = |id: &str| PollAnswer {
            id: id.to_owned(),
            text: id.to_owned(),
            votes: 0,
        };
        Poll {
            question: "Lunch?".to_owned(),
            kind: PollKind::Disclosed,
            max_selections: 1,
            answers: vec![answer("a"), answer("b"), answer("c")],
            total_votes: 0,
            own_votes: own.iter().map(|id| (*id).to_owned()).collect(),
            ended: false,
            edited: false,
        }
    }

    /// The row of the poll `p`, with the user's `own` choice.
    fn poll_row(own: &[&str]) -> TimelineItem {
        item_with_id("p", "@alice:x", None, TimelineContent::Poll(poll_of(own)))
    }

    /// The `VotePoll` commands of the outbox: their poll and answers.
    fn votes_of(state: &mut State) -> Vec<(EventKey, Vec<String>)> {
        state
            .take_outbox()
            .into_iter()
            .filter_map(|command| match command {
                Command::Timeline(TimelineCmd::VotePoll { poll, answers, .. }) => {
                    Some((poll, answers))
                }
                _ => None,
            })
            .collect()
    }

    /// A state of the room with the poll row `items`, whose key is returned.
    fn poll_state(items: &[TimelineItem]) -> (State, EventKey) {
        let mut state = State {
            room: Some(room()),
            ..State::default()
        };
        state.regroup(items);
        let key = event_of(&items[0]).key.clone();
        (state, key)
    }

    /// The row of the ended poll `p`, with the user's `own` choice.
    fn ended_poll_row(own: &[&str]) -> TimelineItem {
        let mut poll = poll_of(own);
        poll.ended = true;
        item_with_id("p", "@alice:x", None, TimelineContent::Poll(poll))
    }

    fn vote(key: &EventKey, answers: &[&str]) -> Message {
        Message::Poll(poll::Message::Vote {
            poll: key.clone(),
            answers: answers.iter().map(|id| (*id).to_owned()).collect(),
        })
    }

    #[test]
    fn vote_is_sent_and_shown_until_the_poll_shows_it() {
        let (mut state, key) = poll_state(&[poll_row(&[])]);
        let _ = state.update(vote(&key, &["b"]));
        assert_eq!(
            votes_of(&mut state),
            vec![(key.clone(), vec!["b".to_owned()])]
        );
        assert_eq!(
            state.votes.get(&key).map(|v| v.answers.clone()),
            Some(vec!["b".to_owned()])
        );

        // The poll shows the choice sent: the pending vote is over.
        state.regroup(&[poll_row(&["b"])]);
        assert!(state.votes.is_empty());
    }

    #[test]
    fn pending_vote_is_kept_while_the_poll_shows_the_old_choice() {
        let (mut state, key) = poll_state(&[poll_row(&["a"])]);
        let _ = state.update(vote(&key, &["b"]));
        state.regroup(&[poll_row(&["a"])]);
        assert_eq!(state.votes.len(), 1);
    }

    #[test]
    fn same_choice_in_another_order_ends_the_pending_vote() {
        let (mut state, key) = poll_state(&[poll_row(&[])]);
        let _ = state.update(vote(&key, &["b", "a"]));
        state.regroup(&[poll_row(&["a", "b"])]);
        assert!(state.votes.is_empty());
    }

    #[test]
    fn ended_poll_drops_the_pending_vote() {
        let (mut state, key) = poll_state(&[poll_row(&[])]);
        let _ = state.update(vote(&key, &["b"]));
        state.regroup(&[ended_poll_row(&[])]);
        assert!(state.votes.is_empty());
    }

    #[test]
    fn first_echo_does_not_drop_the_second_pending_vote() {
        let (mut state, key) = poll_state(&[poll_row(&[])]);
        let _ = state.update(vote(&key, &["b"]));
        let _ = state.update(vote(&key, &["c"]));
        state.regroup(&[poll_row(&["b"])]);
        assert_eq!(
            state.votes.get(&key).map(|v| v.answers.clone()),
            Some(vec!["c".to_owned()])
        );
    }

    #[test]
    fn vote_error_drops_the_pending_vote() {
        let (mut state, key) = poll_state(&[poll_row(&[])]);
        let _ = state.update(vote(&key, &["c"]));
        let request = state
            .votes
            .get(&key)
            .map(|v| v.request)
            .expect("a pending vote");
        let _ = state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert!(state.votes.is_empty());
    }

    #[test]
    fn thread_tile_vote_sends_thread() {
        let (mut state, key) = poll_state(&[poll_row(&[])]);
        state.set_thread(Some(EventId::from("$root")));
        let _ = state.update(vote(&key, &["a"]));
        let commands = state.take_outbox();
        match &commands[..] {
            [Command::Timeline(TimelineCmd::VotePoll { thread, .. })] => {
                assert_eq!(*thread, Some(EventId::from("$root")));
            }
            other => panic!("unexpected commands {other:?}"),
        }
    }

    #[test]
    fn failed_vote_restores_counts() {
        let answer = |id: &str, votes: u64| PollAnswer {
            id: id.to_owned(),
            text: id.to_owned(),
            votes,
        };
        let poll = Poll {
            question: "Lunch?".to_owned(),
            kind: PollKind::Disclosed,
            max_selections: 1,
            answers: vec![answer("a", 1), answer("b", 1), answer("c", 0)],
            total_votes: 2,
            own_votes: vec!["a".to_owned()],
            ended: false,
            edited: false,
        };
        let row = item_with_id("p", "@alice:x", None, TimelineContent::Poll(poll.clone()));
        let (mut state, key) = poll_state(&[row]);
        let _ = state.update(vote(&key, &["c"]));
        let moved = poll::shown_counts(&poll, state.votes.get(&key));
        assert_eq!(moved, (vec![0, 1, 1], 2));

        let request = state
            .votes
            .get(&key)
            .map(|v| v.request)
            .expect("a pending vote");
        let _ = state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert!(state.votes.is_empty());
        let restored = poll::shown_counts(&poll, state.votes.get(&key));
        assert_eq!(restored, (vec![1, 1, 0], 2));
    }

    #[test]
    fn local_echo_poll_takes_no_vote() {
        let (mut state, _) = poll_state(&[poll_row(&[])]);
        let local = EventKey::Local("txn-1".to_owned());
        let _ = state.update(vote(&local, &["a"]));
        assert!(votes_of(&mut state).is_empty());
        assert!(state.votes.is_empty());
    }

    #[test]
    fn set_voice_shows_progress_only_for_its_key() {
        let playing = VoiceProgress {
            playing: true,
            position_ms: 15_000,
            duration_ms: None,
        };
        let mut state = State::default();
        let voice = EventKey::Remote(EventId::from("$voice"));
        let other = EventKey::Remote(EventId::from("$other"));
        state.set_voice(Some((voice.clone(), playing)));
        assert_eq!(state.voice_progress(&voice), Some(playing));
        assert_eq!(state.voice_progress(&other), None);
        state.set_voice(None);
        assert_eq!(state.voice_progress(&voice), None);
    }

    #[test]
    fn vote_before_the_room_is_known_takes_no_vote() {
        let (mut state, key) = poll_state(&[poll_row(&[])]);
        state.room = None;
        let _ = state.update(vote(&key, &["a"]));
        assert!(votes_of(&mut state).is_empty());
        assert!(state.votes.is_empty());
    }

    #[test]
    fn pending_redaction_veil_is_the_canvas_half_transparent() {
        let canvas = iced::Color {
            r: 0.1,
            g: 0.2,
            b: 0.3,
            a: 1.0,
        };
        let veil = pending_veil(canvas);
        assert_eq!((veil.r, veil.g, veil.b), (0.1, 0.2, 0.3));
        assert_eq!(veil.a, PENDING_REDACTION_VEIL);
        assert!(veil.a > 0.0 && veil.a < 1.0);
    }
}
