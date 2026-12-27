use super::*;

/// A filling widget for an unused slot of the shell's root stack. Fill, not a void element:
/// `Stack::push` skips void children, which would shift the slots after it.
fn unfilled<'a, M: 'a>() -> Element<'a, M> {
    iced::widget::Space::new()
        .width(iced::Length::Fill)
        .height(iced::Length::Fill)
        .into()
}

impl App {
    /// The shell with its panes, and the open dialog over it.
    pub(super) fn shell_view(&self) -> Element<'_, Message> {
        let ctx = ExtCtx::new(&self.extras);
        // The spaces come first in the space bar, the extension slots after them.
        let mut space_bar_slots = vec![self.spaces.view_bar().map(Message::Spaces)];
        space_bar_slots.extend(
            self.extensions
                .space_bar
                .views(&ctx, &SpaceBarTarget)
                .into_iter()
                .map(|slot| slot.map(Message::from)),
        );
        // The space home (or the create form) takes the room pane while a spaces page is open.
        let room = if self.search.is_open() {
            self.search.view().map(Message::Search)
        } else if self.spaces.main_page_open() {
            self.spaces.view_explore().map(Message::Spaces)
        } else {
            self.room.view(
                &self.extensions,
                &ctx,
                self.composer
                    .view(&self.extensions, &ctx)
                    .map(Message::from),
                self.timeline_popup_open(),
                self.open_call_view(),
            )
        };
        // The user menu: our name and avatar, the accounts, then the extension items after the
        // built-in ones and the extension badges over the avatar.
        let (user_id, name, avatar, extra_items, badges) = match self.own_user() {
            Some(user) => {
                let target = UserMenuTarget { user: user.clone() };
                (
                    user.as_str(),
                    self.own_name(),
                    self.own_avatar(),
                    self.extensions
                        .user_menu
                        .menu_items(&ctx, &target)
                        .into_iter()
                        .map(|item| item.map(screens::shell::Message::Host))
                        .collect(),
                    self.extensions
                        .user_avatar
                        .views(&ctx, &target)
                        .into_iter()
                        .map(|badge| badge.map(Message::from))
                        .collect(),
                )
            }
            None => ("", None, None, Vec::new(), Vec::new()),
        };
        let accounts = self.accounts_summary();
        let accounts_menu = screens::shell::AccountsMenu {
            list: &accounts,
            can_add: self.can_add_account(),
            blocked: self.switch_blocked(),
        };
        let user_menu =
            self.shell
                .user_menu(user_id, name, avatar, accounts_menu, extra_items, badges);
        let panes = screens::shell::Panes {
            space_bar_slots,
            user_menu,
            room_list: self
                .room_list
                .view(&self.extensions, &ctx, self.room_list_title())
                .map(Message::from),
            tabs: self.tab_strip(),
            room,
            right_panel: self.shell.right_panel_shown().then(|| self.right_side()),
        };
        let base = self.without_tab_keys(self.shell.view(panes));
        // One root stack with fixed slots: a slot never disappears, so the base keeps its
        // widget tree (and the timeline its scroll offset) when a background, PiP card,
        // dialog or overlay opens or closes. Fill Space placeholders keep every slot: a void
        // child would be skipped by `Stack::push` and shift the ones after it.
        // A gradient of the Themes mod is painted behind the shell.
        let background: Element<'_, Message> = match self.extras.theme_background::<Message>() {
            Some(background) => background,
            None => unfilled(),
        };
        // The picture-in-picture card of a joined call whose room is not open: over the shell, in its
        // bottom-right corner. The full-window overlays below still cover it.
        let pip: Element<'_, Message> = match self.pip_screen() {
            Some((room, screen)) => {
                let name = self.room_name(room);
                let card = screens::call::pip::pip(screen, &name)
                    .map(|m| Message::CallView(room.clone(), m));
                iced::widget::container(card)
                    .width(iced::Length::Fill)
                    .height(iced::Length::Fill)
                    .align_x(iced::alignment::Horizontal::Right)
                    .align_y(iced::alignment::Vertical::Bottom)
                    .padding(theme::active().space.x4)
                    .into()
            }
            None => unfilled(),
        };
        // The space's leave confirmation: over the whole window, not in the 68 px rail.
        let leave: Element<'_, Message> = match self.spaces.leave_dialog() {
            Some(dialog) => modal::layer(dialog, Some(screens::spaces::Message::CancelLeave))
                .map(Message::Spaces),
            None => unfilled(),
        };
        let overlay: Element<'_, Message> = match self.overlay {
            None => unfilled(),
            // Beside the shell, which stays in view and in use.
            Some(Overlay::ThemeEditor) => match self.extras.theme_editor_view() {
                Some(panel) => iced::widget::container(panel.map(Message::Extras))
                    .width(iced::Length::Fill)
                    .height(iced::Length::Fill)
                    .align_x(iced::alignment::Horizontal::Right)
                    .into(),
                None => unfilled(),
            },
            // Full-window, on its own background.
            Some(Overlay::ImageEditor) => match self.extras.mods().image_editor.view() {
                Some(editor) => crate::widgets::input_shield::shield(
                    editor.map(|message| Message::Extras(message.into())),
                ),
                None => unfilled(),
            },
            // Full-window: the lightbox covers the shell (it draws its own background).
            Some(Overlay::Lightbox) => match &self.lightbox {
                Some(lightbox) => {
                    crate::widgets::input_shield::shield(lightbox.view().map(Message::Lightbox))
                }
                None => unfilled(),
            },
            // Full-window too: the video view draws its own scrim.
            Some(Overlay::Video) => match &self.video {
                Some(video) => {
                    crate::widgets::input_shield::shield(video.view().map(Message::Video))
                }
                None => unfilled(),
            },
            // The close X is off while the dialog works: its own button is then the way out.
            Some(Overlay::CreateRoom) => {
                let busy = self.dialogs.create_room.busy();
                let dialog = self
                    .dialogs
                    .create_room
                    .dialog(|m| Message::Dialogs(screens::dialogs::Message::CreateRoom(m)));
                modal::layer(dialog, (!busy).then_some(Message::CloseOverlay))
            }
            Some(Overlay::StartDm) => {
                let busy = self.dialogs.start_dm.busy();
                let dialog = self
                    .dialogs
                    .start_dm
                    .dialog(|m| Message::Dialogs(screens::dialogs::Message::StartDm(m)));
                modal::layer(dialog, (!busy).then_some(Message::CloseOverlay))
            }
            Some(Overlay::ExploreRooms) => {
                let busy = self.dialogs.explore_rooms.busy();
                let dialog = self
                    .dialogs
                    .explore_rooms
                    .dialog(|m| Message::Dialogs(screens::dialogs::Message::ExploreRooms(m)));
                modal::layer(dialog, (!busy).then_some(Message::CloseOverlay))
            }
            Some(Overlay::RoomPreview) => {
                let busy = self.dialogs.room_preview.busy();
                let dialog = self
                    .dialogs
                    .room_preview
                    .dialog(|m| Message::Dialogs(screens::dialogs::Message::RoomPreview(m)));
                modal::layer(dialog, (!busy).then_some(Message::CloseOverlay))
            }
            Some(Overlay::ShareRoom) => {
                let dialog = self
                    .dialogs
                    .share_room
                    .dialog(|m| Message::Dialogs(screens::dialogs::Message::ShareRoom(m)));
                modal::layer(dialog, Some(Message::CloseOverlay))
            }
            Some(Overlay::Schedule) => {
                let dialog = self
                    .dialogs
                    .schedule
                    .dialog(|m| Message::Dialogs(screens::dialogs::Message::Schedule(m)));
                modal::layer(dialog, Some(Message::CloseOverlay))
            }
            Some(Overlay::ScheduledList) => {
                let dialog = self.dialogs.scheduled_list.dialog(&self.scheduled, |m| {
                    Message::Dialogs(screens::dialogs::Message::ScheduledList(m))
                });
                modal::layer(dialog, Some(Message::CloseOverlay))
            }
            Some(Overlay::ExportChat) => {
                // Refused while the export runs: the scrim and the close button do nothing then.
                let busy = self.dialogs.export_chat.busy();
                let dialog = self
                    .dialogs
                    .export_chat
                    .dialog(|m| Message::Dialogs(screens::dialogs::Message::ExportChat(m)));
                modal::layer(dialog, (!busy).then_some(Message::CloseOverlay))
            }
            Some(Overlay::Rageshake) => {
                let dialog = self
                    .dialogs
                    .rageshake
                    .dialog(|m| Message::Dialogs(screens::dialogs::Message::Rageshake(m)));
                modal::layer(dialog, Some(Message::CloseOverlay))
            }
            Some(Overlay::Devtools) => {
                let dialog = self
                    .dialogs
                    .devtools
                    .dialog(|m| Message::Dialogs(screens::dialogs::Message::Devtools(m)));
                modal::layer(dialog, Some(Message::CloseOverlay))
            }
            Some(Overlay::Feedback) => {
                let dialog = self
                    .dialogs
                    .feedback
                    .dialog(|m| Message::Dialogs(screens::dialogs::Message::Feedback(m)));
                modal::layer(dialog, Some(Message::CloseOverlay))
            }
            Some(Overlay::InviteUnknown) => {
                let dialog = self
                    .dialogs
                    .invite_unknown
                    .dialog(|m| Message::Dialogs(screens::dialogs::Message::InviteUnknown(m)));
                modal::layer(dialog, Some(Message::CloseOverlay))
            }
            Some(Overlay::SignOut) => {
                let busy = self.dialogs.sign_out.busy();
                let dialog = self
                    .dialogs
                    .sign_out
                    .dialog(|m| Message::Dialogs(screens::dialogs::Message::SignOut(m)));
                // Refused while signing out: the scrim and the close button do nothing then.
                modal::layer(dialog, (!busy).then_some(Message::CloseOverlay))
            }
            Some(overlay) => {
                let (title, body): (String, Element<'_, Message>) = match overlay {
                    Overlay::UserSettings => (
                        t!("shell-settings"),
                        self.user_settings
                            .view(&self.extensions, &ctx)
                            .map(Message::from),
                    ),
                    Overlay::Verification => {
                        let title = self.verification.title();
                        let title = if title.is_empty() {
                            t!("shell-verify-device")
                        } else {
                            title
                        };
                        (title, self.verification.view().map(Message::Verification))
                    }
                    Overlay::QuickSwitcher => (
                        t!("w6-app-quick-switcher"),
                        self.dialogs.view().map(Message::Dialogs),
                    ),
                    // Built above: the three dialogs are their own modals.
                    Overlay::CreateRoom
                    | Overlay::StartDm
                    | Overlay::ExploreRooms
                    | Overlay::RoomPreview
                    | Overlay::ShareRoom
                    | Overlay::ExportChat
                    | Overlay::Schedule
                    | Overlay::ScheduledList
                    | Overlay::Rageshake
                    | Overlay::Devtools
                    | Overlay::Feedback
                    | Overlay::SignOut
                    | Overlay::InviteUnknown => (String::new(), iced::widget::Space::new().into()),
                    Overlay::MessageDialog => (
                        self.message_dialogs.title(),
                        self.message_dialogs.view().map(Message::MessageDialogs),
                    ),
                    Overlay::Extras => (
                        self.extras.overlay_title(),
                        self.extras.overlay_view().map(Message::Extras),
                    ),
                    // Full-window, drawn by its own arm above: it is never framed here.
                    Overlay::Lightbox => (String::new(), iced::widget::Space::new().into()),
                    Overlay::Video => (String::new(), iced::widget::Space::new().into()),
                    Overlay::ThemeEditor => (String::new(), iced::widget::Space::new().into()),
                    Overlay::ImageEditor => (String::new(), iced::widget::Space::new().into()),
                    Overlay::RoomSettings => {
                        let is_space = self.room_settings.is_space();
                        let title = self
                            .room_settings
                            .room()
                            .map(|room| {
                                // The name of an unknown room is its ID: no space title then.
                                let name = self.room_name(room);
                                let known = name != room.as_str();
                                screens::room_settings::title(&name, is_space && known)
                            })
                            .unwrap_or_default();
                        (
                            title,
                            self.room_settings
                                .view(&self.extensions, &ctx)
                                .map(Message::from),
                        )
                    }
                };
                let mut dialog = Dialog::new(title, body).close_button(true);
                match overlay {
                    Overlay::RoomSettings | Overlay::UserSettings | Overlay::Extras => {
                        let size = settings_dialog_size(self.window_size);
                        dialog = dialog.width(size.width).body_height(size.height);
                    }
                    Overlay::QuickSwitcher => {
                        dialog = dialog
                            .width(QUICK_SWITCHER_WIDTH)
                            .body_max_height(quick_switcher_body_max_height(self.window_size));
                    }
                    _ => {}
                }
                modal::layer(dialog, Some(Message::CloseOverlay))
            }
        };
        iced::widget::stack([background, base, pip, leave, overlay])
            .width(iced::Length::Fill)
            .height(iced::Length::Fill)
            .into()
    }

    /// The right pane: the open thread in place of the right panel while a thread is open.
    pub(super) fn right_side(&self) -> Element<'_, Message> {
        if self.thread.key().is_some() {
            self.thread_view()
        } else {
            self.right_panel
                .view(self.room_list.any_unread())
                .map(Message::RightPanel)
        }
    }

    /// The open thread, with the composer of its replies. Empty while no thread is open.
    pub(super) fn thread_view(&self) -> Element<'_, Message> {
        let ctx = ExtCtx::new(&self.extras);
        let composer = self
            .thread_composer
            .view(&self.extensions, &ctx)
            .map(thread_composer_message);
        self.thread
            .view(&self.extensions, &ctx, composer, self.timeline_popup_open())
    }

    /// Whether a popup of a composer is open over the timeline panes: the room's composer, or the
    /// thread composer while the thread pane is open.
    pub(super) fn timeline_popup_open(&self) -> bool {
        self.composer.popup_open()
            || (self.thread.key().is_some() && self.thread_composer.popup_open())
    }

    /// Renders the current screen, or the lock screen over it.
    pub fn view(&self) -> Element<'_, Message> {
        self.covered_view(self.screen_view())
    }

    /// The current screen.
    fn screen_view(&self) -> Element<'_, Message> {
        match self.screen {
            Screen::ServerInfo => self.server_info.view().map(Message::ServerInfo),
            Screen::Auth => self.auth.view().map(Message::Auth),
            Screen::Shell => self.shell_view(),
            Screen::RoomList => self
                .room_list
                .view(
                    &self.extensions,
                    &ExtCtx::new(&self.extras),
                    self.room_list_title(),
                )
                .map(Message::from),
            Screen::Room => {
                let ctx = ExtCtx::new(&self.extras);
                self.room.view(
                    &self.extensions,
                    &ctx,
                    self.composer
                        .view(&self.extensions, &ctx)
                        .map(Message::from),
                    self.timeline_popup_open(),
                    self.open_call_view(),
                )
            }
            Screen::Composer => self
                .composer
                .view(&self.extensions, &ExtCtx::new(&self.extras))
                .map(Message::from),
            Screen::Verification => self.verification.view().map(Message::Verification),
            Screen::RightPanel => self
                .right_panel
                .view(self.room_list.any_unread())
                .map(Message::RightPanel),
            Screen::Thread => self.thread_view(),
            Screen::Spaces => self.spaces.view().map(Message::Spaces),
            Screen::Dialogs => self.dialogs.view().map(Message::Dialogs),
            Screen::RoomSettings => {
                let ctx = ExtCtx::new(&self.extras);
                self.room_settings
                    .view(&self.extensions, &ctx)
                    .map(Message::from)
            }
            Screen::UserSettings => {
                let ctx = ExtCtx::new(&self.extras);
                self.user_settings
                    .view(&self.extensions, &ctx)
                    .map(Message::from)
            }
            Screen::Search => self.search.view().map(Message::Search),
            Screen::Misc => self.misc.view().map(Message::Misc),
            Screen::Call => self.call.view().map(Message::Call),
            Screen::Extras => self.extras.view().map(Message::Extras),
        }
    }

    /// Whether the shell base's keyboard shortcuts and focus moves are live: no overlay,
    /// help dialog or modal leave confirmation owns the keys. Escape keeps its own subscription
    /// so an overlay still closes.
    pub(super) fn base_shortcuts_active(&self) -> bool {
        self.overlay.is_none()
            && !self.message_dialogs.help_is_open()
            && self.spaces.leave_dialog().is_none()
    }

    /// Host events and window events, then core events and core shutdown when there is a core.
    pub fn subscription(&self) -> Subscription<Message> {
        let mut subs = vec![
            Subscription::run_with(HostSource(self.host_events.clone()), host_sub),
            window::events().map(|(id, event)| Message::WindowEvent(id, event)),
        ];
        subs.push(theme::system_theme_changes().map(Message::SystemTheme));
        subs.push(iced::event::listen_with(quit_shortcut));
        subs.push(self.lock_subscription());
        // Each account's core events, its stop and its room list: one set per slot.
        for (&key, slot) in &self.accounts.slots {
            let Some(core) = &slot.core else {
                continue;
            };
            let source = CoreSource {
                key,
                core: core.clone(),
                early: slot.early_events.clone(),
            };
            subs.push(Subscription::run_with(source.clone(), core_events_sub));
            subs.push(Subscription::run_with(source, core_stopped_sub));
            let rooms = RoomListSource {
                key,
                core: core.clone(),
                session_generation: slot.session_generation,
            };
            subs.push(Subscription::run_with(rooms, room_list_sub));
        }
        // The screens below follow the active account only.
        let Some((key, core)) = self.accounts.active.zip(
            self.accounts
                .active_slot()
                .and_then(|slot| slot.core.clone()),
        ) else {
            return Subscription::batch(subs);
        };
        if self.screen == Screen::Shell {
            // The input of the user, and what moves on the screens: off behind the app lock.
            if !self.lock.covers() {
                self.push_user_subscriptions(&mut subs);
            }
            // Saves the note being written.
            subs.push(self.right_panel.subscription().map(Message::RightPanel));
            subs.push(iced::time::every(PRESENCE_TICK).map(|_| Message::PresenceTick));
            // The position beacons run only while the user shares a live location.
            if self.live_shares.is_active() {
                subs.push(
                    iced::time::every(screens::room::live_share::BEACON_INTERVAL)
                        .map(|_| Message::BeaconTick),
                );
            }
            if self.update.is_some() {
                subs.push(iced::time::every(UPDATE_INTERVAL).map(|_| Message::UpdateTick));
            }
            // The bar and the playing tile move only while a recording or a playback runs.
            if self.recording.is_some() || self.playback.is_some() || self.sound_playback.is_some()
            {
                subs.push(iced::time::every(VOICE_TICK).map(|_| Message::AudioTick));
            }
            if let Some(room) = self.room.timeline_room() {
                let source = TimelineSource {
                    key,
                    core: core.clone(),
                    room: room.clone(),
                };
                subs.push(Subscription::run_with(source.clone(), timeline_sub));
                subs.push(Subscription::run_with(MembersSource(source), members_sub));
            }
            // Frames run for a call and for a lobby whose camera preview is on (see `wants_frames`).
            if self.call_screens.values().any(CallScreen::wants_frames) {
                subs.push(Subscription::run_with(
                    FramesSource {
                        key,
                        core: core.clone(),
                    },
                    frames_sub,
                ));
            }
            subs.push(Subscription::run_with(
                SpacesSource {
                    key,
                    core: core.clone(),
                },
                spaces_sub,
            ));
            subs.push(Subscription::run_with(
                ScheduledSource {
                    key,
                    core: core.clone(),
                },
                scheduled_sub,
            ));
            subs.push(Subscription::run_with(
                UnreadThreadsSource {
                    key,
                    core: core.clone(),
                },
                unread_threads_sub,
            ));
            if let Some((space, generation)) = self.spaces.explored_key() {
                let source = SpaceChildrenSource {
                    key,
                    core: core.clone(),
                    space: space.clone(),
                    generation,
                };
                subs.push(Subscription::run_with(source, space_children_sub));
            }
            if let Some((room, root)) = self.thread.key() {
                let source = ThreadSource {
                    key,
                    core: core.clone(),
                    room: room.clone(),
                    root: root.clone(),
                };
                subs.push(Subscription::run_with(source, thread_sub));
                if !self.lock.covers() {
                    subs.push(
                        self.thread_composer
                            .subscription()
                            .map(Message::ThreadComposer),
                    );
                }
            }
        }
        Subscription::batch(subs)
    }

    /// The subscriptions of the shell that follow the user: the shortcuts, the keys of the open
    /// dialogs, and the timers of what the screens show.
    fn push_user_subscriptions(&self, subs: &mut Vec<Subscription<Message>>) {
        subs.push(self.shell.subscription().map(Message::from));
        subs.push(self.room_list.subscription().map(Message::from));
        subs.push(self.room.subscription().map(Message::Room));
        // A room counts as looked at only in a window that has the focus.
        if self.window_focused {
            subs.push(self.room.glance_end().map(Message::Room));
        }
        subs.push(self.thread.subscription().map(Message::Thread));
        subs.push(self.composer.subscription().map(Message::Composer));
        // The GIF picker is a popover of the composer, not an overlay: its frame clock runs
        // whatever the overlay.
        subs.push(self.extras.subscription().map(Message::Extras));
        subs.push(self.search.subscription().map(Message::Search));
        // The base shortcuts and focus moves stop while an overlay, the help dialog or a
        // modal leave confirmation owns the keys.
        if self.base_shortcuts_active() {
            subs.push(iced::event::listen_with(global_shortcut));
            if self.tabs_on() {
                subs.push(iced::event::listen_with(tabs::tab_shortcut));
            }
            subs.push(iced::event::listen_with(focus_shortcut));
        }
        if matches!(
            self.overlay,
            Some(Overlay::ThemeEditor | Overlay::ImageEditor | Overlay::UserSettings)
        ) {
            subs.push(iced::event::listen_with(focus_shortcut));
        }
        if self.overlay == Some(Overlay::ImageEditor) {
            subs.push(
                iced::event::listen_with(screens::extras::mods::image_editor::key_shortcut)
                    .map(|message| Message::Extras(message.into())),
            );
        }
        subs.push(iced::event::listen_with(user_activity));
        // The quick switcher and the developer tools take Escape from their own subscriptions:
        // while they are open, the press must not reach the app too, or it would also close
        // the dialog after the screen went back.
        if !matches!(
            self.overlay,
            Some(Overlay::QuickSwitcher | Overlay::Devtools)
        ) {
            subs.push(iced::event::listen_with(escape_shortcut));
        }
        if self.overlay == Some(Overlay::Devtools) {
            subs.push(
                self.dialogs
                    .devtools
                    .subscription()
                    .map(|m| Message::Dialogs(screens::dialogs::Message::Devtools(m))),
            );
        }
        if self.message_dialogs.help_is_open() {
            subs.push(iced::event::listen_with(help_shortcut));
        }
        if self.overlay == Some(Overlay::Lightbox) {
            subs.push(iced::event::listen_with(lightbox::key_shortcut).map(Message::Lightbox));
            // The frames drive an animation only while it moves: a still picture is drawn once.
            if self.lightbox.as_ref().is_some_and(Lightbox::is_animated) {
                subs.push(
                    window::frames().map(|now| Message::Lightbox(lightbox::Message::Tick(now))),
                );
            }
        }
        // The video ticks while it plays, and for a moment after it is ready or sought.
        if self.overlay == Some(Overlay::Video)
            && self.video.as_ref().is_some_and(VideoView::needs_tick)
        {
            subs.push(iced::time::every(VIDEO_TICK).map(|_| Message::VideoTick));
        }
        subs.push(
            self.dialogs
                .quick_switcher
                .subscription()
                .map(|m| Message::Dialogs(screens::dialogs::Message::QuickSwitcher(m))),
        );
        subs.push(
            self.dialogs
                .create_room
                .subscription()
                .map(|m| Message::Dialogs(screens::dialogs::Message::CreateRoom(m))),
        );
        subs.push(
            self.dialogs
                .start_dm
                .subscription()
                .map(|m| Message::Dialogs(screens::dialogs::Message::StartDm(m))),
        );
        subs.push(
            self.dialogs
                .explore_rooms
                .subscription()
                .map(|m| Message::Dialogs(screens::dialogs::Message::ExploreRooms(m))),
        );
    }

    /// The window title.
    pub fn title(&self) -> String {
        brand::APP_NAME.to_owned()
    }
}
