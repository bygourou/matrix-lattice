use super::*;

/// The core of an account and the receiver subscribed at startup, as subscription inputs. Their
/// identity is the account: each account has its own pair.
#[derive(Clone)]
pub(super) struct CoreSource {
    pub(super) key: AccountKey,
    pub(super) core: CoreHandle,
    pub(super) early: EarlyEvents,
}

impl Hash for CoreSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "lattice-core".hash(state);
        self.key.hash(state);
    }
}

/// The core of an account as the input of its room list subscription. Its identity is the
/// account and its session generation: a login, restore or logout rebuilds the stream for the
/// new client instead of keeping the producer of the old session.
#[derive(Clone)]
pub(super) struct RoomListSource {
    pub(super) key: AccountKey,
    pub(super) core: CoreHandle,
    pub(super) session_generation: u64,
}

impl Hash for RoomListSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "lattice-room-list".hash(state);
        self.key.hash(state);
        self.session_generation.hash(state);
    }
}

/// Builder for the room list subscription (`run_with` needs a fn taking the data).
pub(super) fn room_list_sub(source: &RoomListSource) -> impl Stream<Item = Message> + use<> {
    let key = source.key;
    source
        .core
        .subscribe_list::<RoomSummary>(ListKey::RoomList)
        .map(move |diff| Message::RoomListDiff(key, diff))
}

/// The active account's core as the input of the space list subscription. Its identity is the
/// account: a switch restarts it.
#[derive(Clone)]
pub(super) struct SpacesSource {
    pub(super) key: AccountKey,
    pub(super) core: CoreHandle,
}

impl Hash for SpacesSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "lattice-spaces".hash(state);
        self.key.hash(state);
    }
}

/// Builder for the space list subscription (`run_with` needs a fn taking the data).
pub(super) fn spaces_sub(source: &SpacesSource) -> impl Stream<Item = Message> + use<> {
    source
        .core
        .subscribe_list::<SpaceSummary>(ListKey::Spaces)
        .map(Message::SpacesDiff)
}

/// The active account's core as the input of the scheduled messages subscription. Its identity is
/// the account: a switch restarts it, and the new list replaces the old one.
#[derive(Clone)]
pub(super) struct ScheduledSource {
    pub(super) key: AccountKey,
    pub(super) core: CoreHandle,
}

/// The active account's core as the input of the unread threads subscription. Its identity is the
/// account: a switch restarts it.
#[derive(Clone)]
pub(super) struct UnreadThreadsSource {
    pub(super) key: AccountKey,
    pub(super) core: CoreHandle,
}

impl Hash for ScheduledSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "lattice-scheduled".hash(state);
        self.key.hash(state);
    }
}

impl Hash for UnreadThreadsSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "lattice-unread-threads".hash(state);
        self.key.hash(state);
    }
}

/// Builder for the scheduled messages subscription (`run_with` needs a fn taking the data).
pub(super) fn scheduled_sub(source: &ScheduledSource) -> impl Stream<Item = Message> + use<> {
    source
        .core
        .subscribe_list::<core_api::ScheduledMessage>(ListKey::Scheduled)
        .map(Message::ScheduledDiff)
}
/// Builder for the unread threads subscription (`run_with` needs a fn taking the data).
pub(super) fn unread_threads_sub(
    source: &UnreadThreadsSource,
) -> impl Stream<Item = Message> + use<> {
    source
        .core
        .subscribe_list::<UnreadThreadRoom>(ListKey::UnreadThreads)
        .map(Message::UnreadThreadsDiff)
}

/// The active account's core and the explored space as the input of the hierarchy subscription.
/// Its identity is the account, the space and the generation of its hierarchy: exploring another
/// space switches the stream, and a refresh of the hierarchy restarts it.
#[derive(Clone)]
pub(super) struct SpaceChildrenSource {
    pub(super) key: AccountKey,
    pub(super) core: CoreHandle,
    pub(super) space: RoomId,
    pub(super) generation: u64,
}

impl Hash for SpaceChildrenSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "lattice-space-children".hash(state);
        self.key.hash(state);
        self.space.hash(state);
        self.generation.hash(state);
    }
}

/// Builder for the hierarchy subscription (`run_with` needs a fn taking the data).
pub(super) fn space_children_sub(
    source: &SpaceChildrenSource,
) -> impl Stream<Item = Message> + use<> {
    let space = source.space.clone();
    source
        .core
        .subscribe_list::<SpaceChild>(ListKey::SpaceChildren(space.clone()))
        .map(move |diff| Message::SpaceChildrenDiff(space.clone(), diff))
}

/// The core handle and the open room as the input of the timeline subscription. Its identity
/// is the room: switching rooms switches the stream.
#[derive(Clone)]
pub(super) struct TimelineSource {
    pub(super) key: AccountKey,
    pub(super) core: CoreHandle,
    pub(super) room: RoomId,
}

impl Hash for TimelineSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "lattice-timeline".hash(state);
        self.key.hash(state);
        self.room.hash(state);
    }
}

/// The most timeline diffs handled as one batch.
const TIMELINE_BATCH: usize = 64;

/// Builder for the timeline subscription (`run_with` needs a fn taking the data).
pub(super) fn timeline_sub(source: &TimelineSource) -> impl Stream<Item = Message> + use<> {
    let room = source.room.clone();
    source
        .core
        .subscribe_list::<TimelineItem>(ListKey::Timeline(source.room.clone()))
        // The diffs that are already waiting (a backfill page) are handled as one batch.
        .ready_chunks(TIMELINE_BATCH)
        .map(move |mut diffs| {
            if diffs.len() == 1 {
                Message::TimelineDiff(room.clone(), diffs.remove(0))
            } else {
                Message::TimelineDiffs(room.clone(), diffs)
            }
        })
}

/// The core handle and the open room as the input of the member list subscription (the people
/// list and the composer's autocomplete). Its identity is the room.
#[derive(Clone)]
pub(super) struct MembersSource(pub(super) TimelineSource);

impl Hash for MembersSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "lattice-members".hash(state);
        self.0.key.hash(state);
        self.0.room.hash(state);
    }
}

/// Builder for the member list subscription (`run_with` needs a fn taking the data).
pub(super) fn members_sub(source: &MembersSource) -> impl Stream<Item = Message> + use<> {
    let room = source.0.room.clone();
    source
        .0
        .core
        .subscribe_list::<Member>(ListKey::Members(room.clone()))
        .map(move |diff| Message::MembersDiff(room.clone(), diff))
}

/// The core handle and the open thread as the input of the thread subscription. Its identity is
/// the room and the root: opening another thread switches the stream.
#[derive(Clone)]
pub(super) struct ThreadSource {
    pub(super) key: AccountKey,
    pub(super) core: CoreHandle,
    pub(super) room: RoomId,
    pub(super) root: EventId,
}

impl Hash for ThreadSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "lattice-thread".hash(state);
        self.key.hash(state);
        self.room.hash(state);
        self.root.hash(state);
    }
}

/// Builder for the thread subscription (`run_with` needs a fn taking the data).
pub(super) fn thread_sub(source: &ThreadSource) -> impl Stream<Item = Message> + use<> {
    let room = source.room.clone();
    let root = source.root.clone();
    source
        .core
        .subscribe_list::<TimelineItem>(ListKey::Thread {
            room: source.room.clone(),
            root: source.root.clone(),
        })
        .map(move |diff| Message::ThreadDiff(room.clone(), root.clone(), diff))
}

/// Maps a message of the thread's composer to its own variant, so the app can tell it from the
/// composer of the main timeline.
pub(super) fn thread_composer_message(message: screens::composer::Message) -> Message {
    match Message::from(message) {
        Message::Composer(message) => Message::ThreadComposer(message),
        other => other,
    }
}

/// The name of a file for the user: its last path component.
pub(super) fn file_label(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// The global keyboard shortcuts, from the keymap (see `keymap::action_for`). Subscribed only
/// while no overlay and no help dialog is open. The status is only checked for the end-of-timeline
/// key: a focused composer keeps Ctrl+End to move its cursor.
pub(super) fn global_shortcut(
    event: iced::Event,
    status: iced::event::Status,
    window: iced::window::Id,
) -> Option<Message> {
    unread_shortcut(event.clone(), status, window)
        .or_else(|| history_button(&event))
        .or_else(|| keymap_shortcut(event, status))
}

/// The shortcuts of the keymap that act on the app, mapped to the message of their target. The
/// quick switcher is Ctrl+K here, where Element filters the room list with it.
pub(super) fn keymap_shortcut(event: iced::Event, status: iced::event::Status) -> Option<Message> {
    let iced::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) = event else {
        return None;
    };
    match keymap::action_for(&key, modifiers)? {
        Action::FilterRooms => Some(Message::OpenQuickSwitcher),
        Action::SearchInRoom => Some(Message::SearchShortcut),
        Action::ToggleRoomSidePanel => {
            Some(Message::Shell(screens::shell::Message::ToggleRightPanel))
        }
        Action::ShowKeyboardSettings => Some(Message::Shell(
            screens::shell::Message::OpenSettingsAt(screens::user_settings::Section::Keyboard),
        )),
        Action::PreviousVisitedRoomOrSpace => Some(Message::History(super::history::NavStep::Back)),
        Action::NextVisitedRoomOrSpace => Some(Message::History(super::history::NavStep::Forward)),
        Action::UploadFile => Some(Message::Composer(screens::composer::Message::PickFiles)),
        Action::JumpToLatestMessage if status == iced::event::Status::Ignored => {
            Some(Message::Room(screens::room::Message::JumpToPresent))
        }
        _ => None,
    }
}

/// The back and forward buttons of the mouse: a step in the history of visited rooms.
pub(super) fn history_button(event: &iced::Event) -> Option<Message> {
    match event {
        iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Back)) => {
            Some(Message::History(super::history::NavStep::Back))
        }
        iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Forward)) => {
            Some(Message::History(super::history::NavStep::Forward))
        }
        _ => None,
    }
}

/// The user input that counts as activity for the presence: a key press, a mouse button press, a
/// wheel scroll, or the window gaining focus. Mouse moves do not count: each one would rebuild the
/// view. The status is not checked: input a widget captured is still input.
pub(super) fn user_activity(
    event: iced::Event,
    _status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    match event {
        // Keys and buttons go to the focused window only: they prove its focus.
        iced::Event::Keyboard(keyboard::Event::KeyPressed { .. })
        | iced::Event::Mouse(iced::mouse::Event::ButtonPressed(_)) => Some(Message::WindowInput),
        // A wheel scroll can reach the window under the pointer without focus: it proves nothing.
        iced::Event::Mouse(iced::mouse::Event::WheelScrolled { .. })
        | iced::Event::Window(window::Event::Focused) => Some(Message::UserActivity),
        _ => None,
    }
}

/// The quit shortcut: Ctrl+Q (Cmd+Q on macOS) quits on every screen, as in Element. It fires
/// even when a widget captured the key, so it works from the composer.
pub(super) fn quit_shortcut(
    event: iced::Event,
    _status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Character(key),
            modifiers,
            ..
        }) if modifiers.command() && !modifiers.shift() && key.eq_ignore_ascii_case("q") => {
            Some(Message::Host(HostEvent::Quit))
        }
        _ => None,
    }
}

/// The unread room and folder shortcuts. Alt+PageDown and Alt+PageUp go through the folders of the
/// room list. Alt+Shift+Down opens the next room with unread messages, Alt+Shift+Up
/// the previous one. The open dialog is checked by the app. It fires even when a widget captured
/// the key: the composer has the focus most of the time, and Element's shortcut works from it.
pub(super) fn unread_shortcut(
    event: iced::Event,
    _status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => {
            match keymap::action_for(&key, modifiers)? {
                Action::SelectNextUnreadRoom => Some(Message::UnreadRoom(true)),
                Action::SelectPrevUnreadRoom => Some(Message::UnreadRoom(false)),
                Action::NextFolder => Some(Message::StepFolder(true)),
                Action::PrevFolder => Some(Message::StepFolder(false)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The Escape key: closes the open dialog, else the search, else the create-space form (see
/// `Message::Escape`). Every press maps to a message; whether a widget captured it travels with it.
pub(super) fn escape_shortcut(
    event: iced::Event,
    status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. })
            if keymap::action_for(&key, modifiers) == Some(Action::Escape) =>
        {
            Some(Message::Escape {
                captured: status == iced::event::Status::Captured,
            })
        }
        _ => None,
    }
}

/// The Tab key (Shift+Tab backwards) when no widget used it: the focus moves between the fields
/// (D24: buttons take no focus in iced 0.14, so only the fields and the other focusable widgets
/// are reached). A widget that uses Tab (the composer, with an autocomplete row) captures it.
pub(super) fn focus_shortcut(
    event: iced::Event,
    status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(Named::Tab),
            modifiers,
            ..
        }) if status == iced::event::Status::Ignored
            && !modifiers.command()
            && !modifiers.alt() =>
        {
            Some(Message::FocusCycle {
                backward: modifiers.shift(),
            })
        }
        _ => None,
    }
}

/// The keys that scroll the command help dialog (see `screens::message_dialogs::help`). Only
/// subscribed while it is open. The press is taken whatever the widgets did with it: the list
/// must scroll while the composer keeps the focus.
pub(super) fn help_shortcut(
    event: iced::Event,
    _status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(key),
            modifiers,
            ..
        }) if modifiers.is_empty() => {
            screens::message_dialogs::help::scroll_for(key).map(Message::HelpScroll)
        }
        _ => None,
    }
}

/// Builder for the event subscription (`run_with` needs a fn taking the data).
pub(super) fn core_events_sub(source: &CoreSource) -> impl Stream<Item = Message> + use<> {
    core_events(source.key, source.core.clone(), source.early.clone())
}

/// Builder for the stop subscription (`run_with` needs a fn taking the data).
pub(super) fn core_stopped_sub(source: &CoreSource) -> impl Stream<Item = Message> + use<> {
    core_stopped(source.key, source.core.clone())
}

/// Core events as messages. Starts from the receiver subscribed at startup (see `EarlyEvents`),
/// or subscribes now if it was already taken or its lock is poisoned. Skips lagged events
/// with a warning.
pub(super) fn core_events(
    key: AccountKey,
    core: CoreHandle,
    early: EarlyEvents,
) -> impl Stream<Item = Message> {
    let taken = match early.lock() {
        Ok(mut slot) => slot.take(),
        Err(_) => None,
    };
    let events = taken.unwrap_or_else(|| core.subscribe());
    stream::unfold(events, move |mut events| async move {
        loop {
            match events.recv().await {
                Ok(event) => return Some((Message::Core(key, event), events)),
                Err(RecvError::Lagged(skipped)) => {
                    tracing::warn!(skipped, "core events lagged, some were dropped");
                }
                // Effectively unreachable while a handle exists: the handle owns a
                // broadcast Sender, so the channel never closes. Kept for exhaustiveness.
                Err(RecvError::Closed) => return None,
            }
        }
    })
}

/// Yields one `CoreStopped` once the core has stopped, then ends.
pub(super) fn core_stopped(key: AccountKey, core: CoreHandle) -> impl Stream<Item = Message> {
    stream::once(async move {
        core.closed().await;
        Message::CoreStopped(key)
    })
}

/// The host event receiver as the input of the host subscription. Its identity is a constant.
#[derive(Clone)]
pub(super) struct HostSource(pub(super) HostEvents);

impl Hash for HostSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "lattice-host".hash(state);
    }
}

/// Builder for the host subscription (`run_with` needs a fn taking the data). Takes the receiver
/// once; a stream built later, or with no receiver, ends at once.
pub(super) fn host_sub(source: &HostSource) -> impl Stream<Item = Message> + use<> {
    let taken = source
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    stream::unfold(taken, |events| async move {
        let mut events = events?;
        let event = events.recv().await?;
        Some((Message::Host(event), Some(events)))
    })
}
