//! Avatars: the pictures of the users and rooms the screens show, by `mxc://` URI. The app asks
//! the core once for each avatar it sees (a thumbnail of the avatar size), decodes the first frame
//! on the blocking pool and keeps the decoded picture in a process-wide store, which
//! [`Avatar::mxc`](crate::widgets::avatar::Avatar::mxc) reads when a screen is drawn. The store
//! holds the avatars of one [`Avatars`] fetcher only, and it is bounded by [`MAX_AVATARS`].

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{LazyLock, PoisonError, RwLock};

use core_api::media::{MediaRef, ThumbnailSize};
use core_api::rooms::{Member, RoomSummary, SpaceChild, SpaceSummary, UnreadThreadRoom};
use core_api::timeline::{TimelineItem, TimelineItemKind};
use core_api::{Command, Event, ListDiff, MediaCmd, MediaEvt, MxcUri, RequestId};
use iced::Task;
use iced::widget::image::Handle;

use crate::widgets::media::image::decode_first_frame;

/// Most avatars kept at once. The oldest one is dropped to make room, and asked again if it is
/// shown again.
const MAX_AVATARS: usize = 512;

/// The size asked for an avatar: a square thumbnail, big enough for the largest avatar on a high
/// density screen.
const AVATAR_THUMBNAIL: ThumbnailSize = ThumbnailSize {
    width: 96,
    height: 96,
    crop: true,
};

/// The decoded avatars, by `mxc://` URI. Written by [`Avatars`] only, for the avatars it keeps.
static STORE: LazyLock<RwLock<HashMap<String, Handle>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));

/// The decoded picture of the avatar `mxc`, once it is loaded.
pub fn image(mxc: &str) -> Option<Handle> {
    STORE
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .get(mxc)
        .cloned()
}

fn store(mxc: &str, handle: Handle) {
    STORE
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(mxc.to_owned(), handle);
}

fn forget(mxc: &str) {
    STORE
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(mxc);
}

/// The bytes of an avatar file. Not printed: a picture is not debug output.
#[derive(Clone)]
pub struct Encoded(Vec<u8>);

impl std::fmt::Debug for Encoded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Encoded({} bytes)", self.0.len())
    }
}

/// The messages of the [`Avatars`] fetcher: the owner maps them into its own message type and
/// feeds them back to [`Avatars::update`].
#[derive(Debug, Clone)]
pub enum AvatarMsg {
    /// The cache file of an avatar was read (empty when it could not be read), by URI.
    File(String, Encoded),
    /// The first frame of an avatar was decoded (`None` when it did not decode), by URI.
    Decoded(String, Option<Handle>),
}

/// The state of one avatar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    /// Asked from the core, not answered yet: drawn with the initials.
    Loading,
    /// Decoded and in the store: drawn as its picture.
    Ready,
    /// The fetch or the decode failed: drawn with the initials, and not asked again.
    Failed,
}

/// The avatars the app asked for, by `mxc://` URI. Each URI is asked from the core once while it
/// is kept, and the picture of each kept avatar is in the store read by [`Avatar::mxc`].
///
/// [`Avatar::mxc`]: crate::widgets::avatar::Avatar::mxc
#[derive(Default)]
pub struct Avatars {
    slots: HashMap<String, Slot>,
    /// The URIs in the order they were asked: the oldest goes first when the cache is full.
    order: VecDeque<String>,
    /// The URI each fetch in flight is for.
    requests: HashMap<RequestId, String>,
}

// The pictures live in the store: only the counts are printed.
impl std::fmt::Debug for Avatars {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Avatars")
            .field("slots", &self.slots.len())
            .field("requests", &self.requests.len())
            .finish()
    }
}

impl Avatars {
    /// Asks the core for the avatars of `uris` that are not kept yet: one fetch per URI, and the
    /// oldest avatar is dropped to make room. A URI that is not `mxc://` is not asked. The owner
    /// sends the returned commands.
    pub fn want(&mut self, uris: impl IntoIterator<Item = MxcUri>) -> Vec<Command> {
        let mut commands = Vec::new();
        for uri in uris {
            let key = uri.as_str().to_owned();
            if !key.starts_with("mxc://") || self.slots.contains_key(&key) {
                continue;
            }
            if self.slots.len() >= MAX_AVATARS
                && let Some(oldest) = self.order.pop_front()
            {
                self.slots.remove(&oldest);
                self.requests.retain(|_, uri| *uri != oldest);
                forget(&oldest);
            }
            let request = RequestId::next();
            commands.push(Command::Media(MediaCmd::Fetch {
                request,
                source: MediaRef::plain(uri),
                thumbnail: Some(AVATAR_THUMBNAIL),
            }));
            self.requests.insert(request, key.clone());
            self.slots.insert(key.clone(), Slot::Loading);
            self.order.push_back(key);
        }
        commands
    }

    /// Applies a media event: the bytes of an avatar fetch are read, then decoded. The answer of
    /// an unknown request is ignored. The owner feeds the returned task's messages to
    /// [`Avatars::update`].
    pub fn on_evt(&mut self, event: &MediaEvt) -> Task<AvatarMsg> {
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
                        move |bytes| AvatarMsg::File(uri, Encoded(bytes)),
                    )
                }
                None => Task::none(),
            },
            _ => Task::none(),
        }
    }

    /// Applies one of the messages of the tasks of [`Avatars::on_evt`].
    pub fn update(&mut self, msg: AvatarMsg) -> Task<AvatarMsg> {
        match msg {
            AvatarMsg::File(uri, bytes) if bytes.0.is_empty() => {
                // The cache file could not be read: a transient failure, so the avatar is
                // forgotten and asked again when it is shown again.
                self.slots.remove(&uri);
                self.order.retain(|kept| kept != &uri);
                forget(&uri);
                Task::none()
            }
            AvatarMsg::File(uri, bytes) => self.decode(uri, bytes.0),
            AvatarMsg::Decoded(uri, handle) => {
                self.loaded(&uri, handle);
                Task::none()
            }
        }
    }

    /// A fetch failed: the avatar is drawn with the initials, and not asked again.
    pub fn on_error(&mut self, request: &RequestId) {
        if let Some(uri) = self.requests.remove(request)
            && let Some(slot) = self.slots.get_mut(&uri)
        {
            *slot = Slot::Failed;
        }
    }

    /// Forgets every avatar (the account changed): the store keeps none of them.
    pub fn clear(&mut self) {
        for uri in self.slots.keys() {
            forget(uri);
        }
        self.slots.clear();
        self.order.clear();
        self.requests.clear();
    }

    /// Starts the decode of `bytes` for the avatar `uri`, unless it was dropped from the cache.
    fn decode(&mut self, uri: String, bytes: Vec<u8>) -> Task<AvatarMsg> {
        if self.slots.get(&uri) != Some(&Slot::Loading) {
            return Task::none();
        }
        Task::perform(decode_in_background(bytes), move |handle| {
            AvatarMsg::Decoded(uri, handle)
        })
    }

    /// Stores the decoded avatar `uri`: a `None` is a failed decode.
    fn loaded(&mut self, uri: &str, handle: Option<Handle>) {
        let Some(slot) = self.slots.get_mut(uri) else {
            return;
        };
        if *slot != Slot::Loading {
            return;
        }
        match handle {
            Some(handle) => {
                store(uri, handle);
                *slot = Slot::Ready;
            }
            None => *slot = Slot::Failed,
        }
    }
}

/// The first frame of an avatar, decoded on the blocking pool. `None` when it does not decode.
async fn decode_in_background(bytes: Vec<u8>) -> Option<Handle> {
    tokio::task::spawn_blocking(move || decode_first_frame(&bytes))
        .await
        .ok()
        .flatten()
}

/// Items of a list that carry avatars.
pub trait HasAvatar {
    /// The avatars of the item, when it has any.
    fn avatars(&self) -> Vec<MxcUri>;
}

impl HasAvatar for RoomSummary {
    fn avatars(&self) -> Vec<MxcUri> {
        self.avatar.clone().into_iter().collect()
    }
}

impl HasAvatar for SpaceSummary {
    fn avatars(&self) -> Vec<MxcUri> {
        self.avatar.clone().into_iter().collect()
    }
}

impl HasAvatar for UnreadThreadRoom {
    fn avatars(&self) -> Vec<MxcUri> {
        self.avatar.clone().into_iter().collect()
    }
}

impl HasAvatar for SpaceChild {
    fn avatars(&self) -> Vec<MxcUri> {
        self.avatar.clone().into_iter().collect()
    }
}

impl HasAvatar for Member {
    fn avatars(&self) -> Vec<MxcUri> {
        self.avatar.clone().into_iter().collect()
    }
}

impl HasAvatar for TimelineItem {
    fn avatars(&self) -> Vec<MxcUri> {
        let TimelineItemKind::Event(item) = &self.kind else {
            return Vec::new();
        };
        let mut uris: Vec<MxcUri> = item
            .sender_avatar
            .iter()
            .map(|media| media.uri.clone())
            .collect();
        if let Some(reply) = &item.in_reply_to
            && let Some(preview) = &reply.preview
            && let Some(avatar) = &preview.sender_avatar
        {
            uris.push(avatar.uri.clone());
        }
        if let Some(latest) = item
            .thread_summary
            .as_ref()
            .and_then(|summary| summary.latest.as_ref())
            && let Some(avatar) = &latest.sender_avatar
        {
            uris.push(avatar.uri.clone());
        }
        uris
    }
}

/// The avatars a list diff brings in: the items it adds or replaces.
pub fn list_avatars<T: HasAvatar>(diff: &ListDiff<T>) -> Vec<MxcUri> {
    match diff {
        ListDiff::Append(items) | ListDiff::Reset(items) => {
            items.iter().flat_map(HasAvatar::avatars).collect()
        }
        ListDiff::PushFront(item)
        | ListDiff::PushBack(item)
        | ListDiff::Insert { value: item, .. }
        | ListDiff::Set { value: item, .. } => item.avatars(),
        ListDiff::Clear
        | ListDiff::PopFront
        | ListDiff::PopBack
        | ListDiff::Remove { .. }
        | ListDiff::Truncate { .. } => Vec::new(),
    }
}

/// The avatars an event brings in: our own, the previews of rooms and invites, the directory and
/// the user search, the pinned rooms and the saved messages.
pub fn event_avatars(event: &Event) -> Vec<MxcUri> {
    use core_api::extras::{ExtrasEvt, ModEvt, RoomTabsEvt};
    use core_api::rooms::RoomsEvt;
    use core_api::session::SessionEvt;

    let mut uris: Vec<Option<MxcUri>> = Vec::new();
    match event {
        Event::Session(SessionEvt::OwnProfile { avatar, .. }) => uris.push(avatar.clone()),
        Event::Rooms(RoomsEvt::InvitePreview { preview, .. }) => {
            uris.push(preview.avatar.clone());
            uris.push(
                preview
                    .inviter
                    .as_ref()
                    .and_then(|inviter| inviter.avatar.clone()),
            );
        }
        Event::Rooms(RoomsEvt::RoomPreview { preview, .. }) => uris.push(preview.avatar.clone()),
        Event::Rooms(RoomsEvt::DirectoryPage { rooms, .. }) => {
            uris.extend(rooms.iter().map(|room| room.avatar.clone()));
        }
        Event::Rooms(RoomsEvt::UserSearchResults { users, .. }) => {
            uris.extend(users.iter().map(|user| user.avatar.clone()));
        }
        Event::Extras(ExtrasEvt::PinnedRooms { rooms, .. }) => {
            uris.extend(rooms.iter().map(|room| room.avatar.clone()));
        }
        Event::Extras(ExtrasEvt::Mod(ModEvt::RoomTabs(RoomTabsEvt::Rooms { rooms }))) => {
            uris.extend(rooms.iter().map(|room| room.avatar.clone()));
        }
        Event::Extras(ExtrasEvt::SavedMessages { messages, .. }) => {
            uris.extend(messages.iter().map(|message| message.sender_avatar.clone()));
        }
        _ => {}
    }
    let mut seen = HashSet::new();
    uris.into_iter()
        .flatten()
        .filter(|uri| seen.insert(uri.as_str().to_owned()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uris(names: &[&str]) -> Vec<MxcUri> {
        names
            .iter()
            .map(|name| MxcUri::from(format!("mxc://h/{name}").as_str()))
            .collect()
    }

    fn pixel() -> Handle {
        Handle::from_rgba(1, 1, vec![0, 0, 0, 255])
    }

    #[test]
    fn each_avatar_is_asked_once_while_it_is_kept() {
        let mut avatars = Avatars::default();
        assert_eq!(
            avatars
                .want(uris(&["cache-once-a", "cache-once-b", "cache-once-a"]))
                .len(),
            2
        );
        assert!(
            avatars
                .want(uris(&["cache-once-a", "cache-once-b"]))
                .is_empty()
        );
    }

    #[test]
    fn a_uri_that_is_not_mxc_is_not_asked() {
        let mut avatars = Avatars::default();
        assert!(avatars.want(vec![MxcUri::from("https://h/a")]).is_empty());
    }

    #[test]
    fn the_cache_is_bounded_and_drops_the_oldest() {
        let mut avatars = Avatars::default();
        let names: Vec<String> = (0..MAX_AVATARS + 10)
            .map(|n| format!("bounded-{n}"))
            .collect();
        let all: Vec<MxcUri> = names
            .iter()
            .map(|name| MxcUri::from(format!("mxc://h/{name}").as_str()))
            .collect();
        assert_eq!(avatars.want(all).len(), MAX_AVATARS + 10);
        assert_eq!(avatars.slots.len(), MAX_AVATARS);
        assert_eq!(avatars.order.len(), MAX_AVATARS);
        assert!(!avatars.slots.contains_key(&format!("mxc://h/{}", names[0])));
        assert!(
            avatars
                .slots
                .contains_key(&format!("mxc://h/{}", names[MAX_AVATARS + 9]))
        );
    }

    #[test]
    fn a_loaded_avatar_is_in_the_store_and_a_failed_one_is_not_asked_again() {
        let mut avatars = Avatars::default();
        avatars.want(uris(&["store-ok", "store-bad"]));
        avatars.loaded("mxc://h/store-ok", Some(pixel()));
        avatars.loaded("mxc://h/store-bad", None);
        assert!(image("mxc://h/store-ok").is_some());
        assert!(image("mxc://h/store-bad").is_none());
        assert!(avatars.want(uris(&["store-ok", "store-bad"])).is_empty());
        avatars.clear();
        assert!(image("mxc://h/store-ok").is_none());
    }

    #[test]
    fn a_failed_fetch_is_not_asked_again() {
        let mut avatars = Avatars::default();
        let commands = avatars.want(uris(&["fetch-failed"]));
        let [Command::Media(MediaCmd::Fetch { request, .. })] = commands.as_slice() else {
            panic!("one fetch expected");
        };
        avatars.on_error(request);
        assert!(image("mxc://h/fetch-failed").is_none());
        assert!(avatars.want(uris(&["fetch-failed"])).is_empty());
    }

    #[test]
    fn an_unreadable_cache_file_is_asked_again() {
        let mut avatars = Avatars::default();
        avatars.want(uris(&["empty-file"]));
        let _ = avatars.update(AvatarMsg::File(
            "mxc://h/empty-file".to_owned(),
            Encoded(Vec::new()),
        ));
        assert!(!avatars.slots.contains_key("mxc://h/empty-file"));
        assert!(!avatars.order.iter().any(|uri| uri == "mxc://h/empty-file"));
        assert_eq!(avatars.want(uris(&["empty-file"])).len(), 1);
    }

    #[test]
    fn evicting_an_avatar_drops_its_fetch_in_flight() {
        let mut avatars = Avatars::default();
        let first: Vec<MxcUri> = (0..MAX_AVATARS)
            .map(|n| MxcUri::from(format!("mxc://h/evict-req-a{n}").as_str()))
            .collect();
        avatars.want(first);
        assert_eq!(avatars.requests.len(), MAX_AVATARS);
        avatars.want(uris(&["evict-req-b"]));
        assert!(
            !avatars
                .requests
                .values()
                .any(|uri| uri == "mxc://h/evict-req-a0")
        );
        assert_eq!(avatars.requests.len(), MAX_AVATARS);
    }

    #[test]
    fn an_answer_for_an_evicted_avatar_is_dropped() {
        let mut avatars = Avatars::default();
        avatars.want(uris(&["evicted"]));
        avatars.slots.clear();
        avatars.order.clear();
        avatars.loaded("mxc://h/evicted", Some(pixel()));
        assert!(image("mxc://h/evicted").is_none());
    }

    #[tokio::test]
    async fn a_png_avatar_decodes_to_a_picture() {
        let mut png = Vec::new();
        let img = image::RgbaImage::from_raw(1, 1, vec![10, 20, 30, 255]).expect("1x1 image");
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("encode png");
        assert!(decode_in_background(png).await.is_some());
        assert!(
            decode_in_background(b"not a picture".to_vec())
                .await
                .is_none()
        );
    }

    #[test]
    fn a_reset_list_brings_the_avatars_of_its_items() {
        let room = |name: &str, avatar: Option<&str>| RoomSummary {
            id: core_api::RoomId::from(format!("!{name}:h").as_str()),
            name: name.to_owned(),
            avatar: avatar.map(|a| MxcUri::from(format!("mxc://h/{a}").as_str())),
            last_message: None,
            timestamp_ms: None,
            unread_count: 0,
            highlight_count: 0,
            marked_unread: false,
            topic: None,
            is_dm: false,
            is_encrypted: false,
            is_favourite: false,
            is_low_priority: false,
            is_space: false,
            member_count: 2,
            membership: core_api::rooms::Membership::Joined,
        };
        let diff = ListDiff::Reset(vec![room("a", Some("pic")), room("b", None)]);
        assert_eq!(list_avatars(&diff), uris(&["pic"]));
        assert!(list_avatars(&ListDiff::<RoomSummary>::Clear).is_empty());
    }

    #[test]
    fn an_own_profile_brings_our_avatar() {
        use core_api::session::SessionEvt;
        let event = Event::Session(SessionEvt::OwnProfile {
            request: RequestId::next(),
            display_name: None,
            avatar: Some(MxcUri::from("mxc://h/me")),
        });
        assert_eq!(event_avatars(&event), uris(&["me"]));
    }
}
