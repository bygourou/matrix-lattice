//! Thread view (W6, task 6.8): a panel with the thread's own timeline and a composer slot. The
//! timeline is bottom-anchored and paginated backwards from the newest reply up to the root.
//! The app subscribes to the thread's `ListKey::Thread` list, forwards its diffs and the core
//! events, and sends what the screen queues.

use std::collections::HashSet;

use crate::theme::fonts::text;
use iced::alignment::Vertical;
use iced::widget::{self, Column, container, row, space};
use iced::{Element, Length, Subscription, Task};
use lattice_core::api::media::MediaRef;
use lattice_core::api::timeline::{
    EventItem, EventKey, ImagePack, TimelineCmd, TimelineEvt, TimelineItem, TimelineItemKind,
};
use lattice_core::api::{
    Command, Event, EventId, ListDiff, RequestId, RoomId, RoomsCmd, RoomsEvt, UserId,
};

use crate::app;
use crate::display_prefs::DisplayPrefs;
use crate::extensions::{ExtCtx, Extensions};
use crate::screens::message_dialogs::MessageRef;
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
            outbox: Vec::new(),
            intents: Vec::new(),
        }
    }
}

/// Screen messages.
#[derive(Debug, Clone)]
pub enum Message {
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
    #[cfg(test)]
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
    /// is empty), and `composer` at the bottom. Empty while no thread is open.
    pub fn view<'a>(
        &'a self,
        ext: &'a Extensions,
        ctx: &ExtCtx<'a>,
        composer: Element<'a, app::Message>,
    ) -> Element<'a, app::Message> {
        let Some(room) = self.room.as_ref() else {
            return Column::new()
                .width(Length::Fill)
                .height(Length::Fill)
                .into();
        };
        let body: Element<'a, app::Message> = match self.empty_notice() {
            Some(label) => {
                let tokens = theme::active();
                container(text(label).color(tokens.colors.text_secondary))
                    .center(Length::Fill)
                    .into()
            }
            None => self.timeline_view(room, ext, ctx),
        };
        let content: Element<'a, app::Message> = Column::new()
            .width(Length::Fill)
            .height(Length::Fill)
            .push(header())
            .push(body)
            .push(composer)
            .into();
        // The remove confirmation of a reply, as the room view draws it.
        match self.actions.overlay() {
            Some(overlay) => widget::stack(vec![content, overlay.map(remap)]).into(),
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

    /// Marks the thread read up to its newest remote reply, once per reply. A local echo has no
    /// event yet, so it is skipped; nothing is marked while the list is not at its bottom.
    fn mark_read(&mut self) {
        let (Some(room), Some(root)) = (self.room.clone(), self.root.clone()) else {
            return;
        };
        if self.list.anchor() != Anchor::Bottom {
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
    ) -> Element<'a, app::Message> {
        let extras = ctx.extras;
        let call = ctx.call;
        let tiles = &self.tiles;
        let actions = &self.actions;
        let reaction_picker = self.reaction_picker.as_ref();
        let picker_images = &self.picker_emoji;
        let row = move |item: &'a TimelineItem| -> Element<'a, app::Message> {
            let ctx = ExtCtx { extras, call };
            let tile = tiles.view(item, room, ext, &ctx).map(remap);
            match &item.kind {
                TimelineItemKind::Event(event) => {
                    // The picker is drawn on the reply it is open for, from its React button.
                    let picker = reaction_picker
                        .filter(|(target, _)| target.room == *room && target.key == event.key)
                        .map(|(_, picker)| {
                            let images = |mxc: &str| picker_images.image(mxc);
                            emoji_picker::view(picker, &images).map(|message| {
                                app::Message::Thread(Message::ReactionPicker(message))
                            })
                        });
                    actions
                        .decorate_with_picker(room, event, tile, ext, &ctx, picker)
                        .map(remap)
                }
                TimelineItemKind::Virtual(_) => tile,
            }
        };
        virtual_list::virtual_list(&self.list, row, |message| {
            app::Message::Thread(Message::Timeline(message))
        })
    }
}

/// The header of the thread: its title and the close button, over a 1 px rule. It is the right
/// panel's card header: 64 px, the title with the same size, weight and colour, the same round
/// close button at the same place.
fn header<'a>() -> Element<'a, app::Message> {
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
        Some(app::Message::Thread(Message::Close)),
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

/// Tile messages are built for the room view; in the thread they go to the thread's tiles.
fn remap(message: app::Message) -> app::Message {
    match message {
        app::Message::Room(room::Message::Tile(m)) => app::Message::Thread(Message::Tile(m)),
        app::Message::Room(room::Message::Action(m)) => app::Message::Thread(Message::Action(m)),
        app::Message::Room(room::Message::CloseReactionPicker) => {
            app::Message::Thread(Message::CloseReactionPicker)
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_core::api::timeline::{
        FileInfo, MessageContent, MessageKind, TimelineContent, TimelineItemId,
    };
    use lattice_core::api::{Area, ErrorKind, MxcUri, UserId};

    fn thread_room() -> RoomId {
        RoomId::from("!design:lattice.test")
    }

    fn root(id: &str) -> EventId {
        EventId::from(id)
    }

    /// A reply of the thread, with the event ID `id`.
    fn reply(id: &str) -> TimelineItem {
        TimelineItem {
            id: TimelineItemId(id.to_owned()),
            kind: TimelineItemKind::Event(Box::new(EventItem {
                key: EventKey::Remote(EventId::from(id)),
                sender: UserId::from("@alice:lattice.test"),
                sender_name: Some("Alice".to_owned()),
                sender_avatar: None,
                timestamp_ms: 0,
                is_own: false,
                content: TimelineContent::Message(MessageContent {
                    body: "Hello".to_owned(),
                    formatted_html: None,
                    kind: MessageKind::Text,
                }),
                reactions: Vec::new(),
                read_by: Vec::new(),
                send_state: None,
                edited: false,
                in_reply_to: None,
                thread_root: Some(root("$root")),
                thread_summary: None,
                shield: None,
                can_edit: false,
                can_reply: true,
                redaction_pending: false,
                redaction: None,
            })),
        }
    }

    /// The request of the thread pagination in the outbox. Takes the outbox.
    fn paginate_request(state: &mut State) -> RequestId {
        state
            .take_outbox()
            .into_iter()
            .find_map(|command| match command {
                Command::Timeline(TimelineCmd::PaginateThread { request, .. }) => Some(request),
                _ => None,
            })
            .expect("a thread pagination request")
    }

    fn paginate_count(outbox: &[Command]) -> usize {
        outbox
            .iter()
            .filter(|command| {
                matches!(
                    command,
                    Command::Timeline(TimelineCmd::PaginateThread { .. })
                )
            })
            .count()
    }

    #[test]
    fn open_queues_paginate_once() {
        let mut state = State::default();
        state.open(thread_room(), root("$root"));
        let outbox = state.take_outbox();
        assert_eq!(paginate_count(&outbox), 1, "{outbox:?}");
        assert!(
            outbox.iter().any(|command| matches!(
                command,
                Command::Timeline(TimelineCmd::PaginateThread { num_events, .. })
                    if *num_events == PAGE_SIZE
            )),
            "{outbox:?}"
        );
    }

    #[test]
    fn open_same_thread_twice_is_noop() {
        let mut state = State::default();
        state.open(thread_room(), root("$root"));
        state.take_outbox();
        state.open(thread_room(), root("$root"));
        assert!(state.take_outbox().is_empty());
        assert_eq!(
            state
                .key()
                .map(|(room, root)| (room.as_str(), root.as_str())),
            Some(("!design:lattice.test", "$root"))
        );
    }

    #[test]
    fn open_other_thread_resets() {
        let mut state = State::default();
        state.open(thread_room(), root("$first"));
        state.take_outbox();
        let _ = state.on_diff(ListDiff::Reset(vec![reply("$r1")]));
        state.open(thread_room(), root("$second"));
        assert!(state.list.items().is_empty());
        let outbox = state.take_outbox();
        assert_eq!(paginate_count(&outbox), 1, "{outbox:?}");
        assert!(
            outbox.iter().any(|command| matches!(
                command,
                Command::Timeline(TimelineCmd::PaginateThread { root, .. })
                    if root.as_str() == "$second"
            )),
            "{outbox:?}"
        );
        assert_eq!(state.key().map(|(_, root)| root.as_str()), Some("$second"));
    }

    #[test]
    fn diff_fills_list_when_open() {
        let mut state = State::default();
        state.open(thread_room(), root("$root"));
        state.take_outbox();
        let _ = state.on_diff(ListDiff::Reset(vec![reply("$r1"), reply("$r2")]));
        assert_eq!(state.list.items().len(), 2);
    }

    #[test]
    fn diff_ignored_when_closed() {
        let mut state = State::default();
        let _ = state.on_diff(ListDiff::Reset(vec![reply("$r1")]));
        assert!(state.list.items().is_empty());
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn paginated_answer_clears_request() {
        let mut state = State::default();
        state.open(thread_room(), root("$root"));
        let request = paginate_request(&mut state);
        let _ = state.on_event(&Event::Timeline(TimelineEvt::Paginated {
            request,
            room: thread_room(),
            hit_start: false,
        }));
        assert!(state.paginate.is_none());
        assert!(!state.failed);
        assert!(state.key().is_some());
    }

    #[test]
    fn error_answer_sets_failed() {
        let mut state = State::default();
        state.open(thread_room(), root("$root"));
        let request = paginate_request(&mut state);
        let _ = state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert!(state.paginate.is_none());
        assert!(state.failed);
    }

    #[test]
    fn close_queues_intent() {
        let mut state = State::default();
        state.open(thread_room(), root("$root"));
        state.take_outbox();
        let _ = state.update(Message::Close);
        assert_eq!(state.take_intents(), vec![Intent::Close]);
    }

    #[test]
    fn close_resets_state() {
        let mut state = State::default();
        state.open(thread_room(), root("$root"));
        let _ = state.on_diff(ListDiff::Reset(vec![reply("$r1")]));
        state.close();
        assert!(state.key().is_none());
        assert!(state.room.is_none());
        assert!(state.root.is_none());
        assert!(state.list.items().is_empty());
        assert!(state.paginate.is_none());
        assert!(!state.failed);
        let _ = state.on_diff(ListDiff::Reset(vec![reply("$r2")]));
        assert!(state.list.items().is_empty());
    }

    #[test]
    fn remap_routes_tile_messages_to_thread() {
        let id = TimelineItemId("$r1".to_owned());
        let mapped = remap(app::Message::Room(room::Message::Tile(
            tiles::Message::ToggleGroup(id),
        )));
        assert!(
            matches!(
                mapped,
                app::Message::Thread(Message::Tile(tiles::Message::ToggleGroup(_)))
            ),
            "{mapped:?}"
        );
        let close = remap(app::Message::Thread(Message::Close));
        assert!(
            matches!(close, app::Message::Thread(Message::Close)),
            "{close:?}"
        );
    }

    /// A file reply of the thread with the event ID `id`, named `filename`.
    fn file_reply(id: &str, filename: &str) -> TimelineItem {
        let mut row = reply(id);
        if let TimelineItemKind::Event(event) = &mut row.kind {
            event.content = TimelineContent::Message(MessageContent {
                body: filename.to_owned(),
                formatted_html: None,
                kind: MessageKind::File(FileInfo {
                    source: MediaRef {
                        uri: MxcUri::from("mxc://example.org/notes"),
                        source_json: "{}".to_owned(),
                    },
                    filename: Some(filename.to_owned()),
                    size: None,
                    mimetype: None,
                }),
            });
        }
        row
    }

    /// A picture reply of `id`, from alice, with a declared size of 640 by 480.
    fn image_reply(id: &str) -> TimelineItem {
        let mut row = reply(id);
        if let TimelineItemKind::Event(event) = &mut row.kind {
            event.content = TimelineContent::Message(MessageContent {
                body: "photo.png".to_owned(),
                formatted_html: None,
                kind: MessageKind::Image(lattice_core::api::timeline::ImageInfo {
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
            });
        }
        row
    }

    #[test]
    fn thread_image_click_queues_open_image() {
        let mut state = State::default();
        state.open(thread_room(), root("$root"));
        state.take_outbox();
        let _ = state.on_diff(ListDiff::Reset(vec![image_reply("$photo")]));
        let _ = state.update(Message::Tile(tiles::Message::OpenImage(EventKey::Remote(
            EventId::from("$photo"),
        ))));
        let intents = state.take_intents();
        assert!(
            intents.iter().any(|intent| matches!(
                intent,
                Intent::OpenImage(picture)
                    if picture.source.uri.as_str() == "mxc://example.org/photo"
                        && picture.name == "photo.png"
                        && picture.declared == Some((640, 480))
            )),
            "{intents:?}"
        );
    }

    #[test]
    fn reply_quote_click_asks_for_a_jump() {
        let mut state = State::default();
        state.open(thread_room(), root("$root"));
        state.take_outbox();
        let _ = state.update(Message::Tile(tiles::Message::Decoration(
            tiles::decorations::Message::JumpTo(EventId::from("$quoted")),
        )));
        assert_eq!(
            state.take_intents(),
            vec![Intent::JumpTo(EventId::from("$quoted"))]
        );
    }

    #[test]
    fn thread_day_separator_offers_the_jump_menu() {
        let mut state = State::default();
        state.open(thread_room(), root("$root"));
        state.take_outbox();
        let _ = state.update(Message::Tile(tiles::Message::DayMenu(Some(86_400_000))));
        assert_eq!(state.tiles.day_menu(), Some(86_400_000));
    }

    #[test]
    fn thread_jump_choice_asks_the_app_for_the_room_jump() {
        let mut state = State::default();
        state.open(thread_room(), root("$root"));
        state.take_outbox();
        let _ = state.update(Message::Tile(tiles::Message::DayMenu(Some(86_400_000))));
        let _ = state.update(Message::Tile(tiles::Message::Jump(
            room::jump::Choice::Beginning,
        )));
        assert_eq!(state.tiles.day_menu(), None, "the menu closes on a choice");
        assert_eq!(
            state.take_intents(),
            vec![Intent::JumpByChoice(room::jump::Choice::Beginning)]
        );
    }

    #[test]
    fn thread_download_queues_save_media() {
        let mut state = State::default();
        state.open(thread_room(), root("$root"));
        state.take_outbox();
        let _ = state.on_diff(ListDiff::Reset(vec![file_reply("$file", "notes.pdf")]));
        let _ = state.update(Message::Tile(tiles::Message::Download(EventKey::Remote(
            EventId::from("$file"),
        ))));
        let intents = state.take_intents();
        assert!(
            intents.iter().any(|intent| matches!(
                intent,
                Intent::SaveMedia { source, name }
                    if source.uri.as_str() == "mxc://example.org/notes" && name == "notes.pdf"
            )),
            "{intents:?}"
        );
    }

    #[test]
    fn paginated_empty_thread_shows_empty_state() {
        let mut state = State::default();
        state.open(thread_room(), root("$root"));
        let request = paginate_request(&mut state);
        let _ = state.on_event(&Event::Timeline(TimelineEvt::Paginated {
            request,
            room: thread_room(),
            hit_start: true,
        }));
        assert!(state.list.items().is_empty());
        assert_eq!(state.empty_notice().as_deref(), Some("No replies yet."));
    }

    /// The target of a tile action on the reply `id` of the thread room.
    fn reply_target(id: &str) -> room::actions::Target {
        room::actions::Target {
            room: thread_room(),
            key: EventKey::Remote(EventId::from(id)),
        }
    }

    #[test]
    fn reply_actions_queue_intents_carrying_the_root() {
        let mut state = State::default();
        state.open(thread_room(), root("$root"));
        state.take_outbox();
        let _ = state.update(Message::Action(room::actions::Message::Forward(
            reply_target("$r1"),
        )));
        let _ = state.update(Message::Action(room::actions::Message::ViewSource(
            reply_target("$r1"),
        )));
        let _ = state.update(Message::Action(room::actions::Message::Report {
            target: reply_target("$r1"),
            sender: UserId::from("@alice:lattice.test"),
        }));
        let message = MessageRef {
            room: thread_room(),
            event: EventId::from("$r1"),
            thread: Some(root("$root")),
        };
        assert_eq!(
            state.take_intents(),
            vec![
                Intent::Forward(message.clone()),
                Intent::ViewSource(message.clone()),
                Intent::Report {
                    message,
                    sender: UserId::from("@alice:lattice.test"),
                },
            ]
        );
    }

    #[test]
    fn edited_marker_in_thread_queues_edit_history_with_the_root() {
        let mut state = State::default();
        state.open(thread_room(), root("$root"));
        state.take_outbox();
        let _ = state.update(Message::Tile(tiles::Message::Decoration(
            tiles::decorations::Message::EditHistory(EventId::from("$r1")),
        )));
        assert_eq!(
            state.take_intents(),
            vec![Intent::EditHistory(MessageRef {
                room: thread_room(),
                event: EventId::from("$r1"),
                thread: Some(root("$root")),
            })]
        );
    }

    /// The power levels of `room` for a user at `own_level`, redacting from `redact`.
    fn permissions_event(request: RequestId, own_level: i64, redact: i64) -> Event {
        Event::Rooms(RoomsEvt::Permissions {
            request,
            permissions: lattice_core::api::rooms::Permissions {
                room: thread_room(),
                defaults: lattice_core::api::rooms::PowerDefaults {
                    users_default: 0,
                    events_default: 0,
                    state_default: 50,
                    ban: 50,
                    kick: 50,
                    invite: 0,
                    redact,
                },
                events: Vec::new(),
                users: Vec::new(),
                own_level,
            },
        })
    }

    #[test]
    fn opening_a_thread_asks_for_our_power_levels_and_applies_them() {
        let mut state = State::default();
        state.open(thread_room(), root("$root"));
        let request = state
            .take_outbox()
            .into_iter()
            .find_map(|command| match command {
                Command::Rooms(RoomsCmd::GetPermissions { request, .. }) => Some(request),
                _ => None,
            })
            .expect("a GetPermissions command");
        assert!(
            !state.actions.can_redact(),
            "no moderation before the answer"
        );
        let _ = state.on_event(&permissions_event(request, 50, 50));
        assert!(
            state.actions.can_redact(),
            "a moderator may remove others' replies"
        );
        // A newer open of the thread asks again; a plain member gets no Remove on others.
        state.open(thread_room(), root("$second"));
        let request = state
            .take_outbox()
            .into_iter()
            .find_map(|command| match command {
                Command::Rooms(RoomsCmd::GetPermissions { request, .. }) => Some(request),
                _ => None,
            })
            .expect("a GetPermissions command");
        let _ = state.on_event(&permissions_event(request, 0, 50));
        assert!(!state.actions.can_redact());
    }

    #[test]
    fn remove_on_a_reply_asks_first_then_redacts_it() {
        let mut state = State::default();
        state.open(thread_room(), root("$root"));
        state.take_outbox();
        let _ = state.update(Message::Action(room::actions::Message::AskRemove(
            reply_target("$r1"),
        )));
        assert!(state.actions.overlay().is_some(), "the confirmation opens");
        assert!(
            state.take_outbox().is_empty(),
            "nothing is removed before the confirmation"
        );
        let _ = state.update(Message::Action(room::actions::Message::ConfirmRemove));
        let redacted: Vec<EventKey> = state
            .take_outbox()
            .into_iter()
            .filter_map(|command| match command {
                Command::Timeline(TimelineCmd::Redact { key, .. }) => Some(key),
                _ => None,
            })
            .collect();
        assert_eq!(redacted, vec![EventKey::Remote(EventId::from("$r1"))]);
        assert!(state.actions.overlay().is_none(), "the confirmation closes");
    }

    #[test]
    fn reopened_thread_carries_its_own_root() {
        let mut state = State::default();
        state.open(thread_room(), root("$root"));
        let _ = state.update(Message::Action(room::actions::Message::OpenMenu {
            target: reply_target("$r1"),
            at: iced::Point::new(1.0, 2.0),
        }));
        state.close();
        state.open(thread_room(), root("$second"));
        let _ = state.update(Message::Action(room::actions::Message::Forward(
            reply_target("$r2"),
        )));
        let intents = state.take_intents();
        assert_eq!(
            intents,
            vec![Intent::Forward(MessageRef {
                room: thread_room(),
                event: EventId::from("$r2"),
                thread: Some(root("$second")),
            })]
        );
    }

    #[test]
    fn event_finds_loaded_reply() {
        let mut state = State::default();
        state.open(thread_room(), root("$root"));
        state.take_outbox();
        let _ = state.on_diff(ListDiff::Reset(vec![reply("$r1")]));
        assert!(
            state
                .event(&EventKey::Remote(EventId::from("$r1")))
                .is_some()
        );
        assert!(
            state
                .event(&EventKey::Remote(EventId::from("$missing")))
                .is_none()
        );
    }

    /// Display preferences with only the read receipts switch set.
    fn receipts(send_read_receipts: bool) -> DisplayPrefs {
        DisplayPrefs {
            send_read_receipts,
            ..DisplayPrefs::default()
        }
    }

    /// The read marks in the outbox, as (root, event, private). Takes nothing from the outbox.
    fn read_marks(outbox: &[Command]) -> Vec<(EventId, EventId, bool)> {
        outbox
            .iter()
            .filter_map(|command| match command {
                Command::Timeline(TimelineCmd::MarkThreadRead {
                    root,
                    event,
                    private,
                    ..
                }) => Some((root.clone(), event.clone(), *private)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn thread_marks_newest_remote_reply_read() {
        let mut state = State::default();
        state.set_prefs(receipts(true));
        state.open(thread_room(), root("$root"));
        state.take_outbox();

        let _ = state.on_diff(ListDiff::Reset(vec![reply("$r1"), reply("$r2")]));

        assert_eq!(
            read_marks(&state.take_outbox()),
            vec![(root("$root"), root("$r2"), false)]
        );
    }

    #[test]
    fn thread_mark_read_private_when_receipts_off() {
        let mut state = State::default();
        state.set_prefs(receipts(false));
        state.open(thread_room(), root("$root"));
        state.take_outbox();

        let _ = state.on_diff(ListDiff::Reset(vec![reply("$r1")]));

        assert_eq!(
            read_marks(&state.take_outbox()),
            vec![(root("$root"), root("$r1"), true)]
        );
    }

    #[test]
    fn thread_mark_read_skips_local_echo() {
        let mut state = State::default();
        state.set_prefs(receipts(true));
        state.open(thread_room(), root("$root"));
        state.take_outbox();
        let mut echo = reply("$local");
        if let TimelineItemKind::Event(event) = &mut echo.kind {
            event.key = EventKey::Local("txn-1".to_owned());
        }

        let _ = state.on_diff(ListDiff::Reset(vec![reply("$r1"), echo]));

        assert_eq!(
            read_marks(&state.take_outbox()),
            vec![(root("$root"), root("$r1"), false)]
        );
    }

    #[test]
    fn thread_mark_read_skips_root() {
        let mut state = State::default();
        state.set_prefs(receipts(true));
        state.open(thread_room(), root("$root"));
        state.take_outbox();

        let _ = state.on_diff(ListDiff::Reset(vec![reply("$root")]));
        assert!(read_marks(&state.take_outbox()).is_empty());

        let _ = state.on_diff(ListDiff::Append(vec![reply("$r1")]));
        assert_eq!(
            read_marks(&state.take_outbox()),
            vec![(root("$root"), root("$r1"), false)]
        );
    }

    #[test]
    fn thread_mark_read_not_repeated_for_same_event() {
        let mut state = State::default();
        state.set_prefs(receipts(true));
        state.open(thread_room(), root("$root"));
        state.take_outbox();
        let _ = state.on_diff(ListDiff::Reset(vec![reply("$r1")]));
        state.take_outbox();

        let _ = state.on_diff(ListDiff::Append(Vec::new()));
        assert!(read_marks(&state.take_outbox()).is_empty());

        let _ = state.on_diff(ListDiff::Append(vec![reply("$r2")]));
        assert_eq!(
            read_marks(&state.take_outbox()),
            vec![(root("$root"), root("$r2"), false)]
        );
    }

    #[test]
    fn remap_routes_tile_actions_to_thread() {
        let mapped = remap(app::Message::Room(room::Message::Action(
            room::actions::Message::Forward(reply_target("$r1")),
        )));
        assert!(
            matches!(
                mapped,
                app::Message::Thread(Message::Action(room::actions::Message::Forward(_)))
            ),
            "{mapped:?}"
        );
    }

    /// The image packs listing in `outbox`, if any.
    fn packs_listing(outbox: &[Command]) -> Option<RequestId> {
        outbox.iter().find_map(|command| match command {
            Command::Timeline(TimelineCmd::GetImagePacks { request, .. }) => Some(*request),
            _ => None,
        })
    }

    /// The toggles of a reaction on the reply `$r1` in `outbox`: the reaction keys, in order.
    fn toggled_on_r1(outbox: &[Command]) -> Vec<String> {
        outbox
            .iter()
            .filter_map(|command| match command {
                Command::Timeline(TimelineCmd::ToggleReaction {
                    room,
                    key,
                    reaction,
                    ..
                }) if *room == thread_room() && *key == EventKey::Remote(root("$r1")) => {
                    Some(reaction.clone())
                }
                _ => None,
            })
            .collect()
    }

    /// The thread `$root` open with its reply `$r1`, and the reaction picker opened on `$r1`
    /// from its React button. Returns the request of its packs listing.
    fn open_thread_picker(state: &mut State) -> RequestId {
        state.open(thread_room(), root("$root"));
        let _ = state.on_diff(ListDiff::Reset(vec![reply("$r1")]));
        let _ = state.take_outbox();
        let _ = state.update(Message::Action(room::actions::Message::ReactMore(
            reply_target("$r1"),
        )));
        packs_listing(&state.take_outbox()).expect("a packs listing")
    }

    #[test]
    fn react_more_on_a_reply_opens_its_picker() {
        let mut state = State::default();
        let _ = open_thread_picker(&mut state);
        assert_eq!(
            state.reaction_picker.as_ref().map(|(target, _)| target),
            Some(&reply_target("$r1"))
        );
    }

    #[test]
    fn picking_glyph_in_thread_toggles_the_reply_reaction() {
        let mut state = State::default();
        let _ = open_thread_picker(&mut state);
        let (emoji, glyph) = emoji_picker::data::lookup("👍").expect("the thumbs up");
        let cell = emoji_picker::Cell { emoji, glyph };
        let _ = state.update(Message::ReactionPicker(emoji_picker::Message::Pick(cell)));
        assert_eq!(toggled_on_r1(&state.take_outbox()), [glyph.to_owned()]);
        assert!(state.reaction_picker.is_none());
    }

    #[test]
    fn react_more_again_closes_the_thread_picker() {
        let mut state = State::default();
        let _ = open_thread_picker(&mut state);
        let _ = state.update(Message::Action(room::actions::Message::ReactMore(
            reply_target("$r1"),
        )));
        assert!(state.reaction_picker.is_none());
    }

    #[test]
    fn packs_answer_reaches_the_thread_picker() {
        let mut state = State::default();
        let request = open_thread_picker(&mut state);
        let zorb = lattice_core::api::timeline::Emoticon {
            shortcode: "zorb".to_owned(),
            mxc: lattice_core::api::MxcUri::from("mxc://h/zorb"),
            body: None,
        };
        let _ = state.on_event(&Event::Timeline(TimelineEvt::ImagePacks {
            request,
            room: Some(thread_room()),
            packs: vec![ImagePack {
                id: "room/zorbs".to_owned(),
                name: "Zorbs".to_owned(),
                avatar: None,
                emoticons: vec![zorb],
            }],
        }));
        let packs = state
            .reaction_picker
            .as_ref()
            .map(|(_, picker)| picker.packs().len());
        assert_eq!(packs, Some(1));
        assert!(state.packs_request.is_none());
    }

    #[test]
    fn reply_and_edit_actions_queue_thread_intents_with_the_key() {
        let mut state = State::default();
        state.open(thread_room(), root("$root"));
        let _ = state.take_outbox();
        state
            .actions
            .update(room::actions::Message::Edit(reply_target("$r1")));
        state
            .actions
            .update(room::actions::Message::Reply(reply_target("$r1")));
        assert_eq!(
            state.take_intents(),
            vec![
                Intent::Edit(EventKey::Remote(root("$r1"))),
                Intent::Reply(EventKey::Remote(root("$r1"))),
            ]
        );
    }
}
