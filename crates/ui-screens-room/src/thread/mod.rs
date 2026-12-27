//! Thread view (W6, task 6.8): a panel with the thread's own timeline and a composer slot. The
//! timeline is bottom-anchored and paginated backwards from the newest reply up to the root.
//! The app subscribes to the thread's `ListKey::Thread` list, forwards its diffs and the core
//! events, and sends what the screen queues.

use std::collections::HashSet;

use crate::theme::fonts::text;
use core_api::media::MediaRef;
use core_api::timeline::{
    EventItem, EventKey, ImagePack, TimelineCmd, TimelineEvt, TimelineItem, TimelineItemKind,
};
use core_api::{Command, Event, EventId, ListDiff, RequestId, RoomId, RoomsCmd, RoomsEvt, UserId};
use iced::alignment::Vertical;
use iced::widget::{self, Column, container, row, space};
use iced::{Element, Length, Subscription, Task};

use crate::display_prefs::DisplayPrefs;
use crate::message_ref::MessageRef;
use crate::model::extensions::{ExtCtx, Extensions};
use crate::screens::extras;
use crate::screens::room::{self, tiles};
use crate::t;
use crate::theme::{self, fonts};
use crate::widgets::emoji_picker;
use crate::widgets::icon::{Icon, IconButtonSize, round_icon_button_labelled};
use crate::widgets::media::lightbox::Picture;
use crate::widgets::media::video_player::VideoClip;
use crate::widgets::tooltip::Position;
use crate::widgets::virtual_list::{self, Anchor, Edge};

/// Events requested per backwards pagination of the thread.
const PAGE_SIZE: u16 = 50;

/// Height of the header, its bottom rule included (as the right panel's card header: 64 px).
const HEADER_HEIGHT: f32 = 64.0;

/// Thickness of the rule under the header, in logical pixels.
const RULE_THICKNESS: f32 = 1.0;

/// The search field of the thread's reaction picker: its own id, apart from the room's picker.
const REACTION_PICKER_FIELD: &str = "w11-thread-reaction-picker-search";

/// Screen state.
#[derive(Debug)]
pub struct State {
    /// The room of the open thread.
    room: Option<RoomId>,
    /// The root event of the open thread.
    root: Option<EventId>,
    /// The timeline of the thread, bottom-anchored.
    list: virtual_list::State<TimelineItem>,
    /// The tiles of the thread's rows.
    tiles: tiles::State,
    /// The tile actions of the thread's replies (hover bar, menu, forward, view source, report).
    actions: room::actions::State,
    /// The reaction picker of a reply, while it is open: the reply reacted to, and the picker.
    reaction_picker: Option<(room::actions::Target, emoji_picker::State)>,
    /// The image packs of the room asked for the reaction picker: only its answer is applied.
    packs_request: Option<RequestId>,
    /// The custom emoji of the reaction picker's packs, by `mxc://` URI. Its own cache.
    picker_emoji: tiles::Emoji,
    /// The reactions picked from the thread's reaction picker, most recent first.
    reaction_recent: Vec<String>,
    /// The backwards pagination in flight.
    paginate: Option<RequestId>,
    /// The power levels of the open room asked for, so the menu offers Remove on the others'
    /// replies when we may redact them.
    permissions_request: Option<RequestId>,
    /// The last pagination failed.
    failed: bool,
    /// The first pagination of the thread answered: an empty thread is then empty, not loading.
    loaded: bool,
    /// The account's read receipts setting: off, the read mark of the thread is private.
    send_read_receipts: bool,
    /// The newest remote reply the thread was marked read up to, so it is sent once.
    marked: Option<EventId>,
    /// Whether nothing is marked read for now (see [`State::hold_read_marker`]).
    marker_held: bool,
    /// Commands to send to the core, taken by the app after each update.
    outbox: Vec<Command>,
    /// Requests to the app, taken by the app after each update.
    intents: Vec<Intent>,
}

impl Default for State {
    fn default() -> Self {
        let mut tiles = tiles::State::default();
        tiles.set_thread_view(true);
        Self {
            room: None,
            root: None,
            list: virtual_list::State::timeline(Vec::new()),
            tiles,
            actions: room::actions::State::default(),
            reaction_picker: None,
            packs_request: None,
            picker_emoji: tiles::Emoji::default(),
            reaction_recent: Vec::new(),
            paginate: None,
            permissions_request: None,
            failed: false,
            loaded: false,
            send_read_receipts: DisplayPrefs::default().send_read_receipts,
            marked: None,
            marker_held: false,
            outbox: Vec::new(),
            intents: Vec::new(),
        }
    }
}

/// Screen messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// A message of the room screen that the thread does not handle (an extension entry of a
    /// reply's tile or menu): the app routes it as the room's.
    Room(room::Message),
    /// A message of a tile of the thread.
    Tile(tiles::Message),
    /// A message of the tile actions of a reply (the hover bar and the menu).
    Action(room::actions::Message),
    /// A message of the reaction picker of a reply.
    ReactionPicker(emoji_picker::Message),
    /// A message of the reaction picker's custom emoji cache.
    PickerEmoji(tiles::EmojiMsg),
    /// The reaction picker closes without a choice (its popover closed on an outside press).
    CloseReactionPicker,
    /// A message of the timeline list (scrolling, measures).
    Timeline(virtual_list::Message),
    /// The close button of the header.
    Close,
}

/// What the thread asks the app to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Intent {
    /// Close the thread panel.
    Close,
    /// Save a file of the thread under `name` (the save dialog is the app's).
    SaveMedia {
        /// The file.
        source: MediaRef,
        /// The name it is saved under.
        name: String,
    },
    /// Copy an image of the thread to the clipboard.
    CopyImage(MediaRef),
    /// Open a picture or a sticker of the thread in the lightbox (the app fetches the file).
    OpenImage(Picture),
    /// Open a video of the thread in the video view (the app fetches the file).
    OpenVideo(VideoClip),
    /// Jump the open room's timeline to this event (the reply quote was clicked).
    JumpTo(EventId),
    /// Open this event of a room (a quote card of the MessageLinkPreviews mod was clicked): the
    /// app opens the room at the event.
    OpenEvent(RoomId, EventId),
    /// Reply to an event of the thread: the thread composer quotes it.
    Reply(EventKey),
    /// Edit an event of the thread: the thread composer edits it.
    Edit(EventKey),
    /// Quote a message of the thread in the thread composer: the text is already quoted.
    Quote(String),
    /// Forward the reply (the forward dialog). The message carries the thread root.
    Forward(MessageRef),
    /// Show the original JSON of the reply (the source dialog). The message carries the thread
    /// root.
    ViewSource(MessageRef),
    /// Show the earlier versions of the edited reply (the edit history dialog). The message
    /// carries the thread root.
    EditHistory(MessageRef),
    /// Report the reply, sent by `sender` (the report dialog). The message carries the thread
    /// root.
    Report {
        /// The reply reported.
        message: MessageRef,
        /// Who sent it.
        sender: UserId,
    },
    /// End the poll the user sent in the thread (the end poll dialog). The message carries the
    /// thread root.
    EndPoll(MessageRef),
    /// Edit the poll the user sent in the thread (the create poll dialog in edit mode). The
    /// message carries the thread root.
    EditPoll(MessageRef),
    /// A choice of a day separator's jump menu in the thread. The app runs it on the room's
    /// timeline, which the thread view sits beside.
    JumpByChoice(room::jump::Choice),
}

impl State {
    /// Opens the thread `root` of `room` and asks for its replies. Opening the thread that is
    /// already open does nothing; another thread replaces it.
    pub fn open(&mut self, room: RoomId, root: EventId) {
        if self.room.as_ref() == Some(&room) && self.root.as_ref() == Some(&root) {
            return;
        }
        self.reset();
        self.actions.set_thread(root.clone());
        self.tiles.set_thread(Some(root.clone()));
        self.list.set_has_more(true, false);
        let request = RequestId::next();
        self.paginate = Some(request);
        self.outbox
            .push(Command::Timeline(TimelineCmd::PaginateThread {
                request,
                room: room.clone(),
                root: root.clone(),
                num_events: PAGE_SIZE,
            }));
        self.request_permissions(room.clone());
        self.room = Some(room);
        self.root = Some(root);
    }

    /// Asks the core for our power levels in `room`, answered by [`RoomsEvt::Permissions`].
    fn request_permissions(&mut self, room: RoomId) {
        let request = RequestId::next();
        self.permissions_request = Some(request);
        self.outbox
            .push(Command::Rooms(RoomsCmd::GetPermissions { request, room }));
    }

    /// Closes the thread: forgets its room, root, rows and requests. Dropping the list
    /// subscription (the app stops it when [`State::key`] is `None`) ends the thread's stream.
    pub fn close(&mut self) {
        self.reset();
    }

    /// Closes the thread and forgets the preview caches (account switch).
    pub fn reset_account(&mut self) {
        self.reset();
        self.tiles.reset_account();
    }

    /// The open thread, `None` when no thread is open. The app subscribes to its list.
    pub fn key(&self) -> Option<(&RoomId, &EventId)> {
        let room = self.room.as_ref()?;
        let root = self.root.as_ref()?;
        Some((room, root))
    }

    /// Applies one diff of the thread's list. Diffs are ignored while no thread is open.
    pub fn on_diff(&mut self, diff: ListDiff<TimelineItem>) -> Task<Message> {
        let Some(room) = self.room.clone() else {
            return Task::none();
        };
        let task = self.list.apply_diff_task(diff).map(Message::Timeline);
        let tiles = self.tiles.sync(self.list.items(), &room).map(Message::Tile);
        Task::batch([self.after_list_change(task), tiles])
    }

    /// Sets the account display settings of the thread's rows: the hidden events, the
    /// timestamps and the read receipts.
    pub fn set_prefs(&mut self, prefs: DisplayPrefs) {
        self.send_read_receipts = prefs.send_read_receipts;
        self.tiles.set_prefs(prefs, self.list.items());
    }

    /// Whether the thread sends its read receipts as public ones (the app's display prefs).
    #[cfg(any(test, feature = "test-util"))]
    pub fn send_read_receipts(&self) -> bool {
        self.send_read_receipts
    }

    /// Tells the thread's rows whether its pictures and videos are blurred until clicked (the
    /// BlurMedia mod, for the room of the thread).
    pub fn set_blur(&mut self, on: bool) {
        self.tiles.set_blur(on);
    }

    /// Tells the thread's rows whether the quote cards are on (the MessageLinkPreviews mod).
    pub fn set_quote_links(&mut self, on: bool) {
        self.tiles.set_quote_links(on);
    }

    /// Tells the thread's rows whether code link previews are on (the CodeLinkPreviews mod).
    pub fn set_code_previews(&mut self, on: bool) {
        self.tiles.set_code_previews(on);
    }

    /// Tells the thread's rows the playback speed chip of voice and audio tiles (`None` hides
    /// it).
    pub fn set_playback_speed(&mut self, speed: Option<f32>) {
        self.tiles.set_playback_speed(speed);
    }

    /// Sets the events pinned in the open room, for the Unpin entry of the replies' menus. The
    /// app passes the open room's list when it changes.
    pub fn set_pinned(&mut self, pinned: HashSet<EventId>) {
        self.actions.set_pinned(pinned);
    }

    /// Applies a core event: the answers of the thread's pagination, and the tiles' fetches.
    pub fn on_event(&mut self, event: &Event) -> Task<Message> {
        let tiles = self.tiles.on_event(event).map(Message::Tile);
        self.on_own_event(event);
        let picker = self.on_picker_emoji(event);
        Task::batch([tiles, picker])
    }

    /// The answers of the reaction picker's custom emoji fetches.
    fn on_picker_emoji(&mut self, event: &Event) -> Task<Message> {
        match event {
            Event::Media(evt) => self.picker_emoji.on_evt(evt).map(Message::PickerEmoji),
            Event::Error {
                request: Some(request),
                ..
            } => {
                self.picker_emoji.on_error(request);
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// The core events the thread handles itself: the answers to its pagination and to the
    /// reaction picker's image packs.
    fn on_own_event(&mut self, event: &Event) {
        match event {
            Event::Timeline(TimelineEvt::Paginated {
                request, hit_start, ..
            }) if Some(*request) == self.paginate => {
                self.paginate = None;
                self.failed = false;
                self.loaded = true;
                self.list.finish_edge(Edge::Start);
                self.list.set_has_more(!hit_start, false);
            }
            Event::Error {
                request: Some(request),
                ..
            } if Some(*request) == self.paginate => {
                self.paginate = None;
                self.failed = true;
                self.list.finish_edge(Edge::Start);
            }
            Event::Rooms(RoomsEvt::Permissions {
                request,
                permissions,
            }) if Some(*request) == self.permissions_request => {
                self.permissions_request = None;
                let can_redact = permissions.own_level >= permissions.defaults.redact;
                self.actions.set_can_redact(can_redact);
            }
            Event::Error {
                request: Some(request),
                ..
            } if Some(*request) == self.permissions_request => {
                self.permissions_request = None;
            }
            Event::Timeline(TimelineEvt::ImagePacks { request, packs, .. })
                if Some(*request) == self.packs_request =>
            {
                self.packs_arrived(packs);
            }
            Event::Error {
                request: Some(request),
                ..
            } if Some(*request) == self.packs_request => {
                self.packs_request = None;
            }
            _ => {}
        }
    }

    /// Takes the commands to send to the core. The app calls this after each update.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        let mut commands = std::mem::take(&mut self.outbox);
        commands.extend(self.tiles.take_outbox());
        commands.extend(self.actions.take_outbox());
        commands
    }

    /// Takes what the thread asks the app to do. The app calls this after each update.
    pub fn take_intents(&mut self) -> Vec<Intent> {
        let mut intents = std::mem::take(&mut self.intents);
        intents.extend(
            self.actions
                .take_intents()
                .into_iter()
                .filter_map(|intent| match intent {
                    room::actions::Intent::Forward(message) => Some(Intent::Forward(message)),
                    room::actions::Intent::ViewSource(message) => Some(Intent::ViewSource(message)),
                    room::actions::Intent::EditHistory(message) => {
                        Some(Intent::EditHistory(message))
                    }
                    room::actions::Intent::SaveMedia { source, name } => {
                        Some(Intent::SaveMedia { source, name })
                    }
                    room::actions::Intent::CopyImage(source) => Some(Intent::CopyImage(source)),
                    room::actions::Intent::Report { message, sender } => {
                        Some(Intent::Report { message, sender })
                    }
                    room::actions::Intent::EndPoll(message) => Some(Intent::EndPoll(message)),
                    room::actions::Intent::EditPoll(message) => Some(Intent::EditPoll(message)),
                    room::actions::Intent::Reply(key) => Some(Intent::Reply(key)),
                    room::actions::Intent::Edit(key) => Some(Intent::Edit(key)),
                    room::actions::Intent::Quote(text) => Some(Intent::Quote(text)),
                    // The thread's replies are offered no thread action: the thread is open.
                    room::actions::Intent::OpenThread(_) => None,
                }),
        );
        intents
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            // The app takes these before the screen (see `app::lift`).
            Message::Room(_) => Task::none(),
            Message::Tile(tiles::Message::Download(key)) => {
                if let Some((source, name)) = self.event(&key).and_then(tiles::download_of) {
                    self.intents.push(Intent::SaveMedia { source, name });
                }
                Task::none()
            }
            Message::Tile(tiles::Message::OpenImage(key)) => {
                if let Some(picture) = self.tiles.picture_of(self.list.items(), &key) {
                    self.intents.push(Intent::OpenImage(picture));
                }
                Task::none()
            }
            Message::Tile(tiles::Message::OpenVideo(key)) => {
                if let Some(clip) = self.event(&key).and_then(tiles::video_of) {
                    self.intents.push(Intent::OpenVideo(clip));
                }
                Task::none()
            }
            // The thread view draws no thread link: a click on one is not expected.
            Message::Tile(tiles::Message::Decoration(tiles::decorations::Message::OpenThread(
                _,
            ))) => Task::none(),
            Message::Tile(tiles::Message::Decoration(
                tiles::decorations::Message::EditHistory(event),
            )) => {
                if let Some((room, root)) = self.key().map(|(r, t)| (r.clone(), t.clone())) {
                    self.intents.push(Intent::EditHistory(MessageRef {
                        room,
                        event,
                        thread: Some(root),
                    }));
                }
                Task::none()
            }
            Message::Tile(tiles::Message::Decoration(tiles::decorations::Message::JumpTo(
                event,
            ))) => {
                self.intents.push(Intent::JumpTo(event));
                Task::none()
            }
            Message::Tile(tiles::Message::Jump(choice)) => {
                self.tiles.close_day_menu();
                self.intents.push(Intent::JumpByChoice(choice));
                Task::none()
            }
            Message::Tile(tiles::Message::Quote(room, event)) => {
                self.intents.push(Intent::OpenEvent(room, event));
                Task::none()
            }
            // Playback of voice messages in a thread comes later: the click does nothing here.
            Message::Tile(tiles::Message::Voice(..)) => Task::none(),
            Message::Tile(m) => self.tiles.update(m).map(Message::Tile),
            // The React button toggles the picker of its reply: a press while it is open for that
            // reply closes it.
            Message::Action(room::actions::Message::ReactMore(target)) => {
                self.actions.update(room::actions::Message::CloseMenu);
                if self
                    .reaction_picker
                    .as_ref()
                    .is_some_and(|(open, _)| *open == target)
                {
                    self.reaction_picker = None;
                    Task::none()
                } else {
                    self.open_reaction_picker(target)
                }
            }
            Message::Action(m) => {
                self.actions.update(m);
                self.actions
                    .take_task()
                    .map_or_else(Task::none, |task| task.map(Message::Action))
            }
            Message::ReactionPicker(message) => self.picker_update(message),
            Message::PickerEmoji(message) => {
                self.picker_emoji.update(message).map(Message::PickerEmoji)
            }
            Message::CloseReactionPicker => {
                self.reaction_picker = None;
                Task::none()
            }
            Message::Timeline(m) => {
                let task = self.list.update(m).map(Message::Timeline);
                self.after_list_change(task)
            }
            Message::Close => {
                self.intents.push(Intent::Close);
                Task::none()
            }
        }
    }

    /// Renders the thread: the header, the timeline (or the loading or failed notice while it
    /// is empty), and `composer` at the bottom. `popup_open` is whether a popup of a composer is
    /// open over the timeline panes: the rows then get no hover bar. Empty while no thread is open.
    /// Drawn in the host's message type `M`: the thread's own messages are `M::from(Message)`.
    pub fn view<'a, M: From<Message> + 'a>(
        &'a self,
        ext: &'a Extensions,
        ctx: &ExtCtx<'a>,
        composer: Element<'a, M>,
        popup_open: bool,
    ) -> Element<'a, M> {
        let Some(room) = self.room.as_ref() else {
            return Column::new()
                .width(Length::Fill)
                .height(Length::Fill)
                .into();
        };
        let body: Element<'a, Message> = match self.empty_notice() {
            Some(label) => {
                let tokens = theme::active();
                container(text(label).color(tokens.colors.text_secondary))
                    .center(Length::Fill)
                    .into()
            }
            None => self.timeline_view(room, ext, ctx, popup_open),
        };
        // The timeline keeps the header's horizontal inset, so long lines stop before the panel's
        // right edge and the message rows stay aligned with the composer box.
        let tokens = theme::active();
        let body: Element<'a, Message> = container(body)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding([0.0, tokens.space.x4])
            .into();
        let content: Element<'a, M> = Column::new()
            .width(Length::Fill)
            .height(Length::Fill)
            .push(header().map(M::from))
            .push(body.map(M::from))
            .push(composer)
            .into();
        // The remove confirmation of a reply, as the room view draws it.
        match self.actions.overlay() {
            Some(overlay) => widget::stack(vec![content, overlay.map(remap).map(M::from)]).into(),
            None => content,
        }
    }

    /// Forgets the open thread and its requests. Queued commands and intents are kept: the app
    /// has not taken them yet.
    fn reset(&mut self) {
        self.room = None;
        self.root = None;
        self.list = virtual_list::State::timeline(Vec::new());
        self.tiles.clear();
        self.actions.forget_room();
        self.actions.set_can_redact(false);
        self.reaction_picker = None;
        self.packs_request = None;
        self.paginate = None;
        self.permissions_request = None;
        self.failed = false;
        self.loaded = false;
        self.marked = None;
    }

    /// The notice drawn in place of the timeline while the thread has no rows: the failure, the
    /// empty thread, or the loading text. `None` once the thread has rows.
    fn empty_notice(&self) -> Option<String> {
        if !self.list.items().is_empty() {
            return None;
        }
        Some(if self.failed {
            t!("w6-thread-load-failed")
        } else if self.loaded {
            t!("w6-thread-empty")
        } else {
            t!("w6-thread-loading")
        })
    }

    /// The subscription of the open reaction picker (its search field and its keys). The app
    /// subscribes to it for the whole shell.
    pub fn subscription(&self) -> Subscription<Message> {
        let picker = match self.reaction_picker.as_ref() {
            Some((_, picker)) => picker.subscription().map(Message::ReactionPicker),
            None => Subscription::none(),
        };
        let motion = self.tiles.subscription().map(Message::Tile);
        Subscription::batch([picker, motion])
    }

    /// Opens the reaction picker for `target`, and asks the room's image packs for its custom
    /// emoji. Returns the task that focuses its search field.
    fn open_reaction_picker(&mut self, target: room::actions::Target) -> Task<Message> {
        let request = RequestId::next();
        self.packs_request = Some(request);
        self.outbox
            .push(Command::Timeline(TimelineCmd::GetImagePacks {
                request,
                room: Some(target.room.clone()),
            }));
        let field = widget::Id::new(REACTION_PICKER_FIELD);
        let picker = emoji_picker::State::with_field_id(&self.reaction_recent, field);
        let focus = picker.focus().map(Message::ReactionPicker);
        self.reaction_picker = Some((target, picker));
        focus
    }

    /// Applies the packs the room lists to the open reaction picker, and asks the images of
    /// its custom emoji.
    fn packs_arrived(&mut self, packs: &[ImagePack]) {
        self.packs_request = None;
        if let Some((_, picker)) = self.reaction_picker.as_mut() {
            picker.set_packs(packs.to_vec());
            let commands = room::picker_wants(&mut self.picker_emoji, picker);
            self.outbox.extend(commands);
        }
    }

    /// Applies a message of the reaction picker. A choice toggles its reaction on the reply and
    /// closes the picker; the glyph also goes to the recent reactions.
    fn picker_update(&mut self, message: emoji_picker::Message) -> Task<Message> {
        let Some((target, mut picker)) = self.reaction_picker.take() else {
            return Task::none();
        };
        let task = picker.update(message).map(Message::ReactionPicker);
        let mut closed = false;
        for out in picker.take_outbox() {
            match out {
                emoji_picker::Out::Picked(glyph) => {
                    emoji_picker::recent::push(&mut self.reaction_recent, &glyph);
                    self.toggle_reaction(&target, glyph);
                    closed = true;
                }
                emoji_picker::Out::PickedCustom(emoticon) => {
                    self.toggle_reaction(&target, emoticon.mxc.as_str().to_owned());
                    closed = true;
                }
                emoji_picker::Out::Closed => closed = true,
            }
        }
        if !closed {
            let commands = room::picker_wants(&mut self.picker_emoji, &picker);
            self.outbox.extend(commands);
            self.reaction_picker = Some((target, picker));
        }
        task
    }

    /// Queues the toggle of `reaction` on the reply of `target`.
    fn toggle_reaction(&mut self, target: &room::actions::Target, reaction: String) {
        self.outbox
            .push(Command::Timeline(TimelineCmd::ToggleReaction {
                request: RequestId::next(),
                room: target.room.clone(),
                key: target.key.clone(),
                reaction,
            }));
    }

    /// The event of the thread with this key, if loaded.
    pub fn event(&self, key: &EventKey) -> Option<&EventItem> {
        self.list.items().iter().find_map(|item| match &item.kind {
            TimelineItemKind::Event(event) if &event.key == key => Some(event.as_ref()),
            _ => None,
        })
    }

    /// Runs what a list change asks for: the edge requests, and the read mark. Returns `task` as
    /// it is.
    fn after_list_change(&mut self, task: Task<Message>) -> Task<Message> {
        while let Some(edge) = self.list.take_edge_request() {
            self.request_edge(edge);
        }
        self.tiles
            .set_on_screen(self.list.items(), self.list.visible_range());
        self.mark_read();
        task
    }

    /// Holds the read marker while the window is covered by the app lock: replies that arrive are
    /// not read, and send no receipt. Releasing it marks what is in view.
    pub fn hold_read_marker(&mut self, held: bool) {
        self.marker_held = held;
        self.mark_read();
    }

    /// Marks the thread read up to its newest remote reply, once per reply. A local echo has no
    /// event yet, so it is skipped; nothing is marked while the list is not at its bottom.
    fn mark_read(&mut self) {
        let (Some(room), Some(root)) = (self.room.clone(), self.root.clone()) else {
            return;
        };
        if self.marker_held || self.list.anchor() != Anchor::Bottom {
            return;
        }
        let newest = self
            .list
            .items()
            .iter()
            .rev()
            .find_map(|item| match &item.kind {
                TimelineItemKind::Event(event) => match &event.key {
                    // The root is in the list too: it is not a reply to mark.
                    EventKey::Remote(id) if *id != root => Some(id.clone()),
                    EventKey::Remote(_) | EventKey::Local(_) => None,
                },
                TimelineItemKind::Virtual(_) => None,
            });
        let Some(newest) = newest else {
            return;
        };
        if self.marked.as_ref() == Some(&newest) {
            return;
        }
        self.marked = Some(newest.clone());
        self.outbox
            .push(Command::Timeline(TimelineCmd::MarkThreadRead {
                room,
                root,
                event: newest,
                private: !self.send_read_receipts,
            }));
    }

    /// Answers a load-more request: backwards pagination at the start, nothing at the end.
    fn request_edge(&mut self, edge: Edge) {
        match edge {
            Edge::End => self.list.finish_edge(Edge::End),
            Edge::Start => {
                let (Some(room), Some(root)) = (self.room.clone(), self.root.clone()) else {
                    self.list.finish_edge(Edge::Start);
                    return;
                };
                if self.paginate.is_some() {
                    return;
                }
                let request = RequestId::next();
                self.paginate = Some(request);
                self.outbox
                    .push(Command::Timeline(TimelineCmd::PaginateThread {
                        request,
                        room,
                        root,
                        num_events: PAGE_SIZE,
                    }));
            }
        }
    }

    /// The timeline of the thread, bottom-anchored. Tile messages are sent to the thread.
    fn timeline_view<'a>(
        &'a self,
        room: &'a RoomId,
        ext: &'a Extensions,
        ctx: &ExtCtx<'a>,
        composer_popup: bool,
    ) -> Element<'a, Message> {
        let ctx = *ctx;
        // A popup over the timeline: a composer's, or the GIF picker of the thread's composer.
        let popup_open = composer_popup
            || ctx
                .get::<extras::State>()
                .is_some_and(|extras| extras.gif_picker_open_for(room, self.root.as_ref()));
        let tiles = &self.tiles;
        let actions = &self.actions;
        let reaction_picker = self.reaction_picker.as_ref();
        let picker_images = &self.picker_emoji;
        let row = move |item: &'a TimelineItem| -> Element<'a, Message> {
            let tile = tiles.view(item, room, ext, &ctx);
            match &item.kind {
                TimelineItemKind::Event(event) => {
                    // The picker is drawn on the reply it is open for, from its React button.
                    let picker = reaction_picker
                        .filter(|(target, _)| target.room == *room && target.key == event.key)
                        .map(|(_, picker)| {
                            let images = |mxc: &str| picker_images.image(mxc);
                            emoji_picker::view(picker, &images).map(room::Message::ReactionPicker)
                        });
                    if room::bar_covered(popup_open, picker.is_some()) {
                        return actions
                            .decorate_menu_only(room, event, tile, ext, &ctx)
                            .map(remap);
                    }
                    actions
                        .decorate_with_picker(room, event, tile, ext, &ctx, picker)
                        .map(remap)
                }
                TimelineItemKind::Virtual(_) => tile.map(remap),
            }
        };
        virtual_list::virtual_list(&self.list, row, Message::Timeline)
    }
}

/// The header of the thread: its title and the close button, over a 1 px rule. It is the right
/// panel's card header: 64 px, the title with the same size, weight and colour, the same round
/// close button at the same place.
fn header<'a>() -> Element<'a, Message> {
    let tokens = theme::active();
    let title = text(t!("w6-thread-title"))
        .size(tokens.font.size_heading_sm)
        .font(fonts::weight(tokens.font.weight_semibold))
        .color(tokens.colors.text_primary)
        .wrapping(iced::widget::text::Wrapping::None)
        .width(Length::Fill);
    let close = round_icon_button_labelled(
        Icon::Close,
        IconButtonSize::Small,
        Some(Message::Close),
        &t!("w6-thread-close"),
        Position::Bottom,
    );
    let bar = container(
        row![title, close]
            .spacing(tokens.space.x3)
            .align_y(Vertical::Center),
    )
    .width(Length::Fill)
    .height(Length::Fixed(HEADER_HEIGHT - RULE_THICKNESS))
    .padding([0.0, tokens.space.x4])
    .align_y(Vertical::Center);
    let rule_colour = tokens.colors.separator_primary;
    let rule = container(
        space()
            .width(Length::Fill)
            .height(Length::Fixed(RULE_THICKNESS)),
    )
    .width(Length::Fill)
    .style(move |_: &iced::Theme| container::Style {
        background: Some(iced::Background::Color(rule_colour)),
        ..container::Style::default()
    });
    Column::new()
        .width(Length::Fill)
        .push(bar)
        .push(rule)
        .into()
}

/// Tile messages are built for the room view; in the thread they go to the thread's tiles. The
/// other room messages (extension entries) go to the app as the room's.
fn remap(message: room::Message) -> Message {
    match message {
        room::Message::Tile(m) => Message::Tile(m),
        room::Message::Action(m) => Message::Action(m),
        room::Message::CloseReactionPicker => Message::CloseReactionPicker,
        room::Message::ReactionPicker(m) => Message::ReactionPicker(m),
        other => Message::Room(other),
    }
}

#[cfg(test)]
mod tests;
