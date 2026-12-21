use super::*;

impl State {
    /// Forgets everything of the previous account: the room, the notifications, the ignored
    /// users and the pending requests.
    pub fn reset_for_account(&mut self) {
        *self = Self::default();
    }

    /// Sets the open room and its summary, when the app has it. A new room id clears the member
    /// list, the filter, the pinned messages and the pending requests, and goes back to the
    /// summary, and drops the ignored users and the ignore in flight. The same id keeps them, and
    /// takes the summary as it comes.
    pub fn set_room(&mut self, room: Option<RoomId>, summary: Option<RoomSummary>) {
        if self.room_id != room {
            self.members.clear();
            self.people = people::Rows::default();
            self.members_loaded = false;
            self.page = Page::Summary;
            self.filter.clear();
            self.pending.clear();
            self.dm_request = None;
            self.failed = false;
            self.pinned.clear();
            self.threads.clear();
            self.thread_filter = ThreadFilter::default();
            self.files.clear();
            self.polls.clear();
            self.ignored.clear();
            // The notifications are the account's, not the room's: they stay.
            self.ignored_request = None;
            self.ignoring = None;
            self.cancel_confirm();
        }
        self.room_id = room;
        self.summary = summary;
    }

    /// The open room's id.
    pub fn room(&self) -> Option<&RoomId> {
        self.room_id.as_ref()
    }

    /// The open room's summary, when the app has it.
    pub fn summary(&self) -> Option<&RoomSummary> {
        self.summary.as_ref()
    }

    /// Sets the user we are, to know our power level: kick and ban need it. `None` hides them.
    pub fn set_own_user(&mut self, user: Option<UserId>) {
        self.own_user = user;
    }

    /// Applies a diff of the open room's member list. A diff that does not apply resets the
    /// list to empty (the core sends a `Reset` next).
    pub fn on_members(&mut self, diff: ListDiff<Member>) {
        if let Err(error) = diff.apply(&mut self.members) {
            tracing::warn!(%error, "member list diff did not apply");
            self.members.clear();
        }
        self.refresh_people();
        self.members_loaded = true;
        self.leave_departed_member();
    }

    /// The members of the open room, in the core's order.
    pub fn members(&self) -> &[Member] {
        &self.members
    }

    /// Applies a core event: the pinned list, the threads and the files, the ignored users, and
    /// the answers of the member and unpin actions. An error of one of them is shown on its page.
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Rooms(RoomsEvt::DmReady { request, room, .. })
                if self.dm_request == Some(*request) =>
            {
                // Found or created: the room opens, whether it existed or not.
                self.dm_request = None;
                self.pending.remove(request);
                self.intents.push(Intent::OpenRoom(room.clone()));
            }
            Event::Rooms(RoomsEvt::ActionDone { request } | RoomsEvt::DmReady { request, .. }) => {
                self.pending.remove(request);
                self.pinned.unpin_done(*request);
                if self.release_ignore(*request) {
                    self.refresh_ignored();
                }
            }
            Event::Rooms(RoomsEvt::PinnedEvents { request, events }) => {
                self.pinned.answer(*request, events.clone());
            }
            Event::Rooms(RoomsEvt::IgnoredUsers { request, users }) => {
                if self.ignored_request == Some(*request) {
                    self.ignored = users.iter().cloned().collect();
                    self.ignored_request = None;
                }
            }
            Event::Timeline(TimelineEvt::Threads {
                request,
                room,
                threads,
                next,
            }) => {
                if self.room_id.as_ref() == Some(room) {
                    self.threads.answer(*request, threads.clone(), next.clone());
                }
            }
            Event::Timeline(TimelineEvt::Files {
                request,
                room,
                files,
                next,
            }) => {
                if self.room_id.as_ref() == Some(room) {
                    self.files.answer(*request, files.clone(), next.clone());
                }
            }
            Event::Timeline(TimelineEvt::PollHistory {
                request,
                polls,
                next,
                reached_start,
            }) => {
                self.polls
                    .answer(*request, polls.clone(), next.clone(), *reached_start);
            }
            Event::Rooms(RoomsEvt::Notifications {
                request,
                items,
                next,
            }) => {
                self.notifications
                    .answer(*request, items.clone(), next.clone());
            }
            Event::Error {
                request: Some(request),
                ..
            } => {
                if self.pinned.fail(*request)
                    || self.threads.fail(*request)
                    || self.files.fail(*request)
                    || self.polls.fail(*request)
                    || self.notifications.fail(*request)
                {
                    return;
                }
                if self.ignored_request == Some(*request) {
                    self.ignored_request = None;
                    self.failed = true;
                    return;
                }
                if self.release_ignore(*request) {
                    self.failed = true;
                    return;
                }
                self.pinned.unpin_failed(*request);
                let ours = self.pending.remove(request);
                self.failed |= ours;
            }
            _ => {}
        }
    }

    /// The pinned messages of the open room, for the page and the tests.
    pub fn pinned(&self) -> &pinned::Pinned {
        &self.pinned
    }

    /// The threads of the open room, for the page and the tests.
    pub fn threads(&self) -> &Paged<ThreadRoot> {
        &self.threads
    }

    /// The files of the open room, for the page and the tests.
    pub fn files(&self) -> &Paged<RoomFile> {
        &self.files
    }

    /// The polls of the open room, for the page and the tests.
    pub fn polls(&self) -> &polls::Polls {
        &self.polls
    }

    /// The notifications of the account, for the page and the tests.
    pub fn notifications(&self) -> &Paged<NotificationEntry> {
        &self.notifications
    }

    /// Whether the notifications show the highlights only, for the page and the tests.
    pub fn notifications_mentions(&self) -> bool {
        self.notifications_mentions
    }

    /// The page shown, for the tests.
    pub fn page(&self) -> &Page {
        &self.page
    }

    /// Whether `user` is ignored, as the core last listed them.
    pub fn is_ignored(&self, user: &UserId) -> bool {
        self.ignored.contains(user)
    }
}
