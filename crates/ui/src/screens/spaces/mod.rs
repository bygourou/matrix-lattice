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
mod manage;
mod threads_centre;

use std::collections::{HashMap, HashSet};

use iced::{Element, Point, Task};
use lattice_core::api::rooms::{
    HierarchyPage, Membership, Permissions, RoomAccess, RoomSummary, RoomsCmd, RoomsEvt,
    SpaceChild, SpaceScope, SpaceSummary, UnreadThreadRoom,
};
use lattice_core::api::settings::{ALL_ROOMS_IN_HOME, SettingLevel, SettingsCmd, SettingsEvt};
use lattice_core::api::{Command, Event, ListDiff, RequestId, RoomId, UserId};

use drag::Drag;

use crate::app;
use crate::screens::extras::streamer;
use crate::t;
use crate::widgets::modal;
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
    /// The request for the rooms the picker offers, while the core answers it.
    candidates: Option<RequestId>,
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
    /// The threads activity centre: the rooms with unread threads and its popup (W16.3).
    threads: threads_centre::ThreadsCentre,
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
            candidates: None,
            create: None,
            creating: None,
            failed_rooms: Vec::new(),
            select_when_joined: None,
            own_server: None,
            // Private until the app says otherwise: the receipts are then never public by mistake.
            private_receipts: true,
            threads: threads_centre::ThreadsCentre::default(),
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
    /// Whether our power level reaches the one that invites users to the space. `false` until the
    /// levels are read.
    can_invite: bool,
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
    /// Opens the invite dialog for the space (the room invite dialog, for the space).
    Invite(RoomId),
    /// Asks the core for the next page of the explored hierarchy.
    LoadMore,
    /// Removes a room from the explored space.
    RemoveChild(RoomId),
    /// Opens the picker of the rooms to add to the explored space.
    AddExisting,
    /// Opens the create-room dialog, with the explored space as the room's space.
    NewRoom(RoomId),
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
    /// Opens or closes the threads popup (the button of the bar).
    ThreadsToggle,
    /// Closes the threads popup (a press outside it, or a row chosen).
    ThreadsClose,
    /// Opens the room with unread threads in its threads panel; closes the popup.
    ThreadsOpen(RoomId),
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
    /// Opens the invite dialog of a space.
    Invite(RoomId),
    /// Opens the create-room dialog for a room that joins the space.
    NewRoom(RoomId),
    /// Opens a room with unread threads, with its threads panel shown once the room is open.
    OpenThread(RoomId),
    /// An action failed and the user should know: the app shows this text as an error toast.
    Error(String),
}

impl State {
    /// Applies a diff of the rooms with unread threads (the `UnreadThreads` list).
    pub fn on_unread_threads(&mut self, diff: ListDiff<UnreadThreadRoom>) {
        self.threads.on_diff(diff);
    }

    /// Whether the threads popup is open.
    pub fn threads_open(&self) -> bool {
        self.threads.is_open()
    }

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

    /// Reads our power levels again when the last read failed. The read fails while the space's
    /// state is not synced yet, and an empty hierarchy sends no diff to retry on, so the retry runs
    /// on the next core event instead. The answers to the read itself are left alone: a failed read
    /// would otherwise retry forever.
    fn retry_permissions(&mut self, event: &Event) {
        if matches!(
            event,
            Event::Error { .. } | Event::Rooms(RoomsEvt::Permissions { .. })
        ) {
            return;
        }
        let Some(explored) = self.explored.as_mut() else {
            return;
        };
        if !explored.permissions_failed {
            return;
        }
        let request = RequestId::next();
        explored.permissions_failed = false;
        explored.permissions = Some(request);
        self.outbox.push(Command::Rooms(RoomsCmd::GetPermissions {
            request,
            room: explored.space.clone(),
        }));
    }

    /// Applies a core event: the pagination of the explored hierarchy, and the answers of the
    /// join, leave, remove and add requests. A failed join is shown on its row, a failed leave
    /// under the bar, a failed remove on its row, a failed add in the picker.
    pub fn on_event(&mut self, event: &Event) {
        self.retry_permissions(event);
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
            Event::Rooms(RoomsEvt::SpaceCandidates {
                request,
                space,
                rooms,
            }) => {
                if self.candidates == Some(*request) && self.explored() == Some(space) {
                    self.candidates = None;
                    self.open_add_existing(rooms);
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
                    explored.can_invite = permissions.own_level >= permissions.defaults.invite;
                }
            }
            Event::Error {
                request: Some(request),
                kind,
                ..
            } => {
                if self.candidates == Some(*request) {
                    self.candidates = None;
                    self.intents
                        .push(Intent::Error(t!("w16-spaces-candidates-failed")));
                    return;
                }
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
            Message::Invite(space) => self.intents.push(Intent::Invite(space)),
            Message::LoadMore => self.load_more(),
            Message::RemoveChild(room) => self.remove_child(room),
            Message::NewRoom(space) => self.intents.push(Intent::NewRoom(space)),
            Message::AddExisting => {
                if let Some(space) = self.explored().cloned().filter(|_| self.can_manage()) {
                    self.ask_candidates(space);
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
            Message::ThreadsToggle => self.threads.toggle(),
            Message::ThreadsClose => self.threads.close(),
            Message::ThreadsOpen(room) => {
                self.threads.close();
                self.intents.push(Intent::OpenThread(room));
            }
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

    /// Asks the core for the rooms the picker of `space` offers; the picker opens when the answer
    /// comes (see [`State::on_event`]).
    fn ask_candidates(&mut self, space: RoomId) {
        let request = RequestId::next();
        self.candidates = Some(request);
        self.outbox
            .push(Command::Rooms(RoomsCmd::SpaceCandidates { request, space }));
    }

    /// Opens the picker of the rooms to add to the explored space, with the rooms of `rooms`
    /// (the core's candidates: the joined rooms that are not children of the space). The space
    /// itself and the children loaded are left out again. Nothing happens when no explore page is
    /// open.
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

    /// The leave confirmation of the space whose leave waits, as a dialog for the app to lay
    /// over the window: the rail is too narrow to hold it. `None` when no leave waits.
    pub fn leave_dialog(&self) -> Option<modal::Dialog<'_, app::Message>> {
        let space = self.confirm_leave.as_ref()?;
        let name = self
            .index
            .get(space)
            .and_then(|&at| self.spaces.get(at))
            .map_or_else(|| space.as_str().to_owned(), |space| space.name.clone());
        // Leaving a space leaves only the space (one `Leave`): its rooms stay joined. The
        // dialog says so, as Element's "Don't leave any rooms" choice does.
        let question = iced::widget::column![
            iced::widget::text(t!(
                "w6-spaces-leave-confirm",
                name = streamer::name(&name).into_owned()
            )),
            iced::widget::text(t!("rel-fix-leave-space-keeps-rooms")),
        ]
        .spacing(crate::theme::active().space.x2);
        Some(
            modal::Dialog::new(t!("w6-spaces-leave"), question)
                .secondary(
                    t!("w6-spaces-cancel"),
                    Some(app::Message::Spaces(Message::CancelLeave)),
                )
                .primary(
                    t!("w6-spaces-leave-action"),
                    Some(app::Message::Spaces(Message::ConfirmLeave)),
                )
                .destructive_primary(true),
        )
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
            can_invite: false,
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
mod tests;
