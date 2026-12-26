use super::*;

impl State {
    /// Reads every core event; the mods keep what they need (features, room names, …).
    pub fn on_event(&mut self, event: &Event) {
        self.mods.on_event(event);
        match event {
            Event::Extras(ExtrasEvt::HiddenRooms { request, rooms }) => {
                if let Some(request) = request {
                    self.hidden_pending.retain(|pending| pending != request);
                }
                // The error stays until the next hide or unhide: the refetch it queued and the
                // core's own pushes are answered at once.
                self.hidden_rooms = rooms.clone();
                self.hidden_loaded = true;
            }
            Event::Extras(ExtrasEvt::PinnedRooms { request, rooms }) => match request {
                Some(request) => {
                    self.pinned_pending.retain(|pending| pending != request);
                    // An older answer would undo a later pin or unpin still in flight.
                    if self.pinned_latest == Some(*request) {
                        self.pinned_rooms = rooms.clone();
                    }
                }
                // A push could undo an optimistic unpin: the answers in flight bring fresh data.
                // An empty push (logout) always applies: the answers in flight will fail.
                None if self.pinned_pending.is_empty() || rooms.is_empty() => {
                    self.pinned_rooms = rooms.clone()
                }
                None => {}
            },
            // An answer to an older mute or unmute would undo a later one: only the latest
            // request's answer replaces the list. A push (no request) applies when nothing is
            // pending, or when it is the logout's empty list.
            Event::Extras(ExtrasEvt::TimedMutes { request, mutes }) => match request {
                Some(request) => {
                    self.timed_mutes_pending
                        .retain(|pending| pending != request);
                    if self.timed_mutes_latest == Some(*request) {
                        self.timed_mutes = mutes.clone();
                    }
                }
                None if self.timed_mutes_pending.is_empty() || mutes.is_empty() => {
                    self.timed_mutes = mutes.clone()
                }
                None => {}
            },
            Event::Extras(ExtrasEvt::SavedMessages { request, messages }) => match request {
                Some(request) => {
                    self.saved_pending.retain(|pending| pending != request);
                    // An older answer would undo a later save or remove still in flight.
                    if self.saved_latest == Some(*request) {
                        self.saved_messages = messages.clone();
                    }
                }
                // A push could undo an optimistic remove: the answers in flight bring fresh data.
                // An empty push (logout) always applies: the answers in flight will fail.
                None if self.saved_pending.is_empty() || messages.is_empty() => {
                    self.saved_messages = messages.clone()
                }
                None => {}
            },
            // Only the latest request's answer replaces the list. A push waits for the answers in
            // flight, except an empty one (logout), which applies.
            Event::Extras(ExtrasEvt::Subscriptions {
                request,
                subscriptions,
            }) => match request {
                Some(request) => {
                    self.subscription_pending
                        .retain(|pending| pending != request);
                    if self.subscription_latest == Some(*request) {
                        self.subscription_error = false;
                        self.set_subscriptions(subscriptions);
                    }
                    // The answer to the add in flight opens its subscription, even when a later
                    // request is in flight. An add the dialog left is not the add in flight.
                    if let Some(add) = self.subscription_add.take_if(|add| add.request == *request)
                    {
                        self.finish_add(&add, subscriptions);
                    }
                }
                None if self.subscription_pending.is_empty() || subscriptions.is_empty() => {
                    self.set_subscriptions(subscriptions)
                }
                None => {}
            },
            // Only the answer to the latest read of the open subscription's matches applies.
            Event::Extras(ExtrasEvt::SubscriptionMatches {
                request,
                id,
                matches,
            }) if self.matches_latest == Some(*request)
                && self.open_subscription_id() == Some(*id) =>
            {
                self.subscription_matches = matches.clone();
                self.matches_error = false;
                self.matches_latest = None;
            }
            // Same guards as the saved messages: only the latest request's answer replaces the
            // map, and a push waits for the answers in flight. An empty push (logout) applies.
            Event::Extras(ExtrasEvt::DeletedMessages { request, messages }) => match request {
                Some(request) => {
                    self.deleted_pending.retain(|pending| pending != request);
                    if self.deleted_latest == Some(*request) {
                        self.set_deleted(messages);
                    }
                }
                None if self.deleted_pending.is_empty() || messages.is_empty() => {
                    self.set_deleted(messages)
                }
                None => {}
            },
            // A message the logger kept was redacted: it joins the map at once.
            Event::Extras(ExtrasEvt::Deleted { message, .. }) => {
                self.deleted.insert(message.event.clone(), message.clone());
            }
            Event::Extras(ExtrasEvt::LoggerLimits {
                request,
                max_entries,
                max_body,
            }) => {
                let limits = LogLimits {
                    max_entries: *max_entries,
                    max_body: *max_body,
                };
                // Only the stored limits change: the fields keep what the user typed.
                match request {
                    Some(request) => {
                        self.limits_pending.retain(|pending| pending != request);
                        if self.limits_latest == Some(*request) {
                            self.store_limits(limits);
                        }
                    }
                    None if self.limits_pending.is_empty() => self.store_limits(limits),
                    None => {}
                }
            }
            // An answer to an older toggle would undo a later one still in flight. The error
            // stays until the next toggle: the refetch it queued is answered at once. A push
            // (no request) always applies, even while a toggle is in flight: the core's state
            // wins over the optimistic one.
            Event::Extras(ExtrasEvt::Features { request, enabled })
                if request.is_none() || self.pending.is_none() || *request == self.pending =>
            {
                if request.is_some() && *request == self.pending {
                    self.pending = None;
                    self.reverting = false;
                }
                if request.is_some() && *request == self.features_read {
                    self.features_read = None;
                }
                let status_on = self.is_enabled(FeatureId::StatusControl);
                let ghost_on = self.ghost_mode_on();
                let mods_before = self.mod_features();
                self.features = Some(enabled.iter().copied().collect());
                self.ghost_on = enabled.contains(&FeatureId::GhostMode);
                self.ghost_known = true;
                self.streamer_known = true;
                self.leave_unavailable_page();
                self.presence_feature_changed(status_on, ghost_on);
                self.sync_mod_features(mods_before);
                self.sync_playback_speed_feature();
            }
            // Only the latest request's answer applies (the read of the session, then each
            // change), as for the sections and the status mode. A push only applies while no
            // change is in flight. The error stays until the next choice.
            Event::Extras(ExtrasEvt::Choices { request, choices })
                if match request {
                    Some(_) => *request == self.choices_latest,
                    None => self.choices_pending.is_none(),
                } =>
            {
                if request.is_some() && *request == self.choices_pending {
                    self.choices_pending = None;
                    self.choices_reverting = false;
                }
                self.choices = choices.clone();
                self.sync_playback_speed_choices();
            }
            Event::Extras(ExtrasEvt::StatusMode { request, mode })
                if match request {
                    Some(_) => *request == self.status_latest,
                    None => self.status_pending.is_none(),
                } =>
            {
                if request.is_some() && *request == self.status_pending {
                    self.status_pending = None;
                    self.status_reverting = false;
                }
                let before = self.applied_presence();
                self.status_mode = *mode;
                if self.applied_presence() != before {
                    self.intents
                        .push(Intent::ApplyPresence(self.applied_presence()));
                }
            }
            // Logout: the next account starts from the automatic mode. Nothing is pushed, and
            // the answers still in flight are ignored (their requests are no longer the latest).
            Event::Session(SessionEvt::LoggedOut { .. }) => {
                self.reset_ghost();
                self.status_mode = StatusMode::Automatic;
                self.status_pending = None;
                self.status_latest = None;
                self.status_reverting = false;
                self.status_error = false;
                self.choices.clear();
                self.choices_pending = None;
                self.choices_latest = None;
                self.choices_reverting = false;
                self.choices_error = false;
                self.choices_error_too_large = false;
                self.gif.clear_download();
                self.reset_subscriptions();
                self.reset_logger();
                self.autocorrect.reset();
                self.themes.reset();
                self.mods.reset();
                self.code_previews.reset();
                self.split_long_messages.reset();
                self.custom_commands.reset();
                self.playback_speed_session = None;
                self.reset_notification_sounds();
                self.timed_mutes.clear();
                self.timed_mutes_pending.clear();
                self.timed_mutes_latest = None;
            }
            // An answer to an older change would undo a later one, even after the later one
            // was answered: only the latest change's answer (or, before any change, the first
            // read's) applies. A push only applies while no change is in flight. The error
            // stays until the next toggle.
            Event::Extras(ExtrasEvt::RoomListSections {
                request,
                hidden: sections,
            }) if match request {
                Some(_) => self.sections_latest.is_none() || *request == self.sections_latest,
                None => self.sections_pending.is_none(),
            } =>
            {
                if request.is_some() && *request == self.sections_pending {
                    self.sections_pending = None;
                    self.sections_reverting = false;
                }
                self.hidden_sections = Some(sections.iter().copied().collect());
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } if self.hidden_pending.contains(request) => {
                self.hidden_pending.retain(|pending| pending != request);
                self.hidden_error = true;
                // Shows the stored list again (an unhide removed its row at once), once only.
                if self.hidden_refetch != Some(*request) {
                    let refetch = RequestId::next();
                    self.hidden_refetch = Some(refetch);
                    self.hidden_pending.push(refetch);
                    self.outbox.push(Command::Extras(ExtrasCmd::GetHiddenRooms {
                        request: refetch,
                    }));
                }
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } if self.pinned_pending.contains(request) => {
                self.pinned_pending.retain(|pending| pending != request);
                // Only a failed latest change reverts the list; the refetch fails at most once.
                if self.pinned_latest == Some(*request) && self.pinned_refetch != Some(*request) {
                    let refetch =
                        self.queue_pinned(|request| ExtrasCmd::GetPinnedRooms { request });
                    self.pinned_refetch = Some(refetch);
                }
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } if self.timed_mutes_pending.contains(request) => {
                self.timed_mutes_pending
                    .retain(|pending| pending != request);
            }
            // The features read of the shell failed: the GhostMode state stays the last known one.
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } if self.features_read == Some(*request) => {
                self.features_read = None;
                self.features_failed = true;
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } if self.pending == Some(*request) => {
                self.error = true;
                if self.reverting {
                    // The refetch failed too: the switches can't be trusted, show them as
                    // loading until the core pushes the set again.
                    let mods_before = self.mod_features();
                    self.features = None;
                    self.sync_mod_features(mods_before);
                    self.pending = None;
                    self.reverting = false;
                    return;
                }
                // Reverts the optimistic change to the stored state.
                let refetch = RequestId::next();
                self.pending = Some(refetch);
                self.reverting = true;
                self.outbox
                    .push(Command::Extras(ExtrasCmd::GetFeatures { request: refetch }));
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } if self.status_pending == Some(*request) => {
                self.status_error = true;
                if self.status_reverting {
                    // The refetch failed too: the mode stays as it was last set.
                    self.status_pending = None;
                    self.status_reverting = false;
                } else {
                    // Reverts the optimistic choice to the stored mode.
                    let refetch = RequestId::next();
                    self.status_pending = Some(refetch);
                    self.status_latest = Some(refetch);
                    self.status_reverting = true;
                    self.outbox.push(Command::Extras(ExtrasCmd::GetStatusMode {
                        request: refetch,
                    }));
                }
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                kind,
                ..
            } if self.choices_pending == Some(*request) => {
                self.choices_error = true;
                self.choices_error_too_large = matches!(
                    kind,
                    core_api::ErrorKind::Other(message)
                        if message == core_api::extras::USER_NOTES_TOO_LARGE
                );
                if self.choices_reverting {
                    // The refetch failed too: the scope stays as it was last set.
                    self.choices_pending = None;
                    self.choices_reverting = false;
                } else {
                    // Reverts the optimistic choice to the stored scope.
                    let refetch = RequestId::next();
                    self.choices_pending = Some(refetch);
                    self.choices_latest = Some(refetch);
                    self.choices_reverting = true;
                    self.outbox
                        .push(Command::Extras(ExtrasCmd::GetChoices { request: refetch }));
                }
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } if self.sections_pending == Some(*request) => {
                self.sections_error = true;
                if self.sections_reverting {
                    // The refetch failed too: the chips can't be trusted, show them as loading
                    // until the core pushes the set again.
                    self.hidden_sections = None;
                    self.sections_pending = None;
                    self.sections_reverting = false;
                    return;
                }
                // Reverts the optimistic change to the stored state.
                let refetch = RequestId::next();
                self.sections_pending = Some(refetch);
                self.sections_latest = Some(refetch);
                self.sections_reverting = true;
                self.outbox
                    .push(Command::Extras(ExtrasCmd::GetRoomListSections {
                        request: refetch,
                    }));
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } if self.saved_pending.contains(request) => {
                self.saved_pending.retain(|pending| pending != request);
                // Only a failed latest change shows the error and reverts the list; the refetch
                // fails at most once.
                if self.saved_latest == Some(*request) {
                    self.saved_error = true;
                    if self.saved_refetch != Some(*request) {
                        let refetch =
                            self.queue_saved(|request| ExtrasCmd::GetSavedMessages { request });
                        self.saved_refetch = Some(refetch);
                    }
                }
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } if self.deleted_pending.contains(request) => {
                self.deleted_pending.retain(|pending| pending != request);
                // Only a failed latest request shows the error; its refetch fails at most once.
                if self.deleted_latest == Some(*request) {
                    if self.clear_request == Some(*request) {
                        self.clear_failed = true;
                    } else {
                        self.deleted_error = true;
                    }
                    if self.deleted_refetch != Some(*request) {
                        let refetch =
                            self.queue_deleted(|request| ExtrasCmd::GetDeletedMessages { request });
                        self.deleted_refetch = Some(refetch);
                    }
                }
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } if self.limits_pending.contains(request) => {
                self.limits_pending.retain(|pending| pending != request);
                // Only a failed latest request shows the error; its refetch fails at most once.
                if self.limits_latest == Some(*request) {
                    self.limits_error = true;
                    if self.limits_refetch != Some(*request) {
                        let refetch =
                            self.queue_limits(|request| ExtrasCmd::GetLoggerLimits { request });
                        self.limits_refetch = Some(refetch);
                    }
                }
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } if self.subscription_pending.contains(request) => {
                self.subscription_pending
                    .retain(|pending| pending != request);
                let adding = self
                    .subscription_add
                    .as_ref()
                    .is_some_and(|add| add.request == *request);
                if adding {
                    self.subscription_add = None;
                    self.add_note = Some(AddNote::Failed);
                }
                // Only a failed latest request shows its error and shows the stored list again;
                // the refetch fails at most once.
                if self.subscription_latest == Some(*request) {
                    match self.subscription_latest_op {
                        SubscriptionOp::Read => self.subscription_error = true,
                        SubscriptionOp::Remove => self.remove_error = true,
                        // The dialog shows no mark seen: the failure is only logged.
                        SubscriptionOp::MarkSeen => {
                            tracing::debug!(?request, "marking the subscription seen failed");
                        }
                        SubscriptionOp::Add => {}
                    }
                    if self.subscription_refetch != Some(*request) {
                        let refetch = self
                            .queue_subscriptions(|request| ExtrasCmd::GetSubscriptions { request });
                        self.subscription_refetch = Some(refetch);
                    }
                }
            }
            // The matches of the open subscription failed to load: the page says so. Only the
            // latest read's failure counts.
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } if self.matches_latest == Some(*request) => {
                self.matches_latest = None;
                self.matches_error = true;
            }
            Event::Extras(ExtrasEvt::GifSettings {
                request,
                provider,
                has_key,
                favourites,
            }) => self.gif_settings(*request, *provider, has_key, favourites),
            Event::Extras(ExtrasEvt::GifResults { request, gifs, .. }) => {
                self.gif_results(*request, gifs)
            }
            Event::Extras(ExtrasEvt::GifPreview { request, bytes, .. }) => {
                self.gif_preview(*request, bytes)
            }
            Event::Extras(ExtrasEvt::AutocorrectSettings { request, settings }) => {
                self.autocorrect.on_settings(*request, settings);
            }
            Event::Extras(ExtrasEvt::AutocorrectMatches { request, matches }) => {
                self.autocorrect.on_matches(*request, matches.clone());
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                kind,
                ..
            } if self.autocorrect.awaits(*request) => self.autocorrect.on_error(*request, kind),
            Event::Extras(ExtrasEvt::Themes { request, themes }) => {
                self.themes.on_list(*request, themes);
            }
            Event::Extras(ExtrasEvt::ThemeText { request, json }) => {
                self.themes.on_text(*request, json);
            }
            Event::Extras(ExtrasEvt::SplitSettings { request, settings }) => {
                self.split_long_messages.on_settings(*request, settings);
            }
            Event::Extras(ExtrasEvt::NotificationSounds { request, settings }) => {
                self.notification_sounds_event(*request, settings);
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                kind,
                ..
            } if self.split_long_messages.awaits(*request) => {
                self.split_long_messages.on_error(*request, kind)
            }
            Event::Extras(ExtrasEvt::CustomCommands { request, commands }) => {
                self.custom_commands.on_list(*request, commands);
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                kind,
                ..
            } if self.custom_commands.awaits(*request) => {
                self.custom_commands.on_error(*request, kind)
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } if self.notification_sounds_awaits(*request) => {
                self.notification_sounds_error(*request);
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                kind,
                ..
            } if self.themes.awaits(*request) => self.themes.on_error(*request, kind),
            Event::Extras(ExtrasEvt::CodePreviewSettings { request, hosts }) => {
                self.code_previews.on_settings(*request, hosts);
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                kind,
                ..
            } if self.code_previews.awaits(*request) => {
                self.code_previews.on_error(*request, kind);
            }
            Event::Extras(ExtrasEvt::GifFile {
                request,
                name,
                mime,
                bytes,
            }) => {
                if self.gif_awaits(*request)
                    && let Some((target, attachment)) =
                        self.gif_file(*request, name, mime, &bytes.0)
                {
                    self.close_gif_picker();
                    self.intents.push(Intent::AttachGif { target, attachment });
                }
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } if self.gif_awaits(*request) => self.gif_error(*request),
            _ => {}
        }
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        let mut outbox = std::mem::take(&mut self.outbox);
        outbox.append(&mut self.autocorrect.take_outbox());
        outbox.append(&mut self.themes.take_outbox());
        outbox.append(&mut self.mods.take_outbox());
        outbox.append(&mut self.code_previews.take_outbox());
        outbox.append(&mut self.split_long_messages.take_outbox());
        outbox.append(&mut self.custom_commands.take_outbox());
        outbox
    }

    /// Takes what the mods ask the app to do.
    pub fn take_intents(&mut self) -> Vec<Intent> {
        let mut intents = std::mem::take(&mut self.intents);
        for intent in self.mods.take_intents() {
            match intent {
                Intent::OpenModDialog(page) => {
                    self.overlay_page = OverlayPage::Mod(page);
                    intents.push(Intent::OpenOverlay);
                }
                Intent::OpenModSettings(page) => {
                    self.page = SettingsPage::Mod(page);
                    intents.push(Intent::OpenExtensionsSettings);
                }
                intent => intents.push(intent),
            }
        }
        intents.append(&mut self.themes.take_intents());
        intents.append(&mut self.custom_commands.take_intents());
        intents.extend(self.autocorrect.take_paints().into_iter().map(|paint| {
            Intent::Decorations {
                slot: paint.slot,
                text: paint.text,
                items: paint.items,
            }
        }));
        intents
    }
}
