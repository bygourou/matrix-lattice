//! Fixtures for the i18n page (W5.11a): the language the page starts in, and the counts of the
//! plural sample. No network.

/// The fixture that starts in the pseudo-locale, to check the QA rendering of a page.
pub const PSEUDO: &str = "pseudo";

/// The counts of the plural sample: zero, one and many.
pub const COUNTS: [usize; 3] = [0, 1, 3];

/// The language a fixture starts in. The language is process-wide, so the page sets it when
/// it is built, as the app does at start-up.
pub fn start_language(fixture: &str) -> &'static str {
    if fixture == PSEUDO { "en-XA" } else { "en" }
}
