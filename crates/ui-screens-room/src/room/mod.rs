//! Room view (W6): header, timeline, jump-to-bottom and jump-to-unread pills, typing line, file
//! drop, and the invite / join screen for a room we are not in. The room view owns the
//! timeline list and the commands it needs; the app forwards core events and diffs to it and
//! sends what it queues.

mod header;
pub mod home;
mod invite;
#[cfg(any(test, feature = "test-util"))]
pub use invite::Message as InviteMessage;

pub mod actions;
mod events;
pub mod jump;
pub mod live_share;
mod position;
pub mod tiles;
mod update;
mod view;

pub use position::Position;
use position::Resume;
use view::*;

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

use crate::theme::fonts::text;
use chrono::TimeZone;
use core_api::calls::CallIntent;
use core_api::media::MediaRef;
use core_api::rooms::{Membership, RoomSummary};
use core_api::timeline::{
    EventItem, EventKey, ImagePack, SendState, StateChange, TimelineCmd, TimelineContent,
    TimelineEvt, TimelineItem, TimelineItemId, TimelineItemKind, VirtualItem,
};
use core_api::{
    Command, ErrorKind, Event, EventId, ListDiff, RequestId, RoomId, RoomsCmd, RoomsEvt, UserId,
};
use iced::widget::{self, Column, container, row, stack};
use iced::{Element, Length, Subscription, Task, event, window};

use crate::display_prefs::DisplayPrefs;
use crate::message_ref::MessageRef;
use crate::model::extensions::{ExtCtx, ExtMessage, Extensions};
use crate::screens::extras::{self, streamer};
use crate::screens::room;
use crate::t;
use crate::theme;
use crate::widgets::button;
use crate::widgets::effects;
use crate::widgets::emoji_picker;
use crate::widgets::media::lightbox::Picture;
use crate::widgets::media::video_player::VideoClip;
use crate::widgets::media::voice_tile::VoiceProgress;
use crate::widgets::motion;
use crate::widgets::time::{format_day, local_zone, now_ms};
use crate::widgets::virtual_list::{self, Anchor, Edge};

/// Events requested per backwards pagination.
const PAGE_SIZE: u16 = 50;

/// Whether the hover bar of a timeline row is left off while a popup is open over the timeline
/// (a composer's, of the room or of the thread pane). The bar and its tooltips would draw over
/// the popup, so the rows behind it get none; the row whose reaction picker is open keeps its
/// bar, since the picker hangs from it.
pub fn bar_covered(popup_open: bool, picker_on_row: bool) -> bool {
    popup_open && !picker_on_row
}

/// How long a jump's highlight stays on its event before it clears by itself.
const HIGHLIGHT_FOR: Duration = Duration::from_secs(5);

/// The search field of the reaction picker: its own id, apart from the composer's picker.
const REACTION_PICKER_FIELD: &str = "w11-reaction-picker-search";

/// The reading position kept across a layout change that resized the timeline rows: the row
/// at the top of the viewport and its inset, restored once the new rows are measured.
#[derive(Debug)]
struct LayoutAnchor {
    row: usize,
    inset: f32,
    restored: bool,
    /// The event of the row, when a tab came back to it: the row follows it as older messages load
    /// above.
    event: Option<EventId>,
}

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
    /// Whether the room list held the open room at its last report. The list drops the rooms
    /// the user is no longer in (a kick or a ban never reaches the view as a `Left` summary), so
    /// a joined room that leaves the list is probed for a removal (see `on_missing_from_list`).
    listed: bool,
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
    /// The reading position to restore after a layout change resized the rows.
    layout_anchor: Option<LayoutAnchor>,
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
    /// The event the core timeline is focused on, while `focused`.
    focused_at: Option<EventId>,
    /// The reading position a tab comes back to, until the list shows it.
    resume: Option<Resume>,
    /// The room was just shown by a change of tab: nothing is marked read until it was looked at
    /// for a moment. The number is the one of [`Message::Looked`].
    glance: Option<u64>,
    /// How many glances there were.
    glances: u64,
    /// The focus requests to the core: one in flight, and the latest target waiting after it.
    focus: Focus,
    /// Whether the open list is the live timeline (not a timeline focused on an event).
    list_live: bool,
    /// Whether nothing is marked read for now (see [`State::hold_read_marker`]).
    marker_held: bool,
    /// The newest remote event of the live timeline: its key and timestamp.
    live_tip: Option<(EventId, u64)>,
    /// Whether a "Jump to present" asked to scroll to the newest message once answered.
    present_scroll: bool,
    /// The request for the event of the read marker, sent when the marker is not loaded.
    fully_read: Option<RequestId>,
    /// The request for the read marker sent on open, when the room had unread messages.
    unread_request: Option<RequestId>,
    /// The read marker (`m.fully_read`) as it was when the room was opened with unread
    /// messages: the first unread message follows it. Reading the bottom moves the marker at
    /// once, so the bar follows this one, as Element's follows a read marker the user has not
    /// reached yet. Cleared by the jump to it or when the user scrolls to it.
    first_unread: Option<EventId>,
    /// Index of `first_unread` in the list, computed when the timeline changes.
    first_unread_index: Option<usize>,
    /// The read marker of the room as it was when it was opened with unread messages, for the
    /// "New messages" divider. Unlike `first_unread` it is kept until the room is left, so the
    /// divider stays while the user reads.
    divider_after: Option<EventId>,
    /// The item the divider is drawn above, computed when the timeline changes.
    divider: Option<TimelineItemId>,
    /// The reaction picker of a message, while it is open: the message reacted to, and the
    /// picker (see [`State::open_reaction_picker`]).
    reaction_picker: Option<(actions::Target, emoji_picker::State)>,
    /// The image packs of the room asked for the reaction picker: only its answer is applied.
    packs_request: Option<RequestId>,
    /// The image packs of the open room asked for the shortcodes of its reactions: only its answer
    /// is applied.
    names_request: Option<RequestId>,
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
    /// The power levels asked for: only its answer is applied, a newer request replaces it.
    permissions_request: Option<RequestId>,
    /// The room whose pinned events were asked for, taken by the app so the pinned page of the
    /// right panel lists them again.
    pins_requested: Option<RoomId>,
    /// The chat effect playing over the timeline, started by the last live message that has one.
    chat_effect: Option<effects::Trigger>,
    /// How many chat effects started in this session: each one gets a new id, so it restarts.
    effects_started: u64,
    /// Whether the homeserver advertises a LiveKit focus for group calls, as the app set it
    /// from the announced capabilities. `true` while unknown: the header then drops its
    /// group call buttons only for a confirmed absence of focus.
    group_calls: bool,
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
            listed: false,
            invite: invite::State::default(),
            paginate_request: None,
            settings_request: None,
            successor: None,
            successor_request: None,
            marked: None,
            prefs: DisplayPrefs::default(),
            outbox: Vec::new(),
            intents: Vec::new(),
            layout_anchor: None,
            jump: None,
            date_search: None,
            date_entry: None,
            highlighted: None,
            highlight_generation: 0,
            focused: false,
            focused_at: None,
            resume: None,
            glance: None,
            glances: 0,
            focus: Focus::default(),
            list_live: true,
            marker_held: false,
            live_tip: None,
            present_scroll: false,
            fully_read: None,
            unread_request: None,
            first_unread: None,
            first_unread_index: None,
            divider_after: None,
            divider: None,
            reaction_picker: None,
            packs_request: None,
            names_request: None,
            picker_emoji: tiles::Emoji::default(),
            reaction_recent: Vec::new(),
            me: None,
            live_share: None,
            pinned: HashSet::new(),
            pinned_request: None,
            permissions_request: None,
            pins_requested: None,
            chat_effect: None,
            effects_started: 0,
            group_calls: true,
        }
    }
}

/// Screen messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// A message of an extension entry (tile overlay, message menu item), for the app.
    Ext(ExtMessage),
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
    /// The room shown by a change of tab stayed long enough to be read (see [`State::resume`]).
    Looked(u64),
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
    /// The header's voice or video call button.
    StartCall(CallIntent),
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
    /// Start a call of the open room: voice is an audio call, video a video call.
    StartCall(CallIntent),
    /// Start a chat (the home page's button): the room list's "Start new chat" entry.
    StartChat,
    /// Explore the public rooms (the home page's button): the room list's "Explore public rooms".
    ExploreRooms,
    /// Create a room (the home page's button): the room list's "New room" entry.
    NewRoom,
    /// Files were dropped on the room: upload them (the upload dialog is 6.5b).
    UploadFiles(Vec<std::path::PathBuf>),
    /// Accept an in-room verification request (its tile): the verification screen takes it.
    AcceptVerification(core_api::crypto::VerificationFlow),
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
    /// Copy an image of the timeline to the clipboard.
    CopyImage(MediaRef),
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
        self.tiles.set_emoji_names(&[]);
        self.names_request = None;
        if joined {
            let request = RequestId::next();
            self.names_request = Some(request);
            self.outbox
                .push(Command::Timeline(TimelineCmd::GetImagePacks {
                    request,
                    room: Some(room.id.clone()),
                }));
        }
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
            Membership::Left | Membership::Banned => {
                let command = self.invite.request_removal(room.id.clone());
                self.outbox.push(command);
            }
            Membership::Knocked => {}
        }
        if let Some(jump) = pending.filter(|_| joined) {
            self.request_focus(jump.room.clone(), Target::Event(jump.event.clone()));
            self.jump = Some(jump);
        }
        if joined {
            self.request_pinned(room.id.clone());
            self.request_permissions(room.id.clone());
        }
        if joined && room.unread_count > 0 {
            // Asked before the timeline loads and marks the room read, which moves the marker.
            let request = RequestId::next();
            self.unread_request = Some(request);
            self.outbox
                .push(Command::Timeline(TimelineCmd::GetFullyRead {
                    request,
                    room: room.id.clone(),
                }));
        }
        self.room = Some(room);
        self.listed = true;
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

    /// Asks the core for our power levels in `room`, answered by [`RoomsEvt::Permissions`]. A
    /// newer request replaces the one in flight.
    fn request_permissions(&mut self, room: RoomId) {
        let request = RequestId::next();
        self.permissions_request = Some(request);
        self.outbox
            .push(Command::Rooms(RoomsCmd::GetPermissions { request, room }));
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
        self.resume = None;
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
    /// without a focus, unless it is already live; a jump still pending is dropped. The
    /// highlight and the button go when the core answers, and the list then scrolls to the
    /// newest message if it is not there yet.
    fn jump_to_present(&mut self) -> Task<Message> {
        let Some(room) = self.timeline_room().cloned() else {
            return Task::none();
        };
        self.jump = None;
        self.resume = None;
        if !self.focused && self.focus.in_flight.is_none() && self.focus.queued.is_none() {
            if self.list.at_bottom() {
                return Task::none();
            }
            let task = self.list.scroll_to_end().map(Message::Timeline);
            return self.after_list_change(task);
        }
        self.present_scroll = true;
        self.request_focus(
            room,
            Target::Present {
                keep_highlight: false,
            },
        );
        Task::none()
    }

    /// Asks the core for `target` in `room`: sent now when no focus request is in flight, else
    /// kept as the latest target to send once the request in flight answers. A target equal to
    /// the one in flight is not sent twice.
    fn request_focus(&mut self, room: RoomId, target: Target) {
        if let Some((_, current)) = self.focus.in_flight.as_mut() {
            match (current, target) {
                (
                    Target::Present { keep_highlight },
                    Target::Present {
                        keep_highlight: next,
                    },
                ) => {
                    *keep_highlight |= next;
                }
                (Target::Event(current), Target::Event(next)) if *current == next => {}
                (_, next) => {
                    if self.focus.queued.as_ref() != Some(&next) {
                        self.focus.queued = Some(next);
                    }
                }
            }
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
                self.focused_at = Some(event.clone());
                if superseded {
                    Task::none()
                } else {
                    self.list_live = false;
                    self.land_focused_jump(&event)
                }
            }
            (Target::Event(_), Some(kind)) => {
                if !superseded && !is_superseded(kind) {
                    self.jump = None;
                    self.highlighted = None;
                    // The user asked for a room, not for this message: the newest ones do.
                    if self.resume.take().is_none() {
                        self.intents.push(Intent::JumpNotice(jump_failure(kind)));
                    }
                }
                Task::none()
            }
            (Target::Present { keep_highlight }, None) => {
                let at_live_end = self.focused_at_live_end();
                self.focused = false;
                self.focused_at = None;
                if at_live_end {
                    self.list_live = true;
                }
                if !keep_highlight {
                    self.highlighted = None;
                }
                let scroll = std::mem::take(&mut self.present_scroll);
                if scroll && !self.list.at_bottom() {
                    self.list.scroll_to_end().map(Message::Timeline)
                } else {
                    Task::none()
                }
            }
            (Target::Present { .. }, Some(kind)) => {
                self.present_scroll = false;
                if !is_superseded(kind) {
                    self.intents
                        .push(Intent::JumpNotice(jump::Notice::PresentFailed));
                }
                Task::none()
            }
        };
        let task = task.chain(self.settle_resume(false));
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

    /// Closes the open room and forgets the preview caches (account switch).
    pub fn reset_account(&mut self) {
        self.close_room();
        self.tiles.reset_account();
    }

    /// The open room when it is an invite we have not answered yet (the invite screen is shown).
    pub fn open_invite(&self) -> Option<&RoomId> {
        self.open_invite_summary().map(|room| &room.id)
    }

    /// The summary of the open invite, see [`Self::open_invite`].
    pub fn open_invite_summary(&self) -> Option<&RoomSummary> {
        self.room
            .as_ref()
            .filter(|room| room.membership == Membership::Invited)
    }

    /// Whether the invite screen sent a decline that the core answered.
    pub fn invite_declined(&self) -> bool {
        self.invite.declined()
    }

    /// Whether the invite screen forgot the open room and the core answered: it is gone for good.
    pub fn invite_forgotten(&self) -> bool {
        self.invite.forgotten()
    }

    /// The open room, `None` when no room is open.
    pub fn current(&self) -> Option<&RoomId> {
        self.room.as_ref().map(|room| &room.id)
    }

    /// Whether the open room is a direct message. False when no room is open.
    pub fn is_direct(&self) -> bool {
        self.room.as_ref().is_some_and(|room| room.is_dm)
    }

    /// Whether the open room is a direct message of two joined members: the only rooms a 1:1 call
    /// runs in. False when no room is open.
    pub fn is_pair(&self) -> bool {
        self.room
            .as_ref()
            .is_some_and(|room| room.is_dm && room.member_count == 2)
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
        // Removed while the room was open (a kick or a ban arrived): ask who did it.
        let removed = open.membership != room.membership
            && matches!(room.membership, Membership::Left | Membership::Banned);
        let id = room.id.clone();
        self.tiles.set_encrypted(room.is_encrypted);
        let read = room.unread_count == 0;
        self.room = Some(room);
        self.listed = true;
        if read {
            // The room was read to its newest message: the marker moved past the first
            // unread one, so the jump-to-unread pill has nothing left to do.
            self.first_unread = None;
            self.first_unread_index = None;
        }
        if removed {
            let command = self.invite.request_removal(id.clone());
            self.outbox.push(command);
        }
        match (was_joined, is_joined) {
            (true, false) => self.leave_timeline(id),
            (false, true) => self
                .outbox
                .push(Command::Timeline(TimelineCmd::WatchTyping { room: id })),
            _ => {}
        }
    }

    /// The open room is not in the room list any more. The list keeps only the rooms the user is
    /// in, so a joined room that vanished may be one the user was removed from: asks the core who
    /// removed them (it answers "nobody" for a room the user is still in, as when the scope or
    /// the filter changed). Asked once per time the room leaves the list.
    pub fn on_missing_from_list(&mut self) {
        let Some(open) = self.room.as_ref() else {
            return;
        };
        if !self.listed || open.membership != Membership::Joined {
            return;
        }
        self.listed = false;
        let command = self.invite.request_removal(open.id.clone());
        self.outbox.push(command);
    }

    /// Shows the open room as removed: a kick (`Left`) or a ban, with the notice and the Join
    /// button of the invite screen, and no timeline nor composer. The removal came from the core.
    fn show_removed(&mut self, banned: bool) {
        let Some(open) = self.room.as_mut() else {
            return;
        };
        open.membership = if banned {
            Membership::Banned
        } else {
            Membership::Left
        };
        let id = open.id.clone();
        self.leave_timeline(id);
    }

    /// The account display settings the view uses.
    pub fn prefs(&self) -> DisplayPrefs {
        self.prefs
    }

    /// Sets the account display settings: the timeline's rows and the typing line follow them,
    /// and the read receipts sent from now on. A layout change resizes every row, so the reading
    /// position of a scrolled timeline is kept across the relayout.
    pub fn set_prefs(&mut self, prefs: DisplayPrefs) {
        let layout_changed =
            prefs.layout != self.prefs.layout || prefs.compact_layout != self.prefs.compact_layout;
        if layout_changed && self.list.anchor() == Anchor::Free && !self.list.items().is_empty() {
            let (row, inset) = self.list.top_anchor();
            self.layout_anchor = Some(LayoutAnchor {
                row,
                inset,
                restored: false,
                event: None,
            });
        }
        self.prefs = prefs;
        self.tiles.set_prefs(prefs, self.list.items());
        self.refresh_derived();
    }

    /// Tells the timeline which voice message plays and its progress (`None` when nothing
    /// plays). The app calls it as the playback moves, after an [`Intent::Voice`].
    pub fn set_voice(&mut self, voice: Option<(EventKey, VoiceProgress)>) {
        self.tiles.set_voice(voice);
    }

    /// Tells the timeline the playback speed chip of voice and audio tiles (`None` hides it).
    pub fn set_playback_speed(&mut self, speed: Option<f32>) {
        self.tiles.set_playback_speed(speed);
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

    /// Tells the timeline whether code link previews are on (the CodeLinkPreviews mod).
    pub fn set_code_previews(&mut self, on: bool) {
        self.tiles.set_code_previews(on);
    }

    /// Sets the live share bar of the open room, from the live shares the app runs (`None` when
    /// the user shares nothing here). The app calls it after each update.
    pub fn set_live_share(&mut self, banner: Option<live_share::Banner>) {
        self.live_share = banner;
    }

    /// Applies one diff of the open room's timeline stream. Diffs are ignored while no joined
    /// room is open.
    pub fn on_diff(&mut self, diff: ListDiff<TimelineItem>) -> Task<Message> {
        self.on_diffs(vec![diff])
    }

    /// Applies diffs of the open room's timeline stream that arrived together (a backfill page is
    /// many diffs). The tiles read the whole list, so they are synced once for the batch, not once
    /// per diff. Diffs are ignored while no joined room is open.
    pub fn on_diffs(&mut self, diffs: Vec<ListDiff<TimelineItem>>) -> Task<Message> {
        let Some(room) = self.timeline_room().cloned() else {
            return Task::none();
        };
        let mut tombstoned = false;
        let mut pins_changed = false;
        let mut levels_changed = false;
        let mut was_reset = false;
        let mut tasks = Vec::with_capacity(diffs.len() * 2);
        // The rows only grew at the end when every diff is an append: the tiles then read the new
        // rows only, which keeps the cost of a new message independent of the size of the room.
        let appended_from = diffs
            .iter()
            .all(|diff| matches!(diff, ListDiff::PushBack(_) | ListDiff::Append(_)))
            .then(|| self.list.items().len());
        for diff in diffs {
            let reset = matches!(diff, ListDiff::Reset(_));
            was_reset |= reset;
            tombstoned |= carries_tombstone(&diff);
            pins_changed |=
                carries_state(&diff, |change| matches!(change, StateChange::PinnedEvents));
            levels_changed |=
                carries_state(&diff, |change| matches!(change, StateChange::PowerLevels));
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
            tasks.push(self.list.apply_diff_task(diff).map(Message::Timeline));
            if reset {
                self.forget_unloaded_jump();
            }
            tasks.push(self.land_jump());
        }
        let tiles = match appended_from {
            Some(from) => self.tiles.sync_appended(self.list.items(), &room, from),
            None => self.tiles.sync(self.list.items(), &room),
        }
        .map(Message::Tile);
        if pins_changed {
            self.request_pinned(room.clone());
        }
        if levels_changed {
            self.request_permissions(room.clone());
        }
        if tombstoned {
            self.request_successor(room);
        }
        self.refresh_derived();
        self.refresh_list_kind();
        self.follow_resumed_row();
        // After the scroll of the diffs, which goes to the newest message on a Reset.
        let list = Task::batch(tasks).chain(self.settle_resume(was_reset));
        Task::batch([self.after_list_change(list), tiles])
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

    /// The newest remote event of the open timeline: its key and timestamp.
    fn newest_remote_event(&self) -> Option<(EventId, u64)> {
        self.list
            .items()
            .iter()
            .rev()
            .find_map(|item| match &item.kind {
                TimelineItemKind::Event(event) => match &event.key {
                    EventKey::Remote(id) => Some((id.clone(), event.timestamp_ms)),
                    EventKey::Local(_) => None,
                },
                TimelineItemKind::Virtual(_) => None,
            })
    }

    /// Records whether the list is the live timeline or an event-focused one, and keeps the
    /// live tip up to date from live lists only. A list whose focus request is in flight is
    /// attributed to that target: an event focus change resets it to that event; a return to
    /// live resets it to the live timeline.
    fn refresh_list_kind(&mut self) {
        let focused_list = match self.focus.in_flight.as_ref().map(|(_, target)| target) {
            Some(Target::Event(_)) => true,
            Some(Target::Present { .. }) => false,
            None => self.focused,
        };
        self.list_live = !focused_list;
        if self.list_live
            && let Some(tip) = self.newest_remote_event()
        {
            self.live_tip = Some(tip);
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
        let mut skip_own = false;
        match event {
            Event::Timeline(TimelineEvt::ReturnedToLive { room })
                if self.current() == Some(room) =>
            {
                self.focused = false;
                self.focused_at = None;
                self.list_live = true;
                if let Some(tip) = self.newest_remote_event() {
                    self.live_tip = Some(tip);
                }
            }
            Event::Timeline(TimelineEvt::FullyRead { request, .. })
                if self.unread_request == Some(*request)
                    && self
                        .room
                        .as_ref()
                        .is_some_and(|room| room.unread_count == 0) =>
            {
                // Already read to the bottom: the answer carries the old marker.
                self.unread_request = None;
                skip_own = true;
            }
            _ => {}
        }
        let tiles = self.tiles.on_event(event).map(Message::Tile);
        let own = if skip_own {
            Task::none()
        } else {
            self.on_own_event(event)
        };
        let picker = self.on_picker_emoji(event);
        Task::batch([tiles, own, picker])
    }

    /// Sets whether the homeserver offers group calls (a LiveKit focus). The app calls it
    /// from the announced capabilities, and with `true` after the logout.
    pub fn set_group_calls(&mut self, group_calls: bool) {
        self.group_calls = group_calls;
    }

    /// Sets the session the home page greets. The app calls it when its own user or display name
    /// changes, and with `None` after the logout.
    pub fn set_me(&mut self, me: Option<home::Me>) {
        self.me = me;
    }

    /// The greeting of the home page, for the tests.
    #[cfg(any(test, feature = "test-util"))]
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

#[cfg(test)]
mod tests;
