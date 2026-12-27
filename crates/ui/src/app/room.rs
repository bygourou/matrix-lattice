use super::*;

impl App {
    /// Sends the commands the screens queued and opens the dialogs they asked for. Runs after
    /// each update. The intents come first, since they may queue commands; the outboxes are
    /// drained last. Returns the tasks the intents started.
    pub(super) fn flush(&mut self) -> Task<Message> {
        let mut tasks = Vec::new();
        self.open_selected_room();
        self.voice_room_changed();
        // Before the composer intents: its suggestions read the panel's member list.
        self.sync_right_panel();
        for intent in self.room.take_intents() {
            tasks.push(self.room_intent(intent));
        }
        for intent in self.room_list.take_intents() {
            tasks.push(self.room_list_intent(intent));
        }
        for intent in self.shell.take_intents() {
            self.open_intent(intent);
        }
        for intent in self.extras.take_intents() {
            tasks.push(self.extras_intent(intent));
        }
        tasks.push(self.extras.take_tasks().map(Message::Extras));
        // A draft never outlives its panel, whatever closed it (a logout, another account, an
        // incoming verification). A save that runs ends first.
        if self.extras.is_theme_editor_idle() && self.overlay != Some(Overlay::ThemeEditor) {
            self.extras.cancel_theme_editor();
            for intent in self.extras.take_intents() {
                tasks.push(self.extras_intent(intent));
            }
        }
        for intent in self.composer.take_intents() {
            tasks.push(self.composer_intent(intent));
        }
        for intent in self.thread.take_intents() {
            tasks.push(self.thread_intent(intent));
        }
        for intent in self.thread_composer.take_intents() {
            tasks.push(self.thread_composer_intent(intent));
        }
        for intent in self.verification.take_intents() {
            tasks.push(self.verification_intent(intent));
        }
        if let Some(outcome) = self.dialogs.quick_switcher.take_outcome() {
            tasks.push(self.quick_switcher_outcome(outcome));
        }
        if self.dialogs.quick_switcher.take_recent_searches_cleared() {
            self.recent_searches.clear();
            self.recent_searches_loaded = true;
            self.recent_searches_read = None;
            self.send(Command::Settings(SettingsCmd::Set {
                request: RequestId::next(),
                key: RECENT_SEARCHES_KEY.to_owned(),
                level: SettingLevel::Device,
                value: serde_json::json!([]),
            }));
        }
        while let Some(finished) = self.dialogs.take_outcome() {
            tasks.push(self.finish_dialog(finished));
        }
        for intent in self.search.take_intents() {
            tasks.push(self.search_intent(intent));
        }
        self.open_selected_room();
        self.sync_right_panel();
        for intent in self.right_panel.take_intents() {
            tasks.push(self.right_panel_intent(intent));
        }
        // An intent may have selected a room (the direct message is ready): open it now.
        self.open_selected_room();
        for intent in self.spaces.take_intents() {
            tasks.push(self.spaces_intent(intent));
        }
        // A room opened from the threads popup shows its threads panel once it is the open room.
        if let Some(room) = self.pending_threads.clone() {
            self.open_selected_room();
            self.sync_right_panel();
            if self.right_panel.room() == Some(&room) {
                self.pending_threads = None;
                tasks.push(self.open_right_panel_page(screens::right_panel::Message::OpenThreads));
            }
        }
        for intent in self.room_settings.take_intents() {
            tasks.push(self.room_settings_intent(intent));
        }
        for intent in self.user_settings.take_intents() {
            tasks.push(self.user_settings_intent(intent));
        }
        let open = self.room.timeline_room().cloned();
        if self.composer.room() != open.as_ref() {
            self.composer.set_room(open);
        }
        self.sync_thread();
        // A reply draft becomes the banner once its message is loaded; otherwise the room's is
        // dropped. The thread's waits for its message: the thread page may still be loading.
        if let Some(id) = self.composer.take_pending_reply()
            && let Some(event) = self.room.event(&EventKey::Remote(id))
        {
            tasks.push(self.composer.reply_to(event).map(Message::Composer));
        }
        if let Some(id) = self.thread_composer.pending_reply().cloned()
            && let Some(event) = self.thread.event(&EventKey::Remote(id))
        {
            let _ = self.thread_composer.take_pending_reply();
            tasks.push(
                self.thread_composer
                    .reply_to(event)
                    .map(Message::ThreadComposer),
            );
        }

        // After the composers' intents and the room switch, so the text checked is the one the
        // composers hold now. Its decorations are set in this same flush.
        tasks.extend(self.sync_autocorrect());
        self.sync_blur_media();
        self.sync_playback_speed();
        let pending_sounds = std::mem::take(&mut self.pending_sounds);
        if let Some((path, volume, account)) = pending_sounds.into_iter().last() {
            tasks.push(self.play_sound_file(path, volume, false, Some(account)));
        }
        self.sync_quote_links();
        self.sync_user_notes();
        self.sync_code_previews();
        self.sync_translations();
        self.sync_preload_on_hover();
        self.sync_folders();
        self.sync_streamer_mode();
        self.sync_ghost_mode();
        self.sync_search_filters();
        for intent in self.extras.take_intents() {
            tasks.push(self.extras_intent(intent));
        }
        tasks.push(self.sync_image_editor());
        for intent in self.extras.take_intents() {
            tasks.push(self.extras_intent(intent));
        }

        for cmd in self.server_info.take_outbox() {
            self.send(cmd);
        }
        // The auth screen's commands go to the account it signs in: the one being added, else the
        // shown one.
        let auth_key = self.serving_key();
        for cmd in self.auth.take_outbox() {
            self.send_to(auth_key, cmd);
        }
        for cmd in self.shell.take_outbox() {
            self.send(cmd);
        }
        // The confirmed live shares come first, so their first beacon goes out in this flush.
        while let Some(start) = self.message_dialogs.take_live_start() {
            self.live_shares.start(start, Instant::now());
        }
        for cmd in self.live_shares.take_outbox() {
            self.send(cmd);
        }
        for cmd in self.room_list.take_outbox() {
            self.send_queued(cmd);
        }
        for cmd in self.room.take_outbox() {
            self.send(cmd);
        }
        for cmd in self.search.take_outbox() {
            self.send(cmd);
        }
        for cmd in self.dialogs.quick_switcher.take_outbox() {
            self.send(cmd);
        }
        for (kind, cmd) in self.dialogs.take_outbox() {
            if !self.send(cmd) {
                self.dialogs.send_failed(kind);
            }
        }
        let composer_cmds = self.composer.take_outbox();
        // The composer sends to the open room only: a message it queued is the user's own.
        if composer_cmds.iter().any(|cmd| {
            matches!(
                cmd,
                Command::Timeline(
                    TimelineCmd::SendText { .. }
                        | TimelineCmd::Reply { .. }
                        | TimelineCmd::SendAttachment { .. }
                )
            )
        }) {
            self.room.on_own_send();
        }
        for cmd in composer_cmds {
            self.send_queued(cmd);
        }
        for cmd in self.thread.take_outbox() {
            // A pin or unpin from a reply: the open room lists its pinned events again.
            let pin_room = match &cmd {
                Command::Rooms(
                    RoomsCmd::PinEvent { room, .. } | RoomsCmd::UnpinEvent { room, .. },
                ) => Some(room.clone()),
                _ => None,
            };
            self.send(cmd);
            if let Some(room) = pin_room {
                self.room.request_pinned(room);
                for cmd in self.room.take_outbox() {
                    self.send(cmd);
                }
            }
        }
        for cmd in self.thread_composer.take_outbox() {
            self.send(cmd);
        }
        for cmd in self.extras.take_outbox() {
            self.send(cmd);
        }
        if let Some(room) = self.room.take_pins_requested() {
            self.right_panel.pins_changed(&room);
        }
        for cmd in self.right_panel.take_outbox() {
            self.send(cmd);
        }
        for cmd in self.verification.take_outbox() {
            self.send(cmd);
        }
        for cmd in self.spaces.take_outbox() {
            self.send_queued(cmd);
        }
        for cmd in self.room_settings.take_outbox() {
            self.send(cmd);
        }
        for cmd in self.user_settings.take_outbox() {
            self.send(cmd);
        }
        for cmd in self.message_dialogs.take_outbox() {
            self.send_queued(cmd);
        }
        if let Some(ask) = self.message_dialogs.take_position_request() {
            tasks.push(Task::perform(
                (self.host.current_position)(),
                move |result| Message::SharePosition(ask, result),
            ));
        }
        // The room bar follows the shares after the intents, so a Stop shows in this same flush.
        let banner = self.live_shares.banner(self.room.current());
        self.room.set_live_share(banner);
        // The call screens follow the open room last, after the intents that may open another.
        self.sync_call_screens();
        // A report that was received closes its dialog.
        if self.overlay == Some(Overlay::MessageDialog) && !self.message_dialogs.is_open() {
            self.overlay = None;
        }
        Task::batch(tasks)
    }

    /// Focuses the composer the GIF picker was opened for: its thread composer or the main one.
    fn focus_gif_composer(
        &mut self,
        target: &screens::extras::gif_picker::GifTarget,
    ) -> Task<Message> {
        if target.thread.is_some() {
            self.thread_composer
                .update(screens::composer::Message::FocusEditor)
                .map(Message::ThreadComposer)
        } else {
            self.composer
                .update(screens::composer::Message::FocusEditor)
                .map(Message::Composer)
        }
    }

    /// Closes the GIF picker and returns the focus to the composer it was opened for.
    pub(super) fn close_gif_picker_and_focus(&mut self) -> Task<Message> {
        let target = self.extras.gif_target().cloned();
        self.extras.close_gif_picker();
        target.map_or(Task::none(), |target| self.focus_gif_composer(&target))
    }

    /// Attaches a GIF the picker downloaded to the composer it was opened for: the main composer
    /// of its room, or the thread composer of its thread. The GIF is dropped when that composer
    /// is no longer showing that room (and thread).
    pub(super) fn attach_gif(
        &mut self,
        target: screens::extras::gif_picker::GifTarget,
        attachment: Attachment,
    ) -> Task<Message> {
        match &target.thread {
            Some(thread) => {
                if self.thread_composer.room() != Some(&target.room)
                    || self.thread_composer.thread() != Some(thread)
                {
                    tracing::debug!("a downloaded GIF has no thread composer to go to");
                    return Task::none();
                }
                let added = self
                    .thread_composer
                    .add_attachment(attachment)
                    .map(Message::ThreadComposer);
                Task::batch([added, self.focus_gif_composer(&target)])
            }
            None => {
                if self.composer.room() != Some(&target.room) {
                    tracing::debug!("a downloaded GIF has no main composer of its room to go to");
                    return Task::none();
                }
                let added = self
                    .composer
                    .add_attachment(attachment)
                    .map(Message::Composer);
                Task::batch([added, self.focus_gif_composer(&target)])
            }
        }
    }

    /// Saves the drafts of both composers and sends the commands they queued, before the app
    /// exits. The save is only sent, not confirmed: the core may not finish the write before the
    /// process exits.
    pub(super) fn flush_drafts(&mut self) {
        self.composer.save_now();
        self.thread_composer.save_now();
        for cmd in self.composer.take_outbox() {
            self.send(cmd);
        }
        for cmd in self.thread_composer.take_outbox() {
            self.send(cmd);
        }
        for cmd in self.right_panel.flush_pending_note() {
            self.send(cmd);
        }
    }

    /// Opens the room selected in the room list, unless it is open already. Only on the shell:
    /// after a logout the selection is left alone, and the next `enter_shell` clears it.
    pub(super) fn open_selected_room(&mut self) {
        if self.screen != Screen::Shell {
            return;
        }
        let Some(selected) = self.room_list.selected() else {
            return;
        };
        if self.room.current() == Some(selected) {
            return;
        }
        let Some(summary) = self
            .room_list
            .rooms()
            .iter()
            .find(|room| &room.id == selected)
        else {
            return;
        };
        // However the room was chosen (list, switcher, notification, link), it replaces the
        // space home in the room pane.
        let summary = summary.clone();
        self.close_explore();
        // The GIF picker is a popover of the composer of the room it was opened in: it closes
        // with that room, so that an invisible picker does not take the Escape of the new one.
        self.extras.close_gif_picker();
        self.room.open(summary.clone());
        // The search looks in the room it was opened in: another room closes it.
        self.search.close();
        self.record_viewed(&summary);
        self.record_switcher_opening(&summary);
        self.record_history(&summary.id, None);
    }

    /// Refreshes the open room's summary from the room list, when the list holds it.
    pub(super) fn refresh_open_room(&mut self) {
        let Some(open) = self.room.current().cloned() else {
            return;
        };
        let Some(summary) = self.room_list.rooms().iter().find(|room| room.id == open) else {
            // The open room left the list while its leave is pending: the view closes now, it does
            // not wait for the answer (see `answer_leave_sent`).
            if self.leave_sends.iter().any(|(_, room)| room == &open) {
                self.room.close();
                return;
            }
            self.room.on_missing_from_list();
            self.settle_open_invite();
            return;
        };
        self.room.set_summary(summary.clone());
    }

    /// Leaves the invite screen of an open invite that is no longer an invite. The room list is
    /// filtered (scope, category, text), so missing from it proves nothing: this acts only when
    /// the invite screen's own decline was answered, or when the spaces list (not
    /// filtered) shows a space joined or gone. A space the spaces list still shows as invited is
    /// waited for, as the two lists update on their own. A joined space becomes the selected
    /// space (joined spaces are not in the room list). Called on every diff of the room list
    /// and of the spaces list.
    pub(super) fn settle_open_invite(&mut self) {
        let Some(open) = self.room.open_invite_summary() else {
            return;
        };
        let (id, is_space) = (open.id.clone(), open.is_space);
        if self.room_is_listed(&id) {
            return;
        }
        let space = self.spaces.spaces().iter().find(|space| space.id == id);
        match space {
            Some(space) if space.invited => {}
            Some(_) => {
                self.room.close();
                let _ = self
                    .spaces
                    .update(screens::spaces::Message::SelectSpace(id));
            }
            None if is_space || self.room.invite_declined() => self.room.close(),
            None => {}
        }
    }

    /// Closes the open room once its forget was answered: a forgotten room is in no list, so the
    /// view must not keep showing it.
    pub(super) fn settle_forgotten(&mut self) {
        if self.room.invite_forgotten() {
            self.room.close();
        }
    }

    /// Opens the message search: in the open room, or in all the rooms without one.
    pub(super) fn open_search(&mut self) {
        self.sync_search_filters();
        self.search.set_rooms(self.room_list.rooms());
        self.search.open(self.room.current().cloned());
    }

    /// Tells the message search whether its filters are on.
    pub(super) fn sync_search_filters(&mut self) {
        let enabled = self
            .extras
            .is_enabled(core_api::extras::FeatureId::SearchFilters);
        let me = self.own_user().cloned();
        self.search.set_filters(enabled, me.as_ref());
    }

    /// Handles what the message search asks for: closes the explore view, then jumps to the
    /// hit's event and opens its room. The jump is set first, since opening the room takes it.
    pub(super) fn search_intent(&mut self, intent: screens::search::Intent) -> Task<Message> {
        match intent {
            screens::search::Intent::OpenEvent { room, event } => self.open_event(room, event),
            // The search closes first: the settings dialog is drawn over the shell.
            screens::search::Intent::OpenIndexSettings => {
                self.search.close();
                self.open_intent(screens::shell::Intent::OpenUserSettingsAt(
                    screens::user_settings::Section::Security,
                ));
                Task::none()
            }
        }
    }

    /// Closes the explore view, then jumps to `event` and opens `room`: a search hit or a
    /// notification. The jump is set first, since opening the room takes it. Does nothing when
    /// the room is not in the room list.
    pub(super) fn open_event(&mut self, room: RoomId, event: EventId) -> Task<Message> {
        self.go(
            history::NavTarget::event(room, event),
            history::OpenHow::Replace,
        )
    }

    /// The body of [`Self::open_event`], called by the funnel only ([`Self::go`]).
    pub(super) fn open_event_now(&mut self, room: RoomId, event: EventId) -> Task<Message> {
        self.close_explore();
        if !self.room_is_listed(&room) {
            return Task::none();
        }
        let jump = self.room.jump_to(room.clone(), event).map(Message::Room);
        let open = self.open_room_now(&room);
        Task::batch([jump, open])
    }

    /// Handles what the room list asks for: its settings, notifications and dialogs, and its
    /// compose menu entries. The home page's buttons come here too (see [`Self::room_intent`]),
    /// so they do what the compose menu does.
    pub(super) fn room_list_intent(&mut self, intent: screens::room_list::Intent) -> Task<Message> {
        use screens::room_list::Intent;
        match intent {
            Intent::OpenSettings(room) => {
                let is_space = self.room_is_space(&room);
                self.open_room_settings(room, is_space);
                Task::none()
            }
            Intent::CopyLink(room) => self.copy_room_link(room),
            Intent::ReportRoom(room) => {
                self.report_room(room);
                Task::none()
            }
            Intent::OpenDevtools(room) => self.show_devtools(room),
            Intent::ForgetAfterLeave { request, room } => {
                self.track_leave_forget(request, room);
                Task::none()
            }
            Intent::OpenNotifications => self.open_notifications(),
            Intent::NewRoom => self.open_create_room(),
            Intent::StartChat => self.open_start_dm(),
            Intent::ExploreRooms => self.open_explore_rooms(),
        }
    }

    /// Handles what the room view asks for. Its composer and upload intents are 6.5.
    pub(super) fn room_intent(&mut self, intent: screens::room::Intent) -> Task<Message> {
        use screens::room::Intent;
        match intent {
            Intent::StartChat => self.room_list_intent(screens::room_list::Intent::StartChat),
            Intent::ExploreRooms => self.room_list_intent(screens::room_list::Intent::ExploreRooms),
            Intent::NewRoom => self.room_list_intent(screens::room_list::Intent::NewRoom),
            Intent::ToggleRightPanel => self
                .shell
                .update(screens::shell::Message::ToggleRightPanel)
                .map(Message::from),
            Intent::OpenSearch => {
                self.open_search();
                Task::none()
            }
            Intent::AcceptVerification(flow) => self
                .verification
                .update(screens::verification::Message::AcceptIncoming(flow))
                .map(Message::Verification),
            Intent::OpenNotifications => self.open_notifications(),
            Intent::StartCall(intent) => self.start_call(intent),
            Intent::OpenPermalink(link) => self.open_permalink(&link),
            Intent::OpenEvent(room, event) => self.open_event(room, event),
            Intent::UploadFiles(paths) => read_files(paths),
            Intent::Reply(key) => match self.room.event(&key) {
                Some(event) => self.composer.reply_to(event).map(Message::Composer),
                None => Task::none(),
            },
            Intent::Edit(key) => match self.room.event(&key) {
                Some(event) => self.composer.edit(event).map(Message::Composer),
                None => Task::none(),
            },
            Intent::Quote(text) => self.composer.quote(&text).map(Message::Composer),
            Intent::SaveMedia { source, name } => self.save_media(source, name),
            Intent::CopyImage(source) => self.copy_image(source),
            Intent::OpenImage(picture) => self.open_lightbox(picture),
            Intent::OpenVideo(clip) => self.open_video(clip),
            Intent::Voice {
                key,
                source,
                action,
            } => self.voice_action(key, source, action),
            Intent::OpenThread(root) => self.open_thread(root),
            Intent::Forward(message) => {
                self.forward_message(message);
                Task::none()
            }
            Intent::ViewSource(message) => {
                self.view_source(message);
                Task::none()
            }
            Intent::EditHistory(message) => {
                self.edit_history(message);
                Task::none()
            }
            Intent::Report { message, sender } => {
                self.report_message(message, sender);
                Task::none()
            }
            Intent::EndPoll(message) => {
                self.end_poll(message);
                Task::none()
            }
            Intent::EditPoll(message) => {
                self.edit_poll(message);
                Task::none()
            }
            Intent::JumpNotice(notice) => {
                self.jump_notice(notice);
                Task::none()
            }
            Intent::StopLiveLocation(room) => {
                self.live_shares.stop_any(&room);
                Task::none()
            }
        }
    }

    /// Tells the user a jump by date did not happen.
    pub(super) fn jump_notice(&mut self, notice: screens::room::jump::Notice) {
        use screens::room::jump::Notice;
        match notice {
            Notice::NoMessages(Some(day)) => {
                self.info_toast(t!("w11-jump-no-messages", date = day))
            }
            Notice::NoMessages(None) => self.info_toast(t!("w11-jump-no-messages-room")),
            Notice::Failed => self.error_toast(t!("w11-jump-failed")),
            Notice::EventUnavailable => self.error_toast(t!("w11-jump-event-unavailable")),
            Notice::PresentFailed => self.error_toast(t!("w11-jump-present-failed")),
        }
    }

    /// Opens the dialog that ends a poll the user sent. Ignored while another overlay is open.
    pub(super) fn end_poll(&mut self, message: screens::message_dialogs::MessageRef) {
        if self.overlay.is_none() {
            self.message_dialogs.open_end_poll(message);
            self.overlay = Some(Overlay::MessageDialog);
        }
    }

    /// Opens the create poll dialog in edit mode, for a poll the user sent that nobody has voted
    /// on yet. The poll is read from the open room, or from the open thread for a thread reply.
    /// Ignored while another overlay is open, and when the poll is not editable any more.
    pub(super) fn edit_poll(&mut self, message: screens::message_dialogs::MessageRef) {
        if self.overlay.is_some() {
            return;
        }
        let key = EventKey::Remote(message.event.clone());
        let event = match &message.thread {
            Some(_) => self.thread.event(&key),
            None => self.room.event(&key),
        };
        let Some(TimelineContent::Poll(poll)) = event.map(|event| &event.content) else {
            return;
        };
        if poll.ended || poll.total_votes > 0 {
            return;
        }
        self.message_dialogs.open_edit_poll(&message, poll);
        self.overlay = Some(Overlay::MessageDialog);
    }

    /// Opens the dialog that creates a poll: in the open room (`thread` is `None`), or in the
    /// open thread (`thread` is its root). Ignored while another overlay is open, and without an
    /// open room or thread.
    pub(super) fn create_poll(&mut self, thread: Option<EventId>) {
        if self.overlay.is_some() {
            return;
        }
        let room = match &thread {
            Some(_) => self.thread.key().map(|(room, _)| room.clone()),
            None => self.room.timeline_room().cloned(),
        };
        let Some(room) = room else {
            return;
        };
        self.message_dialogs.open_create_poll(room, thread);
        self.overlay = Some(Overlay::MessageDialog);
    }

    /// Opens the share location dialog for a location in `thread`, or in the room's timeline.
    pub(super) fn share_location(&mut self, thread: Option<EventId>) {
        if self.overlay.is_some() {
            return;
        }
        let room = match &thread {
            Some(_) => self.thread.key().map(|(room, _)| room.clone()),
            None => self.room.timeline_room().cloned(),
        };
        let Some(room) = room else {
            return;
        };
        self.message_dialogs.open_share_location(room, thread);
        self.overlay = Some(Overlay::MessageDialog);
    }

    /// Opens the forward dialog for a message. Ignored while another overlay is open, so it is
    /// never replaced.
    pub(super) fn forward_message(&mut self, message: screens::message_dialogs::MessageRef) {
        if self.overlay.is_none() {
            self.message_dialogs
                .open_forward(message, self.room_list.rooms());
            self.overlay = Some(Overlay::MessageDialog);
        }
    }

    /// Opens the source dialog of a message. Ignored while another overlay is open.
    pub(super) fn view_source(&mut self, message: screens::message_dialogs::MessageRef) {
        if self.overlay.is_none() {
            self.message_dialogs.open_source(message);
            self.overlay = Some(Overlay::MessageDialog);
        }
    }

    /// Opens the edit history dialog of a message. Ignored while another overlay is open.
    pub(super) fn edit_history(&mut self, message: screens::message_dialogs::MessageRef) {
        if self.overlay.is_none() {
            let twelve_hour = self.display_prefs.twelve_hour_timestamps;
            self.message_dialogs.open_edit_history(message, twelve_hour);
            self.overlay = Some(Overlay::MessageDialog);
        }
    }

    /// Opens the report dialog of a message. Ignored while another overlay is open.
    pub(super) fn report_message(
        &mut self,
        message: screens::message_dialogs::MessageRef,
        sender: core_api::UserId,
    ) {
        if self.overlay.is_none() {
            self.message_dialogs.open_report(message, sender);
            self.overlay = Some(Overlay::MessageDialog);
        }
    }

    /// Opens the report dialog of a room, which can also leave it. Ignored while another overlay
    /// is open.
    pub(super) fn report_room(&mut self, room: RoomId) {
        if self.overlay.is_none() {
            self.message_dialogs.open_report_room(room);
            self.overlay = Some(Overlay::MessageDialog);
        }
    }

    /// Opens the report dialog of a user, which can also ignore them. Ignored while another
    /// overlay is open.
    pub(super) fn report_user(&mut self, user: UserId) {
        if self.overlay.is_none() {
            self.message_dialogs.open_report_user(user);
            self.overlay = Some(Overlay::MessageDialog);
        }
    }

    /// Asks where to save a media file. The choice comes back as [`Message::SaveMediaTo`].
    pub(super) fn save_media(&self, source: MediaRef, name: String) -> Task<Message> {
        let save = (self.host.save_file)(t!("w6-app-save-media-title"), name);
        Task::perform(save, move |destination| {
            Message::SaveMediaTo(source, destination)
        })
    }

    /// Opens the lightbox of a picture. The full file is fetched (no thumbnail): the picture
    /// shows its placeholder until the file is decoded. Does nothing while another overlay is
    /// open.
    pub(super) fn open_lightbox(&mut self, picture: Picture) -> Task<Message> {
        if self.overlay.is_some() {
            return Task::none();
        }
        let request = RequestId::next();
        let source = picture.source.clone();
        let twelve_hour = self.display_prefs.twelve_hour_timestamps;
        self.lightbox = Some(Lightbox::new(picture, request).with_twelve_hour(twelve_hour));
        self.overlay = Some(Overlay::Lightbox);
        self.send(Command::Media(MediaCmd::Fetch {
            request,
            source,
            thumbnail: None,
        }));
        // Drop the keyboard focus of the widgets: a focused text input would take `+`, `-` and
        // Escape. The lightbox replaces the base view, so the composer is not in the tree it walks.
        iced::advanced::widget::operate(iced::advanced::widget::operation::focusable::unfocus())
    }
}
