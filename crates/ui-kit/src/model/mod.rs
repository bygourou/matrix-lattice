//! What the screens and the app share without naming each other (step 7 of the crate split):
//! the accounts the screens show, the requests a screen makes of the app ([`AppRequest`]), and
//! the host API of the extension registries ([`extensions`]).
//!
//! A screen's view returns its own `Message`; the app maps it into its root message. Whatever a
//! screen asks of the app beyond its own state travels as an [`AppRequest`] inside the screen's
//! `Message`, and whatever an extension emits travels as an opaque [`ExtMessage`] that only the
//! app reads.

pub mod accounts;
pub mod extensions;

pub use accounts::{AccountKey, AccountSummary};
pub use extensions::{ExtCtx, ExtMessage};

/// A request of a screen to the app, outside the screen's own state. The screen carries it in
/// its `Message` (an `App(AppRequest)` variant); the app unwraps it into its root message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppRequest {
    /// Shows the account with this key (the account switcher).
    SwitchAccount(AccountKey),
    /// Starts adding an account from the auth screen.
    AddAccount,
    /// Opens the quick switcher.
    OpenQuickSwitcher,
}

/// The issues page of the project, where the Report an issue link goes and the feedback dialog
/// links too.
pub fn issue_url() -> String {
    format!("{}/issues", brand::APP_URL)
}
