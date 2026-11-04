//! Fixtures for the emoji page (W5.2b): lines of text, each with its size in pixels.

/// One line of the page: its text and font size.
pub struct Line {
    pub text: &'static str,
    pub size: f32,
}

/// The lines of `fixture`: `basic` (a sentence with emoji at body size), `big` (emoji only,
/// 48 px) or `mixed_text` (Latin, CJK and emoji). An unknown name gives `basic`.
pub fn lines(fixture: &str) -> Vec<Line> {
    match fixture {
        "big" => vec![Line {
            // Grinning face, red heart, thumbs up with medium skin tone, French flag,
            // technologist (ZWJ sequence).
            text: "\u{1F600} \u{2764}\u{FE0F} \u{1F44D}\u{1F3FD} \u{1F1EB}\u{1F1F7} \u{1F9D1}\u{200D}\u{1F4BB}",
            size: 48.0,
        }],
        "mixed_text" => vec![
            Line {
                text: "Latin text, then emoji \u{1F600} and back to text.",
                size: 16.0,
            },
            Line {
                text: "\u{4F60}\u{597D}\u{4E16}\u{754C} (\u{4F60}\u{597D}\u{4E16}\u{754C}) \u{1F44D}",
                size: 16.0,
            },
        ],
        _ => vec![Line {
            text: "Emoji in a sentence: \u{1F600} \u{2764}\u{FE0F} \u{1F44D}\u{1F3FD} \u{1F1EB}\u{1F1F7} \u{1F9D1}\u{200D}\u{1F4BB}",
            size: 16.0,
        }],
    }
}
