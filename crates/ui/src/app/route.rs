use super::*;

impl App {
    /// Passes a message to the screen it is for.
    pub(super) fn route(&mut self, message: Message) -> Task<Message> {
        // Whether its account is shown again or not.
        if let Message::Core(key, event) = &message {
            self.left_answer(*key, event);
            self.unsent_answer(*key, event);
        }
        match message {
            Message::Core(key, event) if self.accounts.adding == Some(key) => {
                self.adding_event(key, event)
            }
            Message::Core(key, event) if !self.accounts.routes(key) => {
                self.background_event(key, event)
            }
            Message::Core(key, event) => {
                // Signing out the shown account while another is left: the next one is shown.
                if matches!(event, Event::Session(SessionEvt::LoggedOut { .. }))
                    && self.accounts.slots.len() > 1
                {
                    return self.sign_out_active(key);
                }
                self.settle_session(key, &event);
                // The debug form of a decrypted voice message would print its audio bytes.
                if !matches!(event, Event::Media(MediaEvt::FetchedBytes { .. })) {
                    tracing::trace!(?event, "core event");
                }
                // The mods read every event (features, room names, badges), not only Extras.
                self.extras.on_event(&event);
                if let Event::Rooms(RoomsEvt::Notification(item)) = &event {
                    self.show_notification(item);
                }
                self.show_due_reminder(self.shown_key(), &event);
                self.save_answer(&event);
                self.upgrade_invites_answer(&event);
                self.answer_room_summary(&event);
                self.tabs_event(&event);
                self.apply_recent_searches(&event);
                self.apply_breadcrumbs(&event);
                let alias = self.alias_answer(&event);
                let link = self.link_answer(&event);
                let lightbox = self.lightbox_answer(&event);
                let copy_image = self.copy_image_answer(&event);
                let video = self.video_answer(&event);
                let voice = self.voice_answer(&event);
                self.apply_appearance(&event);
                self.apply_indexing(&event);
                self.apply_display_prefs(&event);
                self.apply_desktop(&event);
                let avatar = self.avatar_answer(&event);
                self.want_avatars(event_avatars(&event));
                if matches!(event, Event::Session(SessionEvt::LoggedOut { .. })) {
                    self.indexing_sent = None;
                    // A bug report sent after the logout must not name the last account.
                    if let Some(slot) = self.accounts.active_slot_mut() {
                        slot.name = None;
                        slot.avatar = None;
                        slot.device = None;
                    }
                    self.avatars.clear();
                    self.display_prefs = DisplayPrefs::default();
                    self.display_read = None;
                    self.display_device_read = None;
                    self.clear_forced_presence();
                    self.live_shares.clear();
                    self.call_screens.clear();
                    self.call_room = None;
                    self.clear_incoming();
                    self.push_display_prefs();
                    // The results of the last account are not kept.
                    self.capabilities = None;
                    self.room.set_group_calls(true);
                    self.search = screens::search::State::default();
                    // Recordings and playbacks of the last account stop with it.
                    self.stop_voice();
                    // The video of the last account is not played on.
                    self.close_video();
                    // The call screens of the last account go with it (its calls stay in the core).
                    self.call_screens.clear();
                    self.call_room = None;
                }
                // The people list needs the own user's power level for kick and ban.
                if let Event::Session(
                    SessionEvt::Restored { account, .. } | SessionEvt::LoggedIn { account, .. },
                ) = &event
                {
                    self.right_panel.set_own_user(Some(account.user_id.clone()));
                    self.spaces.set_own_user(Some(&account.user_id));
                    // The live shares of a previous user are not the new user's: they are dropped.
                    if self.own_user() != Some(&account.user_id) {
                        self.live_shares.clear();
                    }
                    if let Some(slot) = self.accounts.active_slot_mut() {
                        slot.user = Some(account.user_id.clone());
                        slot.device = Some(account.device_id.clone());
                    }
                    self.read_indexing();
                    self.read_display_prefs();
                    self.read_breadcrumbs();
                    self.read_own_profile();
                }
                if let Event::Session(SessionEvt::OwnProfile {
                    display_name,
                    avatar,
                    ..
                }) = &event
                    && let Some(slot) = self.accounts.active_slot_mut()
                {
                    slot.name = display_name.clone();
                    slot.avatar = avatar.clone();
                }
                // The home page greets the session: its user and display name, none after the logout.
                if matches!(
                    event,
                    Event::Session(
                        SessionEvt::Restored { .. }
                            | SessionEvt::LoggedIn { .. }
                            | SessionEvt::LoggedOut { .. }
                            | SessionEvt::OwnProfile { .. }
                    )
                ) {
                    self.room.set_me(self.session_me());
                }
                self.server_info.on_event(&event);
                self.auth.on_event(&event);
                self.shell.on_event(&event);
                self.room_list.on_event(&event);
                let room = self.room.on_event(&event).map(Message::Room);
                // A decline answered after the room list dropped the row closes the invite.
                self.settle_open_invite();
                self.settle_forgotten();
                if matches!(event, Event::Rooms(RoomsEvt::PinnedEvents { .. })) {
                    self.thread.set_pinned(self.room.pinned().clone());
                }
                let thread = self.thread.on_event(&event).map(Message::Thread);
                // A scheduled message that could not be sent stays listed as failed: say so once.
                if let Event::Scheduled(core_api::ScheduledEvt::Failed { .. }) = &event {
                    self.error_toast(t!("w16-scheduled-send-failed"));
                }
                self.dialogs.quick_switcher.on_event(&event);
                self.dialogs.on_event(&event);
                self.answer_invite_check(&event);
                self.answer_slash_send(&event);
                self.answer_leave_forget(&event);
                self.answer_leave_sent(&event);
                self.message_dialogs.on_event(&event);
                let dialog_map = self
                    .message_dialogs
                    .on_media(&event)
                    .map(Message::MessageDialogs);
                self.live_shares.on_answer(&event);
                self.verification.on_event(&event);
                let composer = self.composer.on_event(&event).map(Message::Composer);
                let thread_composer = self
                    .thread_composer
                    .on_event(&event)
                    .map(Message::ThreadComposer);
                self.right_panel.on_event(&event);
                self.room_settings.on_event(&event);
                if let Event::Crypto(CryptoEvt::Status(status)) = &event {
                    self.user_settings.set_crypto_status(Some(*status));
                }
                if let Event::Session(SessionEvt::Capabilities { capabilities }) = &event {
                    self.capabilities = Some(*capabilities);
                }
                self.user_settings.on_event(&event);
                self.spaces.on_event(&event);
                let search = self.search.on_event(&event).map(Message::Search);
                let calls = self.calls_event(&event);
                Task::batch([
                    calls,
                    dialog_map,
                    room,
                    thread,
                    composer,
                    thread_composer,
                    search,
                    alias,
                    link,
                    lightbox,
                    copy_image,
                    video,
                    voice,
                    avatar,
                ])
            }
            Message::ToastAction(id, message) => {
                let dismissed = self
                    .shell
                    .update(screens::shell::Message::DismissToast(id))
                    .map(Message::from);
                Task::batch([dismissed, self.route(*message)])
            }
            Message::CoreStopped(key) => {
                tracing::error!(?key, "the core has stopped");
                // A logout in flight will not be answered: the sign-out dialog stops waiting.
                if self.accounts.routes(key) {
                    self.dialogs.sign_out.core_stopped();
                }
                if self.lock.erases() {
                    return self.erased(key);
                }
                self.core_stopped(key)
            }
            Message::Ext(message) => {
                tracing::warn!(?message, "extension message of an unknown type dropped");
                Task::none()
            }
            Message::SystemTheme(variant) => {
                self.system_variant = variant;
                // Only a theme that follows the system changes the look.
                if self.appearance.mode == Mode::System {
                    self.apply_theme();
                }
                Task::none()
            }
            Message::Avatar(msg) => self.avatars.update(msg).map(Message::Avatar),
            Message::RoomListDiff(key, diff) if self.accounts.routes(key) => {
                self.want_avatars(list_avatars(&diff));
                let task = self.room_list.on_diff(diff).map(Message::from);
                self.end_shares_of_unjoined_rooms();
                if self.search.is_open() {
                    self.search.set_rooms(self.room_list.rooms());
                }
                let opening = self.open_pending();
                self.refresh_open_room();
                self.refresh_recently_viewed();
                self.notify_unread();
                Task::batch([task, opening])
            }
            Message::RoomListDiff(key, diff) => self.background_rooms(key, diff),
            Message::SwitchAccount(key) => self.switch_account(key),
            Message::AddAccount => self.add_account(),
            Message::CancelAddAccount => self.cancel_add_account(),
            Message::Host(event) => self.host_event(event),
            Message::Lock(message) => self.lock_message(message),
            Message::WindowEvent(id, event) => self.window_event(id, event),
            Message::WindowResized(size, maximised) => {
                // A minimised window reports 0x0: keep the last real size.
                if size.width < 1.0 || size.height < 1.0 {
                    return Task::none();
                }
                self.window_size = size;
                self.shell.set_window_width(size.width);
                if !maximised {
                    self.window_geometry.width = size.width.round() as u32;
                    self.window_geometry.height = size.height.round() as u32;
                }
                self.window_geometry.maximised = maximised;
                self.report_geometry();
                Task::none()
            }
            Message::LinkRoomLook(room) => self.look_for_link_room(room),
            Message::ClipboardImage(Some(png)) => {
                let before = self.composer.last_editable();
                let added = self
                    .composer
                    .add_attachment(Attachment::new("clipboard.png", "image/png", png))
                    .map(Message::Composer);
                // Refused, the picture before it is still the last one.
                match self.composer.last_editable() {
                    Some(id)
                        if Some(id) != before
                            && self.overlay.is_none()
                            && self.extras.mods().image_editor.opens_on_paste() =>
                    {
                        Task::batch([added, self.edit_image(ComposerSlot::Room, id)])
                    }
                    _ => added,
                }
            }
            Message::FilesRead(read, failed) => {
                if !failed.is_empty() {
                    let names = failed.join(", ");
                    self.error_toast(t!("w6-app-files-unreadable", names = names.as_str()));
                }
                let tasks: Vec<_> = read
                    .into_iter()
                    .map(|file| self.composer.add_attachment(file).map(Message::Composer))
                    .collect();
                Task::batch(tasks)
            }
            Message::ClipboardImage(None) => {
                tracing::debug!("the clipboard has no image");
                Task::none()
            }
            Message::ImageCopied(result) => self.image_copied(result),
            Message::FilesPicked(paths) if paths.is_empty() => Task::none(),
            Message::FilesPicked(paths) => read_files(paths),
            Message::Lightbox(message) => self.lightbox_message(message),
            Message::Video(message) => self.video_message(message),
            Message::VideoOpened(request, result) => {
                let task = self.video_opened(request, result);
                // Opened behind the app lock: it does not play out loud.
                if self.lock.covers()
                    && let Some(video) = &mut self.video
                {
                    video.pause();
                }
                task
            }
            Message::VideoTick => {
                if let Some(video) = &mut self.video {
                    video.tick();
                }
                Task::none()
            }
            Message::AudioTick => self.voice_tick(),
            Message::SoundPlayed {
                generation,
                report_error,
                account,
                result,
            } => self.sound_played(generation, report_error, account, result),
            Message::RecordingStarted(room, result) => self.recording_started(room, result),
            Message::VoiceRecorded {
                room,
                in_reply_to,
                generation,
                result,
            } => self.voice_recorded(room, in_reply_to, generation, result),
            Message::VoicePlaying(key, generation, result) => {
                self.voice_playing(key, generation, result)
            }
            Message::SaveMediaTo(source, Some(destination)) => {
                let request = RequestId::next();
                self.saves.insert(request);
                self.send(Command::Media(MediaCmd::SaveTo {
                    request,
                    source,
                    destination,
                }));
                Task::none()
            }
            Message::SaveMediaTo(_, None) => Task::none(),
            Message::ExportChatPath(destination) => {
                self.dialogs.export_chat.path_chosen(destination);
                Task::none()
            }
            Message::RecoveryKeyPath(Some(path)) => self.write_recovery_key(path),
            Message::RecoveryKeyPath(None) => Task::none(),
            Message::RecoveryKeySaved(true) => {
                self.success_toast(t!("w6-app-recovery-key-saved"));
                Task::none()
            }
            Message::RecoveryKeySaved(false) => {
                self.error_toast(t!("w6-app-recovery-key-failed"));
                Task::none()
            }
            // Like timeline diffs, a member diff of the previous room is dropped.
            Message::MembersDiff(room, diff) => {
                if self.right_panel.room() == Some(&room) {
                    self.want_avatars(list_avatars(&diff));
                    self.right_panel.on_members(diff);
                    self.room.tiles.set_member_names(self.right_panel.members());
                }
                Task::none()
            }
            Message::SpacesDiff(diff) => {
                self.want_avatars(list_avatars(&diff));
                self.spaces.on_spaces(diff);
                self.settle_open_invite();
                Task::none()
            }
            Message::ScheduledDiff(diff) => {
                if let Err(err) = diff.apply(&mut self.scheduled) {
                    tracing::warn!("scheduled list out of step, it is sent again: {err}");
                }
                Task::none()
            }
            Message::UnreadThreadsDiff(diff) => {
                self.want_avatars(list_avatars(&diff));
                self.room_list.on_unread_threads(diff.clone());
                self.spaces.on_unread_threads(diff);
                Task::none()
            }
            // The screen drops a diff of a space that is no longer the explored one.
            Message::SpaceChildrenDiff(space, diff) => {
                self.want_avatars(list_avatars(&diff));
                self.spaces.on_children(&space, diff);
                Task::none()
            }
            // The dialog drops a picture picked for a room it no longer shows.
            Message::RoomAvatarRead(room, Some((mime, data))) => {
                self.room_settings.set_avatar(&room, mime, data);
                Task::none()
            }
            // A cancelled picker sends nothing: `None` is a file that could not be used.
            Message::RoomAvatarRead(_, None) => {
                self.error_toast(t!("w6-app-avatar-unreadable"));
                Task::none()
            }
            // `/roomavatar`: the picture goes to the room as it is picked.
            Message::SlashAvatarRead(room, Some((mime, data))) => {
                self.send(Command::Rooms(RoomsCmd::SetRoomAvatar {
                    request: RequestId::next(),
                    room,
                    mime,
                    data,
                }));
                Task::none()
            }
            Message::SlashAvatarRead(_, None) => {
                self.error_toast(t!("w6-app-avatar-unreadable"));
                Task::none()
            }
            // The keys scroll the help dialog only while it is the one shown.
            Message::HelpScroll(scroll) if self.message_dialogs.help_is_open() => {
                screens::message_dialogs::help::scroll_task(scroll)
            }
            Message::HelpScroll(_) => Task::none(),
            // The Account tab shows an unusable file itself; the picture is uploaded otherwise.
            Message::OwnAvatarRead(picked) => {
                self.user_settings.set_avatar(picked);
                Task::none()
            }
            Message::KeysExportPath(path) => {
                self.user_settings.set_export_path(path);
                Task::none()
            }
            Message::KeysImportPicked(paths) => {
                self.user_settings.set_import_path(paths.into_iter().next());
                Task::none()
            }
            // A diff of a room that is no longer the open one can still arrive after a switch.
            Message::TimelineDiff(room, diff) => {
                if self.room.timeline_room() == Some(&room) {
                    self.want_avatars(list_avatars(&diff));
                    self.room.on_diff(diff).map(Message::Room)
                } else {
                    Task::none()
                }
            }
            Message::TimelineDiffs(room, diffs) => {
                if self.room.timeline_room() == Some(&room) {
                    for diff in &diffs {
                        self.want_avatars(list_avatars(diff));
                    }
                    self.room.on_diffs(diffs).map(Message::Room)
                } else {
                    Task::none()
                }
            }
            // Like timeline diffs: a diff of a thread that is no longer the open one is dropped.
            Message::ThreadDiff(room, root, diff) => {
                if self.thread.key() == Some((&room, &root)) {
                    self.want_avatars(list_avatars(&diff));
                    self.thread.on_diff(diff).map(Message::Thread)
                } else {
                    Task::none()
                }
            }
            // Ignored while another dialog is open, so it is never replaced.
            Message::OpenQuickSwitcher if self.overlay.is_none() => {
                if !self.recent_searches_loaded {
                    let request = RequestId::next();
                    if self.send(Command::Settings(SettingsCmd::Get {
                        request,
                        key: RECENT_SEARCHES_KEY.to_owned(),
                        level: SettingLevel::Device,
                    })) {
                        self.recent_searches_read = Some(request);
                        self.recent_searches_loaded = true;
                    }
                }
                self.push_quick_switcher_recents();
                self.dialogs
                    .quick_switcher
                    .open(self.room_list.rooms(), self.spaces.spaces());
                self.overlay = Some(Overlay::QuickSwitcher);
                screens::dialogs::quick_switcher::State::focus_task()
                    .map(|m| Message::Dialogs(screens::dialogs::Message::QuickSwitcher(m)))
            }
            Message::OpenQuickSwitcher => Task::none(),
            // Ignored while a dialog is open, and while the search is open (its query stays).
            Message::SearchShortcut
                if self.display_prefs.ctrl_f_for_search
                    && self.overlay.is_none()
                    && !self.search.is_open() =>
            {
                self.open_search();
                Task::none()
            }
            Message::SearchShortcut => Task::none(),
            // Ignored while a dialog is open, so it is never replaced.
            Message::UnreadRoom(forward) if self.overlay.is_none() => {
                match self.room_list.unread_neighbour(forward) {
                    Some(room) => {
                        self.close_explore();
                        self.open_room(&room)
                    }
                    None => Task::none(),
                }
            }
            Message::UnreadRoom(_) => Task::none(),
            Message::StepFolder(forward) => {
                if self.overlay.is_none() {
                    self.room_list
                        .step_folder(&self.extras.mods().room_folders, forward);
                }
                Task::none()
            }
            Message::History(step) => self.step_history(step),
            Message::Tabs(message) => self.tabs_message(message),
            Message::UserActivity => {
                self.note_activity();
                self.user_activity()
            }
            Message::WindowInput => {
                self.note_activity();
                self.window_focused = true;
                self.user_activity()
            }
            Message::UpdateTick => self.check_for_update(false),
            Message::UpdateChecked { manual, result } => {
                self.update_checked(manual, result);
                Task::none()
            }
            Message::UpdateInstalled(result) => self.update_installed(result),
            Message::InstallUpdate(version) => self.install_update(version),
            Message::PresenceTick => {
                if self.screen == Screen::Shell {
                    let state = self.presence.tick(Instant::now());
                    self.send_presence(state);
                    if self.resume.tick(SystemTime::now(), PRESENCE_TICK) {
                        tracing::info!("resumed after sleep: restarting the sync");
                        self.send(Command::Rooms(RoomsCmd::StopSync));
                        self.send(Command::Rooms(RoomsCmd::StartSync));
                    }
                }
                Task::none()
            }
            // The panel of an editor keeps the focus: the fields beside or under it are not reached.
            Message::FocusCycle { backward }
                if matches!(
                    self.overlay,
                    Some(Overlay::ThemeEditor | Overlay::ImageEditor)
                ) =>
            {
                use iced::advanced::widget::operation::{focusable, scope};
                let panel = if self.overlay == Some(Overlay::ImageEditor) {
                    screens::extras::mods::image_editor::PANEL
                } else {
                    screens::extras::themes::editor::PANEL
                };
                let panel = iced::widget::Id::new(panel);
                if backward {
                    iced::advanced::widget::operate(scope(
                        panel,
                        focusable::focus_previous::<Message>(),
                    ))
                } else {
                    iced::advanced::widget::operate(scope(
                        panel,
                        focusable::focus_next::<Message>(),
                    ))
                }
            }
            Message::FocusCycle { backward } => {
                if backward {
                    iced::widget::operation::focus_previous()
                } else {
                    iced::widget::operation::focus_next()
                }
            }
            Message::Escape { captured } => {
                // One level per press: the open dialog, else the search, else the create form.
                // On the picture being edited, it gives up the drag that runs.
                if self.overlay == Some(Overlay::ImageEditor) && captured {
                    return Task::none();
                }
                if self.overlay.is_some() {
                    return self.route(Message::CloseOverlay);
                }
                if self.extras.gif_picker_open() {
                    return self.close_gif_picker_and_focus();
                }
                if self.search.is_open() {
                    // The filter suggestions first.
                    if let Some(focus) = self.search.close_suggestions() {
                        return focus.map(Message::Search);
                    }
                    self.search.close();
                } else if !self.spaces.close_create() {
                    if let Some(task) = self.leave_composer_mode(captured) {
                        return task;
                    }
                    // Nothing to close: a captured Escape belongs to the widget that took it.
                    tracing::trace!(captured, "Escape with nothing to close");
                }
                Task::none()
            }
            Message::CloseOverlay => {
                match self.overlay {
                    Some(Overlay::QuickSwitcher) => {
                        self.dialogs.quick_switcher.close();
                        self.overlay = None;
                    }
                    // Refused while the room is created: the dialog stays open.
                    Some(Overlay::CreateRoom) => {
                        self.dialogs.create_room.cancel();
                        if !self.dialogs.create_room.is_open() {
                            self.overlay = None;
                        }
                    }
                    // Refused while the direct message opens: the dialog stays open.
                    Some(Overlay::StartDm) => {
                        self.dialogs.start_dm.cancel();
                        if !self.dialogs.start_dm.is_open() {
                            self.overlay = None;
                        }
                    }
                    // Refused while a join runs: the dialog stays open.
                    Some(Overlay::ExploreRooms) => {
                        self.dialogs.explore_rooms.cancel();
                        if !self.dialogs.explore_rooms.is_open() {
                            self.overlay = None;
                        }
                    }
                    // Refused while the room is joined: the dialog stays open.
                    Some(Overlay::RoomPreview) => {
                        self.dialogs.room_preview.cancel();
                        if !self.dialogs.room_preview.is_open() {
                            self.overlay = None;
                        }
                    }
                    Some(Overlay::ShareRoom) => {
                        self.dialogs.share_room.cancel();
                        if !self.dialogs.share_room.is_open() {
                            self.overlay = None;
                        }
                    }
                    // Refused while the export runs or its save dialog is open: the dialog stays.
                    Some(Overlay::Schedule) => {
                        self.dialogs.schedule.cancel();
                        if !self.dialogs.schedule.is_open() {
                            self.overlay = None;
                        }
                    }
                    Some(Overlay::ScheduledList) => {
                        self.dialogs.scheduled_list.cancel();
                        if !self.dialogs.scheduled_list.is_open() {
                            self.overlay = None;
                        }
                    }
                    Some(Overlay::ExportChat) => {
                        self.dialogs.export_chat.cancel();
                        if !self.dialogs.export_chat.is_open() {
                            self.overlay = None;
                        }
                    }
                    Some(Overlay::Rageshake) => {
                        self.dialogs.rageshake.cancel();
                        if !self.dialogs.rageshake.is_open() {
                            self.overlay = None;
                        }
                    }
                    Some(Overlay::Devtools) => {
                        self.dialogs.devtools.close();
                        self.overlay = None;
                    }
                    Some(Overlay::Feedback) => {
                        self.dialogs.feedback.cancel();
                        if !self.dialogs.feedback.is_open() {
                            self.overlay = None;
                        }
                    }
                    // Refused while signing out: the dialog stays open.
                    Some(Overlay::SignOut) => {
                        self.dialogs.sign_out.cancel();
                        if !self.dialogs.sign_out.is_open() {
                            self.overlay = None;
                        }
                    }
                    Some(Overlay::InviteUnknown) => {
                        self.dialogs.invite_unknown.cancel();
                        if !self.dialogs.invite_unknown.is_open() {
                            self.overlay = None;
                        }
                    }
                    // The dialog decides: it cancels the flow, and its close intent (flushed
                    // after this message) hides it. While a recovery key is shown, it stays.
                    Some(Overlay::Verification) => self.verification.dismiss(),
                    Some(Overlay::RoomSettings) => {
                        self.room_settings.close();
                        self.overlay = None;
                    }
                    Some(Overlay::UserSettings) => {
                        self.user_settings.close();
                        self.overlay = None;
                    }
                    Some(Overlay::MessageDialog) => {
                        self.message_dialogs.close();
                        self.overlay = None;
                    }
                    Some(Overlay::Lightbox) => {
                        self.lightbox = None;
                        self.overlay = None;
                    }
                    Some(Overlay::Video) => self.close_video(),
                    Some(Overlay::Extras) => {
                        self.extras.overlay_closed();
                        self.overlay = None;
                    }
                    // The editor decides: it asks about changes.
                    Some(Overlay::ImageEditor) => {
                        return self
                            .extras
                            .update(screens::extras::mods::image_editor::Message::Leave.into())
                            .map(Message::Extras);
                    }
                    // The editor decides: it closes its picker first, and asks about changes.
                    Some(Overlay::ThemeEditor) => {
                        return self
                            .extras
                            .update(screens::extras::Message::Themes(
                                screens::extras::themes::Message::Editor(
                                    screens::extras::themes::editor::Message::Escape,
                                ),
                            ))
                            .map(Message::Extras);
                    }
                    _ => self.overlay = None,
                }
                Task::none()
            }
            Message::ServerInfo(m) => self.server_info.update(m).map(Message::ServerInfo),
            Message::Auth(m) => self.auth.update(m).map(Message::Auth),
            Message::Shell(m) => {
                // Closing the toast of an incoming call silences its ringtone.
                if let screens::shell::Message::DismissToast(id) = &m {
                    self.silence_toast(*id);
                }
                self.shell.update(m).map(Message::from)
            }
            Message::RoomList(m) => {
                // Opening a room from the list leaves the space home shown in the room pane.
                if matches!(m, screens::room_list::Message::Open(_)) {
                    self.close_explore();
                    self.pending_open = None;
                    self.pending_event = None;
                    // A click is a new navigation: no mark of an earlier open applies to it.
                    self.nav_event = None;
                    self.nav_replay = None;
                }
                self.room_list.update(m).map(Message::from)
            }
            Message::Room(m) => self.room.update(m).map(Message::Room),
            Message::Composer(m) => self.composer.update(m).map(Message::Composer),
            Message::ThreadComposer(m) => {
                self.thread_composer.update(m).map(Message::ThreadComposer)
            }
            Message::Verification(m) => self.verification.update(m).map(Message::Verification),
            Message::RightPanel(m) => self.right_panel.update(m).map(Message::RightPanel),
            Message::Thread(m) => self.thread.update(m).map(Message::Thread),
            Message::Spaces(m) => {
                if matches!(
                    m,
                    screens::spaces::Message::SelectHome | screens::spaces::Message::SelectSpace(_)
                ) {
                    self.room_list.leave_folder();
                }
                self.spaces.update(m).map(Message::Spaces)
            }
            Message::Dialogs(m) => {
                let task = self.dialogs.update(m).map(Message::Dialogs);
                let task = match self.dialogs.take_clipboard() {
                    Some(text) => Task::batch([task, iced::clipboard::write(text)]),
                    None => task,
                };
                let task = match self.dialogs.take_export_save() {
                    Some(name) => Task::batch([task, self.export_chat_save(name)]),
                    None => task,
                };
                match self.dialogs.rageshake.take_request() {
                    Some(request) => Task::batch([task, self.submit_rageshake(&request)]),
                    None => task,
                }
            }
            Message::RageshakeSent(ticket, result) => {
                self.dialogs.rageshake.on_result(ticket, result);
                Task::none()
            }
            Message::MessageDialogs(m) => {
                self.message_dialogs.update(m);
                Task::none()
            }
            Message::SharePosition(ask, result) => {
                self.message_dialogs.on_position(ask, result);
                Task::none()
            }
            Message::BeaconTick => match self.live_shares.tick(Instant::now()) {
                Some(ask) => Task::perform((self.host.current_position)(), move |result| {
                    Message::BeaconPosition(ask, result)
                }),
                None => Task::none(),
            },
            Message::BeaconPosition(ask, result) => {
                self.live_shares.on_position(ask, result, Instant::now());
                Task::none()
            }
            Message::RoomSettings(m) => self.room_settings.update(m).map(Message::from),
            Message::UserSettings(m) => self.user_settings.update(m).map(Message::from),
            Message::Search(m) => self.search.update(m).map(Message::Search),
            Message::Misc(m) => self.misc.update(m).map(Message::Misc),
            Message::Call(m) => self.call.update(m).map(Message::Call),
            Message::CallView(room, m) => self.call_view_message(room, m),
            Message::CallFrames(frames) => {
                self.call_frames(frames);
                Task::none()
            }
            Message::IncomingCall(action) => self.incoming_action(action),
            Message::Extras(m) => {
                let closes_gif = matches!(m, screens::extras::Message::CloseGifPicker);
                let task = self.extras.update(m).map(Message::Extras);
                if closes_gif {
                    Task::batch([task, self.close_gif_picker_and_focus()])
                } else {
                    task
                }
            }
        }
    }
}
