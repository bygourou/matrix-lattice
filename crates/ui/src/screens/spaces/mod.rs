//! Space bar and space home (W6, task 6.9a). The bar lists the joined spaces as a tree under a
//! Home button: a click on Home or on a space sends the scope to the core, and the room list
//! follows it. A space's explore page lists its hierarchy, paginated, with Join and View buttons,
//! a Remove button for each child, and a picker to add joined rooms to the space. The top-level
//! spaces of the bar can be reordered by dragging them or from their menu (Move up, Move down);
//! the new order is shown at once and the core confirms it (see [`State::move_root`]).
//!
//! The app feeds the spaces list ([`State::on_spaces`]), the hierarchy of the explored space
//! ([`State::on_children`], for the space that [`Intent::Explore`] asked for) and the core events
//! ([`State::on_event`]). Commands go out through [`State::take_outbox`], requests to the app
//! through [`State::take_intents`]. The bar is [`State::view_bar`], the explore page is
//! [`State::view_explore`]; [`State::view`] is the bar.

mod bar;
mod drag;
mod explore;

use std::collections::{HashMap, HashSet};

use iced::{Element, Point, Task};
use lattice_core::api::rooms::{
    HierarchyPage, Membership, Permissions, RoomAccess, RoomSummary, RoomsCmd, RoomsEvt,
    SpaceChild, SpaceScope, SpaceSummary,
};
use lattice_core::api::settings::{ALL_ROOMS_IN_HOME, SettingLevel, SettingsCmd, SettingsEvt};
use lattice_core::api::{Command, Event, ListDiff, RequestId, RoomId, UserId};

use drag::Drag;

use crate::t;
use crate::widgets::virtual_list::{self, State as ListState};

/// Screen state.
#[derive(Debug)]
pub struct State {
    /// The joined spaces, in the core's order (the `Spaces` list).
    spaces: Vec<SpaceSummary>,
    /// The scope the core shows: the home or one space.
    scope: SpaceScope,
    /// Whether the home also shows the rooms of the spaces: the last pending write when there is
    /// one, else the confirmed value (see [`State::refresh_show_all`]). Kept while a space is
    /// selected, so that going back home keeps the choice.
    show_all_rooms: bool,
    /// The account setting `ALL_ROOMS_IN_HOME` as the server confirmed it (read or changed).
    show_all_confirmed: bool,
    /// The writes of the choice sent and not answered yet, oldest first, with the value written.
    show_all_writes: Vec<(RequestId, bool)>,
    /// Whether the account setting `ALL_ROOMS_IN_HOME` was asked for in this session: it is asked
    /// with the first list of the spaces, and again after a reset.
    setting_asked: bool,
    /// The spaces whose children the bar shows.
    expanded: HashSet<RoomId>,
    /// The context menu open, if any.
    menu: Option<OpenMenu>,
    /// The space whose hierarchy the explore page shows, if the page is open.
    explored: Option<Explored>,
    /// Requests sent and not answered yet.
    pending: HashMap<RequestId, Pending>,
    /// The rooms whose join failed, until they are tried again.
    join_failed: HashSet<RoomId>,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
    /// Requests to the app, waiting for the app (see [`State::take_intents`]).
    intents: Vec<Intent>,
    /// The top-level spaces in the order the bar shows them, while a move is shown before the core
    /// confirms it (see [`State::settle_root_order`]). `None` shows the core's order.
    root_order: Option<Vec<RoomId>>,
    /// The top-level space being dragged, while a drag runs.
    drag: Option<Drag>,
    /// The rows of the bar, cached: recomputed when the spaces or the expanded ones change.
    rows: Vec<Shown>,
    /// The rows of the bar as a virtual list: `rows` fed with a reset on each recompute, so that
    /// only the rows in view are built and measured.
    bar_list: ListState<Shown>,
    /// Where each joined space is in `spaces`, by ID (rebuilt with `rows`).
    index: HashMap<RoomId, usize>,
    /// The space whose leave waits for the confirmation, if any.
    confirm_leave: Option<RoomId>,
    /// Whether the last leave failed, until the next action.
    leave_failed: bool,
    /// Bumped each time the explored hierarchy is refreshed: the app restarts its subscription
    /// with it (see [`State::explored_key`]).
    generation: u64,
    /// The rooms whose removal from the explored space failed, until they are tried again.
    remove_failed: HashSet<RoomId>,
    /// The picker of the rooms to add to the explored space, while it is open.
    adding: Option<AddExisting>,
    /// The form to create a space, while it is open. It shares the main pane with the explore
    /// page: opening one closes the other.
    create: Option<CreateSpace>,
    /// The create request sent and not answered yet. It outlives the form: closing the form does
    /// not forget the answer. While it waits, no other form opens and the form is read-only.
    creating: Option<RequestId>,
    /// The names of the first rooms of the creation in flight that failed: reported with the
    /// space when its answer comes, then forgotten.
    failed_rooms: Vec<String>,
    /// The space just created, to select once it is in the list of the joined spaces. The user's
    /// own navigation (Home, a space, Explore, the create form) clears it: the selection no
    /// longer applies once the user has moved on.
    select_when_joined: Option<RoomId>,
    /// The server part of the own user ID: the suffix of the address of a new public space.
    /// `None` until the app gives the own user (see [`State::set_own_user`]).
    own_server: Option<String>,
    /// Whether "Mark all as read" sends private read receipts (see [`State::set_private_receipts`]).
    private_receipts: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            spaces: Vec::new(),
            scope: SpaceScope::Home {
                show_all_rooms: false,
            },
            show_all_rooms: false,
            show_all_confirmed: false,
            show_all_writes: Vec::new(),
            setting_asked: false,
            expanded: HashSet::new(),
            menu: None,
            explored: None,
            pending: HashMap::new(),
            join_failed: HashSet::new(),
            outbox: Vec::new(),
            intents: Vec::new(),
            root_order: None,
            drag: None,
            rows: Vec::new(),
            bar_list: ListState::new(Vec::new()),
            index: HashMap::new(),
            confirm_leave: None,
            leave_failed: false,
            generation: 0,
            remove_failed: HashSet::new(),
            adding: None,
            create: None,
            creating: None,
            failed_rooms: Vec::new(),
            select_when_joined: None,
            own_server: None,
            // Private until the app says otherwise: the receipts are then never public by mistake.
            private_receipts: true,
        }
    }
}

/// The step of the create form: the access, then the details, then the first rooms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Access,
    Details,
    Rooms,
}

/// The form to create a space, as the user filled it.
#[derive(Debug)]
struct CreateSpace {
    /// The step shown.
    step: Step,
    /// The name, as typed (trimmed when sent).
    name: String,
    /// The description, as typed (trimmed when sent; empty means none).
    topic: String,
    /// The access chosen. Private by default.
    access: RoomAccess,
    /// The address of a public space, as shown and typed: `#local:server` (see [`address`]). It
    /// follows the name until the user edits it. The local part is what is sent.
    alias: String,
    /// The user edited the address by hand: the name no longer changes it.
    alias_edited: bool,
    /// The names of the first rooms, as typed (blank names are skipped when sent). Prefilled
    /// with General and Random, as Element does.
    rooms: [String; ROOM_COUNT],
    /// Whether the last create failed: the form stays filled.
    failed: bool,
}

/// How many first rooms the form offers.
const ROOM_COUNT: usize = 3;

impl Default for CreateSpace {
    fn default() -> Self {
        Self {
            step: Step::Access,
            name: String::new(),
            topic: String::new(),
            access: RoomAccess::Private,
            alias: String::new(),
            alias_edited: false,
            rooms: [
                t!("w11-spaces-create-room-general"),
                t!("w11-spaces-create-room-random"),
                String::new(),
            ],
            failed: false,
        }
    }
}

impl CreateSpace {
    /// Whether the name is given, and the address too when the space is public.
    fn details_valid(&self) -> bool {
        !self.name.trim().is_empty()
            && (self.access == RoomAccess::Private || !address_local(&self.alias).is_empty())
    }
}

/// A row of the bar, as cached in [`State`]: the space by ID, at its depth in the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Shown {
    /// The space of the row.
    id: RoomId,
    /// The depth of the row (see [`bar::Row::depth`]).
    depth: usize,
    /// The row has a chevron.
    expandable: bool,
    /// The children are shown below the row.
    expanded: bool,
    /// The place of the top-level row the row belongs to: its own place for a top-level row, its
    /// parent's for a child (a drop on a child lands after that top-level row).
    place: usize,
}

/// The context menu of the bar: the space it is about, `None` for the Home button.
#[derive(Debug, Clone, PartialEq)]
struct OpenMenu {
    /// The space of the menu; `None` for Home.
    target: Option<RoomId>,
    /// Where the menu opened, in window coordinates.
    at: Point,
}

/// The explore page: the hierarchy of one space, as the core sends it.
#[derive(Debug)]
pub(super) struct Explored {
    /// The space explored.
    space: RoomId,
    /// Its hierarchy so far, the space itself included, as a virtual list (the space's own row is
    /// kept at its place as an empty row, so the indices match the core's list).
    list: ListState<SpaceChild>,
    /// Whether the hierarchy got its first diff.
    loaded: bool,
    /// Where the pagination of the hierarchy stands, `None` until the first event.
    page: Option<HierarchyPage>,
    /// The read of our power levels in the space, while it is in flight.
    permissions: Option<RequestId>,
    /// Whether the last read of our power levels failed: the next hierarchy diff reads them again.
    permissions_failed: bool,
    /// Whether our power level reaches the one that adds children to the space. `false` until
    /// the levels are read, so the page offers no change it cannot make.
    can_manage: bool,
}

/// A room of the picker: a joined room or space that is not in the explored space yet.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Candidate {
    /// The room.
    id: RoomId,
    /// Its display name.
    name: String,
    /// The name lowercased: the sort and filter key, computed once.
    key: String,
    /// The label of the checkbox (the name, and a Space tag for a space), computed once.
    label: String,
    /// The room is a space.
    is_space: bool,
}

/// The picker of the rooms to add to the explored space.
#[derive(Debug)]
struct AddExisting {
    /// The rooms that can be added, sorted by key.
    candidates: Vec<Candidate>,
    /// The indices in `candidates` of the rooms the filter lets through, in their order. Set
    /// again when the filter or the candidates change (see [`AddExisting::refilter`]), so the
    /// view only iterates them.
    shown: Vec<usize>,
    /// The text the names are filtered with (case-insensitive).
    filter: String,
    /// The rooms ticked.
    selected: HashSet<RoomId>,
    /// The add requests sent and not answered yet, with their room.
    sending: HashMap<RequestId, RoomId>,
    /// Whether an add of the last batch failed: the failed rooms stay selected.
    failed: bool,
    /// Whether an add of the last batch succeeded: the hierarchy is then refreshed.
    added: bool,
}

impl AddExisting {
    /// The candidates the filter lets through, in their order.
    fn matching(&self) -> impl Iterator<Item = &Candidate> {
        self.shown.iter().filter_map(|&at| self.candidates.get(at))
    }

    /// Sets `shown` from the filter: the candidates whose key contains the lowercased filter.
    fn refilter(&mut self) {
        let filter = self.filter.to_lowercase();
        self.shown = self
            .candidates
            .iter()
            .enumerate()
            .filter(|(_, candidate)| candidate.key.contains(&filter))
            .map(|(at, _)| at)
            .collect();
    }
}

/// A request the screen sent and waits for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Pending {
    /// Joining a room of the explored hierarchy.
    Join(RoomId),
    /// Leaving a space.
    Leave(RoomId),
    /// Removing a room from the explored space.
    RemoveChild(RoomId),
    /// Moving a top-level space to another place (the answer comes as `SpaceMoved`).
    Move(RoomId),
    /// Marking every unread room of a scope as read. One run at a time.
    MarkAll,
}

/// What the foot of the list shows, decided by the pagination of the hierarchy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Footer {
    /// Nothing: no page is left, or none is known yet and the list is empty.
    Nothing,
    /// A button to load the next page.
    LoadMore,
    /// A disabled button: the next page is loading.
    Loading,
    /// A line saying the page failed, with a button to try again.
    Failed,
}

/// Screen messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Shows the home.
    SelectHome,
    /// Shows the rooms of one space.
    SelectSpace(RoomId),
    /// Opens or closes the children of a space in the bar.
    ToggleExpand(RoomId),
    /// Shows every room on the home, or only the rooms outside the spaces; shows the home.
    ToggleShowAll,
    /// Opens the context menu of the Home button (`None`) or of a space, at a position.
    OpenMenu(Option<RoomId>, Point),
    /// Closes the context menu.
    CloseMenu,
    /// Marks every unread room of the home (`None`) or of a space as read.
    MarkAllRead(Option<RoomId>),
    /// Moves a top-level space to the index among the top-level spaces (menu entries).
    Move(RoomId, usize),
    /// A drag of a top-level space starts (the pointer moved past the threshold).
    DragStart(RoomId),
    /// The pointer of the drag is over the slot: the insertion index among the top-level spaces.
    DragOver(usize),
    /// The drag is released: the space moves to the slot it hovers.
    DragDrop,
    /// The drag is cancelled (the pointer left the window).
    DragCancel,
    /// A message of the explore list (scroll, measures).
    List(virtual_list::Message),
    /// A message of the bar's virtual list (scroll, measures).
    BarList(virtual_list::Message),
    /// Opens the explore page of a space.
    Explore(RoomId),
    /// Closes the explore page.
    CloseExplore,
    /// Joins a room of the explored hierarchy.
    Join(RoomId),
    /// Opens a joined room.
    View(RoomId),
    /// Asks to leave a space: the confirmation comes first.
    Leave(RoomId),
    /// Confirms the leave that waits (sends it).
    ConfirmLeave,
    /// Cancels the leave that waits.
    CancelLeave,
    /// Opens the settings of a space.
    Settings(RoomId),
    /// Asks the core for the next page of the explored hierarchy.
    LoadMore,
    /// Removes a room from the explored space.
    RemoveChild(RoomId),
    /// Opens the picker of the rooms to add to the explored space.
    AddExisting,
    /// Filters the picker by name.
    AddFilter(String),
    /// Ticks or unticks a room of the picker.
    AddToggle(RoomId),
    /// Adds the ticked rooms to the explored space.
    AddConfirm,
    /// Closes the picker. Nothing happens while adds are waiting.
    AddCancel,
    /// Opens the form to create a space (the explore page closes).
    OpenCreateSpace,
    /// Changes the name of the new space.
    CreateName(String),
    /// Changes the description of the new space.
    CreateTopic(String),
    /// Chooses the access of the new space.
    CreateAccess(RoomAccess),
    /// Changes the address (the local part of the alias) of the new space.
    CreateAlias(String),
    /// Changes the name of one of the first rooms (by its index).
    CreateRoom(usize, String),
    /// Goes to the next step of the form, when the step is complete.
    CreateNext,
    /// Goes back to the previous step of the form.
    CreateBack,
    /// Creates the space of the form (sends it). Only on the last step.
    CreateConfirm,
    /// Closes the form. Nothing happens while the creation waits.
    CreateCancel,
}

/// What the screen asks the app to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Intent {
    /// Starts the explore page of a space: the app subscribes to its `SpaceChildren` list and
    /// feeds [`State::on_children`] with it.
    Explore(RoomId),
    /// Leaves the explore page: the app drops the subscription.
    CloseExplore,
    /// Opens a joined room.
    OpenRoom(RoomId),
    /// Opens the settings of a space.
    OpenSettings(RoomId),
    /// Opens the picker of the rooms to add to the space: the app gives it the joined rooms
    /// (see [`State::open_add_existing`]).
    AddExisting(RoomId),
    /// An action failed and the user should know: the app shows this text as an error toast.
    Error(String),
}

impl State {
    /// Applies a diff of the joined spaces. When the space shown is no longer joined, the core
    /// goes back to the home; when the explored space is no longer joined, the explore page
    /// closes. A diff that does not apply empties the list, and then only the home check runs:
    /// the explore page stays open, since the next diff is a reset.
    pub fn on_spaces(&mut self, diff: ListDiff<SpaceSummary>) {
        if !self.setting_asked {
            self.setting_asked = true;
            self.outbox.push(Command::Settings(SettingsCmd::Get {
                request: RequestId::next(),
                key: ALL_ROOMS_IN_HOME.key.to_owned(),
                level: SettingLevel::Account,
            }));
        }
        let applied = match diff.apply(&mut self.spaces) {
            Ok(()) => true,
            Err(error) => {
                tracing::warn!(%error, "space list diff did not apply");
                self.spaces.clear();
                false
            }
        };
        let known = &self.spaces;
        self.expanded
            .retain(|id| known.iter().any(|space| &space.id == id));
        self.settle_root_order(true);
        self.refresh_rows();
        if self
            .confirm_leave
            .as_ref()
            .is_some_and(|space| !self.index.contains_key(space))
        {
            self.confirm_leave = None;
        }
        let explored_gone = applied
            && self
                .explored
                .as_ref()
                .is_some_and(|explored| !self.index.contains_key(&explored.space));
        if explored_gone {
            self.close_explore();
        }
        let gone = matches!(
            &self.scope,
            SpaceScope::Space(space) if !self.index.contains_key(space)
        );
        if gone {
            let home = self.home_scope();
            self.set_scope(home);
        }
        self.select_created();
    }

    /// Applies a diff of the hierarchy of `space`. A diff for another space is ignored: the
    /// subscription of the page can outlive the page for a moment.
    pub fn on_children(&mut self, space: &RoomId, diff: ListDiff<SpaceChild>) {
        let Some(explored) = self.explored.as_mut() else {
            return;
        };
        if &explored.space != space {
            return;
        }
        // A rejected diff leaves the list as it was (see `virtual_list::State::apply_diff`).
        explored.list.apply_diff(diff);
        explored.loaded = true;
        if explored.permissions_failed {
            let request = RequestId::next();
            explored.permissions_failed = false;
            explored.permissions = Some(request);
            self.outbox.push(Command::Rooms(RoomsCmd::GetPermissions {
                request,
                room: space.clone(),
            }));
        }
    }

    /// Applies a core event: the pagination of the explored hierarchy, and the answers of the
    /// join, leave, remove and add requests. A failed join is shown on its row, a failed leave
    /// under the bar, a failed remove on its row, a failed add in the picker.
    pub fn on_event(&mut self, event: &Event) {
        match event {
            // Page events carry no generation, so one sent by the subscription of an older
            // generation can land here after a refresh. The next page event of the new
            // subscription overwrites it: the footer is briefly stale, never wrong for long.
            Event::Rooms(RoomsEvt::SpaceChildrenPage { space, page }) => {
                if let Some(explored) = self
                    .explored
                    .as_mut()
                    .filter(|explored| &explored.space == space)
                {
                    explored.page = Some(page.clone());
                }
            }
            Event::Settings(
                SettingsEvt::Value {
                    key,
                    level: SettingLevel::Account,
                    value,
                    ..
                }
                | SettingsEvt::Changed {
                    key,
                    level: SettingLevel::Account,
                    value,
                },
            ) if key == ALL_ROOMS_IN_HOME.key => {
                self.show_all_confirmed = ALL_ROOMS_IN_HOME.read(value.as_ref());
                self.refresh_show_all();
            }
            Event::Settings(SettingsEvt::Done { request }) => {
                self.settle_show_all(request);
            }
            Event::Rooms(RoomsEvt::Joined { request, .. }) => {
                if let Some(Pending::Join(room)) = self.pending.remove(request) {
                    self.join_failed.remove(&room);
                }
            }
            Event::Rooms(RoomsEvt::ActionDone { request }) => {
                if self.add_answered(request, true) {
                    return;
                }
                if let Some(Pending::RemoveChild(_)) = self.pending.remove(request) {
                    self.refresh_explored();
                }
            }
            Event::Rooms(RoomsEvt::SpaceMoved { request }) => {
                if let Some(Pending::Move(_)) = self.pending.remove(request) {
                    // The core's list is the order from now on: a space that joined meanwhile is
                    // in it, and the indices sent to the next move match it.
                    self.root_order = None;
                    self.refresh_rows();
                }
            }
            Event::Rooms(RoomsEvt::SpaceRoomFailed { request, name, .. }) => {
                if self.creating.as_ref() == Some(request) {
                    self.failed_rooms.push(name.clone());
                }
            }
            Event::Rooms(RoomsEvt::RoomCreated { request, room }) => {
                if self.creating.as_ref() == Some(request) {
                    self.creating = None;
                    self.create = None;
                    // The space is created and opened; the first rooms that failed are said once.
                    let failed = std::mem::take(&mut self.failed_rooms);
                    if !failed.is_empty() {
                        let names = failed.join(", ");
                        self.intents.push(Intent::Error(t!(
                            "w11-space-rooms-failed",
                            names = names.as_str()
                        )));
                    }
                    self.select_when_joined = Some(room.clone());
                    self.select_created();
                }
            }
            Event::Rooms(RoomsEvt::Permissions {
                request,
                permissions,
            }) => {
                if let Some(explored) = self
                    .explored
                    .as_mut()
                    .filter(|explored| explored.permissions == Some(*request))
                    .filter(|explored| explored.space == permissions.room)
                {
                    explored.permissions = None;
                    explored.can_manage = reaches_child_level(permissions);
                }
            }
            Event::Error {
                request: Some(request),
                kind,
                ..
            } => {
                if let Some(explored) = self
                    .explored
                    .as_mut()
                    .filter(|explored| explored.permissions == Some(*request))
                {
                    // The levels stay unknown: the page keeps its changes hidden until the next
                    // hierarchy diff reads them again.
                    explored.permissions = None;
                    explored.permissions_failed = true;
                    return;
                }
                if self.settle_show_all(request) {
                    return;
                }
                if self.creating.as_ref() == Some(request) {
                    self.creating = None;
                    match self.create.as_mut() {
                        // The failure is most likely in the details (the name, the address):
                        // the form goes back to them.
                        Some(create) => {
                            create.failed = true;
                            create.step = Step::Details;
                        }
                        None => tracing::warn!(?kind, "space creation failed, no form open"),
                    }
                    return;
                }
                if self.add_answered(request, false) {
                    return;
                }
                match self.pending.remove(request) {
                    Some(Pending::Join(room)) => {
                        self.join_failed.insert(room);
                    }
                    Some(Pending::Leave(_)) => self.leave_failed = true,
                    Some(Pending::RemoveChild(room)) => {
                        self.remove_failed.insert(room);
                    }
                    Some(Pending::Move(_)) => {
                        // The core refused the move: the bar goes back to the core's order.
                        tracing::warn!("space move refused, order reverted");
                        self.root_order = None;
                        self.refresh_rows();
                        self.intents
                            .push(Intent::Error(t!("w11-space-move-failed")));
                    }
                    Some(Pending::MarkAll) => {
                        self.intents
                            .push(Intent::Error(t!("w10-spaces-mark-all-failed")));
                    }
                    None => {}
                }
            }
            _ => {}
        }
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        // Scrolling and dragging are passive: they keep the menu and the failure line.
        let passive = matches!(
            message,
            Message::List(_)
                | Message::BarList(_)
                | Message::DragStart(_)
                | Message::DragOver(_)
                | Message::DragCancel
        );
        if !passive && !matches!(message, Message::OpenMenu(..)) {
            self.menu = None;
        }
        if !passive {
            self.leave_failed = false;
        }
        if matches!(
            message,
            Message::SelectHome
                | Message::SelectSpace(_)
                | Message::Explore(_)
                | Message::OpenCreateSpace
        ) {
            self.select_when_joined = None;
        }
        match message {
            Message::SelectHome => {
                let home = self.home_scope();
                self.set_scope(home);
            }
            Message::SelectSpace(space) => self.set_scope(SpaceScope::Space(space)),
            Message::ToggleExpand(space) => {
                if !self.expanded.remove(&space) {
                    self.expanded.insert(space);
                }
                self.refresh_rows();
            }
            Message::ToggleShowAll => self.toggle_show_all(),
            Message::OpenMenu(target, at) => self.menu = Some(OpenMenu { target, at }),
            Message::CloseMenu => {}
            Message::MarkAllRead(space) => self.mark_all_read(space),
            Message::Move(space, to) => self.move_root(space, to),
            Message::DragStart(space) => self.drag_start(space),
            Message::DragOver(slot) => self.drag_over(slot),
            Message::DragDrop => self.drag_drop(),
            Message::DragCancel => self.drag = None,
            Message::List(list) => return self.scroll_list(list),
            Message::BarList(list) => return self.bar_list.update(list).map(Message::BarList),
            Message::Explore(space) => self.explore(space),
            Message::CloseExplore => {
                self.create = None;
                self.close_explore();
            }
            Message::Join(room) => self.join(room),
            Message::View(room) => self.intents.push(Intent::OpenRoom(room)),
            Message::Leave(room) => self.confirm_leave = Some(room),
            Message::ConfirmLeave => {
                if let Some(space) = self.confirm_leave.take() {
                    self.leave(space);
                }
            }
            Message::CancelLeave => self.confirm_leave = None,
            Message::Settings(space) => self.intents.push(Intent::OpenSettings(space)),
            Message::LoadMore => self.load_more(),
            Message::RemoveChild(room) => self.remove_child(room),
            Message::AddExisting => {
                if let Some(space) = self.explored().cloned().filter(|_| self.can_manage()) {
                    self.intents.push(Intent::AddExisting(space));
                }
            }
            Message::AddFilter(filter) => {
                if let Some(adding) = self.adding.as_mut() {
                    adding.filter = filter;
                    adding.refilter();
                }
            }
            Message::AddToggle(room) => self.toggle_add(room),
            Message::AddConfirm => self.confirm_add(),
            Message::AddCancel => self.cancel_add(),
            Message::OpenCreateSpace => self.open_create(),
            Message::CreateName(name) => {
                let server = self.own_server.clone();
                self.edit_create(|create| {
                    create.name = name;
                    if !create.alias_edited {
                        create.alias = address(&address_from_name(&create.name), server.as_deref());
                    }
                });
            }
            Message::CreateTopic(topic) => self.edit_create(|create| create.topic = topic),
            Message::CreateAccess(access) => self.edit_create(|create| create.access = access),
            Message::CreateAlias(alias) => self.edit_create(|create| {
                create.alias = alias;
                create.alias_edited = true;
            }),
            Message::CreateRoom(index, name) => {
                self.edit_create(|create| {
                    if let Some(room) = create.rooms.get_mut(index) {
                        *room = name;
                    }
                });
            }
            Message::CreateNext => self.next_create(),
            Message::CreateBack => self.back_create(),
            Message::CreateConfirm => self.confirm_create(),
            Message::CreateCancel => self.cancel_create(),
        }
        Task::none()
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes what the screen asks the app to do.
    pub fn take_intents(&mut self) -> Vec<Intent> {
        std::mem::take(&mut self.intents)
    }

    /// Forgets everything: the spaces, the explore page, the menu and the pending requests.
    /// The scope goes back to the default home. The app drops the subscriptions with it.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The scope the core shows.
    pub fn scope(&self) -> &SpaceScope {
        &self.scope
    }

    /// The joined spaces, in the core's order.
    pub fn spaces(&self) -> &[SpaceSummary] {
        &self.spaces
    }

    /// The space of the explore page, when the page is open.
    pub fn explored(&self) -> Option<&RoomId> {
        self.explored.as_ref().map(|explored| &explored.space)
    }

    /// The space of the explore page and the generation of its hierarchy, when the page is open.
    /// The app's hierarchy subscription is keyed by both: a new generation restarts it.
    pub fn explored_key(&self) -> Option<(&RoomId, u64)> {
        self.explored
            .as_ref()
            .map(|explored| (&explored.space, self.generation))
    }

    /// Opens the picker of the rooms to add to the explored space, with the rooms of `rooms`
    /// that are not in the space yet (the space itself and its current children left out).
    /// Nothing happens when no explore page is open.
    ///
    /// The children of the pages not loaded yet are not known here, so their rooms are still
    /// offered: adding one of them again only rewrites its `m.space.child` event.
    pub fn open_add_existing(&mut self, rooms: &[RoomSummary]) {
        let Some(explored) = self.explored.as_ref() else {
            return;
        };
        let mut candidates: Vec<Candidate> = rooms
            .iter()
            .filter(|room| room.id != explored.space)
            .filter(|room| {
                !explored
                    .list
                    .items()
                    .iter()
                    .any(|child| child.room == room.id)
            })
            .map(|room| Candidate {
                id: room.id.clone(),
                name: room.name.clone(),
                key: room.name.to_lowercase(),
                label: if room.is_space {
                    format!("{} \u{b7} {}", room.name, t!("w6-spaces-space-tag"))
                } else {
                    room.name.clone()
                },
                is_space: room.is_space,
            })
            .collect();
        candidates.sort_by(|a, b| {
            a.key
                .cmp(&b.key)
                .then_with(|| a.id.as_str().cmp(b.id.as_str()))
        });
        let mut adding = AddExisting {
            candidates,
            shown: Vec::new(),
            filter: String::new(),
            selected: HashSet::new(),
            sending: HashMap::new(),
            failed: false,
            added: false,
        };
        adding.refilter();
        self.adding = Some(adding);
    }

    /// Renders the space bar. Same as [`State::view_bar`].
    pub fn view(&self) -> Element<'_, Message> {
        self.view_bar()
    }

    /// Renders the space bar: the Home button, then the spaces as a tree.
    pub fn view_bar(&self) -> Element<'_, Message> {
        bar::view(self)
    }

    /// Whether a page of the main pane is open: the explore page or the create form. The app
    /// shows [`State::view_explore`] in the main pane while it is.
    pub fn main_page_open(&self) -> bool {
        self.explored.is_some() || self.create.is_some()
    }

    /// Renders the page of the main pane: the create form while it is open, else the explore
    /// page of the explored space (an empty element when none is open).
    pub fn view_explore(&self) -> Element<'_, Message> {
        explore::view(self)
    }

    /// The scope of the home, with the current choice for the spaces' rooms.
    fn home_scope(&self) -> SpaceScope {
        SpaceScope::Home {
            show_all_rooms: self.show_all_rooms,
        }
    }

    /// Flips the show-all choice and writes it to the account setting. The choice shown changes
    /// at once (see [`State::refresh_show_all`]); a refused write brings the confirmed value back.
    fn toggle_show_all(&mut self) {
        let request = RequestId::next();
        let show = !self.show_all_rooms;
        self.show_all_writes.push((request, show));
        self.refresh_show_all();
        self.outbox.push(Command::Settings(SettingsCmd::Set {
            request,
            key: ALL_ROOMS_IN_HOME.key.to_owned(),
            level: SettingLevel::Account,
            value: serde_json::json!(show),
        }));
    }

    /// Sets the show-all choice shown: the last pending write when there is one, else the value
    /// the server confirmed. When it changes and the home is shown, the home scope is sent again
    /// so that the core shows the new rooms; in a space, the choice waits for the home.
    fn refresh_show_all(&mut self) {
        let show = self
            .show_all_writes
            .last()
            .map_or(self.show_all_confirmed, |(_, value)| *value);
        if self.show_all_rooms == show {
            return;
        }
        self.show_all_rooms = show;
        if matches!(self.scope, SpaceScope::Home { .. }) {
            let home = self.home_scope();
            self.set_scope(home);
        }
    }

    /// Drops the write `request` once it is answered (done or refused), and shows the choice that
    /// is then effective. Returns `false` when `request` is not a write of the choice.
    fn settle_show_all(&mut self, request: &RequestId) -> bool {
        let before = self.show_all_writes.len();
        self.show_all_writes.retain(|(write, _)| write != request);
        let settled = self.show_all_writes.len() != before;
        if settled {
            self.refresh_show_all();
        }
        settled
    }

    /// Sends the scope to the core, unless it is the one shown already.
    fn set_scope(&mut self, scope: SpaceScope) {
        if self.scope == scope {
            return;
        }
        self.outbox.push(Command::Rooms(RoomsCmd::SetSpaceScope {
            scope: scope.clone(),
        }));
        self.scope = scope;
    }

    /// Marks the unread rooms of the home (`None`, all rooms whatever "Show all rooms" says) or of
    /// a space as read. The core answers with an action done or an error.
    fn mark_all_read(&mut self, space: Option<RoomId>) {
        // A run is still waiting for its answer: a second click would mark the same rooms twice.
        if self
            .pending
            .values()
            .any(|pending| matches!(pending, Pending::MarkAll))
        {
            return;
        }
        let scope = match space {
            Some(space) => SpaceScope::Space(space),
            None => SpaceScope::Home {
                show_all_rooms: true,
            },
        };
        let request = RequestId::next();
        self.pending.insert(request, Pending::MarkAll);
        self.outbox.push(Command::Rooms(RoomsCmd::MarkAllRead {
            request,
            scope,
            private: self.private_receipts,
        }));
    }

    /// Opens the explore page of `space`. The same space again changes nothing: its
    /// subscription is already running.
    fn explore(&mut self, space: RoomId) {
        if self
            .explored
            .as_ref()
            .is_some_and(|explored| explored.space == space)
        {
            return;
        }
        let request = RequestId::next();
        self.explored = Some(Explored {
            space: space.clone(),
            list: ListState::new(Vec::new()),
            loaded: false,
            page: None,
            permissions: Some(request),
            permissions_failed: false,
            can_manage: false,
        });
        self.adding = None;
        self.create = None;
        self.remove_failed.clear();
        self.outbox.push(Command::Rooms(RoomsCmd::GetPermissions {
            request,
            room: space.clone(),
        }));
        self.intents.push(Intent::Explore(space));
    }

    /// Whether our power level reaches the one that adds and removes children of the explored
    /// space. `false` when no page is open, or while our levels are not read.
    fn can_manage(&self) -> bool {
        self.explored
            .as_ref()
            .is_some_and(|explored| explored.can_manage)
    }

    /// Closes the explore page, if one is open. The picker goes with it.
    fn close_explore(&mut self) {
        self.adding = None;
        if self.explored.take().is_some() {
            self.intents.push(Intent::CloseExplore);
        }
    }

    /// Empties the explored hierarchy and bumps the generation, so that the app restarts the
    /// subscription and the list is read again from the first page.
    fn refresh_explored(&mut self) {
        self.generation += 1;
        if let Some(explored) = self.explored.as_mut() {
            explored.list = ListState::new(Vec::new());
            explored.loaded = false;
            explored.page = None;
        }
    }

    /// Asks the core to remove `room` from the explored space. Nothing happens while the removal
    /// of that room is still running.
    fn remove_child(&mut self, room: RoomId) {
        if !self.can_manage() {
            return;
        }
        let Some(space) = self.explored().cloned() else {
            return;
        };
        if self.removing(&room) {
            return;
        }
        let request = RequestId::next();
        self.remove_failed.remove(&room);
        self.pending
            .insert(request, Pending::RemoveChild(room.clone()));
        self.outbox.push(Command::Rooms(RoomsCmd::RemoveSpaceChild {
            request,
            space,
            child: room,
        }));
    }

    /// Whether a removal of `room` is waiting for its answer.
    fn removing(&self, room: &RoomId) -> bool {
        self.pending
            .values()
            .any(|pending| matches!(pending, Pending::RemoveChild(removing) if removing == room))
    }

    /// Ticks or unticks a room of the picker. Nothing changes while adds are waiting.
    fn toggle_add(&mut self, room: RoomId) {
        let Some(adding) = self.adding.as_mut() else {
            return;
        };
        if !adding.sending.is_empty()
            || !adding
                .candidates
                .iter()
                .any(|candidate| candidate.id == room)
        {
            return;
        }
        if !adding.selected.remove(&room) {
            adding.selected.insert(room);
        }
    }

    /// Sends one add per ticked room, in the order of their IDs. Nothing happens while adds are
    /// waiting, or when no room is ticked.
    fn confirm_add(&mut self) {
        let Some(space) = self.explored().cloned() else {
            return;
        };
        let Some(adding) = self.adding.as_mut() else {
            return;
        };
        if !adding.sending.is_empty() || adding.selected.is_empty() {
            return;
        }
        let mut rooms: Vec<RoomId> = adding.selected.iter().cloned().collect();
        rooms.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        adding.failed = false;
        adding.added = false;
        for room in rooms {
            let request = RequestId::next();
            adding.sending.insert(request, room.clone());
            self.outbox.push(Command::Rooms(RoomsCmd::AddSpaceChild {
                request,
                space: space.clone(),
                child: room,
                suggested: false,
            }));
        }
    }

    /// Closes the picker, unless adds are waiting: their answers come to the picker.
    fn cancel_add(&mut self) {
        if self
            .adding
            .as_ref()
            .is_some_and(|adding| adding.sending.is_empty())
        {
            self.adding = None;
        }
    }

    /// Opens the form to create a space. The explore page closes: both share the main pane.
    /// Nothing happens while a creation waits, so the form is never open with a request in
    /// flight that it does not own.
    fn open_create(&mut self) {
        if self.creating.is_some() {
            return;
        }
        self.close_explore();
        self.create = Some(CreateSpace::default());
    }

    /// Applies an edit of the form. Nothing changes while a creation waits.
    fn edit_create(&mut self, edit: impl FnOnce(&mut CreateSpace)) {
        if self.creating.is_some() {
            return;
        }
        if let Some(create) = self.create.as_mut() {
            edit(create);
        }
    }

    /// Closes the form, unless a creation waits: the form stays until its answer.
    fn cancel_create(&mut self) {
        if self.creating.is_none() {
            self.create = None;
        }
    }

    /// Whether the create form is open.
    pub fn create_open(&self) -> bool {
        self.create.is_some()
    }

    /// Closes the create form for the Escape key. Returns `false` when no form was open, or
    /// when it stays open because a creation waits.
    pub fn close_create(&mut self) -> bool {
        if self.create.is_none() || self.creating.is_some() {
            return false;
        }
        self.create = None;
        true
    }

    /// Sets whether "Mark all as read" sends private read receipts (true) or public ones (false).
    /// The app calls it with the ghost-adjusted receipt setting, as for the room list.
    pub fn set_private_receipts(&mut self, on: bool) {
        self.private_receipts = on;
    }

    /// Whether "Mark all as read" sends private read receipts.
    #[cfg(test)]
    pub fn private_receipts(&self) -> bool {
        self.private_receipts
    }

    /// Keeps the server of the own user ID, for the address of a new public space. Called at
    /// login, with `None` when there is no user.
    pub fn set_own_user(&mut self, user: Option<&UserId>) {
        self.own_server = user.and_then(|user| server_name(&RoomId::from(user.as_str())));
    }

    /// Goes to the next step of the form, when the step is complete. Nothing happens while a
    /// creation waits.
    fn next_create(&mut self) {
        if self.creating.is_some() {
            return;
        }
        let Some(create) = self.create.as_mut() else {
            return;
        };
        match create.step {
            Step::Access => create.step = Step::Details,
            Step::Details if create.details_valid() => create.step = Step::Rooms,
            Step::Details | Step::Rooms => {}
        }
    }

    /// Goes back to the previous step of the form. Nothing happens while a creation waits.
    fn back_create(&mut self) {
        if self.creating.is_some() {
            return;
        }
        if let Some(create) = self.create.as_mut() {
            create.step = match create.step {
                Step::Access | Step::Details => Step::Access,
                Step::Rooms => Step::Details,
            };
        }
    }

    /// Sends the form from its last step: the name, the description and the address trimmed
    /// (none when empty; the address only for a public space), and the first rooms with a name.
    /// Nothing happens while a creation waits, or when the form is not complete.
    fn confirm_create(&mut self) {
        let Some(create) = self.create.as_ref() else {
            return;
        };
        if self.creating.is_some() || create.step != Step::Rooms || !create.details_valid() {
            return;
        }
        let name = create.name.trim().to_owned();
        let topic = Some(create.topic.trim().to_owned()).filter(|topic| !topic.is_empty());
        let access = create.access;
        let alias = Some(address_local(&create.alias).to_owned())
            .filter(|alias| !alias.is_empty() && access == RoomAccess::Public);
        let rooms = create
            .rooms
            .iter()
            .map(|room| room.trim().to_owned())
            .filter(|room| !room.is_empty())
            .collect();
        let request = RequestId::next();
        self.creating = Some(request);
        self.failed_rooms.clear();
        if let Some(create) = self.create.as_mut() {
            create.failed = false;
        }
        self.outbox.push(Command::Rooms(RoomsCmd::CreateSpace {
            request,
            name,
            topic,
            access,
            alias,
            rooms,
        }));
    }

    /// Selects the space just created once it is in the list: the scope goes to it and its
    /// explore page opens. Nothing happens before that.
    fn select_created(&mut self) {
        let Some(room) = self
            .select_when_joined
            .clone()
            .filter(|room| self.index.contains_key(room))
        else {
            return;
        };
        self.select_when_joined = None;
        self.set_scope(SpaceScope::Space(room.clone()));
        self.explore(room);
    }

    /// Applies the answer of an add request. Returns `false` when `request` is not an add of the
    /// picker. A success unticks the room and drops it from the candidates; a failure keeps it
    /// ticked. When the last answer of the batch arrives, the picker closes if nothing failed,
    /// and the hierarchy is refreshed if something was added.
    fn add_answered(&mut self, request: &RequestId, added: bool) -> bool {
        let Some(adding) = self.adding.as_mut() else {
            return false;
        };
        let Some(room) = adding.sending.remove(request) else {
            return false;
        };
        if added {
            adding.selected.remove(&room);
            adding.candidates.retain(|candidate| candidate.id != room);
            adding.refilter();
            adding.added = true;
        } else {
            adding.failed = true;
        }
        if !adding.sending.is_empty() {
            return true;
        }
        let failed = adding.failed;
        let any_added = adding.added;
        if !failed {
            self.adding = None;
        }
        if any_added {
            self.refresh_explored();
        }
        true
    }

    /// What the foot of the list shows, from the pagination of the explored hierarchy.
    fn footer(&self) -> Footer {
        let Some(explored) = self.explored.as_ref() else {
            return Footer::Nothing;
        };
        match &explored.page {
            Some(HierarchyPage::Loading) => Footer::Loading,
            Some(HierarchyPage::Idle) => Footer::LoadMore,
            Some(HierarchyPage::End) => Footer::Nothing,
            Some(HierarchyPage::Failed(_)) => Footer::Failed,
            None if !explored.list.items().is_empty() => Footer::LoadMore,
            None => Footer::Nothing,
        }
    }

    /// Asks the core to join `room`, through the server of the explored space. Nothing happens
    /// while the join of that room is still running.
    fn join(&mut self, room: RoomId) {
        if self.joining(&room) {
            return;
        }
        let via = self
            .explored
            .as_ref()
            .and_then(|explored| server_name(&explored.space))
            .into_iter()
            .collect();
        let request = RequestId::next();
        self.join_failed.remove(&room);
        self.pending.insert(request, Pending::Join(room.clone()));
        self.outbox.push(Command::Rooms(RoomsCmd::JoinRoom {
            request,
            target: room.as_str().to_owned(),
            via,
        }));
    }

    /// Recomputes the cached rows of the bar and the index of the spaces. Called when the spaces
    /// or the expanded ones change.
    fn refresh_rows(&mut self) {
        let root_order = self.root_order.as_deref().unwrap_or(&[]);
        // Top-level rows are numbered from 0; a child row carries the place of its top-level row.
        let mut roots = 0;
        let mut place = 0;
        self.rows = bar::rows(&self.spaces, &self.expanded, root_order)
            .iter()
            .map(|row| {
                if row.depth == 0 {
                    place = roots;
                    roots += 1;
                }
                Shown {
                    id: row.space.id.clone(),
                    depth: row.depth,
                    expandable: row.expandable,
                    expanded: row.expanded,
                    place,
                }
            })
            .collect();
        self.bar_list.apply_diff(ListDiff::Reset(self.rows.clone()));
        self.index = self
            .spaces
            .iter()
            .enumerate()
            .map(|(at, space)| (space.id.clone(), at))
            .collect();
    }

    /// Asks the core to leave a space (after its confirmation).
    fn leave(&mut self, space: RoomId) {
        let request = RequestId::next();
        self.leave_failed = false;
        self.pending.insert(request, Pending::Leave(space.clone()));
        self.outbox.push(Command::Rooms(RoomsCmd::Leave {
            request,
            room: space,
        }));
    }

    /// Asks the core for the next page of the explored hierarchy.
    fn load_more(&mut self) {
        if let Some(explored) = &self.explored {
            self.outbox
                .push(Command::Rooms(RoomsCmd::LoadMoreSpaceChildren {
                    space: explored.space.clone(),
                }));
        }
    }

    /// Whether a join of `room` is waiting for its answer.
    fn joining(&self, room: &RoomId) -> bool {
        self.pending
            .values()
            .any(|pending| matches!(pending, Pending::Join(joining) if joining == room))
    }

    /// Whether the last join of `room` failed.
    fn join_failed(&self, room: &RoomId) -> bool {
        self.join_failed.contains(room)
    }

    /// Whether the room is joined, as the hierarchy says.
    fn joined(child: &SpaceChild) -> bool {
        child.membership == Some(Membership::Joined)
    }

    /// The children of the explored hierarchy to show: the space itself is left out.
    fn visible_children(&self) -> Vec<&SpaceChild> {
        let Some(explored) = &self.explored else {
            return Vec::new();
        };
        explored
            .list
            .items()
            .iter()
            .filter(|child| child.room != explored.space)
            .collect()
    }

    /// Passes a message of the explore list to the list, and maps its task back.
    fn scroll_list(&mut self, message: virtual_list::Message) -> Task<Message> {
        match self.explored.as_mut() {
            Some(explored) => explored.list.update(message).map(Message::List),
            None => Task::none(),
        }
    }

    /// The top-level spaces in the order the bar shows them: the order being shown while a move
    /// is pending, else the core's.
    fn root_ids(&self) -> Vec<RoomId> {
        match &self.root_order {
            Some(order) => order.clone(),
            None => self.core_root_ids(),
        }
    }

    /// The top-level spaces in the core's order, as the bar lays them out.
    fn core_root_ids(&self) -> Vec<RoomId> {
        bar::rows(&self.spaces, &HashSet::new(), &[])
            .iter()
            .filter(|row| row.depth == 0)
            .map(|row| row.space.id.clone())
            .collect()
    }

    /// Whether a move waits for the core's answer.
    fn moving(&self) -> bool {
        self.pending
            .values()
            .any(|pending| matches!(pending, Pending::Move(_)))
    }

    /// Drops the displayed order once the core shows it, or once the list changed with no move
    /// waiting: the core's order is the one to show then. While a move waits and the list has not
    /// changed yet, the displayed order stays.
    fn settle_root_order(&mut self, list_changed: bool) {
        let Some(order) = self.root_order.as_ref() else {
            return;
        };
        let settled = *order == self.core_root_ids() || (list_changed && !self.moving());
        if settled {
            self.root_order = None;
            self.refresh_rows();
        }
    }

    /// Moves the top-level space `space` to the index `to` among the top-level spaces, and shows
    /// the new order until the core confirms it. Nothing happens while a move waits, when the
    /// space is not top-level, or when it stays where it is.
    fn move_root(&mut self, space: RoomId, to: usize) {
        if self.moving() {
            return;
        }
        let mut order = self.root_ids();
        let Some(from) = order.iter().position(|id| id == &space) else {
            return;
        };
        let to = to.min(order.len() - 1);
        if to == from {
            return;
        }
        let id = order.remove(from);
        order.insert(to, id);
        let request = RequestId::next();
        self.root_order = Some(order);
        self.refresh_rows();
        self.pending.insert(request, Pending::Move(space.clone()));
        self.outbox
            .push(Command::Rooms(RoomsCmd::MoveSpace { request, space, to }));
    }

    /// Starts a drag of the top-level space `space`, its slot at its own place. Nothing happens
    /// while a move waits, or when the space is not top-level.
    fn drag_start(&mut self, space: RoomId) {
        // The row may send its start again before the view shows the drag: the first one stands.
        if self.moving() || self.drag.as_ref().is_some_and(|drag| drag.space == space) {
            return;
        }
        let Some(at) = self.root_ids().iter().position(|id| id == &space) else {
            return;
        };
        self.drag = Some(Drag { space, slot: at });
    }

    /// Moves the slot of the drag to the one the pointer is over.
    fn drag_over(&mut self, slot: usize) {
        if let Some(drag) = self.drag.as_mut() {
            drag.slot = slot;
        }
    }

    /// Ends the drag: the space moves to the slot it hovers (see [`drag::target`]).
    fn drag_drop(&mut self) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        let order = self.root_ids();
        let Some(from) = order.iter().position(|id| id == &drag.space) else {
            return;
        };
        self.move_root(drag.space, drag::target(from, drag.slot));
    }

    /// The slot a drop would move the dragged space to, when that is a move: the bar shows a
    /// line there. `None` without a drag, or when the drop keeps the space in its place.
    fn drop_slot(&self) -> Option<usize> {
        let drag = self.drag.as_ref()?;
        let order = self.root_ids();
        let from = order.iter().position(|id| id == &drag.space)?;
        (drag::target(from, drag.slot) != from).then_some(drag.slot)
    }
}

/// The server name of a room or space ID (`!id:server` gives `server`).
fn server_name(id: &RoomId) -> Option<String> {
    id.as_str()
        .split_once(':')
        .map(|(_, server)| server.to_owned())
}

/// The address of a public space as shown: `#local:server`, or `#local` when the server is not
/// known. Empty while there is no local part.
fn address(local: &str, server: Option<&str>) -> String {
    match (local.is_empty(), server) {
        (true, _) => String::new(),
        (false, Some(server)) => format!("#{local}:{server}"),
        (false, None) => format!("#{local}"),
    }
}

/// The local part of an address as typed: the `#` and everything from the first `:` (the
/// server) are dropped.
fn address_local(address: &str) -> &str {
    let address = address.trim().trim_start_matches('#');
    address
        .split_once(':')
        .map_or(address, |(local, _)| local)
        .trim()
}

/// The local part a name suggests: lowercase, spaces become `-`, and only `a-z`, `0-9`, `.`,
/// `_`, `=` and `-` are kept.
fn address_from_name(name: &str) -> String {
    name.trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            c if c.is_whitespace() => Some('-'),
            'a'..='z' | '0'..='9' | '.' | '_' | '=' | '-' => Some(c),
            _ => None,
        })
        .collect()
}

/// Whether our level in the room of `permissions` reaches the level that sends `m.space.child`
/// events, which add and remove the children of a space. The level is the room's own when it
/// sets one, else the default for state events.
fn reaches_child_level(permissions: &Permissions) -> bool {
    let level = permissions
        .events
        .iter()
        .find(|event| event.event_type == "m.space.child")
        .map_or(permissions.defaults.state_default, |event| event.level);
    permissions.own_level >= level
}

#[cfg(test)]
mod tests {
    use lattice_core::api::{Area, ErrorKind};

    use super::*;

    fn space(id: &str, parents: &[&str]) -> SpaceSummary {
        SpaceSummary {
            id: RoomId::from(id),
            name: id.to_owned(),
            avatar: None,
            topic: None,
            parents: parents.iter().map(|parent| RoomId::from(*parent)).collect(),
            children_count: 0,
            unread_count: 0,
            highlight_count: 0,
            order: None,
        }
    }

    fn child(id: &str, is_space: bool) -> SpaceChild {
        SpaceChild {
            room: RoomId::from(id),
            name: Some(id.to_owned()),
            topic: None,
            alias: None,
            avatar: None,
            is_space,
            member_count: 0,
            membership: None,
            suggested: false,
            children_count: 0,
        }
    }

    /// The scopes of the `SetSpaceScope` commands in `commands`.
    fn scopes(commands: Vec<Command>) -> Vec<SpaceScope> {
        commands
            .into_iter()
            .filter_map(|command| match command {
                Command::Rooms(RoomsCmd::SetSpaceScope { scope }) => Some(scope),
                _ => None,
            })
            .collect()
    }

    /// A state with the spaces `A` and `B` joined.
    fn joined_state() -> State {
        let mut state = State::default();
        state.on_spaces(ListDiff::Reset(vec![
            space("!a:x", &[]),
            space("!b:x", &[]),
        ]));
        state
    }

    fn join_request(commands: &[Command]) -> Option<RequestId> {
        commands.iter().find_map(|command| match command {
            Command::Rooms(RoomsCmd::JoinRoom { request, .. }) => Some(*request),
            _ => None,
        })
    }

    #[test]
    fn mark_all_read_queues_command_with_scope_and_privacy() {
        let mut state = joined_state();
        state.set_private_receipts(true);
        let _ = state.update(Message::MarkAllRead(None));
        let commands = state.take_outbox();
        let request = mark_all_request(&commands);
        let mut marks = marks_of(commands);
        // The run is answered: the next click starts another one.
        state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request }));
        let _ = state.update(Message::MarkAllRead(Some(RoomId::from("!a:x"))));
        marks.extend(marks_of(state.take_outbox()));
        assert_eq!(
            marks,
            vec![
                (
                    SpaceScope::Home {
                        show_all_rooms: true
                    },
                    true
                ),
                (SpaceScope::Space(RoomId::from("!a:x")), true),
            ]
        );
        // The scope is not changed: marking read does not navigate.
        assert_eq!(
            state.scope(),
            &SpaceScope::Home {
                show_all_rooms: false
            }
        );
    }

    /// The request of the first "mark all as read" command.
    fn mark_all_request(commands: &[Command]) -> RequestId {
        commands
            .iter()
            .find_map(|command| match command {
                Command::Rooms(RoomsCmd::MarkAllRead { request, .. }) => Some(*request),
                _ => None,
            })
            .expect("a MarkAllRead command")
    }

    /// The scope and privacy of each "mark all as read" command of `commands`.
    fn marks_of(commands: Vec<Command>) -> Vec<(SpaceScope, bool)> {
        commands
            .into_iter()
            .filter_map(|command| match command {
                Command::Rooms(RoomsCmd::MarkAllRead { scope, private, .. }) => {
                    Some((scope, private))
                }
                _ => None,
            })
            .collect()
    }

    /// How many "mark all as read" commands `commands` holds.
    fn mark_all_count(commands: &[Command]) -> usize {
        commands
            .iter()
            .filter(|command| matches!(command, Command::Rooms(RoomsCmd::MarkAllRead { .. })))
            .count()
    }

    #[test]
    fn mark_all_read_failure_is_reported() {
        let mut state = joined_state();
        state.take_outbox();
        let _ = state.update(Message::MarkAllRead(None));
        let request = mark_all_request(&state.take_outbox());
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Forbidden,
        });
        assert_eq!(
            state.take_intents(),
            vec![Intent::Error(t!("w10-spaces-mark-all-failed"))]
        );
    }

    #[test]
    fn mark_all_read_second_click_waits_for_the_run() {
        let mut state = joined_state();
        state.take_outbox();
        let _ = state.update(Message::MarkAllRead(None));
        let _ = state.update(Message::MarkAllRead(Some(RoomId::from("!a:x"))));
        let commands = state.take_outbox();
        assert_eq!(mark_all_count(&commands), 1, "the second click is ignored");
        let request = mark_all_request(&commands);
        // Once the run is answered, the next click starts a new one.
        state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request }));
        let _ = state.update(Message::MarkAllRead(Some(RoomId::from("!a:x"))));
        assert_eq!(mark_all_count(&state.take_outbox()), 1);
    }

    #[test]
    fn select_sends_set_space_scope() {
        let mut state = joined_state();
        let _ = state.update(Message::SelectSpace(RoomId::from("!a:x")));
        assert_eq!(
            scopes(state.take_outbox()),
            vec![SpaceScope::Space(RoomId::from("!a:x"))]
        );
        assert_eq!(state.scope(), &SpaceScope::Space(RoomId::from("!a:x")));
    }

    #[test]
    fn select_same_scope_sends_nothing() {
        let mut state = joined_state();
        let _ = state.update(Message::SelectSpace(RoomId::from("!a:x")));
        let _ = state.update(Message::SelectSpace(RoomId::from("!a:x")));
        assert_eq!(scopes(state.take_outbox()).len(), 1);
        let _ = state.update(Message::SelectHome);
        let _ = state.update(Message::SelectHome);
        assert_eq!(scopes(state.take_outbox()).len(), 1);
    }

    #[test]
    fn show_all_rooms_toggle_sends_home_scope() {
        let mut state = joined_state();
        state.take_outbox();
        let _ = state.update(Message::ToggleShowAll);
        let commands = state.take_outbox();
        assert!(matches!(
            settings_commands(&commands).as_slice(),
            [SettingsCmd::Set { key, value, .. }]
                if key == ALL_ROOMS_IN_HOME.key && value == &serde_json::json!(true)
        ));
        assert_eq!(
            scopes(commands),
            vec![SpaceScope::Home {
                show_all_rooms: true
            }]
        );
        let _ = state.update(Message::ToggleShowAll);
        assert_eq!(
            scopes(state.take_outbox()),
            vec![SpaceScope::Home {
                show_all_rooms: false
            }]
        );
    }

    /// The settings commands in `commands`.
    fn settings_commands(commands: &[Command]) -> Vec<SettingsCmd> {
        commands
            .iter()
            .filter_map(|command| match command {
                Command::Settings(cmd) => Some(cmd.clone()),
                _ => None,
            })
            .collect()
    }

    /// The request of the `SettingsCmd::Set` in `commands`.
    fn set_request(commands: &[Command]) -> RequestId {
        commands
            .iter()
            .find_map(|command| match command {
                Command::Settings(SettingsCmd::Set { request, .. }) => Some(*request),
                _ => None,
            })
            .expect("a Set command")
    }

    /// The answer to a read of the account setting `key`, with `value`.
    fn value_event(key: &str, value: Option<serde_json::Value>) -> Event {
        Event::Settings(SettingsEvt::Value {
            request: RequestId::next(),
            key: key.to_owned(),
            level: SettingLevel::Account,
            value,
        })
    }

    /// The change of the setting `key` at `level` to `value`.
    fn changed_event(key: &str, level: SettingLevel, value: Option<serde_json::Value>) -> Event {
        Event::Settings(SettingsEvt::Changed {
            key: key.to_owned(),
            level,
            value,
        })
    }

    #[test]
    fn start_sends_all_rooms_setting_get() {
        let mut state = State::default();
        state.on_spaces(ListDiff::Reset(Vec::new()));
        let commands = settings_commands(&state.take_outbox());
        assert!(matches!(
            commands.as_slice(),
            [SettingsCmd::Get { key, level: SettingLevel::Account, .. }] if key == ALL_ROOMS_IN_HOME.key
        ));
        // Asked once per session: a later list does not ask again.
        state.on_spaces(ListDiff::Reset(Vec::new()));
        assert!(settings_commands(&state.take_outbox()).is_empty());
    }

    #[test]
    fn setting_value_sets_show_all_and_home_scope() {
        let mut state = joined_state();
        state.take_outbox();
        state.on_event(&value_event(
            ALL_ROOMS_IN_HOME.key,
            Some(serde_json::json!(true)),
        ));
        assert!(state.show_all_rooms);
        assert_eq!(
            scopes(state.take_outbox()),
            vec![SpaceScope::Home {
                show_all_rooms: true
            }]
        );
        // An absent value is the default, false.
        state.on_event(&value_event(ALL_ROOMS_IN_HOME.key, None));
        assert!(!state.show_all_rooms);
        assert_eq!(
            scopes(state.take_outbox()),
            vec![SpaceScope::Home {
                show_all_rooms: false
            }]
        );
        // In a space, the choice is kept for the home and no scope is sent.
        let _ = state.update(Message::SelectSpace(RoomId::from("!a:x")));
        state.take_outbox();
        state.on_event(&value_event(
            ALL_ROOMS_IN_HOME.key,
            Some(serde_json::json!(true)),
        ));
        assert!(state.show_all_rooms);
        assert!(scopes(state.take_outbox()).is_empty());
    }

    #[test]
    fn setting_changed_elsewhere_updates_scope() {
        let mut state = joined_state();
        state.take_outbox();
        state.on_event(&changed_event(
            ALL_ROOMS_IN_HOME.key,
            SettingLevel::Account,
            Some(serde_json::json!(true)),
        ));
        assert!(state.show_all_rooms);
        assert_eq!(
            state.scope(),
            &SpaceScope::Home {
                show_all_rooms: true
            }
        );
        assert_eq!(
            scopes(state.take_outbox()),
            vec![SpaceScope::Home {
                show_all_rooms: true
            }]
        );
        // The same value again changes nothing.
        state.on_event(&changed_event(
            ALL_ROOMS_IN_HOME.key,
            SettingLevel::Account,
            Some(serde_json::json!(true)),
        ));
        assert!(scopes(state.take_outbox()).is_empty());
    }

    #[test]
    fn toggle_writes_account_setting() {
        let mut state = joined_state();
        state.take_outbox();
        let _ = state.update(Message::ToggleShowAll);
        let commands = state.take_outbox();
        assert!(matches!(
            settings_commands(&commands).as_slice(),
            [SettingsCmd::Set { key, level: SettingLevel::Account, value, .. }]
                if key == ALL_ROOMS_IN_HOME.key && value == &serde_json::json!(true)
        ));
        // The server echoes the change, then the answer: the choice stays on.
        let request = set_request(&commands);
        state.on_event(&changed_event(
            ALL_ROOMS_IN_HOME.key,
            SettingLevel::Account,
            Some(serde_json::json!(true)),
        ));
        state.on_event(&Event::Settings(SettingsEvt::Done { request }));
        assert!(state.show_all_rooms);
        assert!(state.show_all_writes.is_empty());

        let _ = state.update(Message::ToggleShowAll);
        assert!(matches!(
            settings_commands(&state.take_outbox()).as_slice(),
            [SettingsCmd::Set { value, .. }] if value == &serde_json::json!(false)
        ));
    }

    #[test]
    fn refused_toggle_reverts() {
        let mut state = joined_state();
        state.take_outbox();
        let _ = state.update(Message::ToggleShowAll);
        let request = set_request(&state.take_outbox());
        state.on_event(&Event::Error {
            area: Area::Settings,
            request: Some(request),
            kind: ErrorKind::Forbidden,
        });
        assert!(!state.show_all_rooms);
        assert_eq!(
            scopes(state.take_outbox()),
            vec![SpaceScope::Home {
                show_all_rooms: false
            }]
        );
    }

    #[test]
    fn refused_toggle_in_space_reverts_without_scope() {
        let mut state = joined_state();
        let _ = state.update(Message::SelectSpace(RoomId::from("!a:x")));
        state.take_outbox();
        let _ = state.update(Message::ToggleShowAll);
        let request = set_request(&state.take_outbox());
        state.on_event(&Event::Error {
            area: Area::Settings,
            request: Some(request),
            kind: ErrorKind::Forbidden,
        });
        assert!(!state.show_all_rooms);
        assert!(scopes(state.take_outbox()).is_empty());
        assert_eq!(state.scope(), &SpaceScope::Space(RoomId::from("!a:x")));
    }

    #[test]
    fn echo_of_older_write_keeps_newer_choice() {
        let mut state = joined_state();
        state.take_outbox();
        // T1 turns the choice on, T2 turns it off before T1 is answered.
        let _ = state.update(Message::ToggleShowAll);
        let t1 = set_request(&state.take_outbox());
        let _ = state.update(Message::ToggleShowAll);
        let t2 = set_request(&state.take_outbox());
        assert!(!state.show_all_rooms);
        // The echo of T1 arrives: the confirmed value is on, but the last write is off.
        state.on_event(&changed_event(
            ALL_ROOMS_IN_HOME.key,
            SettingLevel::Account,
            Some(serde_json::json!(true)),
        ));
        assert!(!state.show_all_rooms);
        assert!(scopes(state.take_outbox()).is_empty());
        state.on_event(&Event::Settings(SettingsEvt::Done { request: t1 }));
        assert!(!state.show_all_rooms);
        assert!(scopes(state.take_outbox()).is_empty());
        // The echo of T2 and its answer: the choice stays off, nothing is sent again.
        state.on_event(&changed_event(
            ALL_ROOMS_IN_HOME.key,
            SettingLevel::Account,
            Some(serde_json::json!(false)),
        ));
        state.on_event(&Event::Settings(SettingsEvt::Done { request: t2 }));
        assert!(!state.show_all_rooms);
        assert!(state.show_all_writes.is_empty());
        assert!(scopes(state.take_outbox()).is_empty());
        assert_eq!(
            state.scope(),
            &SpaceScope::Home {
                show_all_rooms: false
            }
        );
    }

    #[test]
    fn other_setting_keys_ignored() {
        let mut state = joined_state();
        state.take_outbox();
        state.on_event(&value_event(
            "ctrlFForSearch",
            Some(serde_json::json!(true)),
        ));
        state.on_event(&changed_event(
            "ctrlFForSearch",
            SettingLevel::Account,
            Some(serde_json::json!(true)),
        ));
        state.on_event(&changed_event(
            ALL_ROOMS_IN_HOME.key,
            SettingLevel::Device,
            Some(serde_json::json!(true)),
        ));
        state.on_event(&Event::Settings(SettingsEvt::Value {
            request: RequestId::next(),
            key: ALL_ROOMS_IN_HOME.key.to_owned(),
            level: SettingLevel::Device,
            value: Some(serde_json::json!(true)),
        }));
        assert!(!state.show_all_rooms);
        assert!(scopes(state.take_outbox()).is_empty());
    }

    #[test]
    fn selected_space_removed_goes_home() {
        let mut state = joined_state();
        let _ = state.update(Message::ToggleShowAll);
        let _ = state.update(Message::SelectSpace(RoomId::from("!a:x")));
        state.take_outbox();
        state.on_spaces(ListDiff::Reset(vec![space("!b:x", &[])]));
        assert_eq!(
            scopes(state.take_outbox()),
            vec![SpaceScope::Home {
                show_all_rooms: true
            }]
        );
        assert_eq!(
            state.scope(),
            &SpaceScope::Home {
                show_all_rooms: true
            }
        );
    }

    #[test]
    fn explore_skips_space_itself() {
        let mut state = joined_state();
        let _ = state.update(Message::Explore(RoomId::from("!a:x")));
        state.on_children(
            &RoomId::from("!a:x"),
            ListDiff::Reset(vec![
                child("!a:x", true),
                child("!room:x", false),
                child("!sub:x", true),
            ]),
        );
        let visible: Vec<RoomId> = state
            .visible_children()
            .into_iter()
            .map(|child| child.room.clone())
            .collect();
        assert_eq!(
            visible,
            vec![RoomId::from("!room:x"), RoomId::from("!sub:x")]
        );
    }

    #[test]
    fn children_for_other_space_ignored() {
        let mut state = joined_state();
        let _ = state.update(Message::Explore(RoomId::from("!a:x")));
        state.on_children(
            &RoomId::from("!b:x"),
            ListDiff::Reset(vec![child("!r:x", false)]),
        );
        assert!(state.visible_children().is_empty());
        assert!(
            !state
                .explored
                .as_ref()
                .is_some_and(|explored| explored.loaded)
        );
        state.on_children(
            &RoomId::from("!a:x"),
            ListDiff::Reset(vec![child("!r:x", false)]),
        );
        assert_eq!(state.visible_children().len(), 1);
    }

    #[test]
    fn join_sends_join_room_and_tracks() {
        let mut state = joined_state();
        let _ = state.update(Message::Explore(RoomId::from("!a:x")));
        state.take_outbox();
        state.take_intents();
        let room = RoomId::from("!room:x");
        let _ = state.update(Message::Join(room.clone()));
        let _ = state.update(Message::Join(room.clone()));
        let commands = state.take_outbox();
        assert_eq!(commands.len(), 1);
        match &commands[0] {
            Command::Rooms(RoomsCmd::JoinRoom { target, via, .. }) => {
                assert_eq!(target, "!room:x");
                assert_eq!(via, &vec!["x".to_owned()]);
            }
            other => panic!("unexpected command {other:?}"),
        }
        assert!(state.joining(&room));
    }

    #[test]
    fn join_error_shows_failure() {
        let mut state = joined_state();
        let _ = state.update(Message::Explore(RoomId::from("!a:x")));
        let room = RoomId::from("!room:x");
        let _ = state.update(Message::Join(room.clone()));
        let request = join_request(&state.take_outbox()).expect("a join request");
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Forbidden,
        });
        assert!(state.join_failed(&room));
        assert!(!state.joining(&room));
    }

    #[test]
    fn load_more_sends_command() {
        let mut state = joined_state();
        let _ = state.update(Message::Explore(RoomId::from("!a:x")));
        state.take_outbox();
        let _ = state.update(Message::LoadMore);
        let commands = state.take_outbox();
        assert!(matches!(
            commands.as_slice(),
            [Command::Rooms(RoomsCmd::LoadMoreSpaceChildren { space })] if space == &RoomId::from("!a:x")
        ));
    }

    fn leave_commands(commands: &[Command]) -> Vec<(RequestId, RoomId)> {
        commands
            .iter()
            .filter_map(|command| match command {
                Command::Rooms(RoomsCmd::Leave { request, room }) => Some((*request, room.clone())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn diff_error_with_selected_space_goes_home() {
        let mut state = joined_state();
        let _ = state.update(Message::SelectSpace(RoomId::from("!a:x")));
        state.take_outbox();
        // A set past the end does not apply: the list is emptied, so the selected space is gone
        // and the core goes back to the home. The explore page is not touched.
        state.on_spaces(ListDiff::Set {
            index: 9,
            value: space("!z:x", &[]),
        });
        assert!(state.spaces().is_empty());
        assert_eq!(
            scopes(state.take_outbox()),
            vec![SpaceScope::Home {
                show_all_rooms: false
            }]
        );
    }

    #[test]
    fn leaving_explored_space_closes_explore() {
        let mut state = joined_state();
        let _ = state.update(Message::Explore(RoomId::from("!a:x")));
        state.take_intents();
        state.on_spaces(ListDiff::Reset(vec![space("!b:x", &[])]));
        assert!(state.explored().is_none());
        assert_eq!(state.take_intents(), vec![Intent::CloseExplore]);
    }

    #[test]
    fn failed_diff_keeps_explore_open() {
        let mut state = joined_state();
        let _ = state.update(Message::Explore(RoomId::from("!a:x")));
        state.take_intents();
        state.on_spaces(ListDiff::Set {
            index: 9,
            value: space("!z:x", &[]),
        });
        assert_eq!(state.explored(), Some(&RoomId::from("!a:x")));
        assert!(state.take_intents().is_empty());
    }

    #[test]
    fn leave_asks_confirm_before_sending() {
        let mut state = joined_state();
        let _ = state.update(Message::Leave(RoomId::from("!a:x")));
        assert!(leave_commands(&state.take_outbox()).is_empty());
        assert_eq!(state.confirm_leave, Some(RoomId::from("!a:x")));
        let _ = state.update(Message::CancelLeave);
        assert!(state.confirm_leave.is_none());
        assert!(leave_commands(&state.take_outbox()).is_empty());
    }

    #[test]
    fn confirm_leave_sends_leave() {
        let mut state = joined_state();
        let _ = state.update(Message::Leave(RoomId::from("!a:x")));
        let _ = state.update(Message::ConfirmLeave);
        let commands = leave_commands(&state.take_outbox());
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0].1, RoomId::from("!a:x"));
        assert!(state.confirm_leave.is_none());
        assert!(state.menu.is_none());
    }

    #[test]
    fn leave_error_shows_failure() {
        let mut state = joined_state();
        let _ = state.update(Message::Leave(RoomId::from("!a:x")));
        let _ = state.update(Message::ConfirmLeave);
        let (request, _) = leave_commands(&state.take_outbox())[0].clone();
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Forbidden,
        });
        assert!(state.leave_failed);
        let _ = state.update(Message::SelectHome);
        assert!(!state.leave_failed);
    }

    #[test]
    fn expand_recomputes_rows() {
        let mut state = State::default();
        state.on_spaces(ListDiff::Reset(vec![
            space("!a:x", &[]),
            space("!b:x", &["!a:x"]),
        ]));
        assert_eq!(state.rows.len(), 1);
        let _ = state.update(Message::ToggleExpand(RoomId::from("!a:x")));
        let ids: Vec<RoomId> = state.rows.iter().map(|row| row.id.clone()).collect();
        assert_eq!(ids, vec![RoomId::from("!a:x"), RoomId::from("!b:x")]);
        assert!(state.rows[0].expanded);
        assert_eq!(state.index.get(&RoomId::from("!b:x")), Some(&1));
    }

    #[test]
    fn bar_rows_carry_places() {
        // Top-level spaces are numbered from 0; a child carries the place of its top-level space.
        let mut state = State::default();
        state.on_spaces(ListDiff::Reset(vec![
            space("!a:x", &[]),
            space("!b:x", &["!a:x"]),
            space("!c:x", &[]),
        ]));
        let _ = state.update(Message::ToggleExpand(RoomId::from("!a:x")));
        let places: Vec<(RoomId, usize)> = state
            .rows
            .iter()
            .map(|row| (row.id.clone(), row.place))
            .collect();
        assert_eq!(
            places,
            vec![
                (RoomId::from("!a:x"), 0),
                (RoomId::from("!b:x"), 0),
                (RoomId::from("!c:x"), 1),
            ]
        );
    }

    #[test]
    fn refresh_rows_resets_bar_list() {
        let mut state = three_roots();
        assert_eq!(state.bar_list.items(), state.rows.as_slice());

        // A move recomputes the rows: the list gets the new rows at once.
        let _ = state.update(Message::Move(RoomId::from("!a:x"), 2));
        assert_eq!(state.bar_list.items(), state.rows.as_slice());
        let ids: Vec<RoomId> = state
            .bar_list
            .items()
            .iter()
            .map(|row| row.id.clone())
            .collect();
        assert_eq!(
            ids,
            vec![
                RoomId::from("!b:x"),
                RoomId::from("!c:x"),
                RoomId::from("!a:x")
            ]
        );
    }

    #[test]
    fn server_name_is_after_the_colon() {
        assert_eq!(
            server_name(&RoomId::from("!a:example.org")),
            Some("example.org".to_owned())
        );
        assert_eq!(server_name(&RoomId::from("!nocolon")), None);
    }

    fn room(id: &str, name: &str, is_space: bool) -> RoomSummary {
        RoomSummary {
            id: RoomId::from(id),
            name: name.to_owned(),
            avatar: None,
            last_message: None,
            timestamp_ms: None,
            unread_count: 0,
            highlight_count: 0,
            marked_unread: false,
            is_dm: false,
            is_encrypted: false,
            is_favourite: false,
            is_low_priority: false,
            is_space,
            membership: Membership::Joined,
            topic: None,
        }
    }

    /// A state exploring `!a:x`, whose hierarchy holds the space and the room `!c:x`, with our
    /// power level high enough to change it. The commands and intents of the exploring are taken.
    fn exploring() -> State {
        exploring_with(100, None)
    }

    /// A state exploring `!a:x` whose power levels were read as `own_level`, with `child_level`
    /// as the level of `m.space.child` (none: the room has no such entry). The commands and
    /// intents of the exploring are taken.
    fn exploring_with(own_level: i64, child_level: Option<i64>) -> State {
        let mut state = joined_state();
        let _ = state.update(Message::Explore(RoomId::from("!a:x")));
        let request = permissions_request(&state.take_outbox());
        state.on_event(&permissions_event(request, "!a:x", own_level, child_level));
        state.on_children(
            &RoomId::from("!a:x"),
            ListDiff::Reset(vec![child("!a:x", true), child("!c:x", false)]),
        );
        state.take_outbox();
        state.take_intents();
        state
    }

    /// The request of the `GetPermissions` in `commands`.
    fn permissions_request(commands: &[Command]) -> RequestId {
        commands
            .iter()
            .find_map(|command| match command {
                Command::Rooms(RoomsCmd::GetPermissions { request, .. }) => Some(*request),
                _ => None,
            })
            .expect("a GetPermissions command")
    }

    /// The answer to a `GetPermissions` of `request` for `space`: our level is `own_level`, and
    /// adding children needs `child_level` when the room sets it.
    fn permissions_event(
        request: RequestId,
        space: &str,
        own_level: i64,
        child_level: Option<i64>,
    ) -> Event {
        Event::Rooms(RoomsEvt::Permissions {
            request,
            permissions: lattice_core::api::rooms::Permissions {
                room: RoomId::from(space),
                defaults: lattice_core::api::rooms::PowerDefaults {
                    users_default: 0,
                    events_default: 0,
                    state_default: 50,
                    ban: 50,
                    kick: 50,
                    invite: 0,
                    redact: 50,
                },
                events: child_level
                    .map(|level| lattice_core::api::rooms::EventPowerLevel {
                        event_type: "m.space.child".to_owned(),
                        level,
                    })
                    .into_iter()
                    .collect(),
                users: Vec::new(),
                own_level,
            },
        })
    }

    fn page_event(space: &str, page: HierarchyPage) -> Event {
        Event::Rooms(RoomsEvt::SpaceChildrenPage {
            space: RoomId::from(space),
            page,
        })
    }

    /// The request and the child of the `RemoveSpaceChild` commands in `commands`.
    fn remove_requests(commands: &[Command]) -> Vec<(RequestId, RoomId)> {
        commands
            .iter()
            .filter_map(|command| match command {
                Command::Rooms(RoomsCmd::RemoveSpaceChild { request, child, .. }) => {
                    Some((*request, child.clone()))
                }
                _ => None,
            })
            .collect()
    }

    /// The request, the child and the `suggested` flag of the `AddSpaceChild` commands.
    fn add_requests(commands: &[Command]) -> Vec<(RequestId, RoomId, bool)> {
        commands
            .iter()
            .filter_map(|command| match command {
                Command::Rooms(RoomsCmd::AddSpaceChild {
                    request,
                    child,
                    suggested,
                    ..
                }) => Some((*request, child.clone(), *suggested)),
                _ => None,
            })
            .collect()
    }

    fn request_for(requests: &[(RequestId, RoomId, bool)], room: &str) -> RequestId {
        requests
            .iter()
            .find(|(_, child, _)| child == &RoomId::from(room))
            .map(|(request, _, _)| *request)
            .expect("a request for the room")
    }

    #[test]
    fn page_end_hides_load_more() {
        let mut state = exploring();
        assert_eq!(state.footer(), Footer::LoadMore);
        state.on_event(&page_event("!a:x", HierarchyPage::End));
        assert_eq!(state.footer(), Footer::Nothing);
    }

    #[test]
    fn page_loading_disables_load_more() {
        let mut state = exploring();
        state.on_event(&page_event("!a:x", HierarchyPage::Loading));
        assert_eq!(state.footer(), Footer::Loading);
    }

    #[test]
    fn page_failed_shows_retry() {
        let mut state = exploring();
        state.on_event(&page_event(
            "!a:x",
            HierarchyPage::Failed(ErrorKind::Network),
        ));
        assert_eq!(state.footer(), Footer::Failed);
        let _ = state.update(Message::LoadMore);
        assert!(matches!(
            state.take_outbox().as_slice(),
            [Command::Rooms(RoomsCmd::LoadMoreSpaceChildren { space })] if space == &RoomId::from("!a:x")
        ));
    }

    #[test]
    fn page_event_for_other_space_is_ignored() {
        let mut state = exploring();
        state.on_event(&page_event("!b:x", HierarchyPage::End));
        assert_eq!(state.footer(), Footer::LoadMore);
        assert!(
            state
                .explored
                .as_ref()
                .is_some_and(|explored| explored.page.is_none())
        );
    }

    #[test]
    fn explore_requests_permissions_on_open() {
        let mut state = joined_state();

        let _ = state.update(Message::Explore(RoomId::from("!a:x")));

        assert!(state.take_outbox().iter().any(|command| matches!(
            command,
            Command::Rooms(RoomsCmd::GetPermissions { room, .. }) if room == &RoomId::from("!a:x")
        )));
    }

    #[test]
    fn explore_hides_add_remove_without_power() {
        let mut state = exploring_with(0, None);
        assert!(!state.can_manage());

        let _ = state.update(Message::AddExisting);
        let _ = state.update(Message::RemoveChild(RoomId::from("!c:x")));

        assert!(state.take_intents().is_empty());
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn explore_shows_add_remove_with_power() {
        let mut state = exploring_with(100, None);
        assert!(state.can_manage());

        let _ = state.update(Message::AddExisting);
        assert_eq!(
            state.take_intents(),
            vec![Intent::AddExisting(RoomId::from("!a:x"))]
        );
        let _ = state.update(Message::RemoveChild(RoomId::from("!c:x")));
        assert_eq!(remove_requests(&state.take_outbox()).len(), 1);
    }

    #[test]
    fn explore_uses_state_default_without_child_level() {
        assert!(exploring_with(50, None).can_manage());
        assert!(!exploring_with(49, None).can_manage());
        // The room's own level for children wins over the default.
        assert!(exploring_with(10, Some(10)).can_manage());
        assert!(!exploring_with(10, Some(20)).can_manage());
    }

    #[test]
    fn explore_permissions_for_other_space_ignored() {
        let mut state = joined_state();
        let _ = state.update(Message::Explore(RoomId::from("!a:x")));
        let request = permissions_request(&state.take_outbox());

        state.on_event(&permissions_event(request, "!b:x", 100, None));
        assert!(!state.can_manage());

        state.on_event(&permissions_event(RequestId::next(), "!a:x", 100, None));
        assert!(!state.can_manage());

        state.on_event(&permissions_event(request, "!a:x", 100, None));
        assert!(state.can_manage());
    }

    #[test]
    fn explore_permissions_error_hides_manage() {
        let mut state = joined_state();
        let _ = state.update(Message::Explore(RoomId::from("!a:x")));
        let request = permissions_request(&state.take_outbox());
        state.on_children(
            &RoomId::from("!a:x"),
            ListDiff::Reset(vec![child("!a:x", true), child("!c:x", false)]),
        );
        let children = state.visible_children().len();

        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Network,
        });

        assert!(!state.can_manage());
        assert_eq!(state.visible_children().len(), children);
        assert_eq!(
            state
                .explored_key()
                .map(|(space, _)| space.as_str().to_owned()),
            Some("!a:x".to_owned())
        );
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn explore_permissions_retried_on_next_diff_after_error() {
        let mut state = joined_state();
        let _ = state.update(Message::Explore(RoomId::from("!a:x")));
        let request = permissions_request(&state.take_outbox());
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Network,
        });

        state.on_children(
            &RoomId::from("!a:x"),
            ListDiff::Reset(vec![child("!a:x", true), child("!c:x", false)]),
        );
        let retry = permissions_request(&state.take_outbox());
        assert_ne!(retry, request);
        state.on_event(&permissions_event(retry, "!a:x", 100, None));
        assert!(state.can_manage());

        state.on_children(&RoomId::from("!a:x"), ListDiff::Reset(Vec::new()));
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn explore_space_change_resets_manage() {
        let mut state = exploring();
        assert!(state.can_manage());

        let _ = state.update(Message::Explore(RoomId::from("!b:x")));
        assert!(!state.can_manage());

        let request = permissions_request(&state.take_outbox());
        state.on_event(&permissions_event(request, "!b:x", 0, None));
        assert!(!state.can_manage());
    }

    /// The top-level state with three spaces, `!a`, `!b` and `!c`, in that order.
    fn three_roots() -> State {
        let mut state = State::default();
        state.on_spaces(ListDiff::Reset(vec![
            space("!a:x", &[]),
            space("!b:x", &[]),
            space("!c:x", &[]),
        ]));
        state.take_outbox();
        state
    }

    /// The `MoveSpace` commands in `outbox`: the request, the space and the index.
    fn move_requests(outbox: &[Command]) -> Vec<(RequestId, RoomId, usize)> {
        outbox
            .iter()
            .filter_map(|command| match command {
                Command::Rooms(RoomsCmd::MoveSpace { request, space, to }) => {
                    Some((*request, space.clone(), *to))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn move_sends_the_move_with_its_index() {
        let mut state = three_roots();
        let _ = state.update(Message::Move(RoomId::from("!a:x"), 2));
        let moves = move_requests(&state.take_outbox());
        assert_eq!(moves.len(), 1);
        assert_eq!(moves[0].1, RoomId::from("!a:x"));
        assert_eq!(moves[0].2, 2);
        assert_eq!(
            state.root_ids(),
            vec![
                RoomId::from("!b:x"),
                RoomId::from("!c:x"),
                RoomId::from("!a:x")
            ]
        );
    }

    #[test]
    fn move_to_its_own_place_sends_nothing() {
        let mut state = three_roots();
        let _ = state.update(Message::Move(RoomId::from("!b:x"), 1));
        assert!(move_requests(&state.take_outbox()).is_empty());
    }

    #[test]
    fn a_second_move_waits_for_the_first() {
        let mut state = three_roots();
        let _ = state.update(Message::Move(RoomId::from("!a:x"), 2));
        let _ = state.update(Message::Move(RoomId::from("!b:x"), 0));
        assert_eq!(move_requests(&state.take_outbox()).len(), 1);
    }

    #[test]
    fn space_moved_clears_the_pending_move() {
        let mut state = three_roots();
        let _ = state.update(Message::Move(RoomId::from("!a:x"), 2));
        let (request, _, _) = move_requests(&state.take_outbox())[0].clone();
        state.on_event(&Event::Rooms(RoomsEvt::SpaceMoved { request }));
        // The shown order is now b, c, a: c moves up, which the pending move would have blocked.
        let _ = state.update(Message::Move(RoomId::from("!c:x"), 0));
        assert_eq!(move_requests(&state.take_outbox()).len(), 1);
    }

    #[test]
    fn refused_move_reverts_the_shown_order() {
        let mut state = three_roots();
        let _ = state.update(Message::Move(RoomId::from("!a:x"), 2));
        let (request, _, _) = move_requests(&state.take_outbox())[0].clone();
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Forbidden,
        });
        assert_eq!(
            state.root_ids(),
            vec![
                RoomId::from("!a:x"),
                RoomId::from("!b:x"),
                RoomId::from("!c:x")
            ]
        );
    }

    #[test]
    fn a_core_order_matching_the_shown_one_clears_it() {
        let mut state = three_roots();
        let _ = state.update(Message::Move(RoomId::from("!a:x"), 2));
        state.take_outbox();
        state.on_spaces(ListDiff::Reset(vec![
            space("!b:x", &[]),
            space("!c:x", &[]),
            space("!a:x", &[]),
        ]));
        assert!(state.root_order.is_none());
    }

    #[test]
    fn dragging_a_top_level_space_moves_it_to_the_slot() {
        let mut state = three_roots();
        let _ = state.update(Message::DragStart(RoomId::from("!a:x")));
        let _ = state.update(Message::DragOver(3));
        let _ = state.update(Message::DragDrop);
        let moves = move_requests(&state.take_outbox());
        assert_eq!(moves.len(), 1);
        assert_eq!(moves[0].1, RoomId::from("!a:x"));
        assert_eq!(moves[0].2, 2);
    }

    #[test]
    fn dropping_on_its_own_place_sends_nothing() {
        let mut state = three_roots();
        let _ = state.update(Message::DragStart(RoomId::from("!b:x")));
        let _ = state.update(Message::DragOver(1));
        let _ = state.update(Message::DragOver(2));
        let _ = state.update(Message::DragDrop);
        assert!(move_requests(&state.take_outbox()).is_empty());
        assert!(state.drag.is_none());
    }

    #[test]
    fn cancelled_drag_sends_nothing() {
        let mut state = three_roots();
        let _ = state.update(Message::DragStart(RoomId::from("!a:x")));
        let _ = state.update(Message::DragOver(3));
        let _ = state.update(Message::DragCancel);
        assert!(state.drag.is_none());
        let _ = state.update(Message::DragDrop);
        assert!(move_requests(&state.take_outbox()).is_empty());
    }

    /// The top-level space ids of the cached rows, in the order the bar shows them.
    fn shown_roots(state: &State) -> Vec<RoomId> {
        state
            .rows
            .iter()
            .filter(|shown| shown.depth == 0)
            .map(|shown| shown.id.clone())
            .collect()
    }

    #[test]
    fn a_move_shows_the_new_order_in_the_rows_at_once() {
        let mut state = three_roots();
        let _ = state.update(Message::Move(RoomId::from("!a:x"), 2));
        assert_eq!(
            shown_roots(&state),
            vec![
                RoomId::from("!b:x"),
                RoomId::from("!c:x"),
                RoomId::from("!a:x")
            ]
        );
    }

    #[test]
    fn a_refused_move_reverts_the_rows() {
        let mut state = three_roots();
        let _ = state.update(Message::Move(RoomId::from("!a:x"), 2));
        let (request, _, _) = move_requests(&state.take_outbox())[0].clone();
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Forbidden,
        });
        assert_eq!(
            shown_roots(&state),
            vec![
                RoomId::from("!a:x"),
                RoomId::from("!b:x"),
                RoomId::from("!c:x")
            ]
        );
    }

    #[test]
    fn space_moved_resyncs_to_the_core_list() {
        let mut state = three_roots();
        let _ = state.update(Message::Move(RoomId::from("!a:x"), 2));
        let (request, _, _) = move_requests(&state.take_outbox())[0].clone();
        // A space joins while the move runs: the core's list has it, the indices follow it.
        state.on_spaces(ListDiff::Append(vec![space("!d:x", &[])]));
        state.on_event(&Event::Rooms(RoomsEvt::SpaceMoved { request }));
        assert!(state.root_order.is_none());
        let _ = state.update(Message::Move(RoomId::from("!d:x"), 0));
        let moves = move_requests(&state.take_outbox());
        assert_eq!(moves.len(), 1);
        assert_eq!(moves[0].2, 0);
    }

    #[test]
    fn a_slot_after_a_root_drops_the_space_after_it() {
        // A child row of `!a` sends the slot after `!a` (the row computes it, the state takes it).
        let mut state = three_roots();
        let _ = state.update(Message::DragStart(RoomId::from("!c:x")));
        let _ = state.update(Message::DragOver(1));
        let _ = state.update(Message::DragDrop);
        let moves = move_requests(&state.take_outbox());
        assert_eq!(moves.len(), 1);
        assert_eq!(moves[0].2, 1);
    }

    #[test]
    fn a_second_drag_start_keeps_the_slot_already_sent() {
        let mut state = three_roots();
        let _ = state.update(Message::DragStart(RoomId::from("!a:x")));
        let _ = state.update(Message::DragOver(3));
        let _ = state.update(Message::DragStart(RoomId::from("!a:x")));
        assert_eq!(state.drag.as_ref().map(|drag| drag.slot), Some(3));
    }

    /// The explore page of `!a:x`, with its first page of children loaded.
    fn explored_page() -> State {
        let mut state = joined_state();
        let _ = state.update(Message::Explore(RoomId::from("!a:x")));
        state.take_outbox();
        state.on_children(
            &RoomId::from("!a:x"),
            ListDiff::Reset(vec![
                child("!a:x", true),
                child("!c:x", false),
                child("!d:x", true),
            ]),
        );
        state
    }

    #[test]
    fn the_first_page_fills_the_explore_list() {
        let state = explored_page();
        let explored = state.explored.as_ref().expect("an explored space");
        assert!(explored.loaded);
        assert_eq!(explored.list.items().len(), 3);
        let visible: Vec<RoomId> = state
            .visible_children()
            .into_iter()
            .map(|child| child.room.clone())
            .collect();
        assert_eq!(visible, vec![RoomId::from("!c:x"), RoomId::from("!d:x")]);
    }

    #[test]
    fn a_later_page_appends_to_the_explore_list() {
        let mut state = explored_page();
        state.on_children(
            &RoomId::from("!a:x"),
            ListDiff::Append(vec![child("!e:x", false)]),
        );
        let explored = state.explored.as_ref().expect("an explored space");
        assert_eq!(explored.list.items().len(), 4);
        assert_eq!(explored.list.items()[3].room, RoomId::from("!e:x"));
    }

    #[test]
    fn a_refresh_empties_the_list_until_the_new_page_comes() {
        // Removing needs our power level: the page with it.
        let mut state = exploring();
        let _ = state.update(Message::RemoveChild(RoomId::from("!c:x")));
        let (request, _) = remove_requests(&state.take_outbox())[0].clone();
        state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request }));
        let explored = state.explored.as_ref().expect("an explored space");
        assert!(explored.list.items().is_empty());
        assert!(!explored.loaded);
        state.on_children(
            &RoomId::from("!a:x"),
            ListDiff::Reset(vec![child("!a:x", true), child("!d:x", true)]),
        );
        assert_eq!(state.visible_children().len(), 1);
    }

    #[test]
    fn a_failed_page_keeps_the_rows_and_shows_the_failure() {
        let mut state = explored_page();
        state.on_event(&Event::Rooms(RoomsEvt::SpaceChildrenPage {
            space: RoomId::from("!a:x"),
            page: HierarchyPage::Failed(ErrorKind::Network),
        }));
        let explored = state.explored.as_ref().expect("an explored space");
        assert_eq!(explored.list.items().len(), 3);
        assert_eq!(state.footer(), Footer::Failed);
    }

    #[test]
    fn remove_child_sends_command_and_refreshes_on_done() {
        let mut state = exploring();
        let (_, before) = state.explored_key().expect("an explored space");
        let _ = state.update(Message::RemoveChild(RoomId::from("!c:x")));
        let removes = remove_requests(&state.take_outbox());
        assert_eq!(removes.len(), 1);
        let (request, child) = removes[0].clone();
        assert_eq!(child, RoomId::from("!c:x"));
        assert!(state.removing(&RoomId::from("!c:x")));
        state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request }));
        assert!(!state.removing(&RoomId::from("!c:x")));
        assert_eq!(
            state.explored_key(),
            Some((&RoomId::from("!a:x"), before + 1))
        );
        assert!(state.visible_children().is_empty());
    }

    #[test]
    fn remove_child_failure_marks_row() {
        let mut state = exploring();
        let room = RoomId::from("!c:x");
        let _ = state.update(Message::RemoveChild(room.clone()));
        let (request, _) = remove_requests(&state.take_outbox())[0].clone();
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Forbidden,
        });
        assert!(state.remove_failed.contains(&room));
        assert!(!state.removing(&room));
        let (_, generation) = state.explored_key().expect("an explored space");
        assert_eq!(generation, 0);
        let _ = state.update(Message::RemoveChild(room.clone()));
        assert!(!state.remove_failed.contains(&room));
        assert!(state.removing(&room));
    }

    #[test]
    fn refresh_bumps_generation() {
        let mut state = exploring();
        let (_, before) = state.explored_key().expect("an explored space");
        state.refresh_explored();
        let (space, after) = state.explored_key().expect("an explored space");
        assert_eq!(space, &RoomId::from("!a:x"));
        assert_eq!(after, before + 1);
        assert!(state.visible_children().is_empty());
        assert!(
            state
                .explored
                .as_ref()
                .is_some_and(|explored| !explored.loaded && explored.page.is_none())
        );
    }

    #[test]
    fn add_existing_intent_names_the_explored_space() {
        let mut state = exploring();
        let _ = state.update(Message::AddExisting);
        assert_eq!(
            state.take_intents(),
            vec![Intent::AddExisting(RoomId::from("!a:x"))]
        );
    }

    #[test]
    fn add_existing_excludes_space_and_current_children() {
        let mut state = exploring();
        state.open_add_existing(&[
            room("!a:x", "Work", true),
            room("!c:x", "Current", false),
            room("!d:x", "Zeta", false),
            room("!s:x", "alpha", true),
        ]);
        let adding = state.adding.as_ref().expect("the picker is open");
        let ids: Vec<RoomId> = adding
            .candidates
            .iter()
            .map(|candidate| candidate.id.clone())
            .collect();
        assert_eq!(ids, vec![RoomId::from("!s:x"), RoomId::from("!d:x")]);
        assert!(adding.candidates[0].is_space);
    }

    #[test]
    fn add_existing_filter_is_case_insensitive() {
        let mut state = exploring();
        state.open_add_existing(&[
            room("!d:x", "Design sync", false),
            room("!e:x", "Engineering", false),
        ]);
        let _ = state.update(Message::AddFilter("DESIGN".to_owned()));
        let names: Vec<String> = state
            .adding
            .as_ref()
            .expect("the picker is open")
            .matching()
            .map(|candidate| candidate.name.clone())
            .collect();
        assert_eq!(names, vec!["Design sync".to_owned()]);
    }

    #[test]
    fn add_confirm_sends_one_command_per_selected() {
        let mut state = exploring();
        state.open_add_existing(&[
            room("!d:x", "D", false),
            room("!e:x", "E", false),
            room("!f:x", "F", false),
        ]);
        let _ = state.update(Message::AddToggle(RoomId::from("!d:x")));
        let _ = state.update(Message::AddToggle(RoomId::from("!f:x")));
        let _ = state.update(Message::AddConfirm);
        let adds = add_requests(&state.take_outbox());
        let mut rooms: Vec<RoomId> = adds.iter().map(|(_, child, _)| child.clone()).collect();
        rooms.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        assert_eq!(rooms, vec![RoomId::from("!d:x"), RoomId::from("!f:x")]);
        assert!(adds.iter().all(|(_, _, suggested)| !suggested));
        // Nothing is sent again while the adds wait.
        let _ = state.update(Message::AddConfirm);
        assert!(add_requests(&state.take_outbox()).is_empty());
    }

    #[test]
    fn add_partial_failure_keeps_failed_selected() {
        let mut state = exploring();
        state.open_add_existing(&[room("!d:x", "D", false), room("!f:x", "F", false)]);
        let _ = state.update(Message::AddToggle(RoomId::from("!d:x")));
        let _ = state.update(Message::AddToggle(RoomId::from("!f:x")));
        let _ = state.update(Message::AddConfirm);
        let adds = add_requests(&state.take_outbox());
        let (_, before) = state.explored_key().expect("an explored space");
        state.on_event(&Event::Rooms(RoomsEvt::ActionDone {
            request: request_for(&adds, "!d:x"),
        }));
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request_for(&adds, "!f:x")),
            kind: ErrorKind::Forbidden,
        });
        let adding = state.adding.as_ref().expect("the picker stays open");
        assert!(adding.failed);
        assert_eq!(adding.selected, HashSet::from([RoomId::from("!f:x")]));
        assert!(adding.sending.is_empty());
        let (_, after) = state.explored_key().expect("an explored space");
        assert_eq!(after, before + 1);
    }

    #[test]
    fn add_all_done_closes_picker() {
        let mut state = exploring();
        state.open_add_existing(&[room("!d:x", "D", false)]);
        let _ = state.update(Message::AddToggle(RoomId::from("!d:x")));
        let _ = state.update(Message::AddConfirm);
        let adds = add_requests(&state.take_outbox());
        state.on_event(&Event::Rooms(RoomsEvt::ActionDone {
            request: request_for(&adds, "!d:x"),
        }));
        assert!(state.adding.is_none());
        assert_eq!(
            state.explored_key().map(|(_, generation)| generation),
            Some(1)
        );
    }

    #[test]
    fn add_cancel_while_sending_is_ignored() {
        let mut state = exploring();
        state.open_add_existing(&[room("!d:x", "D", false)]);
        let _ = state.update(Message::AddToggle(RoomId::from("!d:x")));
        let _ = state.update(Message::AddConfirm);
        state.take_outbox();
        let _ = state.update(Message::AddCancel);
        assert!(
            state
                .adding
                .as_ref()
                .is_some_and(|adding| adding.sending.len() == 1)
        );
    }

    /// Moves the form of `state` to its last step, from the details of a private space.
    fn to_rooms(state: &mut State) {
        let _ = state.update(Message::CreateNext);
        let _ = state.update(Message::CreateNext);
    }

    /// A state with the create form open on its last step and `name` typed in it (a private
    /// space). The commands are taken.
    fn creating(name: &str) -> State {
        let mut state = joined_state();
        let _ = state.update(Message::OpenCreateSpace);
        let _ = state.update(Message::CreateName(name.to_owned()));
        to_rooms(&mut state);
        state.take_outbox();
        state
    }

    /// A `CreateSpace` command, as the form sent it.
    struct Sent {
        request: RequestId,
        name: String,
        topic: Option<String>,
        access: RoomAccess,
        alias: Option<String>,
        rooms: Vec<String>,
    }

    /// The `CreateSpace` commands in `commands`.
    fn create_requests(commands: &[Command]) -> Vec<Sent> {
        commands
            .iter()
            .filter_map(|command| match command {
                Command::Rooms(RoomsCmd::CreateSpace {
                    request,
                    name,
                    topic,
                    access,
                    alias,
                    rooms,
                }) => Some(Sent {
                    request: *request,
                    name: name.clone(),
                    topic: topic.clone(),
                    access: *access,
                    alias: alias.clone(),
                    rooms: rooms.clone(),
                }),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn create_disabled_with_empty_name() {
        let mut state = creating("   ");
        let _ = state.update(Message::CreateConfirm);
        assert!(create_requests(&state.take_outbox()).is_empty());
        assert!(state.creating.is_none());
    }

    #[test]
    fn create_confirm_sends_create_space_trimmed() {
        let mut state = creating("  Team  ");
        let _ = state.update(Message::CreateTopic("  ".to_owned()));
        let _ = state.update(Message::CreateConfirm);
        let requests = create_requests(&state.take_outbox());
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].name, "Team");
        assert_eq!(requests[0].topic, None);
        assert_eq!(requests[0].access, RoomAccess::Private);
        assert_eq!(requests[0].alias, None);
        assert_eq!(
            requests[0].rooms,
            vec![
                t!("w11-spaces-create-room-general"),
                t!("w11-spaces-create-room-random"),
            ]
        );
        // Nothing is sent again while the creation waits.
        let _ = state.update(Message::CreateConfirm);
        assert!(create_requests(&state.take_outbox()).is_empty());

        let mut state = joined_state();
        let _ = state.update(Message::OpenCreateSpace);
        let _ = state.update(Message::CreateName("Team".to_owned()));
        let _ = state.update(Message::CreateTopic(" Our space ".to_owned()));
        let _ = state.update(Message::CreateAccess(RoomAccess::Public));
        let _ = state.update(Message::CreateNext);
        let _ = state.update(Message::CreateAlias(" team ".to_owned()));
        to_rooms(&mut state);
        let _ = state.update(Message::CreateConfirm);
        let requests = create_requests(&state.take_outbox());
        assert_eq!(requests[0].topic.as_deref(), Some("Our space"));
        assert_eq!(requests[0].access, RoomAccess::Public);
        assert_eq!(requests[0].alias.as_deref(), Some("team"));
    }

    #[test]
    fn wizard_starts_on_access_step() {
        let mut state = joined_state();
        let _ = state.update(Message::OpenCreateSpace);
        assert_eq!(
            state.create.as_ref().map(|create| create.step),
            Some(Step::Access)
        );
        // The name is not asked yet: Next goes to the details, and confirm does nothing here.
        let _ = state.update(Message::CreateConfirm);
        assert!(create_requests(&state.take_outbox()).is_empty());
        let _ = state.update(Message::CreateNext);
        assert_eq!(
            state.create.as_ref().map(|create| create.step),
            Some(Step::Details)
        );
    }

    #[test]
    fn details_need_a_name() {
        let mut state = joined_state();
        let _ = state.update(Message::OpenCreateSpace);
        let _ = state.update(Message::CreateNext);
        let _ = state.update(Message::CreateName("  ".to_owned()));
        let _ = state.update(Message::CreateNext);
        assert_eq!(
            state.create.as_ref().map(|create| create.step),
            Some(Step::Details)
        );
    }

    #[test]
    fn public_requires_address() {
        let mut state = joined_state();
        let _ = state.update(Message::OpenCreateSpace);
        let _ = state.update(Message::CreateName("Team".to_owned()));
        // The address follows the name, so the user clears it to have none.
        let _ = state.update(Message::CreateAlias(String::new()));
        let _ = state.update(Message::CreateAccess(RoomAccess::Public));
        let _ = state.update(Message::CreateNext);
        let _ = state.update(Message::CreateNext);
        assert_eq!(
            state.create.as_ref().map(|create| create.step),
            Some(Step::Details)
        );
        let _ = state.update(Message::CreateAlias("  ".to_owned()));
        let _ = state.update(Message::CreateNext);
        assert_eq!(
            state.create.as_ref().map(|create| create.step),
            Some(Step::Details)
        );
        let _ = state.update(Message::CreateAlias("team".to_owned()));
        let _ = state.update(Message::CreateNext);
        assert_eq!(
            state.create.as_ref().map(|create| create.step),
            Some(Step::Rooms)
        );
    }

    #[test]
    fn private_skips_address() {
        let mut state = joined_state();
        let _ = state.update(Message::OpenCreateSpace);
        let _ = state.update(Message::CreateName("Team".to_owned()));
        let _ = state.update(Message::CreateNext);
        let _ = state.update(Message::CreateNext);
        assert_eq!(
            state.create.as_ref().map(|create| create.step),
            Some(Step::Rooms)
        );
    }

    #[test]
    fn back_keeps_values() {
        let mut state = creating("Team");
        let _ = state.update(Message::CreateRoom(0, "Lobby".to_owned()));
        let _ = state.update(Message::CreateBack);
        assert_eq!(
            state.create.as_ref().map(|create| create.step),
            Some(Step::Details)
        );
        let _ = state.update(Message::CreateBack);
        assert_eq!(
            state.create.as_ref().map(|create| create.step),
            Some(Step::Access)
        );
        let _ = state.update(Message::CreateBack);
        assert_eq!(
            state.create.as_ref().map(|create| create.step),
            Some(Step::Access)
        );
        to_rooms(&mut state);
        let create = state.create.as_ref().expect("the form stays open");
        assert_eq!(create.name, "Team");
        assert_eq!(create.rooms[0], "Lobby");
    }

    #[test]
    fn create_sends_rooms_and_alias() {
        let mut state = joined_state();
        let _ = state.update(Message::OpenCreateSpace);
        let _ = state.update(Message::CreateName("Team".to_owned()));
        let _ = state.update(Message::CreateAccess(RoomAccess::Public));
        let _ = state.update(Message::CreateNext);
        let _ = state.update(Message::CreateAlias("team".to_owned()));
        to_rooms(&mut state);
        let _ = state.update(Message::CreateRoom(0, "Lobby".to_owned()));
        let _ = state.update(Message::CreateRoom(1, "  ".to_owned()));
        let _ = state.update(Message::CreateRoom(2, " Music ".to_owned()));
        let _ = state.update(Message::CreateConfirm);
        let requests = create_requests(&state.take_outbox());
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].access, RoomAccess::Public);
        assert_eq!(requests[0].alias.as_deref(), Some("team"));
        assert_eq!(
            requests[0].rooms,
            vec!["Lobby".to_owned(), "Music".to_owned()]
        );
    }

    #[test]
    fn private_sends_no_alias() {
        let mut state = joined_state();
        let _ = state.update(Message::OpenCreateSpace);
        let _ = state.update(Message::CreateName("Team".to_owned()));
        let _ = state.update(Message::CreateAlias("team".to_owned()));
        to_rooms(&mut state);
        let _ = state.update(Message::CreateConfirm);
        let requests = create_requests(&state.take_outbox());
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].alias, None);
    }

    #[test]
    fn confirm_only_on_last_step() {
        let mut state = joined_state();
        let _ = state.update(Message::OpenCreateSpace);
        let _ = state.update(Message::CreateName("Team".to_owned()));
        let _ = state.update(Message::CreateNext);
        let _ = state.update(Message::CreateConfirm);
        assert!(create_requests(&state.take_outbox()).is_empty());
        assert!(state.creating.is_none());
    }

    #[test]
    fn create_error_keeps_form() {
        let mut state = creating("Team");
        let _ = state.update(Message::CreateConfirm);
        let request = create_requests(&state.take_outbox())[0].request;
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Forbidden,
        });
        let create = state.create.as_ref().expect("the form stays open");
        assert!(create.failed);
        assert_eq!(create.step, Step::Details);
        assert!(state.creating.is_none());
        assert_eq!(create.name, "Team");
    }

    #[test]
    fn create_success_selects_space_when_listed() {
        let mut state = creating("Team");
        let _ = state.update(Message::CreateConfirm);
        let request = create_requests(&state.take_outbox())[0].request;
        state.on_event(&Event::Rooms(RoomsEvt::RoomCreated {
            request,
            room: RoomId::from("!new:x"),
        }));
        assert!(state.create.is_none());
        // Not in the list yet: nothing is selected.
        assert_eq!(
            state.scope(),
            &SpaceScope::Home {
                show_all_rooms: false
            }
        );
        state.on_spaces(ListDiff::Reset(vec![
            space("!a:x", &[]),
            space("!b:x", &[]),
            space("!new:x", &[]),
        ]));
        assert_eq!(state.scope(), &SpaceScope::Space(RoomId::from("!new:x")));
        assert_eq!(state.explored(), Some(&RoomId::from("!new:x")));
        assert!(state.select_when_joined.is_none());
        assert!(
            state
                .take_intents()
                .contains(&Intent::Explore(RoomId::from("!new:x")))
        );
    }

    #[test]
    fn failed_first_room_is_reported_after_the_space() {
        let mut state = creating("Team");
        let _ = state.update(Message::CreateConfirm);
        let request = create_requests(&state.take_outbox())[0].request;
        for name in ["Random", "Support"] {
            state.on_event(&Event::Rooms(RoomsEvt::SpaceRoomFailed {
                request,
                name: name.to_owned(),
                kind: ErrorKind::Forbidden,
            }));
        }
        assert!(state.take_intents().is_empty(), "reported with the answer");
        state.on_event(&Event::Rooms(RoomsEvt::RoomCreated {
            request,
            room: RoomId::from("!new:x"),
        }));
        let intents = state.take_intents();
        assert_eq!(
            intents
                .iter()
                .filter(|intent| matches!(intent, Intent::Error(_)))
                .collect::<Vec<_>>(),
            vec![&Intent::Error(t!(
                "w11-space-rooms-failed",
                names = "Random, Support"
            ))]
        );
        assert!(state.create.is_none(), "the form closes with the space");
        assert!(state.failed_rooms.is_empty());
    }

    #[test]
    fn create_success_already_listed_selects_at_once() {
        let mut state = joined_state();
        state.on_spaces(ListDiff::Reset(vec![
            space("!a:x", &[]),
            space("!b:x", &[]),
            space("!new:x", &[]),
        ]));
        let _ = state.update(Message::OpenCreateSpace);
        let _ = state.update(Message::CreateName("Team".to_owned()));
        to_rooms(&mut state);
        let _ = state.update(Message::CreateConfirm);
        let request = create_requests(&state.take_outbox())[0].request;
        state.on_event(&Event::Rooms(RoomsEvt::RoomCreated {
            request,
            room: RoomId::from("!new:x"),
        }));
        assert_eq!(state.explored(), Some(&RoomId::from("!new:x")));
        assert!(state.select_when_joined.is_none());
    }

    #[test]
    fn unknown_create_answer_is_ignored() {
        let mut state = creating("Team");
        let _ = state.update(Message::CreateConfirm);
        state.take_outbox();
        state.on_event(&Event::Rooms(RoomsEvt::RoomCreated {
            request: RequestId::next(),
            room: RoomId::from("!new:x"),
        }));
        assert!(state.creating.is_some());
        assert!(state.select_when_joined.is_none());
    }

    #[test]
    fn open_create_closes_explore() {
        let mut state = exploring();
        let _ = state.update(Message::OpenCreateSpace);
        assert!(state.explored().is_none());
        assert!(state.create.is_some());
        assert!(state.main_page_open());
        assert!(state.take_intents().contains(&Intent::CloseExplore));
    }

    /// The request of a form sent with `Message::CreateConfirm` from `state`.
    fn confirm(state: &mut State) -> RequestId {
        let _ = state.update(Message::CreateConfirm);
        create_requests(&state.take_outbox())[0].request
    }

    #[test]
    fn create_cancel_while_sending_is_ignored() {
        let mut state = creating("Team");
        confirm(&mut state);
        let _ = state.update(Message::CreateCancel);
        assert!(state.create.is_some());
        assert!(state.creating.is_some());
    }

    #[test]
    fn create_edit_while_sending_is_ignored() {
        let mut state = creating("Team");
        confirm(&mut state);
        let _ = state.update(Message::CreateName("Other".to_owned()));
        let _ = state.update(Message::CreateAccess(RoomAccess::Public));
        let create = state.create.as_ref().expect("the form stays open");
        assert_eq!(create.name, "Team");
        assert_eq!(create.access, RoomAccess::Private);
    }

    #[test]
    fn explore_drops_create_form() {
        let mut state = creating("Team");
        let request = confirm(&mut state);
        let _ = state.update(Message::Explore(RoomId::from("!a:x")));
        assert!(state.create.is_none());
        // The creation still waits: its answer is not lost.
        assert_eq!(state.creating, Some(request));
    }

    #[test]
    fn create_answer_after_form_closed_still_selects_space() {
        let mut state = creating("Team");
        let request = confirm(&mut state);
        let _ = state.update(Message::Explore(RoomId::from("!a:x")));
        state.on_event(&Event::Rooms(RoomsEvt::RoomCreated {
            request,
            room: RoomId::from("!new:x"),
        }));
        assert!(state.creating.is_none());
        assert_eq!(state.select_when_joined, Some(RoomId::from("!new:x")));
        state.on_spaces(ListDiff::Reset(vec![
            space("!a:x", &[]),
            space("!new:x", &[]),
        ]));
        assert_eq!(state.explored(), Some(&RoomId::from("!new:x")));
        assert_eq!(state.scope(), &SpaceScope::Space(RoomId::from("!new:x")));
    }

    #[test]
    fn create_error_after_form_closed_is_dropped() {
        let mut state = creating("Team");
        let request = confirm(&mut state);
        let _ = state.update(Message::Explore(RoomId::from("!a:x")));
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Forbidden,
        });
        assert!(state.creating.is_none());
        assert!(state.create.is_none());
        assert!(state.select_when_joined.is_none());
    }

    #[test]
    fn reset_clears_create_state() {
        // A creation waits, with its form open.
        let mut state = creating("Team");
        confirm(&mut state);
        state.reset();
        assert!(state.create.is_none());
        assert!(state.creating.is_none());

        // A space was created and waits for the list: the selection is forgotten too.
        let mut state = creating("Team");
        let request = confirm(&mut state);
        state.on_event(&Event::Rooms(RoomsEvt::RoomCreated {
            request,
            room: RoomId::from("!new:x"),
        }));
        assert!(state.select_when_joined.is_some());
        state.reset();
        assert!(state.select_when_joined.is_none());
    }

    #[test]
    fn navigation_clears_pending_selection() {
        let mut state = creating("Team");
        let request = confirm(&mut state);
        state.on_event(&Event::Rooms(RoomsEvt::RoomCreated {
            request,
            room: RoomId::from("!new:x"),
        }));
        // The user goes Home before the space shows up in the list: it is not selected later.
        let _ = state.update(Message::SelectHome);
        assert!(state.select_when_joined.is_none());
        state.on_spaces(ListDiff::Reset(vec![
            space("!a:x", &[]),
            space("!new:x", &[]),
        ]));
        assert_eq!(
            state.scope(),
            &SpaceScope::Home {
                show_all_rooms: false
            }
        );
        assert!(state.explored().is_none());
    }

    #[test]
    fn refused_move_raises_error_intent() {
        let mut state = three_roots();
        let _ = state.update(Message::Move(RoomId::from("!a:x"), 2));
        let (request, _, _) = move_requests(&state.take_outbox())[0].clone();
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Forbidden,
        });
        assert_eq!(
            state.take_intents(),
            vec![Intent::Error(t!("w11-space-move-failed"))]
        );
    }

    #[test]
    fn address_follows_name_until_edited() {
        let mut state = State::default();
        state.set_own_user(Some(&UserId::from("@me:example.org")));
        let _ = state.update(Message::OpenCreateSpace);
        let _ = state.update(Message::CreateAccess(RoomAccess::Public));
        let _ = state.update(Message::CreateName("Team Ops!".to_owned()));
        assert_eq!(address_of(&state), "#team-ops:example.org");
        let _ = state.update(Message::CreateName("Team Ops 2".to_owned()));
        assert_eq!(address_of(&state), "#team-ops-2:example.org");

        // Once edited by hand, the name no longer changes the address.
        let _ = state.update(Message::CreateAlias("#my-own:example.org".to_owned()));
        let _ = state.update(Message::CreateName("Other".to_owned()));
        assert_eq!(address_of(&state), "#my-own:example.org");
        // The local part is what is sent.
        let _ = state.update(Message::CreateNext);
        let _ = state.update(Message::CreateNext);
        let _ = state.update(Message::CreateConfirm);
        let requests = create_requests(&state.take_outbox());
        assert_eq!(requests[0].alias.as_deref(), Some("my-own"));
    }

    #[test]
    fn address_shows_server_suffix() {
        assert_eq!(address("team", Some("example.org")), "#team:example.org");
        assert_eq!(address("team", None), "#team");
        assert_eq!(address("", Some("example.org")), "");
        assert_eq!(address_local("#team:example.org"), "team");
        assert_eq!(address_local(" team "), "team");
        assert_eq!(address_from_name("Ünïcode & Co."), "ncode--co.");

        let mut state = State::default();
        state.set_own_user(Some(&UserId::from("@me:example.org")));
        let _ = state.update(Message::OpenCreateSpace);
        let _ = state.update(Message::CreateName("Team".to_owned()));
        assert_eq!(address_of(&state), "#team:example.org");
    }

    /// The address shown in the create form (empty when there is no form).
    fn address_of(state: &State) -> String {
        state
            .create
            .as_ref()
            .map(|create| create.alias.clone())
            .unwrap_or_default()
    }
}
