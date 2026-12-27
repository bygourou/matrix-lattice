//! Pictures of the messages: the image, the sticker and the video thumbnail. Each one has an
//! image view, made by the first sync that sees its message. The file is asked from the core
//! once per message; the answer with the bytes is decoded by the image view.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use core_api::media::{MediaRef, ThumbnailSize};
use core_api::timeline::{
    ImagePack, MessageKind, TimelineContent, TimelineItem, TimelineItemId, TimelineItemKind,
};
use core_api::{Command, MediaCmd, MediaEvt, MxcUri, RequestId};
use iced::Task;
use iced::widget::image::Handle;

use super::Message;
use crate::widgets::media::image::{
    ImageView, Message as ImageMessage, Status as ImageStatus, decode_first_frame,
};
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
    /// The animated pictures of the timeline (GIF, WebP, APNG): the full file to play while
    /// hovered (or always, with autoplay), and where its download stands. The still frame is in
    /// `views`.
    gifs: HashMap<TimelineItemId, Gif>,
    /// The message each full-animation fetch in flight is for.
    gif_requests: HashMap<RequestId, TimelineItemId>,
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

/// One animated image message: the full file to play, and where its download stands.
struct Gif {
    /// The full image.
    source: MediaRef,
    /// Where the full file fetch stands.
    load: GifLoad,
}

/// Where the download of an animated picture's full file stands.
enum GifLoad {
    /// Not asked yet: the still frame is shown.
    Pending,
    /// The full file is being fetched.
    Fetching,
    /// The full file was fetched and decoded: the view holds the animation.
    Loaded,
    /// The full file could not be fetched: the still frame stays.
    Failed,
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
            .field("gifs", &self.gifs.len())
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
        self.gifs.retain(|id, _| live.contains(id));
        self.gif_requests.retain(|_, id| live.contains(id));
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
            if let Some(source) = gif_of(item) {
                self.gifs.insert(
                    item.id.clone(),
                    Gif {
                        source,
                        load: GifLoad::Pending,
                    },
                );
            }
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
                if let Some(id) = self.gif_requests.remove(request) {
                    self.gif_loaded(&id);
                    return self.decode(id, bytes.clone());
                }
                let Some(id) = self.requests.remove(request) else {
                    return Task::none();
                };
                if self.gif_is_loaded(&id) {
                    return Task::none();
                }
                self.decode(id, bytes.clone())
            }
            // Unencrypted media is in the disk cache: read off the UI thread, then decoded.
            MediaEvt::Fetched { request, path } => {
                if let Some(id) = self.inline_fetch(request) {
                    return self.open_inline(id, VideoSource::File(path.clone()));
                }
                if let Some(id) = self.gif_requests.remove(request) {
                    self.gif_loaded(&id);
                    let path = path.clone();
                    return Task::perform(
                        async move { tokio::fs::read(path).await.unwrap_or_default() },
                        move |bytes| Message::FileRead(id.clone(), Bytes(bytes)),
                    );
                }
                let Some(id) = self.requests.remove(request) else {
                    return Task::none();
                };
                if self.gif_is_loaded(&id) {
                    return Task::none();
                }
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
        if let Some(id) = self.gif_requests.remove(request) {
            if let Some(gif) = self.gifs.get_mut(&id) {
                gif.load = GifLoad::Failed;
            }
            return Task::none();
        }
        match self.requests.remove(request) {
            Some(id) if self.gif_is_loaded(&id) => Task::none(),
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
    /// playing begins at its first frame. The others show their first frame. An animated picture
    /// that should play gets its full file fetched once (the answer holds the animation).
    pub fn set_motion(&mut self, hovered: Option<&TimelineItemId>) -> Vec<Command> {
        for (id, view) in self.views.iter_mut() {
            let play = hovered == Some(id) || (self.autoplay && self.on_screen.contains(id));
            if play && !view.is_visible() {
                view.restart();
            }
            view.set_visible(play);
        }
        let wanted: Vec<TimelineItemId> = self
            .gifs
            .keys()
            .filter(|id| hovered == Some(*id) || (self.autoplay && self.on_screen.contains(*id)))
            .cloned()
            .collect();
        let mut commands = Vec::new();
        for id in wanted {
            let Some(gif) = self.gifs.get_mut(&id) else {
                continue;
            };
            if !matches!(gif.load, GifLoad::Pending) {
                continue;
            }
            let request = RequestId::next();
            gif.load = GifLoad::Fetching;
            self.gif_requests.insert(request, id.clone());
            commands.push(Command::Media(MediaCmd::Fetch {
                request,
                source: gif.source.clone(),
                thumbnail: None,
            }));
        }
        commands
    }

    /// Marks the full file of animated picture `id` as loaded, and makes reloads after an
    /// eviction fetch the full file (the animation) rather than the still thumbnail.
    fn gif_loaded(&mut self, id: &TimelineItemId) {
        let Some(gif) = self.gifs.get_mut(id) else {
            return;
        };
        gif.load = GifLoad::Loaded;
        self.sources.insert(id.clone(), (gif.source.clone(), false));
    }

    /// Whether the view of `id` holds the decoded full animation.
    fn gif_is_loaded(&self, id: &TimelineItemId) -> bool {
        self.gifs
            .get(id)
            .is_some_and(|gif| matches!(gif.load, GifLoad::Loaded))
    }

    /// Whether the still frame of `id` shows the "GIF" badge: an animated image whose full file
    /// is not playing now (autoplay off, pointer not on its row). The badge text stays "GIF" for
    /// every animated format, as Element draws it. Once the full file is decoded, a file that
    /// turned out not to be animated loses the badge.
    pub fn shows_gif_badge(&self, id: &TimelineItemId, hovered: Option<&TimelineItemId>) -> bool {
        if self.autoplay || hovered == Some(id) || !self.gifs.contains_key(id) {
            return false;
        }
        if self.gif_is_loaded(id) {
            return self
                .views
                .get(id)
                .is_some_and(|view| view.status() == ImageStatus::Animated);
        }
        true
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

    /// Decodes `bytes` now for message `id`, for the gallery (which has no runtime).
    #[doc(hidden)]
    pub fn load_now(&mut self, id: &TimelineItemId, bytes: &[u8]) {
        if let Some(view) = self.views.get_mut(id) {
            view.load(bytes);
        }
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

/// The full file of an animated image message (GIF, WebP, APNG), when `item` may be one: not when
/// its sender says it is still. When the sender does not say, a still PNG or WebP is decoded once
/// its full file is fetched and loses the badge (see [`Media::shows_gif_badge`]).
fn gif_of(item: &TimelineItem) -> Option<MediaRef> {
    let TimelineItemKind::Event(event) = &item.kind else {
        return None;
    };
    let TimelineContent::Message(message) = &event.content else {
        return None;
    };
    let MessageKind::Image(info) = &message.kind else {
        return None;
    };
    if info.is_animated == Some(false) {
        return None;
    }
    let mime_animated = info.mimetype.as_deref().is_some_and(|mime| {
        matches!(
            mime.to_ascii_lowercase().as_str(),
            "image/gif" | "image/webp" | "image/png" | "image/apng"
        )
    });
    let named_animated = info.mimetype.is_none() && {
        let body = message.body.trim().to_ascii_lowercase();
        [".gif", ".webp", ".png", ".apng"]
            .iter()
            .any(|extension| body.ends_with(extension))
    };
    (mime_animated || named_animated).then(|| info.source.clone())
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
mod tests;
