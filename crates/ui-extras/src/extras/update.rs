use super::*;

impl State {
    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::SelectPage(page) => {
                self.page = page;
                self.clear_confirming = false;
            }
            Message::Toggle(feature, enabled) => self.toggle(feature, enabled),
            Message::HideRoom(room) => self.hide_room(room),
            Message::UnhideRoom(room) => self.unhide_room(room),
            Message::PinRoom(room) => self.pin_room(room),
            Message::UnpinRoom(room) => self.unpin_room(room),
            Message::MuteRoom(room, duration) => self.mute_room(room, duration),
            Message::UnmuteRoom(room) => self.unmute_room(room),
            Message::OpenPinnedRoom(room) => self.intents.push(Intent::OpenRoom(room)),
            Message::ToggleSection(section, visible) => self.toggle_section(section, visible),
            Message::SaveMessage(room, event) => self.save_message(room, event),
            Message::RemoveSavedMessage(room, event) => self.remove_saved_message(room, event),
            Message::OpenSavedMessages => {
                self.overlay_page = OverlayPage::SavedMessages;
                self.intents.push(Intent::OpenOverlay);
            }
            Message::SavedSearch(query) => self.saved_query = query,
            Message::JumpToSaved(room, event) => {
                self.intents.push(Intent::JumpToEvent { room, event })
            }
            Message::OpenSubscription(id) => self.open_subscription(id),
            Message::OpenSubscriptionSettings => {
                self.page = SettingsPage::Subscriptions;
                self.clear_confirming = false;
                self.intents.push(Intent::OpenSubscriptionSettings);
            }
            Message::OpenAddSubscription(room) => self.open_add_subscription(room),
            Message::SubscriptionWordInput(word) => self.add_word = Some(word),
            Message::SubscriptionDaysInput(days) => self.add_days = days,
            Message::SubmitSubscription => self.submit_subscription(),
            Message::RemoveSubscription(id) => self.remove_subscription(id),
            Message::JumpToMatch(room, event) => {
                self.intents.push(Intent::JumpToEvent { room, event })
            }
            Message::OpenGifPicker(room, thread) => self.open_gif_picker(room, thread),
            Message::CloseGifPicker => self.close_gif_picker(),
            Message::SelectGifProvider(provider) => self.select_gif_provider(provider),
            Message::GifSearch(query) => return self.gif_search(query),
            Message::GifSearchSubmit => self.gif_search_submit(),
            Message::GifSearchDue(generation) => self.gif_search_due(generation),
            Message::GifHover(serial) => self.gif_hover(serial),
            Message::ToggleGifFavourite(serial) => self.toggle_gif_favourite(serial),
            Message::PickGif(serial) => self.pick_gif(serial),
            Message::GifImage(serial, message) => self.gif_image(serial, message),
            Message::GifFrame(now) => self.gif_frame(now),
            Message::OpenGifKeys(provider) => self.open_gif_keys(provider),
            Message::GifKeyInput(key) => self.gif_key_input(key),
            Message::SaveGifKey => self.save_gif_key(),
            Message::RemoveGifKey => self.remove_gif_key(),
            Message::CloseGifKeys => self.close_gif_keys(),
            Message::SetStatusMode(mode) => self.set_status_mode(mode),
            Message::SetBlurMediaScope(scope) => self.set_blur_scope(scope),
            Message::SetPreloadAggressiveness(level) => self.set_preload_aggressiveness(level),
            Message::DismissDeleted(event) => self.dismiss_deleted(event),
            Message::AskClearLog => self.clear_confirming = true,
            Message::ConfirmClearLog => self.confirm_clear_log(),
            Message::CancelClearLog => self.clear_confirming = false,
            Message::LoggerEntriesInput(input) => self.entries_input = input,
            Message::LoggerBodyInput(input) => self.body_input = input,
            Message::ApplyLoggerLimits => self.apply_logger_limits(),
            Message::Autocorrect(message) => {
                return self.autocorrect.update(message).map(Message::Autocorrect);
            }
            // Until the features are known, whether the themes are on is not either.
            Message::Themes(themes::Message::Customise) if self.features.is_none() => {
                self.intents
                    .push(Intent::Toast(t!("appearance-colours-loading")));
            }
            Message::Themes(message) => {
                self.themes.update(message);
                if self.themes.take_feature_wish() {
                    self.toggle(FeatureId::Themes, true);
                }
            }
            Message::Mod(message) => return self.mods.update(message).map(Message::Mod),
            Message::SplitLongMessages(message) => self.split_long_messages.update(message),
            Message::CustomCommands(message) => self.custom_commands.update(message),
            Message::SetPlaybackSpeedDefault(speed) => self.set_playback_speed_default(speed),
            Message::SetPlaybackSpeedRemember(on) => self.set_playback_speed_remember(on),
            Message::NotificationSounds(message) => self.notification_sounds_message(message),
            Message::SetUserNotesLocalOnly(local) => self.set_user_notes_local_only(local),
            Message::CodePreviews(message) => {
                return self
                    .code_previews
                    .update(message)
                    .map(Message::CodePreviews);
            }
        }
        Task::none()
    }

    /// Queues the save of a message. The core gives the snapshot; the list is refreshed by its
    /// answer.
    pub(super) fn save_message(&mut self, room: RoomId, event: EventId) {
        self.saved_error = false;
        self.queue_saved(|request| ExtrasCmd::SaveMessage {
            request,
            room,
            event,
        });
    }

    /// Removes the message from the saved list at once and queues the removal.
    pub(super) fn remove_saved_message(&mut self, room: RoomId, event: EventId) {
        self.saved_messages
            .retain(|saved| saved.room != room || saved.event != event);
        self.saved_error = false;
        self.queue_saved(|request| ExtrasCmd::RemoveSavedMessage {
            request,
            room,
            event,
        });
    }

    /// Whether the message `event` of `room` is in the saved messages list.
    pub fn is_message_saved(&self, room: &RoomId, event: &EventId) -> bool {
        self.saved_messages
            .iter()
            .any(|saved| &saved.room == room && &saved.event == event)
    }

    /// The saved messages the search shows, newest saved first: all of them while the query is
    /// empty, else those whose sender, sender name, room name or body contains it, ignoring case.
    pub fn filtered_saved(&self) -> Vec<&SavedMessage> {
        let query = self.saved_query.trim().to_lowercase();
        self.saved_messages
            .iter()
            .filter(|saved| {
                query.is_empty()
                    || [
                        saved.sender_name.as_str(),
                        saved.sender.as_str(),
                        saved.room_name.as_str(),
                        saved.body.as_str(),
                    ]
                    .iter()
                    .any(|field| field.to_lowercase().contains(&query))
            })
            .collect()
    }

    /// The title of the extras dialog, of the page shown.
    pub fn overlay_title(&self) -> String {
        match &self.overlay_page {
            OverlayPage::SavedMessages => t!("w10-saved-messages"),
            OverlayPage::Subscription(id) => match self.find_subscription(*id) {
                Some(subscription) => t!(
                    "w10-subs-title",
                    word = subscription.word.0.as_str(),
                    room = subscription.room_name.as_str()
                ),
                None => t!("w10-subs-dialog"),
            },
            OverlayPage::AddSubscription(_) => t!("w10-subs-add-title"),
            OverlayPage::Mod(page) => self.mods.dialog_title(*page),
        }
    }

    /// The body of the extras dialog: the page shown.
    pub fn overlay_view(&self) -> Element<'_, Message> {
        match &self.overlay_page {
            OverlayPage::SavedMessages => saved_messages::view(self),
            OverlayPage::Subscription(id) => subscription_page::matches_view(self, *id),
            OverlayPage::AddSubscription(_) => subscription_page::add_view(self),
            OverlayPage::Mod(page) => self
                .mods
                .dialog_view(*page, &crate::theme::active())
                .map(Message::Mod),
        }
    }

    /// The subscription `id`, as the core last answered it.
    pub fn find_subscription(&self, id: u64) -> Option<&Subscription> {
        self.subscriptions
            .iter()
            .find(|subscription| subscription.id == id)
    }

    /// The message subscriptions, in creation order.
    pub fn subscriptions(&self) -> &[Subscription] {
        &self.subscriptions
    }

    /// The subscription the dialog shows, when its page is a subscription's.
    pub(super) fn open_subscription_id(&self) -> Option<u64> {
        match self.overlay_page {
            OverlayPage::Subscription(id) => Some(id),
            _ => None,
        }
    }

    /// The total and the new count of the subscription the dialog shows, when the list holds it.
    pub(super) fn open_counts(&self) -> Option<(u32, u32)> {
        self.open_subscription_id()
            .and_then(|id| self.find_subscription(id))
            .map(|subscription| (subscription.total, subscription.new))
    }

    /// Queues a subscriptions command with a new request, which becomes the latest one, and
    /// returns that request.
    pub(super) fn queue_subscriptions(
        &mut self,
        command: impl FnOnce(RequestId) -> ExtrasCmd,
    ) -> RequestId {
        let request = RequestId::next();
        let command = command(request);
        self.subscription_latest_op = match command {
            ExtrasCmd::AddSubscription { .. } => SubscriptionOp::Add,
            ExtrasCmd::RemoveSubscription { .. } => SubscriptionOp::Remove,
            ExtrasCmd::MarkSubscriptionSeen { .. } => SubscriptionOp::MarkSeen,
            _ => SubscriptionOp::Read,
        };
        self.subscription_pending.push(request);
        self.subscription_latest = Some(request);
        self.outbox.push(Command::Extras(command));
        request
    }

    /// Queues the read of the matches of the subscription `id`. Its answer replaces the matches
    /// only while it is the latest read.
    pub(super) fn queue_matches(&mut self, id: u64) {
        let request = RequestId::next();
        self.matches_latest = Some(request);
        self.matches_error = false;
        self.outbox
            .push(Command::Extras(ExtrasCmd::GetSubscriptionMatches {
                request,
                id,
            }));
    }

    /// Replaces the subscriptions by `subscriptions`, as the core answered them. When the
    /// subscription the dialog shows got a new total or a new count, its matches are read again;
    /// new messages are marked seen at once, as the dialog shows them.
    pub(super) fn set_subscriptions(&mut self, subscriptions: &[Subscription]) {
        let before = self.open_counts();
        self.subscriptions = subscriptions.to_vec();
        let after = self.open_counts();
        let (Some(id), Some((_, new))) = (self.open_subscription_id(), after) else {
            return;
        };
        if after != before {
            self.queue_matches(id);
            if new > 0 {
                self.queue_subscriptions(|request| ExtrasCmd::MarkSubscriptionSeen { request, id });
            }
        }
    }

    /// Forgets the subscriptions: the next account starts without them, and no answer in flight
    /// applies.
    pub(super) fn reset_subscriptions(&mut self) {
        self.subscriptions.clear();
        self.subscription_pending.clear();
        self.subscription_latest = None;
        self.subscription_latest_op = SubscriptionOp::Read;
        self.subscription_refetch = None;
        self.subscription_error = false;
        self.remove_error = false;
        self.reset_subscription_add();
        self.subscription_matches.clear();
        self.matches_latest = None;
        self.matches_error = false;
    }

    /// Clears the add page: no word, the default look-back, no note, no add awaited.
    pub(super) fn reset_subscription_add(&mut self) {
        self.subscription_add = None;
        self.add_word = None;
        self.add_days = SUBSCRIPTION_DEFAULT_DAYS.to_string();
        self.add_note = None;
    }

    /// Shows the subscription `id` in the dialog, reads its matches and marks it seen.
    pub(super) fn show_subscription(&mut self, id: u64) {
        self.overlay_page = OverlayPage::Subscription(id);
        self.subscription_matches.clear();
        self.queue_matches(id);
        self.queue_subscriptions(|request| ExtrasCmd::MarkSubscriptionSeen { request, id });
    }

    /// The space bar button of a subscription: opens the dialog on its matches.
    pub(super) fn open_subscription(&mut self, id: u64) {
        self.show_subscription(id);
        self.intents.push(Intent::OpenOverlay);
    }

    /// The room menu entry: opens the dialog on the add page of `room`.
    pub(super) fn open_add_subscription(&mut self, room: RoomId) {
        self.reset_subscription_add();
        self.overlay_page = OverlayPage::AddSubscription(room);
        self.intents.push(Intent::OpenOverlay);
    }

    /// Checks the add page's fields and queues the add. A field that does not read sends
    /// nothing and shows which one it is.
    pub(super) fn submit_subscription(&mut self) {
        let OverlayPage::AddSubscription(room) = &self.overlay_page else {
            return;
        };
        let room = room.clone();
        let Some(word) = self.add_word.as_ref().and_then(|word| read_word(&word.0)) else {
            self.add_note = Some(AddNote::InvalidWord);
            return;
        };
        let Some(days) = read_days(&self.add_days) else {
            self.add_note = Some(AddNote::InvalidDays);
            return;
        };
        self.add_note = None;
        self.subscription_error = false;
        let word = SubscriptionWord(word);
        let request = self.queue_subscriptions(|request| ExtrasCmd::AddSubscription {
            request,
            room: room.clone(),
            word: word.clone(),
            days,
        });
        self.subscription_add = Some(SubscriptionAdd {
            request,
            room,
            word,
        });
    }

    /// Switches the dialog to the subscription the add made: the one of its room with its word,
    /// ignoring case. Its answer holds no such subscription: the page says the add failed. The
    /// dialog is switched only while it still shows the add page of that room: a dialog closed
    /// or moved on since the add keeps its page.
    pub(super) fn finish_add(&mut self, add: &SubscriptionAdd, subscriptions: &[Subscription]) {
        let word = add.word.0.to_lowercase();
        let added = subscriptions
            .iter()
            .find(|subscription| {
                subscription.room == add.room && subscription.word.0.to_lowercase() == word
            })
            .map(|subscription| subscription.id);
        match added {
            Some(id) => {
                if self.overlay_page == OverlayPage::AddSubscription(add.room.clone()) {
                    self.show_subscription(id);
                }
            }
            None => self.add_note = Some(AddNote::Failed),
        }
    }

    /// Removes the subscription from the list at once and queues the removal.
    pub(super) fn remove_subscription(&mut self, id: u64) {
        self.subscriptions
            .retain(|subscription| subscription.id != id);
        self.subscription_error = false;
        self.remove_error = false;
        self.queue_subscriptions(|request| ExtrasCmd::RemoveSubscription { request, id });
    }

    /// Forgets the message log: the next account starts from the defaults, and no answer in
    /// flight applies.
    pub(super) fn reset_logger(&mut self) {
        self.deleted.clear();
        self.deleted_pending.clear();
        self.deleted_latest = None;
        self.deleted_refetch = None;
        self.deleted_error = false;
        self.clear_request = None;
        self.clear_failed = false;
        self.clear_confirming = false;
        self.limits_pending.clear();
        self.limits_latest = None;
        self.limits_refetch = None;
        self.limits_error = false;
        self.limit_note = None;
        self.set_limits(LogLimits::default());
    }

    /// Replaces the deleted messages by `messages`, as the core answered them.
    pub(super) fn set_deleted(&mut self, messages: &[DeletedMessage]) {
        self.deleted = messages
            .iter()
            .map(|message| (message.event.clone(), message.clone()))
            .collect();
    }

    /// The deleted message `event` of `room`, when the logger kept it and it is not dismissed.
    pub fn deleted_message(&self, room: &RoomId, event: &EventId) -> Option<&DeletedMessage> {
        self.deleted
            .get(event)
            .filter(|message| &message.room == room)
    }

    /// Removes the deleted message from the map at once and queues its dismiss.
    pub(super) fn dismiss_deleted(&mut self, event: EventId) {
        self.deleted.remove(&event);
        self.deleted_error = false;
        self.queue_deleted(|request| ExtrasCmd::DismissDeleted { request, event });
    }

    /// Empties the map at once and queues the clear, but only once Clear log was chosen.
    pub(super) fn confirm_clear_log(&mut self) {
        if !self.clear_confirming {
            return;
        }
        self.clear_confirming = false;
        self.deleted.clear();
        self.deleted_error = false;
        self.clear_failed = false;
        let request = self.queue_deleted(|request| ExtrasCmd::ClearMessageLog { request });
        self.clear_request = Some(request);
    }

    /// Stores the limits as the core knows them. The fields are left as they are.
    pub(super) fn store_limits(&mut self, limits: LogLimits) {
        self.logger_limits = limits;
    }

    /// Stores the limits and shows them in the fields.
    pub(super) fn set_limits(&mut self, limits: LogLimits) {
        self.store_limits(limits);
        self.entries_input = limits.max_entries.to_string();
        self.body_input = limits.max_body.to_string();
    }

    /// Checks both fields and queues the new limits. A field that is not a number sends
    /// nothing; a number out of range is sent clamped to the allowed range.
    pub(super) fn apply_logger_limits(&mut self) {
        let (Some((max_entries, entries_clamped)), Some((max_body, body_clamped))) = (
            read_limit(&self.entries_input),
            read_limit(&self.body_input),
        ) else {
            self.limit_note = Some(LimitNote::Invalid);
            return;
        };
        self.limit_note = (entries_clamped || body_clamped).then_some(LimitNote::Clamped);
        self.limits_error = false;
        self.set_limits(LogLimits {
            max_entries,
            max_body,
        });
        self.queue_limits(|request| ExtrasCmd::SetLoggerLimits {
            request,
            max_entries,
            max_body,
        });
    }

    /// Queues a deleted messages command with a new request, which becomes the latest one, and
    /// returns that request.
    pub(super) fn queue_deleted(
        &mut self,
        command: impl FnOnce(RequestId) -> ExtrasCmd,
    ) -> RequestId {
        let request = RequestId::next();
        self.deleted_pending.push(request);
        self.deleted_latest = Some(request);
        self.outbox.push(Command::Extras(command(request)));
        request
    }

    /// Queues a logger limits command with a new request, which becomes the latest one, and
    /// returns that request.
    pub(super) fn queue_limits(
        &mut self,
        command: impl FnOnce(RequestId) -> ExtrasCmd,
    ) -> RequestId {
        let request = RequestId::next();
        self.limits_pending.push(request);
        self.limits_latest = Some(request);
        self.outbox.push(Command::Extras(command(request)));
        request
    }

    /// Queues the pin of `room`. The core gives the summary; the list is refreshed by its answer.
    pub(super) fn pin_room(&mut self, room: RoomId) {
        self.queue_pinned(|request| ExtrasCmd::PinRoom { request, room });
    }

    /// Removes `room` from the pinned list at once and queues the unpin.
    pub(super) fn unpin_room(&mut self, room: RoomId) {
        self.pinned_rooms.retain(|pinned| pinned.room != room);
        self.queue_pinned(|request| ExtrasCmd::UnpinRoom { request, room });
    }

    /// Queues the timed mute of `room`. The core answers with the timed mutes, which replace the
    /// list. Nothing is queued while the feature is off.
    pub(super) fn mute_room(&mut self, room: RoomId, duration: MuteDuration) {
        if !self.is_enabled(FeatureId::TimedMute) {
            return;
        }
        self.queue_timed_mute(|request| ExtrasCmd::MuteRoom {
            request,
            room,
            duration,
        });
    }

    /// Queues the end of the timed mute of `room`, which restores its mode. Nothing is queued
    /// while the feature is off.
    pub(super) fn unmute_room(&mut self, room: RoomId) {
        if !self.is_enabled(FeatureId::TimedMute) {
            return;
        }
        self.queue_timed_mute(|request| ExtrasCmd::UnmuteRoom { request, room });
    }

    /// Queues a mute or unmute of a timed mute with a new request, which becomes the latest one.
    pub(super) fn queue_timed_mute(&mut self, command: impl FnOnce(RequestId) -> ExtrasCmd) {
        let request = RequestId::next();
        self.timed_mutes_pending.push(request);
        self.timed_mutes_latest = Some(request);
        self.outbox.push(Command::Extras(command(request)));
    }

    /// Queues the hide of `room`. The core resolves the name; the list is refreshed by its answer.
    pub(super) fn hide_room(&mut self, room: RoomId) {
        self.hidden_error = false;
        self.queue_hidden(|request| ExtrasCmd::HideRoom {
            request,
            room,
            name: String::new(),
        });
    }

    /// Removes `room` from the list at once and queues the unhide.
    pub(super) fn unhide_room(&mut self, room: RoomId) {
        self.hidden_rooms.retain(|hidden| hidden.room != room);
        self.hidden_error = false;
        self.queue_hidden(|request| ExtrasCmd::UnhideRoom { request, room });
    }

    /// Whether the hidden rooms list was received, so an empty list means none.
    pub fn hidden_loaded(&self) -> bool {
        self.hidden_loaded
    }

    /// Goes back to the Features page when the page shown is no longer offered.
    pub(super) fn leave_unavailable_page(&mut self) {
        if !self.settings_pages().contains(&self.page) {
            self.page = SettingsPage::Features;
            self.clear_confirming = false;
        }
    }

    /// Queues a hidden rooms command with a new request, and awaits its answer.
    pub(super) fn queue_hidden(&mut self, command: impl FnOnce(RequestId) -> ExtrasCmd) {
        let request = RequestId::next();
        self.hidden_pending.push(request);
        self.outbox.push(Command::Extras(command(request)));
    }

    /// Queues a pinned rooms command with a new request, which becomes the latest one, and
    /// returns that request.
    pub(super) fn queue_pinned(
        &mut self,
        command: impl FnOnce(RequestId) -> ExtrasCmd,
    ) -> RequestId {
        let request = RequestId::next();
        self.pinned_pending.push(request);
        self.pinned_latest = Some(request);
        self.outbox.push(Command::Extras(command(request)));
        request
    }

    /// Queues a saved messages command with a new request, which becomes the latest one, and
    /// returns that request.
    pub(super) fn queue_saved(
        &mut self,
        command: impl FnOnce(RequestId) -> ExtrasCmd,
    ) -> RequestId {
        let request = RequestId::next();
        self.saved_pending.push(request);
        self.saved_latest = Some(request);
        self.outbox.push(Command::Extras(command(request)));
        request
    }

    /// Applies a switch optimistically and queues the change for the core.
    pub(super) fn toggle(&mut self, feature: FeatureId, enabled: bool) {
        // The switches are disabled until the set is loaded.
        let status_was_on = self.is_enabled(FeatureId::StatusControl);
        let ghost_was_on = self.ghost_mode_on();
        let mods_before = self.mod_features();
        let Some(set) = self.features.as_mut() else {
            return;
        };
        if enabled {
            set.insert(feature);
        } else {
            set.remove(&feature);
        }
        // The switch shows at once, so the mods learn of it now: the core's answer finds the set
        // already changed and would not tell them.
        self.sync_mod_features(mods_before);
        self.sync_playback_speed_feature();
        if feature == FeatureId::GhostMode {
            self.ghost_on = enabled;
        }
        self.error = false;
        self.reverting = false;
        let request = RequestId::next();
        self.pending = Some(request);
        self.outbox.push(Command::Extras(ExtrasCmd::SetFeature {
            request,
            feature,
            enabled,
        }));
        self.leave_unavailable_page();
        self.presence_feature_changed(status_was_on, ghost_was_on);
    }

    /// Applies a section switch optimistically and queues the change for the core. Ignored
    /// while the sections are not loaded.
    pub(super) fn toggle_section(&mut self, section: RoomListSection, visible: bool) {
        let Some(hidden) = self.hidden_sections.as_mut() else {
            return;
        };
        if visible {
            hidden.remove(&section);
        } else {
            hidden.insert(section);
        }
        self.sections_error = false;
        self.sections_reverting = false;
        let request = RequestId::next();
        self.sections_pending = Some(request);
        self.sections_latest = Some(request);
        self.outbox
            .push(Command::Extras(ExtrasCmd::SetRoomListSection {
                request,
                section,
                visible,
            }));
    }

    /// Renders the screen.
    pub fn view(&self) -> Element<'_, Message> {
        settings::view(self)
    }
}
