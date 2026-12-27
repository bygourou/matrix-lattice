//! The room tabs (17.13): the rooms open in the strip above the room, one list per account.
//!
//! There is one room screen: a tab is only a room and what to put back when it is shown again (the
//! reading position, the reply or the edit in progress, the open thread, the back/forward
//! history). Every open ends in [`App::show_room`], which gives the room to a tab: the one it is
//! in already, else the one shown, whose room it replaces. A room is in one tab at most, so two
//! tabs never share a draft.
//!
//! [`App::sync_tabs`] runs in each flush. It follows the feature, reads the stored tabs, comes back
//! to the last one, replaces a tab whose room was closed, and stores what changed. While the feature
//! is off there are no tabs at all.

use core_api::extras::{
    ExtrasEvt, FeatureId, ModEvt, RoomTabsCmd, RoomTabsEvt, SavedTabs, TABS_MAX, TabName, TabRoom,
};

use super::history::NavHistory;
use super::*;
use crate::screens::tab_strip;
use crate::widgets::composer::{EditTicket, MAX_TOTAL_BYTES};

/// The memory the files of the messages being written may hold in the tabs not shown, in bytes, over
/// all the accounts: as much as the files of one message. Past it, a tab left keeps only what the
/// stored draft does, and an edited picture that ends up too big is a failed edit. The files of the
/// messages sent and not out yet, or given back by one that failed, are not counted: they go soon.
const PARKED_FILES_MAX: usize = MAX_TOTAL_BYTES;

/// How long after a failure the tabs are stored again, at the next update of the app.
const SAVE_RETRY: Duration = Duration::from_secs(5);

/// The open tabs of an account.
#[derive(Default)]
pub(super) struct Tabs {
    /// From left to right.
    list: Vec<Tab>,
    /// The tab whose room is shown. `None` while no room is.
    shown: Option<usize>,
    /// The tab to come back to: the one shown when the app closed, or when the account was left.
    back_to: Option<RoomId>,
    stored: Stored,
    /// The tabs as they were last read or stored.
    saved: SavedTabs,
    /// The last request that stores them.
    saving: Option<RequestId>,
    /// They could not be stored: tried again from then on.
    retry_at: Option<Instant>,
    /// A tab went with something the stored draft does not hold: the user is to be told.
    lost: bool,
}

/// Where the read of the stored tabs is.
#[derive(Default, PartialEq, Eq)]
enum Stored {
    /// To ask: the account was just shown, or the feature just turned on.
    #[default]
    Unread,
    Asked(RequestId),
    Read,
}

struct Tab {
    /// The room and what the strip shows of it.
    info: TabRoom,
    /// Its own back/forward history, as in a browser.
    history: NavHistory,
    /// What to put back when the tab is shown again.
    parked: Parked,
}

/// What a tab keeps of its room while another one is shown.
#[derive(Default)]
struct Parked {
    position: Option<screens::room::Position>,
    composer: Option<screens::composer::Parked>,
    /// The open thread, with the reply or the edit of its composer.
    thread: Option<(EventId, Option<screens::composer::Parked>)>,
}

impl Parked {
    /// What was being written in the room and in its thread.
    fn composers(&mut self) -> impl Iterator<Item = &mut screens::composer::Parked> {
        let thread = self.thread.iter_mut();
        let thread = thread.filter_map(|(_, composer)| composer.as_mut());
        self.composer.iter_mut().chain(thread)
    }

    /// Whether dropping this loses something the stored drafts do not hold.
    fn loses_work(&mut self) -> bool {
        self.composers().any(|parked| parked.loses_work())
    }
}

impl Tab {
    fn new(info: TabRoom) -> Self {
        Self {
            info,
            history: NavHistory::default(),
            parked: Parked::default(),
        }
    }
}

impl Tabs {
    fn index_of(&self, room: &RoomId) -> Option<usize> {
        self.list.iter().position(|tab| &tab.info.room == room)
    }

    /// What the tab of `room` shows.
    #[cfg(test)]
    pub(super) fn info(&self, room: &RoomId) -> Option<&TabRoom> {
        self.index_of(room).map(|index| &self.list[index].info)
    }

    /// The history of the tab shown.
    pub(super) fn history(&self) -> Option<&NavHistory> {
        self.list.get(self.shown?).map(|tab| &tab.history)
    }

    /// The history of the tab shown, for writing.
    pub(super) fn history_mut(&mut self) -> Option<&mut NavHistory> {
        self.list.get_mut(self.shown?).map(|tab| &mut tab.history)
    }

    /// Ends the wait before the tabs are stored again.
    #[cfg(test)]
    pub(super) fn retry_now(&mut self) {
        self.retry_at = self.retry_at.map(|_| Instant::now());
    }

    /// The memory held by the files the tabs keep.
    pub(super) fn parked_bytes(&mut self) -> usize {
        self.list
            .iter_mut()
            .flat_map(|tab| tab.parked.composers())
            .fold(0usize, |sum, parked| sum.saturating_add(parked.bytes()))
    }

    /// Gives `info`'s room, now shown, to a tab. Returns whether it was in a tab already.
    fn place(&mut self, info: TabRoom) -> bool {
        self.back_to = None;
        if let Some(index) = self.index_of(&info.room) {
            self.shown = Some(index);
            return true;
        }
        // Without a tab shown the room gets its own, or the last one when there are too many.
        let full = self.list.len() >= TABS_MAX;
        match self.shown.or(full.then(|| self.list.len() - 1)) {
            Some(index) => {
                self.shown = Some(index);
                if let Some(tab) = self.list.get_mut(index) {
                    tab.info = info;
                    self.lost |= std::mem::take(&mut tab.parked).loses_work();
                }
            }
            None => {
                self.list.push(Tab::new(info));
                self.shown = Some(self.list.len() - 1);
            }
        }
        false
    }

    /// Removes a tab. The one shown stays shown, unless it is the one removed.
    fn remove(&mut self, index: usize) {
        self.lost |= self.list.remove(index).parked.loses_work();
        self.shown = match self.shown {
            Some(shown) if shown == index => None,
            Some(shown) if shown > index => Some(shown - 1),
            shown => shown,
        };
    }

    /// Removes the tabs of the rooms the user is no longer in, but the one shown: its screen says
    /// what happened.
    fn drop_gone(&mut self) {
        while let Some(index) = (0..self.list.len())
            .find(|index| Some(*index) != self.shown && self.list[*index].info.gone)
        {
            self.remove(index);
        }
    }

    /// The tabs as they are stored.
    pub(super) fn to_save(&self) -> SavedTabs {
        SavedTabs {
            rooms: self.list.iter().map(|tab| tab.info.room.clone()).collect(),
            active: match self.shown {
                Some(shown) => self.list.get(shown).map(|tab| tab.info.room.clone()),
                None => self.back_to.clone(),
            },
        }
    }
}

/// What the tab of a room shows, from the summary of the room.
fn info_of(room: &RoomSummary) -> TabRoom {
    TabRoom {
        room: room.id.clone(),
        name: TabName(room.name.clone()),
        avatar: room.avatar.clone(),
        unread_count: room.unread_count,
        highlight_count: room.highlight_count,
        marked_unread: room.marked_unread,
        gone: false,
    }
}

/// What the tab of a room shows before anything is known of it.
fn unknown(room: RoomId) -> TabRoom {
    TabRoom {
        room,
        name: TabName::default(),
        avatar: None,
        unread_count: 0,
        highlight_count: 0,
        marked_unread: false,
        gone: false,
    }
}

/// The tab shortcut `event` is, if it is one: Ctrl+Tab, Ctrl+Shift+Tab, Ctrl+W, Ctrl+1 to Ctrl+9.
/// Holding Ctrl+W closes one tab, not all of them.
fn shortcut(event: &iced::Event) -> Option<tab_strip::Message> {
    let iced::Event::Keyboard(keyboard::Event::KeyPressed {
        key,
        physical_key,
        modifiers,
        repeat,
        ..
    }) = event
    else {
        return None;
    };
    if let Some(digit) = keymap::tab_digit(key, *physical_key, *modifiers) {
        return Some(tab_strip::Message::Nth(digit));
    }
    match keymap::action_for(key, *modifiers)? {
        Action::NextTab => Some(tab_strip::Message::Step(true)),
        Action::PrevTab => Some(tab_strip::Message::Step(false)),
        Action::CloseTab if !repeat => Some(tab_strip::Message::CloseShown),
        _ => None,
    }
}

/// The tab shortcuts, whatever has the focus: they work from the composer.
pub(super) fn tab_shortcut(
    event: iced::Event,
    _status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    shortcut(&event).map(Message::Tabs)
}

/// Whether `event` is a tab shortcut, which the text fields must not type.
fn is_shortcut(event: &iced::Event) -> bool {
    shortcut(event).is_some()
}

impl App {
    /// Whether the Room tabs mod is on.
    pub(super) fn tabs_on(&self) -> bool {
        self.extras.is_enabled(FeatureId::RoomTabs)
    }

    /// The strip of the open rooms, `None` while the mod is off. No tab is marked as shown while the home of
    /// a space takes the place of the room.
    pub(super) fn tab_strip(&self) -> Option<Element<'_, Message>> {
        if !self.tabs_on() {
            return None;
        }
        let tabs = self.tabs.get(&self.shown_key());
        let list = tabs.iter().flat_map(|tabs| &tabs.list).map(|tab| {
            let name = tab.info.name.0.as_str();
            tab_strip::Tab {
                room: &tab.info.room,
                name: (!name.is_empty()).then_some(name),
                avatar: tab.info.avatar.as_ref(),
                unread: tab.info.unread_count,
                highlights: tab.info.highlight_count,
                marked_unread: tab.info.marked_unread,
            }
        });
        let shown = tabs
            .and_then(|tabs| tabs.shown)
            .filter(|_| !self.spaces.main_page_open());
        Some(tab_strip::view(list.collect(), shown).map(Message::Tabs))
    }

    /// Keeps the tab shortcuts from the text fields of `base`, which would type the digits.
    pub(super) fn without_tab_keys<'a>(&self, base: Element<'a, Message>) -> Element<'a, Message> {
        if self.tabs_on() && self.base_shortcuts_active() {
            crate::widgets::input_shield::withhold(base, is_shortcut)
        } else {
            base
        }
    }

    /// Opens `room` in the room pane: every open ends here. The view that leaves is kept in its tab,
    /// and the one of a room that has a tab comes back.
    pub(super) fn show_room(&mut self, room: &RoomSummary) {
        // However the room was chosen (list, switcher, notification, link), it replaces the
        // space home in the room pane.
        self.close_explore();
        // The GIF picker is a popover of the composer of the room it was opened in: it closes
        // with that room, so that an invisible picker does not take the Escape of the new one.
        self.extras.close_gif_picker();
        let moves = self.room.current() != Some(&room.id);
        // Without a tab of its own the room replaces the one shown, which keeps nothing.
        if moves && self.tab_waits(&room.id) {
            self.park_tab();
        }
        self.room.open(room.clone());
        // The search looks in the room it was opened in: another room closes it.
        self.search.close();
        self.record_viewed(room);
        self.record_switcher_opening(room);
        if moves && self.show_in_tab(info_of(room)) {
            // Nothing new was visited: the tab was on this room.
            self.nav_event = None;
            self.nav_replay = None;
        } else {
            self.record_history(&room.id, None);
        }
    }

    /// Gives the room just opened to a tab, and puts back its reading position. Returns whether the
    /// history of the tab already is at this room, with no event to add. Does nothing without tabs.
    fn show_in_tab(&mut self, info: TabRoom) -> bool {
        let key = self.shown_key();
        let Some(tabs) = self
            .tabs
            .get_mut(&key)
            .filter(|tabs| tabs.stored == Stored::Read)
        else {
            return false;
        };
        let room = info.room.clone();
        let had_tab = tabs.place(info);
        tabs.drop_gone();
        let Some(tab) = tabs.shown.and_then(|index| tabs.list.get_mut(index)) else {
            return false;
        };
        if !had_tab {
            return false;
        }
        self.room.resume(&mut tab.parked.position);
        // The list of its threads is what was asked for.
        if self.pending_threads.as_ref() == Some(&room)
            && let Some((_, Some(composer))) = tab.parked.thread.take()
        {
            tabs.lost |= composer.loses_work();
        }
        let at_event = self.nav_event.as_ref().is_some_and(|(of, _)| *of == room);
        !at_event
            && tab
                .history
                .current()
                .is_some_and(|entry| entry.room == room)
    }

    /// Whether `room` has a tab, shown or not.
    fn tab_waits(&self, room: &RoomId) -> bool {
        let tabs = self.tabs.get(&self.shown_key());
        tabs.is_some_and(|tabs| tabs.index_of(room).is_some())
    }

    /// Keeps what the tab shown must find again. Called before another one takes its place.
    fn park_tab(&mut self) {
        let key = self.shown_key();
        let held = self.tabs.values_mut().map(Tabs::parked_bytes);
        let held = held.fold(0usize, usize::saturating_add);
        let room_for = PARKED_FILES_MAX.saturating_sub(held);
        let Some(tab) = self
            .tabs
            .get_mut(&key)
            .and_then(|tabs| tabs.list.get_mut(tabs.shown?))
        else {
            return;
        };
        let room = &tab.info.room;
        if self.room.current() != Some(room) {
            return;
        }
        tab.parked.position = self.room.position();
        // Shown and left in the same update: the composer did not follow, what is parked stays.
        if self.composer.room() != Some(room) {
            return;
        }
        tab.parked.composer = self.composer.park(room_for);
        let used = tab
            .parked
            .composer
            .as_ref()
            .map_or(0, |parked| parked.bytes());
        let room_for = room_for.saturating_sub(used);
        tab.parked.thread = self
            .thread
            .key()
            .filter(|(of, _)| *of == room)
            .map(|(of, root)| {
                let here = self.thread_composer.room() == Some(of)
                    && self.thread_composer.thread() == Some(root);
                let composer = here.then(|| self.thread_composer.park(room_for)).flatten();
                (root.clone(), composer)
            });
    }

    /// Puts back what the tab shown kept, once the composer is on its room. Then holds the read
    /// marker of the thread as long as the room's: going past a tab reads neither.
    pub(super) fn unpark_tab(&mut self) -> Task<Message> {
        let key = self.shown_key();
        let Some(tab) = self
            .tabs
            .get_mut(&key)
            .and_then(|tabs| tabs.list.get_mut(tabs.shown?))
        else {
            return Task::none();
        };
        let mut tasks = Vec::new();
        let held = self.lock.covers() || self.room.glancing();
        if self.composer.room() == Some(&tab.info.room) {
            if let Some(parked) = tab.parked.composer.take() {
                tasks.push(self.composer.unpark(parked).map(Message::Composer));
            }
            if self.thread.key().is_none()
                && let Some((root, composer)) = tab.parked.thread.take()
            {
                self.thread.hold_read_marker(held);
                self.thread.open(tab.info.room.clone(), root);
                self.thread.set_pinned(self.room.pinned().clone());
                self.sync_thread();
                if let Some(composer) = composer {
                    let shown = self.thread_composer.unpark(composer);
                    tasks.push(shown.map(Message::ThreadComposer));
                }
            }
        }
        self.thread.hold_read_marker(held);
        Task::batch(tasks)
    }

    /// Gives an edited picture that is ready, or could not be made, to the tab whose message holds
    /// it, of any account.
    pub(super) fn parked_edit_done(&mut self, ticket: EditTicket, attachment: Option<Attachment>) {
        let held = self.tabs.values_mut().map(Tabs::parked_bytes);
        let held = held.fold(0usize, usize::saturating_add);
        let spare = PARKED_FILES_MAX.saturating_sub(held);
        let mut attachment = attachment;
        let tabs = self.tabs.values_mut().flat_map(|tabs| &mut tabs.list);
        for parked in tabs.flat_map(|tab| tab.parked.composers()) {
            match parked.edit_done(ticket, attachment, spare) {
                Ok(()) => return,
                Err(back) => attachment = back,
            }
        }
    }

    /// Keeps the tab shown for the return to this account, which is being left.
    pub(super) fn leave_tabs(&mut self) {
        self.park_tab();
        let key = self.shown_key();
        if let Some(tabs) = self.tabs.get_mut(&key) {
            if let Some(tab) = tabs.shown.take().and_then(|index| tabs.list.get(index)) {
                tabs.back_to = Some(tab.info.room.clone());
            }
            // Asked again: what the tabs show was not followed meanwhile.
            tabs.stored = Stored::Unread;
        }
    }

    /// Drops the tab of `room`, which was left or forgotten, and its places in the histories. The
    /// one shown goes when its view closes (see [`Self::sync_tabs`]).
    pub(super) fn forget_tab_room(&mut self, room: &RoomId) {
        let key = self.shown_key();
        let Some(tabs) = self.tabs.get_mut(&key) else {
            return;
        };
        for tab in &mut tabs.list {
            tab.history.remove_room(room);
        }
        if let Some(index) = tabs
            .index_of(room)
            .filter(|index| tabs.shown != Some(*index))
        {
            tabs.remove(index);
        }
    }

    /// Applies the core's answers and pushes about the tabs of the account shown.
    pub(super) fn tabs_event(&mut self, event: &Event) {
        let key = self.shown_key();
        let Some(tabs) = self.tabs.get_mut(&key) else {
            return;
        };
        match event {
            Event::Extras(ExtrasEvt::Mod(ModEvt::RoomTabs(RoomTabsEvt::Tabs {
                request: Some(request),
                tabs: stored,
            }))) if tabs.stored == Stored::Asked(*request) => {
                tabs.stored = Stored::Read;
                tabs.saved = stored.clone();
                // The account was only left for a while: its tabs are newer than the stored ones.
                if tabs.list.is_empty() {
                    let rooms = stored.rooms.iter().cloned();
                    tabs.list = rooms.map(|room| Tab::new(unknown(room))).collect();
                    tabs.back_to = stored.active.clone();
                }
            }
            // The tabs then start empty.
            Event::Error {
                request: Some(request),
                ..
            } if tabs.stored == Stored::Asked(*request) => tabs.stored = Stored::Read,
            Event::Error {
                request: Some(request),
                ..
            } if tabs.saving == Some(*request) => {
                tabs.saving = None;
                tabs.retry_at = Some(Instant::now() + SAVE_RETRY);
            }
            Event::Extras(ExtrasEvt::Mod(ModEvt::RoomTabs(RoomTabsEvt::Rooms { rooms }))) => {
                for info in rooms {
                    if let Some(index) = tabs.index_of(&info.room) {
                        let tab = &mut tabs.list[index];
                        let known = std::mem::replace(&mut tab.info, info.clone());
                        // A name once known stays: the room may not be loaded again yet.
                        if tab.info.name.0.is_empty() {
                            tab.info.name = known.name;
                        }
                    }
                }
                tabs.drop_gone();
            }
            _ => {}
        }
    }

    /// Brings the tabs in line with the feature and the room shown (see the module doc). Queues the
    /// opening of a room when one must come back.
    pub(super) fn sync_tabs(&mut self) -> Task<Message> {
        let on = self.tabs_on();
        self.room_list.set_tabs(on);
        let key = self.shown_key();
        let tabs = self.tabs.get_mut(&key);
        if tabs.is_some_and(|tabs| std::mem::take(&mut tabs.lost)) {
            self.info_toast(t!("w11-composer-not-kept"));
        }
        if !on {
            // Not known yet after a change of account: the tabs wait.
            if self.extras.features_loaded()
                && let Some(mut tabs) = self.tabs.remove(&key)
            {
                if let Some(history) = tabs.history_mut() {
                    let history = std::mem::take(history);
                    self.histories.insert(key, history);
                }
                if tabs.list.iter_mut().any(|tab| tab.parked.loses_work()) {
                    self.info_toast(t!("w11-composer-not-kept"));
                }
                self.thread.hold_read_marker(self.lock.covers());
            }
            return Task::none();
        }
        if self.screen != Screen::Shell {
            return Task::none();
        }
        if self.tabs.entry(key).or_default().stored == Stored::Unread {
            let request = RequestId::next();
            let asked = self.send(RoomTabsCmd::Get { request }.into());
            if let Some(tabs) = self.tabs.get_mut(&key) {
                tabs.stored = if asked {
                    Stored::Asked(request)
                } else {
                    // No core: nothing is stored.
                    Stored::Read
                };
            }
        }
        let shown = self.tabs.get(&key).is_some_and(|tabs| tabs.shown.is_some());
        if shown && self.room.current().is_some() {
            return Task::none();
        }
        let current = self.room.current().cloned();
        let info = current.map(|room| self.tab_info(&room));
        let waiting = self.pending_open.is_some();
        let Some(tabs) = self
            .tabs
            .get_mut(&key)
            .filter(|tabs| tabs.stored == Stored::Read)
        else {
            return Task::none();
        };
        match (tabs.shown, info) {
            // Its room was left or forgotten: the view closed.
            (Some(index), None) => {
                tabs.remove(index);
                self.show_neighbour(index)
            }
            // Opened before the tabs were read, or before the feature was turned on.
            (None, Some(info)) => {
                tabs.place(info);
                if let Some(history) = tabs.history_mut()
                    && history.current().is_none()
                    && let Some(before) = self.histories.remove(&key)
                {
                    *history = before;
                }
                Task::none()
            }
            (None, None) if !waiting => match tabs.back_to.take() {
                Some(room) if tabs.index_of(&room).is_some() => {
                    // Kept until the room opens: it may have to wait for the sync.
                    tabs.back_to = Some(room.clone());
                    self.open_room(&room)
                }
                _ => Task::none(),
            },
            _ => Task::none(),
        }
    }

    /// Stores the tabs when they changed. After the outbox of the extras: the core refuses them
    /// until the feature is on.
    pub(super) fn save_tabs(&mut self) {
        let key = self.shown_key();
        let Some(tabs) = self
            .tabs
            .get_mut(&key)
            .filter(|tabs| tabs.stored == Stored::Read)
        else {
            return;
        };
        let now = tabs.to_save();
        match tabs.retry_at {
            Some(at) if Instant::now() < at => return,
            None if now == tabs.saved => return,
            _ => {}
        }
        let request = RequestId::next();
        tabs.saved = now.clone();
        tabs.saving = Some(request);
        tabs.retry_at = None;
        self.send(RoomTabsCmd::Save { request, tabs: now }.into());
    }

    /// Handles the strip and the shortcuts. Like the other shortcuts, does nothing while a dialog
    /// is open.
    pub(super) fn tabs_message(&mut self, message: tab_strip::Message) -> Task<Message> {
        if !self.tabs_on() || self.screen != Screen::Shell || self.overlay.is_some() {
            return Task::none();
        }
        let Some(tabs) = self.tabs.get(&self.shown_key()) else {
            return Task::none();
        };
        let count = tabs.list.len();
        if count == 0 {
            return Task::none();
        }
        // From the tab on its way, when one waits for its room: the keys do not get stuck on it.
        let waiting = self.pending_open.as_ref();
        let here = waiting.and_then(|room| tabs.index_of(room)).or(tabs.shown);
        let next = match message {
            tab_strip::Message::Show(room) => tabs.index_of(&room),
            tab_strip::Message::Close(room) => {
                return match tabs.index_of(&room) {
                    Some(index) => self.close_tab(index),
                    None => Task::none(),
                };
            }
            tab_strip::Message::CloseShown => {
                return match tabs.shown {
                    Some(index) => self.close_tab(index),
                    None => Task::none(),
                };
            }
            tab_strip::Message::Step(true) => Some(here.map_or(0, |here| (here + 1) % count)),
            tab_strip::Message::Step(false) => {
                Some(here.map_or(count - 1, |here| (here + count - 1) % count))
            }
            tab_strip::Message::Nth(9) => Some(count - 1),
            tab_strip::Message::Nth(place) => place.checked_sub(1),
        };
        let room = next
            .and_then(|index| tabs.list.get(index))
            .map(|tab| tab.info.room.clone());
        match room {
            Some(room) => self.show_tab(&room),
            None => Task::none(),
        }
    }

    /// Shows the tab of `room`. Its room opens as from a link: it may be hidden from the room list
    /// by a space, a folder or a filter.
    fn show_tab(&mut self, room: &RoomId) -> Task<Message> {
        if self.room.current() == Some(room) {
            // Back to the room from what covers it, or from a tab that still waits.
            self.close_explore();
            self.search.close();
            self.pending_open = None;
            self.pending_event = None;
            self.pending_summary = None;
            return Task::none();
        }
        self.open_room(room)
    }

    /// Closes a tab. Closing the one shown shows its neighbour.
    fn close_tab(&mut self, index: usize) -> Task<Message> {
        let key = self.shown_key();
        let Some(tabs) = self.tabs.get_mut(&key) else {
            return Task::none();
        };
        let Some(room) = tabs.list.get(index).map(|tab| tab.info.room.clone()) else {
            return Task::none();
        };
        let was_shown = tabs.shown == Some(index);
        tabs.remove(index);
        if self.pending_open.as_ref() == Some(&room) {
            self.pending_open = None;
            self.pending_event = None;
            self.pending_summary = None;
        }
        if was_shown {
            self.show_neighbour(index)
        } else {
            Task::none()
        }
    }

    /// Shows the tab that took the place of the one closed at `index`, else the one before it, else
    /// no room. Nothing when another room is on its way.
    fn show_neighbour(&mut self, index: usize) -> Task<Message> {
        let neighbour = self
            .tabs
            .get(&self.shown_key())
            .and_then(|tabs| tabs.list.get(index).or(tabs.list.last()))
            .map(|tab| tab.info.room.clone());
        let mut opens = false;
        let mut task = Task::none();
        if let Some(room) = neighbour.filter(|_| self.pending_open.is_none()) {
            task = self.open_room(&room);
            opens = self.room_list.selected() == Some(&room);
        }
        // A room that is not listed opens a moment later: the closed one does not stay meanwhile.
        if !opens {
            self.room_list.clear_selection();
            self.room.close();
        }
        task
    }

    /// Opens `room` in a new tab, behind the one shown, as the browsers do. A room that has a tab
    /// is shown instead, and so is the first one.
    pub(super) fn open_in_new_tab(&mut self, room: RoomId) -> Task<Message> {
        let info = self.tab_info(&room);
        let key = self.shown_key();
        let tabs = self
            .tabs
            .get_mut(&key)
            .filter(|tabs| tabs.stored == Stored::Read);
        match tabs {
            Some(tabs) if tabs.index_of(&room).is_some() => self.show_tab(&room),
            Some(tabs) if tabs.shown.is_some() => {
                if tabs.list.len() >= TABS_MAX {
                    self.info_toast(t!("mod-room-tabs-full", count = TABS_MAX));
                } else {
                    tabs.list.push(Tab::new(info));
                }
                Task::none()
            }
            _ => self.open_room(&room),
        }
    }

    /// Whether `room` is in a tab other than the one shown.
    pub(super) fn in_another_tab(&self, room: &RoomId) -> bool {
        self.tabs.get(&self.shown_key()).is_some_and(|tabs| {
            tabs.shown.is_some() && tabs.index_of(room).is_some_and(|at| tabs.shown != Some(at))
        })
    }

    /// What the tab of `room` shows until the core says it.
    fn tab_info(&self, room: &RoomId) -> TabRoom {
        let rooms = self.room_list.rooms().iter();
        let summary = rooms
            .chain(self.right_panel.summary())
            .find(|summary| &summary.id == room);
        summary.map_or_else(|| unknown(room.clone()), info_of)
    }
}
