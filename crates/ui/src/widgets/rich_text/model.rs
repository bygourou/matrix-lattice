//! The data model of a formatted message body (5.5a): plain data, no iced types.
//!
//! [`parse`](super::parse::parse) builds a [`Doc`] from the sanitised HTML of core;
//! [`view`](super::view::rich_text) draws it. Adjacent inline runs with the same style and
//! link are merged, so a run is the unit a widget span draws.

/// A message body: a list of blocks, in order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Doc {
    pub blocks: Vec<Block>,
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
    Code {
        language: Option<String>,
        text: String,
    },
    /// A horizontal rule.
    Rule,
}

/// An inline element of a paragraph or heading.
#[derive(Debug, Clone, PartialEq)]
pub enum Inline {
    /// A run of text in one style. `link` is the target of a link, if the run is one.
    Text {
        text: String,
        style: Style,
        link: Option<String>,
    },
    /// A line break (`br`).
    Break,
}

/// The character style of a run. Nested tags add their style to the run inside them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub underline: bool,
    pub code: bool,
}

impl Doc {
    /// Whether the body has no block at all.
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// The text of the body, with no markup, for copy, search and notification previews.
    /// Each paragraph, heading, list item and code block is a line, a line break is a
    /// newline, and a horizontal rule is left out. Quotes give their lines unmarked.
    pub fn plain_text(&self) -> String {
        let mut lines = Vec::new();
        for block in &self.blocks {
            block_lines(block, &mut lines);
        }
        lines.join("\n")
    }
}

/// Appends the lines of `block` to `lines`. Empty lines are left out.
fn block_lines(block: &Block, lines: &mut Vec<String>) {
    let mut push = |line: String| {
        if !line.is_empty() {
            lines.push(line);
        }
    };
    match block {
        Block::Paragraph(inlines) | Block::Heading { inlines, .. } => push(inline_text(inlines)),
        Block::Quote(blocks) => blocks.iter().for_each(|block| block_lines(block, lines)),
        Block::List { items, .. } => {
            for item in items {
                item.iter().for_each(|block| block_lines(block, lines));
            }
        }
        Block::Code { text, .. } => push(text.clone()),
        Block::Rule => {}
    }
}

/// The text of a run of inlines, line breaks as newlines.
fn inline_text(inlines: &[Inline]) -> String {
    let mut out = String::new();
    for inline in inlines {
        match inline {
            Inline::Text { text, .. } => out.push_str(text),
            Inline::Break => out.push('\n'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str) -> Inline {
        Inline::Text {
            text: text.to_owned(),
            style: Style::default(),
            link: None,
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
                },
            ],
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
        };
        assert!(!doc.is_empty());
        assert_eq!(doc.plain_text(), "");
    }
}
