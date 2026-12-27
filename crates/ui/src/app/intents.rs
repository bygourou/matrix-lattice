use super::*;

impl App {
    /// Escape leaves a reply or an edit in the thread composer first (the thread is drawn over
    /// the room), then in the main composer. A captured Escape belongs to the widget that took
    /// it, and returns None. Returns None when neither composer is in a reply or an edit.
    pub(super) fn leave_composer_mode(&mut self, captured: bool) -> Option<Task<Message>> {
        if captured {
            return None;
        }
        if let Some(task) = self.thread_composer.leave_mode() {
            return Some(task.map(Message::ThreadComposer));
        }
        self.composer
            .leave_mode()
            .map(|task| task.map(Message::Composer))
    }

    /// Opens the thread rooted on `root` in the open room, and shows the right panel if it is
    /// hidden: the thread takes the panel's place. Does nothing without an open room.
    pub(super) fn open_thread(&mut self, root: EventId) -> Task<Message> {
        let Some(room) = self.room.timeline_room().cloned() else {
            return Task::none();
        };
        self.thread.open(room, root);
        self.thread.set_pinned(self.room.pinned().clone());
        if self.shell.right_panel_open() {
            Task::none()
        } else {
            self.shell
                .update(screens::shell::Message::ToggleRightPanel)
                .map(Message::from)
        }
    }

    /// Shows the notifications page of the right panel, and shows the panel when it is hidden.
    /// An open thread is closed: the thread is drawn first in the panel, so the page would be
    /// hidden behind it. When the page is already shown, the bell closes the panel.
    pub(super) fn open_notifications(&mut self) -> Task<Message> {
        let page_shown = self.shell.right_panel_open()
            && self.right_panel.page() == &screens::right_panel::Page::Notifications
            && self.thread.key().is_none();
        if page_shown {
            return self
                .shell
                .update(screens::shell::Message::ToggleRightPanel)
                .map(Message::from);
        }
        self.thread.close();
        self.open_right_panel_page(screens::right_panel::Message::OpenNotifications)
    }

    /// The title of the room list: the name of the selected space, "Home" when none is.
    pub(super) fn room_list_title(&self) -> String {
        match self.spaces.scope() {
            SpaceScope::Space(id) => self
                .spaces
                .spaces()
                .iter()
                .find(|space| &space.id == id)
                .map(|space| space.name.clone())
                .unwrap_or_else(|| t!("w6-spaces-home")),
            SpaceScope::Home { .. } => t!("w6-spaces-home"),
        }
    }

    /// Applies `message` to the right panel, and shows the panel when it is hidden (see
    /// [`Self::open_notifications`]).
    pub(super) fn open_right_panel_page(
        &mut self,
        message: screens::right_panel::Message,
    ) -> Task<Message> {
        let page = self.right_panel.update(message).map(Message::RightPanel);
        if self.shell.right_panel_open() {
            page
        } else {
            let show = self
                .shell
                .update(screens::shell::Message::ToggleRightPanel)
                .map(Message::from);
            Task::batch([page, show])
        }
    }

    /// Handles what the thread view asks for: its close button, the save of a media file, the
    /// jump to an event of the room, and the message dialogs of a reply.
    pub(super) fn thread_intent(&mut self, intent: screens::thread::Intent) -> Task<Message> {
        use screens::thread::Intent;
        match intent {
            Intent::Close => {
                self.thread.close();
                Task::none()
            }
            Intent::SaveMedia { source, name } => self.save_media(source, name),
            Intent::CopyImage(source) => self.copy_image(source),
            Intent::OpenImage(picture) => self.open_lightbox(picture),
            Intent::OpenVideo(clip) => self.open_video(clip),
            Intent::JumpTo(event) => match self.room.current().cloned() {
                Some(room) => self.room.jump_to(room, event).map(Message::Room),
                None => Task::none(),
            },
            Intent::OpenEvent(room, event) => self.open_event(room, event),
            Intent::JumpByChoice(choice) => self
                .room
                .jump_by_choice(choice, now_ms(), &local_zone())
                .map(Message::Room),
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
            Intent::Reply(key) => match self.thread.event(&key) {
                Some(event) => self
                    .thread_composer
                    .reply_to(event)
                    .map(Message::ThreadComposer),
                None => Task::none(),
            },
            Intent::Edit(key) => match self.thread.event(&key) {
                Some(event) => self
                    .thread_composer
                    .edit(event)
                    .map(Message::ThreadComposer),
                None => Task::none(),
            },
            Intent::Quote(text) => self
                .thread_composer
                .quote(&text)
                .map(Message::ThreadComposer),
        }
    }

    /// Handles what the thread's composer asks for.
    pub(super) fn thread_composer_intent(
        &mut self,
        intent: screens::composer::Intent,
    ) -> Task<Message> {
        use screens::composer::Intent;
        match intent {
            Intent::EditImage(id) => self.edit_image(ComposerSlot::Thread, id),
            Intent::EditDone(ticket, attachment) => {
                self.parked_edit_done(ticket, attachment);
                Task::none()
            }
            Intent::Notify(text) => {
                self.error_toast(text);
                Task::none()
            }
            Intent::Suggest { kind, query } => {
                self.thread_composer.suggest(
                    kind,
                    query,
                    self.right_panel.members(),
                    self.room_list.rooms(),
                );
                Task::none()
            }
            Intent::DecorationClicked { source, id, anchor } => {
                self.decoration_clicked(ComposerSlot::Thread, source, id, anchor);
                Task::none()
            }
            Intent::External(message) => self.extras.update(message).map(Message::Extras),
            // Edit of the last message is for the main timeline only.
            Intent::EditLast => {
                tracing::debug!(?intent, "not available in a thread");
                Task::none()
            }
            // Scheduling is for the main timeline: its menu is not offered in a thread.
            Intent::Schedule { .. } | Intent::OpenScheduled(_) => {
                tracing::debug!(?intent, "scheduled messages are for the main timeline");
                Task::none()
            }
            // The thread composer does not offer the file picker or clipboard files yet: its
            // requests are dropped (the GIF picker attaches its GIF to it directly).
            Intent::ReadClipboard | Intent::PickFiles => {
                tracing::debug!(
                    ?intent,
                    "file picking is not offered in the thread composer"
                );
                Task::none()
            }
            // The poll is created in the thread: its root is the thread of the poll.
            Intent::CreatePoll => {
                let root = self.thread.key().map(|(_, root)| root.clone());
                self.create_poll(root);
                Task::none()
            }
            // The location is shared in the thread: its root is the thread of the location.
            Intent::ShareLocation => {
                let root = self.thread.key().map(|(_, root)| root.clone());
                self.share_location(root);
                Task::none()
            }
            // Recording is wired with the host's recorder (M1e).
            Intent::StartRecording | Intent::CancelRecording | Intent::SendRecording => {
                Task::none()
            }
            // The thread panel has no timeline of its own to scroll: only the room one.
            Intent::Sent => Task::none(),
            Intent::ShowHelp => {
                self.show_help();
                Task::none()
            }
            Intent::ShowDevtools(room) => self.show_devtools(room),
            Intent::PickRoomAvatar(room) => {
                self.pick_picture(move |picked| Message::SlashAvatarRead(room.clone(), picked))
            }
            Intent::SetRoomAvatarUrl { room, url } => {
                self.send_slash(|request| {
                    Command::Rooms(RoomsCmd::SetRoomAvatarUrl { request, room, url })
                });
                Task::none()
            }
            Intent::Invite { room, user, reason } => {
                self.invite(Invite { room, user, reason });
                Task::none()
            }
        }
    }

    /// Handles an intent of the extras screen and its mods.
    pub(super) fn extras_intent(&mut self, intent: screens::extras::Intent) -> Task<Message> {
        match intent {
            screens::extras::Intent::Decorations { slot, text, items } => {
                self.autocorrect_composer(slot).set_external_decorations(
                    screens::extras::autocorrect::SOURCE,
                    &text.0,
                    items,
                );
                Task::none()
            }
            screens::extras::Intent::OpenRoom(room) => self.open_room(&room),
            screens::extras::Intent::ShowFolder(folder) => self
                .room_list
                .update(screens::room_list::Message::Folder(Some(folder)))
                .map(Message::from),
            screens::extras::Intent::OpenOverlay => {
                match self.overlay {
                    None => self.overlay = Some(Overlay::Extras),
                    // The settings "Open" button of a subscription: its matches replace the
                    // settings dialog.
                    Some(Overlay::UserSettings) => {
                        self.user_settings.close();
                        self.overlay = Some(Overlay::Extras);
                    }
                    Some(_) => {}
                }
                Task::none()
            }
            // The extras screen turns it into `OpenOverlay` when it gives its intents.
            screens::extras::Intent::OpenModDialog(_) => Task::none(),
            // The same, into `OpenExtensionsSettings`.
            screens::extras::Intent::OpenModSettings(_) => Task::none(),
            screens::extras::Intent::ReplaceDraft {
                room,
                thread,
                old,
                new,
            } => self.replace_draft(&room, thread.as_ref(), &old.0, new.0),
            screens::extras::Intent::CloseOverlay => {
                if self.overlay == Some(Overlay::Extras) {
                    self.extras.overlay_closed();
                    self.overlay = None;
                }
                Task::none()
            }
            screens::extras::Intent::Toast(text) => {
                self.info_toast(text);
                Task::none()
            }
            // The "+N" button: the Subscriptions settings page, in the user settings. Another
            // dialog stays and the intent is dropped (open_intent does nothing then).
            // The same for the settings page of a mod, which the extras screen selected.
            screens::extras::Intent::OpenSubscriptionSettings
            | screens::extras::Intent::OpenExtensionsSettings => {
                if self.overlay == Some(Overlay::Extras) {
                    self.extras.overlay_closed();
                    self.overlay = None;
                }
                self.open_intent(screens::shell::Intent::OpenUserSettingsAt(
                    screens::user_settings::Section::Extensions,
                ));
                Task::none()
            }
            screens::extras::Intent::AttachGif { target, attachment } => {
                self.attach_gif(target, attachment)
            }
            screens::extras::Intent::JumpToEvent { room, event } => {
                // Jump closes the saved messages dialog first.
                if self.overlay == Some(Overlay::Extras) {
                    self.extras.overlay_closed();
                    self.overlay = None;
                }
                self.open_event(room, event)
            }
            screens::extras::Intent::OpenReminder { room, event } => {
                if self.overlay == Some(Overlay::Extras) {
                    self.extras.overlay_closed();
                    self.overlay = None;
                }
                self.open_reminder(room, event)
            }
            screens::extras::Intent::ApplyPresence(forced) => {
                self.apply_forced_presence(forced);
                Task::none()
            }
            screens::extras::Intent::ThemeChanged => {
                self.apply_theme();
                Task::none()
            }
            screens::extras::Intent::PickThemeFile => {
                let pick = (self.host.pick_files)(t!("w10-themes-pick-title"));
                Task::perform(pick, |paths| paths).then(read_theme_file)
            }
            screens::extras::Intent::PickThemeImage { blurred } => {
                tracing::info!(blurred, "theme image: file dialog opened");
                let pick = (self.host.pick_files)(t!("w10-themes-image-pick-title"));
                Task::perform(pick, |paths| paths)
                    .then(move |paths| prepare_theme_image(paths, blurred))
            }
            screens::extras::Intent::OpenImageEditor => {
                if self.overlay.is_none() {
                    self.overlay = Some(Overlay::ImageEditor);
                }
                Task::none()
            }
            screens::extras::Intent::CloseImageEditor(slot) => {
                if self.overlay != Some(Overlay::ImageEditor) {
                    return Task::none();
                }
                self.overlay = None;
                self.focus_composer_if_free(slot)
            }
            screens::extras::Intent::ApplyImageEdit { slot, id, edit } => match slot {
                ComposerSlot::Room => self
                    .composer
                    .apply_image_edit(id, edit)
                    .map_or_else(Task::none, |task| task.map(Message::Composer)),
                ComposerSlot::Thread => self
                    .thread_composer
                    .apply_image_edit(id, edit)
                    .map_or_else(Task::none, |task| task.map(Message::ThreadComposer)),
            },
            screens::extras::Intent::OpenThemeEditor => {
                match self.overlay {
                    Some(Overlay::UserSettings) => self.user_settings.close(),
                    Some(Overlay::Extras) => self.extras.overlay_closed(),
                    None | Some(Overlay::ThemeEditor) => {}
                    // Another dialog came first: the flush closes the editor.
                    Some(_) => return Task::none(),
                }
                self.overlay = Some(Overlay::ThemeEditor);
                Task::none()
            }
            screens::extras::Intent::CloseThemeEditor => {
                if self.overlay == Some(Overlay::ThemeEditor) {
                    self.overlay = None;
                }
                Task::none()
            }
            screens::extras::Intent::PickThemeEditorImage { serial, image } => {
                let pick = (self.host.pick_files)(t!("theme-editor-picture-pick-title"));
                Task::perform(pick, |paths| paths)
                    .then(move |paths| read_editor_image(paths, serial, image))
            }
            screens::extras::Intent::CopyTheme(text) => iced::clipboard::write(text.0),
            screens::extras::Intent::ExportTheme { id, name, text } => {
                self.export_theme(id, &name, text)
            }
            screens::extras::Intent::CopyText(text) => iced::clipboard::write(text),
            screens::extras::Intent::PickNotificationSound => {
                if !self.host.audio_supported {
                    let result =
                        Err(screens::extras::notification_sounds::PickError::AudioUnavailable);
                    return Task::done(Message::Extras(
                        screens::extras::Message::NotificationSounds(
                            screens::extras::notification_sounds::Message::FilePicked(result),
                        ),
                    ));
                }
                let pick = (self.host.pick_files)(t!("w10-notification-sounds-pick-title"));
                let validate = self.host.validate_audio.clone();
                Task::perform(pick, |paths| paths).then(move |paths| {
                    let validate = validate.clone();
                    read_notification_sound_file(paths, validate)
                })
            }
            screens::extras::Intent::PlayNotificationSound { path, volume } => {
                let account = self.shown_key();
                self.play_sound_file(path, volume, true, Some(account))
            }
        }
    }

    /// Opens the image editor on the attachment `id` of a composer.
    pub(super) fn edit_image(&mut self, slot: ComposerSlot, id: u64) -> Task<Message> {
        use screens::extras::mods::image_editor;
        let composer = match slot {
            ComposerSlot::Room => &self.composer,
            ComposerSlot::Thread => &self.thread_composer,
        };
        if self.overlay.is_some() {
            return Task::none();
        }
        let Some(source) = composer.image_to_edit(id) else {
            return Task::none();
        };
        let open = self
            .extras
            .update(image_editor::Message::Open(slot, id, source).into())
            .map(Message::Extras);
        // The keys are for the editor now: the field under it lets the focus go.
        let panel = iced::widget::Id::new(image_editor::PANEL);
        Task::batch([iced::widget::operation::focus(panel), open])
    }

    /// Shows the Edit buttons while the Image editor mod is on, and closes its editor when the
    /// picture is no longer in its composer (the room changed) or something else took the window.
    /// When the picture is gone and no other overlay is open, the composer gets the focus back
    /// (unless the app lock covers it).
    pub(super) fn sync_image_editor(&mut self) -> Task<Message> {
        let on = self.extras.mods().image_editor.is_on();
        self.composer.set_image_editing(on);
        self.thread_composer.set_image_editing(on);
        let Some((slot, id)) = self.extras.mods().image_editor.target() else {
            return Task::none();
        };
        let composer = match slot {
            ComposerSlot::Room => &self.composer,
            ComposerSlot::Thread => &self.thread_composer,
        };
        let here = composer.image_to_edit(id).is_some();
        if here && self.overlay == Some(Overlay::ImageEditor) {
            return Task::none();
        }
        let lost = self.extras.mods().image_editor.has_changes();
        self.extras.image_editor_mut().close();
        if lost {
            self.info_toast(t!("mod-image-editor-closed"));
        }
        if !here && self.overlay == Some(Overlay::ImageEditor) {
            self.overlay = None;
            return self.focus_composer_if_free(slot);
        }
        Task::none()
    }

    /// Focuses the composer of `slot` again, unless another overlay is open or the app lock
    /// covers it.
    fn focus_composer_if_free(&mut self, slot: ComposerSlot) -> Task<Message> {
        if self.overlay.is_some() || self.lock.covers() {
            return Task::none();
        }
        let focus = screens::composer::Message::FocusEditor;
        match slot {
            ComposerSlot::Room => self.composer.update(focus).map(Message::Composer),
            ComposerSlot::Thread => self
                .thread_composer
                .update(focus)
                .map(Message::ThreadComposer),
        }
    }

    /// Puts `new` in place of the draft `old` of a composer, as one edit that can be undone. A
    /// composer that moved to another room, or whose text changed since, is left as it is.
    fn replace_draft(
        &mut self,
        room: &RoomId,
        thread: Option<&EventId>,
        old: &str,
        new: String,
    ) -> Task<Message> {
        let composer = match thread {
            Some(_) => &mut self.thread_composer,
            None => &mut self.composer,
        };
        if composer.room() != Some(room) || composer.thread() != thread || composer.text() != old {
            self.info_toast(t!("mod-translate-draft-changed"));
            return Task::none();
        }
        let message = screens::composer::Message::ReplaceRange {
            range: 0..old.len(),
            with: ComposerText(new),
        };
        let task = composer.update(message);
        match thread {
            Some(_) => task.map(Message::ThreadComposer),
            None => task.map(Message::Composer),
        }
    }

    /// Tells the Translate mod the text its messages have now, in the timelines that show them: an
    /// edited or removed message loses its translation before it is drawn again.
    pub(super) fn sync_translations(&mut self) {
        let open = self.room.timeline_room().cloned();
        let thread = self.thread.key().map(|(room, _)| room.clone());
        let thread = thread.filter(|room| open.as_ref() != Some(room));
        for room in open.iter().chain(thread.iter()) {
            for event in self.extras.mods().translate.messages_in(room) {
                let key = EventKey::Remote(event.clone());
                // Not loaded: it is told when the timeline that holds it is.
                let Some(item) = self.room.event(&key).or_else(|| self.thread.event(&key)) else {
                    continue;
                };
                let text = screens::extras::mods::translate::text_of(item).map(str::to_owned);
                self.extras
                    .translate_mut()
                    .message_changed(room, &event, text.as_deref());
            }
        }
    }

    /// The composer of an Autocorrect slot.
    pub(super) fn autocorrect_composer(
        &mut self,
        slot: ComposerSlot,
    ) -> &mut screens::composer::State {
        match slot {
            ComposerSlot::Room => &mut self.composer,
            ComposerSlot::Thread => &mut self.thread_composer,
        }
    }

    /// Gives the composers' texts to the Autocorrect check, and the native spellcheck setting to
    /// both composers. Nothing is sent while the feature is off.
    pub(super) fn sync_autocorrect(&mut self) -> Vec<Task<Message>> {
        let native_off = self.extras.native_spellcheck_off();
        self.composer.set_native_spelling(!native_off);
        self.thread_composer.set_native_spelling(!native_off);
        self.extras
            .set_twelve_hour(self.display_prefs.twelve_hour_timestamps);
        let clean_urls = self.extras.clean_urls_on();
        self.composer.set_clean_urls(clean_urls);
        self.thread_composer.set_clean_urls(clean_urls);
        // The rules are given again only when they changed (compiled by the extras state).
        let revision = self.extras.text_rules_revision();
        if self.text_rules_revision != Some(revision) {
            self.text_rules_revision = Some(revision);
            let rules = self.extras.text_rules().to_vec();
            self.composer.set_text_rules(rules.clone());
            self.thread_composer.set_text_rules(rules);
        }
        let anonymise = self.extras.anonymise_uploads_on();
        self.composer.set_anonymise_uploads(anonymise);
        self.thread_composer.set_anonymise_uploads(anonymise);
        let split = self.extras.split_settings();
        self.composer.set_split_settings(split);
        self.thread_composer.set_split_settings(split);
        let own_user = self.own_user().cloned();
        self.composer.set_own_user(own_user.clone());
        self.thread_composer.set_own_user(own_user);
        let revision = self.extras.custom_commands_revision();
        if self.custom_commands_revision != Some(revision) {
            self.custom_commands_revision = Some(revision);
            let commands = self.extras.custom_commands().to_vec();
            self.composer.set_custom_commands(commands.clone());
            self.thread_composer.set_custom_commands(commands);
        }
        if !self.extras.autocorrect_on() {
            // Turned on again later: both texts are given again then.
            self.autocorrect_revisions = [None, None];
            return Vec::new();
        }
        let mut tasks = Vec::new();
        for slot in [ComposerSlot::Room, ComposerSlot::Thread] {
            let revision = self.autocorrect_composer(slot).text_revision();
            let seen = *self.autocorrect_revision(slot);
            // The text is cloned only when it changed, or when the settings were read since.
            if seen == Some(revision) && !self.extras.wants_text(slot) {
                continue;
            }
            *self.autocorrect_revision(slot) = Some(revision);
            let text = self.autocorrect_composer(slot).text();
            tasks.push(self.extras.composer_text(slot, text).map(Message::Extras));
        }
        tasks
    }

    /// Tells the room and thread timelines whether their pictures and videos are blurred: the
    /// BlurMedia mod is on and its scope covers the open room (a direct message or not).
    pub(super) fn sync_blur_media(&mut self) {
        let blur = self.extras.blur_media(self.room.is_direct());
        self.room.set_blur(blur);
        self.thread.set_blur(blur);
    }

    /// Tells the room and thread timelines the playback speed chip of voice and audio tiles,
    /// and applies a speed change to the playback in progress.
    pub(super) fn sync_playback_speed(&mut self) {
        let speed = self.extras.playback_speed();
        if speed == self.playback_speed {
            return;
        }
        self.playback_speed = speed;
        self.room.set_playback_speed(speed);
        self.thread.set_playback_speed(speed);
        if let Some(active) = &self.playback {
            let factor = speed.unwrap_or(1.0);
            active.player.with(|playback| playback.set_speed(factor));
        }
    }

    /// Tells the room and thread timelines whether their quote cards are on: the
    /// MessageLinkPreviews mod is on.
    pub(super) fn sync_quote_links(&mut self) {
        let on = self.extras.message_link_previews_on();
        self.room.set_quote_links(on);
        self.thread.set_quote_links(on);
    }

    /// Tells the right panel whether user notes are shown.
    pub(super) fn sync_user_notes(&mut self) {
        self.right_panel
            .set_user_notes_on(self.extras.user_notes_on());
    }

    /// Tells the timelines whether code link previews are on.
    pub(super) fn sync_code_previews(&mut self) {
        let code = self.extras.code_link_previews_on();
        self.room.set_code_previews(code);
        self.thread.set_code_previews(code);
    }

    /// Tells the room list and the quick switcher whether resting on a room preloads it
    /// (the PreloadOnHover mod), and which room is open, so the open room is never preloaded.
    pub(super) fn sync_preload_on_hover(&mut self) {
        let on = self.extras.preload_on_hover_on();
        let aggressiveness = self.extras.preload_aggressiveness();
        let open = self.room.current().cloned();
        self.room_list.set_preload_on_hover(on);
        self.room_list.set_preload_aggressiveness(aggressiveness);
        self.room_list.set_open_room(open.clone());
        self.dialogs.quick_switcher.set_preload_on_hover(on);
        self.dialogs
            .quick_switcher
            .set_preload_aggressiveness(aggressiveness);
        self.dialogs.quick_switcher.set_open_room(open);
    }

    /// Leaves the folder the room list shows when it is gone, or the feature is off.
    pub(super) fn sync_folders(&mut self) {
        self.room_list
            .sync_folders(&self.extras.mods().room_folders);
    }

    /// Tells the avatars and the screens whether the streamer mode hides the names, the avatars
    /// and the previews: they read the flag when they are drawn. It is on while the StreamerMode
    /// feature is on, and while the features are not known yet (see `streamer_hides`).
    pub(super) fn sync_streamer_mode(&self) {
        avatar::set_streamer_mode(self.extras.streamer_hides());
    }

    /// The revision of a composer's text last given to the Autocorrect check.
    pub(super) fn autocorrect_revision(&mut self, slot: ComposerSlot) -> &mut Option<u64> {
        match slot {
            ComposerSlot::Room => &mut self.autocorrect_revisions[0],
            ComposerSlot::Thread => &mut self.autocorrect_revisions[1],
        }
    }

    /// A click on a decoration of a composer. The Autocorrect mod's matches open their popover,
    /// for the text the composer holds; other sources are only logged (their text is not).
    pub(super) fn decoration_clicked(
        &mut self,
        slot: ComposerSlot,
        source: &'static str,
        id: u64,
        anchor: Rectangle,
    ) {
        if source != screens::extras::autocorrect::SOURCE {
            tracing::debug!(source, id, "decoration clicked");
            return;
        }
        let text = self.autocorrect_composer(slot).text();
        if let Some(items) = self.extras.autocorrect_popover(slot, id, &text) {
            self.autocorrect_composer(slot)
                .open_external_popover(anchor, items);
        }
    }

    /// Handles what the composer asks for. Clipboard files and uploads are 6.5b.
    pub(super) fn composer_intent(&mut self, intent: screens::composer::Intent) -> Task<Message> {
        use screens::composer::Intent;
        match intent {
            Intent::DecorationClicked { source, id, anchor } => {
                self.decoration_clicked(ComposerSlot::Room, source, id, anchor);
                Task::none()
            }
            Intent::External(message) => self.extras.update(message).map(Message::Extras),
            Intent::EditLast => match self.room.last_editable() {
                Some(event) => self.composer.edit(event).map(Message::Composer),
                None => Task::none(),
            },
            Intent::ReadClipboard => self.read_clipboard_image(),
            Intent::EditImage(id) => self.edit_image(ComposerSlot::Room, id),
            Intent::EditDone(ticket, attachment) => {
                self.parked_edit_done(ticket, attachment);
                Task::none()
            }
            Intent::PickFiles => self.pick_files(),
            Intent::Notify(text) => {
                self.error_toast(text);
                Task::none()
            }
            Intent::Suggest { kind, query } => {
                self.composer.suggest(
                    kind,
                    query,
                    self.right_panel.members(),
                    self.room_list.rooms(),
                );
                Task::none()
            }
            Intent::Schedule { room, message } => self.open_schedule(room, message),
            Intent::OpenScheduled(room) => self.open_scheduled(room),
            Intent::CreatePoll => {
                self.create_poll(None);
                Task::none()
            }
            Intent::ShareLocation => {
                self.share_location(None);
                Task::none()
            }
            Intent::StartRecording => self.start_recording(),
            Intent::CancelRecording => {
                self.cancel_recording();
                Task::none()
            }
            Intent::SendRecording => self.send_recording(),
            Intent::Sent => self
                .room
                .update(screens::room::Message::JumpToBottom)
                .map(Message::Room),
            Intent::ShowHelp => {
                self.show_help();
                Task::none()
            }
            Intent::ShowDevtools(room) => self.show_devtools(room),
            Intent::PickRoomAvatar(room) => {
                self.pick_picture(move |picked| Message::SlashAvatarRead(room.clone(), picked))
            }
            Intent::SetRoomAvatarUrl { room, url } => {
                self.send_slash(|request| {
                    Command::Rooms(RoomsCmd::SetRoomAvatarUrl { request, room, url })
                });
                Task::none()
            }
            Intent::Invite { room, user, reason } => {
                self.invite(Invite { room, user, reason });
                Task::none()
            }
        }
    }

    /// Sends `/invite`. With the Preferences switch on, the profile of the person is looked up
    /// first and the answer comes back to [`Self::answer_invite_check`]; else the invite goes at
    /// once.
    pub(super) fn invite(&mut self, invite: Invite) {
        if !self.display_prefs.prompt_before_invite_unknown {
            self.send_invite(invite);
            return;
        }
        let request = RequestId::next();
        let user = invite.user.clone();
        if self.send(Command::Rooms(RoomsCmd::GetUserProfile { request, user })) {
            self.invite_checks.push((request, invite));
        } else {
            self.error_toast(t!(
                "w11-invite-failed",
                users = invite.user.as_str().to_owned()
            ));
        }
    }

    /// Sends the invite to the core. A refusal is toasted with the server's reason, see
    /// [`Self::answer_slash_send`].
    pub(super) fn send_invite(&mut self, invite: Invite) {
        self.send_slash(|request| {
            Command::Rooms(RoomsCmd::InviteUser {
                request,
                room: invite.room,
                user: invite.user,
                reason: invite.reason,
            })
        });
    }

    /// Sends a slash command the app runs, and tracks its answer so a refusal is toasted.
    pub(super) fn send_slash(&mut self, command: impl FnOnce(RequestId) -> Command) {
        let request = RequestId::next();
        self.slash_sends.push(request);
        self.send(command(request));
    }

    /// Toasts the refusal of a slash command the app sent, with the server's reason, and forgets
    /// the send once it is answered. Answers to other requests are ignored.
    pub(super) fn answer_slash_send(&mut self, event: &Event) {
        let (request, refusal) = match event {
            Event::Error {
                request: Some(request),
                kind,
                ..
            } => (*request, Some(kind)),
            Event::Rooms(RoomsEvt::ActionDone { request }) => (*request, None),
            _ => return,
        };
        let Some(index) = self
            .slash_sends
            .iter()
            .position(|pending| *pending == request)
        else {
            return;
        };
        self.slash_sends.remove(index);
        if let Some(kind) = refusal {
            self.error_toast(crate::screens::composer::commands::failure_text(kind));
        }
    }

    /// Records a leave the room list sent with "forget this room too": the room is forgotten
    /// once the leave is answered.
    pub(super) fn track_leave_forget(&mut self, request: RequestId, room: RoomId) {
        self.leave_forgets.push((request, room));
    }

    /// Closes the open room once a leave of it is answered, whatever sent the leave (the room
    /// list, `/part`, a report, a space): a left room is in no list, so its view must not stay
    /// open. A failed leave keeps the room open. Answers to other requests are ignored.
    pub(super) fn answer_leave_sent(&mut self, event: &Event) {
        let (request, left) = match event {
            Event::Rooms(RoomsEvt::ActionDone { request }) => (*request, true),
            Event::Error {
                request: Some(request),
                ..
            } => (*request, false),
            _ => return,
        };
        if let Some(index) = self
            .leave_sends
            .iter()
            .position(|(pending, _)| *pending == request)
        {
            let (_, room) = self.leave_sends.remove(index);
            if left {
                self.forget_history_room(&room);
            }
            if left && self.room.current() == Some(&room) {
                self.room.close();
            }
        }
    }

    /// Sends the forget of a room the app just left, once the leave is answered. A failed leave
    /// keeps the room and sends nothing; a refused forget is toasted with the server's reason.
    /// Answers to other requests are ignored.
    pub(super) fn answer_leave_forget(&mut self, event: &Event) {
        let (request, refusal) = match event {
            Event::Error {
                request: Some(request),
                kind,
                ..
            } => (*request, Some(kind)),
            Event::Rooms(RoomsEvt::ActionDone { request }) => (*request, None),
            _ => return,
        };
        if let Some(index) = self
            .leave_forgets
            .iter()
            .position(|(pending, _)| *pending == request)
        {
            let (_, room) = self.leave_forgets.remove(index);
            if refusal.is_none() {
                let forget = RequestId::next();
                self.forget_sends.push((forget, room.clone()));
                self.send(Command::Rooms(RoomsCmd::Forget {
                    request: forget,
                    room,
                }));
            }
            return;
        }
        let Some(index) = self
            .forget_sends
            .iter()
            .position(|(pending, _)| *pending == request)
        else {
            return;
        };
        let (_, room) = self.forget_sends.remove(index);
        if refusal.is_none() {
            self.forget_history_room(&room);
        }
        match refusal {
            Some(kind) => {
                self.error_toast(crate::screens::composer::commands::failure_text(kind));
            }
            // A forgotten room is in no list: its open view closes, so it does not stay stale.
            None if self.room.current() == Some(&room) => self.room.close(),
            None => {}
        }
    }

    /// Applies the core's answer to a profile look-up of `/invite`: the person exists, so the
    /// invite is sent; the person is not found, so the warning opens; another failure is a toast
    /// and nothing is sent. Answers to other requests are ignored.
    pub(super) fn answer_invite_check(&mut self, event: &Event) {
        let request = match event {
            Event::Rooms(RoomsEvt::UserProfile { request, .. }) => *request,
            Event::Error {
                request: Some(request),
                ..
            } => *request,
            _ => return,
        };
        let Some(index) = self
            .invite_checks
            .iter()
            .position(|(pending, _)| *pending == request)
        else {
            return;
        };
        let (_, invite) = self.invite_checks.remove(index);
        match event {
            Event::Rooms(RoomsEvt::UserProfile { .. }) => self.send_invite(invite),
            Event::Error {
                kind: core_api::ErrorKind::NotFound,
                ..
            } => self.warn_unknown_invite(invite),
            _ => self.error_toast(t!(
                "w11-invite-failed",
                users = invite.user.as_str().to_owned()
            )),
        }
    }

    /// Opens the warning about a person whose profile was not found. With another overlay open
    /// the warning has no place: a toast says the person may not exist, and nothing is sent.
    pub(super) fn warn_unknown_invite(&mut self, invite: Invite) {
        if self.overlay.is_some() {
            self.error_toast(t!(
                "w11-invite-unknown",
                users = invite.user.as_str().to_owned()
            ));
            return;
        }
        self.dialogs.invite_unknown.open(invite);
        self.overlay = Some(Overlay::InviteUnknown);
    }

    /// Opens the command help dialog (`/help`). With another overlay open, says so in a toast
    /// and keeps that overlay: the composer has already cleared the command.
    pub(super) fn show_help(&mut self) {
        if self.overlay.is_some() {
            self.info_toast(t!("w11-slash-help-busy"));
            return;
        }
        self.message_dialogs.open_help();
        self.overlay = Some(Overlay::MessageDialog);
    }

    /// Opens the developer tools dialog of `room` (`/devtools`), named as the room header names
    /// it. Ignored while another overlay is open, as the other dialogs are.
    pub(super) fn show_devtools(&mut self, room: RoomId) -> Task<Message> {
        let name = self.room_name(&room);
        self.open_dialog(Overlay::Devtools, |dialogs| {
            dialogs.devtools.open(room, name);
            Task::none()
        })
    }

    /// Asks the user for a picture, then reads it: `done` wraps the result (see
    /// [`read_picture`]). Used by the room settings and by `/roomavatar`.
    pub(super) fn pick_picture(
        &self,
        done: impl Fn(Option<(String, Vec<u8>)>) -> Message + Clone + Send + 'static,
    ) -> Task<Message> {
        let pick = (self.host.pick_files)(t!("w6-app-avatar-pick-title"));
        Task::future(pick).then(move |paths| read_picture(paths, done.clone()))
    }

    /// Handles what the right panel asks for. Its dialogs are 6.10a, 6.6 and F50.
    pub(super) fn right_panel_intent(
        &mut self,
        intent: screens::right_panel::Intent,
    ) -> Task<Message> {
        match intent {
            screens::right_panel::Intent::Invite(room) => self.open_invite(room),
            screens::right_panel::Intent::ShareRoom(room) => self.open_share_room(room),
            screens::right_panel::Intent::ExportChat(room) => self.open_export_chat(room),
            screens::right_panel::Intent::CopyRoomLink(room) => self.copy_room_link(room),
            screens::right_panel::Intent::ReportRoom(room) => {
                self.report_room(room);
                Task::none()
            }
            screens::right_panel::Intent::ReportUser(user) => {
                self.report_user(user);
                Task::none()
            }
            screens::right_panel::Intent::CopyUserId(user) => {
                self.copy_text(user.as_str().to_owned(), t!("w11-copied"))
            }
            screens::right_panel::Intent::CopyUserLink(user) => {
                let link = format!("https://matrix.to/#/{}", user.as_str());
                self.copy_text(link, t!("w11-copied"))
            }
            screens::right_panel::Intent::Verify(user) => {
                self.open_user_verification(user);
                Task::none()
            }
            screens::right_panel::Intent::OpenSettings(room) => {
                let is_space = self.room_is_space(&room);
                self.open_room_settings(room, is_space);
                Task::none()
            }
            screens::right_panel::Intent::OpenThread(root) => self.open_thread(root),
            screens::right_panel::Intent::OpenRoom(room) => self.open_room(&room),
            screens::right_panel::Intent::OpenEvent { room, event } => self.open_event(room, event),
            screens::right_panel::Intent::SaveFile { source, name } => {
                self.save_media(source, name)
            }
            screens::right_panel::Intent::Close => {
                if self.shell.right_panel_open() {
                    self.shell
                        .update(screens::shell::Message::ToggleRightPanel)
                        .map(Message::from)
                } else {
                    Task::none()
                }
            }
        }
    }

    /// Opens the share-room dialog of `room`, which asks the core for its alias. Ignored while
    /// another dialog is open, so it is never replaced.
    pub(super) fn open_share_room(&mut self, room: RoomId) -> Task<Message> {
        let via = self.room_via(&room);
        self.open_dialog(Overlay::ShareRoom, |dialogs| {
            dialogs.share_room.open(room, via);
            Task::none()
        })
    }

    /// Opens the schedule dialog for the composer's message, sent in `room`. Ignored while another
    /// dialog is open.
    pub(super) fn open_schedule(
        &mut self,
        room: RoomId,
        message: core_api::timeline::TextMessage,
    ) -> Task<Message> {
        let twelve_hour = self.display_prefs.twelve_hour_timestamps;
        self.open_dialog(Overlay::Schedule, |dialogs| {
            dialogs.schedule.open(room, message, twelve_hour);
            Task::none()
        })
    }

    /// Opens the scheduled messages of `room`. Ignored while another dialog is open.
    pub(super) fn open_scheduled(&mut self, room: RoomId) -> Task<Message> {
        let twelve_hour = self.display_prefs.twelve_hour_timestamps;
        self.open_dialog(Overlay::ScheduledList, |dialogs| {
            dialogs.scheduled_list.open(room, twelve_hour);
            Task::none()
        })
    }

    /// Opens the export chat dialog of `room`, dated today. Ignored while another dialog is open.
    pub(super) fn open_export_chat(&mut self, room: RoomId) -> Task<Message> {
        let name = self.room_name(&room);
        let date = chrono::Local::now().format("%Y-%m-%d").to_string();
        self.open_dialog(Overlay::ExportChat, |dialogs| {
            dialogs.export_chat.open(room, name, date);
            Task::none()
        })
    }

    /// Asks where to save a chat export, under the suggested `name`. The choice comes back as
    /// [`Message::ExportChatPath`].
    pub(super) fn export_chat_save(&self, name: String) -> Task<Message> {
        let save = (self.host.save_file)(t!("w11-export-title"), name);
        Task::perform(save, Message::ExportChatPath)
    }

    /// Copies the link of `room` to the clipboard (the room list's "Copy room link" and the right
    /// panel's "Copy link"). The link names the room by its alias when the core has one, which
    /// is asked for first (see [`Self::link_answer`]); without a core, the room ID link is copied.
    pub(super) fn copy_room_link(&mut self, room: RoomId) -> Task<Message> {
        let via = self.room_via(&room);
        let request = RequestId::next();
        let asked = self.send(Command::Rooms(RoomsCmd::GetAliases {
            request,
            room: room.clone(),
        }));
        if asked {
            self.pending_link = Some((request, room, via));
            Task::none()
        } else {
            self.copy_text(
                permalink::room_link(&room, None, &via),
                t!("w11-link-copied"),
            )
        }
    }

    /// Answers the alias lookup asked for by [`Self::copy_room_link`]: the link names the room by
    /// its alias, or by its ID when the lookup fails. Other answers are left to the screens.
    pub(super) fn link_answer(&mut self, event: &Event) -> Task<Message> {
        let Some((pending, room, via)) = self.pending_link.clone() else {
            return Task::none();
        };
        match event {
            Event::Rooms(RoomsEvt::Aliases { request, aliases }) if *request == pending => {
                self.pending_link = None;
                let link = permalink::room_link(&room, aliases.canonical.as_deref(), &via);
                self.copy_text(link, t!("w11-link-copied"))
            }
            Event::Error {
                request: Some(request),
                ..
            } if *request == pending => {
                self.pending_link = None;
                self.copy_text(
                    permalink::room_link(&room, None, &via),
                    t!("w11-link-copied"),
                )
            }
            _ => Task::none(),
        }
    }

    /// Writes `text` to the clipboard and says so with the `confirmation` toast. The room link
    /// copies and the user ID copy both go through here.
    pub(super) fn copy_text(&mut self, text: String, confirmation: String) -> Task<Message> {
        self.success_toast(confirmation);
        iced::clipboard::write(text)
    }

    /// The servers a link to `room` names: the members of the open room when the right panel shows
    /// it, and the own user's server (see [`permalink::via_servers`]).
    pub(super) fn room_via(&self, room: &RoomId) -> Vec<String> {
        let members = if self.right_panel.room() == Some(room) {
            self.right_panel.members()
        } else {
            &[]
        };
        permalink::via_servers(room, members, self.own_user())
    }

    /// Opens the invite dialog (the start-chat dialog in invite mode) for `room`, with the
    /// members of the room the right panel shows, when it shows this room. Ignored while another
    /// dialog is open, so it is never replaced.
    pub(super) fn open_invite(&mut self, room: RoomId) -> Task<Message> {
        let name = self.room_name(&room);
        let members = if self.right_panel.room() == Some(&room) {
            self.right_panel.members().to_vec()
        } else {
            Vec::new()
        };
        let prompt = self.display_prefs.prompt_before_invite_unknown;
        self.open_dialog(Overlay::StartDm, |dialogs| {
            dialogs.start_dm.set_prompt_unknown(prompt);
            dialogs.start_dm.open_invite(room, name, &members);
            screens::dialogs::start_dm::State::focus_task().map(screens::dialogs::Message::StartDm)
        })
    }

    /// Starts the verification of `user` (the right panel's Verify) and shows its dialog.
    /// Ignored while another dialog is open, so it is never replaced.
    pub(super) fn open_user_verification(&mut self, user: UserId) {
        if self.overlay.is_some() {
            return;
        }
        self.open_verification(screens::verification::Entry::VerifyUser(user));
    }

    /// Opens the settings dialog of a room or space (`is_space`: its tabs). Ignored while another
    /// dialog is open, so it is never replaced.
    pub(super) fn open_room_settings(&mut self, room: RoomId, is_space: bool) {
        if self.overlay.is_some() {
            return;
        }
        self.room_settings
            .open(room, self.own_user().cloned(), is_space);
        self.overlay = Some(Overlay::RoomSettings);
    }

    /// Whether `room` is a space, as the room list or the right panel knows it. A room they do
    /// not know is a room.
    pub(super) fn room_is_space(&self, room: &RoomId) -> bool {
        self.room_list
            .rooms()
            .iter()
            .find(|summary| &summary.id == room)
            .map(|summary| summary.is_space)
            .or_else(|| {
                self.right_panel
                    .summary()
                    .filter(|summary| &summary.id == room)
                    .map(|summary| summary.is_space)
            })
            .unwrap_or(false)
    }

    /// The name of a room or space for a dialog title: from the room list, else the space bar,
    /// else the room id.
    pub(super) fn room_name(&self, room: &RoomId) -> String {
        self.room_list
            .rooms()
            .iter()
            .find(|summary| &summary.id == room)
            .map(|summary| summary.name.clone())
            .or_else(|| {
                self.spaces
                    .spaces()
                    .iter()
                    .find(|space| &space.id == room)
                    .map(|space| space.name.clone())
            })
            .unwrap_or_else(|| room.as_str().to_owned())
    }

    /// Leaves the space home, if one is shown in the room pane.
    pub(super) fn close_explore(&mut self) {
        if self.spaces.main_page_open() {
            let _ = self.spaces.update(screens::spaces::Message::CloseExplore);
        }
    }

    /// Handles what the space bar and the space home ask for. The hierarchy subscription
    /// follows [`screens::spaces::State::explored`], so explore intents need nothing here.
    pub(super) fn spaces_intent(&mut self, intent: screens::spaces::Intent) -> Task<Message> {
        match intent {
            screens::spaces::Intent::Explore(_) | screens::spaces::Intent::CloseExplore => {
                Task::none()
            }
            screens::spaces::Intent::Error(text) => {
                self.error_toast(text);
                Task::none()
            }
            screens::spaces::Intent::OpenRoom(room) => {
                self.close_explore();
                self.open_room(&room)
            }
            screens::spaces::Intent::OpenSettings(space) => {
                self.open_room_settings(space, true);
                Task::none()
            }
            screens::spaces::Intent::Invite(space) => self.open_invite(space),
            screens::spaces::Intent::NewRoom(space) => self.open_create_room_in(Some(space)),
            screens::spaces::Intent::OpenThread(room) => {
                // The threads panel opens in `flush`, once the room is the open one.
                self.pending_threads = Some(room.clone());
                self.open_room(&room)
            }
        }
    }

    /// Handles what the room settings dialog asks for: the avatar picker, the clipboard.
    pub(super) fn room_settings_intent(
        &mut self,
        intent: screens::room_settings::Intent,
    ) -> Task<Message> {
        match intent {
            screens::room_settings::Intent::PickAvatar(room) => {
                self.pick_picture(move |picked| Message::RoomAvatarRead(room.clone(), picked))
            }
            screens::room_settings::Intent::Copy(text) => iced::clipboard::write(text),
            screens::room_settings::Intent::OpenRoom(room) => {
                self.room_settings.close();
                self.overlay = None;
                self.open_room(&room)
            }
        }
    }
}
