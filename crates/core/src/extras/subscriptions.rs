//! The message subscriptions (W10 mod 10.10a): a word followed in a joined room, and the messages
//! of that room containing it (case insensitive) kept as matches. Live taps of the logged-in
//! account are matched as they arrive. A new or re-enabled subscription, and a live stream that
//! lagged, are backfilled from the event cache and the local search index, in batches. The search
//! index finds whole words only: substrings are found among the messages loaded or received live.
//! An edit is filed under its original message and only counts when the original is known (a match
//! of the room, or the original in the event cache); its sender must be the original's sender.
//! Nothing is matched while the MessageSubscriptions feature is off. The handler in `mod.rs` only
//! dispatches here.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use matrix_sdk::deserialized_responses::TimelineEventKind;
use matrix_sdk::ruma::{EventId as SdkEventId, RoomId as SdkRoomId, UserId as SdkUserId};
use matrix_sdk::{Client, Room, RoomState};
use rusqlite::{Connection, OptionalExtension, params};
use tokio::sync::{broadcast, watch};

use crate::api::extras::{
    FeatureId, SUBSCRIPTION_WORD_MAX_CHARS, Subscription, SubscriptionMatch, SubscriptionWord,
};
use crate::api::{Area, Event, EventId, ExtrasEvt, RequestId, RoomId, UserId};
use crate::ctx::{CoreCtx, Tap};
use crate::timeline::taps::decrypted_tap;

use super::error::ExtrasError;
use super::features::{StoreState, blocking, lock, logged_in_user, open_for};
use super::logger::{cut_chars, drain, owned_by};
use super::status;
use super::store::{ExtrasStore, feature_on, from_column, now_millis_u64, to_column};

/// Key of the task that follows the taps of the logged-in account.
const WATCH_TASK: &str = "extras-subscriptions";
/// Key of the backfill task: one runs at a time, see [`Runner`].
const BACKFILL_TASK: &str = "extras-subscriptions-backfill";
/// The characters kept per match body.
const MAX_BODY_CHARS: u32 = 2000;
/// The matches kept per subscription; the oldest are dropped past it.
const MAX_MATCHES: u32 = 500;
/// The taps written in one transaction: a batch holds the store and the list only this long.
const APPLY_BATCH: usize = 200;
/// The search index hits read per word of a backfill.
#[cfg(feature = "search-index")]
const MAX_INDEX_HITS: usize = 1000;
/// Milliseconds in a day, for the look-back window.
const DAY_MS: u64 = 86_400_000;

mod api;
mod apply;
mod runner;
mod sql;
mod words;

pub(super) use api::*;
use apply::*;
pub(super) use runner::*;
use sql::*;
use words::*;

#[cfg(test)]
mod tests;
