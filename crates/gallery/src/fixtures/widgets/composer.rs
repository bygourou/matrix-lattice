//! Fixtures of the composer page (W5.6a): the starting text and whether the composer takes
//! input, for each fixture. Plain data, no network.

/// What the page starts with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Start {
    /// The text in the composer when the page opens.
    pub text: String,
    /// Whether the composer takes input.
    pub enabled: bool,
}

/// The starting state of the named fixture: `empty` (default), `draft`, `long`, `disabled`,
/// `multibyte`.
pub fn start(fixture: &str) -> Start {
    let (text, enabled) = match fixture {
        "draft" => (
            "Are we still on for lunch?\nI can do 12:30 if that works for you.".to_owned(),
            true,
        ),
        "long" => (
            (1..=14)
                .map(|n| {
                    format!("Line {n} of a long draft that wraps onto more than one row when the window is narrow.")
                })
                .collect::<Vec<_>>()
                .join("\n"),
            true,
        ),
        "disabled" => (
            "Sending is paused while the connection is down.".to_owned(),
            false,
        ),
        "multibyte" => ("Héllo 👋 日本語 — ça marche ✓".to_owned(), true),
        _ => (String::new(), true),
    };
    Start { text, enabled }
}
