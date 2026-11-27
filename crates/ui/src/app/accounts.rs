//! The accounts the app runs: one slot per account, each with its own core (W14, D33). A slot
//! holds what the app knows of its account. The app shows the active one; the events of the
//! others are not routed (phase 2a: with one account there are none).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use lattice_core::api::rooms::RoomSummary;
use lattice_core::api::{CoreHandle, DeviceId, MxcUri, UserId};

use super::{App, EarlyEvents};

/// The local id of an account's slot. A fresh core has no user id yet, so slots are keyed by
/// this, not by the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AccountKey(pub u64);

impl AccountKey {
    /// The key of the first slot, the one a single-account app has. Tests and the gallery use it.
    pub const FIRST: AccountKey = AccountKey(0);
}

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
    /// The rooms of the account, for its background notifications (phase 2b).
    pub rooms: Vec<RoomSummary>,
    /// The unread count and the highlight of the account (phase 2b).
    pub unread: (u32, bool),
    /// Where the account is in its life (phase 2b).
    pub state: SlotState,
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
        }
    }
}

/// The slots of the app, and the one shown.
#[derive(Default)]
pub struct Accounts {
    /// The account shown. `None` when the app has no core (headless tests and the gallery).
    pub active: Option<AccountKey>,
    /// Every account the app runs, in the order they were added.
    pub slots: BTreeMap<AccountKey, Slot>,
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

    /// Whether the events of `key` are routed: those of the active account. With no active
    /// account (no core), every event is routed, as before the accounts existed.
    pub fn routes(&self, key: AccountKey) -> bool {
        self.active.is_none_or(|active| active == key)
    }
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
}
