//! Room list panel (W6).
//!
//! Interface used by `app.rs` (keep these signatures): the app feeds the room list stream
//! (`ListKey::RoomList`) to [`State::on_diff`], core events to [`State::on_event`], calls
//! [`State::init`] when the shell is entered, subscribes to [`State::subscription`], and
//! sends what [`State::take_outbox`] returns after each update.
//!
//! The rows are a plain [`virtual_list`]. One row is selected at a time (kept by room ID, so
//! a diff that moves it keeps it selected); Alt+ArrowUp and Alt+ArrowDown move the selection.
//!
//! Above the rows, [`header`] holds the search button (it opens the quick switcher), the title (the
//! selected space's name), the notifications bell, the sort menu, the compose menu and the filter
//! chips. A right click on a row opens its [`context_menu`]; Leave asks for a confirmation first.

mod context_menu;
mod folders;
mod header;
mod row;
mod space_picker;

use std::time::{Duration, Instant};

use crate::theme::fonts::text;
use core_api::extras::{FeatureId, FolderId, PreloadAggressiveness};
use core_api::rooms::{
    Membership, NotifyMode, RoomListFilter, RoomListQuery, RoomSort, RoomSummary, RoomsCmd,
    SyncStatus, UnreadThreadRoom,
};
use core_api::{
    Area, Command, Event, ListDiff, RequestId, RoomId, RoomsEvt, SessionEvt, TimelineCmd,
};
use iced::alignment::{Horizontal, Vertical};
use iced::keyboard::{self, Key, Modifiers, key::Named};
use iced::widget::{Row, column, container, mouse_area};
use iced::{Element, Length, Point, Subscription, Task};

use crate::model::AppRequest;
use crate::model::extensions::{ExtCtx, ExtMessage, Extensions, RoomListTarget, RoomTarget};
use crate::screens::room_list;

/// An item of a menu of this screen.
pub(crate) type MenuItem = crate::widgets::menu::Item<room_list::Message>;
use crate::screens::extras::mods::room_folders;
use crate::screens::extras::{self, streamer};
use crate::t;
use crate::theme;
use crate::widgets::checkbox::checkbox;
use crate::widgets::menu::{self, ContextMenuState, Item, Menu};
use crate::widgets::modal;
use crate::widgets::spinner;
use crate::widgets::time;
use crate::widgets::virtual_list::{self, State as ListState};

pub use context_menu::Action as RoomAction;
/// The filter chip builder, for the chips the extensions add to the row (W10 Latest chip).
pub use header::chip;

/// How many rows before the end of the list the viewport may be when more rooms are asked.
const LOAD_MORE_MARGIN: usize = 20;

/// How long the pointer must rest on a room row before the room is preloaded (the
/// PreloadOnHover mod, Balanced). Leaving the row earlier cancels.
const PRELOAD_DWELL: Duration = Duration::from_millis(150);
/// The longer hover delay of the Light PreloadOnHover level.
const PRELOAD_DWELL_LIGHT: Duration = Duration::from_millis(400);

/// How often the dwell clock ticks while a row is hovered.
const PRELOAD_TICK: Duration = Duration::from_millis(50);

/// A row the pointer rests on, for the preload dwell: the room, and since when.
#[derive(Debug, Clone)]
struct Hover {
    room: RoomId,
    since: Instant,
}

/// The notification mode of the room whose context menu is open, asked when the menu opens.
#[derive(Debug)]
struct MenuNotify {
    /// The request for the mode of the open menu's room; the answer with another ID is stale.
    request: RequestId,
    /// The mode in effect, `None` until the core answers.
    mode: Option<NotifyMode>,
}

/// Screen state.
#[derive(Debug)]
pub struct State {
    /// The rooms, in the order the core sends them.
    list: ListState<RoomSummary>,
    /// The selected room, by ID; `None` when nothing is selected.
    selected: Option<RoomId>,
    /// The query the list starts with (see [`State::init`]), then the one the header changes.
    query: RoomListQuery,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
    /// The list length when more rooms were last asked for; `None` before the first request.
    load_more_len: Option<usize>,
    /// Whether the sort menu is open.
    sort_menu_open: bool,
    /// Whether the compose menu is open.
    compose_menu_open: bool,
    /// Whether the filter chips show all of them (the chevron of the chip row toggles it).
    filters_expanded: bool,
    /// Whether every folder is drawn (the chevron of the folder row toggles it).
    folders_expanded: bool,
    /// The room whose context menu is open (its row shows the menu).
    context_room: Option<RoomId>,
    /// The open state of the context menu, at the pointer position it opened at.
    context_menu: ContextMenuState,
    /// The notification mode of the open menu's room (its Notifications group checks it).
    menu_notify: Option<MenuNotify>,
    /// What the compose menu asked for, waiting for the app (see [`State::take_intents`]).
    intents: Vec<Intent>,
    /// The room waiting for the leave confirmation, with its name.
    leave: Option<(RoomId, String)>,
    /// Whether the open leave dialog also forgets the room once it is left.
    leave_forget: bool,
    /// Whether "mark as read" sends a private read receipt (see [`State::set_private_receipts`]).
    private_receipts: bool,
    /// Developer mode is on: the room menus list the developer tools entry.
    developer_mode: bool,
    /// The "Add to space" / "Move to space" dialog, while it is open.
    space_picker: Option<space_picker::SpacePicker>,
    /// The rooms with unread threads (the `UnreadThreads` list): their row shows a dot.
    unread_threads: Vec<UnreadThreadRoom>,
    /// The sync is running but the server has not answered yet: an empty list says "Syncing…".
    syncing: bool,
    /// Whether the PreloadOnHover mod is on (set by the app from the extras).
    preload_on_hover: bool,
    /// How eagerly the PreloadOnHover mod preloads (set by the app from the extras).
    preload_aggressiveness: PreloadAggressiveness,
    /// The room open in the room pane, set by the app: it is never preloaded.
    open_room: Option<RoomId>,
    /// The row the pointer rests on, while its preload dwell runs.
    hover: Option<Hover>,
    /// Whether the Room tabs mod is on (set by the app).
    tabs: bool,
    /// Ctrl (Cmd on macOS) is held, followed while `tabs`: a click then opens a new tab.
    new_tab_key: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            list: ListState::new(Vec::new()),
            selected: None,
            query: RoomListQuery::default(),
            outbox: Vec::new(),
            load_more_len: None,
            sort_menu_open: false,
            compose_menu_open: false,
            filters_expanded: false,
            folders_expanded: false,
            context_room: None,
            context_menu: ContextMenuState::default(),
            menu_notify: None,
            intents: Vec::new(),
            leave: None,
            leave_forget: false,
            // Private until the app says otherwise: the receipts are then never public by mistake.
            private_receipts: true,
            developer_mode: false,
            space_picker: None,
            unread_threads: Vec::new(),
            syncing: false,
            preload_on_hover: false,
            preload_aggressiveness: PreloadAggressiveness::Balanced,
            open_room: None,
            hover: None,
            tabs: false,
            new_tab_key: false,
        }
    }
}

/// Screen messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// A request to the app (the quick switcher button).
    App(AppRequest),
    /// A message of an extension entry (a filter chip, a context menu item), for the app.
    Ext(ExtMessage),
    /// A message for a mod whose entry this screen draws itself (the folder row), for the app.
    ToExtras(extras::Message),
    /// A message of the list (scroll, row measures).
    List(virtual_list::Message),
    /// A row was clicked: selects its room.
    Open(RoomId),
    /// A row was clicked with the middle button, or with Ctrl held: opens its room in a new tab.
    OpenInNewTab(RoomId),
    /// The modifier keys held changed.
    Modifiers(Modifiers),
    /// The pointer entered a room row: its preload dwell starts.
    HoverEnter(RoomId),
    /// The pointer left a room row: its preload dwell is cancelled.
    HoverExit(RoomId),
    /// A tick of the dwell clock while a row is hovered.
    DwellTick(Instant),
    /// Selects the row above the selected one (the first row when nothing is selected).
    SelectPrevious,
    /// Selects the row below the selected one (the first row when nothing is selected).
    SelectNext,
    /// A filter chip was clicked: selects its filter, or back to All when it was selected.
    Filter(RoomListFilter),
    /// The chevron of the chip row was clicked: all the chips are drawn (`true`) or the first
    /// ones only (`false`).
    FiltersExpanded(bool),
    /// A folder is shown, `None` for the whole list again.
    Folder(Option<FolderId>),
    /// The chevron of the folder row was clicked: as [`Message::FiltersExpanded`].
    FoldersExpanded(bool),
    /// The Latest chip of W10 room list sections was clicked: every room, newest first (filter
    /// All, sort Activity, no text).
    ShowLatest,
    /// A sort was chosen from the sort menu.
    Sort(RoomSort),
    /// The sort menu opens (`true`) or closes (`false`).
    SortMenu(bool),
    /// The compose menu opens (`true`) or closes (`false`).
    ComposeMenu(bool),
    /// An entry of the compose menu was chosen.
    Compose(Intent),
    /// The bell of the header was clicked: the notifications page opens.
    OpenNotifications,
    /// A row was right-clicked at a window position: its context menu opens there.
    OpenMenu(RoomId, Point),
    /// The context menu closes.
    CloseMenu,
    /// An entry of a room's context menu was chosen.
    MenuAction(RoomId, RoomAction),
    /// The leave confirmation was confirmed: the room is left.
    ConfirmLeave,
    /// The leave dialog's "forget this room too" box was ticked or unticked.
    ToggleLeaveForget(bool),
    /// The leave confirmation was cancelled (its buttons, the scrim).
    CancelLeave,
    /// Escape: closes the leave confirmation when one is open, else collapses the filter row.
    Escape,
    /// A space of the "Add to space" dialog was chosen, by its index in the offered spaces.
    PickSpace(usize),
    /// The dialog's action (Add or Move) was confirmed.
    ConfirmSpacePicker,
    /// The "Add to space" dialog was cancelled (its buttons, the scrim, or Escape).
    CancelSpacePicker,
}

/// What the room list asks the app to do: the compose menu's entries, whose dialogs are 6.10a,
/// and the room settings of a context menu entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Intent {
    /// "Start new chat" (start DM / invite dialog).
    StartChat,
    /// "New room" (create room dialog).
    NewRoom,
    /// "Explore public rooms" (room directory).
    ExploreRooms,
    /// The room's "Settings" entry: the app opens the room settings dialog.
    OpenSettings(RoomId),
    /// Open the room in a new tab.
    OpenInNewTab(RoomId),
    /// The room's "Copy room link" entry: the app copies the link of the room (F54).
    CopyLink(RoomId),
    /// The room's "Report room" entry: the app opens the report dialog of the room (F59b).
    ReportRoom(RoomId),
    /// The header's bell: the app opens the notifications page of the right panel.
    OpenNotifications,
    /// The room's "Developer tools" entry: the app opens the developer tools dialog of the room.
    OpenDevtools(RoomId),
    /// The leave dialog's "forget this room too" was confirmed: the app forgets the room once the
    /// leave sent with `request` is answered.
    ForgetAfterLeave { request: RequestId, room: RoomId },
}

impl State {
    /// Sets whether developer mode is on: the room menus list the developer tools entry then.
    pub fn set_developer_mode(&mut self, on: bool) {
        self.developer_mode = on;
    }

    /// Sets whether the PreloadOnHover mod is on. Turning it off cancels a running dwell.
    pub fn set_preload_on_hover(&mut self, on: bool) {
        self.preload_on_hover = on;
        if !on {
            self.hover = None;
        }
    }

    /// Sets whether the Room tabs mod is on.
    pub fn set_tabs(&mut self, on: bool) {
        self.tabs = on;
        self.new_tab_key &= on;
    }

    /// Selects nothing: the last tab was closed, no room is open.
    pub fn clear_selection(&mut self) {
        self.selected = None;
    }

    /// Sets how eagerly the PreloadOnHover mod preloads (its aggressiveness level).
    pub fn set_preload_aggressiveness(&mut self, level: PreloadAggressiveness) {
        self.preload_aggressiveness = level;
    }

    /// Sets the room open in the room pane: it is never preloaded, and a dwell resting on
    /// it ends.
    pub fn set_open_room(&mut self, room: Option<RoomId>) {
        self.open_room = room;
        if self
            .hover
            .as_ref()
            .is_some_and(|hover| Some(&hover.room) == self.open_room.as_ref())
        {
            self.hover = None;
        }
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            // The app takes these before the screen (see `app::lift`).
            Message::App(_) | Message::Ext(_) | Message::ToExtras(_) => Task::none(),
            Message::List(message) => {
                let task = self.list.update(message).map(Message::List);
                self.request_more_if_near_end();
                task
            }
            Message::Open(room) => {
                self.selected = Some(room);
                Task::none()
            }
            Message::OpenInNewTab(room) => {
                self.intents.push(Intent::OpenInNewTab(room));
                Task::none()
            }
            Message::Modifiers(modifiers) => {
                self.new_tab_key = modifiers.command();
                Task::none()
            }
            Message::HoverEnter(room) => {
                self.hover_enter(room);
                Task::none()
            }
            Message::HoverExit(room) => {
                if self.hover.as_ref().is_some_and(|hover| hover.room == room) {
                    self.hover = None;
                }
                Task::none()
            }
            Message::DwellTick(now) => {
                self.dwell_tick(now);
                Task::none()
            }
            Message::SelectPrevious => self.move_selection(false),
            Message::SelectNext => self.move_selection(true),
            Message::Filter(filter) => {
                // A second click on the selected chip goes back to All.
                self.query.filter = if self.query.filter == filter {
                    RoomListFilter::All
                } else {
                    filter
                };
                self.query_changed();
                Task::none()
            }
            Message::FiltersExpanded(expanded) => {
                self.filters_expanded = expanded;
                Task::none()
            }
            Message::Folder(folder) => {
                self.show_folder(folder);
                Task::none()
            }
            Message::FoldersExpanded(expanded) => {
                self.folders_expanded = expanded;
                Task::none()
            }
            Message::ShowLatest => {
                // The default query is All, Activity, no text: every room, newest first.
                let changed = self.query != RoomListQuery::default();
                self.query = RoomListQuery::default();
                self.sort_menu_open = false;
                if changed {
                    self.query_changed();
                }
                Task::none()
            }
            Message::Sort(sort) => {
                if self.query.sort != sort {
                    self.query.sort = sort;
                    self.query_changed();
                }
                Task::none()
            }
            Message::SortMenu(open) => {
                self.sort_menu_open = open;
                Task::none()
            }
            Message::ComposeMenu(open) => {
                self.compose_menu_open = open;
                Task::none()
            }
            Message::Compose(intent) => {
                self.intents.push(intent);
                Task::none()
            }
            Message::OpenNotifications => {
                self.intents.push(Intent::OpenNotifications);
                Task::none()
            }
            Message::OpenMenu(room, at) => {
                self.open_context_menu(room, at);
                Task::none()
            }
            Message::CloseMenu => {
                self.close_context_menu();
                Task::none()
            }
            Message::MenuAction(room, action) => {
                // Choosing an entry closes the menu (the leave dialog opens over the list).
                self.close_context_menu();
                self.room_action(room, action);
                Task::none()
            }
            Message::ConfirmLeave => {
                if let Some((room, _name)) = self.leave.take() {
                    let request = RequestId::next();
                    self.outbox.push(Command::Rooms(RoomsCmd::Leave {
                        request,
                        room: room.clone(),
                    }));
                    if std::mem::take(&mut self.leave_forget) {
                        self.intents
                            .push(Intent::ForgetAfterLeave { request, room });
                    }
                }
                Task::none()
            }
            Message::ToggleLeaveForget(on) => {
                self.leave_forget = on;
                Task::none()
            }
            Message::CancelLeave => {
                self.leave = None;
                Task::none()
            }
            Message::Escape => {
                if self.leave.is_some() {
                    self.leave = None;
                } else {
                    self.filters_expanded = false;
                }
                Task::none()
            }
            Message::PickSpace(index) => {
                if let Some(picker) = self.space_picker.as_mut() {
                    picker.pick(index);
                }
                Task::none()
            }
            Message::ConfirmSpacePicker => {
                let request = RequestId::next();
                if let Some(command) = self
                    .space_picker
                    .as_mut()
                    .and_then(|picker| picker.confirm(request))
                {
                    self.outbox.push(command);
                }
                Task::none()
            }
            Message::CancelSpacePicker => {
                self.space_picker = None;
                Task::none()
            }
        }
    }

    /// Clears every per-account field of the screen: the list (loaded again from the new
    /// account), the query, the selection, the unread-thread marks and the open menus or
    /// dialogs. The app calls it when the shown account changes.
    pub fn reset_for_account(&mut self) {
        *self = Self::default();
    }

    /// Whether the first sync of the account is still awaited: rooms may be missing from the list.
    pub fn is_syncing(&self) -> bool {
        self.syncing
    }

    /// Queues the commands that start the list (its first query) and clears the selection and
    /// the load-more mark. The app calls it when the shell is entered, again for each session.
    pub fn init(&mut self) {
        self.query_changed();
    }

    /// Shows a folder, or the whole list again with `None`. The filter and the sort stay.
    fn show_folder(&mut self, folder: Option<FolderId>) {
        if self.query.folder != folder {
            self.query.folder = folder;
            self.query_changed();
        }
    }

    /// Leaves the folder shown, if any: the user chose Home or a space, and a folder takes the
    /// place of both.
    pub fn leave_folder(&mut self) {
        self.show_folder(None);
    }

    /// Shows the next (`forward`) or the previous folder of the row, then the whole list again.
    pub fn step_folder(&mut self, folders: &room_folders::State, forward: bool) {
        self.show_folder(folders::neighbour(
            folders.folders(),
            self.query.folder,
            forward,
        ));
    }

    /// Leaves the folder shown when it is gone: deleted, or the feature is off.
    pub fn sync_folders(&mut self, folders: &room_folders::State) {
        if self
            .query
            .folder
            .is_some_and(|id| folders.folder(id).is_none())
        {
            self.show_folder(None);
        }
    }

    /// Clears the selection, the load-more mark and the context menu, and queues the query.
    /// Shared by [`init`] and the header's changes of filter and sort.
    ///
    /// [`init`]: State::init
    fn query_changed(&mut self) {
        self.selected = None;
        self.hover = None;
        self.load_more_len = None;
        self.close_context_menu();
        self.outbox.push(Command::Rooms(RoomsCmd::SetRoomListQuery(
            self.query.clone(),
        )));
    }

    /// Closes the context menu, if one is open.
    fn close_context_menu(&mut self) {
        self.context_menu.close();
        self.context_room = None;
        self.menu_notify = None;
    }

    /// Opens the context menu of `room` at `at`. A room with no entries (an invite) gets none.
    fn open_context_menu(&mut self, room: RoomId, at: Point) {
        let has_menu = self
            .list
            .items()
            .iter()
            .find(|candidate| candidate.id == room)
            .is_some_and(context_menu::offers_menu);
        if has_menu {
            // The menu's Notifications group checks the room's mode, which the core answers.
            let request = RequestId::next();
            self.outbox
                .push(Command::Rooms(RoomsCmd::GetRoomNotificationMode {
                    request,
                    room: room.clone(),
                }));
            self.menu_notify = Some(MenuNotify {
                request,
                mode: None,
            });
            self.context_room = Some(room);
            self.context_menu.open(at);
        }
    }

    /// Opens the "Add to space" / "Move to space" dialog of `room` and asks the core for the spaces
    /// it can go to.
    fn open_space_picker(&mut self, room: RoomId, mode: space_picker::Mode) {
        let request = RequestId::next();
        self.outbox.push(Command::Rooms(RoomsCmd::SpaceTargets {
            request,
            room: room.clone(),
        }));
        self.space_picker = Some(space_picker::SpacePicker::new(room, mode, request));
    }

    /// Does the context-menu entry `action` on `room`. Leave asks for a confirmation first.
    fn room_action(&mut self, room: RoomId, action: RoomAction) {
        match action {
            RoomAction::OpenInNewTab => self.intents.push(Intent::OpenInNewTab(room)),
            RoomAction::SetUnread(unread) => {
                self.outbox.push(Command::Rooms(RoomsCmd::SetUnread {
                    request: RequestId::next(),
                    room,
                    unread,
                    private: self.private_receipts,
                }))
            }
            RoomAction::SetFavourite(value) => {
                self.outbox.push(Command::Rooms(RoomsCmd::SetFavourite {
                    request: RequestId::next(),
                    room,
                    value,
                }))
            }
            RoomAction::SetLowPriority(value) => {
                self.outbox.push(Command::Rooms(RoomsCmd::SetLowPriority {
                    request: RequestId::next(),
                    room,
                    value,
                }))
            }
            RoomAction::SetNotifications(mode) => {
                self.outbox
                    .push(Command::Rooms(RoomsCmd::SetRoomNotificationMode {
                        request: RequestId::next(),
                        room,
                        mode,
                    }))
            }
            RoomAction::AddToSpace => self.open_space_picker(room, space_picker::Mode::Add),
            RoomAction::MoveToSpace => self.open_space_picker(room, space_picker::Mode::Move),
            RoomAction::CopyLink => self.intents.push(Intent::CopyLink(room)),
            RoomAction::Settings => self.intents.push(Intent::OpenSettings(room)),
            RoomAction::Report => self.intents.push(Intent::ReportRoom(room)),
            RoomAction::DevTools => self.intents.push(Intent::OpenDevtools(room)),
            RoomAction::Leave => {
                let name = self
                    .list
                    .items()
                    .iter()
                    .find(|candidate| candidate.id == room)
                    .map(|candidate| candidate.name.clone())
                    .unwrap_or_default();
                self.leave = Some((room, name));
                self.leave_forget = false;
            }
        }
    }

    /// How long the pointer must rest before a hovered room is preloaded at the current level.
    fn preload_dwell(&self) -> Duration {
        match self.preload_aggressiveness {
            PreloadAggressiveness::Light => PRELOAD_DWELL_LIGHT,
            PreloadAggressiveness::Balanced => PRELOAD_DWELL,
            PreloadAggressiveness::Aggressive => Duration::ZERO,
        }
    }

    /// Queues the preload of `room` at the current aggressiveness level.
    fn queue_preload(&mut self, room: RoomId) {
        self.outbox.push(Command::Timeline(TimelineCmd::Preload {
            room,
            aggressiveness: self.preload_aggressiveness,
        }));
    }

    /// Starts the preload dwell of `room` when it may be preloaded: the mod is on, the room
    /// is not the open (or selected, about to be open) one, and it is a joined room still in
    /// the list. Otherwise no dwell runs. The Aggressive level preloads at once, without a dwell.
    fn hover_enter(&mut self, room: RoomId) {
        if !self.hover_preloadable(&room) {
            self.hover = None;
            return;
        }
        if self.preload_dwell().is_zero() {
            self.hover = None;
            self.queue_preload(room);
        } else {
            self.hover = Some(Hover {
                room,
                since: Instant::now(),
            });
        }
    }

    /// Whether `room` may be preloaded (the mod is on, it is not the open room, and it is a
    /// joined room still in the list), whether selected or not.
    fn preloadable(&self, room: &RoomId) -> bool {
        self.preload_on_hover
            && self.open_room.as_ref() != Some(room)
            && self.list.items().iter().any(|candidate| {
                &candidate.id == room && candidate.membership == Membership::Joined
            })
    }

    /// Whether hovering `room` may start a preload: as [`State::preloadable`], and not the
    /// selected room (about to be opened by a click).
    fn hover_preloadable(&self, room: &RoomId) -> bool {
        self.preloadable(room) && self.selected.as_ref() != Some(room)
    }

    /// Advances the preload dwell to `now`: once the dwell has passed on the same row, the
    /// preload is asked for once. Eligibility is checked again, so a room opened (or the
    /// mod turned off) meanwhile is not preloaded.
    fn dwell_tick(&mut self, now: Instant) {
        let Some(hover) = &self.hover else {
            return;
        };
        if now.saturating_duration_since(hover.since) < self.preload_dwell() {
            return;
        }
        let room = hover.room.clone();
        self.hover = None;
        if self.hover_preloadable(&room) {
            self.queue_preload(room);
        }
    }

    /// Keyboard shortcuts of the list, and the dwell clock while a row is hovered. The app
    /// subscribes to it while the shell is shown.
    pub fn subscription(&self) -> Subscription<Message> {
        let mut subs = vec![iced::event::listen_with(shortcut)];
        if self.hover.is_some() {
            subs.push(iced::time::every(PRELOAD_TICK).map(Message::DwellTick));
        }
        if self.tabs {
            subs.push(iced::event::listen_with(modifiers_changed));
        }
        Subscription::batch(subs)
    }

    /// Applies one diff of the room list stream. A reset or a clear starts the list again, so
    /// the next load-more request is allowed and an open context menu closes (its room may be
    /// gone).
    pub fn on_diff(&mut self, diff: ListDiff<RoomSummary>) -> Task<Message> {
        if matches!(diff, ListDiff::Reset(_) | ListDiff::Clear) {
            self.load_more_len = None;
            self.hover = None;
            self.close_context_menu();
        }
        self.list.apply_diff_task(diff).map(Message::List)
    }

    /// Applies a diff of the `UnreadThreads` list. A diff that does not apply empties the list.
    pub fn on_unread_threads(&mut self, diff: ListDiff<UnreadThreadRoom>) {
        if let Err(error) = diff.apply(&mut self.unread_threads) {
            tracing::warn!(%error, "unread threads diff did not apply");
            self.unread_threads.clear();
        }
    }

    /// Whether `room` has unread threads, see [`State::on_unread_threads`].
    pub fn has_unread_threads(&self, room: &RoomId) -> bool {
        has_thread(&self.unread_threads, room)
    }

    /// Whether any listed room is unread, unread threads included (see [`any_unread`]): the
    /// notifications page reads it, so that it never says all is caught up while a room is
    /// unread.
    pub fn any_unread(&self) -> bool {
        any_unread(self.list.items(), &self.unread_threads)
    }

    /// Applies a core event: the answers the "Add to space" dialog waits for. The room list
    /// changes otherwise only through its stream.
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Rooms(RoomsEvt::SyncState(status)) => match status {
                SyncStatus::Connecting => self.syncing = true,
                // Offline, stalled or failed: the wait goes on, the shell's bar says why.
                SyncStatus::Offline | SyncStatus::Stalled | SyncStatus::Error { .. } => {}
                SyncStatus::Running | SyncStatus::Idle => self.syncing = false,
            },
            Event::Rooms(RoomsEvt::RoomListLoaded)
            | Event::Session(SessionEvt::LoggedOut { .. }) => {
                self.syncing = false;
            }
            Event::Rooms(RoomsEvt::RoomNotificationMode { request, mode }) => {
                if let Some(menu) = self
                    .menu_notify
                    .as_mut()
                    .filter(|menu| menu.request == *request)
                {
                    menu.mode = Some(*mode);
                }
            }
            _ => {}
        }
        let Some(pending) = self
            .space_picker
            .as_ref()
            .and_then(|picker| picker.pending())
        else {
            return;
        };
        match event {
            Event::Rooms(RoomsEvt::SpaceTargets {
                request,
                current,
                spaces,
                ..
            }) if *request == pending => {
                if let Some(picker) = self.space_picker.as_mut() {
                    picker.set_targets(current.clone(), spaces.clone());
                }
            }
            Event::Rooms(RoomsEvt::ActionDone { request }) if *request == pending => {
                self.space_picker = None;
            }
            Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind,
            } if *request == pending => {
                if let Some(picker) = self.space_picker.as_mut() {
                    picker.fail(kind.clone());
                }
            }
            _ => {}
        }
    }

    /// Takes the commands to send to the core. The app calls this after each update.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes what the room list asks the app to do (compose menu). The app calls this after
    /// each update.
    pub fn take_intents(&mut self) -> Vec<Intent> {
        std::mem::take(&mut self.intents)
    }

    /// Sets whether "mark as read" sends a private read receipt (true) or a public one (false).
    /// The app calls it with the ghost-adjusted receipt setting, so the flag follows ghost mode.
    pub fn set_private_receipts(&mut self, on: bool) {
        self.private_receipts = on;
    }

    /// Whether "mark as read" sends a private read receipt.
    #[cfg(any(test, feature = "test-util"))]
    pub fn private_receipts(&self) -> bool {
        self.private_receipts
    }

    /// The query the list shows.
    #[cfg(any(test, feature = "test-util"))]
    pub fn query(&self) -> &RoomListQuery {
        &self.query
    }

    /// The selected room, `None` when nothing is selected. The app opens it in the room view.
    pub fn selected(&self) -> Option<&RoomId> {
        self.selected.as_ref()
    }

    /// The next (`forward`) or previous room with unread messages, in list order, wrapping
    /// around the list. From the selected row it skips that row; with nothing selected the
    /// search starts at the top (forward) or the bottom (backward), inclusive. `None` when no
    /// other room is unread.
    pub fn unread_neighbour(&self, forward: bool) -> Option<RoomId> {
        let rooms = self.list.items();
        let len = rooms.len();
        let selected = self.selected_index();
        // Rows visited, in order: every row but the selected one, which comes last when wrapping.
        let steps = if selected.is_some() {
            len.saturating_sub(1)
        } else {
            len
        };
        let order = move |step: usize| match (selected, forward) {
            (None, true) => step,
            (None, false) => len - 1 - step,
            (Some(index), true) => (index + step + 1) % len,
            (Some(index), false) => (index + len - (step + 1)) % len,
        };
        (0..steps)
            .map(order)
            .filter_map(|index| rooms.get(index))
            .find(|room| is_unread(room, &self.unread_threads))
            .map(|room| room.id.clone())
    }

    /// The rooms loaded so far, in list order (the quick switcher searches them).
    pub fn rooms(&self) -> &[RoomSummary] {
        self.list.items()
    }

    /// Renders the screen. Its messages are wrapped as [`room_list::Message::RoomList`]. The context
    /// menu of the open row lists its own entries, then the entries of the room menu
    /// extensions (`ext.room_menu`) after a separator. `title` is the header's title: the name
    /// of the selected space, "Home" when none is selected.
    pub fn view<'a>(
        &'a self,
        ext: &'a Extensions,
        ctx: &ExtCtx<'a>,
        title: String,
    ) -> Element<'a, room_list::Message> {
        let now = time::now_ms();
        let selected = self.selected.as_ref();
        let context_room = self.context_room.as_ref();
        let context_state = self.context_menu;
        // The entries of the open menu are built once here; the rows only clone them.
        let developer_mode = self.developer_mode;
        let notify = self.menu_notify.as_ref().and_then(|menu| menu.mode);
        let open_entries = context_room
            .and_then(|id| self.list.items().iter().find(|room| &room.id == id))
            .map(|room| {
                menu_entries(
                    room,
                    has_thread(&self.unread_threads, &room.id),
                    developer_mode,
                    notify,
                    ext,
                    ctx,
                )
            })
            .unwrap_or_default();
        let threads = &self.unread_threads;
        let (tabs, new_tab_key) = (self.tabs, self.new_tab_key);
        let rows = virtual_list::virtual_list(
            &self.list,
            move |room| {
                let on_press = if new_tab_key {
                    Message::OpenInNewTab(room.id.clone())
                } else {
                    Message::Open(room.id.clone())
                };
                let threads_unread = has_thread(threads, &room.id);
                let row = row::view(
                    room,
                    selected == Some(&room.id),
                    now,
                    threads_unread,
                    on_press,
                    Some(Message::HoverEnter(room.id.clone())),
                    Some(Message::HoverExit(room.id.clone())),
                );
                let row = if tabs {
                    mouse_area(row)
                        .on_middle_press(Message::OpenInNewTab(room.id.clone()))
                        .into()
                } else {
                    row
                };
                if !context_menu::offers_menu(room) {
                    return row;
                }
                // Only the open row shows its entries. The other rows keep the right click with
                // an empty menu that stays closed.
                let is_open = context_room == Some(&room.id);
                let (items, state): (Vec<MenuItem>, ContextMenuState) = if is_open {
                    (open_entries.clone(), context_state)
                } else {
                    (Vec::new(), ContextMenuState::default())
                };
                let id = room.id.clone();
                menu::context_menu(
                    row,
                    Menu::new(items),
                    &state,
                    move |at| Message::OpenMenu(id.clone(), at),
                    Message::CloseMenu,
                )
            },
            Message::List,
        );
        let hidden = ctx
            .get::<extras::State>()
            .map(extras::State::hidden_room_filters)
            .unwrap_or_default();
        let target = RoomListTarget {
            query: self.query.clone(),
        };
        let extra_chips = ext
            .room_list_sections
            .views(ctx, &target)
            .into_iter()
            .map(|chip| chip.map(room_list::Message::Ext))
            .collect();
        let mods = ctx.get::<extras::State>().map(extras::State::mods);
        let folders = mods.map(|mods| &mods.room_folders);
        let folders = folders.filter(|folders| folders.ready());
        let open = folders.and_then(|folders| folders.folder(self.query.folder?));
        let title = open.map_or(title, |folder| folder.name.0.clone());
        let nothing = self.list.items().is_empty();
        let empty_folder = folders
            .zip(open)
            .filter(|_| nothing)
            .and_then(|(folders, open)| folders::empty(folders, open, &self.query));
        let mut added = folders
            .map(|folders| header::Added {
                folders: Some(folders::view(
                    folders,
                    self.query.folder,
                    self.folders_expanded,
                )),
                edit: folders::edit_entry(open.map(|open| open.id)),
                new: folders::new_entry(folders),
                chips: Vec::new(),
            })
            .unwrap_or_default();
        added.chips = extra_chips;
        let base: Element<'a, room_list::Message> = column![
            header::view(
                &self.query,
                self.sort_menu_open,
                self.compose_menu_open,
                &hidden,
                self.filters_expanded,
                added,
                title,
            ),
            container(if self.syncing && nothing {
                syncing_placeholder()
            } else if let Some(empty) = empty_folder {
                empty
            } else {
                rows
            })
            .height(Length::Fill)
        ]
        .height(Length::Fill)
        .into();
        if let Some(picker) = &self.space_picker {
            return modal::modal(
                base,
                space_picker::dialog(picker),
                Some(Message::CancelSpacePicker),
            );
        }
        match &self.leave {
            None => base,
            Some((_, name)) => modal::modal(
                base,
                leave_dialog(name, self.leave_forget),
                Some(Message::CancelLeave),
            ),
        }
    }

    /// Index of the selected row, `None` when nothing is selected or the selected room left
    /// the list.
    fn selected_index(&self) -> Option<usize> {
        let selected = self.selected.as_ref()?;
        self.list
            .items()
            .iter()
            .position(|room| &room.id == selected)
    }

    /// Moves the selection one row down (`forward`) or up, clamped to the list, and scrolls
    /// the new row into view. Nothing selected goes to the first row. An empty list is left
    /// alone.
    fn move_selection(&mut self, forward: bool) -> Task<Message> {
        let len = self.list.items().len();
        if len == 0 {
            return Task::none();
        }
        let next = match (self.selected_index(), forward) {
            (None, _) => 0,
            (Some(index), true) => (index + 1).min(len - 1),
            (Some(index), false) => index.saturating_sub(1),
        };
        let next_room = self.list.items().get(next).map(|room| room.id.clone());
        let moved = next_room != self.selected;
        self.selected = next_room;
        // Aggressive also preloads the room a keyboard selection move lands on.
        if moved
            && self.preload_aggressiveness == PreloadAggressiveness::Aggressive
            && let Some(room) = self.selected.clone()
            && self.preloadable(&room)
        {
            self.queue_preload(room);
        }
        self.list.scroll_to(next).map(Message::List)
    }

    /// Asks the core for more rooms when the viewport is near the end of the list. One request
    /// per list length: the next one waits until the list has grown.
    fn request_more_if_near_end(&mut self) {
        let len = self.list.items().len();
        let visible_end = self.list.visible_range().end;
        if wants_more(visible_end, len, self.load_more_len) {
            self.outbox.push(Command::Rooms(RoomsCmd::LoadMoreRooms));
            self.load_more_len = Some(len);
        }
    }
}

/// The entries of the context menu of `room`, an offered room: its own, then the entries of
/// the room menu extensions after a separator (none when there are no extension entries).
fn menu_entries(
    room: &RoomSummary,
    threads_unread: bool,
    developer_mode: bool,
    notify: Option<NotifyMode>,
    ext: &Extensions,
    ctx: &ExtCtx<'_>,
) -> Vec<MenuItem> {
    let mut entries =
        context_menu::items_with_threads(room, threads_unread, developer_mode, notify)
            .map(context_menu::to_app)
            .unwrap_or_default();
    // Above the space entries: a room menu is long, and its end is out of sight in a small window.
    let at = entries.iter().position(|item| {
        matches!(
            item,
            Item::Action {
                on_select: Some(Message::MenuAction(_, RoomAction::AddToSpace)),
                ..
            }
        )
    });
    let extras = ctx.get::<extras::State>();
    let mods = extras.map(extras::State::mods);
    if let Some(at) = at
        && mods.is_some_and(|mods| mods.room_folders.ready())
    {
        entries.insert(at, folders::room_entry(room.id.clone()));
    }
    if extras.is_some_and(|extras| extras.is_enabled(FeatureId::RoomTabs)) {
        let open = Item::Action {
            label: t!("mod-room-tabs-open"),
            icon: None,
            on_select: Some(Message::MenuAction(
                room.id.clone(),
                RoomAction::OpenInNewTab,
            )),
            destructive: false,
        };
        entries.insert(0, open);
    }
    let extra = ext.room_menu.menu_items(
        ctx,
        &RoomTarget {
            room: room.id.clone(),
        },
    );
    let extra: Vec<MenuItem> = extra
        .into_iter()
        .map(|item| item.map(room_list::Message::Ext))
        .collect();
    if !extra.is_empty() {
        entries.push(Item::Separator);
        entries.extend(extra);
    }
    entries
}

/// The leave confirmation for the room called `name`: the question, and a box to forget the room
/// as well once it is left. Its buttons: Cancel, then Leave.
fn leave_dialog<'a>(name: &str, forget: bool) -> modal::Dialog<'a, room_list::Message> {
    let body = column![
        text(t!(
            "w6-room-list-leave-body",
            room = streamer::name(name).into_owned()
        )),
        checkbox(
            t!("w6-room-list-leave-forget"),
            forget,
            Some(|on: bool| Message::ToggleLeaveForget(on)),
        ),
    ]
    .spacing(theme::active().space.x2);
    modal::Dialog::new(t!("w6-room-list-leave-title"), body)
        .secondary(t!("w6-room-list-cancel"), Some(Message::CancelLeave))
        .primary(t!("w6-room-list-leave"), Some(Message::ConfirmLeave))
        .destructive_primary(true)
}

/// Whether `threads` lists `room` among the rooms with unread threads.
fn has_thread(threads: &[UnreadThreadRoom], room: &RoomId) -> bool {
    threads.iter().any(|thread| thread.room == *room)
}

/// What an empty list shows while the first sync response is awaited: a spinner and "Syncing…".
fn syncing_placeholder<'a>() -> Element<'a, room_list::Message> {
    let tokens = theme::active();
    container(
        Row::with_children([
            spinner::spinner_static(SYNCING_SPINNER),
            text(t!("rel-res-syncing"))
                .size(tokens.font.size_body_md)
                .color(tokens.colors.text_secondary)
                .into(),
        ])
        .spacing(tokens.space.x2)
        .align_y(Vertical::Center),
    )
    .width(Length::Fill)
    .padding(tokens.space.x4)
    .align_x(Horizontal::Center)
    .into()
}

/// Size of the spinner of the syncing placeholder, in logical pixels.
const SYNCING_SPINNER: f32 = 16.0;

/// Whether to ask for more rooms: the list is not empty, its visible rows end within
/// [`LOAD_MORE_MARGIN`] of its end, and no request was made for this length (`last`).
fn wants_more(visible_end: usize, len: usize, last: Option<usize>) -> bool {
    len > 0 && visible_end + LOAD_MORE_MARGIN >= len && last != Some(len)
}

/// The subscription's handler: the keys of [`shortcut_message`], unless a widget already took
/// the key press.
fn shortcut(
    event: iced::Event,
    status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    if !matches!(status, iced::event::Status::Ignored) {
        return None;
    }
    match event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => {
            shortcut_message(&key, modifiers)
        }
        _ => None,
    }
}

/// The modifier keys held, while the Room tabs mod is on. A widget that takes the key does not
/// matter: a click on a row is what counts.
fn modifiers_changed(
    event: iced::Event,
    _status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
            Some(Message::Modifiers(modifiers))
        }
        // The release of a key goes to the window that has the focus then.
        iced::Event::Window(iced::window::Event::Unfocused) => {
            Some(Message::Modifiers(Modifiers::empty()))
        }
        _ => None,
    }
}

/// Whether `room` has unread messages, highlights included, is marked unread, or is among
/// `threads` (the rooms with unread threads).
fn is_unread(room: &RoomSummary, threads: &[UnreadThreadRoom]) -> bool {
    room.unread_count > 0
        || room.highlight_count > 0
        || room.marked_unread
        || has_thread(threads, &room.id)
}

/// Whether any of `rooms` has an unread badge, a mention, a mark, or unread threads in
/// `threads`: the notifications page reads it, so that it never says all is caught up while a
/// room is unread.
pub fn any_unread(rooms: &[RoomSummary], threads: &[UnreadThreadRoom]) -> bool {
    rooms.iter().any(|room| is_unread(room, threads))
}

/// The message of a key press: Escape closes the leave dialog or collapses the filter row (see
/// [`Message::Escape`]), Alt with ArrowUp or ArrowDown selects a row, anything else means nothing.
fn shortcut_message(key: &Key, modifiers: Modifiers) -> Option<Message> {
    if matches!(key, Key::Named(Named::Escape)) {
        return Some(Message::Escape);
    }
    // Alt+Shift+Arrow is the unread shortcut (app), not a list selection.
    if !modifiers.alt() || modifiers.shift() {
        return None;
    }
    match key {
        Key::Named(Named::ArrowUp) => Some(Message::SelectPrevious),
        Key::Named(Named::ArrowDown) => Some(Message::SelectNext),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
