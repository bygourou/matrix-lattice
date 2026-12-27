use super::*;

impl App {
    /// Switches screen when the auth flow has ended: into the shell when signed in, back to
    /// the auth screen when the session is gone.
    pub(super) fn auth_outcome(&mut self) -> Task<Message> {
        match self.auth.take_outcome() {
            Some(AuthOutcome::SignedIn(_)) => self.enter_shell(),
            Some(AuthOutcome::CancelAdd) => self.cancel_add_account(),
            Some(AuthOutcome::ShowAuth) => {
                // The session may only have expired: the same user signs in again.
                self.leave_tabs();
                // The tab keeps the files: left in the composer too, they would be sent twice.
                self.leave_composers();
                self.screen = Screen::Auth;
                self.overlay = None;
                self.extras.overlay_closed();
                self.shell.reset_session();
                self.incoming_toasts.clear();
                self.room.reset_account();
                self.thread.reset_account();
                self.dialogs.quick_switcher.close();
                self.pending_summary = None;
                self.switcher_room = None;
                self.recently_viewed.clear();
                self.recently_viewed_ids.clear();
                self.breadcrumbs_read = None;
                self.recent_searches.clear();
                self.recent_searches_read = None;
                self.recent_searches_loaded = false;
                self.dialogs.create_room.close();
                self.dialogs.start_dm.close();
                self.dialogs.explore_rooms.close();
                self.dialogs.room_preview.close();
                self.dialogs.sign_out.close();
                self.room_settings.close();
                self.user_settings.close();
                self.room_list.reset_for_account();
                let note_commands = self.right_panel.reset_for_account();
                if let Some(key) = self.accounts.active {
                    for cmd in note_commands {
                        self.send_to(key, cmd);
                    }
                }
                self.spaces.reset();
                self.scheduled.clear();
                self.clear_forced_presence();
                self.live_shares.clear();
                Task::none()
            }
            None => Task::none(),
        }
    }

    /// Enters the shell: starts the sync and asks the shell and the room list for what they
    /// need to show. Does nothing when the shell is already shown.
    pub fn enter_shell(&mut self) -> Task<Message> {
        if self.screen == Screen::Shell {
            return Task::none();
        }
        self.screen = Screen::Shell;
        // Time spent outside the shell is not a sleep: the wall clock is taken again.
        self.resume = ResumeDetector::new(SystemTime::now());
        self.send(Command::Rooms(RoomsCmd::StartSync));
        self.shell.init();
        self.room_list.init();
        self.spaces.init();
        self.extras.init();
        // The features are unknown again for this session: the views hide the activity until read.
        self.push_display_prefs();
        self.composer.load_prefs();
        // The emoji catalogue is parsed off the UI thread, before the first `:` or picker.
        let prewarm = Task::future(async {
            let _ = tokio::task::spawn_blocking(emoji_picker::data::prewarm).await;
        })
        .discard();
        // The first update check runs once, at the first entry into the shell.
        let update = if self.update_started {
            Task::none()
        } else {
            self.update_started = true;
            self.check_for_update(false)
        };
        Task::batch([prewarm, update, self.flush()])
    }

    /// Applies an appearance setting that a core event carries (answer or change) to the
    /// settings, and to the active tokens when it changed the look.
    pub(super) fn apply_appearance(&mut self, event: &Event) {
        let (key, value) = match event {
            Event::Settings(
                SettingsEvt::Value {
                    key,
                    level: SettingLevel::Device,
                    value,
                    ..
                }
                | SettingsEvt::Changed {
                    key,
                    level: SettingLevel::Device,
                    value,
                },
            ) => (key, value),
            _ => return,
        };
        if self.appearance.apply(key, value.as_ref()) {
            self.apply_theme();
            self.apply_text_font();
        }
    }

    /// Gives the text the family of the font setting ("Use a system font" and its name), so the
    /// next view draws with it. No restart: every text asks `theme::fonts` for its font at each view.
    pub(super) fn apply_text_font(&self) {
        // The family is process-wide: unit tests run in parallel and read it, so they never
        // change it from here.
        if cfg!(test) {
            return;
        }
        theme::fonts::set_text_family(self.appearance.text_family());
    }

    /// Asks the saved message search setting, once the account is known. Its answer starts or
    /// stops the local index (see [`App::apply_indexing`]).
    /// Queues the read of our own profile, for the user menu. Its answer is
    /// [`SessionEvt::OwnProfile`].
    pub(super) fn read_own_profile(&mut self) {
        self.send(Command::Session(SessionCmd::GetOwnProfile {
            request: RequestId::next(),
        }));
    }

    /// Asks the recently viewed rooms (`im.vector.setting.breadcrumbs`), once the account is
    /// known. The answer fills the quick switcher's "Recently viewed" row.
    pub(super) fn read_breadcrumbs(&mut self) {
        let request = RequestId::next();
        if self.send(Command::Settings(SettingsCmd::GetBreadcrumbs { request })) {
            self.breadcrumbs_read = Some(request);
        }
    }

    pub(super) fn read_indexing(&mut self) {
        let request = RequestId::next();
        self.indexing_read = Some(request);
        self.send(Command::Settings(SettingsCmd::Get {
            request,
            key: EVENT_INDEXING.to_owned(),
            level: SettingLevel::Device,
        }));
    }

    /// Sends the message search setting to the core: the saved value after login (the answer to
    /// [`App::read_indexing`]), then each change of it. A failed read counts as the default (on),
    /// and a value identical to the one sent last is not sent again.
    pub(super) fn apply_indexing(&mut self, event: &Event) {
        let enabled = match event {
            Event::Settings(SettingsEvt::Value {
                request,
                key,
                level: SettingLevel::Device,
                value,
            }) if key == EVENT_INDEXING && self.indexing_read == Some(*request) => {
                self.indexing_read = None;
                screens::user_settings::security::indexing_enabled(value.as_ref())
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.indexing_read == Some(*request) => {
                self.indexing_read = None;
                screens::user_settings::security::indexing_enabled(None)
            }
            Event::Settings(SettingsEvt::Changed {
                key,
                level: SettingLevel::Device,
                value,
            }) if key == EVENT_INDEXING => {
                screens::user_settings::security::indexing_enabled(value.as_ref())
            }
            _ => return,
        };
        if self.indexing_sent == Some(enabled) {
            return;
        }
        self.indexing_sent = Some(enabled);
        self.send(Command::Search(SearchCmd::SetIndexing { enabled }));
    }

    /// Asks the account and the device display settings, once the account is known. Their answers,
    /// or failed reads, set them (see [`App::apply_display_prefs`]).
    pub(super) fn read_display_prefs(&mut self) {
        let request = RequestId::next();
        self.display_read = Some(request);
        self.send(Command::Settings(SettingsCmd::GetAll {
            request,
            level: SettingLevel::Account,
        }));
        let request = RequestId::next();
        self.display_device_read = Some(request);
        self.send(Command::Settings(SettingsCmd::GetAll {
            request,
            level: SettingLevel::Device,
        }));
    }

    /// Applies a display setting that a core event carries: the answers to
    /// [`App::read_display_prefs`] (a failed read keeps the defaults of its fields) or a change of
    /// one setting, of the account or of the device. The views get the new values at once.
    pub(super) fn apply_display_prefs(&mut self, event: &Event) {
        match event {
            Event::Settings(SettingsEvt::All {
                request,
                level: SettingLevel::Account,
                values,
            }) if self.display_read == Some(*request) => {
                self.display_read = None;
                self.display_prefs.set_account_values(values);
            }
            Event::Settings(SettingsEvt::All {
                request,
                level: SettingLevel::Device,
                values,
            }) if self.display_device_read == Some(*request) => {
                self.display_device_read = None;
                self.display_prefs.from_device_values(values);
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.display_read == Some(*request) => {
                self.display_read = None;
                self.display_prefs.set_account_values(&BTreeMap::new());
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.display_device_read == Some(*request) => {
                self.display_device_read = None;
                self.display_prefs.from_device_values(&BTreeMap::new());
            }
            Event::Settings(SettingsEvt::Changed {
                key,
                level: SettingLevel::Account,
                value,
            }) => {
                if !self.display_prefs.apply(key, value.as_ref()) {
                    return;
                }
            }
            Event::Settings(SettingsEvt::Changed {
                key,
                level: SettingLevel::Device,
                value,
            }) => {
                if !self.display_prefs.apply_device(key, value.as_ref()) {
                    return;
                }
            }
            _ => return,
        }
        self.push_display_prefs();
    }

    /// Hands the account display settings to the room and the thread views, and to the room and
    /// thread composers, adjusted by the GhostMode feature. The room list's "mark as read" receipt
    /// follows the same adjusted setting.
    ///
    /// A request-less features push wins over a change still in flight (see the extras screen).
    pub(super) fn push_display_prefs(&mut self) {
        let ghost = self.ghost_hides_activity();
        let prefs = ghost_adjusted(self.display_prefs, ghost);
        self.ghost_applied = ghost;
        self.room.set_prefs(prefs);
        self.thread.set_prefs(prefs);
        self.composer.set_prefs(prefs);
        self.thread_composer.set_prefs(prefs);
        self.search.set_prefs(prefs);
        self.room_list
            .set_private_receipts(!prefs.send_read_receipts);
        self.spaces.set_private_receipts(!prefs.send_read_receipts);
        self.room_list
            .set_developer_mode(self.display_prefs.developer_mode);
        self.dialogs
            .explore_rooms
            .set_show_nsfw(self.display_prefs.show_nsfw_public_rooms);
    }

    /// Whether our read receipts and typing notifications are hidden now. Fails closed: until the
    /// features are read after login, they are hidden as if GhostMode were on, so the first moments
    /// of a session never leak them. The trade-off: a user with GhostMode off loses the typing
    /// notices and gets private receipts for that short window. Once the features are answered, or
    /// the read failed for good, the last known GhostMode value counts (off by default). Presence
    /// does not use this: it follows the GhostMode value only.
    pub(super) fn ghost_hides_activity(&self) -> bool {
        self.extras.ghost_mode_on() || self.extras.ghost_unknown()
    }

    /// Hands the display prefs again when the activity hiding changed since they were last given
    /// (the toggle, the features read or answered, a refused change).
    pub(super) fn sync_ghost_mode(&mut self) {
        if self.ghost_hides_activity() != self.ghost_applied {
            self.push_display_prefs();
        }
    }

    /// The invites of the room list: the bulk options of the Security & Privacy tab answer them.
    pub(super) fn invites(&self) -> Vec<RoomId> {
        self.room_list
            .rooms()
            .iter()
            .filter(|room| room.membership == Membership::Invited)
            .map(|room| room.id.clone())
            .collect()
    }

    /// Applies a device setting of the Desktop tab that a change carries: the tray icon (and close
    /// to tray), the spell check and its dictionaries. The values read when the tab opens are not
    /// applied here: only changes are.
    pub(super) fn apply_desktop(&mut self, event: &Event) {
        let Event::Settings(SettingsEvt::Changed {
            key,
            level: SettingLevel::Device,
            value,
        }) = event
        else {
            return;
        };
        if key == MINIMISE_TO_TRAY.key {
            let on = MINIMISE_TO_TRAY.read(value.as_ref());
            // Closing hides the window only where there is a tray icon to bring it back.
            self.host.close_to_tray = on && self.host.tray_supported;
            (self.host.set_tray_visible)(on);
        } else if key == APP_MENU_ENTRY.key {
            (self.host.set_app_menu_entry)(APP_MENU_ENTRY.read(value.as_ref()));
        } else if key == SPELL_CHECK.key {
            self.spell_check_enabled = SPELL_CHECK.read(value.as_ref());
            self.configure_spell_check();
        } else if key == SPELL_CHECK_LANGUAGES {
            self.spell_check_languages = desktop::stored_languages(value.as_ref());
            self.configure_spell_check();
        }
    }

    /// Gives the host the spell check settings: whether it is on, and the dictionaries to load.
    pub(super) fn configure_spell_check(&self) {
        (self.host.configure_spell_check)(
            self.spell_check_enabled,
            self.spell_check_languages.clone(),
        );
    }

    /// Makes the tokens of the appearance settings the active ones. Views built after the call
    /// use them, and iced draws with the matching theme (see [`run`]).
    pub(super) fn apply_theme(&mut self) {
        // The Themes mod stacks its themes over the base tokens: it keeps that result for the
        // base given here, so the stacking is not repeated on each view (see `themes::State`).
        let base = self.appearance.tokens(self.system_variant);
        self.extras.set_theme_base(&base);
        // The active tokens are process-wide: unit tests run in parallel and read them, so
        // they never change them from here.
        if cfg!(test) {
            return;
        }
        theme::set_active(self.theme_tokens());
    }

    /// The tokens to show: those the appearance settings give (the theme (`system` follows the
    /// OS variant), high contrast and the text size), with the enabled Themes stacked over them.
    pub(super) fn theme_tokens(&self) -> theme::Tokens {
        self.extras
            .themed(self.appearance.tokens(self.system_variant))
    }
}
