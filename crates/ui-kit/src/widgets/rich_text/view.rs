//! Draws a [`Doc`] (5.5a, 5.5b, 5.5c) as ONE widget. [`flatten`] turns the document into rows (one
//! per paragraph line, code line, list item or rule), and [`DocWidget`] lays them out, draws them
//! and drives the selection, so a selection can run across blocks. Every colour, size and space
//! comes from the tokens.
//!
//! A hidden spoiler is a solid block (its text has the colour of its background), and a click
//! on it asks to reveal it. A pill is a span with a background, and a click on it is a link.
//! A code block with a known language is drawn with its token colours.
//!
//! Known gap (D24, closed by 5.13): the widget takes no focus, so a link is pointer-only. It
//! cannot be reached with Tab nor activated from the keyboard; the click is the only way in.

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use iced::widget::image::Handle;
use iced::{Color, Element};

use super::doc_widget::DocWidget;
use super::flow::{Look, flatten_look, flatten_with};
use super::model::{Block, Doc, Inline, Style};
use crate::theme;

/// What a click on the rich text asks for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Target {
    /// A link or a pill: its href, as written in the body.
    Href(String),
    /// A hidden spoiler, by its id: the user wants to reveal it.
    Spoiler(u32),
    /// The toggle of a code block, by its id: the user wants it collapsed or expanded.
    CodeToggle(u32),
}

/// Draws `doc`. `revealed(id)` says whether spoiler `id` is shown. A click on a link, a pill or
/// a hidden spoiler produces `on_click(target)`.
///
/// Cost: each call flattens the whole document and hashes the flow (O(document) per view). It is
/// not memoised: the flow is what the key is made of, and a memo would need its own key on the
/// document, the revealed spoilers and the tokens. The paragraphs themselves are kept by the
/// widget, so this cost only shows on very long bodies.
pub fn rich_text<'a, M: 'a>(
    doc: &'a Doc,
    revealed: impl Fn(u32) -> bool + 'a,
    on_click: impl Fn(Target) -> M + 'a,
) -> Element<'a, M> {
    rich_text_with_emoji(doc, revealed, on_click, &|_| None)
}

/// Draws `doc` like [`rich_text`], with its custom emoji drawn as images: `emoji(mxc)` is the
/// loaded image of an emoji, `None` while it loads or when it failed (the emoji is then its
/// `:name:` text). Only the emoji of `doc` are asked for.
pub fn rich_text_with_emoji<'a, M: 'a>(
    doc: &'a Doc,
    revealed: impl Fn(u32) -> bool + 'a,
    on_click: impl Fn(Target) -> M + 'a,
    emoji: &dyn Fn(&str) -> Option<Handle>,
) -> Element<'a, M> {
    rich_text_with_look(doc, revealed, on_click, emoji, &|_| false, Look::default())
}

/// Draws `doc` like [`rich_text_with_emoji`], laid out as `look` says (big emoji, numbered code
/// lines, collapsed long code). `flipped(id)` says whether the code block `id` is toggled away
/// from the state `look` gives it.
pub fn rich_text_with_look<'a, M: 'a>(
    doc: &'a Doc,
    revealed: impl Fn(u32) -> bool + 'a,
    on_click: impl Fn(Target) -> M + 'a,
    emoji: &dyn Fn(&str) -> Option<Handle>,
    flipped: &dyn Fn(u32) -> bool,
    look: Look,
) -> Element<'a, M> {
    let tokens = theme::active();
    let images: BTreeMap<String, Handle> = doc
        .emoji_mxc_uris()
        .into_iter()
        .filter_map(|mxc| emoji(&mxc).map(|handle| (mxc, handle)))
        .collect();
    let flow = flatten_look(
        doc,
        &revealed,
        &|mxc| images.contains_key(mxc),
        flipped,
        look,
    );
    // The flow holds what is drawn (revealed spoilers and loaded emoji included): its hash tells
    // the widget when the document changed, and its selection must then be dropped.
    let mut hasher = DefaultHasher::new();
    flow.hash(&mut hasher);
    let key = hasher.finish();
    Element::new(DocWidget::new(
        flow,
        key,
        tokens,
        Some(Box::new(on_click)),
        images,
    ))
}

/// Draws `text` as plain text in `colour`, selectable with the mouse (drag, double click, Ctrl+C).
/// Markup in `text` is shown as written, line breaks are kept, and nothing in it is a link, a
/// spoiler or an emoji.
pub fn plain_selectable<'a, M: 'a>(text: &str, colour: Color) -> Element<'a, M> {
    let mut tokens = (*theme::active()).clone();
    tokens.colors.text_primary = colour;
    let doc = plain_doc(text);
    let flow = flatten_with(&doc, &|_| false, &|_| false);
    // The same key as rich_text_with_emoji: the flow tells the widget when the text changed.
    let mut hasher = DefaultHasher::new();
    flow.hash(&mut hasher);
    let key = hasher.finish();
    Element::new(DocWidget::new(
        flow,
        key,
        Arc::new(tokens),
        None,
        BTreeMap::new(),
    ))
}

/// One paragraph holding `text` as written, its lines separated by breaks. Not parsed: markup
/// stays text and URLs are not links (an error message is read, not followed).
fn plain_doc(text: &str) -> Doc {
    let mut inlines = Vec::new();
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            inlines.push(Inline::Break);
        }
        inlines.push(Inline::Text {
            text: line.to_owned(),
            style: Style::default(),
            link: None,
            spoiler: None,
        });
    }
    Doc::new(vec![Block::Paragraph(inlines)], 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_doc_keeps_markup_and_urls_as_text() {
        let doc = plain_doc("<b>&\nsee https://x.org");
        let Block::Paragraph(inlines) = &doc.blocks[0] else {
            panic!("one paragraph");
        };
        assert_eq!(inlines.len(), 3);
        assert!(matches!(&inlines[0], Inline::Text { text, link: None, .. } if text == "<b>&"));
        assert!(matches!(inlines[1], Inline::Break));
        assert!(
            matches!(&inlines[2], Inline::Text { text, link: None, .. } if text == "see https://x.org")
        );
    }
}
