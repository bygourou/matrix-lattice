//! The accounts the app runs: one slot per account, each with its own core (W14, D33). A slot
//! holds what the app knows of its account. The app shows the active one: its events are routed
//! to the screens. The events of the others are filtered (see [`App::background_event`]): a
//! notification, an incoming call, and the session answers that keep the slot up to date.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use core_api::calls::CallsEvt;
use core_api::extras::FeatureId;
use core_api::rooms::{NotificationItem, RoomSummary, RoomsEvt};
use core_api::{
    Command, CoreHandle, DeviceId, Event, EventId, ExtrasEvt, ListDiff, MxcUri, RequestId, RoomId,
    SessionCmd, SessionEvt, UserId,
};
use iced::Task;

use super::files::unread_state;
use super::{App, EarlyEvents, Message, Screen};
use crate::host::{AccountSlotReq, HostNotification};
use crate::screens;
use crate::screens::composer::{Sent, Unanswered, UnsentText};
use crate::screens::extras::streamer;
use crate::t;
pub use ui_kit::model::{AccountKey, AccountSummary};

/// Where an account is in its life.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SlotState {
    /// The session is being restored, or not known yet.
    #[default]
    Restoring,
    /// Signed in.
    Ready,
    /// The session needs a sign-in again.
    SoftLogout,
    /// No session: the saved one was rejected, or the account signed out.
    SignedOut,
    /// A new account is being added from the auth screen.
    Adding,
}

/// One account the app runs.
pub struct Slot {
    /// The core of the account. `None` when the app runs headless (tests, gallery): the slot then
    /// keeps the session state only.
    pub core: Option<CoreHandle>,
    /// The core receiver subscribed at start-up, taken once by the event stream.
    pub early_events: EarlyEvents,
    /// Whether the core has stopped: nothing sent to it is handled any more.
    pub core_stopped: bool,
    /// The signed-in user, once the session is known.
    pub user: Option<UserId>,
    /// The device of the signed-in session, once known.
    pub device: Option<DeviceId>,
    /// Our display name, read after login and kept up to date by the profile events.
    pub name: Option<String>,
    /// Our avatar, from the same profile reads as the display name.
    pub avatar: Option<MxcUri>,
    /// The rooms of the account while another account is shown. The shown account's rooms are in
    /// the room list instead; they are parked here when it is switched away from.
    pub rooms: Vec<RoomSummary>,
    /// The unread count and the highlight of the account, as its rooms last said.
    pub unread: (u32, bool),
    /// Where the account is in its life.
    pub state: SlotState,
    /// The restore asked of this account's core, until it answers (the staggered restore at start).
    pub restore: Option<RequestId>,
    /// Counts the session changes of this slot (restore, login, logout). The room list
    /// subscription hashes it, so it is rebuilt for the new client instead of keeping a stream
    /// of the old session.
    pub session_generation: u64,
    /// The custom notification sounds of the account, as its core last pushed or answered them.
    /// Kept per slot so notifications of a background account play its own sounds.
    pub notification_sounds: core_api::extras::NotificationSoundSettings,
    /// Whether the StreamerMode feature of the account is on, as its core last said. `None` until
    /// then. Kept per slot so a background account hides its own names: see [`App::hides_names_of`].
    pub streamer_mode: Option<bool>,
    /// The texts that failed to go out just before the account was left, until the stored drafts
    /// they are added to are loaded.
    pub unsent: Vec<UnsentText>,
    /// What was given to the core just before the account was left, until it is answered.
    pub unanswered: Vec<Unanswered>,
    /// The last notice of a refusal among them.
    pub refusal: Option<String>,
}

impl Slot {
    /// A slot for `core`. Subscribes to its events now, before any command, so that the answers
    /// to the first commands are not lost.
    pub fn new(core: Option<CoreHandle>) -> Self {
        let early_events = Arc::new(Mutex::new(core.as_ref().map(CoreHandle::subscribe)));
        Self {
            core,
            early_events,
            core_stopped: false,
            user: None,
            device: None,
            name: None,
            avatar: None,
            rooms: Vec::new(),
            unread: (0, false),
            state: SlotState::default(),
            restore: None,
            session_generation: 0,
            notification_sounds: core_api::extras::NotificationSoundSettings::default(),
            streamer_mode: None,
            unsent: Vec::new(),
            unanswered: Vec::new(),
            refusal: None,
        }
    }
}

/// The slots of the app, and the one shown.
#[derive(Default)]
pub struct Accounts {
    /// The account shown. `None` only before the first slot (headless with no slot at all).
    pub active: Option<AccountKey>,
    /// The account being added from the auth screen, until it signs in (or the add is cancelled).
    /// Its events go to the auth screen only, and nothing else is shown meanwhile.
    pub adding: Option<AccountKey>,
    /// Every account the app runs, in the order they were added.
    pub slots: BTreeMap<AccountKey, Slot>,
    /// The slot of each signed-in user. A user is open in one slot only (the core refuses a
    /// second login of the same account).
    pub by_user: HashMap<UserId, AccountKey>,
    /// The key the next slot gets.
    next: u64,
}

impl Accounts {
    /// Adds a slot under a new key. The first slot added is the active one.
    pub fn add(&mut self, slot: Slot) -> AccountKey {
        let key = AccountKey(self.next);
        self.next += 1;
        self.slots.insert(key, slot);
        self.active.get_or_insert(key);
        key
    }

    /// The slot of the active account.
    pub fn active_slot(&self) -> Option<&Slot> {
        self.active.and_then(|key| self.slots.get(&key))
    }

    /// The slot of the active account, for writing.
    pub fn active_slot_mut(&mut self) -> Option<&mut Slot> {
        let key = self.active?;
        self.slots.get_mut(&key)
    }

    /// Whether the events of `key` are routed to the screens: those of the active account, while
    /// no account is being added.
    pub fn routes(&self, key: AccountKey) -> bool {
        self.adding.is_none() && self.active.is_none_or(|active| active == key)
    }

    /// Records that `key` is signed in as `user`.
    pub fn bind(&mut self, key: AccountKey, user: UserId) {
        self.by_user.insert(user, key);
    }

    /// Forgets the user of `key`, when it signed out.
    pub fn unbind(&mut self, key: AccountKey) {
        self.by_user.retain(|_, bound| *bound != key);
    }

    /// Removes the slot of `key`, and the user it was bound to. The active account is left to the
    /// caller, which picks the next one.
    pub fn remove(&mut self, key: AccountKey) -> Option<Slot> {
        self.unbind(key);
        self.slots.remove(&key)
    }

    /// The account to show after `key`: the first account after it in the order of the slots (wrapping
    /// round), that is signed in or restoring; else the first one of those left. The account being
    /// added is never picked.
    pub fn next_after(&self, key: AccountKey) -> Option<AccountKey> {
        let others: Vec<AccountKey> = self
            .slots
            .keys()
            .copied()
            .filter(|other| Some(*other) != self.adding && *other != key)
            .collect();
        let ring: Vec<AccountKey> = others
            .iter()
            .copied()
            .filter(|other| *other > key)
            .chain(others.iter().copied().filter(|other| *other < key))
            .collect();
        let live = |other: &AccountKey| {
            self.slots
                .get(other)
                .is_some_and(|slot| matches!(slot.state, SlotState::Ready | SlotState::Restoring))
        };
        ring.iter()
            .copied()
            .find(live)
            .or_else(|| ring.first().copied())
    }
}

/// The request of a session event that answers a request of the app, if any.
fn restore_answer(event: &Event) -> Option<RequestId> {
    match event {
        Event::Session(
            SessionEvt::Restored { request, .. }
            | SessionEvt::LoginRequired { request }
            | SessionEvt::SoftLogout {
                request: Some(request),
                ..
            },
        ) => Some(*request),
        Event::Error {
            request: Some(request),
            ..
        } => Some(*request),
        _ => None,
    }
}

/// What a desktop notification says, with the names and the body as they are shown.
pub(super) struct NotificationParts<'a> {
    pub room: &'a RoomId,
    /// The event a click opens the room at, if any.
    pub event: Option<&'a EventId>,
    pub room_name: String,
    pub sender_name: String,
    pub body: String,
    /// Whether it plays a sound.
    pub noisy: bool,
    /// Whether that sound is the one of the mentions.
    pub highlight: bool,
}

impl App {
    /// Our user id, once the active account's session is known.
    pub(super) fn own_user(&self) -> Option<&UserId> {
        self.accounts.active_slot()?.user.as_ref()
    }

    /// The device of the active account's session, once known.
    pub(super) fn own_device(&self) -> Option<&DeviceId> {
        self.accounts.active_slot()?.device.as_ref()
    }

    /// Our display name, once read.
    pub(super) fn own_name(&self) -> Option<&str> {
        self.accounts.active_slot()?.name.as_deref()
    }

    /// Our avatar, once read.
    pub(super) fn own_avatar(&self) -> Option<&MxcUri> {
        self.accounts.active_slot()?.avatar.as_ref()
    }

    /// The account shown, or the first one when none is (the headless app).
    pub(super) fn shown_key(&self) -> AccountKey {
        self.accounts.active.unwrap_or(AccountKey::FIRST)
    }

    /// Whether the room list holds the rooms of `key`: it is the shown account, and none is being
    /// added. The rooms of the others are in their slots.
    pub(super) fn shows_rooms(&self, key: AccountKey) -> bool {
        self.accounts.adding.is_none() && self.accounts.active == Some(key)
    }

    /// Whether the active account can be left now: a call or a live location share of it runs.
    pub(super) fn switch_blocked(&self) -> bool {
        self.call_screens
            .values()
            .any(screens::call::CallScreen::holds_call)
            || self.live_shares.is_active()
    }

    /// The unread count and the highlight of account `key`.
    pub(super) fn unread_of(&self, key: AccountKey) -> (u32, bool) {
        if self.shows_rooms(key) {
            return unread_state(self.room_list.rooms());
        }
        self.accounts
            .slots
            .get(&key)
            .map_or((0, false), |slot| slot.unread)
    }

    /// The badge of the app: the unread messages of all the accounts, and whether one of them
    /// has a highlight. The account being added has no rooms yet.
    pub(super) fn total_unread(&self) -> (u32, bool) {
        let mut count: u64 = 0;
        let mut highlight = false;
        for key in self.accounts.slots.keys() {
            if Some(*key) == self.accounts.adding {
                continue;
            }
            let (unread, flagged) = self.unread_of(*key);
            count = count.saturating_add(u64::from(unread));
            highlight |= flagged;
        }
        (u32::try_from(count).unwrap_or(u32::MAX), highlight)
    }

    /// The name of `room` as account `key` shows it.
    pub(super) fn room_name_of(&self, key: AccountKey, room: &RoomId) -> String {
        if self.shows_rooms(key) {
            return self.room_name(room);
        }
        self.accounts
            .slots
            .get(&key)
            .and_then(|slot| slot.rooms.iter().find(|summary| &summary.id == room))
            .map_or_else(|| room.as_str().to_owned(), |summary| summary.name.clone())
    }

    /// Whether the names and the texts of account `key` are hidden from what the desktop shows. The
    /// screen is the same for all the accounts, so the streamer mode of the shown one hides them
    /// all; a background account also hides its own, and hides while its mode is not known.
    pub(super) fn hides_names_of(&self, key: AccountKey) -> bool {
        self.extras.streamer_hides()
            || (key != self.shown_key()
                && self
                    .accounts
                    .slots
                    .get(&key)
                    .is_none_or(|slot| slot.streamer_mode.unwrap_or(true)))
    }

    /// Whether what the desktop shows of account `key` says nothing of its rooms, people and
    /// messages: as [`Self::hides_names_of`], or while the app is locked.
    pub(super) fn desktop_hides(&self, key: AccountKey) -> bool {
        self.lock.hides_notifications() || self.hides_names_of(key)
    }

    /// The label and the user id of account `key`, for the notifications. The label is the display
    /// name, or the user id; in streamer mode the user id is not shown, and the label is then the
    /// display name (empty when unknown).
    pub(super) fn account_label(&self, key: AccountKey) -> (String, String) {
        let Some(slot) = self.accounts.slots.get(&key) else {
            return (String::new(), String::new());
        };
        let id = slot
            .user
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_default();
        let name = slot.name.clone().filter(|name| !name.is_empty());
        let label = if self.hides_names_of(key) {
            name.unwrap_or_default()
        } else {
            name.unwrap_or_else(|| id.clone())
        };
        (label, id)
    }

    /// Asks the host for a desktop notification of a message of account `key`. When the account
    /// has a custom sound for the notification (and the push rules ask for a sound), that sound
    /// plays instead of the system one, at the stored volume, exactly when the system one would.
    pub(super) fn send_notification(&mut self, key: AccountKey, item: &NotificationItem) {
        // The StreamerMode feature and the app lock hide the names and the body from the desktop, too.
        let (room_name, sender_name, body) = streamer::notification(
            &item.room_name,
            &item.sender_name,
            &item.body,
            self.desktop_hides(key),
        );
        self.post_notification(
            key,
            NotificationParts {
                room: &item.room,
                event: None,
                room_name,
                sender_name,
                body,
                noisy: item.is_noisy,
                highlight: item.is_highlight,
            },
        );
    }

    /// Asks the host for a desktop notification of account `key`, with its texts as they are, and
    /// plays its sound: see [`Self::send_notification`].
    pub(super) fn post_notification(&mut self, key: AccountKey, parts: NotificationParts<'_>) {
        // The Notifications tab's "for this session" switch turns desktop notifications off.
        if !self.user_settings.desktop_notifications() {
            return;
        }
        let mut custom = None;
        let mut missing = false;
        // While the lock hides the notifications, a sound chosen for a room, for the mentions or in
        // one account would tell what it hides: the system sound plays.
        if parts.noisy
            && !self.lock.hides_notifications()
            && let Some(slot) = self.accounts.slots.get(&key)
            && let Some(sound) = slot
                .notification_sounds
                .sound_for(parts.room, parts.highlight)
        {
            if sound.path.is_file() {
                custom = Some((sound.path.clone(), slot.notification_sounds.volume));
            } else {
                missing = true;
            }
        }
        if missing {
            self.refresh_notification_sounds(key);
        }
        let custom_plays = custom.is_some();
        if let Some((path, volume)) = custom {
            self.pending_sounds.push((path, volume, key));
        }
        let (mut account, account_id) = self.account_label(key);
        // The lock hides the account too: in streamer mode its display name still shows.
        if self.lock.hides_notifications() {
            account.clear();
        }
        (self.host.on_notification)(HostNotification {
            account,
            account_id,
            room_id: parts.room.as_str().to_owned(),
            event_id: parts.event.map(|event| event.as_str().to_owned()),
            room_name: parts.room_name,
            sender_name: parts.sender_name,
            body: parts.body,
            silent: !parts.noisy || custom_plays,
        });
    }

    /// Asks the core of account `key` for its notification sound settings again (a sound file was
    /// missing or could not be read: the core drops the missing file and later notifications fall
    /// back to the next sound or the system one).
    pub(super) fn refresh_notification_sounds(&self, key: AccountKey) {
        self.send_to(
            key,
            Command::Extras(core_api::ExtrasCmd::GetNotificationSounds {
                request: RequestId::next(),
            }),
        );
    }

    /// The account the commands go to: the one being added, else the shown one.
    pub(super) fn serving_key(&self) -> AccountKey {
        self.accounts.adding.unwrap_or_else(|| self.shown_key())
    }

    /// Keeps the state of account `key` up to date from its session answers: a restore answered,
    /// a login needed, a soft logout, a sign-out, the profile read. Works on the shown account and
    /// on the others alike.
    pub(super) fn settle_session(&mut self, key: AccountKey, event: &Event) {
        let answer = restore_answer(event);
        let mut bound = None;
        let mut unbound = false;
        if let Some(slot) = self.accounts.slots.get_mut(&key) {
            if let Event::Extras(ExtrasEvt::NotificationSounds { settings, .. }) = event {
                slot.notification_sounds = settings.clone();
            }
            if let Event::Extras(ExtrasEvt::Features { enabled, .. }) = event {
                slot.streamer_mode = Some(enabled.contains(&FeatureId::StreamerMode));
            }
            if matches!(
                event,
                Event::Session(
                    SessionEvt::Restored { .. }
                        | SessionEvt::LoggedIn { .. }
                        | SessionEvt::LoggedOut { .. }
                )
            ) {
                slot.session_generation = slot.session_generation.wrapping_add(1);
            }
            // The answer to the restore this slot waits for: a failure of it is a signed-out account.
            let restore_answered = answer.is_some() && slot.restore == answer;
            if restore_answered {
                slot.restore = None;
            }
            match event {
                Event::Session(
                    SessionEvt::Restored { account, .. } | SessionEvt::LoggedIn { account, .. },
                ) => {
                    slot.state = SlotState::Ready;
                    slot.user = Some(account.user_id.clone());
                    slot.device = Some(account.device_id.clone());
                    bound = Some(account.user_id.clone());
                }
                Event::Session(SessionEvt::SoftLogout { account, .. }) => {
                    slot.state = SlotState::SoftLogout;
                    slot.user = Some(account.user_id.clone());
                    bound = Some(account.user_id.clone());
                }
                Event::Session(SessionEvt::LoginRequired { .. }) | Event::Error { .. }
                    if restore_answered =>
                {
                    slot.state = SlotState::SignedOut;
                }
                Event::Session(SessionEvt::LoggedOut { .. }) => {
                    self.histories.remove(&key);
                    self.tabs.remove(&key);
                    slot.state = SlotState::SignedOut;
                    slot.unsent.clear();
                    slot.unanswered.clear();
                    slot.user = None;
                    slot.device = None;
                    slot.name = None;
                    slot.avatar = None;
                    slot.rooms.clear();
                    slot.unread = (0, false);
                    slot.notification_sounds = Default::default();
                    slot.streamer_mode = None;
                    unbound = true;
                }
                Event::Session(SessionEvt::OwnProfile {
                    display_name,
                    avatar,
                    ..
                }) => {
                    slot.name = display_name.clone();
                    slot.avatar = avatar.clone();
                }
                _ => {}
            }
        }
        if let Some(user) = bound {
            self.accounts.bind(key, user);
        }
        if unbound {
            self.accounts.unbind(key);
        }
    }

    /// Asks the core of the next saved account to restore its session, once the shown account has
    /// answered its own and no other restore is in flight: one keyring read at a time. Called after
    /// each update. Nothing is restored before the app lock is known.
    pub(super) fn restore_next(&mut self) {
        if self.accounts.adding.is_some() || !self.lock.lets_restore() {
            return;
        }
        let shown_restoring = self
            .accounts
            .active_slot()
            .is_some_and(|slot| slot.state == SlotState::Restoring);
        if shown_restoring
            || self
                .accounts
                .slots
                .values()
                .any(|slot| slot.restore.is_some())
        {
            return;
        }
        let next = self.accounts.slots.iter().find_map(|(key, slot)| {
            (Some(*key) != self.accounts.active
                && slot.core.is_some()
                && !slot.core_stopped
                && slot.state == SlotState::Restoring)
                .then_some(*key)
        });
        let Some(key) = next else {
            return;
        };
        let request = RequestId::next();
        if let Some(slot) = self.accounts.slots.get_mut(&key) {
            slot.restore = Some(request);
        }
        self.send_to(
            key,
            Command::Session(SessionCmd::RestoreSession { request }),
        );
    }

    /// Routes an event of an account that is not shown. Only what the account needs to stay right
    /// is kept: its session answers (in [`App::settle_session`]), its notifications (always shown,
    /// with the account's name, even when the window has focus), and its incoming calls (a ring
    /// names the account, and answering it switches first). Everything else is dropped.
    pub(super) fn background_event(&mut self, key: AccountKey, event: Event) -> Task<Message> {
        self.settle_session(key, &event);
        // A background account that signed out, or whose saved session was refused, leaves the app:
        // it has no session to show, and the next account is restored by the staggered restore.
        if self
            .accounts
            .slots
            .get(&key)
            .is_some_and(|slot| slot.state == SlotState::SignedOut)
        {
            return self.drop_slot(key);
        }
        match &event {
            Event::Rooms(RoomsEvt::Notification(item)) => self.send_notification(key, item),
            Event::Extras(_) => self.show_due_reminder(key, &event),
            Event::Calls(CallsEvt::Ringing {
                room,
                notification,
                intent,
                ring,
                ..
            }) => {
                return self.ringing(key, room, notification, intent.clone(), *ring);
            }
            Event::Calls(CallsEvt::RingingEnded { notification, .. }) => {
                return self.ring_ended(notification);
            }
            _ => {}
        }
        Task::none()
    }

    /// Routes an event of the account being added: its answers go to the auth screen. Its `LoggedIn`
    /// makes it the shown account, and the event then goes through the usual path.
    pub(super) fn adding_event(&mut self, key: AccountKey, event: Event) -> Task<Message> {
        if matches!(event, Event::Session(SessionEvt::LoggedIn { .. })) {
            let adopted = self.adopt_added(key);
            return Task::batch([adopted, self.route(Message::Core(key, event))]);
        }
        self.settle_session(key, &event);
        self.auth.on_event(&event);
        Task::none()
    }

    /// Makes the account being added the shown one. Its screens were cleared when the add
    /// started, so only its room list is set.
    fn adopt_added(&mut self, key: AccountKey) -> Task<Message> {
        self.accounts.adding = None;
        self.accounts.active = Some(key);
        self.list_rooms_of(key)
    }

    /// Gives the room list the rooms parked for account `key`.
    fn list_rooms_of(&mut self, key: AccountKey) -> Task<Message> {
        let rooms = self
            .accounts
            .slots
            .get_mut(&key)
            .map(|slot| std::mem::take(&mut slot.rooms))
            .unwrap_or_default();
        self.room_list
            .on_diff(ListDiff::Reset(rooms))
            .map(Message::from)
    }

    /// Keeps the rooms of a background account up to date for its unread count.
    pub(super) fn background_rooms(
        &mut self,
        key: AccountKey,
        diff: ListDiff<RoomSummary>,
    ) -> Task<Message> {
        if let Some(slot) = self.accounts.slots.get_mut(&key) {
            if let Err(err) = diff.apply(&mut slot.rooms) {
                tracing::warn!(%err, "a background room list diff does not fit");
            }
            slot.unread = unread_state(&slot.rooms);
        }
        self.notify_unread();
        Task::none()
    }

    /// Clears the view of the shown account, before another one is shown: its rooms are parked in
    /// its slot, every field of the view goes (the fields the account's sign-out clears, the active
    /// view state, every screen's state), and the screens get the sign-out. The auth screen is not
    /// one of them: the caller drives it.
    pub(super) fn clear_account_view(&mut self) -> Task<Message> {
        self.leave_tabs();
        self.close_composers();
        if let Some(key) = self.accounts.active.filter(|key| self.shows_rooms(*key)) {
            let rooms = self.room_list.rooms().to_vec();
            if let Some(slot) = self.accounts.slots.get_mut(&key) {
                slot.unread = unread_state(&rooms);
                slot.rooms = rooms;
            }
        }
        self.pending_open = None;
        self.pending_event = None;
        self.pending_summary = None;
        self.pending_link_room = None;
        self.nav_event = None;
        self.nav_replay = None;
        self.switcher_room = None;
        self.recently_viewed.clear();
        self.recently_viewed_ids.clear();
        self.breadcrumbs_read = None;
        self.recent_searches.clear();
        self.recent_searches_read = None;
        self.recent_searches_loaded = false;
        self.pending_threads = None;
        self.pending_alias = None;
        self.pending_link = None;
        self.autocorrect_revisions = [None, None];
        self.text_rules_revision = None;
        self.custom_commands_revision = None;
        self.saves.clear();
        self.copy_image = None;
        self.scheduled.clear();
        self.slash_sends.clear();
        self.leave_forgets.clear();
        self.forget_sends.clear();
        self.leave_sends.clear();
        self.voice_fetch = None;
        self.voice_room = None;
        self.indexing_read = None;
        self.indexing_sent = None;
        self.display_prefs = crate::display_prefs::DisplayPrefs::default();
        self.display_read = None;
        self.display_device_read = None;
        self.invite_checks.clear();
        self.pending_declines.clear();
        self.pending_lobby = None;
        self.incoming_toasts.clear();
        self.avatars.clear();
        self.live_shares.clear();
        self.call_screens.clear();
        self.call_room = None;
        // The next account's homeserver is unknown until its core re-announces it.
        self.capabilities = None;
        self.room.set_group_calls(true);
        self.user_settings.forget_capabilities();
        self.search = screens::search::State::default();
        self.overlay = None;
        self.extras.overlay_closed();
        self.pending_join = None;
        // The dialogs of the account: the ones without a `close` end with their cancel, whose outcome
        // the flush drains in this same update (it only clears an overlay already gone).
        self.message_dialogs.close();
        self.verification.dismiss();
        self.dialogs.share_room.close();
        self.dialogs.schedule.close();
        self.dialogs.scheduled_list.close();
        self.dialogs.devtools.close();
        self.dialogs.export_chat.cancel();
        self.dialogs.invite_unknown.cancel();
        self.dialogs.feedback.cancel();
        self.dialogs.rageshake.cancel();
        // The screens the sign-out of the auth flow closes too (see `App::auth_outcome`).
        self.room.reset_account();
        self.thread.reset_account();
        // They close the timelines on the core of the account left, not on the next one.
        if let Some(key) = self.accounts.active {
            for cmd in self.room.take_outbox() {
                self.send_to(key, cmd);
            }
            for cmd in self.thread.take_outbox() {
                self.send_to(key, cmd);
            }
        }
        self.dialogs.quick_switcher.close();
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
        self.lightbox = None;
        self.close_video();
        self.stop_voice();
        self.clear_forced_presence();
        let tasks = self.logged_out_screens();
        self.shell.reset_session();
        self.push_display_prefs();
        Task::batch(tasks)
    }

    /// Closes both composers and sends what that queues (the drafts, the end of the typing notices)
    /// to the core of the account shown. Later, they would go to the core of the next one. What the
    /// user sent and still waits for its turn goes first.
    fn close_composers(&mut self) {
        self.composer.send_all_waiting();
        self.thread_composer.send_all_waiting();
        self.leave_composers();
        if let Some(slot) = self.accounts.active_slot_mut() {
            slot.unsent.extend(self.composer.take_unsent_texts());
            slot.unsent.extend(self.thread_composer.take_unsent_texts());
            slot.refusal = None;
            slot.unanswered.extend(self.composer.take_unanswered());
            slot.unanswered
                .extend(self.thread_composer.take_unanswered());
        }
    }

    /// Whether `event` answers what was given to the core of `key` just before it was left. When it
    /// is refused, the user is told and a text goes back to the draft of its room.
    pub(super) fn left_answer(&mut self, key: AccountKey, event: &Event) {
        let Some(slot) = self.accounts.slots.get_mut(&key) else {
            return;
        };
        let answered = |sent: &Unanswered| sent.answered_by(event);
        let Some(at) = slot.unanswered.iter().position(answered) else {
            return;
        };
        let sent = slot.unanswered.remove(at).into_sent();
        let Event::Error { kind, .. } = event else {
            return;
        };
        let notice = match sent {
            Sent::File(name) => screens::composer::file_refused(&name, kind),
            Sent::Text { room, thread, text } => {
                let name = self.room_name_of(key, &room);
                self.return_text(key, room, thread, text);
                t!("w11-unsent-text", room = name.as_str())
            }
        };
        let notice = if self.shows_rooms(key) {
            notice
        } else {
            let account = self.account_name_of(key);
            t!(
                "w11-unsent-account",
                account = account.as_str(),
                notice = notice.as_str()
            )
        };
        // The parts of one message fail one by one, with the same words.
        let Some(slot) = self.accounts.slots.get_mut(&key) else {
            return;
        };
        if slot.refusal.replace(notice.clone()).as_ref() != Some(&notice) {
            self.error_toast(notice);
        }
    }

    /// Whether a notice hides the names of account `key`: it is in streamer mode, or the account
    /// shown is, as their cores last said. A refusal comes right after a switch, when the screens do
    /// not know the features of the account shown yet and hide every name.
    fn hides_in_notice(&self, key: AccountKey) -> bool {
        [key, self.shown_key()].iter().any(|key| {
            let slot = self.accounts.slots.get(key);
            slot.is_none_or(|slot| slot.streamer_mode.unwrap_or(true))
        })
    }

    /// The display name of account `key`, else its user id, as a notice shows it.
    fn account_name_of(&self, key: AccountKey) -> String {
        if self.hides_in_notice(key) {
            return streamer::MASK.to_owned();
        }
        let slot = self.accounts.slots.get(&key);
        let name = slot.and_then(|slot| slot.name.clone().filter(|name| !name.is_empty()));
        let user = || slot.and_then(|slot| slot.user.as_ref().map(ToString::to_string));
        name.or_else(user).unwrap_or_default()
    }

    /// The name of `room` in account `key`, as a notice shows it.
    fn room_name_of(&self, key: AccountKey, room: &RoomId) -> String {
        if self.hides_in_notice(key) {
            return streamer::MASK.to_owned();
        }
        let rooms = match self.accounts.slots.get(&key) {
            Some(slot) if !self.shows_rooms(key) => slot.rooms.as_slice(),
            _ => self.room_list.rooms(),
        };
        let listed = rooms.iter().find(|summary| summary.id == *room);
        listed.map_or_else(|| room.to_string(), |summary| summary.name.clone())
    }

    /// Puts a text that failed to go out from `key` back in the draft of its room or thread. The
    /// composer does it when the account is shown: it may be on that room.
    fn return_text(
        &mut self,
        key: AccountKey,
        room: RoomId,
        thread: Option<EventId>,
        text: String,
    ) {
        if self.shows_rooms(key) {
            let composer = match thread {
                Some(_) => &mut self.thread_composer,
                None => &mut self.composer,
            };
            composer.take_back(room, thread, text);
            return;
        }
        let Some(slot) = self.accounts.slots.get_mut(&key) else {
            return;
        };
        let mut waiting = slot.unsent.iter_mut();
        if waiting.any(|unsent| unsent.joins(&room, thread.as_ref(), &text)) {
            return;
        }
        let (unsent, load) = UnsentText::new(room, thread, text);
        slot.unsent.push(unsent);
        self.send_to(key, load);
    }

    /// Adds a text that failed to go out before `key` was left to the stored draft `event` answers.
    pub(super) fn unsent_answer(&mut self, key: AccountKey, event: &Event) {
        let Some(slot) = self.accounts.slots.get_mut(&key) else {
            return;
        };
        let Some(at) = slot.unsent.iter().position(|unsent| unsent.awaits(event)) else {
            return;
        };
        let unsent = slot.unsent.remove(at);
        // Shown again: its composer may hold that draft already, and would save over this one.
        if self.shows_rooms(key) {
            let (room, thread, text) = unsent.into_parts();
            self.return_text(key, room, thread, text);
            return;
        }
        match unsent.added_to(event) {
            Some(command) => {
                self.send_to(key, command);
            }
            None => tracing::warn!("an unsent text is lost: its draft could not be read"),
        }
    }

    /// Closes both composers, as [`Self::close_composers`] does, but what the user sent and still
    /// waits for its turn stays in them. For an expired session, whose core can send nothing: each
    /// part or file fails in its turn, and is told or given back.
    pub(super) fn leave_composers(&mut self) {
        self.composer.set_room(None);
        self.thread_composer.set_room(None);
        let mut commands = self.composer.take_outbox();
        commands.extend(self.thread_composer.take_outbox());
        if let Some(key) = self.accounts.active {
            for cmd in commands {
                self.send_to(key, cmd);
            }
        }
    }

    /// Delivers the sign-out to each screen but the auth one, as the event chain does. The tasks
    /// the screens return are the ones of the chain.
    fn logged_out_screens(&mut self) -> Vec<Task<Message>> {
        let event = Event::Session(SessionEvt::LoggedOut { request: None });
        self.extras.on_event(&event);
        self.server_info.on_event(&event);
        self.shell.on_event(&event);
        self.room_list.on_event(&event);
        let room = self.room.on_event(&event).map(Message::Room);
        let thread = self.thread.on_event(&event).map(Message::Thread);
        self.dialogs.quick_switcher.on_event(&event);
        self.dialogs.on_event(&event);
        self.message_dialogs.on_event(&event);
        self.live_shares.on_answer(&event);
        self.verification.on_event(&event);
        let composer = self.composer.on_event(&event).map(Message::Composer);
        let thread_composer = self
            .thread_composer
            .on_event(&event)
            .map(Message::ThreadComposer);
        self.right_panel.on_event(&event);
        self.room_settings.on_event(&event);
        self.user_settings.on_event(&event);
        self.spaces.on_event(&event);
        let search = self.search.on_event(&event).map(Message::Search);
        vec![room, thread, composer, thread_composer, search]
    }

    /// Shows account `next` in place of the shown one: its view is cleared, and its core restores
    /// its session. The restore answer runs the post-login path (see [`App::auth_outcome`]).
    pub(super) fn activate(&mut self, next: AccountKey) -> Task<Message> {
        let cleared = self.clear_account_view();
        self.accounts.active = Some(next);
        if let Some(slot) = self.accounts.slots.get_mut(&next) {
            slot.state = SlotState::Restoring;
        }
        let listed = self.list_rooms_of(next);
        self.screen = Screen::Auth;
        self.auth.restore();
        Task::batch([cleared, listed])
    }

    /// Switches to account `key`. Refused, with nothing changed, when it is the shown one, unknown,
    /// or while the shown account is in a call or a live location share, or an account is added.
    pub(super) fn switch_account(&mut self, key: AccountKey) -> Task<Message> {
        if self.accounts.active == Some(key)
            || Some(key) == self.accounts.adding
            || !self.accounts.slots.contains_key(&key)
        {
            return Task::none();
        }
        if self.accounts.adding.is_some() {
            return Task::none();
        }
        if self.switch_blocked() {
            tracing::info!("the account switch is refused while a call or a live share runs");
            self.info_toast(t!("w14-switch-blocked"));
            return Task::none();
        }
        self.activate(key)
    }

    /// Removes the slot of `key`: its core is stopped (through the host, unless it has stopped
    /// already), its incoming calls go, and a join waiting for it is forgotten. The caller picks the
    /// account shown in its place.
    pub(super) fn drop_slot(&mut self, key: AccountKey) -> Task<Message> {
        let dropped = self.drop_incoming_of(key);
        self.histories.remove(&key);
        self.tabs.remove(&key);
        if let Some(slot) = self.accounts.remove(key)
            && let (Some(core), false, Some(port)) =
                (slot.core, slot.core_stopped, self.host.accounts.as_ref())
        {
            (port.stop)(core);
        }
        if self
            .pending_join
            .as_ref()
            .is_some_and(|(owner, _)| *owner == key)
        {
            self.pending_join = None;
        }
        dropped
    }

    /// The core of account `key` has stopped: nothing it answers comes any more. Its restore is
    /// given up (so the others can restore), and it is marked signed out. A background account is
    /// dropped; the shown one keeps its slot, signed out, and so does the one being added (Cancel
    /// removes it).
    pub(super) fn core_stopped(&mut self, key: AccountKey) -> Task<Message> {
        let Some(slot) = self.accounts.slots.get_mut(&key) else {
            return Task::none();
        };
        slot.core_stopped = true;
        slot.restore = None;
        slot.state = SlotState::SignedOut;
        if self.accounts.active == Some(key) || self.accounts.adding == Some(key) {
            return Task::none();
        }
        self.drop_slot(key)
    }

    /// Signs out the shown account, which is not the last one: its slot goes, its core is stopped,
    /// and the next account is shown. Its incoming calls go with it.
    pub(super) fn sign_out_active(&mut self, key: AccountKey) -> Task<Message> {
        for cmd in self.right_panel.flush_pending_note() {
            self.send_to(key, cmd);
        }
        let next = self.accounts.next_after(key);
        let dropped = self.drop_slot(key);
        let shown = match next {
            Some(next) => self.activate(next),
            None => Task::none(),
        };
        Task::batch([dropped, shown])
    }

    /// Whether another account can be added: the host starts cores for them.
    pub fn can_add_account(&self) -> bool {
        self.host.accounts.is_some()
    }

    /// Starts adding an account: a fresh core, shown on the auth screen. Nobody is signed out; the
    /// shown account's view is cleared. Refused without a host that starts cores, while an add
    /// runs, or while the shown account is in a call or a live share.
    pub(super) fn add_account(&mut self) -> Task<Message> {
        if self.accounts.adding.is_some() || self.switch_blocked() {
            return Task::none();
        }
        let core = match self.host.accounts.as_ref() {
            Some(port) => (port.start)(AccountSlotReq::Fresh),
            None => return Task::none(),
        };
        // The shown rooms are parked before the clear, then the add takes the view.
        let cleared = self.clear_account_view();
        let key = self.accounts.add(Slot::new(Some(core)));
        if let Some(slot) = self.accounts.slots.get_mut(&key) {
            slot.state = SlotState::Adding;
        }
        self.accounts.adding = Some(key);
        self.screen = Screen::Auth;
        self.auth.start_add();
        cleared
    }

    /// Cancels the add: its core is stopped, and the shown account comes back with its rooms.
    pub(super) fn cancel_add_account(&mut self) -> Task<Message> {
        let Some(key) = self.accounts.adding.take() else {
            return Task::none();
        };
        if let Some(slot) = self.accounts.remove(key)
            && let (Some(core), Some(port)) = (slot.core, self.host.accounts.as_ref())
        {
            (port.stop)(core);
        }
        let listed = match self.accounts.active {
            Some(active) => self.list_rooms_of(active),
            None => Task::none(),
        };
        self.auth.restore();
        listed
    }

    /// The accounts the app runs, for the account menu: every account but the one being added.
    pub fn accounts_summary(&self) -> Vec<AccountSummary> {
        let blocked = self.accounts.adding.is_some() || self.switch_blocked();
        self.accounts
            .slots
            .iter()
            .filter(|(key, slot)| {
                Some(**key) != self.accounts.adding && slot.state != SlotState::SignedOut
            })
            .map(|(&key, slot)| {
                let (unread, highlight) = self.unread_of(key);
                let active = Some(key) == self.accounts.active;
                AccountSummary {
                    key,
                    user: slot.user.clone(),
                    name: slot.name.clone(),
                    avatar: slot.avatar.clone(),
                    unread,
                    highlight,
                    active,
                    switch_allowed: !active && !blocked,
                }
            })
            .collect()
    }

    /// The account a user id is signed in as, for a click on its notification.
    pub(super) fn key_of_user(&self, user: &str) -> Option<AccountKey> {
        self.accounts
            .by_user
            .get(&UserId::from(user.to_owned()))
            .copied()
    }

    /// Whether a desktop notification of `item`, of account `key`, is not shown because the user is
    /// reading it: the window has focus and the message is in the open room. Only the shown account
    /// can be read.
    pub(super) fn reading(&self, key: AccountKey, item: &NotificationItem) -> bool {
        self.reading_room(key, &item.room)
    }

    /// Whether the window has focus and shows (not covered by the app lock) `room` of account `key`.
    pub(super) fn reading_room(&self, key: AccountKey, room: &RoomId) -> bool {
        self.shows_rooms(key)
            && self.window_focused
            && !self.lock.covers()
            && self.room.current() == Some(room)
    }

    /// Opens `room` of account `key`, at `event` if there is one, after switching to that account. The room opens once the
    /// shell of the account is shown (its restore enters the shell, which clears the selection).
    /// Nothing opens when the switch is refused: the room would be looked for in the wrong account.
    pub(super) fn open_room_of(
        &mut self,
        key: AccountKey,
        room: &RoomId,
        event: Option<EventId>,
    ) -> Task<Message> {
        let switched = self.switch_account(key);
        if self.accounts.active != Some(key) {
            return Task::none();
        }
        self.pending_open = Some(room.clone());
        self.pending_event = event.map(|event| (room.clone(), event));
        switched
    }
}
