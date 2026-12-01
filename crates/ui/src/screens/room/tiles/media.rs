//! Pictures of the messages: the image, the sticker and the video thumbnail. Each one has an
//! image view, made by the first sync that sees its message. The file is asked from the core
//! once per message; the answer with the bytes is decoded by the image view.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use iced::Task;
use iced::widget::image::Handle;
use lattice_core::api::media::{MediaRef, ThumbnailSize};
use lattice_core::api::timeline::{
    ImagePack, MessageKind, TimelineContent, TimelineItem, TimelineItemId, TimelineItemKind,
};
use lattice_core::api::{Command, MediaCmd, MediaEvt, MxcUri, RequestId};

use super::Message;
use crate::widgets::media::image::{ImageView, Message as ImageMessage, decode_first_frame};
use crate::widgets::media::video_player::{ControlMessage, SharedPlayer, VideoPlayer, VideoSource};

/// Most videos played inline at once: the first ones on screen, in timeline order.
const MAX_INLINE_VIDEOS: usize = 2;

/// Largest side of a picture in the timeline, in logical pixels.
const MAX_FRAME: (f32, f32) = (360.0, 360.0);

/// The size asked from the core for a picture: the server may answer with another size.
const THUMBNAIL: ThumbnailSize = ThumbnailSize {
    width: 800,
    height: 600,
    crop: false,
};

/// Decoded pixels kept for the pictures that are not on screen (64 MiB, about 34 pictures of
/// 800 x 600). Over it, the pictures seen longest ago are dropped and decoded again from the disk
/// cache when they come back near the screen. The pictures on screen (with the rows around them)
/// never count. Without the bound a room of 120 photos held 300 MB for as long as it was open.
const MAX_OFFSCREEN_BYTES: usize = 64 * 1024 * 1024;

/// The pictures of the timeline, by message, and the fetches in flight.
#[derive(Default)]
pub struct Media {
    views: HashMap<TimelineItemId, ImageView>,
    /// What to fetch again for each picture, once its pixels were dropped.
    sources: HashMap<TimelineItemId, (MediaRef, bool)>,
    /// The pictures whose pixels were dropped, and not asked again yet.
    evicted: HashSet<TimelineItemId>,
    /// The blurred pictures among the rows on screen: not drawn, so not in `on_screen`, but their
    /// pixels stay while the rows are in view (the user may reveal one).
    blurred_in_view: HashSet<TimelineItemId>,
    /// When each picture was last on screen: the value of `clock` then.
    seen: HashMap<TimelineItemId, u64>,
    /// Counts the changes of `on_screen`.
    clock: u64,
    /// The bound on the pixels of the pictures off screen, [`MAX_OFFSCREEN_BYTES`] when `None`.
    max_offscreen: Option<usize>,
    /// The message each fetch in flight is for.
    requests: HashMap<RequestId, TimelineItemId>,
    /// Whether the animated pictures on screen play without a hover (the AUTOPLAY_GIFS setting).
    autoplay: bool,
    /// The messages whose rows are on screen.
    on_screen: HashSet<TimelineItemId>,
    /// Whether the videos on screen play inline (the AUTOPLAY_VIDEO setting, with the `video`
    /// feature).
    autoplay_video: bool,
    /// The videos of the timeline, in order, with the full file of each.
    videos: Vec<(TimelineItemId, MediaRef)>,
    /// The videos played inline: at most [`MAX_INLINE_VIDEOS`], the ones on screen.
    inline: HashMap<TimelineItemId, Inline>,
}

/// The state of a video played inline.
enum Inline {
    /// The full file is fetched under this request.
    Fetching(RequestId),
    /// The player is opening off the UI thread.
    Opening,
    /// Playing, muted and looping: the player and its last frame.
    Playing {
        player: Box<VideoPlayer>,
        frame: Option<Handle>,
    },
}

// The views hold decoded pictures and the players hold streams: only their count is printed.
impl std::fmt::Debug for Media {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Media")
            .field("views", &self.views.len())
            .field("requests", &self.requests.len())
            .field("inline", &self.inline.len())
            .finish()
    }
}

/// The content of a cache file, for a message. Only its length is printed.
#[derive(Clone)]
pub struct Bytes(pub Vec<u8>);

impl std::fmt::Debug for Bytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Bytes({})", self.0.len())
    }
}

/// What a message needs from the core for its picture.
struct Need<'a> {
    /// The declared size in pixels, when the event has both sides.
    declared: Option<(u32, u32)>,
    blurhash: Option<&'a str>,
    /// What to download.
    source: MediaRef,
    /// Whether the core is asked to scale `source` down to [`THUMBNAIL`]. Only the full image
    /// and the sticker are scaled: a sender's thumbnail or a video poster is already small.
    resize: bool,
}

impl Media {
    /// Makes the views of the new pictures and returns the fetches to queue: one per picture,
    /// the first time its message is seen. Views of the messages that are gone are dropped.
    pub fn sync(&mut self, items: &[TimelineItem]) -> Vec<Command> {
        let live: HashSet<&TimelineItemId> = items.iter().map(|item| &item.id).collect();
        self.views.retain(|id, _| live.contains(id));
        self.sources.retain(|id, _| live.contains(id));
        self.evicted.retain(|id| live.contains(id));
        self.seen.retain(|id, _| live.contains(id));
        self.requests.retain(|_, id| live.contains(id));
        self.videos = items.iter().filter_map(video_of).collect();
        self.fetch_new(items)
    }

    /// Like [`Media::sync`] for `items` that only grew at the end: `added` are the new rows.
    /// Nothing is gone, so only the new rows are read.
    pub fn append(&mut self, added: &[TimelineItem]) -> Vec<Command> {
        self.videos.extend(added.iter().filter_map(video_of));
        self.fetch_new(added)
    }

    /// Makes the views of the pictures of `items` that have none, with their fetches.
    fn fetch_new(&mut self, items: &[TimelineItem]) -> Vec<Command> {
        let mut commands = Vec::new();
        for item in items {
            if self.views.contains_key(&item.id) {
                continue;
            }
            let Some(need) = need_of(item) else {
                continue;
            };
            let view = ImageView::new(need.declared, MAX_FRAME, None);
            let view = match need.blurhash {
                Some(hash) => view.with_blurhash(hash),
                None => view,
            };
            self.views.insert(item.id.clone(), view);
            self.sources
                .insert(item.id.clone(), (need.source.clone(), need.resize));
            commands.push(self.fetch(item.id.clone(), need.source, need.resize));
        }
        commands
    }

    /// The fetch of the file of message `id`, answered by a media event for the new request.
    fn fetch(&mut self, id: TimelineItemId, source: MediaRef, resize: bool) -> Command {
        let request = RequestId::next();
        self.requests.insert(request, id);
        Command::Media(MediaCmd::Fetch {
            request,
            source,
            thumbnail: resize.then_some(THUMBNAIL),
        })
    }

    /// Whether the row of `id` is in view, drawn or blurred.
    fn in_view(&self, id: &TimelineItemId) -> bool {
        self.on_screen.contains(id) || self.blurred_in_view.contains(id)
    }

    /// Asks again for the pictures whose pixels were dropped and are back on screen (or in the
    /// rows around it). The file comes from the disk cache of the core.
    pub fn reload(&mut self) -> Vec<Command> {
        if self.evicted.is_empty() {
            return Vec::new();
        }
        let back: Vec<TimelineItemId> = self
            .evicted
            .iter()
            .filter(|id| self.in_view(id))
            .cloned()
            .collect();
        let mut commands = Vec::new();
        for id in back {
            self.evicted.remove(&id);
            if let Some((source, resize)) = self.sources.get(&id).cloned() {
                commands.push(self.fetch(id, source, resize));
            }
        }
        commands
    }

    /// Drops the pixels of the pictures off screen, the ones seen longest ago first, until the
    /// rest fits in the bound.
    fn evict_off_screen(&mut self) {
        let budget = self.max_offscreen.unwrap_or(MAX_OFFSCREEN_BYTES);
        let mut total = 0usize;
        for (id, view) in &self.views {
            if !self.in_view(id) {
                total = total.saturating_add(view.decoded_bytes());
            }
        }
        if total <= budget {
            return;
        }
        let mut candidates: Vec<(u64, TimelineItemId)> = self
            .views
            .iter()
            .filter(|(id, view)| !self.in_view(id) && view.decoded_bytes() > 0)
            .map(|(id, _)| (self.seen.get(id).copied().unwrap_or(0), id.clone()))
            .collect();
        candidates.sort_unstable_by_key(|(seen, _)| *seen);
        for (_, id) in candidates {
            if total <= budget {
                break;
            }
            if let Some(view) = self.views.get_mut(&id) {
                let bytes = view.decoded_bytes();
                if view.evict() {
                    total = total.saturating_sub(bytes);
                    self.evicted.insert(id);
                }
            }
        }
    }

    /// Applies a media event: the bytes of a fetch are decoded. The answer of an unknown
    /// request is ignored.
    pub fn on_evt(&mut self, event: &MediaEvt) -> Task<Message> {
        match event {
            MediaEvt::FetchedBytes { request, bytes } => {
                if let Some(id) = self.inline_fetch(request) {
                    return self.open_inline(id, VideoSource::Bytes(Arc::from(bytes.clone())));
                }
                let Some(id) = self.requests.remove(request) else {
                    return Task::none();
                };
                self.decode(id, bytes.clone())
            }
            // Unencrypted media is in the disk cache: read off the UI thread, then decoded.
            MediaEvt::Fetched { request, path } => {
                if let Some(id) = self.inline_fetch(request) {
                    return self.open_inline(id, VideoSource::File(path.clone()));
                }
                let Some(id) = self.requests.remove(request) else {
                    return Task::none();
                };
                let path = path.clone();
                Task::perform(
                    async move { tokio::fs::read(path).await.unwrap_or_default() },
                    move |bytes| Message::FileRead(id.clone(), Bytes(bytes)),
                )
            }
            _ => Task::none(),
        }
    }

    /// A fetch failed: its picture shows the failed frame.
    pub fn on_error(&mut self, request: &RequestId) -> Task<Message> {
        if let Some(id) = self.inline_fetch(request) {
            // The video is not played: its poster stays.
            self.inline.remove(&id);
            return Task::none();
        }
        match self.requests.remove(request) {
            Some(id) => self.decode(id, Vec::new()),
            None => Task::none(),
        }
    }

    /// Applies the answer of a decode.
    pub fn update(&mut self, id: &TimelineItemId, message: ImageMessage) {
        if let Some(view) = self.views.get_mut(id) {
            view.update(message);
            self.evict_off_screen();
        }
    }

    /// Sets whether the animated pictures on screen play without a hover. The motion is
    /// brought in line with [`Media::set_motion`].
    pub fn set_autoplay(&mut self, autoplay: bool) {
        self.autoplay = autoplay;
    }

    /// Sets whether the videos on screen play inline. The owner then calls
    /// [`Media::sync_inline`].
    pub fn set_autoplay_video(&mut self, autoplay: bool) {
        self.autoplay_video = autoplay;
    }

    /// Sets the messages whose rows are on screen. The motion is brought in line with
    /// [`Media::set_motion`]; the inline videos with [`Media::sync_inline`]. The pictures on
    /// screen that still load get their blur at the size of the frame.
    pub fn set_on_screen(&mut self, on_screen: HashSet<TimelineItemId>) {
        self.clock += 1;
        self.on_screen = on_screen;
        for id in &self.on_screen {
            if let Some(view) = self.views.get_mut(id) {
                view.ensure_sized();
            }
        }
        for id in self.on_screen.iter().chain(&self.blurred_in_view) {
            if self.views.contains_key(id) {
                self.seen.insert(id.clone(), self.clock);
            }
        }
        self.evict_off_screen();
    }

    /// Sets the blurred pictures among the rows on screen, before [`Media::set_on_screen`].
    pub fn set_blurred_in_view(&mut self, blurred: HashSet<TimelineItemId>) {
        self.blurred_in_view = blurred;
    }

    /// Brings the inline videos in line with the screen. The first [`MAX_INLINE_VIDEOS`] videos
    /// on screen play inline, muted and looping, when AUTOPLAY_VIDEO is on and the `video`
    /// feature is built. The others stop, and the new ones are fetched: one fetch per video.
    pub fn sync_inline(&mut self) -> Vec<Command> {
        let wanted: Vec<(TimelineItemId, MediaRef)> =
            if cfg!(feature = "video") && self.autoplay_video {
                self.videos
                    .iter()
                    .filter(|(id, _)| self.on_screen.contains(id))
                    .take(MAX_INLINE_VIDEOS)
                    .cloned()
                    .collect()
            } else {
                Vec::new()
            };
        let stopped: Vec<TimelineItemId> = self
            .inline
            .keys()
            .filter(|id| !wanted.iter().any(|(wanted, _)| wanted == *id))
            .cloned()
            .collect();
        for id in stopped {
            if let Some(state) = self.inline.remove(&id) {
                stop(state);
            }
        }
        let mut commands = Vec::new();
        for (id, source) in wanted {
            if self.inline.contains_key(&id) {
                continue;
            }
            let request = RequestId::next();
            self.inline.insert(id, Inline::Fetching(request));
            commands.push(Command::Media(MediaCmd::Fetch {
                request,
                source,
                thumbnail: None,
            }));
        }
        commands
    }

    /// Applies the opening of an inline video: its player plays muted and looping. A player that
    /// is no longer wanted (it left the screen while it opened) is stopped.
    pub fn inline_opened(&mut self, id: &TimelineItemId, result: Result<SharedPlayer, String>) {
        if let Err(error) = &result {
            tracing::warn!(%error, "inline video could not be opened");
        }
        let player = result.ok().and_then(|shared| shared.take());
        let Some(Inline::Opening) = self.inline.get(id) else {
            if let Some(player) = player {
                drop_off_thread(Box::new(player));
            }
            return;
        };
        let Some(mut player) = player else {
            self.inline.remove(id);
            return;
        };
        if !player.status().muted {
            player.apply(ControlMessage::ToggleMute);
        }
        player.apply(ControlMessage::TogglePlay);
        self.inline.insert(
            id.clone(),
            Inline::Playing {
                player: Box::new(player),
                frame: None,
            },
        );
    }

    /// Stops every inline video: the owner calls it before it drops the pictures.
    pub fn stop_inline(&mut self) {
        for (_, state) in self.inline.drain() {
            stop(state);
        }
    }

    /// The current frame of the video of message `id`, while it plays inline.
    pub fn frame(&self, id: &TimelineItemId) -> Option<&Handle> {
        match self.inline.get(id) {
            Some(Inline::Playing { frame, .. }) => frame.as_ref(),
            _ => None,
        }
    }

    /// The message whose inline video is fetched under `request`, if any.
    fn inline_fetch(&self, request: &RequestId) -> Option<TimelineItemId> {
        self.inline.iter().find_map(|(id, state)| match state {
            Inline::Fetching(pending) if pending == request => Some(id.clone()),
            _ => None,
        })
    }

    /// Opens the fetched file of the inline video `id` off the UI thread: the answer is
    /// [`Message::InlineOpened`].
    fn open_inline(&mut self, id: TimelineItemId, source: VideoSource) -> Task<Message> {
        self.inline.insert(id.clone(), Inline::Opening);
        Task::perform(
            async move {
                match tokio::task::spawn_blocking(move || VideoPlayer::open(source)).await {
                    Ok(result) => result,
                    Err(error) => Err(error.to_string()),
                }
            },
            move |result| Message::InlineOpened(id.clone(), result.map(SharedPlayer::new)),
        )
    }

    /// Brings the motion of every picture in line: an animation plays while the pointer is on
    /// its message, and, with autoplay, while its message is on screen. A view that starts
    /// playing begins at its first frame. The others show their first frame.
    pub fn set_motion(&mut self, hovered: Option<&TimelineItemId>) {
        for (id, view) in self.views.iter_mut() {
            let play = hovered == Some(id) || (self.autoplay && self.on_screen.contains(id));
            if play && !view.is_visible() {
                view.restart();
            }
            view.set_visible(play);
        }
    }

    /// Whether an animation moves now, or an inline video plays: the frame clock of the timeline
    /// is wanted.
    pub fn wants_ticks(&self) -> bool {
        self.views.values().any(ImageView::wants_ticks)
            || self
                .inline
                .values()
                .any(|state| matches!(state, Inline::Playing { .. }))
    }

    /// Moves the animations on by `elapsed`, and reads the inline videos: a video that ended
    /// plays again, a video that failed stops. Returns whether a frame changed.
    pub fn tick(&mut self, elapsed: Duration) -> bool {
        let mut changed = false;
        for view in self.views.values_mut() {
            changed |= view.tick(elapsed);
        }
        let mut failed = Vec::new();
        for (id, state) in self.inline.iter_mut() {
            let Inline::Playing { player, frame } = state else {
                continue;
            };
            let status = player.status();
            if player.error().is_some() {
                failed.push(id.clone());
                continue;
            }
            if status.ended {
                player.apply(ControlMessage::TogglePlay);
            }
            if let Some(handle) = player.frame() {
                *frame = Some(handle);
                changed = true;
            }
        }
        for id in failed {
            if let Some(state) = self.inline.remove(&id) {
                stop(state);
            }
        }
        changed
    }

    /// The image view of message `id`, when it has a picture.
    pub fn view(&self, id: &TimelineItemId) -> Option<&ImageView> {
        self.views.get(id)
    }

    /// Starts the decode of `bytes` for message `id`. An empty `bytes` gives the failed frame.
    pub fn decode(&mut self, id: TimelineItemId, bytes: Vec<u8>) -> Task<Message> {
        let Some(view) = self.views.get_mut(&id) else {
            return Task::none();
        };
        let key = id.clone();
        view.start(Arc::new(bytes))
            .map(move |message| Message::Image(key.clone(), message))
    }

    /// The number of views and of fetches in flight.
    #[cfg(test)]
    pub fn counts(&self) -> (usize, usize) {
        (self.views.len(), self.requests.len())
    }
}

/// What the picture of a row needs, when it has one. A video without a poster has none: its
/// row is drawn as a file.
fn need_of(item: &TimelineItem) -> Option<Need<'_>> {
    let TimelineItemKind::Event(event) = &item.kind else {
        return None;
    };
    match &event.content {
        TimelineContent::Message(message) => match &message.kind {
            MessageKind::Image(info) => Some(match &info.thumbnail {
                Some(thumbnail) => Need {
                    declared: declared(info.width, info.height),
                    blurhash: info.blurhash.as_deref(),
                    source: thumbnail.clone(),
                    resize: false,
                },
                None => Need {
                    declared: declared(info.width, info.height),
                    blurhash: info.blurhash.as_deref(),
                    source: info.source.clone(),
                    resize: true,
                },
            }),
            MessageKind::Video(info) => Some(Need {
                declared: declared(info.width, info.height),
                blurhash: info.blurhash.as_deref(),
                source: info.thumbnail.clone()?,
                resize: false,
            }),
            _ => None,
        },
        TimelineContent::Sticker { source, .. } => Some(Need {
            declared: None,
            blurhash: None,
            source: source.clone(),
            resize: true,
        }),
        _ => None,
    }
}

/// The declared size, when both sides are known.
fn declared(width: Option<u32>, height: Option<u32>) -> Option<(u32, u32)> {
    Some((width?, height?))
}

/// The full file of a video message, which is what an inline player plays.
fn video_of(item: &TimelineItem) -> Option<(TimelineItemId, MediaRef)> {
    let TimelineItemKind::Event(event) = &item.kind else {
        return None;
    };
    match &event.content {
        TimelineContent::Message(message) => match &message.kind {
            MessageKind::Video(info) => Some((item.id.clone(), info.file.source.clone())),
            _ => None,
        },
        _ => None,
    }
}

/// Stops an inline video. A playing player is dropped off the UI thread.
fn stop(state: Inline) {
    if let Inline::Playing { player, .. } = state {
        drop_off_thread(player);
    }
}

/// Drops a player off the UI thread: dropping a playing player can block.
fn drop_off_thread(player: Box<VideoPlayer>) {
    std::thread::spawn(move || drop(player));
}

/// Most custom emoji kept at once. The oldest one is dropped to make room, and asked again if it
/// is needed again.
const MAX_EMOJI: usize = 256;

/// The size asked for a custom emoji: a square thumbnail, big enough for the largest emoji-only
/// message on a high density screen.
const EMOJI_THUMBNAIL: ThumbnailSize = ThumbnailSize {
    width: 96,
    height: 96,
    crop: true,
};

/// The messages of the [`Emoji`] cache: the owner maps them into its own message type and feeds
/// them back to [`Emoji::update`].
#[derive(Debug, Clone)]
pub enum EmojiMsg {
    /// The cache file of an emoji was read (empty when it could not be read), by URI.
    File(String, Bytes),
    /// The first frame of an emoji was decoded (`None` when it did not decode), by URI.
    Decoded(String, Option<Handle>),
}

/// What a custom emoji is drawn with: its image once decoded, and its `:shortcode:` text when the
/// room's packs name it. The text stands in while the image loads, and when it failed.
#[derive(Clone, Debug, Default)]
pub struct Custom {
    /// The decoded image.
    pub image: Option<Handle>,
    /// The `:shortcode:` text, when a pack names the emoji.
    pub name: Option<String>,
}

/// The custom emoji of the screen, by `mxc://` URI: the image each one is drawn with, once its
/// thumbnail is decoded. Each URI is asked from the core once while it is kept. The cache is
/// bounded by [`MAX_EMOJI`].
#[derive(Default)]
pub struct Emoji {
    slots: HashMap<String, Slot>,
    /// The shortcode of each custom emoji the room's packs name, by `mxc://` URI.
    names: HashMap<String, String>,
    /// The URIs in the order they were asked: the oldest goes first when the cache is full.
    order: VecDeque<String>,
    /// The URI each fetch in flight is for.
    requests: HashMap<RequestId, String>,
}

/// The state of one custom emoji.
enum Slot {
    /// Asked from the core, not answered yet: drawn as its `:name:` text.
    Loading,
    /// Decoded: drawn as its image.
    Ready(Handle),
    /// The fetch or the decode failed: drawn as its `:name:` text, and not asked again.
    Failed,
}

// The slots hold decoded pictures: only their count is printed.
impl std::fmt::Debug for Emoji {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Emoji")
            .field("slots", &self.slots.len())
            .field("requests", &self.requests.len())
            .finish()
    }
}

impl Emoji {
    /// The image of the custom emoji `mxc`, once it is decoded.
    pub fn image(&self, mxc: &str) -> Option<Handle> {
        match self.slots.get(mxc) {
            Some(Slot::Ready(handle)) => Some(handle.clone()),
            _ => None,
        }
    }

    /// What the custom emoji `mxc` is drawn with: its image, and its `:shortcode:` when a pack
    /// names it.
    pub fn custom(&self, mxc: &str) -> Custom {
        Custom {
            image: self.image(mxc),
            name: self
                .names
                .get(mxc)
                .map(|shortcode| format!(":{shortcode}:")),
        }
    }

    /// Keeps the shortcodes of the emoji of `packs`, which replace the names of the room before.
    pub fn set_names(&mut self, packs: &[ImagePack]) {
        self.names = packs
            .iter()
            .flat_map(|pack| pack.emoticons.iter())
            .map(|emoticon| (emoticon.mxc.as_str().to_owned(), emoticon.shortcode.clone()))
            .collect();
    }

    /// Asks the core for the emoji of `uris` that are not in the cache yet: one fetch per URI,
    /// and the oldest emoji are dropped to make room. A URI that is not `mxc://` is not asked.
    pub fn want(&mut self, uris: impl IntoIterator<Item = String>) -> Vec<Command> {
        let mut commands = Vec::new();
        for uri in uris {
            if !uri.starts_with("mxc://") || self.slots.contains_key(&uri) {
                continue;
            }
            if self.slots.len() >= MAX_EMOJI
                && let Some(oldest) = self.order.pop_front()
            {
                self.slots.remove(&oldest);
            }
            let request = RequestId::next();
            commands.push(Command::Media(MediaCmd::Fetch {
                request,
                source: MediaRef::plain(MxcUri::from(uri.as_str())),
                thumbnail: Some(EMOJI_THUMBNAIL),
            }));
            self.requests.insert(request, uri.clone());
            self.slots.insert(uri.clone(), Slot::Loading);
            self.order.push_back(uri);
        }
        commands
    }

    /// Applies a media event: the bytes of an emoji fetch are read, then decoded. The answer of
    /// an unknown request is ignored. The owner feeds the returned task's messages to
    /// [`Emoji::update`].
    pub fn on_evt(&mut self, event: &MediaEvt) -> Task<EmojiMsg> {
        match event {
            MediaEvt::FetchedBytes { request, bytes } => match self.requests.remove(request) {
                Some(uri) => self.decode(uri, bytes.clone()),
                None => Task::none(),
            },
            MediaEvt::Fetched { request, path } => match self.requests.remove(request) {
                Some(uri) => {
                    let path = path.clone();
                    Task::perform(
                        async move { tokio::fs::read(path).await.unwrap_or_default() },
                        move |bytes| EmojiMsg::File(uri, Bytes(bytes)),
                    )
                }
                None => Task::none(),
            },
            _ => Task::none(),
        }
    }

    /// Applies one of the messages of the tasks of [`Emoji::on_evt`].
    pub fn update(&mut self, msg: EmojiMsg) -> Task<EmojiMsg> {
        match msg {
            EmojiMsg::File(uri, bytes) => self.decode(uri, bytes.0),
            EmojiMsg::Decoded(uri, handle) => {
                self.loaded(&uri, handle);
                Task::none()
            }
        }
    }

    /// A fetch failed: the emoji is drawn as its text, and not asked again.
    pub fn on_error(&mut self, request: &RequestId) {
        if let Some(uri) = self.requests.remove(request)
            && let Some(slot) = self.slots.get_mut(&uri)
        {
            *slot = Slot::Failed;
        }
    }

    /// Starts the decode of `bytes` for the emoji `uri`, unless it was dropped from the cache.
    fn decode(&mut self, uri: String, bytes: Vec<u8>) -> Task<EmojiMsg> {
        if !matches!(self.slots.get(&uri), Some(Slot::Loading)) {
            return Task::none();
        }
        Task::perform(decode_in_background(bytes), move |handle| {
            EmojiMsg::Decoded(uri, handle)
        })
    }

    /// Stores the decoded emoji `uri`: a `None` is a failed decode.
    fn loaded(&mut self, uri: &str, handle: Option<Handle>) {
        if let Some(slot) = self.slots.get_mut(uri)
            && matches!(slot, Slot::Loading)
        {
            *slot = handle.map_or(Slot::Failed, Slot::Ready);
        }
    }
}

/// The first frame of a custom emoji, decoded on the blocking pool. `None` when it does not
/// decode.
async fn decode_in_background(bytes: Vec<u8>) -> Option<Handle> {
    tokio::task::spawn_blocking(move || decode_first_frame(&bytes))
        .await
        .ok()
        .flatten()
}

#[cfg(test)]
mod tests {
    use lattice_core::api::timeline::{FileInfo, ImageInfo, MessageContent, VideoInfo};

    use super::*;

    fn uris(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| format!("mxc://h/{name}")).collect()
    }

    fn pixel() -> Handle {
        Handle::from_rgba(1, 1, vec![0, 0, 0, 255])
    }

    #[test]
    fn each_emoji_is_asked_once_while_it_is_kept() {
        let mut emoji = Emoji::default();
        assert_eq!(emoji.want(uris(&["a", "b", "a"])).len(), 2);
        assert!(emoji.want(uris(&["a", "b"])).is_empty());
    }

    #[test]
    fn an_emoji_is_fetched_as_a_thumbnail_of_its_plain_mxc() {
        let mut emoji = Emoji::default();
        let commands = emoji.want(uris(&["a"]));
        let [
            Command::Media(MediaCmd::Fetch {
                source, thumbnail, ..
            }),
        ] = commands.as_slice()
        else {
            panic!("one fetch expected");
        };
        assert_eq!(source, &MediaRef::plain(MxcUri::from("mxc://h/a")));
        assert_eq!(*thumbnail, Some(EMOJI_THUMBNAIL));
    }

    #[test]
    fn a_uri_that_is_not_mxc_is_not_asked() {
        let mut emoji = Emoji::default();
        assert!(emoji.want(vec!["https://h/a".to_owned()]).is_empty());
    }

    #[test]
    fn the_cache_is_bounded_and_drops_the_oldest() {
        let mut emoji = Emoji::default();
        let names: Vec<String> = (0..MAX_EMOJI + 10)
            .map(|n| format!("mxc://h/{n}"))
            .collect();
        assert_eq!(emoji.want(names.clone()).len(), MAX_EMOJI + 10);
        assert_eq!(emoji.slots.len(), MAX_EMOJI);
        assert!(!emoji.slots.contains_key(&names[0]));
        assert!(emoji.slots.contains_key(&names[MAX_EMOJI + 9]));
        assert_eq!(emoji.order.len(), MAX_EMOJI);
    }

    #[test]
    fn a_decoded_emoji_is_its_image_and_a_failed_one_is_not_asked_again() {
        let mut emoji = Emoji::default();
        emoji.want(uris(&["ok", "bad"]));
        emoji.loaded("mxc://h/ok", Some(pixel()));
        emoji.loaded("mxc://h/bad", None);
        assert!(emoji.image("mxc://h/ok").is_some());
        assert!(emoji.image("mxc://h/bad").is_none());
        assert!(emoji.want(uris(&["ok", "bad"])).is_empty());
    }

    #[test]
    fn a_custom_emoji_is_named_by_its_pack_shortcode_while_it_is_not_loaded() {
        let mut emoji = Emoji::default();
        emoji.set_names(&[ImagePack {
            id: "user".to_owned(),
            name: "Zorbs".to_owned(),
            avatar: None,
            emoticons: vec![lattice_core::api::timeline::Emoticon {
                shortcode: "zorb".to_owned(),
                mxc: MxcUri::from("mxc://h/zorb"),
                body: None,
            }],
        }]);
        let named = emoji.custom("mxc://h/zorb");
        assert!(named.image.is_none());
        assert_eq!(named.name.as_deref(), Some(":zorb:"));
        assert!(emoji.custom("mxc://h/other").name.is_none());
        emoji.set_names(&[]);
        assert!(emoji.custom("mxc://h/zorb").name.is_none());
    }

    #[test]
    fn a_failed_fetch_leaves_the_text_of_the_emoji() {
        let mut emoji = Emoji::default();
        let commands = emoji.want(uris(&["a"]));
        let [Command::Media(MediaCmd::Fetch { request, .. })] = commands.as_slice() else {
            panic!("one fetch expected");
        };
        emoji.on_error(request);
        assert!(emoji.image("mxc://h/a").is_none());
        assert!(emoji.want(uris(&["a"])).is_empty());
    }

    #[test]
    fn the_owner_feeds_back_the_decoded_answer_through_update() {
        let mut emoji = Emoji::default();
        emoji.want(uris(&["a"]));
        let _ = emoji.update(EmojiMsg::Decoded("mxc://h/a".to_owned(), Some(pixel())));
        assert!(emoji.image("mxc://h/a").is_some());
    }

    #[test]
    fn an_answer_for_an_evicted_emoji_is_dropped() {
        let mut emoji = Emoji::default();
        emoji.want(uris(&["a"]));
        emoji.slots.clear();
        emoji.order.clear();
        emoji.loaded("mxc://h/a", Some(pixel()));
        assert!(emoji.image("mxc://h/a").is_none());
    }

    /// An image message `id`, with a declared size and no thumbnail.
    fn image_item(id: &str) -> TimelineItem {
        super::super::testing::item_with_id(
            id,
            "@alice:x",
            Some("Alice"),
            TimelineContent::Message(MessageContent {
                body: "loop.gif".to_owned(),
                formatted_html: None,
                kind: MessageKind::Image(ImageInfo {
                    source: MediaRef {
                        uri: MxcUri::from("mxc://h/loop"),
                        source_json: "{}".to_owned(),
                    },
                    thumbnail: None,
                    width: Some(4),
                    height: Some(4),
                    blurhash: None,
                    mimetype: None,
                }),
            }),
        )
    }

    /// A GIF of three frames of 100 ms.
    fn animated() -> Vec<u8> {
        use image::codecs::gif::GifEncoder;
        use image::{Delay, Frame, Rgba, RgbaImage};
        let frames = (0u8..3).map(|shade| {
            let pixels = RgbaImage::from_pixel(2, 2, Rgba([shade * 40, 0, 255, 255]));
            Frame::from_parts(pixels, 0, 0, Delay::from_numer_denom_ms(100, 1))
        });
        let mut out = Vec::new();
        GifEncoder::new(&mut out)
            .encode_frames(frames)
            .expect("a GIF of generated frames");
        out
    }

    /// A media with two animated pictures, `first` and `second`, both decoded.
    fn two_animations(first: &TimelineItem, second: &TimelineItem) -> Media {
        let mut media = Media::default();
        media.sync(&[first.clone(), second.clone()]);
        for item in [first, second] {
            let view = media.views.get_mut(&item.id).expect("a view per picture");
            view.load(&animated());
        }
        media
    }

    /// A media of the pictures `ids`, none decoded yet, with the bound at `budget`.
    fn pictures(ids: &[&str], budget: usize) -> (Media, Vec<TimelineItem>) {
        let items: Vec<TimelineItem> = ids.iter().map(|id| image_item(id)).collect();
        let mut media = Media {
            max_offscreen: Some(budget),
            ..Media::default()
        };
        media.sync(&items);
        (media, items)
    }

    /// Decodes the picture `id` (48 bytes) as the answer of a fetch would.
    fn decode_now(media: &mut Media, id: &TimelineItemId) {
        media.views.get_mut(id).expect("a view").load(&animated());
    }

    /// Three pictures `a`, `b`, `c` of 48 bytes under a bound of 60: `a` and `b` were on screen
    /// in turn, then `c`, which pushed the off-screen pixels over the bound.
    fn three_seen_in_turn() -> (Media, Vec<TimelineItemId>) {
        let (mut media, items) = pictures(&["a", "b", "c"], 60);
        let ids: Vec<TimelineItemId> = items.iter().map(|item| item.id.clone()).collect();
        for id in &ids {
            decode_now(&mut media, id);
            media.set_on_screen(HashSet::from([id.clone()]));
        }
        (media, ids)
    }

    #[test]
    fn pictures_off_screen_over_the_bound_are_dropped_oldest_first() {
        let (media, ids) = three_seen_in_turn();
        let [a, b, c] = [&ids[0], &ids[1], &ids[2]];
        assert_eq!(
            media.views[a].decoded_bytes(),
            0,
            "seen longest ago: dropped"
        );
        assert_eq!(
            media.views[a].status(),
            crate::widgets::media::image::Status::Loading
        );
        assert_eq!(media.views[b].decoded_bytes(), 48, "the next one fits");
        assert_eq!(media.views[c].decoded_bytes(), 48, "on screen: kept");
    }

    #[test]
    fn a_dropped_picture_is_fetched_again_when_it_comes_back() {
        let (mut media, ids) = three_seen_in_turn();
        assert!(media.reload().is_empty(), "nothing dropped is on screen");
        media.requests.clear();
        media.set_on_screen(HashSet::from([ids[0].clone()]));
        let commands = media.reload();
        let [
            Command::Media(MediaCmd::Fetch {
                request, thumbnail, ..
            }),
        ] = commands.as_slice()
        else {
            panic!("one fetch, got {commands:?}");
        };
        assert!(thumbnail.is_some(), "the same size as the first fetch");
        assert_eq!(media.requests.get(request), Some(&ids[0]));
        assert!(media.reload().is_empty(), "asked once");
    }

    #[test]
    fn pictures_on_screen_are_kept_whatever_the_bound() {
        let (mut media, items) = pictures(&["a", "b"], 0);
        for item in &items {
            decode_now(&mut media, &item.id);
        }
        media.set_on_screen(HashSet::from([items[0].id.clone()]));
        assert_eq!(media.views[&items[0].id].decoded_bytes(), 48);
        assert_eq!(media.views[&items[1].id].decoded_bytes(), 0);
    }

    #[test]
    fn a_blurred_picture_in_view_keeps_its_pixels() {
        let (mut media, items) = pictures(&["a", "b"], 0);
        for item in &items {
            decode_now(&mut media, &item.id);
        }
        media.set_blurred_in_view(HashSet::from([items[0].id.clone()]));
        media.set_on_screen(HashSet::new());
        assert_eq!(
            media.views[&items[0].id].decoded_bytes(),
            48,
            "in view: kept"
        );
        assert_eq!(
            media.views[&items[1].id].decoded_bytes(),
            0,
            "out of view: dropped"
        );
    }

    #[test]
    fn a_picture_decoded_off_screen_over_the_bound_is_dropped_at_once() {
        let (mut media, items) = pictures(&["a"], 0);
        let id = items[0].id.clone();
        decode_now(&mut media, &id);
        assert_eq!(media.views[&id].decoded_bytes(), 48);
        media.evict_off_screen();
        assert_eq!(media.views[&id].decoded_bytes(), 0);
        assert!(
            media.evicted.contains(&id),
            "and asked again when it is back"
        );
    }

    #[test]
    fn a_hovered_animation_plays_and_the_others_wait() {
        let (first, second) = (image_item("a"), image_item("b"));
        let mut media = two_animations(&first, &second);
        assert!(!media.wants_ticks());
        media.set_motion(Some(&first.id));
        assert!(media.views[&first.id].is_visible());
        assert!(!media.views[&second.id].is_visible());
        assert!(media.wants_ticks(), "a hovered GIF wants the frame clock");
        media.set_motion(None);
        assert!(!media.wants_ticks(), "leaving the row stops it");
    }

    #[test]
    fn autoplay_plays_a_gif_on_screen_without_a_hover() {
        let (first, second) = (image_item("a"), image_item("b"));
        let mut media = two_animations(&first, &second);
        media.set_autoplay(false);
        media.set_on_screen(HashSet::from([first.id.clone()]));
        media.set_motion(None);
        assert!(!media.wants_ticks(), "autoplay is off: nothing moves");

        media.set_autoplay(true);
        media.set_motion(None);
        assert!(media.views[&first.id].is_visible(), "on screen: it plays");
        assert!(!media.views[&second.id].is_visible());
        assert!(media.wants_ticks());

        media.set_on_screen(HashSet::new());
        media.set_motion(None);
        assert!(!media.views[&first.id].is_visible(), "off screen: it waits");
        assert!(!media.wants_ticks());
    }

    #[test]
    fn a_tick_advances_the_playing_frame() {
        let first = image_item("a");
        let mut media = two_animations(&first, &image_item("b"));
        media.set_motion(Some(&first.id));
        let step = Duration::from_millis(100);
        assert!(
            !media.tick(step),
            "the first tick after playing starts the clock"
        );
        assert!(media.tick(step));
        assert_eq!(media.views[&first.id].frame_index(), 1);
        media.set_motion(None);
        assert!(!media.tick(step), "a paused GIF does not move");
        assert_eq!(
            media.views[&first.id].frame_index(),
            0,
            "and shows its first frame"
        );
    }

    /// A video message `id`: its poster is `mxc://h/poster`, its full file `mxc://h/clip`.
    fn video_item(id: &str) -> TimelineItem {
        super::super::testing::item_with_id(
            id,
            "@alice:x",
            Some("Alice"),
            TimelineContent::Message(MessageContent {
                body: "clip.mp4".to_owned(),
                formatted_html: None,
                kind: MessageKind::Video(VideoInfo {
                    file: FileInfo {
                        source: MediaRef {
                            uri: MxcUri::from("mxc://h/clip"),
                            source_json: "{}".to_owned(),
                        },
                        filename: None,
                        size: None,
                        mimetype: None,
                    },
                    thumbnail: Some(MediaRef {
                        uri: MxcUri::from("mxc://h/poster"),
                        source_json: "{}".to_owned(),
                    }),
                    width: Some(4),
                    height: Some(4),
                    blurhash: None,
                    duration_ms: None,
                }),
            }),
        )
    }

    #[test]
    fn inline_videos_wait_for_the_setting() {
        let video = video_item("v");
        let mut media = Media::default();
        media.sync(std::slice::from_ref(&video));
        media.set_on_screen(HashSet::from([video.id.clone()]));
        assert!(media.sync_inline().is_empty(), "AUTOPLAY_VIDEO is off");
        assert!(!media.wants_ticks());
    }

    #[test]
    fn an_on_screen_video_is_fetched_in_full_when_the_setting_is_on() {
        let (first, second, third) = (video_item("a"), video_item("b"), video_item("c"));
        let mut media = Media::default();
        media.sync(&[first.clone(), second.clone(), third.clone()]);
        media.set_autoplay_video(true);
        media.set_on_screen(HashSet::from([
            first.id.clone(),
            second.id.clone(),
            third.id.clone(),
        ]));
        let commands = media.sync_inline();
        if cfg!(feature = "video") {
            // At most two inline players, the first two in timeline order: two fetches of the
            // full file, not of the poster.
            assert_eq!(commands.len(), MAX_INLINE_VIDEOS);
            for command in &commands {
                let Command::Media(MediaCmd::Fetch {
                    source, thumbnail, ..
                }) = command
                else {
                    panic!("a fetch expected");
                };
                assert_eq!(source.uri, MxcUri::from("mxc://h/clip"));
                assert_eq!(*thumbnail, None);
            }
            assert!(
                media.sync_inline().is_empty(),
                "a video in flight is not asked again"
            );
        } else {
            assert!(commands.is_empty(), "no player without the video feature");
        }
    }

    #[test]
    fn leaving_the_screen_stops_an_inline_video() {
        let video = video_item("v");
        let mut media = Media::default();
        media.sync(std::slice::from_ref(&video));
        media.set_autoplay_video(true);
        media.set_on_screen(HashSet::from([video.id.clone()]));
        media
            .inline
            .insert(video.id.clone(), Inline::Fetching(RequestId::next()));
        media.set_on_screen(HashSet::new());
        assert!(media.sync_inline().is_empty());
        assert!(media.inline.is_empty(), "off screen: it stops");
    }

    #[test]
    fn stopping_the_inline_videos_empties_them() {
        let video = video_item("v");
        let mut media = Media::default();
        media.sync(std::slice::from_ref(&video));
        media
            .inline
            .insert(video.id.clone(), Inline::Fetching(RequestId::next()));
        media.stop_inline();
        assert!(media.inline.is_empty(), "the room closed: nothing plays");
    }
}
