use super::*;

impl State {
    /// The core events the room view itself handles. Returns the task of the timeline scroll
    /// a jump asks for.
    pub(super) fn on_own_event(&mut self, event: &Event) -> Task<Message> {
        self.invite.on_event(event);
        // Removed while the room was open and no longer in the room list (see `listed`).
        if let Event::Rooms(RoomsEvt::Removal {
            room,
            removal: Some(removal),
            ..
        }) = event
            && self.current() == Some(room)
            && self
                .room
                .as_ref()
                .is_some_and(|open| open.membership == Membership::Joined)
        {
            self.show_removed(removal.banned);
        }
        if let Event::Crypto(evt) = event {
            self.tiles.on_crypto(evt);
        }
        match event {
            Event::Timeline(TimelineEvt::ImagePacks { request, packs, .. })
                if Some(*request) == self.names_request =>
            {
                self.names_request = None;
                self.tiles.set_emoji_names(packs);
                Task::none()
            }
            Event::Error {
                request: Some(request),
                ..
            } if Some(*request) == self.names_request => {
                self.names_request = None;
                Task::none()
            }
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
                self.resume_page_done(*hit_start)
            }
            Event::Error {
                request: Some(request),
                ..
            } if Some(*request) == self.paginate_request => {
                self.paginate_request = None;
                self.list.finish_edge(Edge::Start);
                self.resume_page_done(true)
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
            Event::Timeline(TimelineEvt::FullyRead {
                request,
                room,
                event,
            }) if self.unread_request == Some(*request) => {
                self.unread_request = None;
                if self.current() == Some(room) {
                    self.first_unread = event.clone();
                    self.divider_after = event.clone();
                    self.refresh_derived();
                }
                Task::none()
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.unread_request == Some(*request) => {
                self.unread_request = None;
                tracing::debug!("the read marker of the opened room could not be loaded");
                Task::none()
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.fully_read == Some(*request) => {
                self.fully_read = None;
                tracing::debug!("the read marker could not be loaded");
                Task::none()
            }
            // The server cannot say that a typing user stopped: while it is unreachable the line
            // would stay forever. The next typing event from the server brings it back.
            Event::Rooms(RoomsEvt::SyncState(status))
                if status.is_degraded() && !self.typing.is_empty() =>
            {
                self.typing.clear();
                self.refresh_derived();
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
            Event::Rooms(RoomsEvt::Permissions {
                request,
                permissions,
            }) if Some(*request) == self.permissions_request => {
                self.permissions_request = None;
                let can_redact = permissions.own_level >= permissions.defaults.redact;
                self.actions.set_can_redact(can_redact);
                Task::none()
            }
            Event::Error {
                request: Some(request),
                ..
            } if Some(*request) == self.permissions_request => {
                self.permissions_request = None;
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
    pub(super) fn is_sending(&self, key: &EventKey) -> bool {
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
    pub(super) fn open_reaction_picker(&mut self, target: actions::Target) -> Task<Message> {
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
    pub(super) fn packs_arrived(&mut self, packs: &[ImagePack]) {
        self.packs_request = None;
        if let Some((_, picker)) = self.reaction_picker.as_mut() {
            picker.set_packs(packs.to_vec());
            let commands = picker_wants(&mut self.picker_emoji, picker);
            self.outbox.extend(commands);
        }
    }

    /// Applies a message of the reaction picker. A choice toggles its reaction on the message
    /// and closes the picker; the glyph also goes to the recent reactions.
    pub(super) fn picker_update(&mut self, message: emoji_picker::Message) -> Task<Message> {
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
    pub(super) fn toggle_reaction(&mut self, target: &actions::Target, reaction: String) {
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
                    actions::Intent::SaveMedia { source, name } => {
                        Intent::SaveMedia { source, name }
                    }
                    actions::Intent::CopyImage(source) => Intent::CopyImage(source),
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
        Subscription::batch([
            event::listen_with(file_dropped),
            picker,
            motion,
            self.user_moves(),
        ])
    }
}
