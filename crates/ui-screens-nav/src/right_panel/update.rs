use super::*;

impl State {
    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::List(kind, message) => return self.list_update(kind, message),
            Message::OpenPeople => self.set_page(Page::People),
            Message::OpenMember(user) => {
                if self.is_listed(&user) {
                    self.flush_note();
                    self.failed = false;
                    self.set_page(Page::Member(user.clone()));
                    self.load_note(&user);
                    self.refresh_ignored();
                }
            }
            Message::OpenPinned => self.open_pinned(),
            Message::OpenThreads => self.open_threads(),
            Message::LoadMoreThreads => self.load_more_threads(),
            Message::ThreadFilter(filter) => self.set_thread_filter(filter),
            Message::OpenFiles => self.open_files(),
            Message::LoadMoreFiles => self.load_more_files(),
            Message::OpenPolls => self.open_polls(),
            Message::LoadMorePolls => self.load_more_polls(),
            Message::WidenPolls => self.widen_polls(),
            Message::PollsFilter(past) => self.polls.set_past(past),
            Message::OpenPoll(event) => self.open_poll(event),
            Message::OpenNotifications => self.open_notifications(),
            Message::LoadMoreNotifications => self.load_more_notifications(),
            Message::NotificationsFilter(mentions) => self.set_notifications_filter(mentions),
            Message::OpenNotification(index) => self.open_notification(index),
            Message::OpenThreadRoot(root) => {
                self.clear_thread_unread(&root);
                self.intents.push(Intent::OpenThread(root));
            }
            Message::SaveFile(event) => {
                if let Some((source, name)) = files::save_target(self.files.rows(), &event) {
                    self.intents.push(Intent::SaveFile { source, name });
                }
            }
            Message::Ignore(user) => self.set_ignored(user, true),
            Message::Unignore(user) => self.set_ignored(user, false),
            Message::OpenExtensions => self.set_page(Page::Extensions),
            Message::OpenSettings => {
                self.cancel_confirm();
                if let Some(room) = self.room_id.clone() {
                    self.intents.push(Intent::OpenSettings(room));
                }
            }
            Message::Back => {
                self.flush_note();
                if matches!(self.page, Page::Member(_)) {
                    self.clear_note();
                }
                match self.page {
                    Page::Pinned => self.pinned.clear(),
                    Page::Threads => self.threads.clear(),
                    Page::Files => self.files.clear(),
                    Page::Polls => self.polls.clear(),
                    Page::Notifications => self.notifications.clear(),
                    _ => {}
                }
                let page = match self.page {
                    Page::Member(_) => Page::People,
                    Page::People
                    | Page::Summary
                    | Page::Pinned
                    | Page::Threads
                    | Page::Files
                    | Page::Polls
                    | Page::Notifications
                    | Page::Extensions => Page::Summary,
                };
                self.failed = false;
                self.set_page(page);
            }
            Message::Close => {
                self.flush_note();
                self.intents.push(Intent::Close);
            }
            Message::Filter(filter) => {
                self.filter = filter;
                // A fresh list: the filtered rows start at the top.
                self.people = people::Rows::default();
                self.refresh_people();
            }
            Message::Invite => {
                if let Some(room) = self.room_id.clone() {
                    self.intents.push(Intent::Invite(room));
                }
            }
            Message::ShareRoom => {
                if let Some(room) = self.room_id.clone() {
                    self.intents.push(Intent::ShareRoom(room));
                }
            }
            Message::ExportChat => {
                if let Some(room) = self.room_id.clone() {
                    self.intents.push(Intent::ExportChat(room));
                }
            }
            Message::CopyLink => {
                if let Some(room) = self.room_id.clone() {
                    self.intents.push(Intent::CopyRoomLink(room));
                }
            }
            Message::ReportRoom => {
                if let Some(room) = self.room_id.clone() {
                    self.intents.push(Intent::ReportRoom(room));
                }
            }
            Message::ReportUser(user) => self.intents.push(Intent::ReportUser(user)),
            Message::CopyUserId(user) => self.intents.push(Intent::CopyUserId(user)),
            Message::ShareLink(user) => self.intents.push(Intent::CopyUserLink(user)),
            Message::StartDm(user) => {
                let request = self.track();
                self.dm_request = Some(request);
                self.outbox
                    .push(Command::Rooms(RoomsCmd::CreateDm { request, user }));
            }
            Message::Verify(user) => self.intents.push(Intent::Verify(user)),
            Message::AskKick(user) => self.ask(user, Confirm::Kick),
            Message::AskBan(user) => self.ask(user, Confirm::Ban),
            Message::Reason(reason) => self.reason = reason,
            Message::ConfirmAction => {
                let reason =
                    Some(self.reason.trim().to_owned()).filter(|reason| !reason.is_empty());
                match self.confirm.take() {
                    Some(Confirm::Kick(user)) => {
                        self.moderate(user, |request, room, user| RoomsCmd::KickUser {
                            request,
                            room,
                            user,
                            reason,
                        });
                    }
                    Some(Confirm::Ban(user)) => {
                        self.moderate(user, |request, room, user| RoomsCmd::BanUser {
                            request,
                            room,
                            user,
                            reason,
                        });
                    }
                    None => {}
                }
                self.reason.clear();
            }
            Message::CancelAction => self.cancel_confirm(),
            Message::SetPower(user, level) => self.set_power(user, level),
            Message::Unpin(event) => self.unpin(event),
            Message::OpenPinnedEvent(event) => {
                if let Some(room) = self.room_id.clone() {
                    self.intents.push(Intent::OpenEvent { room, event });
                }
            }
            Message::NoteEdit(action) => {
                if !self.user_notes_on || !matches!(self.page, Page::Member(_)) {
                    return Task::none();
                }
                let editing = action.is_edit();
                self.note_draft.perform(action);
                if !editing {
                    return Task::none();
                }
                self.note_dirty = true;
                self.note_due = Some(Instant::now() + NOTE_DEBOUNCE);
                self.note_error = false;
                self.note_error_too_large = false;
                self.note_too_long = self.note_draft.text().chars().count() > USER_NOTE_MAX_CHARS;
            }
            Message::NoteTick => {
                if self.note_dirty && self.note_due.is_some_and(|due| Instant::now() >= due) {
                    self.queue_note();
                }
            }
        }
        Task::none()
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes what the panel asks the app to do.
    pub fn take_intents(&mut self) -> Vec<Intent> {
        std::mem::take(&mut self.intents)
    }
}
