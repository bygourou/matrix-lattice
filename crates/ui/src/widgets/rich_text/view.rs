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

use iced::Element;
use iced::widget::image::Handle;

use super::doc_widget::DocWidget;
use super::flow::flatten_with;
use super::model::Doc;
use crate::theme;

/// What a click on the rich text asks for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Target {
    /// A link or a pill: its href, as written in the body.
    Href(String),
    /// A hidden spoiler, by its id: the user wants to reveal it.
    Spoiler(u32),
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
    let tokens = theme::active();
    let images: BTreeMap<String, Handle> = doc
        .emoji_mxc_uris()
        .into_iter()
        .filter_map(|mxc| emoji(&mxc).map(|handle| (mxc, handle)))
        .collect();
    let flow = flatten_with(doc, &revealed, &|mxc| images.contains_key(mxc));
    // The flow holds what is drawn (revealed spoilers and loaded emoji included): its hash tells
    // the widget when the document changed, and its selection must then be dropped.
    let mut hasher = DefaultHasher::new();
    flow.hash(&mut hasher);
    let key = hasher.finish();
    Element::new(DocWidget::new(
        flow,
        key,
        tokens,
        Box::new(on_click),
        images,
    ))
}
