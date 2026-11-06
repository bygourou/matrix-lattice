//! Timeline tiles (W6): one element per timeline item.
//!
//! Membership and profile events in a row are grouped under one summary line with an
//! Expand / Collapse button (`summary`). State events are one-line notices (`state`);
//! undecryptable and redacted events have their own notice (`notice`). Messages (`message`)
//! carry their rich text (`rich`) and their pictures and files (`media`). Every event tile is
//! followed by the W0.7 tile overlays. The room view calls `regroup` after each diff and `view`
//! for each visible row.

mod decorations;
mod media;
mod message;
mod notice;
mod rich;
mod state;
mod summary;

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use iced::widget::{Column, column, container, row, text};
use iced::{Element, Task};
use lattice_core::api::session::SessionCmd;
use lattice_core::api::timeline::{
    EventItem, EventKey, FileInfo as CoreFileInfo, MessageKind, TimelineContent, TimelineItem,
    TimelineItemId, TimelineItemKind, VirtualItem,
};
use lattice_core::api::{Command, Event, RoomId};

use crate::app;
use crate::extensions::{ExtCtx, Extensions, TileTarget};
use crate::screens::room;
use crate::t;
use crate::theme::{self, Tokens};
use crate::widgets::button;
use crate::widgets::media::file_tile::{FileInfo, file_tile};
use crate::widgets::media::image;
use crate::widgets::media::video_tile::video_tile;
use crate::widgets::rich_text::Doc;
use crate::widgets::separator;
use crate::widgets::time::{local_zone, now_ms};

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
    /// The parsed formatted bodies and the revealed spoilers.
    rich: rich::Cache,
    /// The pictures of the messages.
    media: media::Media,
    /// The room of the timeline, set by `sync`.
    room: Option<RoomId>,
    /// Commands to send to the core, taken by the room view after each update.
    outbox: Vec<Command>,
}

/// Whether `url` is a matrix.to permalink (a pill or a link to an event), which opens in the app.
fn is_permalink(url: &str) -> bool {
    url.starts_with("https://matrix.to/") || url.starts_with("matrix:")
}

/// Tile messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Expands or collapses the group whose first row has this id.
    ToggleGroup(TimelineItemId),
    /// A click on a decoration of a message tile (6.4c2).
    Decoration(decorations::Message),
    /// A formatted body was parsed. Kept only if the message still has this body.
    Parsed {
        id: TimelineItemId,
        html: String,
        doc: Arc<Doc>,
    },
    /// The user revealed spoiler `.1` of message `.0`.
    RevealSpoiler(TimelineItemId, u32),
    /// A link of a message was clicked.
    OpenLink(String),
    /// A decode of a picture answered.
    Image(TimelineItemId, image::Message),
    /// The cache file of a picture was read (empty when it could not be read).
    FileRead(TimelineItemId, media::Bytes),
}

impl State {
    /// Handles a message. The task is the decode of a picture read from the cache.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Decoration(m) => {
                if let Some(room) = &self.room {
                    self.outbox.push(decorations::command(m, room));
                }
            }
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
            Message::Parsed { id, html, doc } => self.rich.parsed(id, html, doc),
            Message::RevealSpoiler(id, spoiler) => self.rich.reveal(id, spoiler),
            Message::OpenLink(url) => {
                if is_permalink(&url) {
                    // Pills and permalinks stay in the app; navigation to them comes later.
                    tracing::debug!(%url, "permalink clicked: in-app navigation not wired yet");
                } else {
                    self.outbox
                        .push(Command::Session(SessionCmd::OpenUrl { url }));
                }
            }
            Message::Image(id, message) => self.media.update(&id, message),
            Message::FileRead(id, bytes) => return self.media.decode(id, bytes.0),
        }
        Task::none()
    }

    /// Updates the tiles after the timeline of `room` changed: the groups, the pictures and
    /// the rich text of the new rows, and the work they need. The room view calls it after each
    /// diff with the whole list.
    pub fn sync(&mut self, items: &[TimelineItem], room: &RoomId) -> Task<Message> {
        self.room = Some(room.clone());
        self.regroup(items);
        self.outbox.extend(self.media.sync(items));
        self.rich.sync(items)
    }

    /// Applies a core event: the answers of the media fetches.
    pub fn on_event(&mut self, event: &Event) -> Task<Message> {
        match event {
            Event::Media(evt) => self.media.on_evt(evt),
            Event::Error {
                request: Some(request),
                ..
            } => self.media.on_error(request),
            _ => Task::none(),
        }
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Forgets everything of the previous room (the room view switched rooms).
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Recomputes the groups of consecutive membership / profile events and the runs of
    /// messages from the whole list. The room view calls it after each diff. A group stays
    /// expanded when any of its rows was in an expanded group before; the expanded set is
    /// rebuilt from the groups found.
    pub fn regroup(&mut self, items: &[TimelineItem]) {
        let groups = summary::Groups::new(items);
        let previous = std::mem::take(&mut self.expanded);
        for run in groups.runs() {
            if run.ids.iter().any(|id| previous.contains(id)) {
                self.expanded.extend(run.ids.iter().cloned());
            }
        }
        self.groups = groups;
        self.continuations = message::continuations(items);
    }

    /// Whether the row is hidden: a row of a collapsed group other than its first row.
    fn is_hidden(&self, item: &TimelineItem) -> bool {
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
            TimelineItemKind::Virtual(separator) => virtual_row(separator, &tokens),
            TimelineItemKind::Event(event) => match self.groups.group_of(&item.id) {
                None => self.own_row(item, event, room, ext, ctx, &tokens),
                Some(run) if run.first == item.id => {
                    let open = self.expanded.contains(&item.id);
                    let header = header(&summary::text(run), &item.id, open, &tokens);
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
            Some((line, detail)) => notice::view(line, detail, tokens),
            None => {
                let continuation = self.continuations.contains(&item.id);
                let body = self.body(item, event, tokens).map(wrap);
                message::view(event, continuation, body, tokens)
            }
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
        let TimelineContent::Message(message) = &event.content else {
            return self.picture_or_label(item, event, tokens);
        };
        match &message.kind {
            MessageKind::Text | MessageKind::Notice => {
                rich::body(&self.rich, &item.id, message, tokens)
            }
            MessageKind::Image(_) => self.picture_or_label(item, event, tokens),
            // A video without a poster has no picture: it is drawn as a file.
            MessageKind::Video(info) => match self.media.view(&item.id) {
                Some(poster) => {
                    video_tile(poster, info.duration_ms.map(Duration::from_millis), None)
                }
                None => file_row(&info.file, &message.body),
            },
            MessageKind::File(info) | MessageKind::Audio(info) => file_row(info, &message.body),
            MessageKind::Emote | MessageKind::Other { .. } | MessageKind::Location { .. } => {
                plain_body(event, tokens)
            }
        }
    }

    /// The picture of a row, or its text when it has none (yet).
    fn picture_or_label<'a>(
        &'a self,
        item: &'a TimelineItem,
        event: &'a EventItem,
        tokens: &Tokens,
    ) -> Element<'a, Message> {
        match self.media.view(&item.id) {
            Some(view) => view.view::<Message>(None),
            None => plain_body(event, tokens),
        }
    }
}

/// Wraps a tile message as an app message, the way the room view forwards it.
fn wrap(message: Message) -> app::Message {
    app::Message::Room(room::Message::Tile(message))
}

/// The file tile of a file: its name from the event, else `fallback`, and its size.
fn file_row<'a>(info: &CoreFileInfo, fallback: &str) -> Element<'a, Message> {
    let name = info.filename.clone().unwrap_or_else(|| fallback.to_owned());
    file_tile(
        &FileInfo {
            name,
            size: info.size,
        },
        None,
        None,
    )
}

/// The text of a message as one plain line: its body, or the label of its media.
fn plain_body<'a>(event: &EventItem, tokens: &Tokens) -> Element<'a, Message> {
    text(message::body(event))
        .size(tokens.font.size_body_md)
        .color(tokens.colors.text_primary)
        .into()
}

/// The row of a timeline separator: a day, the read marker or the beginning of the room.
fn virtual_row<'a>(marker: &VirtualItem, tokens: &Tokens) -> Element<'a, app::Message> {
    match marker {
        VirtualItem::DayDivider { timestamp_ms } => notice::centred(
            notice::day_label(*timestamp_ms, now_ms(), &local_zone()),
            tokens,
        ),
        VirtualItem::ReadMarker => container(separator::with_label(t!("w6-tile-read-marker")))
            .padding(tokens.space.x1)
            .into(),
        VirtualItem::TimelineStart => notice::centred(t!("w6-tile-timeline-start"), tokens),
    }
}

/// The summary line of a group, with the button that expands or collapses it.
fn header<'a>(
    summary: &str,
    first: &TimelineItemId,
    open: bool,
    tokens: &Tokens,
) -> Element<'a, app::Message> {
    let label = if open {
        t!("w6-tile-collapse")
    } else {
        t!("w6-tile-expand")
    };
    let toggle = button::link(&label, Some(wrap(Message::ToggleGroup(first.clone()))));
    let line = row![
        text(summary.to_owned())
            .size(tokens.font.size_body_sm)
            .color(tokens.colors.text_secondary),
        toggle,
    ]
    .spacing(tokens.space.x2);
    container(line).padding(tokens.space.x1).into()
}

/// The text of an event drawn as a notice: its line and its optional detail. `None` for the
/// messages, which `message` draws.
fn notice_text(event: &EventItem) -> Option<(String, Option<String>)> {
    let notice = match &event.content {
        TimelineContent::Message(_) | TimelineContent::Sticker { .. } => return None,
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
            })),
        }
    }
}

#[cfg(test)]
mod tests {
    use lattice_core::api::media::MediaRef;
    use lattice_core::api::timeline::{
        ImageInfo, MembershipChange, MembershipKind, MessageContent, MessageKind, TimelineContent,
        VirtualItem,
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
}
