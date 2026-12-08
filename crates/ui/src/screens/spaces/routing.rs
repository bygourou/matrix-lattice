use super::*;

impl State {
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
            Message::SelectSpace(space) if self.is_invited(&space) => {
                // An invite has no rooms to show: the room list scope goes home, where the
                // invite is listed, and the app opens it with its Accept / Decline buttons.
                let home = self.home_scope();
                self.set_scope(home);
                self.intents.push(Intent::OpenRoom(space));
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
                    create.name_missing = false;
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
}
