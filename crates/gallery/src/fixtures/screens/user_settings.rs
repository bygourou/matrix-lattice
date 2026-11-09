//! Fixtures for the user settings dialog (W6, task 6.12a): plain `lattice_core::api` data, no
//! network.

use lattice_core::api::UserId;

/// The own user of the fixtures.
pub const USER_ID: &str = "@alice:example.org";

/// The own user of the fixtures.
pub fn own_user() -> UserId {
    UserId::from(USER_ID)
}
