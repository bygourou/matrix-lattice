use super::*;

impl App {
    /// A new app on the auth screen, connected to `core` when there is one, with no OS services.
    pub fn new(core: Option<CoreHandle>) -> Self {
        Self::with_host(core, Host::default())
    }

    /// A new app on the auth screen, connected to `core` when there is one, with the OS services
    /// of `host`. Takes the host event receiver out of `host`.
    pub fn with_host(core: Option<CoreHandle>, host: Host) -> Self {
        Self::with_cores(core.into_iter().collect(), host)
    }

    /// A new app on the auth screen, with one slot per core: the first core is the account shown.
    /// Takes the host event receiver out of `host`.
    pub fn with_cores(cores: Vec<CoreHandle>, mut host: Host) -> Self {
        let mut accounts = Accounts::default();
        if cores.is_empty() {
            // Headless (tests, gallery): one slot with no core, which keeps the session state.
            accounts.add(Slot::new(None));
        }
        for core in cores {
            accounts.add(Slot::new(Some(core)));
        }
        let connected = accounts
            .active_slot()
            .is_some_and(|slot| slot.core.is_some());
        let host_events = Arc::new(Mutex::new(
            host.events
                .get_mut()
                .unwrap_or_else(PoisonError::into_inner)
                .take(),
        ));
        // The start-up font is the first frame's: the stored answers confirm it.
        let appearance = Prefs {
            system_font: host.system_font.is_some(),
            system_font_name: host.system_font.clone().unwrap_or_default(),
            ..Prefs::default()
        };
        let init = &host.window;
        let window_geometry = WindowGeometry {
            x: init.position.map(|(x, _)| x.round() as i32),
            y: init.position.map(|(_, y)| y.round() as i32),
            width: init.width.round() as u32,
            height: init.height.round() as u32,
            maximised: init.maximised,
        };
        let window_size = Size::new(init.width, init.height);
        let window_visible = !init.start_hidden;
        // The OS is asked only when there is a core (the real run): tests stay off the OS.
        let system_variant = if connected {
            theme::detect_system()
        } else {
            Variant::Light
        };
        let (spell_check_enabled, spell_check_languages) = host.spell_check_init.clone();
        let lock = lock::Lock::new(&host);
        let mut app = Self {
            lock,
            accounts,
            host,
            host_events,
            window_visible,
            window_focused: false,
            window_geometry,
            window_size,
            last_unread: None,
            next_toast_id: 0,
            incoming_toasts: HashMap::new(),
            screen: Screen::default(),
            overlay: None,
            extensions: crate::extensions::new(),
            server_info: Default::default(),
            auth: Default::default(),
            shell: Default::default(),
            room_list: Default::default(),
            pending_open: None,
            pending_event: None,
            pending_summary: None,
            pending_link_room: None,
            histories: HashMap::new(),
            tabs: HashMap::new(),
            nav_event: None,
            nav_replay: None,
            switcher_room: None,
            recently_viewed: Vec::new(),
            recently_viewed_ids: Vec::new(),
            breadcrumbs_read: None,
            recent_searches: Vec::new(),
            recent_searches_read: None,
            recent_searches_loaded: false,
            pending_threads: None,
            pending_alias: None,
            pending_link: None,
            room: Default::default(),
            composer: Default::default(),
            thread_composer: screens::composer::State::for_thread(),
            autocorrect_revisions: [None, None],
            text_rules_revision: None,
            custom_commands_revision: None,
            ghost_applied: false,
            saves: HashSet::new(),
            copy_image: None,
            lightbox: None,
            video: None,
            recording: None,
            playback: None,
            playback_speed: None,
            sound_playback: None,
            pending_sounds: Vec::new(),
            sound_generation: 0,
            voice_fetch: None,
            voice_generation: 0,
            recording_generation: 0,
            recording_pending: false,
            voice_room: None,
            avatars: Avatars::default(),
            indexing_read: None,
            indexing_sent: None,
            display_prefs: DisplayPrefs::default(),
            display_read: None,
            display_device_read: None,
            spell_check_enabled,
            spell_check_languages,
            verification: Default::default(),
            right_panel: Default::default(),
            thread: Default::default(),
            spaces: Default::default(),
            dialogs: Default::default(),
            message_dialogs: Default::default(),
            live_shares: screens::room::live_share::LiveShares::default(),
            invite_checks: Vec::new(),
            slash_sends: Vec::new(),
            leave_forgets: Vec::new(),
            forget_sends: Vec::new(),
            leave_sends: Vec::new(),
            room_settings: Default::default(),
            user_settings: Default::default(),
            search: Default::default(),
            misc: Default::default(),
            call: Default::default(),
            call_screens: BTreeMap::new(),
            call_room: None,
            capabilities: None,
            incoming: BTreeMap::new(),
            legacy_ring: None,
            pending_declines: HashSet::new(),
            pending_lobby: None,
            pending_join: None,
            extras: Default::default(),
            appearance,
            system_variant,
            presence: PresenceController::new(Instant::now()),
            resume: ResumeDetector::new(SystemTime::now()),
            update: None,
            update_started: false,
            update_toasted: None,
            scheduled: Vec::new(),
            update_offer: None,
            update_in_flight: false,
            update_manual_pending: false,
        };
        app.sync_lock_settings();
        app.shell.set_window_width(window_size.width);
        app.user_settings.set_rageshake(app.host.rageshake_enabled);
        app.room.set_map_tiles(app.host.map_tiles.clone());
        app.message_dialogs
            .set_map_tiles(app.host.map_tiles.clone());
        let update = app.host.updates_enabled.then_some(UpdateStatus::Idle);
        app.set_update_status(update);
        app.composer
            .set_spell_checker(Some(app.host.spell_check.clone()));
        app.thread_composer
            .set_spell_checker(Some(app.host.spell_check.clone()));
        app.composer
            .set_spell_suggester(Some(app.host.spell_suggest.clone()));
        app.thread_composer
            .set_spell_suggester(Some(app.host.spell_suggest.clone()));
        if connected {
            // The appearance settings are read before the first view, the auth screen included.
            for key in [
                THEME_KEY,
                HIGH_CONTRAST_KEY,
                FONT_SCALE_KEY,
                USE_SYSTEM_FONT_KEY,
                SYSTEM_FONT_KEY,
            ] {
                app.send(Command::Settings(SettingsCmd::Get {
                    request: RequestId::next(),
                    key: key.to_owned(),
                    level: SettingLevel::Device,
                }));
            }
            // With an app lock, no session is restored before it is read (see `App::load_lock`).
            if app.host.app_lock.is_none() {
                app.auth.init();
            }
            // No intent can be queued before the first message, so the startup flush starts no task.
            let _ = app.flush();
        }
        app
    }

    /// Sends a command to the core of the account shown. While an account is being added, that is
    /// still the shown one: only the auth screen's commands go to the adding core (see
    /// `App::serving_key`). Returns `false` (with a warning) when there is no core: the command is
    /// dropped.
    pub fn send(&self, cmd: Command) -> bool {
        self.send_to(self.shown_key(), cmd)
    }

    /// Sends a command to the core of account `key`. As [`App::send`], a missing core drops it.
    pub fn send_to(&self, key: AccountKey, cmd: Command) -> bool {
        let core = self
            .accounts
            .slots
            .get(&key)
            .filter(|slot| !slot.core_stopped)
            .and_then(|slot| slot.core.as_ref());
        Self::send_on(core, cmd)
    }

    /// Sends a command to `core`, or drops it with a warning when there is none.
    pub(super) fn send_on(core: Option<&CoreHandle>, cmd: Command) -> bool {
        match core {
            Some(core) => match core.send(cmd) {
                Ok(()) => true,
                Err(err) => {
                    tracing::warn!(%err, "command dropped");
                    false
                }
            },
            None => {
                tracing::warn!("command dropped: no core connected");
                false
            }
        }
    }

    /// Forgets the live shares of the rooms the user is no longer joined to (left, kicked or banned
    /// elsewhere). Nothing is sent for them: the room is out of the user's reach.
    pub(super) fn end_shares_of_unjoined_rooms(&mut self) {
        for room in self.live_shares.rooms() {
            let joined = self
                .room_list
                .rooms()
                .iter()
                .any(|summary| summary.id == room && summary.membership == Membership::Joined);
            if !joined {
                self.live_shares.leave(&room);
            }
        }
    }

    /// Sends a command a screen queued. A room the user leaves stops the live share run there
    /// first: the stop is sent before the leave, while the core still knows the room.
    pub(super) fn send_queued(&mut self, cmd: Command) {
        if let Command::Rooms(RoomsCmd::Leave { request, room, .. }) = &cmd {
            self.leave_sends.push((*request, room.clone()));
            self.live_shares.stop(room);
            for stop in self.live_shares.take_outbox() {
                self.send(stop);
            }
        }
        self.send(cmd);
    }

    /// Sends the presence the controller returned, if any. Nothing waits for the answer: a failed
    /// one is not tracked, and only shows in the trace.
    pub(super) fn send_presence(&self, state: Option<PresenceState>) {
        if let Some(state) = state {
            self.send(Command::Session(SessionCmd::SetPresence {
                request: RequestId::next(),
                state,
                status_msg: None,
            }));
        }
    }

    /// Forces the presence the status control chose (W10 10.6), with its status message, or gives
    /// the presence back to the idle logic with `None`. The controller only tracks the state, and
    /// Away and Busy are both Unavailable: the state is always sent again, so the message is too.
    pub(super) fn apply_forced_presence(
        &mut self,
        forced: Option<(PresenceState, Option<String>)>,
    ) {
        let now = Instant::now();
        self.presence.reset(now);
        let state = self
            .presence
            .force(now, forced.as_ref().map(|(state, _)| *state));
        let status_msg = forced.and_then(|(_, status_msg)| status_msg);
        if let Some(state) = state {
            self.send(Command::Session(SessionCmd::SetPresence {
                request: RequestId::next(),
                state,
                status_msg,
            }));
        }
    }

    /// Clears the forced presence at logout: nothing stays forced for the next account, and
    /// nothing is sent at logout.
    pub(super) fn clear_forced_presence(&mut self) {
        let now = Instant::now();
        let _ = self.presence.force(now, None);
        self.presence.reset(now);
    }

    /// Handles a message and returns the follow-up work.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        let shown = self.screen;
        let (taken, lock) = match &message {
            Message::Core(key, event) => self.lock_event(*key, event),
            _ => (false, Task::none()),
        };
        let task = if taken {
            lock
        } else {
            Task::batch([lock, self.route(message)])
        };
        // The composer's banner counts the open room's scheduled messages.
        let scheduled = self.composer.room().map_or(0, |room| {
            self.scheduled
                .iter()
                .filter(|item| &item.room == room)
                .count()
        });
        self.composer.set_scheduled(scheduled);
        let outcome = self.auth_outcome();
        // A room a switch waits for opens once its shell is shown (see `App::open_room_of`).
        let opening = if self.screen == Screen::Shell {
            Task::batch([self.open_pending(), self.open_pending_join()])
        } else {
            Task::none()
        };
        self.restore_next();
        let flushed = self.flush();
        // The screens follow the open room only after the flush: a waiting lobby opens here.
        let lobby = self.open_pending_lobby();
        // A screen that opens under the lock may ask for the focus: the passcode keeps it.
        let focus = if self.screen != shown {
            self.focus_lock()
        } else {
            Task::none()
        };
        Task::batch([task, outcome, opening, flushed, lobby, focus])
    }
}
