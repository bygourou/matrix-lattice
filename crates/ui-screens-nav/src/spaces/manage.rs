use super::*;

impl State {
    /// Whether our power level reaches the one that adds and removes children of the explored
    /// space. `false` when no page is open, or while our levels are not read.
    pub(super) fn can_manage(&self) -> bool {
        self.explored
            .as_ref()
            .is_some_and(|explored| explored.can_manage)
    }

    /// Whether the explored space can be invited to: our level reaches the invite level.
    pub(super) fn can_invite(&self) -> bool {
        self.explored
            .as_ref()
            .is_some_and(|explored| explored.can_invite)
    }

    /// Closes the explore page, if one is open. The picker goes with it.
    pub(super) fn close_explore(&mut self) {
        self.adding = None;
        if self.explored.take().is_some() {
            self.intents.push(Intent::CloseExplore);
        }
    }

    /// Empties the explored hierarchy and bumps the generation, so that the app restarts the
    /// subscription and the list is read again from the first page.
    pub(super) fn refresh_explored(&mut self) {
        self.generation += 1;
        if let Some(explored) = self.explored.as_mut() {
            explored.list = ListState::new(Vec::new());
            explored.loaded = false;
            explored.page = None;
        }
    }

    /// Asks the core to remove `room` from the explored space. Nothing happens while the removal
    /// of that room is still running.
    pub(super) fn remove_child(&mut self, room: RoomId) {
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
    pub(super) fn removing(&self, room: &RoomId) -> bool {
        self.pending
            .values()
            .any(|pending| matches!(pending, Pending::RemoveChild(removing) if removing == room))
    }

    /// Ticks or unticks a room of the picker. Nothing changes while adds are waiting.
    pub(super) fn toggle_add(&mut self, room: RoomId) {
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
    pub(super) fn confirm_add(&mut self) {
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
    pub(super) fn cancel_add(&mut self) {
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
    pub(super) fn open_create(&mut self) {
        if self.creating.is_some() {
            return;
        }
        self.close_explore();
        self.create = Some(CreateSpace::default());
    }

    /// Applies an edit of the form. Nothing changes while a creation waits.
    pub(super) fn edit_create(&mut self, edit: impl FnOnce(&mut CreateSpace)) {
        if self.creating.is_some() {
            return;
        }
        if let Some(create) = self.create.as_mut() {
            edit(create);
        }
    }

    /// Closes the form, unless a creation waits: the form stays until its answer.
    pub(super) fn cancel_create(&mut self) {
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
    #[cfg(any(test, feature = "test-util"))]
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
    pub(super) fn next_create(&mut self) {
        if self.creating.is_some() {
            return;
        }
        let Some(create) = self.create.as_mut() else {
            return;
        };
        match create.step {
            Step::Access => create.step = Step::Details,
            Step::Details if create.details_valid() => create.step = Step::Rooms,
            Step::Details if create.name.trim().is_empty() => create.name_missing = true,
            Step::Details | Step::Rooms => {}
        }
    }

    /// Goes back to the previous step of the form. Nothing happens while a creation waits.
    pub(super) fn back_create(&mut self) {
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
    pub(super) fn confirm_create(&mut self) {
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
    pub(super) fn select_created(&mut self) {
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
    pub(super) fn add_answered(&mut self, request: &RequestId, added: bool) -> bool {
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
    pub(super) fn footer(&self) -> Footer {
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
    pub(super) fn join(&mut self, room: RoomId) {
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
    pub(super) fn refresh_rows(&mut self) {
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
    pub(super) fn leave(&mut self, space: RoomId) {
        let request = RequestId::next();
        self.leave_failed = false;
        self.pending.insert(request, Pending::Leave(space.clone()));
        self.outbox.push(Command::Rooms(RoomsCmd::Leave {
            request,
            room: space,
        }));
    }

    /// Asks the core for the next page of the explored hierarchy.
    pub(super) fn load_more(&mut self) {
        if let Some(explored) = &self.explored {
            self.outbox
                .push(Command::Rooms(RoomsCmd::LoadMoreSpaceChildren {
                    space: explored.space.clone(),
                }));
        }
    }

    /// Whether a join of `room` is waiting for its answer.
    pub(super) fn joining(&self, room: &RoomId) -> bool {
        self.pending
            .values()
            .any(|pending| matches!(pending, Pending::Join(joining) if joining == room))
    }

    /// Whether the last join of `room` failed.
    pub(super) fn join_failed(&self, room: &RoomId) -> bool {
        self.join_failed.contains(room)
    }

    /// Whether the room is joined, as the hierarchy says.
    pub(super) fn joined(child: &SpaceChild) -> bool {
        child.membership == Some(Membership::Joined)
    }

    /// The children of the explored hierarchy to show: the space itself is left out.
    pub(super) fn visible_children(&self) -> Vec<&SpaceChild> {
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
    pub(super) fn scroll_list(&mut self, message: virtual_list::Message) -> Task<Message> {
        match self.explored.as_mut() {
            Some(explored) => explored.list.update(message).map(Message::List),
            None => Task::none(),
        }
    }

    /// The top-level spaces in the order the bar shows them: the order being shown while a move
    /// is pending, else the core's.
    pub(super) fn root_ids(&self) -> Vec<RoomId> {
        match &self.root_order {
            Some(order) => order.clone(),
            None => self.core_root_ids(),
        }
    }

    /// The top-level spaces in the core's order, as the bar lays them out.
    pub(super) fn core_root_ids(&self) -> Vec<RoomId> {
        bar::rows(&self.spaces, &HashSet::new(), &[])
            .iter()
            .filter(|row| row.depth == 0)
            .map(|row| row.space.id.clone())
            .collect()
    }

    /// Whether a move waits for the core's answer.
    pub(super) fn moving(&self) -> bool {
        self.pending
            .values()
            .any(|pending| matches!(pending, Pending::Move(_)))
    }

    /// Drops the displayed order once the core shows it, or once the list changed with no move
    /// waiting: the core's order is the one to show then. While a move waits and the list has not
    /// changed yet, the displayed order stays.
    pub(super) fn settle_root_order(&mut self, list_changed: bool) {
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
    pub(super) fn move_root(&mut self, space: RoomId, to: usize) {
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
    pub(super) fn drag_start(&mut self, space: RoomId) {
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
    pub(super) fn drag_over(&mut self, slot: usize) {
        if let Some(drag) = self.drag.as_mut() {
            drag.slot = slot;
        }
    }

    /// Ends the drag: the space moves to the slot it hovers (see [`drag::target`]).
    pub(super) fn drag_drop(&mut self) {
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
    pub(super) fn drop_slot(&self) -> Option<usize> {
        let drag = self.drag.as_ref()?;
        let order = self.root_ids();
        let from = order.iter().position(|id| id == &drag.space)?;
        (drag::target(from, drag.slot) != from).then_some(drag.slot)
    }
}
