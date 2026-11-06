//! Fixtures for the verification and recovery dialogs page (W6, task 6.6). Plain
//! `lattice_core::api` data; no network.

use lattice_core::api::UserId;
use lattice_core::api::crypto::{SasEmoji, SecretString, VerificationFlow};

/// The recovery key the fake core accepts, and the one the fixtures show.
pub const RECOVERY_KEY: &str = "EsTj 3kWq 9Lm2 Rx7P 8vBn Q4Hd 1cYf Zk6A";

/// A recovery key the fake core rejects.
pub const WRONG_KEY: &str = "not a key";

/// The verification flow with the other user of the fixtures.
pub fn flow() -> VerificationFlow {
    VerificationFlow {
        user: UserId::from("@bob:example.org"),
        flow_id: "$verification".to_owned(),
    }
}

/// The seven emoji of a SAS, with their English names.
pub fn emoji() -> Vec<SasEmoji> {
    [
        ("🐶", "Dog"),
        ("🐱", "Cat"),
        ("🦁", "Lion"),
        ("🐴", "Horse"),
        ("🦄", "Unicorn"),
        ("🐷", "Pig"),
        ("🐘", "Elephant"),
    ]
    .into_iter()
    .map(|(symbol, description)| SasEmoji {
        symbol: symbol.to_owned(),
        description: description.to_owned(),
    })
    .collect()
}

/// The three decimal numbers of a SAS, for the other side without emoji.
pub fn decimals() -> (u16, u16, u16) {
    (123, 456, 789)
}

/// The recovery key, as the core gives it once.
pub fn recovery_key() -> SecretString {
    SecretString::from(RECOVERY_KEY)
}
