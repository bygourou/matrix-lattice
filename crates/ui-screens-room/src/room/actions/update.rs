use iced::widget::column;

use super::*;

/// What a row shows of its hover bar: the bar, with the reaction picker of the event when it is
/// open, or no bar (a popup covers it). The context menu is there either way.
enum Hover<'a> {
    Bar(Option<Element<'a, room::Message>>),
    Off,
}

impl State {
    /// Handles a message.
    pub fn update(&mut self, message: Message) {
        match message {
            Message::React { target, reaction } => {
                self.outbox
                    .push(Command::Timeline(TimelineCmd::ToggleReaction {
                        request: RequestId::next(),
                        room: target.room,
                        key: target.key,
                        reaction,
                    }));
            }
            Message::ReactMore(_) => self.close_menus(),
            Message::Reply(target) => {
                self.intents.push(Intent::Reply(target.key));
                self.close_menus();
            }
            Message::ReplyInThread(target) => {
                if let EventKey::Remote(root) = target.key {
                    self.intents.push(Intent::OpenThread(root));
                }
                self.close_menus();
            }
            Message::Edit(target) => {
                self.intents.push(Intent::Edit(target.key));
                self.close_menus();
            }
            Message::Quote(text) => {
                self.intents.push(Intent::Quote(text));
                self.close_menus();
            }
            Message::Retry(target) => {
                self.outbox.push(Command::Timeline(TimelineCmd::RetrySend {
                    request: RequestId::next(),
                    room: target.room,
                    key: target.key,
                }));
            }
            Message::Cancel(target) => {
                self.outbox.push(Command::Timeline(TimelineCmd::CancelSend {
                    request: RequestId::next(),
                    room: target.room,
                    key: target.key,
                }));
            }
            Message::OpenMenu { target, at } => {
                self.menu.open(at);
                self.menu_for = Some(target);
                self.options_for = None;
            }
            Message::CloseMenu => self.close_menus(),
            Message::Options { target, open } => {
                if open {
                    self.menu.close();
                    self.menu_for = None;
                    self.options_for = Some(target);
                } else if self.options_for.as_ref() == Some(&target) {
                    self.options_for = None;
                }
            }
            Message::Copy(text) => {
                self.task = Some(iced::clipboard::write(text));
            }
            Message::CopyImage(source) => {
                self.intents.push(Intent::CopyImage(source));
                self.close_menus();
            }
            Message::SaveImage { source, name } => {
                self.intents.push(Intent::SaveMedia { source, name });
                self.close_menus();
            }
            Message::AskRemove(target) => {
                self.pending_remove = Some(target);
                self.remove_reason.clear();
                self.close_menus();
            }
            Message::ConfirmRemove => {
                let reason = std::mem::take(&mut self.remove_reason);
                let reason = Some(reason.trim().to_owned()).filter(|reason| !reason.is_empty());
                if let Some(target) = self.pending_remove.take() {
                    self.outbox.push(Command::Timeline(TimelineCmd::Redact {
                        request: RequestId::next(),
                        room: target.room,
                        key: target.key,
                        reason,
                    }));
                }
            }
            Message::CancelRemove => {
                self.pending_remove = None;
                self.remove_reason.clear();
            }
            Message::RemoveReason(reason) => self.remove_reason = reason,
            Message::Forward(target) => {
                if let Some(message) = message_ref(target, &self.surface) {
                    self.intents.push(Intent::Forward(message));
                }
                self.close_menus();
            }
            Message::Pin(target) => {
                if let EventKey::Remote(event) = target.key {
                    self.outbox.push(Command::Rooms(RoomsCmd::PinEvent {
                        request: RequestId::next(),
                        room: target.room,
                        event,
                    }));
                }
                self.close_menus();
            }
            Message::Unpin(target) => {
                if let EventKey::Remote(event) = target.key {
                    self.outbox.push(Command::Rooms(RoomsCmd::UnpinEvent {
                        request: RequestId::next(),
                        room: target.room,
                        event,
                    }));
                }
                self.close_menus();
            }
            Message::ViewSource(target) => {
                if let Some(message) = message_ref(target, &self.surface) {
                    self.intents.push(Intent::ViewSource(message));
                }
                self.close_menus();
            }
            Message::ViewEditHistory(target) => {
                if let Some(message) = message_ref(target, &self.surface) {
                    self.intents.push(Intent::EditHistory(message));
                }
                self.close_menus();
            }
            Message::Report { target, sender } => {
                if let Some(message) = message_ref(target, &self.surface) {
                    self.intents.push(Intent::Report { message, sender });
                }
                self.close_menus();
            }
            Message::EndPoll(target) => {
                if let Some(message) = message_ref(target, &self.surface) {
                    self.intents.push(Intent::EndPoll(message));
                }
                self.close_menus();
            }
            Message::EditPoll(target) => {
                if let Some(message) = message_ref(target, &self.surface) {
                    self.intents.push(Intent::EditPoll(message));
                }
                self.close_menus();
            }
        }
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes what the actions ask the app to do.
    pub fn take_intents(&mut self) -> Vec<Intent> {
        std::mem::take(&mut self.intents)
    }

    /// Takes the clipboard task of the last copy, if any. The room view returns it from its
    /// `update`, so the app runs it.
    pub fn take_task(&mut self) -> Option<Task<Message>> {
        self.task.take()
    }

    /// Forgets the room the view leaves: no context menu, options menu or removal
    /// confirmation stays open for its events.
    pub fn forget_room(&mut self) {
        self.close_menus();
        self.pending_remove = None;
    }

    /// Offers the actions of a thread rooted on `root`: its messages carry the root.
    pub fn set_thread(&mut self, root: EventId) {
        self.surface = Surface::Thread(root);
    }

    /// Sets the events pinned in the open room: their menu offers Unpin instead of Pin. The room
    /// view calls it when its pinned list changes.
    pub fn set_pinned(&mut self, pinned: HashSet<EventId>) {
        self.pinned = pinned;
    }

    /// Sets whether we may redact others' events in the open room. The room view calls it when
    /// the power levels of the room are read.
    pub fn set_can_redact(&mut self, can_redact: bool) {
        self.can_redact = can_redact;
    }

    /// Whether we may redact others' events (the value `set_can_redact` set).
    #[cfg(test)]
    pub fn can_redact(&self) -> bool {
        self.can_redact
    }

    /// The actions of `event` in this surface, with Unpin in place of Pin when the event is
    /// pinned in the room, and Remove on the others' messages when we may redact them.
    pub(super) fn actions_of(&self, event: &EventItem) -> Actions {
        let mut actions = actions_in(event, &self.surface);
        let report = actions
            .menu
            .iter()
            .position(|entry| *entry == MenuEntry::Report);
        if let (true, Some(report)) = (self.can_redact, report) {
            actions.menu.insert(report, MenuEntry::Remove);
        }
        let pinned = match &event.key {
            EventKey::Remote(id) => self.pinned.contains(id),
            EventKey::Local(_) => false,
        };
        if pinned {
            for entry in &mut actions.menu {
                if *entry == MenuEntry::Pin {
                    *entry = MenuEntry::Unpin;
                }
            }
        }
        actions
    }

    /// Wraps the tile of `event` in `room` with the hover action bar and the context menu.
    /// Events without actions (state events, redacted, undecryptable) get the tile as it is.
    pub fn decorate<'a>(
        &'a self,
        room: &'a RoomId,
        event: &'a EventItem,
        tile: Element<'a, room::Message>,
        ext: &'a Extensions,
        ctx: &ExtCtx<'a>,
    ) -> Element<'a, room::Message> {
        self.decorate_with_picker(room, event, tile, ext, ctx, None)
    }

    /// [`decorate`](Self::decorate) with the reaction `picker` of the event, if its picker is
    /// open. The picker hangs from the bar's React button, and the bar stays shown while it is
    /// open.
    pub fn decorate_with_picker<'a>(
        &'a self,
        room: &'a RoomId,
        event: &'a EventItem,
        tile: Element<'a, room::Message>,
        ext: &'a Extensions,
        ctx: &ExtCtx<'a>,
        picker: Option<Element<'a, room::Message>>,
    ) -> Element<'a, room::Message> {
        self.decorate_inner(room, event, tile, ext, ctx, Hover::Bar(picker))
    }

    /// [`decorate`](Self::decorate) without the hover bar, for a row a popup covers: the bar is
    /// left off, but the row keeps its context menu, so a right click still opens it.
    pub fn decorate_menu_only<'a>(
        &'a self,
        room: &'a RoomId,
        event: &'a EventItem,
        tile: Element<'a, room::Message>,
        ext: &'a Extensions,
        ctx: &ExtCtx<'a>,
    ) -> Element<'a, room::Message> {
        self.decorate_inner(room, event, tile, ext, ctx, Hover::Off)
    }

    /// The row of `event` with its hover bar when `show_bar`, and its context menu either way.
    fn decorate_inner<'a>(
        &'a self,
        room: &'a RoomId,
        event: &'a EventItem,
        tile: Element<'a, room::Message>,
        ext: &'a Extensions,
        ctx: &ExtCtx<'a>,
        hover: Hover<'a>,
    ) -> Element<'a, room::Message> {
        let (show_bar, picker) = match hover {
            Hover::Bar(picker) => (true, picker),
            Hover::Off => (false, None),
        };
        let target = Target {
            room: room.clone(),
            key: event.key.clone(),
        };
        let actions = self.actions_of(event);
        let options_open = self.options_for.as_ref() == Some(&target);
        let picker_open = picker.is_some();
        let menu_open = self.menu_for.as_ref() == Some(&target);
        // The extension entries are built only for the menu that is open (the bar's options
        // menu or the context menu), since they share one list.
        let extra = if options_open || menu_open {
            extension_items(ext, ctx, &target, event)
        } else {
            Vec::new()
        };
        let base = if !show_bar || actions.bar.is_empty() {
            tile
        } else {
            overhang(
                tile,
                bar_content(&target, event, &actions, options_open, &extra, picker),
                options_open || picker_open,
            )
        };
        if actions.menu.is_empty() {
            return base;
        }
        // Only the menu of the event it is open for is built (its payloads are copied then).
        let (state, items) = if menu_open {
            (
                self.menu,
                message_menu(with_extensions(
                    menu_items(&target, &actions.menu, event),
                    extra,
                )),
            )
        } else {
            (ContextMenuState::default(), Menu::new(Vec::new()))
        };
        let opened = target.clone();
        menu::context_menu(
            base,
            items,
            &state,
            move |at| {
                wrap(Message::OpenMenu {
                    target: opened.clone(),
                    at,
                })
            },
            wrap(Message::CloseMenu),
        )
    }

    /// The hover bar of `event` on its own, for the gallery: the caller draws the tile.
    /// `None` for events without a bar.
    pub fn bar_preview<'a>(
        &self,
        room: &RoomId,
        event: &EventItem,
    ) -> Option<Element<'a, room::Message>> {
        let target = Target {
            room: room.clone(),
            key: event.key.clone(),
        };
        let actions = self.actions_of(event);
        if actions.bar.is_empty() {
            return None;
        }
        let options_open = self.options_for.as_ref() == Some(&target);
        Some(bar_content(
            &target,
            event,
            &actions,
            options_open,
            &[],
            None,
        ))
    }

    /// A dialog to show over the room (the remove confirmation), if any.
    pub fn overlay(&self) -> Option<Element<'_, room::Message>> {
        self.pending_remove.as_ref()?;
        let tokens = theme::active();
        let placeholder = t!("w11-actions-remove-reason");
        let reason = Element::from(text_field(
            None,
            &self.remove_reason,
            &placeholder,
            |reason| wrap(Message::RemoveReason(reason)),
        ));
        let body = column![text(t!("w6-actions-remove-body")), reason].spacing(tokens.space.x2);
        let dialog = Dialog::new(t!("w6-actions-remove-title"), body)
            .primary(t!("w6-actions-remove"), Some(wrap(Message::ConfirmRemove)))
            .secondary(t!("w6-actions-cancel"), Some(wrap(Message::CancelRemove)))
            .destructive_primary(true);
        let base: Element<'_, room::Message> =
            Space::new().width(Length::Fill).height(Length::Fill).into();
        Some(modal::modal(
            base,
            dialog,
            Some(wrap(Message::CancelRemove)),
        ))
    }

    /// Closes the right-click menu and the options menu.
    pub(super) fn close_menus(&mut self) {
        self.menu.close();
        self.menu_for = None;
        self.options_for = None;
    }
}
