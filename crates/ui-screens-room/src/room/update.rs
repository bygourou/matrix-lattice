use super::*;

impl State {
    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            // The app takes these before the screen (see `app::lift`).
            Message::Ext(_) => Task::none(),
            Message::Action(actions::Message::ReactMore(target)) => {
                self.actions.update(actions::Message::CloseMenu);
                // The React button toggles the picker of its event: a press while it is open
                // for that event closes it.
                if self
                    .reaction_picker
                    .as_ref()
                    .is_some_and(|(open, _)| *open == target)
                {
                    self.reaction_picker = None;
                    Task::none()
                } else {
                    self.open_reaction_picker(target)
                }
            }
            Message::ReactionPicker(message) => self.picker_update(message),
            Message::PickerEmoji(message) => {
                self.picker_emoji.update(message).map(Message::PickerEmoji)
            }
            Message::CloseReactionPicker => {
                self.reaction_picker = None;
                Task::none()
            }
            Message::Tile(tiles::Message::Download(key)) => {
                if let Some((source, name)) = self.event(&key).and_then(tiles::download_of) {
                    self.intents.push(Intent::SaveMedia { source, name });
                }
                Task::none()
            }
            Message::Tile(tiles::Message::OpenImage(key)) => {
                if let Some(picture) = self.tiles.picture_of(self.list.items(), &key) {
                    self.intents.push(Intent::OpenImage(picture));
                }
                Task::none()
            }
            Message::Tile(tiles::Message::OpenVideo(key)) => {
                if let Some(clip) = self.event(&key).and_then(tiles::video_of) {
                    self.intents.push(Intent::OpenVideo(clip));
                }
                Task::none()
            }
            Message::Tile(tiles::Message::Voice(key, action)) => {
                if let Some(source) = self.event(&key).and_then(tiles::voice_of) {
                    self.intents.push(Intent::Voice {
                        key,
                        source,
                        action,
                    });
                }
                Task::none()
            }
            Message::Tile(tiles::Message::OpenPermalink(url)) => {
                self.intents.push(Intent::OpenPermalink(url));
                Task::none()
            }
            Message::Tile(tiles::Message::AcceptVerification(flow)) => {
                self.intents.push(Intent::AcceptVerification(flow));
                Task::none()
            }
            // A quote of the open room jumps in place; a quote of another room is opened by the app.
            Message::Tile(tiles::Message::Quote(room, event)) => {
                if self.current() == Some(&room) {
                    self.jump_to(room, event)
                } else {
                    self.intents.push(Intent::OpenEvent(room, event));
                    Task::none()
                }
            }
            Message::Tile(tiles::Message::Decoration(tiles::decorations::Message::OpenThread(
                root,
            ))) => {
                self.intents.push(Intent::OpenThread(root));
                Task::none()
            }
            Message::Tile(tiles::Message::Decoration(
                tiles::decorations::Message::EditHistory(event),
            )) => {
                if let Some(room) = self.current().cloned() {
                    self.intents.push(Intent::EditHistory(MessageRef {
                        room,
                        event,
                        thread: None,
                    }));
                }
                Task::none()
            }
            Message::Tile(tiles::Message::Decoration(tiles::decorations::Message::JumpTo(
                event,
            ))) => match self.current().cloned() {
                Some(room) => self.jump_to(room, event),
                None => Task::none(),
            },
            Message::Tile(tiles::Message::Jump(choice)) => {
                self.tiles.close_day_menu();
                self.jump_by_choice(choice, now_ms(), &local_zone())
            }
            Message::Date(jump::Message::Input(text)) => {
                if let Some(entry) = self.date_entry.as_mut() {
                    entry.text = text;
                    entry.error = None;
                }
                Task::none()
            }
            Message::Date(jump::Message::Submit) => self.submit_date(now_ms(), &local_zone()),
            Message::Date(jump::Message::Dismiss) => {
                self.date_entry = None;
                Task::none()
            }
            Message::Tile(tiles::Message::StopLiveLocation) => {
                self.update(Message::StopLiveLocation)
            }
            Message::Tile(m) => self.tiles.update(m).map(Message::Tile),
            Message::Action(m) => {
                let pin_room = match &m {
                    actions::Message::Pin(target) | actions::Message::Unpin(target) => {
                        Some(target.room.clone())
                    }
                    _ => None,
                };
                self.actions.update(m);
                // The pin changes on the core's side: its answer (and the state event that
                // follows) brings the new list.
                if let Some(room) = pin_room {
                    self.request_pinned(room);
                }
                self.actions
                    .take_task()
                    .map_or_else(Task::none, |task| task.map(Message::Action))
            }
            Message::Timeline(m) => {
                // A scroll moves the rows away from the separator whose menu is open.
                if matches!(m, virtual_list::Message::Scrolled(_)) {
                    self.tiles.close_day_menu();
                }
                let task = self.timeline_message(m);
                self.list_moved();
                self.after_list_change(task)
            }
            Message::Looked(glance) => {
                self.looked(glance);
                Task::none()
            }
            Message::Moved(wheel) => {
                self.user_moved(wheel);
                Task::none()
            }
            Message::Invite(m) => {
                if let Some(room) = self.room.as_ref()
                    && let Some(command) = self.invite.command(m, room)
                {
                    self.outbox.push(command);
                }
                Task::none()
            }
            Message::JumpToUnread if self.first_unread.is_some() => {
                self.cancel_resume();
                let event = self.first_unread.take();
                let index = self.first_unread_index.take();
                match (index, event, self.timeline_room().cloned()) {
                    (Some(index), _, _) => {
                        let task = self.list.scroll_to(index).map(Message::Timeline);
                        self.after_list_change(task)
                    }
                    (None, Some(event), Some(room)) => self.jump_to(room, event),
                    _ => Task::none(),
                }
            }
            Message::JumpToUnread => match self.read_marker {
                Some(index) => {
                    self.cancel_resume();
                    let task = self.list.scroll_to(index).map(Message::Timeline);
                    self.after_list_change(task)
                }
                None => {
                    self.cancel_resume();
                    self.ask_fully_read()
                }
            },
            Message::HighlightExpired(generation) => {
                if generation == self.highlight_generation {
                    self.highlighted = None;
                }
                Task::none()
            }
            Message::JumpToBottom => {
                self.cancel_resume();
                let task = self.list.scroll_to_end().map(Message::Timeline);
                self.after_list_change(task)
            }
            Message::JumpToPresent => self.jump_to_present(),
            Message::ToggleRightPanel => {
                self.intents.push(Intent::ToggleRightPanel);
                Task::none()
            }
            Message::OpenSearch => {
                self.intents.push(Intent::OpenSearch);
                Task::none()
            }
            Message::OpenNotifications => {
                self.intents.push(Intent::OpenNotifications);
                Task::none()
            }
            Message::StartCall(intent) => {
                self.intents.push(Intent::StartCall(intent));
                Task::none()
            }
            Message::StartChat => {
                self.intents.push(Intent::StartChat);
                Task::none()
            }
            Message::ExploreRooms => {
                self.intents.push(Intent::ExploreRooms);
                Task::none()
            }
            Message::NewRoom => {
                self.intents.push(Intent::NewRoom);
                Task::none()
            }
            Message::FileDropped(path) => {
                if self.timeline_room().is_some() {
                    self.intents.push(Intent::UploadFiles(vec![path]));
                }
                Task::none()
            }
            Message::OpenSuccessor => {
                if let Some(successor) = self.successor.as_ref() {
                    self.intents.push(Intent::OpenPermalink(format!(
                        "https://matrix.to/#/{}",
                        successor.as_str()
                    )));
                }
                Task::none()
            }
            Message::StopLiveLocation => {
                if let Some(room) = self.current().cloned() {
                    self.intents.push(Intent::StopLiveLocation(room));
                }
                Task::none()
            }
        }
    }

    /// Renders the screen, in the host's message type `M`: the room's own messages (and the
    /// extension entries it hosts) are `M::from(room::Message)`. `composer` is drawn under the
    /// timeline of a joined room (6.5a; the app builds it). `composer_popup` is whether a popup
    /// of the composer is open (see `composer::State::popup_open`): the rows behind it then get
    /// no hover bar. `call` is the call view of the room (the app builds it, sized for the pane):
    /// it sits between the header and the timeline, and the timeline takes what it leaves.
    pub fn view<'a, M: From<Message> + 'a>(
        &'a self,
        ext: &'a Extensions,
        ctx: &ExtCtx<'a>,
        composer: Element<'a, M>,
        composer_popup: bool,
        call: Option<Element<'a, M>>,
    ) -> Element<'a, M> {
        let Some(room) = self.room.as_ref() else {
            return home::view(
                Message::StartChat,
                Message::ExploreRooms,
                Message::NewRoom,
                self.me.as_ref(),
            )
            .map(M::from);
        };
        let header = header::view(
            room,
            self.group_calls,
            Message::StartCall(CallIntent::Audio),
            Message::StartCall(CallIntent::Video),
            Message::OpenNotifications,
            Message::OpenSearch,
            Message::ToggleRightPanel,
        )
        .map(M::from);
        let joined = room.membership == Membership::Joined;
        let body = if joined {
            self.timeline_view(room, ext, ctx, composer_popup)
        } else {
            invite::view(room, &self.invite).map(Message::Invite)
        };
        // The timeline takes the height the call view leaves (its share is set by the app).
        let body_height = if call.is_some() {
            Length::FillPortion(2)
        } else {
            Length::Fill
        };
        let body = container(body.map(M::from))
            .width(Length::Fill)
            .height(body_height);
        let mut content = Column::new().width(Length::Fill).height(Length::Fill);
        content = content.push(header);
        // Each bar has its slot, empty or not: the timeline and the composer keep theirs, and with
        // it their scroll offset and their focus. (An empty `space` is kept by `push`: only a size
        // of zero that is `Fixed` is skipped.)
        let live = self.live_share.filter(|_| joined);
        content = content
            .push(call.unwrap_or_else(|| iced::widget::space().into()))
            .push(match live {
                Some(banner) => live_share_bar(banner).map(M::from),
                None => iced::widget::space().into(),
            })
            .push(if self.successor.is_some() {
                replaced_banner().map(M::from)
            } else {
                iced::widget::space().into()
            })
            .push(body);
        if joined {
            content = content.push(composer);
        }
        let content: Element<'a, M> = content.into();
        // The same root stack whether or not a dialog is open: a changed root rebuilds the
        // content's widget tree, and the timeline's scroll offset would reset to the top.
        let mut layers = vec![content];
        if let Some(overlay) = self.actions.overlay() {
            layers.push(overlay.map(M::from));
        }
        if let Some(entry) = self.date_entry.as_ref() {
            let dialog = crate::widgets::modal::layer(
                jump::dialog(entry),
                Some(Message::Date(jump::Message::Dismiss)),
            );
            layers.push(dialog.map(M::from));
        }
        stack(layers).into()
    }

    /// Forgets the open room: leaves its timeline if it was joined, and resets the screen.
    pub(super) fn close_room(&mut self) {
        let Some(room) = self.room.take() else {
            return;
        };
        if room.membership == Membership::Joined {
            self.leave_timeline(room.id);
        } else {
            self.reset_timeline();
        }
        self.invite.reset();
    }

    /// Stops the typing watch and closes the timeline of `room`, then resets the timeline.
    pub(super) fn leave_timeline(&mut self, room: RoomId) {
        self.outbox
            .push(Command::Timeline(TimelineCmd::StopWatchTyping));
        self.outbox.push(Command::Timeline(TimelineCmd::Close {
            request: RequestId::next(),
            room,
        }));
        self.reset_timeline();
    }

    /// Empties the timeline, the typing users, the tiles, the tile actions and the requests of
    /// the room. Open and close both come here.
    pub(super) fn reset_timeline(&mut self) {
        self.list = virtual_list::State::timeline(Vec::new());
        self.typing.clear();
        self.chat_effect = None;
        self.layout_anchor = None;
        self.jump = None;
        self.date_search = None;
        self.date_entry = None;
        self.highlighted = None;
        self.focused = false;
        self.resume = None;
        self.glance = None;
        self.focus = Focus::default();
        self.list_live = true;
        self.live_tip = None;
        self.present_scroll = false;
        self.fully_read = None;
        self.unread_request = None;
        self.first_unread = None;
        self.divider_after = None;
        self.divider = None;
        self.paginate_request = None;
        self.reaction_picker = None;
        self.packs_request = None;
        self.successor = None;
        self.successor_request = None;
        self.marked = None;
        self.pinned.clear();
        self.pinned_request = None;
        self.actions.set_pinned(HashSet::new());
        self.permissions_request = None;
        self.actions.set_can_redact(false);
        self.tiles.clear();
        self.actions.forget_room();
        self.refresh_derived();
    }

    /// Recomputes the values the view reads: the typing line and the read marker. Called when
    /// the timeline or the typing users change, not on each scroll.
    pub(super) fn refresh_derived(&mut self) {
        self.read_marker = self.list.items().iter().position(|item| {
            matches!(
                item.kind,
                TimelineItemKind::Virtual(VirtualItem::ReadMarker)
            )
        });
        if self.room.as_ref().is_none_or(|room| room.unread_count == 0) {
            self.first_unread = None;
            self.first_unread_index = None;
        }
        self.first_unread_index = self
            .first_unread
            .as_ref()
            .and_then(|event| self.event_index(event));
        self.divider = self.unread_divider();
        self.typing_names = self
            .typing
            .iter()
            .map(|user| self.display_name(user))
            .collect();
    }

    /// The item the "New messages" divider is drawn above: the first message after
    /// `divider_after` that is not the user's own, since own messages are not unread. `None`
    /// without that read marker, or when no message after it is someone else's.
    ///
    /// A read marker that is the newest message clears `divider_after` for the rest of the visit:
    /// nothing was unread at open, and the marker follows the user to the bottom, so messages
    /// that arrive later get no divider.
    fn unread_divider(&mut self) -> Option<TimelineItemId> {
        let event = self.divider_after.clone()?;
        let index = self.event_index(&event)?;
        let items = self.list.items();
        let newer = &items[index + 1..];
        if !newer
            .iter()
            .any(|item| matches!(item.kind, TimelineItemKind::Event(_)))
        {
            self.divider_after = None;
            return None;
        }
        newer.iter().find_map(|item| match &item.kind {
            TimelineItemKind::Event(event) if !event.is_own => Some(item.id.clone()),
            TimelineItemKind::Event(_) | TimelineItemKind::Virtual(_) => None,
        })
    }

    /// Applies one list message. Across a layout change, the scrollable reports its old offset
    /// clamped to the new (shorter) content, which would pin the timeline to the bottom; that
    /// transient report is ignored and the reading position is restored as the new rows report
    /// their heights.
    ///
    /// A tab that comes back holds its row the same way, from rows that are all unmeasured: a report
    /// can tell the offset of before the measures that came with it, which is another row by now.
    /// The row is held until those on screen are measured and the list is there, unless the user
    /// moves it.
    fn timeline_message(&mut self, message: virtual_list::Message) -> Task<Message> {
        let Some(anchor) = self.layout_anchor.as_mut() else {
            return self.list.update(message).map(Message::Timeline);
        };
        match message {
            virtual_list::Message::Shown => self.list.update(message).map(Message::Timeline),
            virtual_list::Message::Scrolled(viewport)
                if anchor.event.is_some() && !anchor.touched =>
            {
                let reported = viewport.absolute_offset().y;
                let update = self
                    .list
                    .update(virtual_list::Message::Scrolled(viewport))
                    .map(Message::Timeline);
                let restore = self
                    .list
                    .restore_anchor(anchor.row, anchor.inset)
                    .map(Message::Timeline);
                let there = (reported - self.list.offset()).abs() <= 1.0;
                if there && self.list.on_screen_measured() {
                    self.layout_anchor = None;
                }
                Task::batch([update, restore])
            }
            virtual_list::Message::Scrolled(viewport) => {
                let offset = viewport.absolute_offset().y;
                let max = (viewport.content_bounds().height - viewport.bounds().height).max(0.0);
                // A report pinned to the bottom that differs from the model's restored offset
                // is the old offset clamped by the shorter layout before the restore scrolled.
                let stale_clamp = offset >= max - 4.0 && (offset - self.list.offset()).abs() > 1.0;
                if stale_clamp {
                    return Task::none();
                }
                self.layout_anchor = None;
                self.list
                    .update(virtual_list::Message::Scrolled(viewport))
                    .map(Message::Timeline)
            }
            virtual_list::Message::Measured {
                generation,
                index,
                height,
            } => {
                let update = self
                    .list
                    .update(virtual_list::Message::Measured {
                        generation,
                        index,
                        height,
                    })
                    .map(Message::Timeline);
                let (row, inset) = (anchor.row, anchor.inset);
                anchor.restored = true;
                let restore = self.list.restore_anchor(row, inset).map(Message::Timeline);
                Task::batch([update, restore])
            }
        }
    }

    /// Runs what a list change asks for: the edge requests and the read marker. Returns
    /// `task` with them batched in. At the live end without a focus, the highlight goes: the
    /// event it marks is in view, and nothing else would clear it.
    pub(super) fn after_list_change(&mut self, task: Task<Message>) -> Task<Message> {
        if self.list.anchor() == Anchor::Bottom && !self.focused {
            self.highlighted = None;
        }
        while let Some(edge) = self.list.take_edge_request() {
            self.request_edge(edge);
        }
        self.tiles
            .set_on_screen(self.list.items(), self.list.visible_range());
        // The user scrolled up to the first unread message: the bar has done its job.
        if self.list.anchor() == Anchor::Free
            && self
                .first_unread_index
                .is_some_and(|index| self.list.visible_range().contains(&index))
        {
            self.first_unread = None;
            self.first_unread_index = None;
        }
        self.mark_read();
        task
    }

    /// Asks the core where the read marker of the open joined room is, for the first unread
    /// message when the marker is not loaded. Answered by [`TimelineEvt::FullyRead`]. Nothing is
    /// asked for a room without unread messages.
    pub(super) fn ask_fully_read(&mut self) -> Task<Message> {
        let Some(room) = self.timeline_room().cloned() else {
            return Task::none();
        };
        if !self.room.as_ref().is_some_and(|open| open.unread_count > 0) {
            return Task::none();
        }
        let request = RequestId::next();
        self.fully_read = Some(request);
        self.outbox
            .push(Command::Timeline(TimelineCmd::GetFullyRead {
                request,
                room,
            }));
        Task::none()
    }

    /// Answers a load-more request: backwards pagination at the start, nothing at the end.
    pub(super) fn request_edge(&mut self, edge: Edge) {
        match edge {
            Edge::End => self.list.finish_edge(Edge::End),
            Edge::Start => {
                let Some(room) = self.timeline_room().cloned() else {
                    self.list.finish_edge(Edge::Start);
                    return;
                };
                if self.paginate_request.is_some() {
                    return;
                }
                let request = RequestId::next();
                self.paginate_request = Some(request);
                self.outbox
                    .push(Command::Timeline(TimelineCmd::PaginateBackwards {
                        request,
                        room,
                        num_events: PAGE_SIZE,
                    }));
            }
        }
    }

    /// Holds the read marker while the window is covered by the app lock: messages that arrive are
    /// not read, and send no receipt. Releasing it marks what is in view.
    pub fn hold_read_marker(&mut self, held: bool) {
        self.marker_held = held;
        self.mark_read();
    }

    /// Marks the room read up to its newest event, while the list is at the bottom. Sends
    /// nothing when that event was already marked.
    pub(super) fn mark_read(&mut self) {
        let Some(room) = self.timeline_room().cloned() else {
            return;
        };
        if self.marker_held
            || self.glance.is_some()
            || self.resume.is_some()
            || !self.list_live
            || self.list.anchor() != Anchor::Bottom
        {
            return;
        }
        let newest = self
            .list
            .items()
            .iter()
            .rev()
            .find_map(|item| match &item.kind {
                TimelineItemKind::Event(event) => Some(event.key.clone()),
                TimelineItemKind::Virtual(_) => None,
            });
        let Some(newest) = newest else {
            return;
        };
        if self.marked.as_ref() == Some(&newest) {
            return;
        }
        let event = match &newest {
            EventKey::Remote(id) => Some(id.clone()),
            EventKey::Local(_) => None,
        };
        self.marked = Some(newest);
        self.outbox.push(Command::Timeline(TimelineCmd::MarkRead {
            room,
            event,
            private: !self.prefs.send_read_receipts,
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_call_buttons_raise_start_call() {
        let mut state = State::default();
        let _task = state.update(Message::StartCall(CallIntent::Video));
        assert_eq!(state.take_intents(), [Intent::StartCall(CallIntent::Video)]);
    }
}
