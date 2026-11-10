//! Fixtures (plain `lattice_core::api` data) for the extras pages (W10).

use std::collections::BTreeSet;

use lattice_core::api::FeatureId;

/// No feature on: the account as it is after login.
pub fn none() -> BTreeSet<FeatureId> {
    BTreeSet::new()
}

/// Three features on: hide rooms, pinned rooms and custom themes.
pub fn some_enabled() -> BTreeSet<FeatureId> {
    [FeatureId::HideRoom, FeatureId::PinRooms, FeatureId::Themes]
        .into_iter()
        .collect()
}
