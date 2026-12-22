use super::*;

impl App {
    /// Asks the user for the files to attach. The choice comes back as [`Message::FilesPicked`].
    pub(super) fn pick_files(&self) -> Task<Message> {
        let pick = (self.host.pick_files)(t!("w6-app-files-pick-title"));
        Task::perform(pick, Message::FilesPicked)
    }

    /// Toasts the answer to a media save the app asked for. Other answers are left to the screens.
    pub(super) fn save_answer(&mut self, event: &Event) {
        match event {
            Event::Media(MediaEvt::Saved { request, path }) if self.saves.remove(request) => {
                let name = file_label(path);
                self.success_toast(t!("w6-app-save-media-done", name = name.as_str()));
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.saves.remove(request) => {
                self.error_toast(t!("w6-app-save-media-failed"));
            }
            _ => {}
        }
    }

    /// Toasts the members that could not be invited to the room an upgrade created. Other events
    /// are left to the screens.
    pub(super) fn upgrade_invites_answer(&mut self, event: &Event) {
        if let Event::Rooms(RoomsEvt::UpgradeInvitesFailed { users, .. }) = event {
            self.error_toast(t!("w11-upgrade-invites-failed", count = users.len()));
        }
    }

    /// Keeps the thread composer on the open thread. A thread that is no longer in the open room
    /// is closed. A draft belongs to one thread: switching to another thread starts it empty.
    pub(super) fn sync_thread(&mut self) {
        let stale = self
            .thread
            .key()
            .is_some_and(|(room, _)| self.room.timeline_room() != Some(room));
        if stale {
            self.thread.close();
        }
        let Some((room, root)) = self.thread.key() else {
            return;
        };
        if self.thread_composer.room() == Some(room) && self.thread_composer.thread() == Some(root)
        {
            return;
        }
        let (room, root) = (room.clone(), root.clone());
        self.thread_composer.set_room(None);
        self.thread_composer.set_thread(Some(room), Some(root));
    }

    /// Shows a toast for an incoming verification request. Its action accepts that flow; the
    /// toast's close button leaves the request waiting until it is cancelled or expires.
    pub(super) fn push_incoming_request(
        &mut self,
        flow: lattice_core::api::crypto::VerificationFlow,
        from: &str,
    ) {
        let id = self.next_toast_id;
        self.next_toast_id = self.next_toast_id.wrapping_add(1);
        let text = t!("w6-app-verify-request", from = from);
        let answer = |message| Message::ToastAction(id, Box::new(Message::Verification(message)));
        let accept = answer(screens::verification::Message::AcceptIncoming(flow.clone()));
        let decline = answer(screens::verification::Message::DeclineIncoming(
            flow.clone(),
        ));
        // One toast per request: a repeated notice replaces the old one's place in the map.
        if let Some(previous) = self.incoming_toasts.insert(flow, id) {
            self.shell.dismiss_toast(previous);
        }
        self.shell.push_toast(
            Toast::new(id, Kind::Info, text)
                .action(t!("w6-app-verify"), accept)
                .action(t!("w6-app-decline"), decline)
                .duration(None),
        );
    }

    /// Applies the outcome of the quick switcher: closes the dialog first (another dialog or
    /// screen may open in its place), then opens the chosen room, directory, start-chat dialog or
    /// message search.
    pub(super) fn quick_switcher_outcome(&mut self, outcome: SwitcherOutcome) -> Task<Message> {
        self.dialogs.quick_switcher.close();
        if self.overlay == Some(Overlay::QuickSwitcher) {
            self.overlay = None;
        }
        self.switcher_room = None;
        match outcome {
            // A joined space is not a room of the room list: it is selected on the space bar.
            SwitcherOutcome::OpenRoom(room) if self.is_joined_space(&room) => self
                .spaces
                .update(screens::spaces::Message::SelectSpace(room))
                .map(Message::Spaces),
            SwitcherOutcome::OpenRoom(room) => {
                self.switcher_room = Some(room.clone());
                self.close_explore();
                self.open_room(&room)
            }
            SwitcherOutcome::SearchMessages(query) => {
                self.open_search();
                self.search.run_query(query);
                Task::none()
            }
            SwitcherOutcome::SearchDirectory(query) => self.open_explore_rooms_with_query(query),
            SwitcherOutcome::SearchSpaces(query) => self.open_explore_spaces_with_query(query),
            SwitcherOutcome::SearchPeople(query) => self.open_start_dm_with_query(query),
            SwitcherOutcome::Closed => Task::none(),
        }
    }

    /// Whether `room` is a joined space of the space bar (not an invite).
    fn is_joined_space(&self, room: &RoomId) -> bool {
        self.spaces
            .spaces()
            .iter()
            .any(|space| &space.id == room && !space.invited)
    }

    /// Opens one of the dialogs that talk to the core over the shell. `open` sets the dialog up
    /// and returns the task that focuses its field. Ignored while another overlay is open, so it
    /// is never replaced.
    pub(super) fn open_dialog(
        &mut self,
        overlay: Overlay,
        open: impl FnOnce(&mut screens::dialogs::State) -> Task<screens::dialogs::Message>,
    ) -> Task<Message> {
        if self.overlay.is_some() {
            return Task::none();
        }
        self.overlay = Some(overlay);
        open(&mut self.dialogs).map(Message::Dialogs)
    }

    /// The session the home page greets: the own user and display name, while a session runs.
    /// `own_user` outlives a logout and `own_device` does not, so the device says whether one runs.
    pub(super) fn session_me(&self) -> Option<screens::room::home::Me> {
        let user_id = self.own_device().and(self.own_user())?;
        Some(screens::room::home::Me {
            user_id: user_id.clone(),
            name: self.own_name().map(str::to_owned),
            avatar: self.own_avatar().cloned(),
        })
    }

    /// Asks the core for the avatars of `uris` that are not kept yet; the answers come back as
    /// [`Message::Avatar`].
    pub(super) fn want_avatars(&mut self, uris: Vec<MxcUri>) {
        for command in self.avatars.want(uris) {
            self.send(command);
        }
    }

    /// Applies the media answers and the failed fetches to the avatars. The task decodes the
    /// pictures of the avatars asked for.
    pub(super) fn avatar_answer(&mut self, event: &Event) -> Task<Message> {
        if let Event::Error {
            request: Some(request),
            ..
        } = event
        {
            self.avatars.on_error(request);
        }
        match event {
            Event::Media(media) => self.avatars.on_evt(media).map(Message::Avatar),
            _ => Task::none(),
        }
    }

    /// Uploads the debug logs the dialog asked for, with the ids of the session. The host is
    /// called here; its answer comes back as [`Message::RageshakeSent`].
    pub(super) fn submit_rageshake(
        &self,
        request: &screens::dialogs::rageshake::Request,
    ) -> Task<Message> {
        // `own_user` outlives a logout; `own_device` does not, so it says whether a session runs.
        let report = RageshakeReport {
            text: request.text(),
            user_id: self
                .own_device()
                .and(self.own_user())
                .map(ToString::to_string),
            device_id: self.own_device().map(ToString::to_string),
        };
        let ticket = request.ticket;
        let upload = (self.host.submit_rageshake)(report);
        Task::perform(async move { (ticket, upload.await) }, |(ticket, result)| {
            Message::RageshakeSent(ticket, result)
        })
    }

    /// Sets the update status, here and in the Help tab. `None` when the host has no updates.
    pub(super) fn set_update_status(&mut self, status: Option<UpdateStatus>) {
        self.user_settings.set_update(status.clone());
        self.update = status;
    }

    /// Looks for an update. A manual check shows Checking in the Help tab, then its outcome. An
    /// automatic one (at start, then hourly) leaves the status alone unless it finds an update.
    /// At most one check runs: a manual ask during a running check waits for its answer, which
    /// then counts as manual. Nothing runs while the host has no updates or an install runs.
    pub(super) fn check_for_update(&mut self, manual: bool) -> Task<Message> {
        if matches!(self.update, None | Some(UpdateStatus::Installing)) {
            return Task::none();
        }
        if self.update_in_flight {
            if manual {
                self.update_manual_pending = true;
                self.set_update_status(Some(UpdateStatus::Checking));
            }
            return Task::none();
        }
        if manual {
            self.set_update_status(Some(UpdateStatus::Checking));
        }
        self.update_in_flight = true;
        let check = (self.host.check_update)();
        Task::perform(check, move |result| Message::UpdateChecked {
            manual,
            result,
        })
    }

    /// Applies the answer of a check. An offered version raises one sticky toast per version.
    /// A failure shows in the Help tab only when the user asked for the check. An answer that
    /// arrives while an install runs changes nothing but the check's own flags.
    pub(super) fn update_checked(
        &mut self,
        manual: bool,
        result: Result<Option<UpdateOffer>, String>,
    ) {
        self.update_in_flight = false;
        let manual = manual || std::mem::take(&mut self.update_manual_pending);
        if self.update == Some(UpdateStatus::Installing) {
            return;
        }
        match result {
            Ok(Some(offer)) => {
                if self.update_toasted.as_deref() != Some(offer.version.as_str()) {
                    self.update_toasted = Some(offer.version.clone());
                    self.push_update_toast(&offer.version);
                }
                self.update_offer = Some(offer.clone());
                self.set_update_status(Some(UpdateStatus::Available(offer)));
            }
            Ok(None) => {
                // The manifest withdrew the offer: the Restart button must not outlive it.
                self.update_offer = None;
                if manual {
                    self.set_update_status(Some(UpdateStatus::UpToDate));
                } else if matches!(self.update, Some(UpdateStatus::Available(_))) {
                    self.set_update_status(Some(UpdateStatus::Idle));
                }
            }
            Err(error) if manual => self.set_update_status(Some(UpdateStatus::Failed(error))),
            Err(error) => tracing::warn!("update check failed: {error}"),
        }
    }

    /// Raises the sticky update toast, with the Restart to update action for `version`.
    pub(super) fn push_update_toast(&mut self, version: &str) {
        let id = self.next_toast_id;
        self.next_toast_id = self.next_toast_id.wrapping_add(1);
        let text = t!(
            "w10-update-toast",
            version = version,
            brand = brand::APP_NAME
        );
        let restart =
            Message::ToastAction(id, Box::new(Message::InstallUpdate(version.to_owned())));
        self.shell.push_toast(
            Toast::new(id, Kind::Info, text)
                .action(t!("w10-update-restart"), restart)
                .duration(None),
        );
    }

    /// Installs `version`, when it is the version offered. The host installs it, then answers
    /// with [`Message::UpdateInstalled`].
    pub(super) fn install_update(&mut self, version: String) -> Task<Message> {
        if self.update == Some(UpdateStatus::Installing) {
            return Task::none();
        }
        let offered = self
            .update_offer
            .as_ref()
            .is_some_and(|offer| offer.version == version);
        if !offered {
            self.info_toast(t!("w10-update-none"));
            return Task::none();
        }
        self.set_update_status(Some(UpdateStatus::Installing));
        let install = (self.host.install_update)(version);
        Task::perform(install, Message::UpdateInstalled)
    }

    /// Applies the answer of an install: a success quits the app, which relaunches it; a failure
    /// shows the error in the Help tab and as a toast.
    pub(super) fn update_installed(&mut self, result: Result<(), String>) -> Task<Message> {
        match result {
            Ok(()) => {
                self.flush_drafts();
                iced::exit()
            }
            Err(error) => {
                self.error_toast(t!("w10-update-install-failed", error = error.as_str()));
                self.set_update_status(Some(UpdateStatus::Failed(error)));
                Task::none()
            }
        }
    }

    /// Quits the app so that the host starts it again (Restart now, for a setting only a new
    /// process applies). The drafts are saved first, as on any quit.
    pub(super) fn restart_app(&mut self) -> Task<Message> {
        self.flush_drafts();
        (self.host.restart)();
        iced::exit()
    }

    /// Opens the create-a-room dialog and focuses its name field.
    pub(super) fn open_create_room(&mut self) -> Task<Message> {
        // A room made while a space is shown joins that space (as Element's create-room does).
        let space = match self.spaces.scope() {
            SpaceScope::Space(space) => Some(space.clone()),
            SpaceScope::Home { .. } => None,
        };
        self.open_create_room_in(space)
    }

    /// Opens the create-a-room dialog for a room that joins `space` (none: a room of no space).
    pub(super) fn open_create_room_in(&mut self, space: Option<RoomId>) -> Task<Message> {
        self.open_dialog(Overlay::CreateRoom, |dialogs| {
            dialogs.create_room.open_in(space);
            screens::dialogs::create_room::State::focus_task()
                .map(screens::dialogs::Message::CreateRoom)
        })
    }

    /// Opens the start-chat dialog and focuses its search field.
    pub(super) fn open_start_dm(&mut self) -> Task<Message> {
        let prompt = self.display_prefs.prompt_before_invite_unknown;
        self.open_dialog(Overlay::StartDm, |dialogs| {
            dialogs.start_dm.set_prompt_unknown(prompt);
            dialogs.start_dm.open();
            screens::dialogs::start_dm::State::focus_task().map(screens::dialogs::Message::StartDm)
        })
    }

    /// Opens the start-chat dialog with `query` prefilled and its search started.
    pub(super) fn open_start_dm_with_query(&mut self, query: String) -> Task<Message> {
        let prompt = self.display_prefs.prompt_before_invite_unknown;
        self.open_dialog(Overlay::StartDm, |dialogs| {
            dialogs.start_dm.set_prompt_unknown(prompt);
            let search = dialogs.start_dm.open_with_query(query);
            let focus = screens::dialogs::start_dm::State::focus_task();
            Task::batch([focus, search]).map(screens::dialogs::Message::StartDm)
        })
    }

    /// Opens the explore-rooms dialog (the public room directory) and focuses its search field.
    /// The rooms we are in are given to it, so that their rows say View.
    pub(super) fn open_explore_rooms(&mut self) -> Task<Message> {
        let joined = self.joined_rooms();
        self.open_dialog(Overlay::ExploreRooms, |dialogs| {
            dialogs.explore_rooms.open(joined);
            screens::dialogs::explore_rooms::State::focus_task()
                .map(screens::dialogs::Message::ExploreRooms)
        })
    }

    /// Opens the explore-rooms dialog with `query` prefilled and its search already sent.
    pub(super) fn open_explore_rooms_with_query(&mut self, query: String) -> Task<Message> {
        let joined = self.joined_rooms();
        self.open_dialog(Overlay::ExploreRooms, |dialogs| {
            dialogs.explore_rooms.open_with_query(joined, query);
            screens::dialogs::explore_rooms::State::focus_task()
                .map(screens::dialogs::Message::ExploreRooms)
        })
    }

    /// Opens the explore-rooms dialog listing spaces only, with `query` prefilled.
    pub(super) fn open_explore_spaces_with_query(&mut self, query: String) -> Task<Message> {
        let joined = self.joined_rooms();
        self.open_dialog(Overlay::ExploreRooms, |dialogs| {
            dialogs.explore_rooms.open_spaces_with_query(joined, query);
            screens::dialogs::explore_rooms::State::focus_task()
                .map(screens::dialogs::Message::ExploreRooms)
        })
    }

    /// The rooms we are in, as the explore-rooms dialog takes them.
    fn joined_rooms(&self) -> HashSet<RoomId> {
        self.room_list
            .rooms()
            .iter()
            .filter(|summary| summary.membership == Membership::Joined)
            .map(|summary| summary.id.clone())
            .collect()
    }

    /// Applies how a dialog ended: closes its overlay, then opens the room it chose, if any.
    pub(super) fn finish_dialog(&mut self, finished: Finished) -> Task<Message> {
        let (overlay, room) = match finished {
            Finished::CreateRoom(CreateRoomOutcome::OpenRoom(room)) => {
                (Overlay::CreateRoom, Some(room))
            }
            Finished::CreateRoom(CreateRoomOutcome::Closed) => (Overlay::CreateRoom, None),
            Finished::StartDm(StartDmOutcome::OpenRoom(room)) => (Overlay::StartDm, Some(room)),
            Finished::StartDm(StartDmOutcome::Invited(count)) => {
                self.info_toast(t!("w11-invite-done", count = count));
                (Overlay::StartDm, None)
            }
            Finished::StartDm(StartDmOutcome::Closed) => (Overlay::StartDm, None),
            Finished::ExploreRooms(ExploreRoomsOutcome::OpenRoom(room)) => {
                (Overlay::ExploreRooms, Some(room))
            }
            Finished::ExploreRooms(ExploreRoomsOutcome::Closed) => (Overlay::ExploreRooms, None),
            Finished::RoomPreview(RoomPreviewOutcome::OpenRoom(room)) => {
                (Overlay::RoomPreview, Some(room))
            }
            Finished::RoomPreview(RoomPreviewOutcome::Closed) => (Overlay::RoomPreview, None),
            Finished::ShareRoom(ShareRoomOutcome::Closed) => (Overlay::ShareRoom, None),
            Finished::Schedule(screens::dialogs::schedule::Outcome::Scheduled) => {
                // The text is in the list now: it is no longer typed in the composer.
                self.composer.text_scheduled();
                self.success_toast(t!("w16-scheduled-toast"));
                (Overlay::Schedule, None)
            }
            Finished::Schedule(screens::dialogs::schedule::Outcome::Closed) => {
                (Overlay::Schedule, None)
            }
            Finished::ScheduledList(screens::dialogs::scheduled_list::Outcome::Closed) => {
                (Overlay::ScheduledList, None)
            }
            Finished::ExportChat(ExportChatOutcome::Closed) => (Overlay::ExportChat, None),
            Finished::ExportChat(ExportChatOutcome::Exported {
                skipped_attachments,
            }) => {
                let text = if skipped_attachments == 0 {
                    t!("w11-export-done")
                } else {
                    t!("w11-export-done-skipped", count = skipped_attachments)
                };
                self.success_toast(text);
                (Overlay::ExportChat, None)
            }
            Finished::Rageshake(RageshakeOutcome::Closed) => (Overlay::Rageshake, None),
            Finished::Devtools(DevtoolsOutcome::Closed) => (Overlay::Devtools, None),
            // The debug logs are asked for from the feedback dialog: its place is taken by them.
            Finished::Feedback(FeedbackOutcome::DebugLogs) => {
                self.dialogs.rageshake.open();
                self.overlay = Some(Overlay::Rageshake);
                return Task::none();
            }
            Finished::Feedback(FeedbackOutcome::Closed) => (Overlay::Feedback, None),
            Finished::InviteUnknown(InviteUnknownOutcome::Invite(invite)) => {
                self.send_invite(invite);
                (Overlay::InviteUnknown, None)
            }
            Finished::InviteUnknown(InviteUnknownOutcome::Closed) => (Overlay::InviteUnknown, None),
            Finished::SignOut(SignOutOutcome::Closed) => (Overlay::SignOut, None),
            // Set up key backup first: the sign-out dialog is replaced by the encryption settings.
            Finished::SignOut(SignOutOutcome::SetUpBackup) => {
                self.overlay = None;
                self.open_intent(screens::shell::Intent::OpenUserSettingsAt(
                    screens::user_settings::Section::Encryption,
                ));
                return Task::none();
            }
        };
        if self.overlay == Some(overlay) {
            self.overlay = None;
        }
        match room {
            Some(room) => {
                self.close_explore();
                self.open_room(&room)
            }
            None => Task::none(),
        }
    }
}
