//! THE CONTRACT between `core` and `ui`: plain data only (D5), no matrix-sdk type.
//!
//! The UI sends [`Command`]s through a [`CoreHandle`], receives small [`Event`]s on a
//! broadcast, and each list (room list, timeline, members…) on its own bounded
//! [`ListStream`] of [`ListDiff`]s (D6). Each `api/<area>.rs` is owned by one
//! workstream (`plan/ownership.txt`); additions are append-only.

pub mod app_lock;
pub mod calls;
pub mod crypto;
pub mod extras;
mod handle;
mod ids;
mod list;
pub mod media;
pub mod ports;
pub mod rooms;
pub mod scheduled;
pub mod search;
pub mod session;
pub mod settings;
pub mod timeline;

use serde::{Deserialize, Serialize};

pub use calls::{CallsCmd, CallsEvt};
pub use crypto::{CryptoCmd, CryptoEvt};
pub use extras::{ExtrasCmd, ExtrasEvt, FeatureId};
pub use handle::{CoreClosed, CoreEndpoint, CoreHandle, EVENT_CAPACITY};
pub use ids::{DeviceId, EventId, MxcUri, RequestId, RoomAlias, RoomId, UserId};
pub use list::{
    LIST_CAPACITY, ListDiff, ListDiffError, ListKey, ListSink, ListStream, ListSubscription,
    SinkState, list_channel,
};
pub use media::{MediaCmd, MediaEvt};
pub use rooms::{RoomsCmd, RoomsEvt};
pub use scheduled::{
    ScheduleMode, ScheduledCmd, ScheduledEvt, ScheduledId, ScheduledMessage, ScheduledState,
};
pub use search::{SearchCmd, SearchEvt};
pub use session::{SessionCmd, SessionEvt};
pub use settings::{SettingLevel, SettingsCmd, SettingsEvt};
pub use timeline::{TimelineCmd, TimelineEvt};

/// A request from the UI to the core, routed to the area's handler.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Command {
    /// Login, logout, session restore, server info (W1).
    Session(SessionCmd),
    /// Room list, room state, membership, spaces (W2).
    Rooms(RoomsCmd),
    /// Timelines, sending, reactions, edits (W3).
    Timeline(TimelineCmd),
    /// Media download/upload (W3).
    Media(MediaCmd),
    /// Verification, recovery, key backup (W4).
    Crypto(CryptoCmd),
    /// Message search (W4).
    Search(SearchCmd),
    /// Settings (W7).
    Settings(SettingsCmd),
    /// Calls (W8).
    Calls(CallsCmd),
    /// Native mods (W10).
    Extras(ExtrasCmd),
    /// Scheduled send (W16.1).
    Scheduled(ScheduledCmd),
}

impl Command {
    /// The area this command is routed to.
    pub fn area(&self) -> Area {
        match self {
            Self::Session(_) => Area::Session,
            Self::Rooms(_) => Area::Rooms,
            Self::Timeline(_) => Area::Timeline,
            Self::Media(_) => Area::Media,
            Self::Crypto(_) => Area::Crypto,
            Self::Search(_) => Area::Search,
            Self::Settings(_) => Area::Settings,
            Self::Calls(_) => Area::Calls,
            Self::Extras(_) => Area::Extras,
            Self::Scheduled(_) => Area::Scheduled,
        }
    }
}

/// A small event from the core, broadcast to every subscriber. Lists never travel
/// here: they use [`ListStream`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Event {
    /// Session events (W1).
    Session(SessionEvt),
    /// Room events (W2).
    Rooms(RoomsEvt),
    /// Timeline events (W3).
    Timeline(TimelineEvt),
    /// Media events (W3).
    Media(MediaEvt),
    /// Crypto events (W4).
    Crypto(CryptoEvt),
    /// Search events (W4).
    Search(SearchEvt),
    /// Settings events (W7).
    Settings(SettingsEvt),
    /// Call events (W8).
    Calls(CallsEvt),
    /// Native mod events (W10).
    Extras(ExtrasEvt),
    /// Scheduled send events (W16.1).
    Scheduled(ScheduledEvt),
    /// A command failed, or a background task of `area` hit an error.
    Error {
        /// Area that failed.
        area: Area,
        /// The failed command's request, if it carried one.
        request: Option<RequestId>,
        /// What the UI can tell the user.
        kind: ErrorKind,
    },
}

/// One area of the core; each has its own handler and contract file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Area {
    /// `api/session.rs`.
    Session,
    /// `api/rooms.rs`.
    Rooms,
    /// `api/timeline.rs`.
    Timeline,
    /// `api/media.rs`.
    Media,
    /// `api/crypto.rs`.
    Crypto,
    /// `api/search.rs`.
    Search,
    /// `api/settings.rs`.
    Settings,
    /// `api/calls.rs`.
    Calls,
    /// `api/extras.rs`.
    Extras,
    /// `api/scheduled.rs`.
    Scheduled,
}

/// Error categories the UI knows how to show (`docs/rules/core.md`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ErrorKind {
    /// Server unreachable, timeout, TLS failure.
    Network,
    /// Not logged in, token expired or invalid, wrong password.
    Auth,
    /// The server refused (`M_FORBIDDEN`).
    Forbidden,
    /// The account is already signed in in this app (its store is open in another core).
    AccountOpen,
    /// Room, event, user or media not found.
    NotFound,
    /// Rate limited; retry after this many milliseconds if the server said so.
    RateLimited {
        /// Server-provided delay, in milliseconds.
        retry_after_ms: Option<u64>,
    },
    /// Decryption, verification or key backup failure.
    Crypto,
    /// Anything else, with a message for logs and bug reports.
    Other(String),
}
