use super::*;
use crate::screens::extras::streamer;

/// How long the room of a link that the account does not have is waited for before each look: a room
/// joined a moment ago comes with the next sync.
const LINK_ROOM_WAIT: Duration = Duration::from_secs(3);

/// Looks for the room of a link in a moment (see [`App::look_for_link_room`]).
fn look_later(room: RoomId) -> Task<Message> {
    Task::perform(
        async { tokio::time::sleep(LINK_ROOM_WAIT).await },
        move |()| Message::LinkRoomLook(room.clone()),
    )
}

/// What a link to a room address says: it does not open yet. The streamer mode hides the address.
pub(super) fn unsupported_alias(alias: &str) -> String {
    t!(
        "w11-link-alias-unsupported",
        alias = streamer::name(alias).into_owned()
    )
}

/// The same for a link to a person.
pub(super) fn unsupported_user(user: &str) -> String {
    t!(
        "w11-link-user-unsupported",
        user = streamer::name(user).into_owned()
    )
}

impl App {
    /// Handles what the user settings dialog asks for: the avatar picker, the clipboard, the file
    /// dialogs of the room keys.
    pub(super) fn user_settings_intent(
        &mut self,
        intent: screens::user_settings::Intent,
    ) -> Task<Message> {
        match intent {
            screens::user_settings::Intent::PickOwnAvatar => {
                let pick = (self.host.pick_files)(t!("w11-account-avatar-pick-title"));
                Task::perform(pick, |paths| paths)
                    .then(|paths| read_picture(paths, Message::OwnAvatarRead))
            }
            screens::user_settings::Intent::Copy(text) => iced::clipboard::write(text),
            // The dialog replaces the settings: only one overlay is open at a time.
            screens::user_settings::Intent::OpenRageshake => {
                self.user_settings.close();
                self.overlay = None;
                self.open_dialog(Overlay::Rageshake, |dialogs| {
                    dialogs.rageshake.open();
                    Task::none()
                })
            }
            screens::user_settings::Intent::CheckForUpdate => self.check_for_update(true),
            screens::user_settings::Intent::AppLock(request) => self.lock_request(request),
            screens::user_settings::Intent::RestartApp => self.restart_app(),
            screens::user_settings::Intent::InstallUpdate(version) => self.install_update(version),
            screens::user_settings::Intent::PickKeysFile => {
                let pick = (self.host.pick_files)(t!("w11-encryption-import-pick-title"));
                Task::perform(pick, Message::KeysImportPicked)
            }
            screens::user_settings::Intent::SaveKeysFile => {
                let save = (self.host.save_file)(
                    t!("w11-encryption-export-save-title"),
                    "element-keys.txt".to_owned(),
                );
                Task::perform(save, Message::KeysExportPath)
            }
            // The host reads both at once, off the UI thread; the tab gets them as one answer.
            screens::user_settings::Intent::LoadDesktop => {
                let read = self.host.read_autostart.clone();
                let autostart_job = tokio::task::spawn_blocking(move || read());
                let dictionaries = self.host.spell_languages.clone();
                let languages_job = tokio::task::spawn_blocking(move || dictionaries());
                let tray = self.host.tray_supported;
                let app_menu = self.host.app_menu_supported;
                let hardware_acceleration = self.host.hardware_acceleration;
                Task::perform(
                    async move {
                        DesktopHost {
                            autostart: autostart_job
                                .await
                                .unwrap_or_else(|err| Err(err.to_string())),
                            languages: languages_job.await.unwrap_or_default(),
                            tray,
                            app_menu,
                            hardware_acceleration,
                        }
                    },
                    |host| {
                        Message::UserSettings(screens::user_settings::Message::Desktop(
                            desktop::Message::HostLoaded(host),
                        ))
                    },
                )
            }
            screens::user_settings::Intent::SetAutostart(on) => {
                let write = self.host.write_autostart.clone();
                let job = tokio::task::spawn_blocking(move || write(on));
                Task::perform(
                    async move { job.await.unwrap_or_else(|err| Err(err.to_string())) },
                    move |result| {
                        Message::UserSettings(screens::user_settings::Message::Desktop(
                            desktop::Message::AutostartWritten(on, result),
                        ))
                    },
                )
            }
            // The host lists the three kinds at once, each off the UI thread; the tab gets them as
            // one answer.
            screens::user_settings::Intent::ListMediaDevices(generation) => {
                let list = self.host.list_media_devices.clone();
                let jobs =
                    [MediaKind::Microphone, MediaKind::Speaker, MediaKind::Camera].map(|kind| {
                        let list = list.clone();
                        tokio::task::spawn_blocking(move || list(kind))
                    });
                let [microphones, speakers, cameras] = jobs;
                Task::perform(
                    async move {
                        voice::Message::Listed {
                            generation,
                            microphones: media_list(microphones.await),
                            speakers: media_list(speakers.await),
                            cameras: media_list(cameras.await),
                        }
                    },
                    |listed| Message::UserSettings(screens::user_settings::Message::Voice(listed)),
                )
            }
            // The flow replaces the settings dialog, which closes: its state is not kept hidden.
            // A setting write still pending is dropped with it: the core answers it regardless,
            // and the tab shows the stored value when it is opened again.
            screens::user_settings::Intent::OpenVerification(entry) => {
                self.user_settings.close();
                self.open_verification(entry);
                Task::none()
            }
        }
    }

    /// Gives the right panel the open room and its summary from the room list. Also on a summary
    /// change of the same room (name, topic): the panel then keeps its page and members. A room
    /// that left the list (a kick, a leave) keeps the last summary the panel had, so its panel
    /// shows the name and the member count, not the raw room ID.
    pub(super) fn sync_right_panel(&mut self) {
        let open = self.room.timeline_room();
        let summary = open
            .and_then(|id| self.room_list.rooms().iter().find(|room| &room.id == id))
            .cloned()
            .or_else(|| {
                let kept = self.right_panel.summary()?;
                (Some(&kept.id) == open).then(|| kept.clone())
            });
        if self.right_panel.room() != open || self.right_panel.summary() != summary.as_ref() {
            self.right_panel.set_room(open.cloned(), summary);
        }
    }

    /// Reads the clipboard image on a blocking thread and encodes it as PNG. The result comes back
    /// as [`Message::ClipboardImage`]. Needs the tokio runtime of the binary on the UI thread.
    pub(super) fn read_clipboard_image(&self) -> Task<Message> {
        let read = self.host.read_clipboard_image.clone();
        let job = tokio::task::spawn_blocking(move || read().and_then(encode_png));
        Task::perform(
            async move { job.await.ok().flatten() },
            Message::ClipboardImage,
        )
    }

    /// Handles an event from the OS layer.
    pub(super) fn host_event(&mut self, event: HostEvent) -> Task<Message> {
        // A link or a notification click opens once the app is unlocked.
        let waits = matches!(event, HostEvent::OpenRoom { .. });
        let Some(event) = self.wait_for_unlock(event) else {
            return if waits {
                self.show_window()
            } else {
                Task::none()
            };
        };
        match event {
            HostEvent::ToggleWindow if self.window_visible => self.hide_window(),
            HostEvent::ToggleWindow | HostEvent::ShowWindow => self.show_window(),
            HostEvent::Lock => self.lock_from_tray(),
            HostEvent::Quit => {
                self.flush_drafts();
                iced::exit()
            }
            // The window is not shown here: a second launch shows it itself, unless it was --hidden.
            HostEvent::DeepLinks(links) => self.deep_links(&links),
            // A click opens the room in the account it was for: that account is shown first. An
            // account no longer signed in opens nothing.
            HostEvent::OpenRoom {
                account,
                room,
                event,
            } => {
                let room = RoomId::from(room);
                let event = event.map(EventId::from);
                let target = match account.as_deref().map(|user| self.key_of_user(user)) {
                    Some(Some(key)) => Some(key),
                    Some(None) => {
                        tracing::info!("the notification's account is not signed in");
                        return self.show_window();
                    }
                    None => None,
                };
                if let Some(event) = &event {
                    let key = target.unwrap_or_else(|| self.shown_key());
                    self.reminder_opened(key, &room, event);
                }
                match target {
                    Some(key) if self.accounts.active != Some(key) => {
                        Task::batch([self.show_window(), self.open_room_of(key, &room, event)])
                    }
                    _ => {
                        let open = match event {
                            Some(event) => self.open_event_when_listed(room, event),
                            None => self.open_room(&room),
                        };
                        Task::batch([self.show_window(), open])
                    }
                }
            }
            // The dictionaries are loaded: the composers mark their misspelled words again.
            HostEvent::SpellCheckReady => {
                self.composer.recheck_spelling();
                self.thread_composer.recheck_spelling();
                Task::none()
            }
        }
    }

    /// Handles the deep links of the command line or of a second launch. A room opens as a
    /// notification click does. Aliases and users are not supported yet: a toast says so.
    pub(super) fn deep_links(&mut self, links: &[String]) -> Task<Message> {
        let mut tasks = Vec::new();
        for link in links {
            match parse_deep_link(link) {
                Some(DeepLink::Room(room)) => tasks.push(self.open_link_room(RoomId::from(room))),
                Some(DeepLink::Alias(alias, _)) => {
                    tracing::info!("alias deep link: not supported yet");
                    self.info_toast(unsupported_alias(alias.as_str()));
                }
                Some(DeepLink::User(user)) => {
                    tracing::info!("user deep link: not supported yet");
                    self.info_toast(unsupported_user(user.as_str()));
                }
                None => tracing::info!("deep link not recognised, ignored"),
            }
        }
        Task::batch(tasks)
    }

    /// Whether `room` is in the room list.
    pub(super) fn room_is_listed(&self, room: &RoomId) -> bool {
        self.room_list
            .rooms()
            .iter()
            .any(|summary| &summary.id == room)
    }

    /// Opens `room` the way a click on its room-list row does. A room not in the room list yet
    /// (not loaded, or just upgraded) is remembered and opened when a room-list diff brings it
    /// in. When the core has it, its live summary is asked for too: the open then succeeds even
    /// if the current scope or filter keeps the row out of the room list.
    pub(super) fn open_room(&mut self, room: &RoomId) -> Task<Message> {
        self.go(
            history::NavTarget::room(room.clone()),
            history::OpenHow::Replace,
        )
    }

    /// Opens the room of a link. Unlike [`Self::open_room`] it does not wait for ever: a room the
    /// account does not have is given up, and a toast says so.
    fn open_link_room(&mut self, room: RoomId) -> Task<Message> {
        let open = self.open_room(&room);
        if self.pending_open.as_ref() != Some(&room) {
            return open;
        }
        self.pending_link_room = Some((room.clone(), None));
        Task::batch([open, look_later(room)])
    }

    /// Looks once more for the room of a link that still waits, when the account knows its rooms:
    /// the answer decides (see [`Self::answer_room_summary`]). Before that (the session is being
    /// restored, the first sync is not done), the wait goes on.
    pub(super) fn look_for_link_room(&mut self, room: RoomId) -> Task<Message> {
        let waits = matches!(&self.pending_link_room, Some((link, None)) if link == &room)
            && self.pending_open.as_ref() == Some(&room);
        if !waits {
            return Task::none();
        }
        if self.screen != Screen::Shell || self.room_list.is_syncing() {
            return look_later(room);
        }
        let request = RequestId::next();
        if self.send(Command::Rooms(RoomsCmd::GetRoomSummary {
            request,
            room: room.clone(),
        })) {
            self.pending_summary = Some((request, room.clone()));
            self.pending_link_room = Some((room, Some(request)));
        }
        Task::none()
    }

    /// The body of [`Self::open_room`], called by the funnel only ([`Self::go`]).
    pub(super) fn open_room_now(&mut self, room: &RoomId) -> Task<Message> {
        // A new open: a link says it is one after this.
        self.pending_link_room = None;
        if self
            .switcher_room
            .as_ref()
            .is_some_and(|pending| pending != room)
        {
            self.switcher_room = None;
        }
        if !self.room_is_listed(room) {
            tracing::info!(
                room = room.as_str(),
                "the room is not in the room list yet, it opens when it is or its summary comes"
            );
            if self.pending_open.as_ref() != Some(room) {
                self.pending_open = Some(room.clone());
                self.pending_summary = None;
            }
            if self.pending_summary.is_none() {
                let request = RequestId::next();
                if self.send(Command::Rooms(RoomsCmd::GetRoomSummary {
                    request,
                    room: room.clone(),
                })) {
                    self.pending_summary = Some((request, room.clone()));
                }
            }
            return Task::none();
        }
        self.pending_open = None;
        self.pending_summary = None;
        self.room_list
            .update(screens::room_list::Message::Open(room.clone()))
            .map(Message::from)
    }

    /// Opens the room remembered by [`Self::open_room`] once the room list has it. Nothing when
    /// no room is waiting or the list still lacks it.
    pub(super) fn open_pending(&mut self) -> Task<Message> {
        let Some(room) = self.pending_open.clone() else {
            return Task::none();
        };
        if !self.room_is_listed(&room) {
            return Task::none();
        }
        let jump = self.take_pending_jump(&room);
        Task::batch([jump, self.open_room_now(&room)])
    }

    /// Opens `room` at `event`. A room that is not listed waits like in [`Self::open_room`], and
    /// opens at the event then.
    pub(super) fn open_event_when_listed(&mut self, room: RoomId, event: EventId) -> Task<Message> {
        if self.room_is_listed(&room) {
            return self.open_event(room, event);
        }
        // Shown, and hidden from the list by a space or a filter: nothing to wait for.
        if self.room.current() == Some(&room) {
            self.close_explore();
            self.pending_open = None;
            self.pending_event = None;
            self.nav_replay = None;
            self.record_history(&room, Some(event.clone()));
            return self.room.jump_to(room, event).map(Message::Room);
        }
        let task = self.open_room(&room);
        if self.pending_open.as_ref() == Some(&room) {
            self.pending_event = Some((room, event));
        }
        task
    }

    /// Sets the jump to the event the waiting open of `room` was asked for, if any. Called just
    /// before the room opens, which takes it.
    fn take_pending_jump(&mut self, room: &RoomId) -> Task<Message> {
        let Some((_, event)) = self.pending_event.take().filter(|(of, _)| of == room) else {
            return Task::none();
        };
        self.nav_event = Some((room.clone(), event.clone()));
        self.room.jump_to(room.clone(), event).map(Message::Room)
    }

    /// Applies the core's answer to the live summary of a waiting open. A summary opens the room
    /// even while the room list hides it; an unknown room waits for the room list as before, except
    /// the room of a link after its last look: nothing says that it will ever come.
    pub(super) fn answer_room_summary(&mut self, event: &Event) {
        let Event::Rooms(RoomsEvt::RoomSummary {
            request,
            room,
            summary,
        }) = event
        else {
            return;
        };
        if self.pending_summary.as_ref() != Some(&(*request, room.clone())) {
            return;
        }
        self.pending_summary = None;
        if self.pending_open.as_ref() != Some(room) {
            return;
        }
        let Some(summary) = summary else {
            if self.pending_link_room == Some((room.clone(), Some(*request))) {
                tracing::info!("the room of the link is not one of the account");
                self.pending_link_room = None;
                self.pending_open = None;
                self.pending_event = None;
                self.nav_event = None;
                self.nav_replay = None;
                self.error_toast(t!("w11-link-room-not-found"));
            }
            return;
        };
        if self.screen != Screen::Shell {
            return;
        }
        self.pending_open = None;
        // The room is not shown yet: the jump is only noted, there is nothing to run.
        let _ = self.take_pending_jump(room);
        let id = summary.id.clone();
        let _ = self.room_list.update(screens::room_list::Message::Open(id));
        self.show_room(summary);
    }

    /// Records `summary` as the newest room opened (the quick switcher's "Recently viewed")
    /// and tells the core to persist it in the breadcrumbs account data.
    pub(super) fn record_viewed(&mut self, summary: &RoomSummary) {
        self.recently_viewed.retain(|room| room.id != summary.id);
        self.recently_viewed.insert(0, summary.clone());
        self.recently_viewed.truncate(MAX_RECENTLY_VIEWED);
        self.recently_viewed_ids.retain(|id| id != &summary.id);
        self.recently_viewed_ids.insert(0, summary.id.clone());
        self.recently_viewed_ids.truncate(MAX_RECENTLY_VIEWED);
        self.send(Command::Settings(SettingsCmd::RecordRecentlyViewed {
            room: summary.id.clone(),
        }));
    }

    /// Applies the answer to the read of the breadcrumbs account data.
    pub(super) fn apply_breadcrumbs(&mut self, event: &Event) {
        match event {
            Event::Settings(SettingsEvt::Breadcrumbs { request, rooms })
                if self.breadcrumbs_read == Some(*request) =>
            {
                self.breadcrumbs_read = None;
                self.recently_viewed_ids =
                    rooms.iter().take(MAX_RECENTLY_VIEWED).cloned().collect();
                self.resolve_recently_viewed();
                if self.dialogs.quick_switcher.is_open() {
                    self.push_quick_switcher_recents();
                }
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.breadcrumbs_read == Some(*request) => {
                self.breadcrumbs_read = None;
            }
            _ => {}
        }
    }

    /// Resolves the recently viewed room IDs into the summaries the quick switcher shows: the
    /// room list when it has them, else the snapshots kept this session.
    pub(super) fn resolve_recently_viewed(&mut self) {
        let previous = self.recently_viewed.clone();
        let rooms = self.room_list.rooms();
        let resolved: Vec<RoomSummary> = self
            .recently_viewed_ids
            .iter()
            .take(MAX_RECENTLY_VIEWED)
            .filter_map(|id| {
                rooms
                    .iter()
                    .find(|room| &room.id == id)
                    .or_else(|| previous.iter().find(|room| &room.id == id))
                    .cloned()
            })
            .collect();
        self.recently_viewed = resolved;
    }

    /// Re-resolves the recently viewed rooms when the room list brings in rooms the breadcrumbs
    /// named, and gives an open quick switcher the updated row.
    pub(super) fn refresh_recently_viewed(&mut self) {
        let before = self.recently_viewed.clone();
        self.resolve_recently_viewed();
        if self.recently_viewed != before && self.dialogs.quick_switcher.is_open() {
            self.push_quick_switcher_recents();
        }
    }

    /// Records `summary` as a recent search when the quick switcher is the one opening it, and
    /// writes the list to the device settings.
    pub(super) fn record_switcher_opening(&mut self, summary: &RoomSummary) {
        if self.switcher_room.as_ref() != Some(&summary.id) {
            return;
        }
        self.switcher_room = None;
        self.recent_searches.retain(|room| room.id != summary.id);
        self.recent_searches.insert(0, summary.clone());
        self.recent_searches.truncate(10);
        self.recent_searches_loaded = true;
        // An answer to the read still in flight would overwrite the change.
        self.recent_searches_read = None;
        if let Ok(value) = serde_json::to_value(&self.recent_searches) {
            self.send(Command::Settings(SettingsCmd::Set {
                request: RequestId::next(),
                key: RECENT_SEARCHES_KEY.to_owned(),
                level: SettingLevel::Device,
                value,
            }));
        }
    }

    /// Gives the quick switcher the recently viewed rooms (the open room is left out) and the
    /// recent searches.
    pub(super) fn push_quick_switcher_recents(&mut self) {
        let open = self.room.current().cloned();
        let viewed: Vec<RoomSummary> = self
            .recently_viewed
            .iter()
            .filter(|room| Some(&room.id) != open.as_ref())
            .cloned()
            .collect();
        let searches = self.recent_searches.clone();
        self.dialogs.quick_switcher.set_recents(&viewed, &searches);
    }

    /// Applies the answer to the read of the saved recent searches, or a change of it.
    pub(super) fn apply_recent_searches(&mut self, event: &Event) {
        match event {
            Event::Settings(SettingsEvt::Value {
                request,
                key,
                level: SettingLevel::Device,
                value,
            }) if key == RECENT_SEARCHES_KEY && self.recent_searches_read == Some(*request) => {
                self.recent_searches_read = None;
                self.recent_searches_loaded = true;
                self.recent_searches = value
                    .as_ref()
                    .and_then(|value| {
                        serde_json::from_value::<Vec<RoomSummary>>(value.clone()).ok()
                    })
                    .unwrap_or_default();
                self.recent_searches.truncate(10);
                if self.dialogs.quick_switcher.is_open() {
                    self.push_quick_switcher_recents();
                }
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.recent_searches_read == Some(*request) => {
                self.recent_searches_read = None;
                self.recent_searches_loaded = true;
            }
            Event::Settings(SettingsEvt::Changed {
                key,
                level: SettingLevel::Device,
                value,
                ..
            }) if key == RECENT_SEARCHES_KEY => {
                self.recent_searches = value
                    .as_ref()
                    .and_then(|value| {
                        serde_json::from_value::<Vec<RoomSummary>>(value.clone()).ok()
                    })
                    .unwrap_or_default();
                self.recent_searches.truncate(10);
                if self.dialogs.quick_switcher.is_open() {
                    self.push_quick_switcher_recents();
                }
            }
            _ => {}
        }
    }

    /// Routes a permalink clicked in a timeline (a pill or a link to an event): a room opens the
    /// room, a user opens its member page in the right panel, an alias asks the core for the room
    /// (see [`Self::alias_answer`]). A link that is not a permalink is logged and ignored.
    pub(super) fn open_permalink(&mut self, link: &str) -> Task<Message> {
        match parse_deep_link(link) {
            Some(DeepLink::Room(room)) => self.open_link_room(RoomId::from(room)),
            Some(DeepLink::User(user)) => self.open_right_panel_page(
                screens::right_panel::Message::OpenMember(UserId::from(user)),
            ),
            Some(DeepLink::Alias(alias, via)) => {
                let request = RequestId::next();
                self.pending_alias = Some((request, alias.clone(), via.clone()));
                self.send(Command::Rooms(RoomsCmd::GetRoomPreview {
                    request,
                    target: alias,
                    via,
                }));
                Task::none()
            }
            None => {
                tracing::info!("permalink not recognised, ignored");
                Task::none()
            }
        }
    }

    /// Answers the room preview asked for by an alias permalink. A room the user is in opens; any
    /// other room opens its preview dialog, which joins it through the servers of the link. When
    /// another overlay is open, the preview is not opened and an info toast says so. A failed
    /// request is an error toast. Other answers are left to the screens.
    pub(super) fn alias_answer(&mut self, event: &Event) -> Task<Message> {
        let Some((pending, alias, via)) = self.pending_alias.clone() else {
            return Task::none();
        };
        match event {
            Event::Rooms(RoomsEvt::RoomPreview { request, preview }) if *request == pending => {
                self.pending_alias = None;
                if preview.membership == Some(Membership::Joined)
                    || self.room_is_listed(&preview.room)
                {
                    return self.open_room(&preview.room);
                }
                if self.overlay.is_some() {
                    self.info_toast(t!("w11-alias-preview-busy", alias = alias.as_str()));
                    return Task::none();
                }
                let preview = preview.clone();
                self.open_dialog(Overlay::RoomPreview, |dialogs| {
                    dialogs.room_preview.open(preview, alias, via);
                    Task::none()
                })
            }
            Event::Error {
                request: Some(request),
                ..
            } if *request == pending => {
                self.pending_alias = None;
                self.error_toast(t!("w11-alias-not-found", alias = alias.as_str()));
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// Asks the host for a desktop notification of a new message. Skipped when the window has
    /// focus and the message is in the open room: the user is already reading it.
    pub(super) fn show_notification(&mut self, item: &NotificationItem) {
        let key = self.shown_key();
        if self.reading(key, item) {
            return;
        }
        self.send_notification(key, item);
    }

    /// Sets the presence back to Online on the shell (the user gave input).
    pub(super) fn user_activity(&mut self) -> Task<Message> {
        if self.screen == Screen::Shell {
            let state = self.presence.on_activity(Instant::now());
            self.send_presence(state);
        }
        Task::none()
    }

    /// Handles an event of the window: reports moves and resizes, asks for the maximised state
    /// after a resize, and hides or quits on close.
    pub(super) fn window_event(&mut self, id: window::Id, event: window::Event) -> Task<Message> {
        match event {
            // Moves while maximised, and the far-off position Windows gives a minimised window,
            // are not the normal position.
            window::Event::Moved(point) => {
                if !self.window_geometry.maximised && point.x > -10_000.0 && point.y > -10_000.0 {
                    self.window_geometry.x = Some(point.x.round() as i32);
                    self.window_geometry.y = Some(point.y.round() as i32);
                    self.report_geometry();
                }
                Task::none()
            }
            window::Event::Resized(size) => Task::batch([
                window::is_maximized(id)
                    .map(move |maximised| Message::WindowResized(size, maximised)),
                self.watch_minimised(),
            ]),
            window::Event::Focused => {
                self.window_focused = true;
                Task::none()
            }
            window::Event::Unfocused => {
                self.window_focused = false;
                self.watch_minimised()
            }
            window::Event::CloseRequested if self.host.close_to_tray => self.hide_window(),
            window::Event::CloseRequested => {
                self.flush_drafts();
                iced::exit()
            }
            _ => Task::none(),
        }
    }

    /// Shows the main window and gives it focus.
    /// Only a hidden window gets its mode set, so showing never drops fullscreen.
    pub(super) fn show_window(&mut self) -> Task<Message> {
        let was_hidden = !self.window_visible;
        self.window_visible = true;
        let shown = window::latest().and_then(move |id| {
            if was_hidden {
                Task::batch([
                    window::set_mode(id, window::Mode::Windowed),
                    window::gain_focus(id),
                ])
            } else {
                window::gain_focus(id)
            }
        });
        Task::batch([shown, self.focus_lock()])
    }

    /// Hides the main window; the app keeps running.
    pub(super) fn hide_window(&mut self) -> Task<Message> {
        self.window_visible = false;
        self.hide_and_lock()
    }

    /// Reports the geometry of the main window to the host.
    pub(super) fn report_geometry(&self) {
        (self.host.on_geometry)(self.window_geometry);
    }

    /// Reports the unread state to the host, when it changed since the last report.
    pub(super) fn notify_unread(&mut self) {
        let state = self.total_unread();
        if self.last_unread != Some(state) {
            self.last_unread = Some(state);
            (self.host.on_unread)(state.0, state.1);
        }
    }

    /// Shows an error toast.
    pub(super) fn error_toast(&mut self, text: String) {
        let id = self.next_toast_id;
        self.next_toast_id = self.next_toast_id.wrapping_add(1);
        self.shell
            .push_toast(Toast::<Message>::new(id, Kind::Error, text));
    }

    /// Shows a success toast.
    pub(super) fn success_toast(&mut self, text: String) {
        let id = self.next_toast_id;
        self.next_toast_id = self.next_toast_id.wrapping_add(1);
        self.shell
            .push_toast(Toast::<Message>::new(id, Kind::Success, text));
    }

    /// Shows an info toast.
    pub(super) fn info_toast(&mut self, text: String) {
        let id = self.next_toast_id;
        self.next_toast_id = self.next_toast_id.wrapping_add(1);
        self.shell
            .push_toast(Toast::<Message>::new(id, Kind::Info, text));
    }

    /// Opens what the shell asked for: the user settings, or a verification flow.
    pub(super) fn open_intent(&mut self, intent: screens::shell::Intent) {
        use screens::shell::Intent;
        use screens::verification::Entry;
        match intent {
            // Another dialog stays: opening would reset the settings behind it.
            Intent::OpenUserSettings if self.overlay.is_some() => {}
            Intent::OpenUserSettings => {
                self.user_settings.open(self.own_user().cloned());
                self.user_settings.set_crypto_status(self.shell.crypto());
                self.user_settings
                    .set_backup_upload(self.shell.backup_upload());
                self.user_settings.set_invites(self.invites());
                self.overlay = Some(Overlay::UserSettings);
            }
            // The section is picked after the open, which resets the settings to the account tab.
            Intent::OpenUserSettingsAt(_) if self.overlay.is_some() => {}
            Intent::OpenUserSettingsAt(section) => {
                self.user_settings.open(self.own_user().cloned());
                self.user_settings.set_crypto_status(self.shell.crypto());
                self.user_settings
                    .set_backup_upload(self.shell.backup_upload());
                self.user_settings.set_invites(self.invites());
                // The loads it queues go out with the other settings commands.
                let _ = self
                    .user_settings
                    .update(screens::user_settings::Message::Select(section));
                self.overlay = Some(Overlay::UserSettings);
            }
            // Another dialog stays: the feedback dialog is only opened over the shell.
            Intent::OpenFeedback if self.overlay.is_some() => {}
            Intent::OpenFeedback => {
                self.dialogs.feedback.open(self.host.rageshake_enabled);
                self.overlay = Some(Overlay::Feedback);
            }
            Intent::OpenSignOut if self.overlay.is_some() => {}
            Intent::OpenSignOut => {
                // Without a known backup state, the warning is shown: it is the safe side.
                let backup_active = self
                    .shell
                    .crypto()
                    .is_some_and(|crypto| matches!(crypto.backup, BackupStatus::Enabled));
                self.dialogs.sign_out.open(backup_active);
                self.overlay = Some(Overlay::SignOut);
            }
            Intent::OpenVerification => self.open_verification(Entry::VerifyDevice),
            Intent::OpenRecoverySetup => self.open_verification(Entry::SetUpRecovery),
            Intent::OpenRecoveryEnter => self.open_verification(Entry::EnterRecoveryKey),
        }
    }

    /// Starts a verification flow at `entry` and shows its dialog.
    pub(super) fn open_verification(&mut self, entry: screens::verification::Entry) {
        self.verification.start(entry);
        self.overlay = Some(Overlay::Verification);
    }

    /// Handles what the verification screen asks for.
    pub(super) fn verification_intent(
        &mut self,
        intent: screens::verification::Intent,
    ) -> Task<Message> {
        use screens::verification::Intent;
        match intent {
            // Ignored while another dialog is open: it is never replaced.
            Intent::Open if matches!(self.overlay, None | Some(Overlay::Verification)) => {
                self.overlay = Some(Overlay::Verification);
                Task::none()
            }
            Intent::Open => Task::none(),
            Intent::Close => {
                if self.overlay == Some(Overlay::Verification) {
                    self.overlay = None;
                }
                Task::none()
            }
            Intent::IncomingRequest { flow, from } => {
                self.push_incoming_request(flow, &from);
                Task::none()
            }
            Intent::DismissIncoming(flow) => {
                if let Some(id) = self.incoming_toasts.remove(&flow) {
                    self.shell.dismiss_toast(id);
                }
                Task::none()
            }
            Intent::SaveRecoveryKey => self.save_recovery_key(),
        }
    }

    /// Asks where to save the recovery key. The key itself is not in the message: it is read
    /// from the verification screen once the user has chosen the file.
    pub(super) fn save_recovery_key(&self) -> Task<Message> {
        let save = (self.host.save_file)(
            t!("w6-app-recovery-key-save-title"),
            RECOVERY_KEY_FILE_NAME.to_owned(),
        );
        Task::perform(save, Message::RecoveryKeyPath)
    }

    /// Writes the recovery key to `path` on the blocking pool. The answer comes back as
    /// [`Message::RecoveryKeySaved`], without the key. Nothing is written without a key.
    pub(super) fn write_recovery_key(&self, path: PathBuf) -> Task<Message> {
        let Some(key) = self.verification.recovery_key().map(str::to_owned) else {
            return Task::none();
        };
        // Owner-only on Unix: the key unlocks the account's encrypted history.
        let write = self.host.write_private_file.clone();
        let job = tokio::task::spawn_blocking(move || write(&path, key.as_bytes()).is_ok());
        Task::perform(
            async move { job.await.unwrap_or(false) },
            Message::RecoveryKeySaved,
        )
    }
}
