//! Room view (W6): header, timeline, jump-to-bottom and jump-to-unread pills, typing line, file
//! drop, and the invite / join screen for a room we are not in. The room view owns the
//! timeline list and the commands it needs; the app forwards core events and diffs to it and
//! sends what it queues.

mod header;
pub mod home;
mod invite;

pub mod actions;
pub mod jump;
pub mod live_share;
pub mod tiles;

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

use chrono::TimeZone;
use iced::widget::{self, Column, container, row, stack, text};
use iced::{Element, Length, Subscription, Task, event, window};
use lattice_core::api::media::MediaRef;
use lattice_core::api::rooms::{Membership, RoomSummary};
use lattice_core::api::timeline::{
    EventItem, EventKey, ImagePack, SendState, StateChange, TimelineCmd, TimelineContent,
    TimelineEvt, TimelineItem, TimelineItemKind, VirtualItem,
};
use lattice_core::api::{
    Command, ErrorKind, Event, EventId, ListDiff, RequestId, RoomId, RoomsCmd, RoomsEvt, UserId,
};

use crate::app;
use crate::display_prefs::DisplayPrefs;
use crate::extensions::{ExtCtx, Extensions};
use crate::screens::extras::streamer;
use crate::screens::message_dialogs::MessageRef;
use crate::t;
use crate::theme;
use crate::widgets::button;
use crate::widgets::effects;
use crate::widgets::emoji_picker;
use crate::widgets::media::lightbox::Picture;
use crate::widgets::media::video_player::VideoClip;
use crate::widgets::media::voice_tile::VoiceProgress;
use crate::widgets::modal::modal;
use crate::widgets::motion;
use crate::widgets::time::{format_day, local_zone, now_ms};
use crate::widgets::virtual_list::{self, Anchor, Edge};

/// Events requested per backwards pagination.
const PAGE_SIZE: u16 = 50;

/// How long a jump's highlight stays on its event before it clears by itself.
const HIGHLIGHT_FOR: Duration = Duration::from_secs(5);

/// The search field of the reaction picker: its own id, apart from the composer's picker.
const REACTION_PICKER_FIELD: &str = "w11-reaction-picker-search";

/// A jump to an event, pending until the timeline shows it.
#[derive(Debug)]
struct Jump {
    /// The room the event is in.
    room: RoomId,
    /// The event to scroll to.
    event: EventId,
    /// Whether the core answered the focus: the list then carries the event once it is loaded.
    confirmed: bool,
}

/// What a focus request asks the core for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Target {
    /// Focus on an event: a jump to a message the timeline does not have yet.
    Event(EventId),
    /// Return to the live end: "Jump to present", or the return a jump to a loaded event
    /// settles. `keep_highlight` is set when such a jump came after the request: that jump owns
    /// the highlight, so the answer must not clear it.
    Present { keep_highlight: bool },
}

/// The focus requests to the core. One is in flight at a time: the core may answer out of order,
/// so a newer target waits in `queued` until the answer to the request in flight comes.
#[derive(Debug, Default)]
struct Focus {
    /// The request the core is answering, and what it asked for.
    in_flight: Option<(RequestId, Target)>,
    /// The latest target asked for while a request was in flight: sent once it answers.
    queued: Option<Target>,
}

/// Screen state.
#[derive(Debug)]
pub struct State {
    /// The tiles of the timeline (6.4b2).
    pub tiles: tiles::State,
    /// The tile actions: hover bar and context menu (6.4c1).
    pub actions: actions::State,
    /// The timeline of the open room, bottom-anchored.
    list: virtual_list::State<TimelineItem>,
    /// Users typing in the open room.
    typing: Vec<UserId>,
    /// The names of the typing users as the timeline shows them, computed when the typing users
    /// or the timeline change. The streamer mode is applied when the line is drawn.
    typing_names: Vec<String>,
    /// Index of the read marker (the first unread message), computed when the timeline changes.
    read_marker: Option<usize>,
    /// The open room, as the room list last reported it.
    room: Option<RoomSummary>,
    /// The invite / join screen, for a room we are not in.
    invite: invite::State,
    /// The backwards pagination in flight.
    paginate_request: Option<RequestId>,
    /// The room settings asked on open, for the link previews (see `tiles`).
    settings_request: Option<RequestId>,
    /// The room that replaced the open room after an upgrade, when the core knows it. Shown in
    /// a banner with a link to it.
    successor: Option<RoomId>,
    /// The successor asked for, while the core has not answered.
    successor_request: Option<RequestId>,
    /// The event up to which the timeline was last marked read.
    marked: Option<EventKey>,
    /// The account display settings: the timestamps, the hidden events, the typing line and
    /// the read receipts. Kept across rooms.
    prefs: DisplayPrefs,
    /// Commands to send to the core, taken by the app after each update.
    outbox: Vec<Command>,
    /// Requests to the app, taken by the app after each update.
    intents: Vec<Intent>,
    /// The jump to an event in progress, if any.
    jump: Option<Jump>,
    /// The search for the first event at or after a date, while the core answers it.
    date_search: Option<jump::Search>,
    /// The "Jump to date…" dialog, while it is open.
    date_entry: Option<jump::Entry>,
    /// The event the last jump landed on, drawn on the selected background until the next
    /// jump, the return to the live end (by the button or a scroll, when not focused), a failed
    /// jump, or the room change.
    highlighted: Option<EventId>,
    /// Counts the highlights set: the expiry of a highlight clears it only while it is the
    /// current one.
    highlight_generation: u64,
    /// Whether the core timeline is focused on an event rather than the live end (after a
    /// jump's `Focused`): the "Jump to present" button shows while it is.
    focused: bool,
    /// The focus requests to the core: one in flight, and the latest target waiting after it.
    focus: Focus,
    /// The request for the event of the read marker, sent when the marker is not loaded.
    fully_read: Option<RequestId>,
    /// The reaction picker of a message, while it is open: the message reacted to, and the
    /// picker (see [`State::open_reaction_picker`]).
    reaction_picker: Option<(actions::Target, emoji_picker::State)>,
    /// The image packs of the room asked for the reaction picker: only its answer is applied.
    packs_request: Option<RequestId>,
    /// The custom emoji of the reaction picker's packs, by `mxc://` URI. Its own cache: the
    /// tiles keep theirs for the reactions they draw.
    picker_emoji: tiles::Emoji,
    /// The reactions picked from the reaction picker, most recent first. Kept for the session.
    reaction_recent: Vec<String>,
    /// The session the home page greets (F64a), set by the app from its own profile. `None`
    /// while logged out.
    me: Option<home::Me>,
    /// The live share the user runs in the open room, set by the app: its bar shows above the
    /// timeline, with a Stop button.
    live_share: Option<live_share::Banner>,
    /// The events pinned in the open room, as the core last listed them. The tile actions offer
    /// Unpin for them.
    pinned: HashSet<EventId>,
    /// The pinned events asked for: only its answer is applied, a newer request replaces it.
    pinned_request: Option<RequestId>,
    /// The room whose pinned events were asked for, taken by the app so the pinned page of the
    /// right panel lists them again.
    pins_requested: Option<RoomId>,
    /// The chat effect playing over the timeline, started by the last live message that has one.
    chat_effect: Option<effects::Trigger>,
    /// How many chat effects started in this session: each one gets a new id, so it restarts.
    effects_started: u64,
}

impl Default for State {
    fn default() -> Self {
        Self {
            tiles: tiles::State::default(),
            actions: actions::State::default(),
            list: virtual_list::State::timeline(Vec::new()),
            typing: Vec::new(),
            typing_names: Vec::new(),
            read_marker: None,
            room: None,
            invite: invite::State::default(),
            paginate_request: None,
            settings_request: None,
            successor: None,
            successor_request: None,
            marked: None,
            prefs: DisplayPrefs::default(),
            outbox: Vec::new(),
            intents: Vec::new(),
            jump: None,
            date_search: None,
            date_entry: None,
            highlighted: None,
            highlight_generation: 0,
            focused: false,
            focus: Focus::default(),
            fully_read: None,
            reaction_picker: None,
            packs_request: None,
            picker_emoji: tiles::Emoji::default(),
            reaction_recent: Vec::new(),
            me: None,
            live_share: None,
            pinned: HashSet::new(),
            pinned_request: None,
            pins_requested: None,
            chat_effect: None,
            effects_started: 0,
        }
    }
}

/// Screen messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// A message of a tile (6.4b2).
    Tile(tiles::Message),
    /// A message of the tile actions (6.4c1).
    Action(actions::Message),
    /// A message of the timeline list (scrolling, measures).
    Timeline(virtual_list::Message),
    /// A button of the invite / join screen.
    Invite(invite::Message),
    /// Scroll to the first unread message (its read marker). When the marker is not loaded, the
    /// core is asked where it is, and the answer jumps to it.
    JumpToUnread,
    /// The highlight's timeout ran out. Clears the highlight only when the generation is the
    /// current one (a newer highlight keeps its own timeout).
    HighlightExpired(u64),
    /// Scroll to the newest message.
    JumpToBottom,
    /// Return from a jump to the live end: the core timeline is re-opened without focus.
    JumpToPresent,
    /// The header's room info button.
    ToggleRightPanel,
    /// The live share bar's Stop button.
    StopLiveLocation,
    /// The header's search button.
    OpenSearch,
    /// The header's notifications bell.
    OpenNotifications,
    /// The home page's "Send a Direct Message" button.
    StartChat,
    /// The home page's "Explore Public Rooms" button.
    ExploreRooms,
    /// The home page's "Create a Group Chat" button.
    NewRoom,
    /// A file was dropped on the window.
    FileDropped(PathBuf),
    /// The tombstone banner's link: opens the room that replaced the open room.
    OpenSuccessor,
    /// A message of the "Jump to date…" dialog.
    Date(jump::Message),
    /// A message of the reaction picker (opened by the React button of a message).
    ReactionPicker(emoji_picker::Message),
    /// A message of the reaction picker's custom emoji cache.
    PickerEmoji(tiles::EmojiMsg),
    /// The reaction picker closes without a choice (the dialog's close button or its backdrop).
    CloseReactionPicker,
}

/// What the room view asks the app to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Intent {
    /// Open or close the right panel (the header's room info button).
    ToggleRightPanel,
    /// Open the message search (the header's search button, Ctrl+F).
    OpenSearch,
    /// Open the notifications page of the right panel (the header's bell).
    OpenNotifications,
    /// Start a chat (the home page's button): the room list's "Start new chat" entry.
    StartChat,
    /// Explore the public rooms (the home page's button): the room list's "Explore public rooms".
    ExploreRooms,
    /// Create a room (the home page's button): the room list's "New room" entry.
    NewRoom,
    /// Files were dropped on the room: upload them (the upload dialog is 6.5b).
    UploadFiles(Vec<std::path::PathBuf>),
    /// Reply to an event (the composer is 6.5a).
    Reply(EventKey),
    /// Edit one of the user's events (the composer is 6.5a).
    Edit(EventKey),
    /// Quote a message in the composer: the text is already quoted (`> ` per line).
    Quote(String),
    /// Save a file of the timeline under `name` (the save dialog is the app's).
    SaveMedia {
        /// The file.
        source: MediaRef,
        /// The name it is saved under.
        name: String,
    },
    /// Open a picture or a sticker of the timeline in the lightbox (the app fetches the file).
    OpenImage(Picture),
    /// Open a video of the timeline in the video view (the app fetches the file).
    OpenVideo(VideoClip),
    /// Play, pause or seek the voice message `key` (the play button or the waveform of its
    /// tile). The app plays `source`, and tells the timeline the progress with
    /// [`State::set_voice`]: only the tile of the message that plays shows it.
    Voice {
        /// The voice message.
        key: EventKey,
        /// Its recording.
        source: MediaRef,
        /// What the user asked.
        action: tiles::VoiceAction,
    },
    /// Open the thread rooted on this event.
    OpenThread(EventId),
    /// A permalink was clicked (a pill or a link to an event): the app routes it.
    OpenPermalink(String),
    /// Open an event of another room than the open one (a quote card of the MessageLinkPreviews
    /// mod): the app opens the room at the event.
    OpenEvent(RoomId, EventId),
    /// Forward the message (the forward dialog).
    Forward(MessageRef),
    /// Show the original JSON of the event (the source dialog).
    ViewSource(MessageRef),
    /// Show the earlier versions of the edited event (the edit history dialog).
    EditHistory(MessageRef),
    /// Report the event, sent by `sender` (the report dialog).
    Report {
        /// The event reported.
        message: MessageRef,
        /// Who sent it.
        sender: UserId,
    },
    /// End the poll the user sent (the end poll dialog).
    EndPoll(MessageRef),
    /// Edit the poll the user sent (the create poll dialog in edit mode).
    EditPoll(MessageRef),
    /// A jump to a date did not happen: the app tells the user why (a toast).
    JumpNotice(jump::Notice),
    /// Stop the live share the user runs in the room (the live share bar's Stop button).
    StopLiveLocation(RoomId),
}

impl State {
    /// Opens `room`: clears the previous room's timeline and queues the commands it needs.
    /// Opening the room that is already open only refreshes its summary.
    pub fn open(&mut self, room: RoomSummary) {
        if self.current() == Some(&room.id) {
            self.set_summary(room);
            return;
        }
        // Taken before the previous room is closed, which forgets the jump.
        let pending = self.jump.take().filter(|jump| jump.room == room.id);
        let joined = room.membership == Membership::Joined;
        self.close_room();
        self.tiles.set_encrypted(room.is_encrypted);
        let request = RequestId::next();
        self.settings_request = Some(request);
        self.outbox.push(Command::Rooms(RoomsCmd::GetRoomSettings {
            request,
            room: room.id.clone(),
        }));
        self.request_successor(room.id.clone());
        self.list.set_has_more(true, false);
        match room.membership {
            Membership::Joined => self
                .outbox
                .push(Command::Timeline(TimelineCmd::WatchTyping {
                    room: room.id.clone(),
                })),
            Membership::Invited => {
                let command = self.invite.request_preview(room.id.clone());
                self.outbox.push(command);
            }
            Membership::Left | Membership::Knocked | Membership::Banned => {}
        }
        if let Some(jump) = pending.filter(|_| joined) {
            self.request_focus(jump.room.clone(), Target::Event(jump.event.clone()));
            self.jump = Some(jump);
        }
        if joined {
            self.request_pinned(room.id.clone());
        }
        self.room = Some(room);
    }

    /// The events pinned in the open room, as the core last listed them.
    pub fn pinned(&self) -> &HashSet<EventId> {
        &self.pinned
    }

    /// Asks the core for the pinned events of `room`, answered by [`RoomsEvt::PinnedEvents`]. A
    /// newer request replaces the one in flight.
    pub fn request_pinned(&mut self, room: RoomId) {
        let request = RequestId::next();
        self.pinned_request = Some(request);
        self.pins_requested = Some(room.clone());
        self.outbox
            .push(Command::Rooms(RoomsCmd::GetPinnedEvents { request, room }));
    }

    /// Takes the room whose pinned events were asked for since the last call, so the app can
    /// tell the pinned page of the right panel.
    pub fn take_pins_requested(&mut self) -> Option<RoomId> {
        self.pins_requested.take()
    }

    /// Jumps the timeline to `event` of `room`. When the event is loaded in the open joined
    /// room, scrolls to it now. Otherwise focuses the core's timeline on it, and the timeline
    /// scrolls once the event is loaded. A room that is not open yet gets the jump when it is
    /// opened.
    pub fn jump_to(&mut self, room: RoomId, event: EventId) -> Task<Message> {
        if self.current() != Some(&room) {
            self.jump = Some(Jump {
                room,
                event,
                confirmed: false,
            });
            return Task::none();
        }
        if self.timeline_room().is_none() {
            self.jump = None;
            return Task::none();
        }
        match self.event_index(&event) {
            Some(index) => {
                // The loaded event is highlighted now and the timeline stays where it is: no
                // focus change, so no button. A focus in flight is settled, see below.
                self.jump = None;
                let highlight = self.set_highlight(event);
                self.settle_focus_for_loaded_jump();
                let task = self.list.scroll_to(index).map(Message::Timeline);
                let task = self.after_list_change(task);
                Task::batch([highlight, task])
            }
            None => {
                self.jump = Some(Jump {
                    room: room.clone(),
                    event: event.clone(),
                    confirmed: false,
                });
                self.request_focus(room, Target::Event(event));
                Task::none()
            }
        }
    }

    /// Returns the open joined room to its live end. The core is asked to re-open the timeline
    /// without a focus; a jump still pending is dropped. The highlight and the button go when
    /// the core answers, and the list scrolls to the newest message now.
    fn jump_to_present(&mut self) -> Task<Message> {
        let Some(room) = self.timeline_room().cloned() else {
            return Task::none();
        };
        self.jump = None;
        self.request_focus(
            room,
            Target::Present {
                keep_highlight: false,
            },
        );
        let task = self.list.scroll_to_end().map(Message::Timeline);
        self.after_list_change(task)
    }

    /// Asks the core for `target` in `room`: sent now when no focus request is in flight, else
    /// kept as the latest target to send once the request in flight answers.
    fn request_focus(&mut self, room: RoomId, target: Target) {
        if self.focus.in_flight.is_some() {
            self.focus.queued = Some(target);
        } else {
            self.send_focus(room, target);
        }
    }

    /// Sends the focus request for `target` in `room`, and keeps it in flight.
    fn send_focus(&mut self, room: RoomId, target: Target) {
        let request = RequestId::next();
        let event = match &target {
            Target::Event(event) => Some(event.clone()),
            Target::Present { .. } => None,
        };
        self.outbox.push(Command::Timeline(TimelineCmd::Focus {
            request,
            room,
            event,
        }));
        self.focus.in_flight = Some((request, target));
    }

    /// Settles the focus for a jump to a loaded event: the highlight is that jump's, and the core
    /// must end at the live end. A focus to an event still in flight is followed by a return to
    /// the live end; a return in flight keeps the highlight when it answers.
    fn settle_focus_for_loaded_jump(&mut self) {
        let Some((_, target)) = self.focus.in_flight.as_mut() else {
            return;
        };
        match target {
            Target::Event(_) => {
                self.focus.queued = Some(Target::Present {
                    keep_highlight: true,
                });
            }
            Target::Present { keep_highlight } => {
                *keep_highlight = true;
                self.focus.queued = None;
            }
        }
    }

    /// Applies the answer to the focus request in flight: `failure` is the error it got, `None`
    /// for `Focused`. An answer a newer target superseded only moves the core's focus flag, and
    /// the newer target is sent after it. Returns the task of the scroll the answer asks for.
    fn focus_answered(&mut self, failure: Option<&ErrorKind>) -> Task<Message> {
        let Some((_, target)) = self.focus.in_flight.take() else {
            return Task::none();
        };
        let superseded = self.focus.queued.is_some();
        let task = match (target, failure) {
            (Target::Event(event), None) => {
                self.focused = true;
                if superseded {
                    Task::none()
                } else {
                    self.land_focused_jump(&event)
                }
            }
            (Target::Event(_), Some(kind)) => {
                if !superseded && !is_superseded(kind) {
                    self.jump = None;
                    self.highlighted = None;
                    self.intents.push(Intent::JumpNotice(jump_failure(kind)));
                }
                Task::none()
            }
            (Target::Present { keep_highlight }, None) => {
                self.focused = false;
                if !keep_highlight {
                    self.highlighted = None;
                }
                Task::none()
            }
            (Target::Present { .. }, Some(kind)) => {
                if !is_superseded(kind) {
                    self.intents
                        .push(Intent::JumpNotice(jump::Notice::PresentFailed));
                }
                Task::none()
            }
        };
        let task = self.after_list_change(task);
        if let Some(target) = self.focus.queued.take()
            && let Some(room) = self.timeline_room().cloned()
        {
            self.send_focus(room, target);
        }
        task
    }

    /// The core focused on `event` for the pending jump: the highlight goes on it, and the list
    /// scrolls to it once it is loaded.
    fn land_focused_jump(&mut self, event: &EventId) -> Task<Message> {
        let Some(jump) = self.jump.as_mut().filter(|jump| jump.event == *event) else {
            return Task::none();
        };
        jump.confirmed = true;
        let highlight = self.set_highlight(event.clone());
        Task::batch([highlight, self.land_jump()])
    }

    /// Puts the highlight on `event`, a new highlight of its own generation. Returns the task
    /// that expires it after [`HIGHLIGHT_FOR`]: the expiry of an older highlight does nothing.
    fn set_highlight(&mut self, event: EventId) -> Task<Message> {
        self.highlighted = Some(event);
        self.highlight_generation = self.highlight_generation.wrapping_add(1);
        let generation = self.highlight_generation;
        Task::perform(
            async { tokio::time::sleep(HIGHLIGHT_FOR).await },
            move |()| Message::HighlightExpired(generation),
        )
    }

    /// The user sent a message in the open room: the highlight of a jump goes.
    pub fn on_own_send(&mut self) {
        self.highlighted = None;
    }

    /// Closes the open room (logout, room left).
    pub fn close(&mut self) {
        self.close_room();
    }

    /// The open room, `None` when no room is open.
    pub fn current(&self) -> Option<&RoomId> {
        self.room.as_ref().map(|room| &room.id)
    }

    /// Whether the open room is a direct message. False when no room is open.
    pub fn is_direct(&self) -> bool {
        self.room.as_ref().is_some_and(|room| room.is_dm)
    }

    /// The room whose timeline stream the app must subscribe to: the open room once joined.
    pub fn timeline_room(&self) -> Option<&RoomId> {
        self.room
            .as_ref()
            .filter(|room| room.membership == Membership::Joined)
            .map(|room| &room.id)
    }

    /// Refreshes the open room's summary (name, avatar, membership) from the room list.
    /// Other rooms are ignored.
    pub fn set_summary(&mut self, room: RoomSummary) {
        let Some(open) = self.room.as_ref() else {
            return;
        };
        if open.id != room.id {
            return;
        }
        let was_joined = open.membership == Membership::Joined;
        let is_joined = room.membership == Membership::Joined;
        let id = room.id.clone();
        self.tiles.set_encrypted(room.is_encrypted);
        self.room = Some(room);
        match (was_joined, is_joined) {
            (true, false) => self.leave_timeline(id),
            (false, true) => self
                .outbox
                .push(Command::Timeline(TimelineCmd::WatchTyping { room: id })),
            _ => {}
        }
    }

    /// The account display settings the view uses.
    pub fn prefs(&self) -> DisplayPrefs {
        self.prefs
    }

    /// Sets the account display settings: the timeline's rows and the typing line follow them,
    /// and the read receipts sent from now on.
    pub fn set_prefs(&mut self, prefs: DisplayPrefs) {
        self.prefs = prefs;
        self.tiles.set_prefs(prefs, self.list.items());
        self.refresh_derived();
    }

    /// Tells the timeline which voice message plays and its progress (`None` when nothing
    /// plays). The app calls it as the playback moves, after an [`Intent::Voice`].
    pub fn set_voice(&mut self, voice: Option<(EventKey, VoiceProgress)>) {
        self.tiles.set_voice(voice);
    }

    /// The tile server of the map pictures of location messages, from config.json.
    pub fn set_map_tiles(&mut self, tiles: Option<crate::host::MapTiles>) {
        self.tiles.set_map_tiles(tiles);
    }

    /// Tells the timeline whether its pictures and videos are blurred until clicked (the
    /// BlurMedia mod, for this room).
    pub fn set_blur(&mut self, on: bool) {
        self.tiles.set_blur(on);
    }

    /// Tells the timeline whether its quote cards are on (the MessageLinkPreviews mod).
    pub fn set_quote_links(&mut self, on: bool) {
        self.tiles.set_quote_links(on);
    }

    /// Sets the live share bar of the open room, from the live shares the app runs (`None` when
    /// the user shares nothing here). The app calls it after each update.
    pub fn set_live_share(&mut self, banner: Option<live_share::Banner>) {
        self.live_share = banner;
    }

    /// Applies one diff of the open room's timeline stream. Diffs are ignored while no joined
    /// room is open.
    pub fn on_diff(&mut self, diff: ListDiff<TimelineItem>) -> Task<Message> {
        let Some(room) = self.timeline_room().cloned() else {
            return Task::none();
        };
        let reset = matches!(diff, ListDiff::Reset(_));
        let tombstoned = carries_tombstone(&diff);
        let pins_changed =
            carries_state(&diff, |change| matches!(change, StateChange::PinnedEvents));
        let effect = live_effect(
            &diff,
            self.prefs.show_chat_effects,
            motion::reduced_motion(),
        );
        if let Some(kind) = effect {
            self.effects_started += 1;
            self.chat_effect = Some(effects::Trigger {
                id: self.effects_started,
                kind,
            });
        }
        let task = self.list.apply_diff_task(diff).map(Message::Timeline);
        if reset {
            self.forget_unloaded_jump();
        }
        let landed = self.land_jump();
        let tiles = self.tiles.sync(self.list.items(), &room).map(Message::Tile);
        if pins_changed {
            self.request_pinned(room.clone());
        }
        if tombstoned {
            self.request_successor(room);
        }
        self.refresh_derived();
        Task::batch([self.after_list_change(Task::batch([task, landed])), tiles])
    }

    /// Asks the core which room replaced `room`, answered by [`RoomsEvt::Successor`].
    fn request_successor(&mut self, room: RoomId) {
        let request = RequestId::next();
        self.successor_request = Some(request);
        self.outbox
            .push(Command::Rooms(RoomsCmd::GetSuccessor { request, room }));
    }

    /// Scrolls to the event of the pending jump once the core confirmed the focus and the
    /// event is loaded, then drops the jump. Does nothing otherwise.
    fn land_jump(&mut self) -> Task<Message> {
        let Some(jump) = self.jump.as_ref() else {
            return Task::none();
        };
        if !jump.confirmed {
            return Task::none();
        }
        let Some(index) = self.event_index(&jump.event) else {
            return Task::none();
        };
        self.jump = None;
        self.list.scroll_to(index).map(Message::Timeline)
    }

    /// Drops a confirmed jump whose event a Reset of the list left out: the event is gone from
    /// the timeline, so there is nothing to scroll to.
    fn forget_unloaded_jump(&mut self) {
        let Some(jump) = self.jump.as_ref() else {
            return;
        };
        if jump.confirmed && self.event_index(&jump.event).is_none() {
            self.jump = None;
        }
    }

    /// The index in the open timeline of the event `event`, if loaded.
    fn event_index(&self, event: &EventId) -> Option<usize> {
        let key = EventKey::Remote(event.clone());
        self.list.items().iter().position(
            |item| matches!(&item.kind, TimelineItemKind::Event(loaded) if loaded.key == key),
        )
    }

    /// Runs a choice of a day separator's menu, for the time `now_ms` in `tz`. "Jump to date…"
    /// opens the date entry; the other choices search for the first event at or after their
    /// local midnight.
    pub fn jump_by_choice<Tz: TimeZone>(
        &mut self,
        choice: jump::Choice,
        now_ms: u64,
        tz: &Tz,
    ) -> Task<Message> {
        if choice == jump::Choice::Date {
            self.date_entry = Some(jump::Entry::default());
            return Task::none();
        }
        let Some(timestamp_ms) = jump::target_ms(choice, now_ms, tz) else {
            self.intents.push(Intent::JumpNotice(jump::Notice::Failed));
            return Task::none();
        };
        let day = match choice {
            jump::Choice::Beginning => None,
            _ => Some(jump::day_label(timestamp_ms, tz)),
        };
        self.find_at(timestamp_ms, day)
    }

    /// Submits the date entry for the time `now_ms` in `tz`. A valid day closes the dialog and
    /// searches from its local midnight; an invalid or future day keeps the dialog open with
    /// its error. With no joined room open the dialog stays and the failure is noticed.
    pub fn submit_date<Tz: TimeZone>(&mut self, now_ms: u64, tz: &Tz) -> Task<Message> {
        let Some(entry) = self.date_entry.as_mut() else {
            return Task::none();
        };
        let Some(today) = jump::day_of_ms(now_ms, tz) else {
            return Task::none();
        };
        let day = match jump::parse_day(&entry.text, today) {
            Ok(day) => day,
            Err(error) => {
                entry.error = Some(error);
                return Task::none();
            }
        };
        let Some(timestamp_ms) = jump::day_ms(day, tz) else {
            entry.error = Some(jump::DateError::Invalid);
            return Task::none();
        };
        if self.timeline_room().is_none() {
            self.intents.push(Intent::JumpNotice(jump::Notice::Failed));
            return Task::none();
        }
        self.date_entry = None;
        self.find_at(timestamp_ms, Some(format_day(day)))
    }

    /// Asks the core for the first event of the open joined room at or after `timestamp_ms`,
    /// and keeps the search until its answer, which the notice names by `day` (`None` names
    /// no day). With no joined room open nothing is asked and the failure is noticed.
    fn find_at(&mut self, timestamp_ms: u64, day: Option<String>) -> Task<Message> {
        let Some(room) = self.timeline_room().cloned() else {
            self.intents.push(Intent::JumpNotice(jump::Notice::Failed));
            return Task::none();
        };
        let request = RequestId::next();
        self.outbox
            .push(Command::Timeline(TimelineCmd::FindEventAt {
                request,
                room: room.clone(),
                timestamp_ms,
            }));
        self.date_search = Some(jump::Search { request, room, day });
        Task::none()
    }

    /// Whether the date search waits for the answer to `request`.
    fn awaits_search(&self, request: RequestId) -> bool {
        self.date_search
            .as_ref()
            .is_some_and(|search| search.request == request)
    }

    /// Whether the focus request in flight is `request`.
    fn awaits_focus(&self, request: RequestId) -> bool {
        self.focus
            .in_flight
            .as_ref()
            .is_some_and(|(sent, _)| *sent == request)
    }

    /// The event of the open timeline with this key, if loaded.
    pub fn event(&self, key: &EventKey) -> Option<&EventItem> {
        self.list.items().iter().find_map(|item| match &item.kind {
            TimelineItemKind::Event(event) if &event.key == key => Some(event.as_ref()),
            _ => None,
        })
    }

    /// The newest event of the open timeline the user can edit (Up in an empty composer).
    pub fn last_editable(&self) -> Option<&EventItem> {
        self.list
            .items()
            .iter()
            .rev()
            .find_map(|item| match &item.kind {
                TimelineItemKind::Event(event) if event.is_own && event.can_edit => {
                    Some(event.as_ref())
                }
                _ => None,
            })
    }

    /// Applies a core event.
    pub fn on_event(&mut self, event: &Event) -> Task<Message> {
        let tiles = self.tiles.on_event(event).map(Message::Tile);
        let own = self.on_own_event(event);
        let picker = self.on_picker_emoji(event);
        Task::batch([tiles, own, picker])
    }

    /// Sets the session the home page greets. The app calls it when its own user or display name
    /// changes, and with `None` after the logout.
    pub fn set_me(&mut self, me: Option<home::Me>) {
        self.me = me;
    }

    /// The greeting of the home page, for the tests.
    #[cfg(test)]
    pub fn greeting(&self) -> String {
        home::greeting(self.me.as_ref())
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

    /// The core events the room view itself handles. Returns the task of the timeline scroll
    /// a jump asks for.
    fn on_own_event(&mut self, event: &Event) -> Task<Message> {
        self.invite.on_event(event);
        match event {
            Event::Timeline(TimelineEvt::ImagePacks { request, packs, .. })
                if Some(*request) == self.packs_request =>
            {
                self.packs_arrived(packs);
                Task::none()
            }
            Event::Error {
                request: Some(request),
                ..
            } if Some(*request) == self.packs_request => {
                self.packs_request = None;
                Task::none()
            }
            Event::Timeline(TimelineEvt::Paginated {
                request, hit_start, ..
            }) if Some(*request) == self.paginate_request => {
                self.paginate_request = None;
                self.list.finish_edge(Edge::Start);
                self.list.set_has_more(!hit_start, false);
                Task::none()
            }
            Event::Error {
                request: Some(request),
                ..
            } if Some(*request) == self.paginate_request => {
                self.paginate_request = None;
                self.list.finish_edge(Edge::Start);
                Task::none()
            }
            Event::Timeline(TimelineEvt::Focused { request, .. })
                if self.awaits_focus(*request) =>
            {
                self.focus_answered(None)
            }
            Event::Error {
                request: Some(request),
                kind,
                ..
            } if self.awaits_focus(*request) => self.focus_answered(Some(kind)),
            Event::Timeline(TimelineEvt::EventAt {
                request,
                room,
                event,
            }) if self.awaits_search(*request)
                && self
                    .date_search
                    .as_ref()
                    .is_some_and(|search| search.room == *room) =>
            {
                let Some(search) = self.date_search.take() else {
                    return Task::none();
                };
                match event {
                    Some(event) => self.jump_to(search.room, event.clone()),
                    None => {
                        self.intents
                            .push(Intent::JumpNotice(jump::Notice::NoMessages(search.day)));
                        Task::none()
                    }
                }
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.awaits_search(*request) => {
                self.date_search = None;
                self.intents.push(Intent::JumpNotice(jump::Notice::Failed));
                Task::none()
            }
            Event::Timeline(TimelineEvt::FullyRead {
                request,
                room,
                event,
            }) if self.fully_read == Some(*request) => {
                self.fully_read = None;
                match event {
                    Some(event) if self.current() == Some(room) => {
                        self.jump_to(room.clone(), event.clone())
                    }
                    _ => {
                        tracing::debug!("no read marker to jump to");
                        Task::none()
                    }
                }
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.fully_read == Some(*request) => {
                self.fully_read = None;
                tracing::debug!("the read marker could not be loaded");
                Task::none()
            }
            Event::Timeline(TimelineEvt::Typing { room, users })
                if self.current() == Some(room) =>
            {
                self.typing = users.clone();
                self.refresh_derived();
                Task::none()
            }
            Event::Timeline(TimelineEvt::UploadProgress {
                room,
                key,
                sent,
                total,
            }) if self.current() == Some(room) && self.is_sending(key) => {
                self.tiles.set_upload(key.clone(), *sent, *total);
                Task::none()
            }
            Event::Rooms(RoomsEvt::PinnedEvents { request, events })
                if Some(*request) == self.pinned_request =>
            {
                self.pinned_request = None;
                self.pinned = events.iter().map(|pinned| pinned.event.clone()).collect();
                self.actions.set_pinned(self.pinned.clone());
                Task::none()
            }
            Event::Error {
                request: Some(request),
                ..
            } if Some(*request) == self.pinned_request => {
                self.pinned_request = None;
                Task::none()
            }
            Event::Rooms(RoomsEvt::RoomSettings { request, settings })
                if Some(*request) == self.settings_request =>
            {
                self.settings_request = None;
                if self.current() == Some(&settings.room) {
                    self.tiles.set_room_previews(settings.url_previews);
                }
                Task::none()
            }
            // The previews are allowed (the Element default) when the settings cannot be read.
            Event::Error {
                request: Some(request),
                ..
            } if Some(*request) == self.settings_request => {
                self.settings_request = None;
                self.tiles.set_room_previews(true);
                Task::none()
            }
            Event::Rooms(RoomsEvt::Successor {
                request,
                room,
                successor,
            }) if Some(*request) == self.successor_request => {
                self.successor_request = None;
                if self.current() == Some(room) {
                    self.successor = successor.as_ref().map(|next| next.room.clone());
                }
                Task::none()
            }
            Event::Error {
                request: Some(request),
                ..
            } if Some(*request) == self.successor_request => {
                self.successor_request = None;
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// Whether `key` is the local echo of an event of the open timeline that is being sent.
    fn is_sending(&self, key: &EventKey) -> bool {
        self.list.items().iter().any(|item| {
            matches!(
                &item.kind,
                TimelineItemKind::Event(event)
                    if &event.key == key && event.send_state == Some(SendState::Sending)
            )
        })
    }

    /// Opens the reaction picker for `target`, and asks the room's image packs for its custom
    /// emoji. Returns the task that focuses its search field.
    fn open_reaction_picker(&mut self, target: actions::Target) -> Task<Message> {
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
            let commands = picker_wants(&mut self.picker_emoji, picker);
            self.outbox.extend(commands);
        }
    }

    /// Applies a message of the reaction picker. A choice toggles its reaction on the message
    /// and closes the picker; the glyph also goes to the recent reactions.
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
            let commands = picker_wants(&mut self.picker_emoji, &picker);
            self.outbox.extend(commands);
            self.reaction_picker = Some((target, picker));
        }
        task
    }

    /// Queues the toggle of `reaction` on the message of `target`.
    fn toggle_reaction(&mut self, target: &actions::Target, reaction: String) {
        self.outbox
            .push(Command::Timeline(TimelineCmd::ToggleReaction {
                request: RequestId::next(),
                room: target.room.clone(),
                key: target.key.clone(),
                reaction,
            }));
    }

    /// Takes the commands to send to the core. The app calls this after each update.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        let mut commands = std::mem::take(&mut self.outbox);
        commands.extend(self.tiles.take_outbox());
        commands.extend(self.actions.take_outbox());
        commands
    }

    /// Takes what the room view asks the app to do. The app calls this after each update.
    pub fn take_intents(&mut self) -> Vec<Intent> {
        let mut intents = std::mem::take(&mut self.intents);
        intents.extend(
            self.actions
                .take_intents()
                .into_iter()
                .map(|intent| match intent {
                    actions::Intent::Reply(key) => Intent::Reply(key),
                    actions::Intent::OpenThread(root) => Intent::OpenThread(root),
                    actions::Intent::Edit(key) => Intent::Edit(key),
                    actions::Intent::Quote(text) => Intent::Quote(text),
                    actions::Intent::Forward(message) => Intent::Forward(message),
                    actions::Intent::ViewSource(message) => Intent::ViewSource(message),
                    actions::Intent::EditHistory(message) => Intent::EditHistory(message),
                    actions::Intent::Report { message, sender } => {
                        Intent::Report { message, sender }
                    }
                    actions::Intent::EndPoll(message) => Intent::EndPoll(message),
                    actions::Intent::EditPoll(message) => Intent::EditPoll(message),
                }),
        );
        intents
    }

    /// Window events of the room view (file drops). The app subscribes to them for the whole
    /// shell, and the room view ignores them while no joined room is open.
    pub fn subscription(&self) -> Subscription<Message> {
        let picker = match self.reaction_picker.as_ref() {
            Some((_, picker)) => picker.subscription().map(Message::ReactionPicker),
            None => Subscription::none(),
        };
        let motion = self.tiles.subscription().map(Message::Tile);
        Subscription::batch([event::listen_with(file_dropped), picker, motion])
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Action(actions::Message::ReactMore(target)) => {
                self.actions.update(actions::Message::CloseMenu);
                // The React button toggles the picker of its event: a press while it is open
                // for that event closes it.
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
            Message::ReactionPicker(message) => self.picker_update(message),
            Message::PickerEmoji(message) => {
                self.picker_emoji.update(message).map(Message::PickerEmoji)
            }
            Message::CloseReactionPicker => {
                self.reaction_picker = None;
                Task::none()
            }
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
            Message::Tile(tiles::Message::Voice(key, action)) => {
                if let Some(source) = self.event(&key).and_then(tiles::voice_of) {
                    self.intents.push(Intent::Voice {
                        key,
                        source,
                        action,
                    });
                }
                Task::none()
            }
            Message::Tile(tiles::Message::OpenPermalink(url)) => {
                self.intents.push(Intent::OpenPermalink(url));
                Task::none()
            }
            // A quote of the open room jumps in place; a quote of another room is opened by the app.
            Message::Tile(tiles::Message::Quote(room, event)) => {
                if self.current() == Some(&room) {
                    self.jump_to(room, event)
                } else {
                    self.intents.push(Intent::OpenEvent(room, event));
                    Task::none()
                }
            }
            Message::Tile(tiles::Message::Decoration(tiles::decorations::Message::OpenThread(
                root,
            ))) => {
                self.intents.push(Intent::OpenThread(root));
                Task::none()
            }
            Message::Tile(tiles::Message::Decoration(
                tiles::decorations::Message::EditHistory(event),
            )) => {
                if let Some(room) = self.current().cloned() {
                    self.intents.push(Intent::EditHistory(MessageRef {
                        room,
                        event,
                        thread: None,
                    }));
                }
                Task::none()
            }
            Message::Tile(tiles::Message::Decoration(tiles::decorations::Message::JumpTo(
                event,
            ))) => match self.current().cloned() {
                Some(room) => self.jump_to(room, event),
                None => Task::none(),
            },
            Message::Tile(tiles::Message::Jump(choice)) => {
                self.tiles.close_day_menu();
                self.jump_by_choice(choice, now_ms(), &local_zone())
            }
            Message::Date(jump::Message::Input(text)) => {
                if let Some(entry) = self.date_entry.as_mut() {
                    entry.text = text;
                    entry.error = None;
                }
                Task::none()
            }
            Message::Date(jump::Message::Submit) => self.submit_date(now_ms(), &local_zone()),
            Message::Date(jump::Message::Dismiss) => {
                self.date_entry = None;
                Task::none()
            }
            Message::Tile(m) => self.tiles.update(m).map(Message::Tile),
            Message::Action(m) => {
                let pin_room = match &m {
                    actions::Message::Pin(target) | actions::Message::Unpin(target) => {
                        Some(target.room.clone())
                    }
                    _ => None,
                };
                self.actions.update(m);
                // The pin changes on the core's side: its answer (and the state event that
                // follows) brings the new list.
                if let Some(room) = pin_room {
                    self.request_pinned(room);
                }
                self.actions
                    .take_task()
                    .map_or_else(Task::none, |task| task.map(Message::Action))
            }
            Message::Timeline(m) => {
                // A scroll moves the rows away from the separator whose menu is open.
                if matches!(m, virtual_list::Message::Scrolled(_)) {
                    self.tiles.close_day_menu();
                }
                let task = self.list.update(m).map(Message::Timeline);
                self.after_list_change(task)
            }
            Message::Invite(m) => {
                if let Some(room) = self.room.as_ref()
                    && let Some(command) = self.invite.command(m, room)
                {
                    self.outbox.push(command);
                }
                Task::none()
            }
            Message::JumpToUnread => match self.read_marker {
                Some(index) => {
                    let task = self.list.scroll_to(index).map(Message::Timeline);
                    self.after_list_change(task)
                }
                None => self.ask_fully_read(),
            },
            Message::HighlightExpired(generation) => {
                if generation == self.highlight_generation {
                    self.highlighted = None;
                }
                Task::none()
            }
            Message::JumpToBottom => {
                let task = self.list.scroll_to_end().map(Message::Timeline);
                self.after_list_change(task)
            }
            Message::JumpToPresent => self.jump_to_present(),
            Message::ToggleRightPanel => {
                self.intents.push(Intent::ToggleRightPanel);
                Task::none()
            }
            Message::OpenSearch => {
                self.intents.push(Intent::OpenSearch);
                Task::none()
            }
            Message::OpenNotifications => {
                self.intents.push(Intent::OpenNotifications);
                Task::none()
            }
            Message::StartChat => {
                self.intents.push(Intent::StartChat);
                Task::none()
            }
            Message::ExploreRooms => {
                self.intents.push(Intent::ExploreRooms);
                Task::none()
            }
            Message::NewRoom => {
                self.intents.push(Intent::NewRoom);
                Task::none()
            }
            Message::FileDropped(path) => {
                if self.timeline_room().is_some() {
                    self.intents.push(Intent::UploadFiles(vec![path]));
                }
                Task::none()
            }
            Message::OpenSuccessor => {
                if let Some(successor) = self.successor.as_ref() {
                    self.intents.push(Intent::OpenPermalink(format!(
                        "https://matrix.to/#/{}",
                        successor.as_str()
                    )));
                }
                Task::none()
            }
            Message::StopLiveLocation => {
                if let Some(room) = self.current().cloned() {
                    self.intents.push(Intent::StopLiveLocation(room));
                }
                Task::none()
            }
        }
    }

    /// Renders the screen. Extension entries (tile overlays) render as app messages, so the
    /// whole view is in `app::Message`; the room's own messages are `app::Message::Room`.
    /// `composer` is drawn under the timeline of a joined room (6.5a; the app builds it).
    pub fn view<'a>(
        &'a self,
        ext: &'a Extensions,
        ctx: &ExtCtx<'a>,
        composer: Element<'a, app::Message>,
    ) -> Element<'a, app::Message> {
        let Some(room) = self.room.as_ref() else {
            return home::view(
                Message::StartChat,
                Message::ExploreRooms,
                Message::NewRoom,
                self.me.as_ref(),
            )
            .map(app::Message::Room);
        };
        let header = header::view(
            room,
            Message::OpenNotifications,
            Message::OpenSearch,
            Message::ToggleRightPanel,
        )
        .map(app::Message::Room);
        let joined = room.membership == Membership::Joined;
        let body = if joined {
            self.timeline_view(room, ext, ctx)
        } else {
            invite::view(room, &self.invite).map(|m| app::Message::Room(Message::Invite(m)))
        };
        let mut content = Column::new().width(Length::Fill).height(Length::Fill);
        content = content.push(header);
        if let (true, Some(banner)) = (joined, self.live_share) {
            content = content.push(live_share_bar(banner));
        }
        if self.successor.is_some() {
            content = content.push(replaced_banner());
        }
        content = content.push(body);
        if joined {
            content = content.push(composer);
        }
        let content: Element<'a, app::Message> = content.into();
        let content = match self.actions.overlay() {
            Some(overlay) => stack(vec![content, overlay]).into(),
            None => content,
        };
        match self.date_entry.as_ref() {
            Some(entry) => modal(
                content,
                jump::dialog(entry),
                Some(app::Message::Room(Message::Date(jump::Message::Dismiss))),
            ),
            None => content,
        }
    }

    /// Forgets the open room: leaves its timeline if it was joined, and resets the screen.
    fn close_room(&mut self) {
        let Some(room) = self.room.take() else {
            return;
        };
        if room.membership == Membership::Joined {
            self.leave_timeline(room.id);
        } else {
            self.reset_timeline();
        }
        self.invite.reset();
    }

    /// Stops the typing watch and closes the timeline of `room`, then resets the timeline.
    fn leave_timeline(&mut self, room: RoomId) {
        self.outbox
            .push(Command::Timeline(TimelineCmd::StopWatchTyping));
        self.outbox
            .push(Command::Timeline(TimelineCmd::Close { room }));
        self.reset_timeline();
    }

    /// Empties the timeline, the typing users, the tiles, the tile actions and the requests of
    /// the room. Open and close both come here.
    fn reset_timeline(&mut self) {
        self.list = virtual_list::State::timeline(Vec::new());
        self.typing.clear();
        self.chat_effect = None;
        self.jump = None;
        self.date_search = None;
        self.date_entry = None;
        self.highlighted = None;
        self.focused = false;
        self.focus = Focus::default();
        self.fully_read = None;
        self.paginate_request = None;
        self.reaction_picker = None;
        self.packs_request = None;
        self.successor = None;
        self.successor_request = None;
        self.marked = None;
        self.pinned.clear();
        self.pinned_request = None;
        self.actions.set_pinned(HashSet::new());
        self.tiles.clear();
        self.actions.forget_room();
        self.refresh_derived();
    }

    /// Recomputes the values the view reads: the typing line and the read marker. Called when
    /// the timeline or the typing users change, not on each scroll.
    fn refresh_derived(&mut self) {
        self.read_marker = self.list.items().iter().position(|item| {
            matches!(
                item.kind,
                TimelineItemKind::Virtual(VirtualItem::ReadMarker)
            )
        });
        self.typing_names = self
            .typing
            .iter()
            .map(|user| self.display_name(user))
            .collect();
    }

    /// Runs what a list change asks for: the edge requests and the read marker. Returns
    /// `task` with them batched in. At the live end without a focus, the highlight goes: the
    /// event it marks is in view, and nothing else would clear it.
    fn after_list_change(&mut self, task: Task<Message>) -> Task<Message> {
        if self.list.anchor() == Anchor::Bottom && !self.focused {
            self.highlighted = None;
        }
        while let Some(edge) = self.list.take_edge_request() {
            self.request_edge(edge);
        }
        self.tiles
            .set_on_screen(self.list.items(), self.list.visible_range());
        self.mark_read();
        task
    }

    /// Asks the core where the read marker of the open joined room is, for the first unread
    /// message when the marker is not loaded. Answered by [`TimelineEvt::FullyRead`]. Nothing is
    /// asked for a room without unread messages.
    fn ask_fully_read(&mut self) -> Task<Message> {
        let Some(room) = self.timeline_room().cloned() else {
            return Task::none();
        };
        if !self.room.as_ref().is_some_and(|open| open.unread_count > 0) {
            return Task::none();
        }
        let request = RequestId::next();
        self.fully_read = Some(request);
        self.outbox
            .push(Command::Timeline(TimelineCmd::GetFullyRead {
                request,
                room,
            }));
        Task::none()
    }

    /// Answers a load-more request: backwards pagination at the start, nothing at the end.
    fn request_edge(&mut self, edge: Edge) {
        match edge {
            Edge::End => self.list.finish_edge(Edge::End),
            Edge::Start => {
                let Some(room) = self.timeline_room().cloned() else {
                    self.list.finish_edge(Edge::Start);
                    return;
                };
                if self.paginate_request.is_some() {
                    return;
                }
                let request = RequestId::next();
                self.paginate_request = Some(request);
                self.outbox
                    .push(Command::Timeline(TimelineCmd::PaginateBackwards {
                        request,
                        room,
                        num_events: PAGE_SIZE,
                    }));
            }
        }
    }

    /// Marks the room read up to its newest event, while the list is at the bottom. Sends
    /// nothing when that event was already marked.
    fn mark_read(&mut self) {
        let Some(room) = self.timeline_room().cloned() else {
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
                TimelineItemKind::Event(event) => Some(event.key.clone()),
                TimelineItemKind::Virtual(_) => None,
            });
        let Some(newest) = newest else {
            return;
        };
        if self.marked.as_ref() == Some(&newest) {
            return;
        }
        let event = match &newest {
            EventKey::Remote(id) => Some(id.clone()),
            EventKey::Local(_) => None,
        };
        self.marked = Some(newest);
        self.outbox.push(Command::Timeline(TimelineCmd::MarkRead {
            room,
            event,
            private: !self.prefs.send_read_receipts,
        }));
    }

    /// The timeline with its tiles, and the jump pills over it.
    fn timeline_view<'a>(
        &'a self,
        room: &'a RoomSummary,
        ext: &'a Extensions,
        ctx: &ExtCtx<'a>,
    ) -> Element<'a, app::Message> {
        let tokens = theme::active();
        let extras = ctx.extras;
        let call = ctx.call;
        let tile_state = &self.tiles;
        let tile_actions = &self.actions;
        let highlighted = self.highlighted.as_ref();
        let surface = tokens.colors.bg_subtle_secondary;
        let reaction_picker = self.reaction_picker.as_ref();
        let picker_images = &self.picker_emoji;
        let row = move |item: &'a TimelineItem| -> Element<'a, app::Message> {
            let ctx = ExtCtx { extras, call };
            let tile = tile_state.view(item, &room.id, ext, &ctx);
            let tile = if is_highlighted(item, highlighted) {
                highlight(tile, surface)
            } else {
                tile
            };
            match &item.kind {
                TimelineItemKind::Event(event) => {
                    // The picker is drawn on the event it is open for, from its React button.
                    let picker = reaction_picker
                        .filter(|(target, _)| target.room == room.id && target.key == event.key)
                        .map(|(_, picker)| {
                            let images = |mxc: &str| picker_images.image(mxc);
                            emoji_picker::view(picker, &images)
                                .map(|message| app::Message::Room(Message::ReactionPicker(message)))
                        });
                    tile_actions.decorate_with_picker(&room.id, event, tile, ext, &ctx, picker)
                }
                TimelineItemKind::Virtual(_) => tile,
            }
        };
        let list = virtual_list::virtual_list(&self.list, row, |message| {
            app::Message::Room(Message::Timeline(message))
        });
        let pills = container(self.jump_pills())
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(iced::alignment::Horizontal::Center)
            .align_y(iced::alignment::Vertical::Bottom)
            .padding(tokens.space.x2);
        let mut layers: Vec<Element<'a, app::Message>> = vec![list, pills.into()];
        if let Some(trigger) = self.chat_effect {
            layers.push(effects::overlay(trigger));
        }
        let mut body = Column::new()
            .width(Length::Fill)
            .height(Length::Fill)
            .push(stack(layers));
        if let Some(line) = self.typing_line() {
            body = body.push(line);
        }
        body.into()
    }

    /// Whether the first unread message is above the view. With its marker loaded, that is the
    /// marker scrolled past. Without it, the marker is above the loaded rows, so the room has
    /// unread messages and the list has rows.
    fn unread_above_view(&self) -> bool {
        match self.read_marker {
            Some(index) => self.list.visible_range().start > index,
            None => {
                !self.list.items().is_empty()
                    && self.room.as_ref().is_some_and(|room| room.unread_count > 0)
            }
        }
    }

    /// The jump pills: to the first unread message while it is above the view, and
    /// to the newest message once the user scrolled away from the bottom. While the timeline
    /// is focused on a jumped-to event, the newest message is "Jump to present" instead: it
    /// also returns the core timeline to the live end, which "Jump to latest" does not.
    fn jump_pills<'a>(&'a self) -> Element<'a, app::Message> {
        let tokens = theme::active();
        let mut pills = Column::new()
            .spacing(tokens.space.x2)
            .align_x(iced::alignment::Horizontal::Center);
        if self.unread_above_view() {
            pills = pills.push(button::secondary(
                &t!("w6-room-jump-unread"),
                Some(app::Message::Room(Message::JumpToUnread)),
            ));
        }
        if self.focused {
            pills = pills.push(button::secondary(
                &t!("w11-jump-present"),
                Some(app::Message::Room(Message::JumpToPresent)),
            ));
        } else if self.list.anchor() == Anchor::Free {
            pills = pills.push(button::secondary(
                &t!("w6-room-jump-bottom"),
                Some(app::Message::Room(Message::JumpToBottom)),
            ));
        }
        pills.into()
    }

    /// The typing line, when someone is typing.
    fn typing_line<'a>(&self) -> Option<Element<'a, app::Message>> {
        let line = self.typing_line_text()?;
        let tokens = theme::active();
        Some(
            container(
                text(line)
                    .size(tokens.font.size_body_sm)
                    .color(tokens.colors.text_secondary),
            )
            .padding([tokens.space.x1, tokens.space.x4])
            .width(Length::Fill)
            .into(),
        )
    }

    /// The typing line: none when the typing notifications are off, else the names masked by
    /// the streamer mode as they are now (the flag can change between two typing events).
    fn typing_line_text(&self) -> Option<String> {
        if !self.prefs.show_typing_notifications {
            return None;
        }
        let names: Vec<String> = self
            .typing_names
            .iter()
            .map(|name| streamer::name(name).into_owned())
            .collect();
        typing_text(&names)
    }

    /// The name of `user` as the timeline shows it: the sender name of its latest event, or
    /// the user ID when the timeline has none.
    fn display_name(&self, user: &UserId) -> String {
        self.list
            .items()
            .iter()
            .rev()
            .find_map(|item| match &item.kind {
                TimelineItemKind::Event(event) if &event.sender == user => {
                    event.sender_name.clone()
                }
                _ => None,
            })
            .unwrap_or_else(|| user.as_str().to_owned())
    }
}

/// The notice of a jump whose focus the core refused: the event is missing or out of reach when
/// the core says so, the generic failure for any other error.
fn jump_failure(kind: &ErrorKind) -> jump::Notice {
    match kind {
        ErrorKind::NotFound | ErrorKind::Forbidden => jump::Notice::EventUnavailable,
        _ => jump::Notice::Failed,
    }
}

/// Whether the core refused a focus because a newer one came first: the newer one is the answer
/// the user gets, so the refusal is silent.
fn is_superseded(kind: &ErrorKind) -> bool {
    matches!(kind, ErrorKind::Other(message) if message.contains("superseded"))
}

/// Whether `item` is the event the last jump landed on.
fn is_highlighted(item: &TimelineItem, highlighted: Option<&EventId>) -> bool {
    match (&item.kind, highlighted) {
        (TimelineItemKind::Event(event), Some(id)) => {
            matches!(&event.key, EventKey::Remote(key) if key == id)
        }
        _ => false,
    }
}

/// The tile of the event a jump landed on, on the selected background (the room list's
/// selected row uses the same token).
fn highlight<'a>(
    tile: Element<'a, app::Message>,
    surface: iced::Color,
) -> Element<'a, app::Message> {
    container(tile)
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(surface.into()),
            ..container::Style::default()
        })
        .into()
}

/// The typing line for `names`: "Alice is typing…", "Alice and Bob are typing…", or
/// "Alice and 2 others are typing…" (the others than the first). `None` when nobody types.
fn typing_text(names: &[String]) -> Option<String> {
    match names {
        [] => None,
        [name] => Some(t!("w6-room-typing-one", name = name.as_str())),
        [first, second] => Some(t!(
            "w6-room-typing-two",
            first = first.as_str(),
            second = second.as_str()
        )),
        [first, rest @ ..] => Some(t!(
            "w6-room-typing-many",
            first = first.as_str(),
            count = rest.len()
        )),
    }
}

/// Whether a diff of the timeline puts a tombstone event (the room was replaced) in the list.
/// The chat effect a diff starts. Only a message appended live (a `PushBack`: not the backfill, nor
/// a reset of the timeline) that is not in a thread starts one, and only when the Preferences show
/// the effects and reduced motion is off.
fn live_effect(diff: &ListDiff<TimelineItem>, show: bool, reduced: bool) -> Option<effects::Kind> {
    if !show || reduced {
        return None;
    }
    let ListDiff::PushBack(item) = diff else {
        return None;
    };
    let TimelineItemKind::Event(event) = &item.kind else {
        return None;
    };
    if event.thread_root.is_some() {
        return None;
    }
    match &event.content {
        TimelineContent::Message(message) => effects::detect_message(&message.kind, &message.body),
        _ => None,
    }
}

fn carries_tombstone(diff: &ListDiff<TimelineItem>) -> bool {
    carries_state(diff, |change| {
        matches!(change, StateChange::Tombstone { .. })
    })
}

/// Whether a diff of the timeline puts a state event matching `wanted` in the list.
fn carries_state(diff: &ListDiff<TimelineItem>, wanted: impl Fn(&StateChange) -> bool) -> bool {
    let is_wanted = |item: &TimelineItem| {
        matches!(
            &item.kind,
            TimelineItemKind::Event(event)
                if matches!(&event.content, TimelineContent::State(change) if wanted(change))
        )
    };
    match diff {
        ListDiff::Append(items) | ListDiff::Reset(items) => items.iter().any(is_wanted),
        ListDiff::PushFront(item)
        | ListDiff::PushBack(item)
        | ListDiff::Insert { value: item, .. }
        | ListDiff::Set { value: item, .. } => is_wanted(item),
        ListDiff::Clear
        | ListDiff::PopFront
        | ListDiff::PopBack
        | ListDiff::Remove { .. }
        | ListDiff::Truncate { .. } => false,
    }
}

/// The bar of the live share the user runs in the open room: its line, and a button to stop it.
fn live_share_bar<'a>(banner: live_share::Banner) -> Element<'a, app::Message> {
    let tokens = theme::active();
    let background = tokens.colors.bg_info_subtle;
    let line = if banner.error {
        t!("w10-live-error")
    } else {
        t!("w10-live-sharing")
    };
    container(
        row![
            text(line)
                .size(tokens.font.size_body_sm)
                .color(tokens.colors.text_primary)
                .width(Length::Fill),
            button::link(
                &t!("w10-live-stop"),
                Some(app::Message::Room(Message::StopLiveLocation)),
            ),
        ]
        .spacing(tokens.space.x4)
        .align_y(iced::alignment::Vertical::Center),
    )
    .width(Length::Fill)
    .padding([tokens.space.x2, tokens.space.x4])
    .style(move |_| container::Style {
        background: Some(background.into()),
        ..container::Style::default()
    })
    .into()
}

/// The banner of a room that an upgrade replaced: its text and the link to the new room.
fn replaced_banner<'a>() -> Element<'a, app::Message> {
    let tokens = theme::active();
    let background = tokens.colors.bg_info_subtle;
    container(
        row![
            text(t!("w11-room-replaced"))
                .size(tokens.font.size_body_sm)
                .color(tokens.colors.text_primary)
                .width(Length::Fill),
            button::link(
                &t!("w11-room-replaced-link"),
                Some(app::Message::Room(Message::OpenSuccessor)),
            ),
        ]
        .spacing(tokens.space.x4)
        .align_y(iced::alignment::Vertical::Center),
    )
    .width(Length::Fill)
    .padding([tokens.space.x2, tokens.space.x4])
    .style(move |_| container::Style {
        background: Some(background.into()),
        ..container::Style::default()
    })
    .into()
}

/// The images the reaction picker shows that are not asked yet: the avatars of its packs, and
/// the custom emoji of its list (the tab shown, or the search hits).
pub(crate) fn picker_wants(emoji: &mut tiles::Emoji, picker: &emoji_picker::State) -> Vec<Command> {
    let avatars = picker
        .packs()
        .iter()
        .filter_map(|pack| pack.avatar.as_ref())
        .map(|mxc| mxc.as_str().to_owned());
    let emoticons = picker
        .list()
        .items()
        .iter()
        .flatten()
        .filter_map(|entry| match entry {
            emoji_picker::Entry::Custom(emoticon) => Some(emoticon.mxc.as_str().to_owned()),
            emoji_picker::Entry::Standard(_) => None,
        });
    emoji.want(avatars.chain(emoticons))
}

/// Maps the window events of the room view to messages: a file dropped on the window.
fn file_dropped(
    event: iced::Event,
    _status: event::Status,
    _window: window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Window(window::Event::FileDropped(path)) => Some(Message::FileDropped(path)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use lattice_core::api::rooms::{PinnedEvent, RoomSuccessor};
    use lattice_core::api::timeline::Emoticon;
    use lattice_core::api::{Area, ErrorKind, EventId, MxcUri, RoomsCmd};

    /// Page size of the backwards pagination in the tests.
    const PAGE: u16 = PAGE_SIZE;

    fn summary(id: &str, membership: Membership) -> RoomSummary {
        RoomSummary {
            id: RoomId::from(id),
            name: "Design review".to_owned(),
            avatar: None,
            last_message: None,
            timestamp_ms: None,
            unread_count: 0,
            highlight_count: 0,
            marked_unread: false,
            topic: None,
            is_dm: false,
            is_encrypted: true,
            is_favourite: false,
            is_low_priority: false,
            is_space: false,
            membership,
        }
    }

    fn joined(id: &str) -> RoomSummary {
        summary(id, Membership::Joined)
    }

    fn invited(id: &str) -> RoomSummary {
        summary(id, Membership::Invited)
    }

    fn watches_typing(outbox: &[Command], room: &str) -> bool {
        outbox.iter().any(|command| {
            matches!(
                command,
                Command::Timeline(TimelineCmd::WatchTyping { room: watched })
                    if watched.as_str() == room
            )
        })
    }

    #[test]
    fn open_joined_room_watches_typing() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        assert!(watches_typing(&state.take_outbox(), "!design:lattice.test"));
    }

    #[test]
    fn open_invite_asks_for_preview() {
        let mut state = State::default();
        state.open(invited("!team:lattice.test"));
        let outbox = state.take_outbox();
        assert!(
            outbox.iter().any(|command| matches!(
                command,
                Command::Rooms(RoomsCmd::GetInvitePreview { .. })
            )),
            "{outbox:?}"
        );
    }

    /// The request of the `GetSuccessor` command in `outbox`, if any.
    fn successor_request(outbox: &[Command]) -> Option<RequestId> {
        outbox.iter().find_map(|command| match command {
            Command::Rooms(RoomsCmd::GetSuccessor { request, .. }) => Some(*request),
            _ => None,
        })
    }

    /// The answer to a `GetSuccessor` of `room`, saying `successor` replaced it.
    fn successor_answer(room: &str, request: RequestId, successor: Option<&str>) -> Event {
        Event::Rooms(RoomsEvt::Successor {
            request,
            room: RoomId::from(room),
            successor: successor.map(|id| RoomSuccessor {
                room: RoomId::from(id),
                reason: None,
            }),
        })
    }

    /// A timeline item of the tombstone event: the room was replaced.
    fn tombstone_item(id: &str) -> TimelineItem {
        let mut item = message_item(id);
        if let TimelineItemKind::Event(event) = &mut item.kind {
            event.content = TimelineContent::State(StateChange::Tombstone {
                body: "This room has been replaced".to_owned(),
            });
        }
        item
    }

    #[test]
    fn open_asks_for_the_successor() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        let outbox = state.take_outbox();
        assert!(
            outbox.iter().any(|command| matches!(
                command,
                Command::Rooms(RoomsCmd::GetSuccessor { room, .. })
                    if room.as_str() == "!design:lattice.test"
            )),
            "{outbox:?}"
        );
    }

    #[test]
    fn successor_answer_sets_the_banner_link() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        let request = successor_request(&state.take_outbox()).expect("a GetSuccessor");
        let _ = state.on_event(&successor_answer(
            "!design:lattice.test",
            request,
            Some("!new:lattice.test"),
        ));
        assert_eq!(
            state.successor.as_ref().map(RoomId::as_str),
            Some("!new:lattice.test")
        );
    }

    #[test]
    fn successor_answer_for_another_room_is_ignored() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        let request = successor_request(&state.take_outbox()).expect("a GetSuccessor");
        let _ = state.on_event(&successor_answer(
            "!other:lattice.test",
            request,
            Some("!new:lattice.test"),
        ));
        assert!(state.successor.is_none());
    }

    /// A text message `id` with `body`, from the tests' message item.
    fn text_item(id: &str, body: &str) -> TimelineItem {
        use lattice_core::api::timeline::{MessageContent, MessageKind};
        let mut item = message_item(id);
        if let TimelineItemKind::Event(event) = &mut item.kind {
            event.content = TimelineContent::Message(MessageContent {
                body: body.to_owned(),
                formatted_html: None,
                kind: MessageKind::Text,
            });
        }
        item
    }

    #[test]
    fn a_live_message_with_an_effect_starts_it() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        let _ = state.on_diff(ListDiff::PushBack(text_item("$party", "well done 🎉")));
        let trigger = state.chat_effect.expect("the effect plays");
        assert_eq!(trigger.kind, effects::Kind::Confetti);
        assert_eq!(trigger.id, 1);
        let _ = state.on_diff(ListDiff::PushBack(text_item("$plain", "hello")));
        assert_eq!(
            state.chat_effect,
            Some(trigger),
            "a plain message changes nothing"
        );
    }

    #[test]
    fn backfill_and_resets_start_no_effect() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        let _ = state.on_diff(ListDiff::Reset(vec![text_item("$old", "🎆")]));
        let _ = state.on_diff(ListDiff::Append(vec![text_item("$older", "❄")]));
        let _ = state.on_diff(ListDiff::PushFront(text_item("$oldest", "💝")));
        assert!(state.chat_effect.is_none());
    }

    #[test]
    fn the_setting_off_starts_no_effect() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        state.set_prefs(DisplayPrefs {
            show_chat_effects: false,
            ..DisplayPrefs::default()
        });
        let _ = state.on_diff(ListDiff::PushBack(text_item("$party", "🎉")));
        assert!(state.chat_effect.is_none());
    }

    #[test]
    fn reduced_motion_blocks_the_effect() {
        let diff = ListDiff::PushBack(text_item("$party", "🎉"));
        assert_eq!(
            live_effect(&diff, true, false),
            Some(effects::Kind::Confetti)
        );
        assert_eq!(live_effect(&diff, true, true), None);
        assert_eq!(live_effect(&diff, false, false), None);
    }

    #[test]
    fn thread_replies_start_no_effect() {
        let mut reply = text_item("$reply", "🎉");
        if let TimelineItemKind::Event(event) = &mut reply.kind {
            event.thread_root = Some(EventId::from("$root"));
        }
        assert_eq!(live_effect(&ListDiff::PushBack(reply), true, false), None);
    }

    #[test]
    fn opening_another_room_clears_the_effect() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        let _ = state.on_diff(ListDiff::PushBack(text_item("$party", "🎉")));
        assert!(state.chat_effect.is_some());
        state.open(joined("!other:lattice.test"));
        assert!(state.chat_effect.is_none());
    }

    #[test]
    fn tombstone_diff_asks_for_the_successor_again() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        state.take_outbox();
        let _ = state.on_diff(ListDiff::PushBack(message_item("$message")));
        assert!(successor_request(&state.take_outbox()).is_none());
        let _ = state.on_diff(ListDiff::PushBack(tombstone_item("$tombstone")));
        assert!(successor_request(&state.take_outbox()).is_some());
    }

    /// The request of the `GetPinnedEvents` command in `outbox`, if any.
    fn pinned_request(outbox: &[Command]) -> Option<RequestId> {
        outbox.iter().find_map(|command| match command {
            Command::Rooms(RoomsCmd::GetPinnedEvents { request, .. }) => Some(*request),
            _ => None,
        })
    }

    /// The answer to a `GetPinnedEvents` listing the events `ids`.
    fn pinned_answer(request: RequestId, ids: &[&str]) -> Event {
        Event::Rooms(RoomsEvt::PinnedEvents {
            request,
            events: ids
                .iter()
                .map(|id| PinnedEvent {
                    event: EventId::from(*id),
                    sender: UserId::from("@alice:lattice.test"),
                    body: None,
                    timestamp_ms: None,
                })
                .collect(),
        })
    }

    /// A timeline item of the pinned events state event: the pins of the room changed.
    fn pins_item(id: &str) -> TimelineItem {
        let mut item = message_item(id);
        if let TimelineItemKind::Event(event) = &mut item.kind {
            event.content = TimelineContent::State(StateChange::PinnedEvents);
        }
        item
    }

    #[test]
    fn open_joined_room_asks_for_its_pinned_events() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        let outbox = state.take_outbox();
        assert!(
            outbox.iter().any(|command| matches!(
                command,
                Command::Rooms(RoomsCmd::GetPinnedEvents { room, .. })
                    if room.as_str() == "!design:lattice.test"
            )),
            "{outbox:?}"
        );
    }

    #[test]
    fn open_invite_does_not_ask_for_pinned_events() {
        let mut state = State::default();
        state.open(invited("!team:lattice.test"));
        assert!(pinned_request(&state.take_outbox()).is_none());
    }

    #[test]
    fn pinned_answer_marks_the_pinned_events() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        let request = pinned_request(&state.take_outbox()).expect("a GetPinnedEvents");
        let _ = state.on_event(&pinned_answer(request, &["$pin"]));
        assert_eq!(state.pinned(), &HashSet::from([EventId::from("$pin")]));
    }

    #[test]
    fn stale_pinned_answer_is_ignored() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        let first = pinned_request(&state.take_outbox()).expect("a GetPinnedEvents");
        state.request_pinned(RoomId::from("!design:lattice.test"));
        let second = pinned_request(&state.take_outbox()).expect("a GetPinnedEvents");
        let _ = state.on_event(&pinned_answer(first, &["$old"]));
        assert!(state.pinned().is_empty());
        let _ = state.on_event(&pinned_answer(second, &["$new"]));
        assert_eq!(state.pinned(), &HashSet::from([EventId::from("$new")]));
    }

    #[test]
    fn pinned_events_are_forgotten_when_the_room_changes() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        let request = pinned_request(&state.take_outbox()).expect("a GetPinnedEvents");
        let _ = state.on_event(&pinned_answer(request, &["$pin"]));
        state.open(joined("!other:lattice.test"));
        assert!(state.pinned().is_empty());
    }

    #[test]
    fn pin_asks_for_the_pinned_events_again() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        state.take_outbox();
        let _ = state.update(Message::Action(actions::Message::Pin(target("$message"))));
        let outbox = state.take_outbox();
        assert!(
            outbox
                .iter()
                .any(|command| matches!(command, Command::Rooms(RoomsCmd::PinEvent { .. }))),
            "{outbox:?}"
        );
        assert!(pinned_request(&outbox).is_some(), "{outbox:?}");
    }

    #[test]
    fn asking_for_the_pinned_events_is_reported_once_to_the_app() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        state.take_outbox();
        state.request_pinned(RoomId::from("!design:lattice.test"));
        assert_eq!(
            state.take_pins_requested(),
            Some(RoomId::from("!design:lattice.test"))
        );
        assert_eq!(state.take_pins_requested(), None);
    }

    #[test]
    fn pins_state_change_in_a_diff_asks_for_the_pinned_events_again() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        state.take_outbox();
        let _ = state.on_diff(ListDiff::PushBack(message_item("$message")));
        assert!(pinned_request(&state.take_outbox()).is_none());
        let _ = state.on_diff(ListDiff::PushBack(pins_item("$pins")));
        assert!(pinned_request(&state.take_outbox()).is_some());
    }

    #[test]
    fn banner_link_opens_the_successor_permalink() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        let request = successor_request(&state.take_outbox()).expect("a GetSuccessor");
        let _ = state.on_event(&successor_answer(
            "!design:lattice.test",
            request,
            Some("!new:lattice.test"),
        ));
        state.take_intents();
        let _ = state.update(Message::OpenSuccessor);
        let intents = state.take_intents();
        assert!(
            intents.contains(&Intent::OpenPermalink(
                "https://matrix.to/#/!new:lattice.test".to_owned()
            )),
            "{intents:?}"
        );
    }

    #[test]
    fn opening_another_room_forgets_the_successor() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        let request = successor_request(&state.take_outbox()).expect("a GetSuccessor");
        let _ = state.on_event(&successor_answer(
            "!design:lattice.test",
            request,
            Some("!new:lattice.test"),
        ));
        state.open(joined("!other:lattice.test"));
        assert!(state.successor.is_none());
    }

    #[test]
    fn switching_rooms_closes_previous_timeline() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        state.take_outbox();
        state.open(joined("!other:lattice.test"));
        let outbox = state.take_outbox();
        assert!(
            outbox.iter().any(|command| matches!(
                command,
                Command::Timeline(TimelineCmd::Close { room }) if room.as_str() == "!design:lattice.test"
            )),
            "{outbox:?}"
        );
        assert!(watches_typing(&outbox, "!other:lattice.test"));
        assert_eq!(
            state.current().map(RoomId::as_str),
            Some("!other:lattice.test")
        );
    }

    #[test]
    fn timeline_room_is_none_for_invites() {
        let mut state = State::default();
        state.open(invited("!team:lattice.test"));
        assert!(state.timeline_room().is_none());
        assert_eq!(
            state.current().map(RoomId::as_str),
            Some("!team:lattice.test")
        );
    }

    #[test]
    fn start_edge_queues_pagination() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        state.take_outbox();
        let _ = state.on_diff(ListDiff::Append(Vec::new()));
        let outbox = state.take_outbox();
        assert!(
            outbox.iter().any(|command| matches!(
                command,
                Command::Timeline(TimelineCmd::PaginateBackwards { num_events, .. })
                    if *num_events == PAGE
            )),
            "{outbox:?}"
        );
    }

    #[test]
    fn paginated_hit_start_stops_pagination() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        state.take_outbox();
        let _ = state.on_diff(ListDiff::Append(Vec::new()));
        let request = state
            .take_outbox()
            .into_iter()
            .find_map(|command| match command {
                Command::Timeline(TimelineCmd::PaginateBackwards { request, .. }) => Some(request),
                _ => None,
            })
            .expect("a pagination request");
        let _ = state.on_event(&Event::Timeline(TimelineEvt::Paginated {
            request,
            room: RoomId::from("!design:lattice.test"),
            hit_start: true,
        }));
        let _ = state.on_diff(ListDiff::Append(Vec::new()));
        let outbox = state.take_outbox();
        assert!(
            !outbox.iter().any(|command| matches!(
                command,
                Command::Timeline(TimelineCmd::PaginateBackwards { .. })
            )),
            "{outbox:?}"
        );
    }

    #[test]
    fn typing_text_for_one_two_and_many() {
        let names = |list: &[&str]| list.iter().map(|name| name.to_string()).collect::<Vec<_>>();
        assert_eq!(
            typing_text(&names(&["Alice"])).as_deref(),
            Some("Alice is typing…")
        );
        assert_eq!(
            typing_text(&names(&["Alice", "Bob"])).as_deref(),
            Some("Alice and Bob are typing…")
        );
        assert_eq!(typing_text(&[]), None);
    }

    #[test]
    fn typing_many_uses_plural() {
        let names = |list: &[&str]| list.iter().map(|name| name.to_string()).collect::<Vec<_>>();
        assert_eq!(
            typing_text(&names(&["Alice", "Bob", "Carol"])).as_deref(),
            Some("Alice and 2 others are typing…")
        );
        assert_eq!(
            typing_text(&names(&["Alice", "Bob", "Carol", "Dan"])).as_deref(),
            Some("Alice and 3 others are typing…")
        );
        assert_eq!(
            crate::t!("w6-room-typing-many", first = "Alice", count = 1usize),
            "Alice and 1 other are typing…"
        );
    }

    #[test]
    fn set_summary_ignores_other_rooms() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        state.take_outbox();
        state.set_summary(summary("!other:lattice.test", Membership::Left));
        assert!(state.take_outbox().is_empty());
        assert_eq!(
            state.current().map(RoomId::as_str),
            Some("!design:lattice.test")
        );
        assert!(state.timeline_room().is_some());
    }

    #[test]
    fn invited_to_joined_watches_typing() {
        let mut state = State::default();
        state.open(invited("!team:lattice.test"));
        state.take_outbox();
        state.set_summary(joined("!team:lattice.test"));
        assert!(watches_typing(&state.take_outbox(), "!team:lattice.test"));
        assert!(state.timeline_room().is_some());
    }

    fn target(id: &str) -> actions::Target {
        actions::Target {
            room: RoomId::from("!design:lattice.test"),
            key: EventKey::Remote(EventId::from(id)),
        }
    }

    /// A timeline item of one message, with the event ID `id`.
    fn message_item(id: &str) -> TimelineItem {
        use lattice_core::api::timeline::{
            EventItem, MessageContent, MessageKind, TimelineContent, TimelineItemId,
        };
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
                thread_root: None,
                thread_summary: None,
                shield: None,
                can_edit: false,
                can_reply: true,
                redaction_pending: false,
            })),
        }
    }

    #[test]
    fn home_buttons_queue_the_room_list_compose_intents() {
        let mut state = State::default();
        let _task = state.update(Message::StartChat);
        let _task = state.update(Message::NewRoom);
        let _task = state.update(Message::ExploreRooms);
        assert_eq!(
            state.take_intents(),
            [Intent::StartChat, Intent::NewRoom, Intent::ExploreRooms]
        );
    }

    #[test]
    fn reply_action_shows_up_in_intents() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        let _ = state.update(Message::Action(actions::Message::Reply(target("$reply"))));
        assert_eq!(
            state.take_intents(),
            vec![Intent::Reply(EventKey::Remote(EventId::from("$reply")))]
        );
    }

    #[test]
    fn mark_read_is_private_when_receipts_off() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        state.set_prefs(DisplayPrefs {
            send_read_receipts: false,
            ..DisplayPrefs::default()
        });
        let _ = state.take_outbox();
        let _ = state.on_diff(ListDiff::Reset(vec![message_item("$one")]));
        let outbox = state.take_outbox();
        assert!(
            outbox.iter().any(|command| matches!(
                command,
                Command::Timeline(TimelineCmd::MarkRead { private: true, .. })
            )),
            "{outbox:?}"
        );
    }

    #[test]
    fn typing_line_hidden_when_typing_display_off() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        state.set_prefs(DisplayPrefs {
            show_typing_notifications: false,
            ..DisplayPrefs::default()
        });
        let _ = state.on_event(&Event::Timeline(TimelineEvt::Typing {
            room: RoomId::from("!design:lattice.test"),
            users: vec![UserId::from("@bob:lattice.test")],
        }));
        assert!(state.typing_line_text().is_none());
        state.set_prefs(DisplayPrefs::default());
        assert!(state.typing_line_text().is_some());
    }

    #[test]
    fn typing_line_masks_the_names_in_streamer_mode() {
        use crate::widgets::avatar::set_streamer_mode;
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        let _ = state.on_event(&Event::Timeline(TimelineEvt::Typing {
            room: RoomId::from("!design:lattice.test"),
            users: vec![UserId::from("@bob:lattice.test")],
        }));
        set_streamer_mode(true);
        let masked = state.typing_line_text();
        set_streamer_mode(false);
        assert_eq!(
            masked,
            Some(format!("{} is typing…", streamer::MASK)),
            "the flag is read when the line is drawn"
        );
        assert_eq!(
            state.typing_line_text(),
            Some("@bob:lattice.test is typing…".to_owned())
        );
    }

    /// A local echo of a message sent in `txn`, still sending.
    fn sending_item(txn: &str) -> TimelineItem {
        use lattice_core::api::timeline::SendState;
        let mut item = message_item(txn);
        if let TimelineItemKind::Event(event) = &mut item.kind {
            event.key = EventKey::Local(txn.to_owned());
            event.is_own = true;
            event.send_state = Some(SendState::Sending);
        }
        item
    }

    #[test]
    fn upload_progress_is_kept_for_open_room() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        state.take_outbox();
        let _ = state.on_diff(ListDiff::Reset(vec![sending_item("txn-1")]));
        let _ = state.on_event(&Event::Timeline(TimelineEvt::UploadProgress {
            room: RoomId::from("!design:lattice.test"),
            key: EventKey::Local("txn-1".to_owned()),
            sent: 40,
            total: 100,
        }));
        let progress = state.tiles.upload(&EventKey::Local("txn-1".to_owned()));
        assert_eq!(progress, Some(40));
    }

    #[test]
    fn upload_progress_is_kept_across_a_reset_while_the_echo_sends() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        state.take_outbox();
        let _ = state.on_diff(ListDiff::Reset(vec![sending_item("txn-1")]));
        let _ = state.on_event(&Event::Timeline(TimelineEvt::UploadProgress {
            room: RoomId::from("!design:lattice.test"),
            key: EventKey::Local("txn-1".to_owned()),
            sent: 40,
            total: 100,
        }));
        let _ = state.on_diff(ListDiff::Reset(vec![sending_item("txn-1")]));
        assert_eq!(
            state.tiles.upload(&EventKey::Local("txn-1".to_owned())),
            Some(40)
        );
    }

    #[test]
    fn upload_progress_for_an_echo_not_sending_is_ignored() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        state.take_outbox();
        let _ = state.on_event(&Event::Timeline(TimelineEvt::UploadProgress {
            room: RoomId::from("!design:lattice.test"),
            key: EventKey::Local("txn-unknown".to_owned()),
            sent: 40,
            total: 100,
        }));
        assert!(
            state
                .tiles
                .upload(&EventKey::Local("txn-unknown".to_owned()))
                .is_none()
        );
    }

    #[test]
    fn upload_progress_other_room_is_ignored() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        state.take_outbox();
        let _ = state.on_diff(ListDiff::Reset(vec![sending_item("txn-1")]));
        let _ = state.on_event(&Event::Timeline(TimelineEvt::UploadProgress {
            room: RoomId::from("!other:lattice.test"),
            key: EventKey::Local("txn-1".to_owned()),
            sent: 40,
            total: 100,
        }));
        assert!(
            state
                .tiles
                .upload(&EventKey::Local("txn-1".to_owned()))
                .is_none()
        );
    }

    #[test]
    fn upload_entry_dropped_when_sent() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        state.take_outbox();
        let _ = state.on_diff(ListDiff::Reset(vec![sending_item("txn-1")]));
        let _ = state.on_event(&Event::Timeline(TimelineEvt::UploadProgress {
            room: RoomId::from("!design:lattice.test"),
            key: EventKey::Local("txn-1".to_owned()),
            sent: 100,
            total: 100,
        }));
        let _ = state.on_diff(ListDiff::Reset(vec![message_item("$sent")]));
        assert!(
            state
                .tiles
                .upload(&EventKey::Local("txn-1".to_owned()))
                .is_none()
        );
    }

    #[test]
    fn voice_toggle_becomes_intent_with_source() {
        use lattice_core::api::MxcUri;
        use lattice_core::api::timeline::{
            FileInfo, MessageContent, MessageKind, TimelineContent, VoiceInfo,
        };
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        let source = MediaRef {
            uri: MxcUri::from("mxc://lattice.test/voice"),
            source_json: "{}".to_owned(),
        };
        let mut voice = message_item("$voice");
        if let TimelineItemKind::Event(event) = &mut voice.kind {
            event.content = TimelineContent::Message(MessageContent {
                body: "voice".to_owned(),
                formatted_html: None,
                kind: MessageKind::Voice(VoiceInfo {
                    file: FileInfo {
                        source: source.clone(),
                        filename: None,
                        size: None,
                        mimetype: None,
                    },
                    duration_ms: Some(42_000),
                    waveform: vec![0.5; 10],
                }),
            });
        }
        let _ = state.on_diff(ListDiff::Reset(vec![voice]));
        let _ = state.take_outbox();
        let key = EventKey::Remote(EventId::from("$voice"));
        let _ = state.update(Message::Tile(tiles::Message::Voice(
            key.clone(),
            tiles::VoiceAction::Toggle,
        )));
        let _ = state.update(Message::Tile(tiles::Message::Voice(
            key.clone(),
            tiles::VoiceAction::Seek(0.25),
        )));
        assert_eq!(
            state.take_intents(),
            vec![
                Intent::Voice {
                    key: key.clone(),
                    source: source.clone(),
                    action: tiles::VoiceAction::Toggle,
                },
                Intent::Voice {
                    key,
                    source,
                    action: tiles::VoiceAction::Seek(0.25),
                },
            ]
        );
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn download_click_queues_save_media_intent() {
        use lattice_core::api::MxcUri;
        use lattice_core::api::timeline::{FileInfo, MessageContent, MessageKind, TimelineContent};
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        let source = MediaRef {
            uri: MxcUri::from("mxc://lattice.test/notes"),
            source_json: "{}".to_owned(),
        };
        let mut file = message_item("$file");
        if let TimelineItemKind::Event(event) = &mut file.kind {
            event.content = TimelineContent::Message(MessageContent {
                body: "notes".to_owned(),
                formatted_html: None,
                kind: MessageKind::File(FileInfo {
                    source: source.clone(),
                    filename: Some("notes.pdf".to_owned()),
                    size: None,
                    mimetype: None,
                }),
            });
        }
        let _ = state.on_diff(ListDiff::Reset(vec![file]));
        let _ = state.take_outbox();
        let _ = state.update(Message::Tile(tiles::Message::Download(EventKey::Remote(
            EventId::from("$file"),
        ))));
        assert_eq!(
            state.take_intents(),
            vec![Intent::SaveMedia {
                source,
                name: "notes.pdf".to_owned(),
            }]
        );
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn image_click_queues_open_image_intent_with_the_full_file() {
        use lattice_core::api::MxcUri;
        use lattice_core::api::timeline::{
            ImageInfo, MessageContent, MessageKind, TimelineContent,
        };
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        let source = MediaRef {
            uri: MxcUri::from("mxc://lattice.test/photo"),
            source_json: "{}".to_owned(),
        };
        let mut picture = message_item("$photo");
        if let TimelineItemKind::Event(event) = &mut picture.kind {
            event.content = TimelineContent::Message(MessageContent {
                body: "photo.png".to_owned(),
                formatted_html: None,
                kind: MessageKind::Image(ImageInfo {
                    source: source.clone(),
                    thumbnail: None,
                    width: Some(640),
                    height: Some(480),
                    blurhash: None,
                    mimetype: None,
                }),
            });
        }
        let _ = state.on_diff(ListDiff::Reset(vec![picture]));
        let _ = state.take_outbox();
        let _ = state.update(Message::Tile(tiles::Message::OpenImage(EventKey::Remote(
            EventId::from("$photo"),
        ))));
        let intents = state.take_intents();
        assert_eq!(intents.len(), 1);
        let Intent::OpenImage(opened) = &intents[0] else {
            panic!("an open-image intent, got {intents:?}");
        };
        assert_eq!(opened.source, source);
        assert_eq!(opened.name, "photo.png");
        assert_eq!(opened.declared, Some((640, 480)));
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn open_image_of_an_unknown_event_queues_nothing() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        let _ = state.update(Message::Tile(tiles::Message::OpenImage(EventKey::Remote(
            EventId::from("$gone"),
        ))));
        assert!(state.take_intents().is_empty());
    }

    #[test]
    fn video_tile_click_becomes_open_video_intent() {
        use lattice_core::api::MxcUri;
        use lattice_core::api::timeline::{
            FileInfo, MessageContent, MessageKind, TimelineContent, VideoInfo,
        };
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        let source = MediaRef {
            uri: MxcUri::from("mxc://lattice.test/clip"),
            source_json: "{}".to_owned(),
        };
        let mut clip = message_item("$clip");
        if let TimelineItemKind::Event(event) = &mut clip.kind {
            event.content = TimelineContent::Message(MessageContent {
                body: "clip.webm".to_owned(),
                formatted_html: None,
                kind: MessageKind::Video(VideoInfo {
                    file: FileInfo {
                        source: source.clone(),
                        filename: None,
                        size: None,
                        mimetype: None,
                    },
                    thumbnail: None,
                    width: None,
                    height: None,
                    blurhash: None,
                    duration_ms: Some(2_000),
                }),
            });
        }
        let _ = state.on_diff(ListDiff::Reset(vec![clip]));
        let _ = state.take_outbox();
        let _ = state.update(Message::Tile(tiles::Message::OpenVideo(EventKey::Remote(
            EventId::from("$clip"),
        ))));
        let intents = state.take_intents();
        assert_eq!(intents.len(), 1);
        let Intent::OpenVideo(opened) = &intents[0] else {
            panic!("an open-video intent, got {intents:?}");
        };
        assert_eq!(opened.source, source);
        assert_eq!(opened.name, "clip.webm");
        assert_eq!(opened.sender, "Alice");
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn download_of_an_unknown_event_queues_nothing() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        let _ = state.update(Message::Tile(tiles::Message::Download(EventKey::Remote(
            EventId::from("$gone"),
        ))));
        assert!(state.take_intents().is_empty());
    }

    #[test]
    fn thread_summary_link_queues_open_thread() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        let _ = state.update(Message::Tile(tiles::Message::Decoration(
            tiles::decorations::Message::OpenThread(EventId::from("$root")),
        )));
        assert_eq!(
            state.take_intents(),
            vec![Intent::OpenThread(EventId::from("$root"))]
        );
    }

    #[test]
    fn edited_marker_click_queues_edit_history() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        let _ = state.update(Message::Tile(tiles::Message::Decoration(
            tiles::decorations::Message::EditHistory(EventId::from("$edited")),
        )));
        assert_eq!(
            state.take_intents(),
            vec![Intent::EditHistory(MessageRef {
                room: RoomId::from("!design:lattice.test"),
                event: EventId::from("$edited"),
                thread: None,
            })]
        );
    }

    #[test]
    fn view_edit_history_action_forwards_intent() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        let _ = state.update(Message::Action(actions::Message::ViewEditHistory(target(
            "$edited",
        ))));
        assert_eq!(
            state.take_intents(),
            vec![Intent::EditHistory(MessageRef {
                room: RoomId::from("!design:lattice.test"),
                event: EventId::from("$edited"),
                thread: None,
            })]
        );
    }

    #[test]
    fn reply_in_thread_action_forwards_open_thread() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        let _ = state.update(Message::Action(actions::Message::ReplyInThread(target(
            "$root",
        ))));
        assert_eq!(
            state.take_intents(),
            vec![Intent::OpenThread(EventId::from("$root"))]
        );
    }

    #[test]
    fn pill_click_emits_open_permalink() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        let _ = state.update(Message::Tile(tiles::Message::OpenPermalink(
            "https://matrix.to/#/@alice:lattice.test".to_owned(),
        )));
        assert_eq!(
            state.take_intents(),
            vec![Intent::OpenPermalink(
                "https://matrix.to/#/@alice:lattice.test".to_owned()
            )]
        );
    }

    #[test]
    fn open_asks_the_room_settings() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        let asked = state.take_outbox().into_iter().any(|command| {
            matches!(
                command,
                Command::Rooms(RoomsCmd::GetRoomSettings { room, .. })
                    if room == RoomId::from("!design:lattice.test")
            )
        });
        assert!(asked);
    }

    #[test]
    fn confirm_remove_after_ask_queues_redact() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        state.take_outbox();
        let _ = state.update(Message::Action(actions::Message::AskRemove(target(
            "$gone",
        ))));
        let _ = state.update(Message::Action(actions::Message::ConfirmRemove));
        let outbox = state.take_outbox();
        assert!(
            outbox.iter().any(|command| matches!(
                command,
                Command::Timeline(TimelineCmd::Redact { key, .. })
                    if *key == EventKey::Remote(EventId::from("$gone"))
            )),
            "{outbox:?}"
        );
    }

    #[test]
    fn close_queues_close_and_stop_watching_typing() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        state.take_outbox();
        state.close();
        let outbox = state.take_outbox();
        assert!(
            outbox
                .iter()
                .any(|command| matches!(command, Command::Timeline(TimelineCmd::StopWatchTyping)))
        );
        assert!(outbox.iter().any(|command| matches!(
            command,
            Command::Timeline(TimelineCmd::Close { room }) if room.as_str() == "!design:lattice.test"
        )));
        assert!(state.current().is_none());
    }

    #[test]
    fn on_diff_is_ignored_when_not_joined() {
        let mut state = State::default();
        state.open(invited("!team:lattice.test"));
        state.take_outbox();
        let _ = state.on_diff(ListDiff::Reset(vec![message_item("$stale")]));
        assert!(state.list.items().is_empty());
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn joined_to_left_closes_the_timeline() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        state.take_outbox();
        state.set_summary(summary("!design:lattice.test", Membership::Left));
        let outbox = state.take_outbox();
        assert!(
            outbox
                .iter()
                .any(|command| matches!(command, Command::Timeline(TimelineCmd::Close { .. })))
        );
        assert!(state.timeline_room().is_none());
    }

    #[test]
    fn paginate_error_frees_the_edge() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        state.take_outbox();
        let _ = state.on_diff(ListDiff::Append(Vec::new()));
        let request = state
            .take_outbox()
            .into_iter()
            .find_map(|command| match command {
                Command::Timeline(TimelineCmd::PaginateBackwards { request, .. }) => Some(request),
                _ => None,
            })
            .expect("a pagination request");
        let _ = state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert!(state.paginate_request.is_none());
        let _ = state.on_diff(ListDiff::Append(Vec::new()));
        assert!(
            state.take_outbox().iter().any(|command| matches!(
                command,
                Command::Timeline(TimelineCmd::PaginateBackwards { .. })
            )),
            "a failed page can be asked again"
        );
    }

    #[test]
    fn accept_invite_queues_command() {
        let mut state = State::default();
        state.open(invited("!team:lattice.test"));
        state.take_outbox();
        let _ = state.update(Message::Invite(invite::Message::Accept));
        let outbox = state.take_outbox();
        assert!(
            outbox.iter().any(|command| matches!(
                command,
                Command::Rooms(RoomsCmd::AcceptInvite { room, .. }) if room.as_str() == "!team:lattice.test"
            )),
            "{outbox:?}"
        );
    }

    /// The focus commands of `outbox`: their request, room and event.
    fn focus_requests(outbox: &[Command]) -> Vec<(RequestId, RoomId, Option<EventId>)> {
        outbox
            .iter()
            .filter_map(|command| match command {
                Command::Timeline(TimelineCmd::Focus {
                    request,
                    room,
                    event,
                }) => Some((*request, room.clone(), event.clone())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn jump_to_loaded_event_scrolls_without_command() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        let _ = state.on_diff(ListDiff::Reset(vec![
            message_item("$one"),
            message_item("$two"),
        ]));
        state.take_outbox();
        let _ = state.jump_to(RoomId::from("!design:lattice.test"), EventId::from("$one"));
        assert!(state.take_outbox().is_empty());
        assert_eq!(state.list.anchor(), Anchor::Free);
        assert!(state.jump.is_none());
    }

    #[test]
    fn jump_to_other_room_sends_focus_after_open() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        state.take_outbox();
        let _ = state.jump_to(RoomId::from("!other:lattice.test"), EventId::from("$event"));
        assert!(focus_requests(&state.take_outbox()).is_empty());
        state.open(joined("!other:lattice.test"));
        let focuses = focus_requests(&state.take_outbox());
        assert_eq!(focuses.len(), 1, "{focuses:?}");
        let (request, room, event) = &focuses[0];
        assert_eq!(room.as_str(), "!other:lattice.test");
        assert_eq!(event.as_ref(), Some(&EventId::from("$event")));
        assert_eq!(
            state.focus.in_flight.as_ref().map(|(sent, _)| *sent),
            Some(*request)
        );
    }

    #[test]
    fn jump_scrolls_once_focused_and_reset() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        state.take_outbox();
        let _ = state.jump_to(
            RoomId::from("!design:lattice.test"),
            EventId::from("$target"),
        );
        let (request, room, _) = focus_requests(&state.take_outbox())
            .into_iter()
            .next()
            .expect("a focus request");
        // Focused first, then the list carries the event.
        let _ = state.on_event(&Event::Timeline(TimelineEvt::Focused {
            request,
            room: room.clone(),
        }));
        assert!(state.jump.is_some());
        let _ = state.on_diff(ListDiff::Reset(vec![
            message_item("$before"),
            message_item("$target"),
            message_item("$after"),
        ]));
        assert!(state.jump.is_none());
        assert_eq!(state.list.anchor(), Anchor::Free);
    }

    #[test]
    fn jump_scrolls_when_reset_comes_before_focused() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        state.take_outbox();
        let _ = state.jump_to(
            RoomId::from("!design:lattice.test"),
            EventId::from("$target"),
        );
        let (request, room, _) = focus_requests(&state.take_outbox())
            .into_iter()
            .next()
            .expect("a focus request");
        // The list carries the event before the answer: no scroll yet.
        let _ = state.on_diff(ListDiff::Reset(vec![
            message_item("$before"),
            message_item("$target"),
            message_item("$after"),
        ]));
        assert!(state.jump.is_some());
        assert_eq!(state.list.anchor(), Anchor::Bottom);
        let _ = state.on_event(&Event::Timeline(TimelineEvt::Focused { request, room }));
        assert!(state.jump.is_none());
        assert_eq!(state.list.anchor(), Anchor::Free);
    }

    #[test]
    fn confirmed_jump_is_dropped_when_reset_lacks_its_event() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        state.take_outbox();
        let _ = state.jump_to(
            RoomId::from("!design:lattice.test"),
            EventId::from("$target"),
        );
        let (request, room, _) = focus_requests(&state.take_outbox())
            .into_iter()
            .next()
            .expect("a focus request");
        let _ = state.on_event(&Event::Timeline(TimelineEvt::Focused { request, room }));
        assert!(state.jump.is_some());
        let _ = state.on_diff(ListDiff::Reset(vec![message_item("$before")]));
        assert!(state.jump.is_none());
        assert_eq!(state.list.anchor(), Anchor::Bottom);
    }

    #[test]
    fn jump_is_dropped_on_error() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        state.take_outbox();
        let _ = state.jump_to(
            RoomId::from("!design:lattice.test"),
            EventId::from("$target"),
        );
        let (request, _, _) = focus_requests(&state.take_outbox())
            .into_iter()
            .next()
            .expect("a focus request");
        let _ = state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert!(state.jump.is_none());
    }

    #[test]
    fn jump_is_dropped_when_another_room_opens() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        state.take_outbox();
        let _ = state.jump_to(RoomId::from("!other:lattice.test"), EventId::from("$event"));
        state.open(joined("!third:lattice.test"));
        assert!(state.jump.is_none());
        assert!(focus_requests(&state.take_outbox()).is_empty());
    }

    /// The joined room of the tests.
    fn design_room() -> RoomId {
        RoomId::from("!design:lattice.test")
    }

    /// A joined room with `$before` loaded and a jump to `target` (not loaded) under way: the
    /// state and the request of its focus.
    fn focus_pending(target: &str) -> (State, RequestId) {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        let _ = state.on_diff(ListDiff::Reset(vec![message_item("$before")]));
        state.take_outbox();
        let _ = state.jump_to(design_room(), EventId::from(target));
        let request = focus_requests(&state.take_outbox())
            .into_iter()
            .next()
            .map(|(request, _, _)| request)
            .expect("a focus request");
        (state, request)
    }

    /// Answers `request` with `Focused` for the design room.
    fn focused(state: &mut State, request: RequestId) {
        let _ = state.on_event(&Event::Timeline(TimelineEvt::Focused {
            request,
            room: design_room(),
        }));
    }

    #[test]
    fn focused_sets_the_highlight_and_shows_the_button() {
        let (mut state, request) = focus_pending("$target");
        assert!(!state.focused);
        focused(&mut state, request);
        assert_eq!(state.highlighted, Some(EventId::from("$target")));
        assert!(state.focused);
    }

    #[test]
    fn focused_event_is_highlighted_once_loaded() {
        let (mut state, request) = focus_pending("$target");
        focused(&mut state, request);
        let _ = state.on_diff(ListDiff::Reset(vec![
            message_item("$before"),
            message_item("$target"),
        ]));
        let target = state.event(&EventKey::Remote(EventId::from("$target")));
        assert!(target.is_some());
        assert!(is_highlighted(
            &message_item("$target"),
            state.highlighted.as_ref()
        ));
        assert!(!is_highlighted(
            &message_item("$before"),
            state.highlighted.as_ref()
        ));
    }

    #[test]
    fn jump_to_present_sends_focus_without_event_and_clears_on_its_answer() {
        let (mut state, request) = focus_pending("$target");
        focused(&mut state, request);
        state.take_outbox();
        let _ = state.update(Message::JumpToPresent);
        let focuses = focus_requests(&state.take_outbox());
        assert_eq!(focuses.len(), 1, "{focuses:?}");
        let (present, room, event) = &focuses[0];
        assert_eq!(room, &design_room());
        assert_eq!(event, &None);
        // Nothing is cleared on send: the core's answer does it.
        assert!(state.focused);
        assert_eq!(state.highlighted, Some(EventId::from("$target")));
        focused(&mut state, *present);
        assert!(!state.focused);
        assert!(state.highlighted.is_none());
        assert!(state.jump.is_none());
    }

    #[test]
    fn jump_to_present_drops_a_pending_jump() {
        let (mut state, request) = focus_pending("$target");
        let _ = state.update(Message::JumpToPresent);
        assert!(state.jump.is_none());
        // The late answer to the jump moves the core's flag only: no highlight.
        focused(&mut state, request);
        assert!(state.highlighted.is_none());
        assert!(state.focused);
        // The return goes out after that answer, and its answer ends the focus.
        let focuses = focus_requests(&state.take_outbox());
        assert_eq!(focuses.len(), 1, "{focuses:?}");
        assert_eq!(focuses[0].2, None);
        focused(&mut state, focuses[0].0);
        assert!(!state.focused);
        assert!(state.highlighted.is_none());
    }

    #[test]
    fn present_pressed_while_a_jump_is_in_flight_is_sent_after_its_answer() {
        let (mut state, request) = focus_pending("$target");
        let _ = state.update(Message::JumpToPresent);
        assert!(focus_requests(&state.take_outbox()).is_empty());
        focused(&mut state, request);
        let focuses = focus_requests(&state.take_outbox());
        assert_eq!(focuses.len(), 1, "{focuses:?}");
        assert_eq!(focuses[0].2, None);
    }

    #[test]
    fn present_error_keeps_the_button_and_pushes_the_notice() {
        let (mut state, request) = focus_pending("$target");
        focused(&mut state, request);
        state.take_outbox();
        let _ = state.update(Message::JumpToPresent);
        let (present, _, _) = focus_requests(&state.take_outbox())
            .into_iter()
            .next()
            .expect("a present request");
        let _ = state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(present),
            kind: ErrorKind::Network,
        });
        assert_eq!(
            state.take_intents(),
            [Intent::JumpNotice(jump::Notice::PresentFailed)]
        );
        assert!(state.focused);
        assert_eq!(state.highlighted, Some(EventId::from("$target")));
    }

    #[test]
    fn second_jump_is_sent_after_the_first_answers_and_wins() {
        let (mut state, first) = focus_pending("$first");
        let _ = state.jump_to(design_room(), EventId::from("$second"));
        assert!(focus_requests(&state.take_outbox()).is_empty());
        focused(&mut state, first);
        let focuses = focus_requests(&state.take_outbox());
        assert_eq!(focuses.len(), 1, "{focuses:?}");
        assert_eq!(focuses[0].2, Some(EventId::from("$second")));
        assert!(
            state.highlighted.is_none(),
            "the first answer is superseded"
        );
        focused(&mut state, focuses[0].0);
        assert_eq!(state.highlighted, Some(EventId::from("$second")));
        assert!(state.focused);
    }

    #[test]
    fn loaded_jump_while_a_focus_is_in_flight_ends_at_the_live_end() {
        let (mut state, target) = focus_pending("$target");
        // `$after` is newer than `$before`, so the jump below is not to the newest row.
        let _ = state.on_diff(ListDiff::Reset(vec![
            message_item("$before"),
            message_item("$after"),
        ]));
        let _ = state.jump_to(design_room(), EventId::from("$before"));
        assert_eq!(state.highlighted, Some(EventId::from("$before")));
        assert!(focus_requests(&state.take_outbox()).is_empty());
        focused(&mut state, target);
        let focuses = focus_requests(&state.take_outbox());
        assert_eq!(focuses.len(), 1, "{focuses:?}");
        assert_eq!(focuses[0].2, None);
        assert_eq!(state.highlighted, Some(EventId::from("$before")));
        focused(&mut state, focuses[0].0);
        assert!(!state.focused);
        assert_eq!(state.highlighted, Some(EventId::from("$before")));
    }

    #[test]
    fn found_event_is_focused_then_highlighted_with_the_button() {
        let (mut state, request) = searching(jump::Choice::LastWeek);
        let _ = state.on_event(&event_at(request, DATE_ROOM, Some("$target")));
        let focuses = focus_requests(&state.take_outbox());
        assert_eq!(focuses.len(), 1, "{focuses:?}");
        assert_eq!(focuses[0].2, Some(EventId::from("$target")));
        assert!(state.highlighted.is_none());
        focused(&mut state, focuses[0].0);
        assert_eq!(state.highlighted, Some(EventId::from("$target")));
        assert!(state.focused);
    }

    /// A jump to the newest loaded event lands at the live end, so its highlight goes at once:
    /// the list is at the bottom and the core is not focused.
    #[test]
    fn jump_to_the_newest_loaded_event_clears_its_highlight_at_once() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        let _ = state.on_diff(ListDiff::Reset(vec![
            message_item("$before"),
            message_item("$target"),
        ]));
        state.take_outbox();
        let _ = state.jump_to(design_room(), EventId::from("$target"));
        assert_eq!(state.list.anchor(), Anchor::Bottom);
        assert!(state.highlighted.is_none());
    }

    #[test]
    fn focus_error_pushes_the_notice_and_keeps_the_live_state() {
        let (mut state, request) = focus_pending("$target");
        let _ = state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(request),
            kind: ErrorKind::NotFound,
        });
        assert_eq!(
            state.take_intents(),
            [Intent::JumpNotice(jump::Notice::EventUnavailable)]
        );
        assert!(state.jump.is_none());
        assert!(state.highlighted.is_none());
        assert!(!state.focused);
    }

    /// A failed jump clears the highlight of the previous jump, and the focus stays on:
    /// the core is still focused on the live end of a previous jump.
    #[test]
    fn focus_error_clears_the_highlight_and_keeps_the_focus() {
        let (mut state, request) = focus_pending("$target");
        focused(&mut state, request);
        state.take_outbox();
        let _ = state.jump_to(design_room(), EventId::from("$other"));
        let (request, _, _) = focus_requests(&state.take_outbox())
            .into_iter()
            .next()
            .expect("a focus request");
        let _ = state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(request),
            kind: ErrorKind::NotFound,
        });
        assert!(state.highlighted.is_none());
        assert!(state.focused);
        assert_eq!(
            state.take_intents(),
            [Intent::JumpNotice(jump::Notice::EventUnavailable)]
        );
    }

    #[test]
    fn jump_to_loaded_event_highlights_it_and_keeps_the_focus() {
        let (mut state, request) = focus_pending("$target");
        focused(&mut state, request);
        let _ = state.on_diff(ListDiff::Reset(vec![
            message_item("$before"),
            message_item("$target"),
        ]));
        let _ = state.jump_to(design_room(), EventId::from("$before"));
        assert_eq!(state.highlighted, Some(EventId::from("$before")));
        assert!(state.focused);
    }

    #[test]
    fn jump_to_loaded_event_without_a_focus_highlights_it_and_asks_nothing() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        let _ = state.on_diff(ListDiff::Reset(vec![
            message_item("$before"),
            message_item("$target"),
        ]));
        state.take_outbox();
        let _ = state.jump_to(design_room(), EventId::from("$before"));
        assert_eq!(state.highlighted, Some(EventId::from("$before")));
        assert!(!state.focused);
        assert!(focus_requests(&state.take_outbox()).is_empty());
    }

    #[test]
    fn highlight_clears_at_the_live_end_when_not_focused() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        let _ = state.on_diff(ListDiff::Reset(vec![
            message_item("$before"),
            message_item("$target"),
        ]));
        state.take_outbox();
        let _ = state.jump_to(design_room(), EventId::from("$before"));
        assert_eq!(state.list.anchor(), Anchor::Free);
        assert!(state.highlighted.is_some());
        let _ = state.update(Message::JumpToBottom);
        assert_eq!(state.list.anchor(), Anchor::Bottom);
        assert!(state.highlighted.is_none());
    }

    #[test]
    fn highlight_stays_at_the_live_end_while_focused() {
        let (mut state, request) = focus_pending("$target");
        focused(&mut state, request);
        assert!(state.focused);
        assert_eq!(state.highlighted, Some(EventId::from("$target")));
        let _ = state.update(Message::JumpToBottom);
        assert_eq!(state.highlighted, Some(EventId::from("$target")));
    }

    #[test]
    fn room_change_clears_the_highlight_and_the_focus() {
        let (mut state, request) = focus_pending("$target");
        focused(&mut state, request);
        state.open(joined("!other:lattice.test"));
        assert!(state.highlighted.is_none());
        assert!(!state.focused);
    }

    #[test]
    fn stale_focused_answer_is_ignored() {
        let (mut state, _) = focus_pending("$target");
        // An answer to a request the state never sent: nothing in the state moves.
        let _ = state.on_event(&Event::Timeline(TimelineEvt::Focused {
            request: RequestId::next(),
            room: design_room(),
        }));
        assert!(state.highlighted.is_none());
        assert!(!state.focused);
        assert!(state.jump.is_some(), "the jump still waits");
    }

    #[test]
    fn network_error_on_a_jump_gives_the_generic_notice_and_clears_the_highlight() {
        let (mut state, request) = focus_pending("$target");
        focused(&mut state, request);
        let _ = state.jump_to(design_room(), EventId::from("$other"));
        let (request, _, _) = focus_requests(&state.take_outbox())
            .into_iter()
            .next()
            .expect("a focus request");
        let _ = state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert_eq!(
            state.take_intents(),
            [Intent::JumpNotice(jump::Notice::Failed)]
        );
        assert!(state.highlighted.is_none());
        assert!(state.jump.is_none());
    }

    #[test]
    fn forbidden_jump_gives_the_event_unavailable_notice() {
        let (mut state, request) = focus_pending("$target");
        let _ = state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(request),
            kind: ErrorKind::Forbidden,
        });
        assert_eq!(
            state.take_intents(),
            [Intent::JumpNotice(jump::Notice::EventUnavailable)]
        );
    }

    #[test]
    fn superseded_error_pushes_no_notice_and_sends_the_newest_target() {
        let (mut state, first) = focus_pending("$first");
        let _ = state.jump_to(design_room(), EventId::from("$second"));
        let _ = state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(first),
            kind: ErrorKind::NotFound,
        });
        assert!(state.take_intents().is_empty());
        let focuses = focus_requests(&state.take_outbox());
        assert_eq!(focuses.len(), 1, "{focuses:?}");
        assert_eq!(focuses[0].2, Some(EventId::from("$second")));
    }

    /// A joined room with `$one` and `$two` loaded, no read marker loaded, and `unread` unread
    /// messages.
    fn unread_room(unread: u64) -> State {
        let mut state = State::default();
        let mut room = joined("!design:lattice.test");
        room.unread_count = unread;
        state.open(room);
        let _ = state.on_diff(ListDiff::Reset(vec![
            message_item("$one"),
            message_item("$two"),
        ]));
        state.take_outbox();
        state
    }

    /// The `GetFullyRead` commands of `outbox`: their request and room.
    fn fully_read_requests(outbox: &[Command]) -> Vec<(RequestId, RoomId)> {
        outbox
            .iter()
            .filter_map(|command| match command {
                Command::Timeline(TimelineCmd::GetFullyRead { request, room }) => {
                    Some((*request, room.clone()))
                }
                _ => None,
            })
            .collect()
    }

    /// Sends the read marker jump and returns the request it asked with.
    fn ask_unread(state: &mut State) -> RequestId {
        let _ = state.update(Message::JumpToUnread);
        let requests = fully_read_requests(&state.take_outbox());
        assert_eq!(requests.len(), 1, "{requests:?}");
        requests[0].0
    }

    #[test]
    fn highlight_expires_after_timeout() {
        let mut state = unread_room(0);
        let _ = state.jump_to(design_room(), EventId::from("$one"));
        assert_eq!(state.highlighted, Some(EventId::from("$one")));
        let _ = state.update(Message::HighlightExpired(state.highlight_generation));
        assert!(state.highlighted.is_none());
    }

    #[test]
    fn stale_highlight_expiry_keeps_new_highlight() {
        let mut state = unread_room(0);
        let _ = state.jump_to(design_room(), EventId::from("$one"));
        let first = state.highlight_generation;
        // `$one` is not the newest row: the list stays off the live end and keeps the highlight.
        let _ = state.jump_to(design_room(), EventId::from("$one"));
        let _ = state.update(Message::HighlightExpired(first));
        assert_eq!(state.highlighted, Some(EventId::from("$one")));
        assert_ne!(state.highlight_generation, first);
        let _ = state.update(Message::HighlightExpired(state.highlight_generation));
        assert!(state.highlighted.is_none());
    }

    #[test]
    fn own_send_clears_highlight() {
        let mut state = unread_room(0);
        let _ = state.jump_to(design_room(), EventId::from("$one"));
        state.on_own_send();
        assert!(state.highlighted.is_none());
    }

    #[test]
    fn jump_to_unread_without_marker_asks_fully_read() {
        let mut state = unread_room(3);
        let request = ask_unread(&mut state);
        assert_eq!(state.fully_read, Some(request));
    }

    #[test]
    fn fully_read_answer_jumps_to_event() {
        let mut state = unread_room(3);
        let request = ask_unread(&mut state);
        let _ = state.on_event(&Event::Timeline(TimelineEvt::FullyRead {
            request,
            room: design_room(),
            event: Some(EventId::from("$one")),
        }));
        assert_eq!(state.highlighted, Some(EventId::from("$one")));
        assert!(state.fully_read.is_none());
        // An event that is not loaded is focused, as any jump does.
        let request = ask_unread(&mut state);
        let _ = state.on_event(&Event::Timeline(TimelineEvt::FullyRead {
            request,
            room: design_room(),
            event: Some(EventId::from("$far")),
        }));
        let focuses = focus_requests(&state.take_outbox());
        assert_eq!(focuses.len(), 1, "{focuses:?}");
        assert_eq!(focuses[0].2, Some(EventId::from("$far")));
    }

    #[test]
    fn fully_read_none_does_nothing() {
        let mut state = unread_room(3);
        let request = ask_unread(&mut state);
        let _ = state.on_event(&Event::Timeline(TimelineEvt::FullyRead {
            request,
            room: design_room(),
            event: None,
        }));
        assert!(state.fully_read.is_none());
        assert!(state.highlighted.is_none());
        assert!(state.jump.is_none());
        assert!(focus_requests(&state.take_outbox()).is_empty());
        assert!(state.take_intents().is_empty());
        // The same silence for an error of the request.
        let request = ask_unread(&mut state);
        let _ = state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert!(state.fully_read.is_none());
        assert!(state.take_intents().is_empty());
    }

    #[test]
    fn unread_bar_needs_unread_messages_when_marker_is_not_loaded() {
        assert!(unread_room(3).unread_above_view());
        assert!(!unread_room(0).unread_above_view());
    }

    #[test]
    fn superseded_focus_error_is_silent() {
        let (mut state, request) = focus_pending("$target");
        let _ = state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(request),
            kind: ErrorKind::Other("superseded by a newer focus".to_owned()),
        });
        assert!(state.take_intents().is_empty());
        assert!(state.focus.in_flight.is_none());
    }

    #[test]
    fn reply_quote_click_jumps() {
        let mut state = State::default();
        state.open(joined("!design:lattice.test"));
        state.take_outbox();
        let _ = state.update(Message::Tile(tiles::Message::Decoration(
            tiles::decorations::Message::JumpTo(EventId::from("$quoted")),
        )));
        let focuses = focus_requests(&state.take_outbox());
        assert_eq!(focuses.len(), 1, "{focuses:?}");
        assert_eq!(focuses[0].1.as_str(), "!design:lattice.test");
        assert_eq!(focuses[0].2.as_ref(), Some(&EventId::from("$quoted")));
    }

    /// The room of the date tests.
    const DATE_ROOM: &str = "!design:lattice.test";

    /// The ms since the epoch of `at`, a UTC time.
    fn utc_ms(year: i32, month: u32, day: u32, hour: u32) -> u64 {
        let at = Utc.with_ymd_and_hms(year, month, day, hour, 0, 0).unwrap();
        u64::try_from(at.timestamp_millis()).unwrap()
    }

    /// The date searches of `outbox`: the request, the room and the timestamp of each.
    fn search_requests(outbox: &[Command]) -> Vec<(RequestId, RoomId, u64)> {
        outbox
            .iter()
            .filter_map(|command| match command {
                Command::Timeline(TimelineCmd::FindEventAt {
                    request,
                    room,
                    timestamp_ms,
                }) => Some((*request, room.clone(), *timestamp_ms)),
                _ => None,
            })
            .collect()
    }

    /// The core's answer to a date search: `event` found, or none.
    fn event_at(request: RequestId, room: &str, event: Option<&str>) -> Event {
        Event::Timeline(TimelineEvt::EventAt {
            request,
            room: RoomId::from(room),
            event: event.map(EventId::from),
        })
    }

    /// A room open and joined, with its outbox taken, and a search for `choice` at 2026-03-31
    /// 12:00 UTC sent. Returns the state and the request of the search.
    fn searching(choice: jump::Choice) -> (State, RequestId) {
        let mut state = State::default();
        state.open(joined(DATE_ROOM));
        state.take_outbox();
        let _ = state.jump_by_choice(choice, utc_ms(2026, 3, 31, 12), &Utc);
        let requests = search_requests(&state.take_outbox());
        let request = requests.first().map(|(request, _, _)| *request);
        (state, request.unwrap())
    }

    #[test]
    fn last_week_asks_for_the_local_midnight_seven_days_back() {
        let mut state = State::default();
        state.open(joined(DATE_ROOM));
        state.take_outbox();
        // 2026-03-31 12:00 UTC: seven days before is 2026-03-24.
        let _ = state.jump_by_choice(jump::Choice::LastWeek, utc_ms(2026, 3, 31, 12), &Utc);
        let searches = search_requests(&state.take_outbox());
        assert_eq!(searches.len(), 1, "{searches:?}");
        assert_eq!(searches[0].1.as_str(), DATE_ROOM);
        assert_eq!(searches[0].2, utc_ms(2026, 3, 24, 0));
    }

    #[test]
    fn last_month_clamps_and_beginning_asks_for_zero() {
        let mut state = State::default();
        state.open(joined(DATE_ROOM));
        state.take_outbox();
        // 2026-03-31 minus one month is 2026-02-28.
        let _ = state.jump_by_choice(jump::Choice::LastMonth, utc_ms(2026, 3, 31, 12), &Utc);
        let _ = state.jump_by_choice(jump::Choice::Beginning, utc_ms(2026, 3, 31, 12), &Utc);
        let searches = search_requests(&state.take_outbox());
        let stamps: Vec<u64> = searches.iter().map(|(_, _, ts)| *ts).collect();
        assert_eq!(stamps, [utc_ms(2026, 2, 28, 0), 0]);
    }

    #[test]
    fn found_event_is_focused() {
        let (mut state, request) = searching(jump::Choice::Beginning);
        let _ = state.on_event(&event_at(request, DATE_ROOM, Some("$found")));
        let focuses = focus_requests(&state.take_outbox());
        assert_eq!(focuses.len(), 1, "{focuses:?}");
        assert_eq!(focuses[0].2.as_ref(), Some(&EventId::from("$found")));
        assert!(state.date_search.is_none());
    }

    #[test]
    fn answer_of_another_request_is_ignored() {
        let (mut state, _) = searching(jump::Choice::Beginning);
        let _ = state.on_event(&event_at(RequestId::next(), DATE_ROOM, Some("$found")));
        assert!(state.take_outbox().is_empty());
        assert!(state.take_intents().is_empty());
        assert!(state.date_search.is_some());
    }

    #[test]
    fn no_event_after_the_day_shows_a_notice() {
        let (mut state, request) = searching(jump::Choice::LastWeek);
        let _ = state.on_event(&event_at(request, DATE_ROOM, None));
        assert_eq!(
            state.take_intents(),
            [Intent::JumpNotice(jump::Notice::NoMessages(Some(
                "2026-03-24".to_owned()
            )))]
        );
        assert!(state.date_search.is_none());
    }

    #[test]
    fn failed_search_shows_a_notice() {
        let (mut state, request) = searching(jump::Choice::LastWeek);
        let _ = state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert_eq!(
            state.take_intents(),
            [Intent::JumpNotice(jump::Notice::Failed)]
        );
        assert!(state.date_search.is_none());
    }

    #[test]
    fn invalid_or_future_date_is_refused_and_kept_in_the_dialog() {
        let mut state = State::default();
        state.open(joined(DATE_ROOM));
        state.take_outbox();
        let _ = state.update(Message::Tile(tiles::Message::Jump(jump::Choice::Date)));
        let _ = state.update(Message::Date(jump::Message::Input("2026-02-30".to_owned())));
        let _ = state.update(Message::Date(jump::Message::Submit));
        assert_eq!(
            state.date_entry,
            Some(jump::Entry {
                text: "2026-02-30".to_owned(),
                error: Some(jump::DateError::Invalid),
            })
        );
        let _ = state.update(Message::Date(jump::Message::Input("2999-01-01".to_owned())));
        let _ = state.update(Message::Date(jump::Message::Submit));
        assert_eq!(
            state.date_entry.as_ref().and_then(|entry| entry.error),
            Some(jump::DateError::Future)
        );
        assert!(search_requests(&state.take_outbox()).is_empty());
    }

    #[test]
    fn valid_date_closes_the_dialog_and_searches_from_its_midnight() {
        let mut state = State::default();
        state.open(joined(DATE_ROOM));
        state.take_outbox();
        let _ = state.update(Message::Tile(tiles::Message::Jump(jump::Choice::Date)));
        let _ = state.submit_date(utc_ms(2026, 3, 31, 12), &Utc);
        assert!(state.date_entry.is_some());
        let _ = state.update(Message::Date(jump::Message::Input("2026-03-01".to_owned())));
        let _ = state.submit_date(utc_ms(2026, 3, 31, 12), &Utc);
        assert!(state.date_entry.is_none());
        let searches = search_requests(&state.take_outbox());
        assert_eq!(searches.len(), 1, "{searches:?}");
        assert_eq!(searches[0].2, utc_ms(2026, 3, 1, 0));
    }

    #[test]
    fn opening_another_room_drops_the_search() {
        let (mut state, request) = searching(jump::Choice::LastWeek);
        state.open(joined("!other:lattice.test"));
        assert!(state.date_search.is_none());
        let _ = state.on_event(&event_at(request, DATE_ROOM, Some("$found")));
        assert!(focus_requests(&state.take_outbox()).is_empty());
        assert!(state.take_intents().is_empty());
    }

    #[test]
    fn beginning_with_no_event_shows_a_notice_without_a_day() {
        let (mut state, request) = searching(jump::Choice::Beginning);
        let _ = state.on_event(&event_at(request, DATE_ROOM, None));
        assert_eq!(
            state.take_intents(),
            [Intent::JumpNotice(jump::Notice::NoMessages(None))]
        );
    }

    #[test]
    fn second_jump_while_pending_drops_the_first_answer() {
        let (mut state, first) = searching(jump::Choice::LastWeek);
        let _ = state.jump_by_choice(jump::Choice::Beginning, utc_ms(2026, 3, 31, 12), &Utc);
        let searches = search_requests(&state.take_outbox());
        assert_eq!(searches.len(), 1, "{searches:?}");
        let second = searches[0].0;
        let _ = state.on_event(&event_at(first, DATE_ROOM, Some("$old")));
        assert!(focus_requests(&state.take_outbox()).is_empty());
        assert!(state.take_intents().is_empty());
        let _ = state.on_event(&event_at(second, DATE_ROOM, Some("$new")));
        let focuses = focus_requests(&state.take_outbox());
        assert_eq!(focuses.len(), 1, "{focuses:?}");
        assert_eq!(focuses[0].2.as_ref(), Some(&EventId::from("$new")));
    }

    #[test]
    fn answer_of_another_room_is_ignored() {
        let (mut state, request) = searching(jump::Choice::LastWeek);
        let _ = state.on_event(&event_at(request, "!other:lattice.test", Some("$found")));
        assert!(focus_requests(&state.take_outbox()).is_empty());
        assert!(state.take_intents().is_empty());
        assert!(state.date_search.is_some());
    }

    #[test]
    fn error_of_another_request_does_not_end_the_search() {
        let (mut state, request) = searching(jump::Choice::LastWeek);
        let _ = state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(RequestId::next()),
            kind: ErrorKind::Network,
        });
        assert!(state.take_intents().is_empty());
        assert!(
            state
                .date_search
                .as_ref()
                .is_some_and(|search| search.request == request)
        );
    }

    #[test]
    fn dismiss_clears_the_date_entry_and_asks_nothing() {
        let mut state = State::default();
        state.open(joined(DATE_ROOM));
        state.take_outbox();
        let _ = state.update(Message::Tile(tiles::Message::Jump(jump::Choice::Date)));
        let _ = state.update(Message::Date(jump::Message::Input("2026-03-01".to_owned())));
        assert!(state.date_entry.is_some());
        let _ = state.update(Message::Date(jump::Message::Dismiss));
        assert!(state.date_entry.is_none());
        assert!(search_requests(&state.take_outbox()).is_empty());
        assert!(state.take_intents().is_empty());
        assert!(state.date_search.is_none());
    }

    #[test]
    fn date_before_1970_searches_from_the_start_of_the_room() {
        let mut state = State::default();
        state.open(joined(DATE_ROOM));
        state.take_outbox();
        let _ = state.update(Message::Tile(tiles::Message::Jump(jump::Choice::Date)));
        let _ = state.update(Message::Date(jump::Message::Input("1969-12-31".to_owned())));
        let _ = state.submit_date(utc_ms(2026, 3, 31, 12), &Utc);
        assert!(state.date_entry.is_none());
        let searches = search_requests(&state.take_outbox());
        assert_eq!(searches.len(), 1, "{searches:?}");
        assert_eq!(searches[0].2, 0);
        assert_eq!(
            state.date_search.as_ref().and_then(|s| s.day.clone()),
            Some("1969-12-31".to_owned())
        );
    }

    #[test]
    fn leap_day_is_accepted_and_the_day_after_a_non_leap_february_is_refused() {
        let mut state = State::default();
        state.open(joined(DATE_ROOM));
        state.take_outbox();
        let _ = state.update(Message::Tile(tiles::Message::Jump(jump::Choice::Date)));
        let _ = state.update(Message::Date(jump::Message::Input("2026-02-29".to_owned())));
        let _ = state.submit_date(utc_ms(2026, 3, 31, 12), &Utc);
        assert_eq!(
            state.date_entry.as_ref().and_then(|entry| entry.error),
            Some(jump::DateError::Invalid)
        );
        let _ = state.update(Message::Date(jump::Message::Input("2024-02-29".to_owned())));
        let _ = state.submit_date(utc_ms(2026, 3, 31, 12), &Utc);
        assert!(state.date_entry.is_none());
        let searches = search_requests(&state.take_outbox());
        assert_eq!(searches.len(), 1, "{searches:?}");
        assert_eq!(searches[0].2, utc_ms(2024, 2, 29, 0));
    }

    #[test]
    fn submit_without_a_joined_room_keeps_the_dialog_and_notices() {
        let mut state = State::default();
        let _ = state.update(Message::Tile(tiles::Message::Jump(jump::Choice::Date)));
        let _ = state.update(Message::Date(jump::Message::Input("2026-03-01".to_owned())));
        let _ = state.submit_date(utc_ms(2026, 3, 31, 12), &Utc);
        assert!(state.date_entry.is_some());
        assert!(search_requests(&state.take_outbox()).is_empty());
        assert_eq!(
            state.take_intents(),
            [Intent::JumpNotice(jump::Notice::Failed)]
        );
    }

    #[test]
    fn update_submit_searches_from_the_local_midnight() {
        // The clock and the zone of `update` are the machine's: the expected midnight is the
        // local one, whatever the zone.
        let mut state = State::default();
        state.open(joined(DATE_ROOM));
        state.take_outbox();
        let _ = state.update(Message::Tile(tiles::Message::Jump(jump::Choice::Date)));
        let _ = state.update(Message::Date(jump::Message::Input("2024-02-29".to_owned())));
        let _ = state.update(Message::Date(jump::Message::Submit));
        assert!(state.date_entry.is_none());
        let day = chrono::NaiveDate::from_ymd_opt(2024, 2, 29).unwrap();
        let expected = jump::day_ms(day, &local_zone()).unwrap();
        let searches = search_requests(&state.take_outbox());
        assert_eq!(searches.len(), 1, "{searches:?}");
        assert_eq!(searches[0].2, expected);
    }

    #[test]
    fn update_submit_keeps_a_day_that_does_not_exist_in_the_dialog() {
        let mut state = State::default();
        state.open(joined(DATE_ROOM));
        state.take_outbox();
        let _ = state.update(Message::Tile(tiles::Message::Jump(jump::Choice::Date)));
        let _ = state.update(Message::Date(jump::Message::Input("2026-02-29".to_owned())));
        let _ = state.update(Message::Date(jump::Message::Submit));
        assert_eq!(
            state.date_entry.as_ref().and_then(|entry| entry.error),
            Some(jump::DateError::Invalid)
        );
        assert!(search_requests(&state.take_outbox()).is_empty());
    }

    /// The room of the reaction picker tests.
    const PICKER_ROOM: &str = "!design:lattice.test";

    fn zorb() -> Emoticon {
        Emoticon {
            shortcode: "zorb".to_owned(),
            mxc: MxcUri::from("mxc://h/zorb"),
            body: None,
        }
    }

    fn zorb_pack() -> ImagePack {
        ImagePack {
            id: "room/zorbs".to_owned(),
            name: "Zorbs".to_owned(),
            avatar: None,
            emoticons: vec![zorb()],
        }
    }

    /// The request of the image packs listing in `outbox`, if any.
    fn packs_listing(outbox: &[Command]) -> Option<RequestId> {
        outbox.iter().find_map(|command| match command {
            Command::Timeline(TimelineCmd::GetImagePacks { request, .. }) => Some(*request),
            _ => None,
        })
    }

    /// A room open, with the reaction picker opened on the message `$message`. Returns the
    /// request of its packs listing.
    fn open_picker(state: &mut State) -> RequestId {
        state.open(joined(PICKER_ROOM));
        let _ = state.take_outbox();
        let _ = state.update(Message::Action(actions::Message::ReactMore(target(
            "$message",
        ))));
        packs_listing(&state.take_outbox()).expect("a packs listing")
    }

    /// The toggles of a reaction in `outbox`: the reaction keys, in order.
    fn toggled(outbox: &[Command]) -> Vec<String> {
        outbox
            .iter()
            .filter_map(|command| match command {
                Command::Timeline(TimelineCmd::ToggleReaction {
                    room,
                    key,
                    reaction,
                    ..
                }) if room.as_str() == PICKER_ROOM
                    && key == &EventKey::Remote(EventId::from("$message")) =>
                {
                    Some(reaction.clone())
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn react_more_opens_picker_and_requests_packs() {
        let mut state = State::default();
        state.open(joined(PICKER_ROOM));
        let _ = state.take_outbox();
        let _ = state.update(Message::Action(actions::Message::ReactMore(target(
            "$message",
        ))));
        assert!(state.reaction_picker.is_some());
        let outbox = state.take_outbox();
        assert!(packs_listing(&outbox).is_some(), "{outbox:?}");
        assert!(toggled(&outbox).is_empty());
    }

    #[test]
    fn picking_glyph_toggles_reaction_and_closes() {
        let mut state = State::default();
        let _ = open_picker(&mut state);
        let (emoji, glyph) = emoji_picker::data::lookup("👍").expect("the thumbs up");
        let cell = emoji_picker::Cell { emoji, glyph };
        let _ = state.update(Message::ReactionPicker(emoji_picker::Message::Pick(cell)));
        assert_eq!(toggled(&state.take_outbox()), [glyph.to_owned()]);
        assert!(state.reaction_picker.is_none());
    }

    #[test]
    fn picking_custom_toggles_mxc_reaction() {
        let mut state = State::default();
        let request = open_picker(&mut state);
        let _ = state.on_event(&Event::Timeline(TimelineEvt::ImagePacks {
            request,
            room: Some(RoomId::from(PICKER_ROOM)),
            packs: vec![zorb_pack()],
        }));
        let _ = state.take_outbox();
        let _ = state.update(Message::ReactionPicker(emoji_picker::Message::PickCustom(
            zorb(),
        )));
        assert_eq!(toggled(&state.take_outbox()), ["mxc://h/zorb".to_owned()]);
        assert!(state.reaction_picker.is_none());
    }

    #[test]
    fn picker_ignores_other_pack_answers() {
        let mut state = State::default();
        let request = open_picker(&mut state);
        let other = RequestId::next();
        assert_ne!(other, request);
        let _ = state.on_event(&Event::Timeline(TimelineEvt::ImagePacks {
            request: other,
            room: Some(RoomId::from(PICKER_ROOM)),
            packs: vec![zorb_pack()],
        }));
        let packs = state
            .reaction_picker
            .as_ref()
            .map(|(_, picker)| picker.packs().len());
        assert_eq!(packs, Some(0));
        assert_eq!(state.packs_request, Some(request));
    }

    #[test]
    fn escape_closes_picker_without_reaction() {
        let mut state = State::default();
        let _ = open_picker(&mut state);
        let _ = state.update(Message::ReactionPicker(emoji_picker::Message::Escape));
        assert!(state.take_outbox().iter().all(|command| !matches!(
            command,
            Command::Timeline(TimelineCmd::ToggleReaction { .. })
        )));
        assert!(state.reaction_picker.is_none());
    }

    #[test]
    fn react_more_again_closes_picker_of_the_same_event() {
        let mut state = State::default();
        let _ = open_picker(&mut state);
        let _ = state.update(Message::Action(actions::Message::ReactMore(target(
            "$message",
        ))));
        assert!(state.reaction_picker.is_none());
        assert!(toggled(&state.take_outbox()).is_empty());
    }

    #[test]
    fn react_more_on_another_event_moves_picker() {
        let mut state = State::default();
        let _ = open_picker(&mut state);
        let _ = state.update(Message::Action(actions::Message::ReactMore(target(
            "$other",
        ))));
        let open = state.reaction_picker.as_ref().map(|(open, _)| open.clone());
        assert_eq!(open, Some(target("$other")));
    }
}
