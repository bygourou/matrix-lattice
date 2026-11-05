//! Formatted message bodies (5.5a): the sanitised HTML that core puts in `formatted_html`,
//! read into a [`Doc`] with [`parse`] and drawn with [`rich_text`].
//!
//! Only the view reads HTML-derived content, and it never runs markup: a link keeps its
//! target only when the scheme is safe (see `parse`). Spoilers, pills and custom emoji come
//! in 5.5b.

mod model;
mod parse;
mod view;

pub use model::{Block, Doc, Inline, Style};
pub use parse::parse;
pub use view::rich_text;
