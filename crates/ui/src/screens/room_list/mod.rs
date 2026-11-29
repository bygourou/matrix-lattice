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
mod header;
mod row;
mod space_picker;

use crate::theme::fonts::text;
use iced::alignment::{Horizontal, Vertical};
use iced::keyboard::{self, Key, Modifiers, key::Named};
use iced::widget::{Row, column, container};
use iced::{Element, Length, Point, Subscription, Task};
use lattice_core::api::rooms::{
    RoomListFilter, RoomListQuery, RoomSort, RoomSummary, RoomsCmd, SyncStatus, UnreadThreadRoom,
};
use lattice_core::api::{Area, Command, Event, ListDiff, RequestId, RoomId, RoomsEvt, SessionEvt};

use crate::app;
use crate::extensions::{ExtCtx, Extensions, MenuItem, RoomListTarget, RoomTarget};
use crate::screens::extras::streamer;
use crate::t;
use crate::theme;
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
    /// The room whose context menu is open (its row shows the menu).
    context_room: Option<RoomId>,
    /// The open state of the context menu, at the pointer position it opened at.
    context_menu: ContextMenuState,
    /// What the compose menu asked for, waiting for the app (see [`State::take_intents`]).
    intents: Vec<Intent>,
    /// The room waiting for the leave confirmation, with its name.
    leave: Option<(RoomId, String)>,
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
            context_room: None,
            context_menu: ContextMenuState::default(),
            intents: Vec::new(),
            leave: None,
            // Private until the app says otherwise: the receipts are then never public by mistake.
            private_receipts: true,
            developer_mode: false,
            space_picker: None,
            unread_threads: Vec::new(),
            syncing: false,
        }
    }
}

/// Screen messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// A message of the list (scroll, row measures).
    List(virtual_list::Message),
    /// A row was clicked: selects its room.
    Open(RoomId),
    /// Selects the row above the selected one (the first row when nothing is selected).
    SelectPrevious,
    /// Selects the row below the selected one (the first row when nothing is selected).
    SelectNext,
    /// A filter chip was clicked: selects its filter, or back to All when it was selected.
    Filter(RoomListFilter),
    /// The chevron of the chip row was clicked: all the chips are drawn (`true`) or the first
    /// ones only (`false`).
    FiltersExpanded(bool),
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
    /// The room's "Copy room link" entry: the app copies the link of the room (F54).
    CopyLink(RoomId),
    /// The room's "Report room" entry: the app opens the report dialog of the room (F59b).
    ReportRoom(RoomId),
    /// The header's bell: the app opens the notifications page of the right panel.
    OpenNotifications,
    /// The room's "Developer tools" entry: the app opens the developer tools dialog of the room.
    OpenDevtools(RoomId),
}

impl State {
    /// Sets whether developer mode is on: the room menus list the developer tools entry then.
    pub fn set_developer_mode(&mut self, on: bool) {
        self.developer_mode = on;
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::List(message) => {
                let task = self.list.update(message).map(Message::List);
                self.request_more_if_near_end();
                task
            }
            Message::Open(room) => {
                self.selected = Some(room);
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
                    self.outbox.push(Command::Rooms(RoomsCmd::Leave {
                        request: RequestId::next(),
                        room,
                    }));
                }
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

    /// Queues the commands that start the list (its first query) and clears the selection and
    /// the load-more mark. The app calls it when the shell is entered, again for each session.
    pub fn init(&mut self) {
        self.query_changed();
    }

    /// Clears the selection, the load-more mark and the context menu, and queues the query.
    /// Shared by [`init`] and the header's changes of filter and sort.
    ///
    /// [`init`]: State::init
    fn query_changed(&mut self) {
        self.selected = None;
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
            }
        }
    }

    /// Keyboard shortcuts of the list. The app subscribes to it while the shell is shown.
    pub fn subscription(&self) -> Subscription<Message> {
        iced::event::listen_with(shortcut)
    }

    /// Applies one diff of the room list stream. A reset or a clear starts the list again, so
    /// the next load-more request is allowed and an open context menu closes (its room may be
    /// gone).
    pub fn on_diff(&mut self, diff: ListDiff<RoomSummary>) -> Task<Message> {
        if matches!(diff, ListDiff::Reset(_) | ListDiff::Clear) {
            self.load_more_len = None;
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
    #[cfg(test)]
    pub fn private_receipts(&self) -> bool {
        self.private_receipts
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
            .find(|room| is_unread(room))
            .map(|room| room.id.clone())
    }

    /// The rooms loaded so far, in list order (the quick switcher searches them).
    pub fn rooms(&self) -> &[RoomSummary] {
        self.list.items()
    }

    /// Renders the screen. Its messages are wrapped as [`app::Message::RoomList`]. The context
    /// menu of the open row lists its own entries, then the entries of the room menu
    /// extensions (`ext.room_menu`) after a separator. `title` is the header's title: the name
    /// of the selected space, "Home" when none is selected.
    pub fn view<'a>(
        &'a self,
        ext: &'a Extensions,
        ctx: &ExtCtx<'a>,
        title: String,
    ) -> Element<'a, app::Message> {
        let now = time::now_ms();
        let selected = self.selected.as_ref();
        let context_room = self.context_room.as_ref();
        let context_state = self.context_menu;
        // The entries of the open menu are built once here; the rows only clone them.
        let developer_mode = self.developer_mode;
        let open_entries = context_room
            .and_then(|id| self.list.items().iter().find(|room| &room.id == id))
            .map(|room| menu_entries(room, developer_mode, ext, ctx))
            .unwrap_or_default();
        let threads = &self.unread_threads;
        let rows = virtual_list::virtual_list(
            &self.list,
            move |room| {
                let on_press = Message::Open(room.id.clone());
                let threads_unread = has_thread(threads, &room.id);
                let row = row::view(
                    room,
                    selected == Some(&room.id),
                    now,
                    threads_unread,
                    on_press,
                )
                .map(app::Message::RoomList);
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
                    move |at| app::Message::RoomList(Message::OpenMenu(id.clone(), at)),
                    app::Message::RoomList(Message::CloseMenu),
                )
            },
            |message| app::Message::RoomList(Message::List(message)),
        );
        let hidden = ctx.extras.hidden_room_filters();
        let target = RoomListTarget {
            query: self.query.clone(),
        };
        let extra_chips = ext.room_list_sections.views(ctx, &target);
        let base: Element<'a, app::Message> = column![
            header::view(
                &self.query,
                self.sort_menu_open,
                self.compose_menu_open,
                &hidden,
                self.filters_expanded,
                extra_chips,
                title,
            ),
            container(if self.syncing && self.list.items().is_empty() {
                syncing_placeholder()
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
                Some(app::Message::RoomList(Message::CancelSpacePicker)),
            );
        }
        match &self.leave {
            None => base,
            Some((_, name)) => modal::modal(
                base,
                leave_dialog(name),
                Some(app::Message::RoomList(Message::CancelLeave)),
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
        self.selected = self.list.items().get(next).map(|room| room.id.clone());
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
    developer_mode: bool,
    ext: &Extensions,
    ctx: &ExtCtx<'_>,
) -> Vec<MenuItem> {
    let mut entries = context_menu::items(room, developer_mode)
        .map(context_menu::to_app)
        .unwrap_or_default();
    let extra = ext.room_menu.menu_items(
        ctx,
        &RoomTarget {
            room: room.id.clone(),
        },
    );
    if !extra.is_empty() {
        entries.push(Item::Separator);
        entries.extend(extra);
    }
    entries
}

/// The leave confirmation for the room called `name`. Its buttons: Cancel, then Leave.
fn leave_dialog<'a>(name: &str) -> modal::Dialog<'a, app::Message> {
    let body = text(t!(
        "w6-room-list-leave-body",
        room = streamer::name(name).into_owned()
    ));
    modal::Dialog::new(t!("w6-room-list-leave-title"), body)
        .secondary(
            t!("w6-room-list-cancel"),
            Some(app::Message::RoomList(Message::CancelLeave)),
        )
        .primary(
            t!("w6-room-list-leave"),
            Some(app::Message::RoomList(Message::ConfirmLeave)),
        )
        .destructive_primary(true)
}

/// Whether `threads` lists `room` among the rooms with unread threads.
fn has_thread(threads: &[UnreadThreadRoom], room: &RoomId) -> bool {
    threads.iter().any(|thread| thread.room == *room)
}

/// What an empty list shows while the first sync response is awaited: a spinner and "Syncing…".
fn syncing_placeholder<'a>() -> Element<'a, app::Message> {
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

/// Whether `room` has unread messages, highlights included, or is marked unread.
fn is_unread(room: &RoomSummary) -> bool {
    room.unread_count > 0 || room.highlight_count > 0 || room.marked_unread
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
mod tests {
    use lattice_core::api::rooms::Membership;

    use super::*;
    use crate::extensions::Extension;
    use crate::screens::{call, extras};
    use crate::widgets::menu::{Item, Menu};

    /// The labels of the actions of `menu`, in order (separators are skipped).
    fn labels(menu: &Menu<Message>) -> Vec<String> {
        menu.items()
            .iter()
            .filter_map(|item| match item {
                Item::Action { label, .. } => Some(label.clone()),
                _ => None,
            })
            .collect()
    }

    /// A joined room with the given ID.
    fn room(id: &str) -> RoomSummary {
        RoomSummary {
            id: RoomId::from(id),
            name: id.to_owned(),
            avatar: None,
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
            membership: Membership::Joined,
        }
    }

    /// A state holding the rooms `ids`, in that order.
    fn with_rooms(ids: &[&str]) -> State {
        let mut state = State::default();
        let rooms = ids.iter().map(|id| room(id)).collect();
        let _task = state.on_diff(ListDiff::Reset(rooms));
        state
    }

    /// The ID of the selected room, as text.
    fn selected(state: &State) -> Option<&str> {
        state.selected.as_ref().map(RoomId::as_str)
    }

    fn sync_state(status: SyncStatus) -> Event {
        Event::Rooms(RoomsEvt::SyncState(status))
    }

    #[test]
    fn connecting_marks_the_list_syncing_until_the_first_response() {
        let mut state = State::default();
        assert!(!state.syncing);
        state.on_event(&sync_state(SyncStatus::Connecting));
        assert!(state.syncing);
        // Trouble does not end the wait; a response does.
        state.on_event(&sync_state(SyncStatus::Stalled));
        state.on_event(&sync_state(SyncStatus::Error {
            message: "boom".to_owned(),
            retry_in_ms: None,
        }));
        assert!(state.syncing);
        state.on_event(&sync_state(SyncStatus::Running));
        assert!(!state.syncing);
    }

    #[test]
    fn logout_and_idle_end_the_syncing_mark() {
        let mut state = State::default();
        state.on_event(&sync_state(SyncStatus::Connecting));
        state.on_event(&sync_state(SyncStatus::Idle));
        assert!(!state.syncing);
        state.on_event(&sync_state(SyncStatus::Connecting));
        state.on_event(&Event::Session(SessionEvt::LoggedOut { request: None }));
        assert!(!state.syncing);
    }

    #[test]
    fn init_queues_the_room_list_query() {
        let mut state = State::default();
        state.init();
        let outbox = state.take_outbox();
        assert_eq!(
            outbox,
            [Command::Rooms(RoomsCmd::SetRoomListQuery(
                RoomListQuery::default()
            ))]
        );
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn diffs_fill_the_list_in_order() {
        let mut state = with_rooms(&["!a:x", "!b:x"]);
        let _task = state.on_diff(ListDiff::PushBack(room("!c:x")));
        let ids: Vec<&str> = state.list.items().iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["!a:x", "!b:x", "!c:x"]);
    }

    #[test]
    fn select_next_from_nothing_selects_the_first_row() {
        let mut state = with_rooms(&["!a:x", "!b:x"]);
        let _task = state.update(Message::SelectNext);
        assert_eq!(selected(&state), Some("!a:x"));
    }

    #[test]
    fn select_previous_from_nothing_selects_the_first_row() {
        let mut state = with_rooms(&["!a:x", "!b:x"]);
        let _task = state.update(Message::SelectPrevious);
        assert_eq!(selected(&state), Some("!a:x"));
    }

    #[test]
    fn selection_moves_down_and_stops_at_the_last_row() {
        let mut state = with_rooms(&["!a:x", "!b:x"]);
        let _task = state.update(Message::SelectNext);
        let _task = state.update(Message::SelectNext);
        assert_eq!(selected(&state), Some("!b:x"));
        let _task = state.update(Message::SelectNext);
        assert_eq!(selected(&state), Some("!b:x"));
    }

    #[test]
    fn selection_moves_up_and_stops_at_the_first_row() {
        let mut state = with_rooms(&["!a:x", "!b:x", "!c:x"]);
        let _task = state.update(Message::SelectNext);
        let _task = state.update(Message::SelectNext);
        let _task = state.update(Message::SelectNext);
        let _task = state.update(Message::SelectPrevious);
        assert_eq!(selected(&state), Some("!b:x"));
        let _task = state.update(Message::SelectPrevious);
        let _task = state.update(Message::SelectPrevious);
        assert_eq!(selected(&state), Some("!a:x"));
    }

    #[test]
    fn selection_on_an_empty_list_stays_empty() {
        let mut state = State::default();
        let _task = state.update(Message::SelectNext);
        let _task = state.update(Message::SelectPrevious);
        assert_eq!(selected(&state), None);
    }

    #[test]
    fn selection_follows_its_room_through_a_diff() {
        let mut state = with_rooms(&["!a:x", "!b:x"]);
        let _task = state.update(Message::SelectNext);
        let _task = state.update(Message::SelectNext);
        // A room arrives above the selected one: the selection stays on "!b:x".
        let _task = state.on_diff(ListDiff::Insert {
            index: 0,
            value: room("!new:x"),
        });
        assert_eq!(selected(&state), Some("!b:x"));
        assert_eq!(state.selected_index(), Some(2));
    }

    #[test]
    fn selection_of_a_room_that_left_the_list_is_none() {
        let mut state = with_rooms(&["!a:x", "!b:x"]);
        let _task = state.update(Message::SelectNext);
        let _task = state.on_diff(ListDiff::Clear);
        assert_eq!(state.selected_index(), None);
        let _task = state.on_diff(ListDiff::Append(vec![room("!c:x")]));
        let _task = state.update(Message::SelectNext);
        assert_eq!(selected(&state), Some("!c:x"));
    }

    #[test]
    fn open_sets_selected() {
        let mut state = with_rooms(&["!a:x", "!b:x"]);
        let _task = state.update(Message::Open(RoomId::from("!b:x")));
        assert_eq!(selected(&state), Some("!b:x"));
    }

    #[test]
    fn load_more_queued_once_near_end() {
        assert!(wants_more(3, 3, None));
        assert!(wants_more(1, 21, None));
        assert!(!wants_more(0, 100, None));
        assert!(!wants_more(3, 3, Some(3)));
        assert!(wants_more(3, 3, Some(2)));
        assert!(!wants_more(3, 0, None));

        // A short list: every row is visible, so the first pass asks and the next one does not.
        let mut state = with_rooms(&["!a:x", "!b:x", "!c:x"]);
        state.request_more_if_near_end();
        state.request_more_if_near_end();
        let outbox = state.take_outbox();
        assert_eq!(outbox, [Command::Rooms(RoomsCmd::LoadMoreRooms)]);

        // Once the list has grown, the next request is allowed.
        let _task = state.on_diff(ListDiff::Append(vec![room("!d:x")]));
        state.request_more_if_near_end();
        assert_eq!(
            state.take_outbox(),
            [Command::Rooms(RoomsCmd::LoadMoreRooms)]
        );
    }

    #[test]
    fn init_clears_selection_and_load_more() {
        let mut state = with_rooms(&["!a:x", "!b:x", "!c:x"]);
        let _task = state.update(Message::SelectNext);
        state.request_more_if_near_end();
        let _ = state.take_outbox();
        state.init();
        assert_eq!(selected(&state), None);
        assert_eq!(state.load_more_len, None);
        assert_eq!(
            state.take_outbox(),
            [Command::Rooms(RoomsCmd::SetRoomListQuery(
                RoomListQuery::default()
            ))]
        );
    }

    #[test]
    fn reset_diff_allows_load_more_again() {
        let mut state = with_rooms(&["!a:x", "!b:x", "!c:x"]);
        state.request_more_if_near_end();
        let _ = state.take_outbox();
        state.request_more_if_near_end();
        assert!(state.take_outbox().is_empty());
        let _task = state.on_diff(ListDiff::Reset(vec![
            room("!a:x"),
            room("!b:x"),
            room("!c:x"),
        ]));
        state.request_more_if_near_end();
        assert_eq!(
            state.take_outbox(),
            [Command::Rooms(RoomsCmd::LoadMoreRooms)]
        );
    }

    #[test]
    fn alt_arrows_are_the_list_shortcuts() {
        let alt = Modifiers::ALT;
        assert!(matches!(
            shortcut_message(&Key::Named(Named::ArrowUp), alt),
            Some(Message::SelectPrevious)
        ));
        assert!(matches!(
            shortcut_message(&Key::Named(Named::ArrowDown), alt),
            Some(Message::SelectNext)
        ));
        assert!(shortcut_message(&Key::Named(Named::ArrowDown), Modifiers::empty()).is_none());
        assert!(shortcut_message(&Key::Named(Named::Enter), alt).is_none());
        assert!(
            shortcut_message(
                &Key::Named(Named::ArrowDown),
                Modifiers::ALT | Modifiers::SHIFT
            )
            .is_none()
        );
    }

    #[test]
    fn escape_closes_the_leave_dialog_first() {
        let mut state = with_rooms(&["!a:x"]);
        state.leave = Some((RoomId::from("!a:x"), "A".to_owned()));
        state.filters_expanded = true;
        let _task = state.update(Message::Escape);
        assert!(state.leave.is_none());
        assert!(state.filters_expanded, "one Escape closes one thing");
    }

    #[test]
    fn escape_collapses_the_expanded_filter_row() {
        let mut state = with_rooms(&["!a:x"]);
        let _task = state.update(Message::FiltersExpanded(true));
        let _task = state.update(Message::Escape);
        assert!(!state.filters_expanded);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn escape_key_is_the_escape_message() {
        assert!(matches!(
            shortcut_message(&Key::Named(Named::Escape), Modifiers::empty()),
            Some(Message::Escape)
        ));
    }

    #[test]
    fn chip_click_queues_query_with_filter() {
        let mut state = with_rooms(&["!a:x"]);
        let _task = state.update(Message::Filter(RoomListFilter::Unread));
        assert_eq!(
            state.take_outbox(),
            [Command::Rooms(RoomsCmd::SetRoomListQuery(RoomListQuery {
                filter: RoomListFilter::Unread,
                ..RoomListQuery::default()
            }))]
        );
    }

    #[test]
    fn chevron_toggles_the_chip_row_without_a_query() {
        let mut state = with_rooms(&["!a:x"]);
        let _ = state.take_outbox();
        assert!(!state.filters_expanded);
        let _task = state.update(Message::FiltersExpanded(true));
        assert!(state.filters_expanded);
        let _task = state.update(Message::FiltersExpanded(false));
        assert!(!state.filters_expanded);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn selected_chip_click_resets_to_all() {
        let mut state = with_rooms(&["!a:x"]);
        let _task = state.update(Message::Filter(RoomListFilter::Unread));
        let _task = state.update(Message::Filter(RoomListFilter::Unread));
        assert_eq!(state.query.filter, RoomListFilter::All);
        let outbox = state.take_outbox();
        assert_eq!(
            outbox.last(),
            Some(&Command::Rooms(RoomsCmd::SetRoomListQuery(
                RoomListQuery::default()
            )))
        );
    }

    #[test]
    fn show_latest_resets_filter_sort_and_text() {
        let mut state = with_rooms(&["!a:x"]);
        let _task = state.update(Message::Filter(RoomListFilter::Mentions));
        let _task = state.update(Message::Sort(RoomSort::Name));
        state.query.text = "lattice".to_owned();
        state.sort_menu_open = true;
        let _ = state.take_outbox();
        let _task = state.update(Message::ShowLatest);
        assert_eq!(state.query, RoomListQuery::default());
        assert!(!state.sort_menu_open);
        assert_eq!(
            state.take_outbox(),
            [Command::Rooms(RoomsCmd::SetRoomListQuery(
                RoomListQuery::default()
            ))]
        );
    }

    #[test]
    fn show_latest_on_the_default_query_queues_nothing() {
        let mut state = with_rooms(&["!a:x"]);
        let _task = state.update(Message::ShowLatest);
        assert!(state.take_outbox().is_empty());
        assert_eq!(state.query, RoomListQuery::default());
    }

    #[test]
    fn sort_change_queues_query() {
        let mut state = with_rooms(&["!a:x"]);
        let _task = state.update(Message::Sort(RoomSort::Name));
        assert_eq!(
            state.take_outbox(),
            [Command::Rooms(RoomsCmd::SetRoomListQuery(RoomListQuery {
                sort: RoomSort::Name,
                ..RoomListQuery::default()
            }))]
        );
    }

    #[test]
    fn bell_queues_open_notifications() {
        let mut state = State::default();
        let _task = state.update(Message::OpenNotifications);
        assert_eq!(state.take_intents(), [Intent::OpenNotifications]);
    }

    #[test]
    fn compose_entries_queue_intents() {
        let mut state = State::default();
        let _task = state.update(Message::Compose(Intent::StartChat));
        let _task = state.update(Message::Compose(Intent::NewRoom));
        let _task = state.update(Message::Compose(Intent::ExploreRooms));
        assert_eq!(
            state.take_intents(),
            [Intent::StartChat, Intent::NewRoom, Intent::ExploreRooms]
        );
        assert!(state.take_intents().is_empty());
    }

    #[test]
    fn context_menu_unread_room_offers_mark_as_read() {
        let unread = RoomSummary {
            unread_count: 2,
            ..room("!a:x")
        };
        let read = room("!b:x");
        let unread_labels = labels(&context_menu::items(&unread, false).expect("a menu"));
        assert!(
            unread_labels.contains(&"Mark as read".to_owned()),
            "{unread_labels:?}"
        );
        assert!(!unread_labels.contains(&"Mark as unread".to_owned()));
        let read_labels = labels(&context_menu::items(&read, false).expect("a menu"));
        assert!(
            read_labels.contains(&"Mark as unread".to_owned()),
            "{read_labels:?}"
        );
        assert!(read_labels.contains(&"Leave".to_owned()));
    }

    #[test]
    fn favourite_toggle_queues_set_favourite() {
        let mut state = with_rooms(&["!a:x"]);
        let _task = state.update(Message::MenuAction(
            RoomId::from("!a:x"),
            RoomAction::SetFavourite(true),
        ));
        let outbox = state.take_outbox();
        assert!(matches!(
            outbox.as_slice(),
            [Command::Rooms(RoomsCmd::SetFavourite { room, value: true, .. })]
                if room.as_str() == "!a:x"
        ));
    }

    #[test]
    fn context_menu_offers_settings() {
        let labels = labels(&context_menu::items(&room("!a:x"), false).expect("a menu"));
        let settings = labels
            .iter()
            .position(|label| label == "Settings")
            .expect("a Settings entry");
        // Settings, then Report room, then (after a separator) Leave.
        assert_eq!(labels.last().map(String::as_str), Some("Leave"));
        assert_eq!(
            labels.get(settings + 1).map(String::as_str),
            Some("Report room")
        );
        assert_eq!(labels.get(settings + 2).map(String::as_str), Some("Leave"));
    }

    #[test]
    fn report_action_emits_report_room() {
        let mut state = with_rooms(&["!a:x"]);
        let _task = state.update(Message::OpenMenu(
            RoomId::from("!a:x"),
            Point::new(10.0, 20.0),
        ));
        let _task = state.update(Message::MenuAction(
            RoomId::from("!a:x"),
            RoomAction::Report,
        ));
        assert!(
            !state.context_menu.is_open(),
            "choosing an entry closes the menu"
        );
        assert!(state.take_outbox().is_empty());
        assert_eq!(
            state.take_intents(),
            vec![Intent::ReportRoom(RoomId::from("!a:x"))]
        );
    }

    #[test]
    fn settings_action_emits_open_settings() {
        let mut state = with_rooms(&["!a:x"]);
        let _task = state.update(Message::OpenMenu(
            RoomId::from("!a:x"),
            Point::new(10.0, 20.0),
        ));
        let _task = state.update(Message::MenuAction(
            RoomId::from("!a:x"),
            RoomAction::Settings,
        ));
        assert!(
            !state.context_menu.is_open(),
            "choosing an entry closes the menu"
        );
        assert!(state.take_outbox().is_empty());
        assert_eq!(
            state.take_intents(),
            vec![Intent::OpenSettings(RoomId::from("!a:x"))]
        );
    }

    #[test]
    fn copy_link_action_emits_copy_link() {
        let mut state = with_rooms(&["!a:x"]);
        let _task = state.update(Message::OpenMenu(
            RoomId::from("!a:x"),
            Point::new(10.0, 20.0),
        ));
        let _task = state.update(Message::MenuAction(
            RoomId::from("!a:x"),
            RoomAction::CopyLink,
        ));
        assert!(
            !state.context_menu.is_open(),
            "choosing an entry closes the menu"
        );
        assert!(state.take_outbox().is_empty());
        assert_eq!(
            state.take_intents(),
            vec![Intent::CopyLink(RoomId::from("!a:x"))]
        );
    }

    #[test]
    fn leave_needs_confirmation() {
        let mut state = with_rooms(&["!a:x"]);
        let _task = state.update(Message::OpenMenu(
            RoomId::from("!a:x"),
            Point::new(10.0, 20.0),
        ));
        let _task = state.update(Message::MenuAction(RoomId::from("!a:x"), RoomAction::Leave));
        assert!(state.take_outbox().is_empty());
        let _task = state.update(Message::ConfirmLeave);
        let outbox = state.take_outbox();
        assert!(matches!(
            outbox.as_slice(),
            [Command::Rooms(RoomsCmd::Leave { room, .. })] if room.as_str() == "!a:x"
        ));
    }

    #[test]
    fn cancel_leave_queues_nothing() {
        let mut state = with_rooms(&["!a:x"]);
        let _task = state.update(Message::MenuAction(RoomId::from("!a:x"), RoomAction::Leave));
        let _task = state.update(Message::CancelLeave);
        let _task = state.update(Message::ConfirmLeave);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn invite_row_has_no_context_menu() {
        let invite = RoomSummary {
            membership: Membership::Invited,
            ..room("!i:x")
        };
        assert!(context_menu::items(&invite, false).is_none());
        let mut state = State::default();
        let _task = state.on_diff(ListDiff::Reset(vec![invite]));
        let _task = state.update(Message::OpenMenu(
            RoomId::from("!i:x"),
            Point::new(1.0, 1.0),
        ));
        assert_eq!(state.context_room, None);
        assert!(!state.context_menu.is_open());
    }

    #[test]
    fn only_joined_rooms_have_a_context_menu() {
        let with_membership = |membership| RoomSummary {
            membership,
            ..room("!m:x")
        };
        assert!(context_menu::items(&with_membership(Membership::Joined), false).is_some());
        for membership in [
            Membership::Invited,
            Membership::Knocked,
            Membership::Left,
            Membership::Banned,
        ] {
            let room = with_membership(membership);
            assert!(
                context_menu::items(&room, false).is_none(),
                "{membership:?}"
            );
            assert!(!context_menu::offers_menu(&room), "{membership:?}");
        }
    }

    #[test]
    fn leave_dialog_labels_resolve() {
        let dialog = leave_dialog("Team Lattice");
        let labels = dialog.button_labels();
        assert!(labels.contains(&"Leave"), "{labels:?}");
        assert!(labels.contains(&"Cancel"), "{labels:?}");
    }

    #[test]
    fn filter_change_resets_selection_and_load_more() {
        let mut state = with_rooms(&["!a:x", "!b:x", "!c:x"]);
        let _task = state.update(Message::SelectNext);
        state.request_more_if_near_end();
        let _ = state.take_outbox();
        let _task = state.update(Message::Filter(RoomListFilter::Unread));
        assert_eq!(selected(&state), None);
        assert_eq!(state.load_more_len, None);
        // The load-more mark is gone, so the next pass asks again.
        state.request_more_if_near_end();
        assert_eq!(
            state.take_outbox(),
            [
                Command::Rooms(RoomsCmd::SetRoomListQuery(RoomListQuery {
                    filter: RoomListFilter::Unread,
                    ..RoomListQuery::default()
                })),
                Command::Rooms(RoomsCmd::LoadMoreRooms),
            ]
        );
    }

    #[test]
    fn sort_change_resets_selection_and_load_more() {
        let mut state = with_rooms(&["!a:x", "!b:x", "!c:x"]);
        let _task = state.update(Message::SelectNext);
        state.request_more_if_near_end();
        let _ = state.take_outbox();
        let _task = state.update(Message::Sort(RoomSort::Name));
        assert_eq!(selected(&state), None);
        assert_eq!(state.load_more_len, None);
        state.request_more_if_near_end();
        assert_eq!(
            state.take_outbox().last(),
            Some(&Command::Rooms(RoomsCmd::LoadMoreRooms))
        );
    }

    #[test]
    fn choosing_the_current_sort_queues_nothing() {
        let mut state = with_rooms(&["!a:x", "!b:x"]);
        let _task = state.update(Message::SelectNext);
        let current = state.query.sort;
        let _task = state.update(Message::Sort(current));
        assert!(state.take_outbox().is_empty());
        assert_eq!(selected(&state), Some("!a:x"));
    }

    #[test]
    fn set_unread_queues_both_values() {
        let mut state = with_rooms(&["!a:x"]);
        let _task = state.update(Message::MenuAction(
            RoomId::from("!a:x"),
            RoomAction::SetUnread(true),
        ));
        let _task = state.update(Message::MenuAction(
            RoomId::from("!a:x"),
            RoomAction::SetUnread(false),
        ));
        let outbox = state.take_outbox();
        assert!(matches!(
            outbox.as_slice(),
            [
                Command::Rooms(RoomsCmd::SetUnread { room: first, unread: true, .. }),
                Command::Rooms(RoomsCmd::SetUnread { room: second, unread: false, .. }),
            ] if first.as_str() == "!a:x" && second.as_str() == "!a:x"
        ));
    }

    #[test]
    fn mark_read_is_private_when_receipts_are_private() {
        let mut state = with_rooms(&["!a:x"]);
        state.set_private_receipts(true);
        let _task = state.update(Message::MenuAction(
            RoomId::from("!a:x"),
            RoomAction::SetUnread(false),
        ));
        assert!(matches!(
            state.take_outbox().as_slice(),
            [Command::Rooms(RoomsCmd::SetUnread {
                unread: false,
                private: true,
                ..
            })]
        ));
    }

    #[test]
    fn mark_read_is_public_when_the_setting_allows() {
        let mut state = with_rooms(&["!a:x"]);
        state.set_private_receipts(false);
        let _task = state.update(Message::MenuAction(
            RoomId::from("!a:x"),
            RoomAction::SetUnread(false),
        ));
        assert!(matches!(
            state.take_outbox().as_slice(),
            [Command::Rooms(RoomsCmd::SetUnread {
                unread: false,
                private: false,
                ..
            })]
        ));
    }

    #[test]
    fn set_low_priority_queues_its_value() {
        let mut state = with_rooms(&["!a:x"]);
        let _task = state.update(Message::MenuAction(
            RoomId::from("!a:x"),
            RoomAction::SetLowPriority(true),
        ));
        let outbox = state.take_outbox();
        assert!(matches!(
            outbox.as_slice(),
            [Command::Rooms(RoomsCmd::SetLowPriority { room, value: true, .. })]
                if room.as_str() == "!a:x"
        ));
        let _task = state.update(Message::MenuAction(
            RoomId::from("!a:x"),
            RoomAction::SetLowPriority(false),
        ));
        assert!(matches!(
            state.take_outbox().as_slice(),
            [Command::Rooms(RoomsCmd::SetLowPriority {
                value: false,
                ..
            })]
        ));
    }

    #[test]
    fn filter_or_reset_closes_the_context_menu() {
        let mut state = with_rooms(&["!a:x"]);
        let open = |state: &mut State| {
            let _task = state.update(Message::OpenMenu(
                RoomId::from("!a:x"),
                Point::new(5.0, 5.0),
            ));
            assert!(state.context_menu.is_open());
        };
        let closed = |state: &State| {
            assert!(!state.context_menu.is_open());
            assert_eq!(state.context_room, None);
        };

        open(&mut state);
        let _task = state.update(Message::Filter(RoomListFilter::Unread));
        closed(&state);

        // A second click on the chip clears the filter; that closes the menu too.
        open(&mut state);
        let _task = state.update(Message::Filter(RoomListFilter::Unread));
        closed(&state);

        open(&mut state);
        let _task = state.update(Message::Sort(RoomSort::Name));
        closed(&state);

        open(&mut state);
        let _task = state.on_diff(ListDiff::Reset(vec![room("!a:x")]));
        closed(&state);

        open(&mut state);
        let _task = state.on_diff(ListDiff::Clear);
        closed(&state);
    }

    #[test]
    fn choosing_an_entry_closes_the_context_menu() {
        let mut state = with_rooms(&["!a:x"]);
        let _task = state.update(Message::OpenMenu(
            RoomId::from("!a:x"),
            Point::new(5.0, 5.0),
        ));
        let _task = state.update(Message::MenuAction(RoomId::from("!a:x"), RoomAction::Leave));
        assert!(!state.context_menu.is_open());
        assert_eq!(state.context_room, None);
        assert!(state.leave.is_some());
    }

    /// A room menu extension with one entry, as a host registers it.
    struct TestRoomMenu;

    impl Extension<RoomTarget> for TestRoomMenu {
        fn key(&self) -> &'static str {
            "test.room_menu"
        }

        fn menu_items(&self, _ctx: &ExtCtx<'_>, _target: &RoomTarget) -> Vec<MenuItem> {
            vec![Item::Action {
                label: "Extra".to_owned(),
                icon: None,
                on_select: None,
                destructive: false,
            }]
        }
    }

    /// The labels of `items`, separators as `---`.
    fn entry_labels(items: &[MenuItem]) -> Vec<String> {
        items
            .iter()
            .map(|item| match item {
                Item::Action { label, .. } => label.clone(),
                Item::Account { label, .. } => label.clone(),
                Item::Separator => "---".to_owned(),
                Item::Header(label) => label.clone(),
            })
            .collect()
    }

    #[test]
    fn room_list_menu_appends_extension_items_after_separator() {
        let mut ext = Extensions::default();
        ext.room_menu.register(Box::new(TestRoomMenu));
        let extras = extras::State::default();
        let call = call::State;
        let ctx = ExtCtx {
            extras: &extras,
            call: &call,
        };
        let target = room("!a:x");
        let own = context_menu::items(&target, false)
            .map(context_menu::to_app)
            .unwrap_or_default();
        let mut expected = entry_labels(&own);
        expected.extend(["---".to_owned(), "Extra".to_owned()]);
        assert_eq!(
            entry_labels(&menu_entries(&target, false, &ext, &ctx)),
            expected
        );
    }

    #[test]
    fn room_list_menu_without_extension_items_has_no_separator() {
        let ext = Extensions::default();
        let extras = extras::State::default();
        let call = call::State;
        let ctx = ExtCtx {
            extras: &extras,
            call: &call,
        };
        let target = room("!a:x");
        let own = context_menu::items(&target, false)
            .map(context_menu::to_app)
            .unwrap_or_default();
        let entries = menu_entries(&target, false, &ext, &ctx);
        assert_eq!(entry_labels(&entries), entry_labels(&own));
        assert!(!matches!(entries.last(), Some(Item::Separator)));
    }

    #[test]
    fn developer_tools_entry_is_listed_only_in_developer_mode() {
        let target = room("!a:x");
        let off = labels(&context_menu::items(&target, false).expect("a menu"));
        assert!(!off.contains(&"Developer tools".to_owned()), "{off:?}");

        let on = labels(&context_menu::items(&target, true).expect("a menu"));
        assert!(on.contains(&"Developer tools".to_owned()), "{on:?}");
        assert_eq!(on.last().map(String::as_str), Some("Leave"));

        let mut state = with_rooms(&["!a:x"]);
        state.set_developer_mode(true);
        let _task = state.update(Message::MenuAction(
            RoomId::from("!a:x"),
            RoomAction::DevTools,
        ));
        assert_eq!(
            state.take_intents(),
            [Intent::OpenDevtools(RoomId::from("!a:x"))]
        );
    }

    /// A state holding the rooms `ids`; the rooms in `unread` have an unread message.
    fn with_unread(ids: &[&str], unread: &[&str]) -> State {
        let mut state = State::default();
        let rooms = ids
            .iter()
            .map(|id| {
                let mut summary = room(id);
                summary.unread_count = u64::from(unread.contains(id));
                summary
            })
            .collect();
        let _task = state.on_diff(ListDiff::Reset(rooms));
        state
    }

    #[test]
    fn unread_neighbour_wraps_forward() {
        let mut state = with_unread(&["!a", "!b", "!c", "!d"], &["!a", "!c"]);

        // From the selected room "!c", the search goes on to "!d", then wraps to "!a".
        state.selected = Some(RoomId::from("!c"));
        assert_eq!(state.unread_neighbour(true), Some(RoomId::from("!a")));

        // From "!b" the next unread room is "!c".
        state.selected = Some(RoomId::from("!b"));
        assert_eq!(state.unread_neighbour(true), Some(RoomId::from("!c")));

        // With nothing selected, forward starts at the top.
        state.selected = None;
        assert_eq!(state.unread_neighbour(true), Some(RoomId::from("!a")));
    }

    #[test]
    fn unread_threads_mark_their_room_only() {
        let mut state = State::default();
        let thread = |id: &str| UnreadThreadRoom {
            room: RoomId::from(id),
            name: id.to_owned(),
            avatar: None,
            level: lattice_core::api::rooms::ThreadLevel::Activity,
            unread_threads: 1,
        };
        state.on_unread_threads(ListDiff::Reset(vec![thread("!qa:lattice.test")]));
        assert!(state.has_unread_threads(&RoomId::from("!qa:lattice.test")));
        assert!(!state.has_unread_threads(&RoomId::from("!other:lattice.test")));
        state.on_unread_threads(ListDiff::Clear);
        assert!(!state.has_unread_threads(&RoomId::from("!qa:lattice.test")));
    }

    #[test]
    fn unread_neighbour_goes_backward() {
        let mut state = with_unread(&["!a", "!b", "!c", "!d"], &["!a", "!c"]);

        // From "!c" the previous unread room is "!a", skipping "!c" itself.
        state.selected = Some(RoomId::from("!c"));
        assert_eq!(state.unread_neighbour(false), Some(RoomId::from("!a")));

        // From "!a" the search wraps to the bottom and finds "!c".
        state.selected = Some(RoomId::from("!a"));
        assert_eq!(state.unread_neighbour(false), Some(RoomId::from("!c")));

        // With nothing selected, backward starts at the bottom.
        state.selected = None;
        assert_eq!(state.unread_neighbour(false), Some(RoomId::from("!c")));
    }

    #[test]
    fn unread_neighbour_none_without_unread() {
        let mut state = with_unread(&["!a", "!b"], &[]);
        state.selected = Some(RoomId::from("!a"));
        assert_eq!(state.unread_neighbour(true), None);
        assert_eq!(state.unread_neighbour(false), None);

        // The selected room is the only unread one: it is not its own neighbour.
        let mut only = with_unread(&["!a", "!b"], &["!a"]);
        only.selected = Some(RoomId::from("!a"));
        assert_eq!(only.unread_neighbour(true), None);
        assert_eq!(only.unread_neighbour(false), None);

        assert_eq!(State::default().unread_neighbour(true), None);
    }

    /// A joined space, as the `SpaceTargets` answer lists it.
    fn space(id: &str) -> lattice_core::api::rooms::SpaceSummary {
        lattice_core::api::rooms::SpaceSummary {
            id: RoomId::from(id),
            name: id.to_owned(),
            avatar: None,
            topic: None,
            parents: Vec::new(),
            children_count: 0,
            unread_count: 0,
            highlight_count: 0,
            order: None,
        }
    }

    /// The request of the single `SpaceTargets` command in the outbox.
    fn targets_request(state: &mut State) -> RequestId {
        match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::SpaceTargets { request, .. })] => *request,
            other => panic!("expected one SpaceTargets, got {other:?}"),
        }
    }

    /// The only command in the outbox, owned.
    fn only_command(state: &mut State) -> Command {
        let mut outbox = state.take_outbox();
        assert_eq!(outbox.len(), 1, "{outbox:?}");
        outbox.remove(0)
    }

    #[test]
    fn context_menu_offers_add_and_move_to_space() {
        let labels = labels(&context_menu::items(&room("!a:x"), false).expect("a menu"));
        assert!(labels.contains(&t!("w16-space-menu-add")), "{labels:?}");
        assert!(labels.contains(&t!("w16-space-menu-move")), "{labels:?}");
    }

    #[test]
    fn add_to_space_asks_for_targets_then_adds_the_chosen_space() {
        let mut state = with_rooms(&["!a:x"]);
        let _task = state.update(Message::MenuAction(
            RoomId::from("!a:x"),
            RoomAction::AddToSpace,
        ));
        let request = targets_request(&mut state);
        state.on_event(&Event::Rooms(RoomsEvt::SpaceTargets {
            request,
            room: RoomId::from("!a:x"),
            current: None,
            spaces: vec![space("!s:x")],
        }));
        let _task = state.update(Message::PickSpace(0));
        let _task = state.update(Message::ConfirmSpacePicker);
        let Command::Rooms(RoomsCmd::MoveToSpace { room, to, from, .. }) = only_command(&mut state)
        else {
            panic!("expected one MoveToSpace");
        };
        assert_eq!(
            (room, to, from),
            (RoomId::from("!a:x"), RoomId::from("!s:x"), None)
        );
    }

    #[test]
    fn move_to_space_leaves_the_list_space_and_never_offers_it() {
        let mut state = with_rooms(&["!a:x"]);
        let _task = state.update(Message::MenuAction(
            RoomId::from("!a:x"),
            RoomAction::MoveToSpace,
        ));
        let request = targets_request(&mut state);
        state.on_event(&Event::Rooms(RoomsEvt::SpaceTargets {
            request,
            room: RoomId::from("!a:x"),
            current: Some(RoomId::from("!cur:x")),
            spaces: vec![space("!cur:x"), space("!other:x")],
        }));
        let _task = state.update(Message::PickSpace(0));
        let _task = state.update(Message::ConfirmSpacePicker);
        let Command::Rooms(RoomsCmd::MoveToSpace { to, from, .. }) = only_command(&mut state)
        else {
            panic!("expected one MoveToSpace");
        };
        assert_eq!(
            (to, from),
            (RoomId::from("!other:x"), Some(RoomId::from("!cur:x")))
        );
    }

    #[test]
    fn space_picker_failure_keeps_it_open_and_success_closes_it() {
        let mut state = with_rooms(&["!a:x"]);
        let _task = state.update(Message::MenuAction(
            RoomId::from("!a:x"),
            RoomAction::AddToSpace,
        ));
        let request = targets_request(&mut state);
        state.on_event(&Event::Rooms(RoomsEvt::SpaceTargets {
            request,
            room: RoomId::from("!a:x"),
            current: None,
            spaces: vec![space("!s:x")],
        }));
        let _task = state.update(Message::PickSpace(0));
        let _task = state.update(Message::ConfirmSpacePicker);
        let Command::Rooms(RoomsCmd::MoveToSpace { request, .. }) = only_command(&mut state) else {
            panic!("expected one MoveToSpace");
        };
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::Forbidden,
        });
        assert!(
            state
                .space_picker
                .as_ref()
                .is_some_and(|picker| picker.pending().is_none())
        );

        let _task = state.update(Message::ConfirmSpacePicker);
        let Command::Rooms(RoomsCmd::MoveToSpace { request, .. }) = only_command(&mut state) else {
            panic!("expected a second MoveToSpace");
        };
        state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request }));
        assert!(state.space_picker.is_none());
    }
}
