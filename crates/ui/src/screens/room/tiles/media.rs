//! Pictures of the messages: the image, the sticker and the video thumbnail. Each one has an
//! image view, made by the first sync that sees its message. The file is asked from the core
//! once per message; the answer with the bytes is decoded by the image view.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use iced::Task;
use lattice_core::api::media::{MediaRef, ThumbnailSize};
use lattice_core::api::timeline::{
    MessageKind, TimelineContent, TimelineItem, TimelineItemId, TimelineItemKind,
};
use lattice_core::api::{Command, MediaCmd, MediaEvt, RequestId};

use super::Message;
use crate::widgets::media::blurhash;
use crate::widgets::media::image::{ImageView, Message as ImageMessage};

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
