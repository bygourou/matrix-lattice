//! The data model of a formatted message body (5.5a, 5.5b): plain data, no iced types.
//!
//! [`parse`](super::parse::parse) builds a [`Doc`] from the sanitised HTML of core;
//! [`view`](super::view::rich_text) draws it. Adjacent inline runs with the same style, link
//! and spoiler are merged, so a run is the unit a widget span draws.

use super::emoji;

/// Most emoji of a message that is drawn big (emoji only).
pub const MAX_BIG_EMOJI: usize = 10;

/// The text a hidden spoiler reads as in [`Doc::plain_text_hiding_spoilers`].
pub const HIDDEN: &str = "[spoiler]";

/// A message body: a list of blocks, in order, and the number of spoilers in it.
///
/// Built with [`Doc::new`], which also works out whether the body is emoji only, once, so that
/// the view does not scan the body on every frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Doc {
    pub blocks: Vec<Block>,
    /// Spoilers of the body. A spoiler's id is its index in document order, `0..spoiler_count`.
    pub spoiler_count: u32,
    /// Set by [`Doc::new`] from `blocks`; see [`Doc::is_emoji_only`].
    emoji_only: bool,
}

/// A block-level element.
#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    /// A paragraph of inline runs.
    Paragraph(Vec<Inline>),
    /// A heading, `level` in `1..=6`.
    Heading { level: u8, inlines: Vec<Inline> },
    /// A block quote.
    Quote(Vec<Block>),
    /// A list. `start` is the number of the first item of an ordered list, when the markup
    /// gives one. `items` holds the blocks of each item.
    List {
        ordered: bool,
        start: Option<i64>,
        items: Vec<Vec<Block>>,
    },
    /// A preformatted block. `language` comes from a `language-xxx` class of the `code`.
    /// `highlight` holds the coloured segments of each line when the language is known and
    /// the block is small enough (see `highlight`); `text` is always the code as written.
    Code {
        language: Option<String>,
        text: String,
        highlight: Option<Vec<Vec<Segment>>>,
    },
    /// A horizontal rule.
    Rule,
}

/// An inline element of a paragraph or heading.
#[derive(Debug, Clone, PartialEq)]
pub enum Inline {
    /// A run of text in one style. `link` is the target of a link, if the run is one.
    /// `spoiler` is the id of the spoiler the run is in, if any.
    Text {
        text: String,
        style: Style,
        link: Option<String>,
        spoiler: Option<u32>,
    },
    /// A line break (`br`).
    Break,
    /// A matrix.to link to a user, a room or an event, drawn as a chip. `label` is its text,
    /// `href` the link as written (checked to be a matrix.to link).
    Pill {
        kind: PillKind,
        label: String,
        href: String,
    },
    /// A custom emoji. `label` is the text drawn in its place (`:name:`), `mxc` the `mxc://`
    /// URI of its image.
    Emoji { label: String, mxc: String },
}

/// What a matrix.to pill points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PillKind {
    User,
    Room,
    Event,
    /// `@room` in the text of a message that mentions the room. It points at no target.
    RoomMention,
}

/// The character style of a run. Nested tags add their style to the run inside them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub underline: bool,
    pub code: bool,
    /// The text colour of a `font color` or `span data-mx-color`, as red, green and blue.
    pub fg: Option<[u8; 3]>,
    /// The background of a `span data-mx-bg-color` (or `font data-mx-bg-color`).
    pub bg: Option<[u8; 3]>,
}

/// A piece of a code line, with the class of its syntax token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub text: String,
    pub token: Token,
}

/// The syntax classes a code segment is drawn with. Anything else is [`Token::Plain`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Token {
    #[default]
    Plain,
    Comment,
    Keyword,
    String,
    Number,
    Function,
    Type,
}

impl Doc {
    /// A body of `blocks` with `spoiler_count` spoilers. Works out whether it is emoji only.
    pub fn new(blocks: Vec<Block>, spoiler_count: u32) -> Self {
        let emoji_only = detect_emoji_only(&blocks);
        Self {
            blocks,
            spoiler_count,
            emoji_only,
        }
    }

    /// Whether the body has no block at all.
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// The text of the body, with no markup, for copy and search. Each paragraph, heading,
    /// list item and code block is a line, a line break is a newline, and a horizontal rule is
    /// left out. Quotes give their lines unmarked. Spoilers are shown, so a hidden body must not
    /// reach notifications or previews through this: they use [`Doc::plain_text_hiding_spoilers`].
    pub fn plain_text(&self) -> String {
        self.lines(false)
    }

    /// Like [`Doc::plain_text`], but each spoiler reads as [`HIDDEN`], whatever its length.
    /// This is the text for notifications and previews.
    pub fn plain_text_hiding_spoilers(&self) -> String {
        self.lines(true)
    }

    /// Whether the body is one paragraph of emoji and spaces only, at most
    /// [`MAX_BIG_EMOJI`] of them, with no spoiler. Such a message is drawn big. Computed by
    /// [`Doc::new`].
    pub fn is_emoji_only(&self) -> bool {
        self.emoji_only
    }

    /// The `mxc://` URIs of the custom emoji of the body, each once, in document order.
    pub fn emoji_mxc_uris(&self) -> Vec<String> {
        let mut out = Vec::new();
        for block in &self.blocks {
            collect_emoji(block, &mut out);
        }
        out
    }

    fn lines(&self, hide: bool) -> String {
        let mut lines = Vec::new();
        for block in &self.blocks {
            block_lines(block, hide, &mut lines);
        }
        lines.join("\n")
    }
}

/// Appends the lines of `block` to `lines`. Empty lines are left out.
fn block_lines(block: &Block, hide: bool, lines: &mut Vec<String>) {
    let mut push = |line: String| {
        if !line.is_empty() {
            lines.push(line);
        }
    };
    match block {
        Block::Paragraph(inlines) | Block::Heading { inlines, .. } => {
            push(inline_text(inlines, hide));
        }
        Block::Quote(blocks) => blocks
            .iter()
            .for_each(|block| block_lines(block, hide, lines)),
        Block::List { items, .. } => {
            for item in items {
                item.iter()
                    .for_each(|block| block_lines(block, hide, lines));
            }
        }
        Block::Code { text, .. } => push(text.clone()),
        Block::Rule => {}
    }
}

/// The text of a run of inlines, line breaks as newlines. With `hide`, each run of one
/// spoiler reads as [`HIDDEN`].
fn inline_text(inlines: &[Inline], hide: bool) -> String {
    let mut out = String::new();
    let mut hidden: Option<u32> = None;
    for inline in inlines {
        if let Inline::Text {
            spoiler: Some(id), ..
        } = inline
            && hide
        {
            if hidden != Some(*id) {
                out.push_str(HIDDEN);
                hidden = Some(*id);
            }
            continue;
        }
        hidden = None;
        match inline {
            Inline::Text { text, .. } => out.push_str(text),
            Inline::Break => out.push('\n'),
            Inline::Pill { label, .. } | Inline::Emoji { label, .. } => out.push_str(label),
        }
    }
    out
}

/// Whether `blocks` are one paragraph of emoji only (see [`Doc::is_emoji_only`]).
fn detect_emoji_only(blocks: &[Block]) -> bool {
    let [Block::Paragraph(inlines)] = blocks else {
        return false;
    };
    let mut text = String::new();
    let mut custom = 0;
    for inline in inlines {
        match inline {
            Inline::Text {
                text: run, spoiler, ..
            } => {
                if spoiler.is_some() {
                    return false;
                }
                text.push_str(run);
            }
            Inline::Emoji { .. } => custom += 1,
            Inline::Break | Inline::Pill { .. } => return false,
        }
    }
    match emoji::count(&text) {
        Some(count) => {
            let total = count + custom;
            total > 0 && total <= MAX_BIG_EMOJI
        }
        None => false,
    }
}

/// Appends the custom emoji of `block`, and of the blocks inside it, to `out`.
fn collect_emoji(block: &Block, out: &mut Vec<String>) {
    match block {
        Block::Paragraph(inlines) | Block::Heading { inlines, .. } => {
            for inline in inlines {
                if let Inline::Emoji { mxc, .. } = inline
                    && !out.contains(mxc)
                {
                    out.push(mxc.clone());
                }
            }
        }
        Block::Quote(blocks) => blocks.iter().for_each(|block| collect_emoji(block, out)),
        Block::List { items, .. } => {
            for item in items {
                item.iter().for_each(|block| collect_emoji(block, out));
            }
        }
        Block::Code { .. } | Block::Rule => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str) -> Inline {
        Inline::Text {
            text: text.to_owned(),
            style: Style::default(),
            link: None,
            spoiler: None,
        }
    }

    fn spoiler(text: &str, id: u32) -> Inline {
        Inline::Text {
            text: text.to_owned(),
            style: Style::default(),
            link: None,
            spoiler: Some(id),
        }
    }

    #[test]
    fn plain_text_separates_blocks_by_newlines() {
        let doc = Doc {
            blocks: vec![
                Block::Heading {
                    level: 1,
                    inlines: vec![run("Title")],
                },
                Block::Paragraph(vec![run("one"), Inline::Break, run("two")]),
                Block::Rule,
                Block::Quote(vec![Block::Paragraph(vec![run("quoted")])]),
                Block::List {
                    ordered: true,
                    start: None,
                    items: vec![vec![Block::Paragraph(vec![run("a")])], vec![]],
                },
                Block::Code {
                    language: Some("rust".to_owned()),
                    text: "let x = 1;".to_owned(),
                    highlight: None,
                },
            ],
            ..Doc::default()
        };
        assert_eq!(doc.plain_text(), "Title\none\ntwo\nquoted\na\nlet x = 1;");
    }

    #[test]
    fn empty_doc_has_no_text() {
        let doc = Doc::default();
        assert!(doc.is_empty());
        assert_eq!(doc.plain_text(), "");
    }

    #[test]
    fn a_rule_alone_is_not_text() {
        let doc = Doc {
            blocks: vec![Block::Rule],
            ..Doc::default()
        };
        assert!(!doc.is_empty());
        assert_eq!(doc.plain_text(), "");
    }

    #[test]
    fn hidden_spoilers_read_as_a_placeholder_once_per_spoiler() {
        let doc = Doc::new(
            vec![Block::Paragraph(vec![
                spoiler("secret", 0),
                spoiler(" more", 0),
                run(" open "),
                spoiler("two", 1),
            ])],
            2,
        );
        assert_eq!(doc.plain_text(), "secret more open two");
        assert_eq!(
            doc.plain_text_hiding_spoilers(),
            format!("{HIDDEN} open {HIDDEN}")
        );
    }

    #[test]
    fn emoji_only_paragraph_is_big() {
        let emoji_doc = |text: &str| Doc::new(vec![Block::Paragraph(vec![run(text)])], 0);
        assert!(emoji_doc("🦀").is_emoji_only());
        assert!(emoji_doc("🦀 🎉 ❤️").is_emoji_only());
        assert!(emoji_doc("👍🏽").is_emoji_only());
        assert!(!emoji_doc("").is_emoji_only());
        assert!(!emoji_doc("🦀 hi").is_emoji_only());
        assert!(!emoji_doc("🦀🦀🦀🦀🦀🦀🦀🦀🦀🦀🦀").is_emoji_only());
    }

    #[test]
    fn custom_emoji_count_towards_big_emoji_and_spoilers_never_do() {
        let doc = Doc::new(
            vec![Block::Paragraph(vec![
                Inline::Emoji {
                    label: ":ok:".to_owned(),
                    mxc: "mxc://x/ok".to_owned(),
                },
                run("🦀"),
            ])],
            0,
        );
        assert!(doc.is_emoji_only());
        let hidden = Doc::new(vec![Block::Paragraph(vec![spoiler("🦀", 0)])], 1);
        assert!(!hidden.is_emoji_only());
    }

    #[test]
    fn emoji_mxc_uris_are_listed_once_in_order() {
        let emoji = |mxc: &str| Inline::Emoji {
            label: ":e:".to_owned(),
            mxc: mxc.to_owned(),
        };
        let doc = Doc {
            blocks: vec![
                Block::Paragraph(vec![emoji("mxc://a/1"), emoji("mxc://a/2")]),
                Block::Quote(vec![Block::Paragraph(vec![emoji("mxc://a/1")])]),
            ],
            ..Doc::default()
        };
        assert_eq!(doc.emoji_mxc_uris(), vec!["mxc://a/1", "mxc://a/2"]);
    }
}
