//! Formatted message bodies (5.5a, 5.5b): the sanitised HTML that core puts in `formatted_html`,
//! read into a [`Doc`] with [`parse`] and drawn with [`rich_text`].
//!
//! Only the view reads HTML-derived content, and it never runs markup: a link keeps its
//! target only when the scheme is safe (see `parse`). Spoilers are hidden until the user
//! reveals them, matrix.to links are pills, custom emoji are drawn as their image (their
//! `:name:` text while it loads or when it failed), an emoji-only body is drawn big, and code
//! blocks with a known language are highlighted (see `highlight`). Emoji recognition lives in
//! `emoji`.

mod doc_widget;
pub(crate) mod emoji;
mod flow;
mod highlight;
mod model;
mod parse;
mod select;
mod view;

pub use flow::Look;
pub use highlight::prewarm;
pub use model::{Block, Doc, Inline, PillKind, Segment, Style, Token};
pub(crate) use parse::{find_urls, has_room_mention, may_hold_url};
pub use parse::{parse, parse_mentions};
pub use view::{Target, plain_selectable, rich_text, rich_text_with_emoji, rich_text_with_look};
