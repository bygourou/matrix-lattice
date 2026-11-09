//! Space bar and space home (W6, task 6.9a). The bar lists the joined spaces as a tree under a
//! Home button: a click on Home or on a space sends the scope to the core, and the room list
//! follows it. A space's explore page lists its hierarchy, paginated, with Join and View buttons.
//!
//! The app feeds the spaces list ([`State::on_spaces`]), the hierarchy of the explored space
//! ([`State::on_children`], for the space that [`Intent::Explore`] asked for) and the core events
//! ([`State::on_event`]). Commands go out through [`State::take_outbox`], requests to the app
//! through [`State::take_intents`]. The bar is [`State::view_bar`], the explore page is
//! [`State::view_explore`]; [`State::view`] is the bar.

mod bar;
mod explore;

use std::collections::{HashMap, HashSet};

use iced::{Element, Point, Task};
use lattice_core::api::rooms::{
    Membership, RoomsCmd, RoomsEvt, SpaceChild, SpaceScope, SpaceSummary,
};
use lattice_core::api::{Command, Event, ListDiff, RequestId, RoomId};

/// Screen state.
#[derive(Debug)]
pub struct State {
    /// The joined spaces, in the core's order (the `Spaces` list).
    spaces: Vec<SpaceSummary>,
    /// The scope the core shows: the home or one space.
    scope: SpaceScope,
    /// Whether the home also shows the rooms of the spaces. Kept while a space is selected, so
    /// that going back home keeps the choice.
    show_all_rooms: bool,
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
    /// The rows of the bar, cached: recomputed when the spaces or the expanded ones change.
    rows: Vec<Shown>,
    /// Where each joined space is in `spaces`, by ID (rebuilt with `rows`).
    index: HashMap<RoomId, usize>,
    /// The space whose leave waits for the confirmation, if any.
    confirm_leave: Option<RoomId>,
    /// Whether the last leave failed, until the next action.
    leave_failed: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            spaces: Vec::new(),
            scope: SpaceScope::Home {
                show_all_rooms: false,
            },
            show_all_rooms: false,
            expanded: HashSet::new(),
            menu: None,
            explored: None,
            pending: HashMap::new(),
            join_failed: HashSet::new(),
            outbox: Vec::new(),
            intents: Vec::new(),
            rows: Vec::new(),
            index: HashMap::new(),
            confirm_leave: None,
            leave_failed: false,
        }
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
struct Explored {
    /// The space explored.
    space: RoomId,
    /// Its hierarchy so far, the space itself included.
    children: Vec<SpaceChild>,
    /// Whether the hierarchy got its first diff.
    loaded: bool,
}

/// A request the screen sent and waits for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Pending {
    /// Joining a room of the explored hierarchy.
    Join(RoomId),
    /// Leaving a space.
    Leave(RoomId),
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
}

impl State {
    /// Applies a diff of the joined spaces. When the space shown is no longer joined, the core
    /// goes back to the home; when the explored space is no longer joined, the explore page
    /// closes. A diff that does not apply empties the list, and then only the home check runs:
    /// the explore page stays open, since the next diff is a reset.
    pub fn on_spaces(&mut self, diff: ListDiff<SpaceSummary>) {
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
        if let Err(error) = diff.apply(&mut explored.children) {
            tracing::warn!(%error, "space hierarchy diff did not apply");
            explored.children.clear();
        }
        explored.loaded = true;
    }

    /// Applies a core event: the answers of the join and leave requests. A failed join is shown
    /// on its row, a failed leave under the bar.
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Rooms(RoomsEvt::Joined { request, .. }) => {
                if let Some(Pending::Join(room)) = self.pending.remove(request) {
                    self.join_failed.remove(&room);
                }
            }
            Event::Rooms(RoomsEvt::ActionDone { request }) => {
                self.pending.remove(request);
            }
            Event::Error {
                request: Some(request),
                ..
            } => match self.pending.remove(request) {
                Some(Pending::Join(room)) => {
                    self.join_failed.insert(room);
                }
                Some(Pending::Leave(_)) => self.leave_failed = true,
                None => {}
            },
            _ => {}
        }
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        if !matches!(message, Message::OpenMenu(..)) {
            self.menu = None;
        }
        self.leave_failed = false;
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
            Message::ToggleShowAll => {
                self.show_all_rooms = !self.show_all_rooms;
                let home = self.home_scope();
                self.set_scope(home);
            }
            Message::OpenMenu(target, at) => self.menu = Some(OpenMenu { target, at }),
            Message::CloseMenu => {}
            Message::Explore(space) => self.explore(space),
            Message::CloseExplore => self.close_explore(),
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

    /// Renders the space bar. Same as [`State::view_bar`].
    pub fn view(&self) -> Element<'_, Message> {
        self.view_bar()
    }

    /// Renders the space bar: the Home button, then the spaces as a tree.
    pub fn view_bar(&self) -> Element<'_, Message> {
        bar::view(self)
    }

    /// Renders the explore page of the explored space (an empty element when none is open).
    pub fn view_explore(&self) -> Element<'_, Message> {
        explore::view(self)
    }

    /// The scope of the home, with the current choice for the spaces' rooms.
    fn home_scope(&self) -> SpaceScope {
        SpaceScope::Home {
            show_all_rooms: self.show_all_rooms,
        }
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
        self.explored = Some(Explored {
            space: space.clone(),
            children: Vec::new(),
            loaded: false,
        });
        self.intents.push(Intent::Explore(space));
    }

    /// Closes the explore page, if one is open.
    fn close_explore(&mut self) {
        if self.explored.take().is_some() {
            self.intents.push(Intent::CloseExplore);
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
        self.rows = bar::rows(&self.spaces, &self.expanded)
            .iter()
            .map(|row| Shown {
                id: row.space.id.clone(),
                depth: row.depth,
                expandable: row.expandable,
                expanded: row.expanded,
            })
            .collect();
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
            .children
            .iter()
            .filter(|child| child.room != explored.space)
            .collect()
    }
}

/// The server name of a room or space ID (`!id:server` gives `server`).
fn server_name(id: &RoomId) -> Option<String> {
    id.as_str()
        .split_once(':')
        .map(|(_, server)| server.to_owned())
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
        let _ = state.update(Message::ToggleShowAll);
        assert_eq!(
            scopes(state.take_outbox()),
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
    fn server_name_is_after_the_colon() {
        assert_eq!(
            server_name(&RoomId::from("!a:example.org")),
            Some("example.org".to_owned())
        );
        assert_eq!(server_name(&RoomId::from("!nocolon")), None);
    }
}
