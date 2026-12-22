use super::*;

impl State {
    /// Opens the pinned messages and queues the list of the room. A new open replaces the request
    /// of the previous one.
    pub(super) fn open_pinned(&mut self) {
        let Some(room) = self.room_id.clone() else {
            return;
        };
        let request = RequestId::next();
        self.pinned.open(request);
        self.failed = false;
        self.set_page(Page::Pinned);
        self.outbox
            .push(Command::Rooms(RoomsCmd::GetPinnedEvents { request, room }));
    }

    /// The pins of `room` changed: when the pinned page of that room is open, its list is asked
    /// again under a request of its own.
    pub fn pins_changed(&mut self, room: &RoomId) {
        if self.page != Page::Pinned || self.room_id.as_ref() != Some(room) {
            return;
        }
        let request = RequestId::next();
        self.pinned.reload(request);
        self.outbox.push(Command::Rooms(RoomsCmd::GetPinnedEvents {
            request,
            room: room.clone(),
        }));
    }

    /// Opens the threads of the room, first page. A new open replaces the request of the previous
    /// one.
    pub(super) fn open_threads(&mut self) {
        let Some(room) = self.room_id.clone() else {
            return;
        };
        let request = RequestId::next();
        self.threads.open(request);
        self.set_page(Page::Threads);
        self.outbox
            .push(Command::Timeline(TimelineCmd::ListThreads {
                request,
                room,
                from: None,
                filter: self.thread_filter,
            }));
    }

    /// Asks the next page of threads, or retries the failed one: both start from the token of the
    /// last answer.
    pub(super) fn load_more_threads(&mut self) {
        let Some(room) = self.room_id.clone() else {
            return;
        };
        let request = RequestId::next();
        if let Some(from) = self.threads.load_more(request) {
            self.outbox
                .push(Command::Timeline(TimelineCmd::ListThreads {
                    request,
                    room,
                    from: Some(from),
                    filter: self.thread_filter,
                }));
        }
    }

    /// Shows the threads of `filter`. A change starts the first page again with that filter; the
    /// same filter does nothing.
    pub(super) fn set_thread_filter(&mut self, filter: ThreadFilter) {
        if self.thread_filter == filter {
            return;
        }
        self.thread_filter = filter;
        self.open_threads();
    }

    /// Clears the unread mark of the thread rooted on `root` in the list: it is opened.
    pub(super) fn clear_thread_unread(&mut self, root: &EventId) {
        self.threads.update_rows(|thread| {
            (thread.event == *root && thread.unread).then(|| ThreadRoot {
                unread: false,
                ..thread.clone()
            })
        });
    }

    /// Opens the files of the room, first page. A new open replaces the request of the previous
    /// one.
    pub(super) fn open_files(&mut self) {
        let Some(room) = self.room_id.clone() else {
            return;
        };
        let request = RequestId::next();
        self.files.open(request);
        self.set_page(Page::Files);
        self.outbox.push(Command::Timeline(TimelineCmd::ListFiles {
            request,
            room,
            from: None,
        }));
    }

    /// Asks the next page of files, or retries the failed one: both start from the token of the
    /// last answer.
    pub(super) fn load_more_files(&mut self) {
        let Some(room) = self.room_id.clone() else {
            return;
        };
        let request = RequestId::next();
        if let Some(from) = self.files.load_more(request) {
            self.outbox.push(Command::Timeline(TimelineCmd::ListFiles {
                request,
                room,
                from: Some(from),
            }));
        }
    }

    /// Opens the polls of the room sent in the past 30 days, first page. A new open replaces the
    /// request of the previous one.
    pub(super) fn open_polls(&mut self) {
        let Some(room) = self.room_id.clone() else {
            return;
        };
        let request = RequestId::next();
        self.polls.open(request);
        self.set_page(Page::Polls);
        self.outbox
            .push(Command::Timeline(TimelineCmd::GetPollHistory {
                request,
                room,
                days: polls::HISTORY_DAYS,
                from: None,
            }));
    }

    /// Asks the next page of polls, or retries the failed one: both start from the token of the
    /// last answer.
    pub(super) fn load_more_polls(&mut self) {
        let Some(room) = self.room_id.clone() else {
            return;
        };
        let request = RequestId::next();
        if let Some(from) = self.polls.load_more(request) {
            self.outbox
                .push(Command::Timeline(TimelineCmd::GetPollHistory {
                    request,
                    room,
                    days: self.polls.days(),
                    from: Some(from),
                }));
        }
    }

    /// Asks the polls of the room over one more 30 days, first page. The rows stay until that
    /// answer replaces them. Does nothing unless the window is at its end.
    pub(super) fn widen_polls(&mut self) {
        let Some(room) = self.room_id.clone() else {
            return;
        };
        let request = RequestId::next();
        if let Some(days) = self.polls.widen(request) {
            self.outbox
                .push(Command::Timeline(TimelineCmd::GetPollHistory {
                    request,
                    room,
                    days,
                    from: None,
                }));
        }
    }

    /// Asks to open the poll `event` of the list. A poll of the main timeline opens in the room
    /// at its event. A poll in a thread opens the thread it is in: the thread view does not focus
    /// the poll yet.
    pub(super) fn open_poll(&mut self, event: EventId) {
        let Some(poll) = self.polls.find(&event) else {
            return;
        };
        let intent = match (&poll.thread, self.room_id.clone()) {
            (Some(root), _) => Intent::OpenThread(root.clone()),
            (None, Some(room)) => Intent::OpenEvent {
                room,
                event: poll.event.clone(),
            },
            (None, None) => return,
        };
        self.intents.push(intent);
    }

    /// Opens the notifications of the account, first page. A new open replaces the request of the
    /// previous one. Not tied to the open room.
    pub(super) fn open_notifications(&mut self) {
        let request = RequestId::next();
        self.notifications.open(request);
        self.set_page(Page::Notifications);
        self.outbox
            .push(Command::Rooms(RoomsCmd::ListNotifications {
                request,
                from: None,
                only_highlight: self.notifications_mentions,
            }));
    }

    /// Sets the notifications filter. A change starts the list again with its first page, for
    /// the new filter; the same value sends nothing.
    pub(super) fn set_notifications_filter(&mut self, mentions: bool) {
        if self.notifications_mentions == mentions {
            return;
        }
        self.notifications_mentions = mentions;
        self.open_notifications();
    }

    /// Asks the next page of notifications, or retries the failed one: both start from the token
    /// of the last answer, with the current filter.
    pub(super) fn load_more_notifications(&mut self) {
        let request = RequestId::next();
        if let Some(from) = self.notifications.load_more(request) {
            self.outbox
                .push(Command::Rooms(RoomsCmd::ListNotifications {
                    request,
                    from: Some(from),
                    only_highlight: self.notifications_mentions,
                }));
        }
    }

    /// Asks to open the room of the notification at `index` of the list, at its event.
    pub(super) fn open_notification(&mut self, index: usize) {
        if let Some(entry) = self.notifications.rows().get(index) {
            self.intents.push(Intent::OpenEvent {
                room: entry.room.clone(),
                event: entry.event.clone(),
            });
        }
    }

    /// Ignores `user` (`ignore`) or stops ignoring them. One at a time: while one is in flight,
    /// the ignore buttons are disabled. We cannot ignore ourselves.
    pub(super) fn set_ignored(&mut self, user: UserId, ignore: bool) {
        if self.ignoring.is_some() || self.is_self(&user) {
            return;
        }
        if !self.members.iter().any(|member| member.id == user) {
            return;
        }
        let request = RequestId::next();
        self.failed = false;
        self.ignoring = Some(IgnoreAction {
            request,
            user: user.clone(),
        });
        let command = if ignore {
            RoomsCmd::IgnoreUser { request, user }
        } else {
            RoomsCmd::UnignoreUser { request, user }
        };
        self.outbox.push(Command::Rooms(command));
    }

    /// Asks the core for the list of ignored users. Its answer is taken only when it is the last
    /// one asked.
    pub(super) fn refresh_ignored(&mut self) {
        let request = RequestId::next();
        self.ignored_request = Some(request);
        self.outbox
            .push(Command::Rooms(RoomsCmd::GetIgnoredUsers { request }));
    }

    /// Ends the ignore or unignore sent as `request`, when it is ours. Returns whether it was.
    pub(super) fn release_ignore(&mut self, request: RequestId) -> bool {
        match &self.ignoring {
            Some(action) if action.request == request => {
                self.ignoring = None;
                true
            }
            _ => false,
        }
    }

    /// Whether `user` is the own user.
    pub(super) fn is_self(&self, user: &UserId) -> bool {
        self.own_user.as_ref() == Some(user)
    }

    /// Removes the row of a pinned message at once, and sends the unpin.
    pub(super) fn unpin(&mut self, event: EventId) {
        let Some(room) = self.room_id.clone() else {
            return;
        };
        let request = RequestId::next();
        if !self.pinned.unpin(request, &event) {
            return;
        }
        self.track_as(request);
        self.outbox.push(Command::Rooms(RoomsCmd::UnpinEvent {
            request,
            room,
            event,
        }));
    }

    /// Asks for the confirmation of a kick or a ban of `user`, when the own power allows it. The
    /// reason starts empty.
    pub(super) fn ask(&mut self, user: UserId, confirm: fn(UserId) -> Confirm) {
        let allowed = self
            .members
            .iter()
            .find(|member| member.id == user)
            .is_some_and(|target| self.can_moderate(target));
        if allowed {
            self.confirm = Some(confirm(user));
            self.reason.clear();
        }
    }

    /// Shows `page`. The kick or ban waiting for its confirmation belongs to the page it was asked
    /// on, so it is dropped.
    pub(super) fn set_page(&mut self, page: Page) {
        self.cancel_confirm();
        self.page = page;
        if self.page == Page::People {
            self.refresh_people();
        }
    }

    /// Drops the kick or ban waiting for its confirmation, and its reason.
    pub(super) fn cancel_confirm(&mut self) {
        self.confirm = None;
        self.reason.clear();
    }

    /// Sends a kick or a ban of `user`, when the own power allows it.
    pub(super) fn moderate(
        &mut self,
        user: UserId,
        command: impl FnOnce(RequestId, RoomId, UserId) -> RoomsCmd,
    ) {
        let Some(target) = self.members.iter().find(|m| m.id == user) else {
            return;
        };
        if !self.can_moderate(target) {
            return;
        }
        let Some(room) = self.room_id.clone() else {
            return;
        };
        let request = self.track();
        self.outbox
            .push(Command::Rooms(command(request, room, user)));
    }

    /// Sets the power level of `user` to `level`, when we may change it, the level is at most
    /// ours, and it differs from the current one.
    pub(super) fn set_power(&mut self, user: UserId, level: i64) {
        let Some(target) = self.members.iter().find(|m| m.id == user) else {
            return;
        };
        let Some(own) = self.power_editor(target) else {
            return;
        };
        if level > own || target.power_level == level {
            return;
        }
        let Some(room) = self.room_id.clone() else {
            return;
        };
        let request = self.track();
        self.outbox
            .push(Command::Rooms(RoomsCmd::SetUserPowerLevel {
                request,
                room,
                user,
                level,
            }));
    }

    /// A fresh request, remembered so that its error is shown. Starting a request clears the
    /// previous error.
    pub(super) fn track(&mut self) -> RequestId {
        let request = RequestId::next();
        self.track_as(request);
        request
    }

    /// Remembers `request` so that its error is shown, and clears the previous error.
    pub(super) fn track_as(&mut self, request: RequestId) {
        self.pending.insert(request);
        self.failed = false;
    }

    /// Whether `user` is in the people list (joined or invited).
    pub(super) fn is_listed(&self, user: &UserId) -> bool {
        self.members
            .iter()
            .any(|member| &member.id == user && listed(member.state))
    }

    /// Goes back to the people list when the member on the member page has left the list (left,
    /// banned, or removed from the room).
    pub(super) fn leave_departed_member(&mut self) {
        let departed = match &self.page {
            Page::Member(user) => !self.is_listed(user),
            Page::Summary
            | Page::People
            | Page::Pinned
            | Page::Threads
            | Page::Files
            | Page::Polls
            | Page::Notifications
            | Page::Extensions => false,
        };
        if departed {
            self.page = Page::People;
            self.cancel_confirm();
        }
    }

    /// Whether the own user may kick or ban `target`: the target is still in the room (joined or
    /// invited), we are a moderator, our power is above theirs, and it is not us.
    pub(super) fn can_moderate(&self, target: &Member) -> bool {
        let Some(own) = self.own_user.as_ref() else {
            return false;
        };
        if own == &target.id || !listed(target.state) {
            return false;
        }
        self.members
            .iter()
            .find(|member| &member.id == own)
            .is_some_and(|me| {
                me.power_level >= MODERATOR_POWER && me.power_level > target.power_level
            })
    }

    /// Our power level, when we may change the power level of `target`: it is not us, and our
    /// level is above theirs. `None` otherwise.
    pub(super) fn power_editor(&self, target: &Member) -> Option<i64> {
        let own = self.own_user.as_ref()?;
        if own == &target.id {
            return None;
        }
        let me = self.members.iter().find(|member| &member.id == own)?;
        (me.power_level > target.power_level).then_some(me.power_level)
    }

    /// The number of joined members.
    pub(super) fn joined_count(&self) -> usize {
        self.members
            .iter()
            .filter(|member| member.state == MemberState::Joined)
            .count()
    }

    /// Rebuilds the rows of the people list from the members and the filter. Only while the
    /// People page is shown: the rows are rebuilt again when it opens.
    pub(super) fn refresh_people(&mut self) {
        if self.page != Page::People {
            return;
        }
        let people = people_of(&self.members, &self.filter);
        self.people.reset(&people);
    }

    /// Routes a message of one of the virtualised lists to that list.
    pub(super) fn list_update(
        &mut self,
        kind: Kind,
        message: virtual_list::Message,
    ) -> Task<Message> {
        let task = match kind {
            Kind::People => self.people.update(message),
            Kind::Pinned => self.pinned.update(message),
            Kind::Threads => self.threads.update(message),
            Kind::Files => self.files.update(message),
            Kind::Polls => self.polls.update(message),
            Kind::Notifications => self.notifications.update(message),
        };
        task.map(move |message| Message::List(kind, message))
    }
}
