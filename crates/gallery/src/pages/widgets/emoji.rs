//! Gallery page of the emoji rendering (W5.2b): text set in Inter, with emoji left to font
//! fallback, which reaches the bundled Twemoji. The test at the bottom proves the headless
//! renderer draws the colour glyphs (decision D23).

use iced::Element;
use iced::widget::{column, text};
use ui::theme::fonts::SANS;

use crate::fixtures::widgets::emoji::{Line, lines};
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `basic`, `big` and `mixed_text`.
pub fn page() -> Page {
    Page {
        name: "emoji",
        fixtures: &["basic", "big", "mixed_text"],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    Box::new(EmojiPage {
        lines: lines(fixture),
    })
}

/// The page: one text per fixture line.
struct EmojiPage {
    lines: Vec<Line>,
}

impl PageView for EmojiPage {
    fn view(&self) -> Element<'_, PageMsg> {
        let items: Vec<Element<'_, PageMsg>> = self
            .lines
            .iter()
            .map(|line| text(line.text).font(SANS).size(line.size).into())
            .collect();
        column(items).spacing(8).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness;

    /// Fewest pixels that must be clearly coloured (max - min channel above 60) in the
    /// `big` fixture. Grey text, black or white, never reaches it.
    const MIN_COLOURED: usize = 1000;

    /// Pixels whose channels differ by more than 60: the coloured emoji, not grey text.
    fn coloured_pixels(rgba: &[u8]) -> usize {
        rgba.as_chunks::<4>()
            .0
            .iter()
            .filter(|px| {
                let max = px[0].max(px[1]).max(px[2]);
                let min = px[0].min(px[1]).min(px[2]);
                max - min > 60
            })
            .count()
    }

    #[test]
    fn emoji_page_renders_colour_glyphs() {
        let big = build("big");
        let (_, _, rgba) = harness::pixels(big.as_ref(), false).expect("render emoji/big");
        let coloured = coloured_pixels(&rgba);
        assert!(
            coloured >= MIN_COLOURED,
            "emoji/big has {coloured} coloured pixels, expected at least {MIN_COLOURED}: \
             the colour glyphs are not drawn"
        );

        let plain = EmojiPage {
            lines: vec![Line {
                text: "Hello world, plain ASCII.",
                size: 48.0,
            }],
        };
        let (_, _, rgba) = harness::pixels(&plain, false).expect("render plain ASCII");
        assert_eq!(coloured_pixels(&rgba), 0, "plain ASCII has coloured pixels");
    }
}
