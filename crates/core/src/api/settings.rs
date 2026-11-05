//! Settings contract: config.json and synced account settings (W7). Owned by one workstream; append-only.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{RequestId, RoomId};

/// Device-level boolean, default `false`: share room keys only with cross-signed devices
/// (MSC4153). Read when the client is built, so a change applies on the next login or start.
pub const EXCLUDE_INSECURE_DEVICES: &str = "feature_exclude_insecure_devices";

/// Where a setting is stored.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SettingLevel {
    /// This device only, persisted in the local settings file.
    Device,
    /// The account, synced through the `im.vector.web.settings` account data.
    Account,
    /// One room, identified by its ID.
    Room(RoomId),
}

/// Commands for the settings area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SettingsCmd {
    /// Health check: the area handler answers [`SettingsEvt::Pong`] with the same request.
    Ping {
        /// Echoed back in the answer.
        request: RequestId,
    },
    /// Reads one setting: answers [`SettingsEvt::Value`].
    Get {
        /// Echoed back in the answer.
        request: RequestId,
        /// Setting name.
        key: String,
        /// Level to read from.
        level: SettingLevel,
    },
    /// Writes one setting. Emits [`SettingsEvt::Changed`] when the value changes, then
    /// [`SettingsEvt::Done`] with the same request, even when nothing changed. A failure
    /// emits `Event::Error` with the request instead of `Done`.
    Set {
        /// Correlates the command with its errors.
        request: RequestId,
        /// Setting name.
        key: String,
        /// Level to write to.
        level: SettingLevel,
        /// New value.
        value: serde_json::Value,
    },
    /// Removes one setting. Emits [`SettingsEvt::Changed`] when it was present, then
    /// [`SettingsEvt::Done`] with the same request, even when the key was absent. A failure
    /// emits `Event::Error` with the request instead of `Done`.
    Unset {
        /// Correlates the command with its errors.
        request: RequestId,
        /// Setting name.
        key: String,
        /// Level to remove from.
        level: SettingLevel,
    },
    /// Reads every setting of a level: answers [`SettingsEvt::All`].
    GetAll {
        /// Echoed back in the answer.
        request: RequestId,
        /// Level to read from.
        level: SettingLevel,
    },
}

/// Events from the settings area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SettingsEvt {
    /// Answer to [`SettingsCmd::Ping`].
    Pong {
        /// The request being answered.
        request: RequestId,
    },
    /// Answer to [`SettingsCmd::Get`].
    Value {
        /// The request being answered.
        request: RequestId,
        /// Setting name.
        key: String,
        /// Level it was read from.
        level: SettingLevel,
        /// The value, or `None` when the key is absent.
        value: Option<serde_json::Value>,
    },
    /// Answer to [`SettingsCmd::GetAll`].
    All {
        /// The request being answered.
        request: RequestId,
        /// Level it was read from.
        level: SettingLevel,
        /// Every setting of that level, by name.
        values: BTreeMap<String, serde_json::Value>,
    },
    /// A setting changed, after a [`SettingsCmd::Set`] or [`SettingsCmd::Unset`], before
    /// their [`SettingsEvt::Done`]. Never sent for a write that changes nothing.
    Changed {
        /// Setting name.
        key: String,
        /// Level it changed on.
        level: SettingLevel,
        /// The new value, or `None` when the setting was removed.
        value: Option<serde_json::Value>,
    },
    /// Answer to [`SettingsCmd::Set`] and [`SettingsCmd::Unset`], sent after any `Changed`.
    /// Sent also when nothing changed.
    Done {
        /// The request being answered.
        request: RequestId,
    },
}
