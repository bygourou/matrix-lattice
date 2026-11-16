//! The Status control (W10 10.6): the presence the mode chosen by the user forces on the account,
//! and the names of the modes.

use lattice_core::api::extras::StatusMode;
use lattice_core::api::session::PresenceState;

use crate::t;

/// The status message that goes with Busy. It is sent to the server as is, not translated.
const BUSY_MESSAGE: &str = "Busy";

/// The presence a mode forces, with its status message. None for Automatic, which leaves the
/// presence to the idle logic.
pub fn presence_of(mode: StatusMode) -> Option<(PresenceState, Option<String>)> {
    match mode {
        StatusMode::Automatic => None,
        StatusMode::Online => Some((PresenceState::Online, None)),
        StatusMode::Away => Some((PresenceState::Unavailable, None)),
        StatusMode::Busy => Some((PresenceState::Unavailable, Some(BUSY_MESSAGE.to_owned()))),
        StatusMode::Offline => Some((PresenceState::Offline, None)),
    }
}

/// The name of a mode, as shown in the user menu and read for the presence dot.
pub fn label(mode: StatusMode) -> String {
    match mode {
        StatusMode::Automatic => t!("w10-status-automatic"),
        StatusMode::Online => t!("w10-status-online"),
        StatusMode::Away => t!("w10-status-away"),
        StatusMode::Busy => t!("w10-status-busy"),
        StatusMode::Offline => t!("w10-status-offline"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presence_of_maps_each_mode() {
        assert_eq!(presence_of(StatusMode::Automatic), None);
        assert_eq!(
            presence_of(StatusMode::Online),
            Some((PresenceState::Online, None))
        );
        assert_eq!(
            presence_of(StatusMode::Away),
            Some((PresenceState::Unavailable, None))
        );
        assert_eq!(
            presence_of(StatusMode::Busy),
            Some((PresenceState::Unavailable, Some("Busy".to_owned())))
        );
        assert_eq!(
            presence_of(StatusMode::Offline),
            Some((PresenceState::Offline, None))
        );
    }

    #[test]
    fn every_mode_has_a_label() {
        assert_eq!(label(StatusMode::Automatic), "Automatic");
        assert_eq!(label(StatusMode::Online), "Online");
        assert_eq!(label(StatusMode::Away), "Away");
        assert_eq!(label(StatusMode::Busy), "Busy");
        assert_eq!(label(StatusMode::Offline), "Offline");
    }
}
