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
    MessageKind, TimelineContent, TimelineItem, TimelineItemId, TimelineItemKind,
};
use lattice_core::api::{Command, MediaCmd, MediaEvt, MxcUri, RequestId};

use super::Message;
use crate::widgets::media::blurhash;
use crate::widgets::media::image::{ImageView, Message as ImageMessage, decode_first_frame};

/// Largest side of a picture in the timeline, in logical pixels.
const MAX_FRAME: (f32, f32) = (360.0, 360.0);

/// The size asked from the core for a picture: the server may answer with another size.
const THUMBNAIL: ThumbnailSize = ThumbnailSize {
    width: 800,
    height: 600,
    crop: false,
};

/// The pictures of the timeline, by message, and the fetches in flight.
#[derive(Default)]
pub struct Media {
    views: HashMap<TimelineItemId, ImageView>,
    /// The message each fetch in flight is for.
    requests: HashMap<RequestId, TimelineItemId>,
    /// Whether the animated pictures on screen play without a hover (the AUTOPLAY_GIFS setting).
    autoplay: bool,
    /// The messages whose rows are on screen.
    on_screen: HashSet<TimelineItemId>,
}

// The views hold decoded pictures: only their count is printed.
impl std::fmt::Debug for Media {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Media")
            .field("views", &self.views.len())
            .field("requests", &self.requests.len())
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
        self.requests.retain(|_, id| live.contains(id));
        let mut commands = Vec::new();
        for item in items {
            if self.views.contains_key(&item.id) {
                continue;
            }
            let Some(need) = need_of(item) else {
                continue;
            };
            let placeholder = need.blurhash.and_then(blurhash::placeholder);
            let view = ImageView::new(need.declared, MAX_FRAME, placeholder);
            self.views.insert(item.id.clone(), view);
            let request = RequestId::next();
            self.requests.insert(request, item.id.clone());
            commands.push(Command::Media(MediaCmd::Fetch {
                request,
                source: need.source,
                thumbnail: need.resize.then_some(THUMBNAIL),
            }));
        }
        commands
    }

    /// Applies a media event: the bytes of a fetch are decoded. The answer of an unknown
    /// request is ignored.
    pub fn on_evt(&mut self, event: &MediaEvt) -> Task<Message> {
        match event {
            MediaEvt::FetchedBytes { request, bytes } => {
                let Some(id) = self.requests.remove(request) else {
                    return Task::none();
                };
                self.decode(id, bytes.clone())
            }
            // Unencrypted media is in the disk cache: read off the UI thread, then decoded.
            MediaEvt::Fetched { request, path } => {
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
        match self.requests.remove(request) {
            Some(id) => self.decode(id, Vec::new()),
            None => Task::none(),
        }
    }

    /// Applies the answer of a decode.
    pub fn update(&mut self, id: &TimelineItemId, message: ImageMessage) {
        if let Some(view) = self.views.get_mut(id) {
            view.update(message);
        }
    }

    /// Sets whether the animated pictures on screen play without a hover. The motion is
    /// brought in line with [`Media::set_motion`].
    pub fn set_autoplay(&mut self, autoplay: bool) {
        self.autoplay = autoplay;
    }

    /// Sets the messages whose rows are on screen. The motion is brought in line with
    /// [`Media::set_motion`].
    pub fn set_on_screen(&mut self, on_screen: HashSet<TimelineItemId>) {
        self.on_screen = on_screen;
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

    /// Whether an animation moves now: the frame clock of the timeline is wanted.
    pub fn wants_ticks(&self) -> bool {
        self.views.values().any(ImageView::wants_ticks)
    }

    /// Moves the animations on by `elapsed`. Returns whether a frame changed.
    pub fn tick(&mut self, elapsed: Duration) -> bool {
        let mut changed = false;
        for view in self.views.values_mut() {
            changed |= view.tick(elapsed);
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

/// The custom emoji of the screen, by `mxc://` URI: the image each one is drawn with, once its
/// thumbnail is decoded. Each URI is asked from the core once while it is kept. The cache is
/// bounded by [`MAX_EMOJI`].
#[derive(Default)]
pub struct Emoji {
    slots: HashMap<String, Slot>,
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
    use lattice_core::api::timeline::{ImageInfo, MessageContent};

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
}
