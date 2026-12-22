//! What the screens know of the accounts the app runs: a slot's key and its menu summary.

use core_api::{MxcUri, UserId};

/// The local id of an account's slot. A fresh core has no user id yet, so slots are keyed by
/// this, not by the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AccountKey(pub u64);

impl AccountKey {
    /// The key of the first slot, the one a single-account app has. Tests and the gallery use it.
    pub const FIRST: AccountKey = AccountKey(0);
}

/// What the account menu shows of one account (phase 3 draws it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountSummary {
    /// The account's slot.
    pub key: AccountKey,
    /// The account's user id, once its session is known.
    pub user: Option<UserId>,
    /// The account's display name, once read.
    pub name: Option<String>,
    /// The account's avatar, once read.
    pub avatar: Option<MxcUri>,
    /// The unread rooms of the account (its sum of unread messages).
    pub unread: u32,
    /// Whether the account has a highlight (a mention or a keyword).
    pub highlight: bool,
    /// Whether this is the account shown.
    pub active: bool,
    /// Whether the app can switch to this account now: not the one shown, and no call or live
    /// location share of the shown account runs.
    pub switch_allowed: bool,
}
