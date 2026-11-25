//! The flat form of a [`Doc`] (5.5c): the rows a rich text draws and a selection covers, without
//! iced types. A row is one line of text (a paragraph line, the first line of a list item, a code
//! line) or a rule. Its runs carry what the widget draws them with: the style, the syntax token and
//! the role (a link, a pill, a hidden spoiler). The containers a row sits in (block quotes, list
//! items) are its frames, outermost first.
//!
//! [`flatten`] is pure: the same doc and spoiler state give the same flow, and a flow hashes the
//! same, which is how the widget knows that its layout is still valid.

use super::model::{Block, Doc, HIDDEN, Inline, Segment, Style, Token};
use super::parse::matrix_to_target;
use super::select::Line;

/// Marker of an unordered list item.
const BULLET: &str = "\u{2022}";

/// A code block of this many lines or more is collapsed (when the look collapses code), as in
/// Element: `split("\n").length >= 5`.
pub const COLLAPSE_MIN_LINES: usize = 5;

/// The lines a collapsed code block still shows, above its toggle.
pub const COLLAPSED_CODE_LINES: usize = 4;

/// The rows of a document, in order. `lines[i]` is the selection line of `rows[i]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Flow {
    pub rows: Vec<Row>,
    pub lines: Vec<Line>,
}

/// One row of the flow: a line of text, or a rule when `rule` is set (then it has no runs).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Row {
    /// The containers the row is in, outermost first.
    pub frames: Vec<Frame>,
    /// The space above the row.
    pub gap: Gap,
    pub size: TextSize,
    /// Set for a line of a code block.
    pub code: Option<Code>,
    pub rule: bool,
    pub runs: Vec<Run>,
}

/// The space above a row. `Large` separates blocks (the top level and inside a quote), `Small`
/// separates the blocks and the items of a list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Gap {
    #[default]
    None,
    Small,
    Large,
}

/// The text size class of a row.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum TextSize {
    #[default]
    Body,
    /// An emoji-only message, drawn big.
    Big,
    /// A line of a code block.
    Code,
    /// A heading of this level, `1..=6`.
    Heading(u8),
}

/// A container a row sits in.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Frame {
    /// A block quote, by its id (unique in the document): the widget draws one bar per quote.
    Quote(u32),
    /// A list item. `marker` is its marker (`•`, `3.`). `shown` is set on the first row of the
    /// item only: that row draws the marker, the others only keep the indent.
    Item { marker: String, shown: bool },
}

/// A line of a code block. `id` is unique in the document, `first` and `last` mark the ends of
/// the block (its box is drawn around them).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Code {
    pub id: u32,
    pub first: bool,
    pub last: bool,
    /// The line number in its block, from 1, when the line numbers are shown.
    pub number: Option<u32>,
}

/// How a document is flattened, from the display switches: whether an emoji-only message is
/// drawn big, whether the lines of a code block are numbered, and whether a code block with no
/// language is highlighted from its first line (a shebang). A long code block is collapsed behind
/// a toggle when `collapse_code` is set; `expand_code` is the state a block starts in (the user's
/// toggles flip it per block). `pill_avatar` draws an avatar at the start of each pill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    pub big_emoji: bool,
    pub line_numbers: bool,
    pub syntax_detection: bool,
    pub collapse_code: bool,
    pub expand_code: bool,
    pub pill_avatar: bool,
}

impl Default for Look {
    /// The settings' defaults: big emoji, numbered code lines, no detection of the language, no
    /// collapsed code (only the timeline collapses it), avatars on the pills.
    fn default() -> Self {
        Self {
            big_emoji: true,
            line_numbers: true,
            syntax_detection: false,
            collapse_code: false,
            expand_code: false,
            pill_avatar: true,
        }
    }
}

/// A piece of text of a row, in one style and with one role.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Run {
    pub text: String,
    pub style: Style,
    /// The syntax colour of a code line. `Plain` elsewhere.
    pub token: Token,
    pub role: Role,
}

/// What a run is, for drawing and for a click.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Role {
    Text,
    /// A link, by its href.
    Link(String),
    /// A pill, by its matrix.to href.
    Pill(String),
    /// The avatar of the pill it starts: a circle over its placeholder, drawn with the initials
    /// of `name` (the label) and the colours of `id` (the matrix id the href points at). A click
    /// is a click on the pill (`href`), and a copy gives nothing.
    PillAvatar {
        href: String,
        id: String,
        name: String,
    },
    /// The toggle of the code block `id`. `expanded` is the state the block is in: the toggle is
    /// then drawn as "Collapse", otherwise as "Expand". A copy gives nothing.
    Toggle {
        id: u32,
        expanded: bool,
    },
    /// A spoiler that is hidden, by its id.
    Hidden(u32),
    /// A custom emoji. Drawn as its image when `image` is set: its run is then the
    /// [`EMOJI_PLACEHOLDER`], the box the image is drawn over, and a copy gives `label`. Without
    /// an image it is drawn as its `label` text (`:name:`), while the image loads or when it fails.
    Emoji {
        label: String,
        mxc: String,
        image: bool,
    },
}

/// The text of the run of a custom emoji drawn as an image: one em space, the width of the box the
/// image is drawn in (the widget draws it over the span, it does not reserve the width itself).
pub const EMOJI_PLACEHOLDER: &str = "\u{2003}";

/// Flattens `doc` with no custom emoji drawn as images. `revealed(id)` says whether spoiler `id`
/// is shown.
#[cfg(test)]
pub fn flatten(doc: &Doc, revealed: &dyn Fn(u32) -> bool) -> Flow {
    flatten_with(doc, revealed, &|_| false)
}

/// Flattens `doc`, drawing each custom emoji as an image when `has_image(mxc)` says its image is
/// loaded (see [`Role::Emoji`]). The image state is part of the flow, so a loaded image is a new
/// flow, and the widget lays it out again.
pub fn flatten_with(
    doc: &Doc,
    revealed: &dyn Fn(u32) -> bool,
    has_image: &dyn Fn(&str) -> bool,
) -> Flow {
    flatten_look(doc, revealed, has_image, &|_| false, Look::default())
}

/// Flattens `doc` like [`flatten_with`], laid out as `look` says. `flipped(id)` says whether the
/// code block `id` is toggled away from the state `look.expand_code` gives it.
pub fn flatten_look(
    doc: &Doc,
    revealed: &dyn Fn(u32) -> bool,
    has_image: &dyn Fn(&str) -> bool,
    flipped: &dyn Fn(u32) -> bool,
    look: Look,
) -> Flow {
    let mut flat = Flatten {
        flow: Flow::default(),
        open: Vec::new(),
        gap: Gap::None,
        block_index: 0,
        next_id: 0,
        big: look.big_emoji && doc.is_emoji_only(),
        line_numbers: look.line_numbers,
        syntax_detection: look.syntax_detection,
        collapse_code: look.collapse_code,
        expand_code: look.expand_code,
        pill_avatar: look.pill_avatar,
        revealed,
        has_image,
        flipped,
    };
    for (index, block) in doc.blocks.iter().enumerate() {
        flat.block_index = index;
        if index > 0 {
            flat.gap = Gap::Large;
        }
        flat.block(block);
    }
    flat.flow
}

/// A container still open while its blocks are flattened.
struct Open {
    frame: Frame,
    /// Whether a row has been emitted inside it: an item shows its marker on its first row only.
    emitted: bool,
}

struct Flatten<'r> {
    flow: Flow,
    open: Vec<Open>,
    /// The gap of the next row emitted. Taken by that row.
    gap: Gap,
    block_index: usize,
    next_id: u32,
    big: bool,
    line_numbers: bool,
    syntax_detection: bool,
    collapse_code: bool,
    expand_code: bool,
    pill_avatar: bool,
    revealed: &'r dyn Fn(u32) -> bool,
    has_image: &'r dyn Fn(&str) -> bool,
    flipped: &'r dyn Fn(u32) -> bool,
}

impl Flatten<'_> {
    fn fresh_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    /// Flattens `blocks`, separated by `between`. The first block takes the gap already set.
    fn blocks(&mut self, blocks: &[Block], between: Gap) {
        for (index, block) in blocks.iter().enumerate() {
            if index > 0 {
                self.gap = between;
            }
            self.block(block);
        }
    }

    fn block(&mut self, block: &Block) {
        match block {
            Block::Paragraph(inlines) => {
                let size = if self.big {
                    TextSize::Big
                } else {
                    TextSize::Body
                };
                self.inlines(inlines, size);
            }
            Block::Heading { level, inlines } => self.inlines(inlines, TextSize::Heading(*level)),
            Block::Quote(blocks) => {
                let id = self.fresh_id();
                self.open.push(Open {
                    frame: Frame::Quote(id),
                    emitted: false,
                });
                self.blocks(blocks, Gap::Large);
                self.open.pop();
            }
            Block::List {
                ordered,
                start,
                items,
            } => {
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        self.gap = Gap::Small;
                    }
                    let marker = if *ordered {
                        ordinal_marker(start.unwrap_or(1), index)
                    } else {
                        BULLET.to_owned()
                    };
                    self.open.push(Open {
                        frame: Frame::Item {
                            marker,
                            shown: false,
                        },
                        emitted: false,
                    });
                    self.blocks(item, Gap::Small);
                    // An empty item still shows its marker.
                    if !self.open.last().is_some_and(|open| open.emitted) {
                        self.emit(Vec::new(), TextSize::Body, None, false);
                    }
                    self.open.pop();
                }
            }
            Block::Code {
                language,
                text,
                highlight,
            } => {
                // A block with no language is drawn highlighted only when its first line names
                // a syntax and the switch is on.
                let highlight = if language.is_none() && !self.syntax_detection {
                    None
                } else {
                    highlight.as_deref()
                };
                self.code(text, highlight);
            }
            Block::Rule => self.emit(Vec::new(), TextSize::Body, None, true),
        }
    }

    /// The rows of a paragraph or heading: a line break ends a row.
    fn inlines(&mut self, inlines: &[Inline], size: TextSize) {
        let mut runs = Vec::new();
        let mut rows = 0usize;
        for inline in inlines {
            match inline {
                Inline::Break => {
                    self.emit(std::mem::take(&mut runs), size, None, false);
                    rows += 1;
                }
                Inline::Text {
                    text,
                    style,
                    link,
                    spoiler,
                } => runs.push(Run {
                    text: text.clone(),
                    style: *style,
                    token: Token::Plain,
                    role: self.role(link.as_deref(), *spoiler),
                }),
                Inline::Pill { label, href, .. } => {
                    if self.pill_avatar {
                        let id = matrix_to_target(href).map_or_else(|| label.clone(), |(_, id)| id);
                        runs.push(Run {
                            text: EMOJI_PLACEHOLDER.to_owned(),
                            style: Style::default(),
                            token: Token::Plain,
                            role: Role::PillAvatar {
                                href: href.clone(),
                                id,
                                name: label.trim().to_owned(),
                            },
                        });
                    }
                    runs.push(Run {
                        text: format!(" {label} "),
                        style: Style {
                            bold: true,
                            ..Style::default()
                        },
                        token: Token::Plain,
                        role: Role::Pill(href.clone()),
                    });
                }
                Inline::Emoji { label, mxc } => {
                    let image = (self.has_image)(mxc);
                    runs.push(Run {
                        text: if image {
                            EMOJI_PLACEHOLDER.to_owned()
                        } else {
                            label.clone()
                        },
                        style: Style::default(),
                        token: Token::Plain,
                        role: Role::Emoji {
                            label: label.clone(),
                            mxc: mxc.clone(),
                            image,
                        },
                    });
                }
            }
        }
        // A trailing line break does not add a row; an empty paragraph still has one.
        if !runs.is_empty() || rows == 0 {
            self.emit(runs, size, None, false);
        }
    }

    /// One row per line of a code block, all with the same id.
    fn code(&mut self, text: &str, highlight: Option<&[Vec<Segment>]>) {
        let id = self.fresh_id();
        let lines: Vec<Vec<Run>> = match highlight {
            Some(lines) => lines
                .iter()
                .map(|line| {
                    line.iter()
                        .map(|segment| Run {
                            text: segment.text.clone(),
                            style: Style::default(),
                            token: segment.token,
                            role: Role::Text,
                        })
                        .collect()
                })
                .collect(),
            None => text
                .split('\n')
                .map(|line| {
                    if line.is_empty() {
                        Vec::new()
                    } else {
                        vec![Run {
                            text: line.to_owned(),
                            style: Style::default(),
                            token: Token::Plain,
                            role: Role::Text,
                        }]
                    }
                })
                .collect(),
        };
        // A long block is collapsed unless it is expanded: the switch says where it starts, and
        // the user's toggle flips it. The toggle is the last row of a long block.
        let collapsible = self.collapse_code && lines.len() >= COLLAPSE_MIN_LINES;
        let expanded = self.expand_code != (self.flipped)(id);
        let shown = if collapsible && !expanded {
            COLLAPSED_CODE_LINES
        } else {
            lines.len()
        };
        let last = shown.saturating_sub(1);
        for (index, runs) in lines.into_iter().take(shown).enumerate() {
            let code = Code {
                id,
                first: index == 0,
                last: index == last && !collapsible,
                number: self
                    .line_numbers
                    .then_some((index as u32).saturating_add(1)),
            };
            self.emit(runs, TextSize::Code, Some(code), false);
        }
        if collapsible {
            let toggle = Code {
                id,
                first: false,
                last: true,
                number: None,
            };
            let runs = vec![Run {
                text: EMOJI_PLACEHOLDER.to_owned(),
                style: Style::default(),
                token: Token::Plain,
                role: Role::Toggle { id, expanded },
            }];
            self.emit(runs, TextSize::Code, Some(toggle), false);
        }
    }

    fn role(&self, link: Option<&str>, spoiler: Option<u32>) -> Role {
        if let Some(id) = spoiler
            && !(self.revealed)(id)
        {
            return Role::Hidden(id);
        }
        match link {
            Some(href) => Role::Link(href.to_owned()),
            None => Role::Text,
        }
    }

    /// Appends a row with the open frames, and takes the pending gap.
    fn emit(&mut self, runs: Vec<Run>, size: TextSize, code: Option<Code>, rule: bool) {
        let mut frames = Vec::with_capacity(self.open.len());
        for open in &mut self.open {
            match &open.frame {
                Frame::Quote(id) => frames.push(Frame::Quote(*id)),
                Frame::Item { marker, .. } => {
                    frames.push(Frame::Item {
                        marker: marker.clone(),
                        shown: !open.emitted,
                    });
                    open.emitted = true;
                }
            }
        }
        let gap = std::mem::take(&mut self.gap);
        let line = selection_line(&frames, &runs, code.is_some(), self.block_index);
        self.flow.lines.push(line);
        self.flow.rows.push(Row {
            frames,
            gap,
            size,
            code,
            rule,
            runs,
        });
    }
}

/// The selection line of a row: its shown markers as a prefix, its text, and the copies of the
/// hidden spoilers (the placeholder, once per spoiler) and of the pills (the label). The avatars
/// and the code toggles copy nothing.
fn selection_line(frames: &[Frame], runs: &[Run], keep_empty: bool, block: usize) -> Line {
    let mut prefix = String::new();
    for frame in frames {
        if let Frame::Item {
            marker,
            shown: true,
        } = frame
        {
            prefix.push_str(marker);
            prefix.push(' ');
        }
    }
    let mut text = String::new();
    let mut copies = Vec::new();
    let mut hidden_before: Option<u32> = None;
    for run in runs {
        let start = text.len();
        text.push_str(&run.text);
        let range = start..text.len();
        // An empty run neither copies nor breaks the group of the spoiler around it.
        if range.is_empty() {
            continue;
        }
        let hidden = match run.role {
            Role::Hidden(id) => Some(id),
            _ => None,
        };
        match (hidden, &run.role) {
            (Some(id), _) => {
                // The runs of one spoiler copy the placeholder once, on the first.
                let copy = if hidden_before == Some(id) {
                    String::new()
                } else {
                    HIDDEN.to_owned()
                };
                copies.push((range, copy));
            }
            (None, Role::Pill(_)) => copies.push((range, run.text.trim().to_owned())),
            (None, Role::PillAvatar { .. } | Role::Toggle { .. }) => {
                copies.push((range, String::new()));
            }
            (
                None,
                Role::Emoji {
                    label, image: true, ..
                },
            ) => copies.push((range, label.clone())),
            _ => {}
        }
        hidden_before = hidden;
    }
    Line {
        prefix,
        text,
        copies,
        block,
        keep_empty,
    }
}

/// The marker of the item at `index` of an ordered list starting at `start`. Saturates at the
/// bounds of `i64` instead of overflowing.
pub fn ordinal_marker(start: i64, index: usize) -> String {
    let offset = i64::try_from(index).unwrap_or(i64::MAX);
    format!("{}.", start.saturating_add(offset))
}

#[cfg(test)]
mod tests {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    use super::super::select::{Pos, Selection, copy_text, selected_text};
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

    fn para(text: &str) -> Block {
        Block::Paragraph(vec![run(text)])
    }

    fn doc(blocks: Vec<Block>) -> Doc {
        Doc::new(blocks, 0)
    }

    fn hide_all(_: u32) -> bool {
        false
    }

    fn texts(flow: &Flow) -> Vec<String> {
        flow.lines.iter().map(|line| line.text.clone()).collect()
    }

    fn whole(flow: &Flow) -> Selection {
        let last = flow.lines.len().saturating_sub(1);
        Selection {
            anchor: Pos { line: 0, byte: 0 },
            focus: Pos {
                line: last,
                byte: flow.lines.get(last).map_or(0, |line| line.text.len()),
            },
        }
    }

    #[test]
    fn a_paragraph_is_one_row_with_its_runs() {
        let flow = flatten(&doc(vec![para("hello")]), &hide_all);
        assert_eq!(flow.rows.len(), 1);
        assert_eq!(flow.rows[0].runs[0].text, "hello");
        assert_eq!(flow.rows[0].gap, Gap::None);
        assert_eq!(flow.lines[0].block, 0);
    }

    #[test]
    fn breaks_split_a_paragraph_without_a_gap() {
        let block = Block::Paragraph(vec![run("one"), Inline::Break, run("two")]);
        let flow = flatten(&doc(vec![block]), &hide_all);
        assert_eq!(texts(&flow), vec!["one", "two"]);
        assert_eq!(flow.rows[1].gap, Gap::None);
    }

    #[test]
    fn a_trailing_break_adds_no_row() {
        let block = Block::Paragraph(vec![run("a"), Inline::Break]);
        assert_eq!(texts(&flatten(&doc(vec![block]), &hide_all)), vec!["a"]);
    }

    #[test]
    fn blocks_are_separated_by_large_gaps() {
        let flow = flatten(&doc(vec![para("a"), para("b")]), &hide_all);
        let gaps: Vec<Gap> = flow.rows.iter().map(|row| row.gap).collect();
        assert_eq!(gaps, vec![Gap::None, Gap::Large]);
        assert_eq!(flow.lines[1].block, 1);
    }

    #[test]
    fn list_items_show_their_marker_on_their_first_row_only() {
        let list = Block::List {
            ordered: true,
            start: Some(3),
            items: vec![vec![para("a"), para("b")], vec![para("c")]],
        };
        let flow = flatten(&doc(vec![list]), &hide_all);
        assert_eq!(texts(&flow), vec!["a", "b", "c"]);
        let prefixes: Vec<&str> = flow.lines.iter().map(|l| l.prefix.as_str()).collect();
        assert_eq!(prefixes, vec!["3. ", "", "4. "]);
        let gaps: Vec<Gap> = flow.rows.iter().map(|row| row.gap).collect();
        assert_eq!(gaps, vec![Gap::None, Gap::Small, Gap::Small]);
    }

    #[test]
    fn an_item_starting_with_a_nested_list_shows_both_markers_on_one_row() {
        let inner = Block::List {
            ordered: true,
            start: None,
            items: vec![vec![para("x")]],
        };
        let outer = Block::List {
            ordered: false,
            start: None,
            items: vec![vec![inner]],
        };
        let flow = flatten(&doc(vec![outer]), &hide_all);
        assert_eq!(flow.rows.len(), 1);
        assert_eq!(flow.lines[0].prefix, "\u{2022} 1. ");
        assert_eq!(flow.rows[0].frames.len(), 2);
    }

    #[test]
    fn an_empty_item_still_has_a_marker_row() {
        let list = Block::List {
            ordered: false,
            start: None,
            items: vec![vec![]],
        };
        let flow = flatten(&doc(vec![list]), &hide_all);
        assert_eq!(flow.rows.len(), 1);
        assert_eq!(flow.lines[0].prefix, "\u{2022} ");
        assert!(flow.rows[0].runs.is_empty());
    }

    #[test]
    fn quotes_get_their_own_ids() {
        let flow = flatten(
            &doc(vec![
                Block::Quote(vec![para("a")]),
                Block::Quote(vec![para("b")]),
            ]),
            &hide_all,
        );
        let ids: Vec<u32> = flow
            .rows
            .iter()
            .filter_map(|row| match row.frames.first() {
                Some(Frame::Quote(id)) => Some(*id),
                _ => None,
            })
            .collect();
        assert_eq!(ids.len(), 2);
        assert_ne!(ids[0], ids[1]);
    }

    #[test]
    fn code_lines_are_rows_of_one_block() {
        let code = Block::Code {
            language: None,
            text: "fn a() {\n\n}".to_owned(),
            highlight: None,
        };
        let flow = flatten(&doc(vec![para("before"), code]), &hide_all);
        assert_eq!(flow.rows.len(), 4);
        let codes: Vec<Code> = flow.rows[1..].iter().filter_map(|row| row.code).collect();
        assert_eq!(codes.len(), 3);
        assert!(codes.iter().all(|c| c.id == codes[0].id));
        assert!(codes[0].first && !codes[0].last);
        assert!(!codes[2].first && codes[2].last);
        assert_eq!(flow.rows[1].gap, Gap::Large);
        assert_eq!(flow.rows[2].gap, Gap::None);
        assert!(flow.lines[1..].iter().all(|line| line.keep_empty));
        assert_eq!(flow.lines[2].text, "");
    }

    #[test]
    fn highlighted_code_keeps_the_token_of_each_segment() {
        let code = Block::Code {
            language: Some("rust".to_owned()),
            text: "let x".to_owned(),
            highlight: Some(vec![vec![
                Segment {
                    text: "let".to_owned(),
                    token: Token::Keyword,
                },
                Segment {
                    text: " x".to_owned(),
                    token: Token::Plain,
                },
            ]]),
        };
        let flow = flatten(&doc(vec![code]), &hide_all);
        assert_eq!(flow.rows.len(), 1);
        let tokens: Vec<Token> = flow.rows[0].runs.iter().map(|r| r.token).collect();
        assert_eq!(tokens, vec![Token::Keyword, Token::Plain]);
        assert_eq!(flow.lines[0].text, "let x");
    }

    #[test]
    fn a_hidden_spoiler_copies_its_placeholder_once() {
        let block = Block::Paragraph(vec![spoiler("secret", 0), spoiler(" more", 0), run("open")]);
        let flow = flatten(&doc(vec![block]), &hide_all);
        assert_eq!(flow.rows[0].runs[0].role, Role::Hidden(0));
        assert_eq!(flow.rows[0].runs[2].role, Role::Text);
        assert_eq!(copy_text(&flow.lines[0]), "[spoiler]open");
        let copied = selected_text(&flow.lines, whole(&flow));
        assert_eq!(copied, "[spoiler]open");
        assert!(!copied.contains("secret"));
    }

    #[test]
    fn an_empty_run_does_not_split_a_hidden_spoiler() {
        let block = Block::Paragraph(vec![spoiler("secret", 0), run(""), spoiler(" more", 0)]);
        let flow = flatten(&doc(vec![block]), &hide_all);
        let copied = selected_text(&flow.lines, whole(&flow));
        assert_eq!(copied, "[spoiler]");
    }

    #[test]
    fn a_revealed_spoiler_is_plain_text() {
        let block = Block::Paragraph(vec![spoiler("secret", 0)]);
        let flow = flatten(&doc(vec![block]), &|_| true);
        assert_eq!(flow.rows[0].runs[0].role, Role::Text);
        assert_eq!(copy_text(&flow.lines[0]), "secret");
    }

    #[test]
    fn a_pill_copies_its_label() {
        let block = Block::Paragraph(vec![Inline::Pill {
            kind: super::super::model::PillKind::User,
            label: "Alice".to_owned(),
            href: "https://matrix.to/#/@alice:example.org".to_owned(),
        }]);
        let no_avatar = Look {
            pill_avatar: false,
            ..Look::default()
        };
        let flow = flatten_look(
            &doc(vec![block]),
            &hide_all,
            &|_| false,
            &|_| false,
            no_avatar,
        );
        assert_eq!(flow.lines[0].text, " Alice ");
        assert_eq!(copy_text(&flow.lines[0]), "Alice");
        assert!(flow.rows[0].runs[0].style.bold);
    }

    fn alice_pill() -> Block {
        Block::Paragraph(vec![Inline::Pill {
            kind: super::super::model::PillKind::User,
            label: "Alice".to_owned(),
            href: "https://matrix.to/#/@alice:example.org".to_owned(),
        }])
    }

    #[test]
    fn a_pill_starts_with_an_avatar_naming_its_user_when_the_switch_is_on() {
        let flow = flatten(&doc(vec![alice_pill()]), &hide_all);
        let avatar = &flow.rows[0].runs[0];
        assert_eq!(
            avatar.role,
            Role::PillAvatar {
                href: "https://matrix.to/#/@alice:example.org".to_owned(),
                id: "@alice:example.org".to_owned(),
                name: "Alice".to_owned(),
            }
        );
        assert_eq!(avatar.text, EMOJI_PLACEHOLDER);
        assert!(matches!(flow.rows[0].runs[1].role, Role::Pill(_)));
        // The avatar copies nothing: the copy is the label alone.
        assert_eq!(copy_text(&flow.lines[0]), "Alice");
    }

    #[test]
    fn a_pill_has_no_avatar_when_the_switch_is_off() {
        let off = Look {
            pill_avatar: false,
            ..Look::default()
        };
        let flow = flatten_look(
            &doc(vec![alice_pill()]),
            &hide_all,
            &|_| false,
            &|_| false,
            off,
        );
        assert_eq!(flow.rows[0].runs.len(), 1);
        assert!(
            !flow.rows[0]
                .runs
                .iter()
                .any(|run| matches!(run.role, Role::PillAvatar { .. }))
        );
    }

    /// A code block of `lines` lines, after a paragraph.
    fn long_block(lines: usize) -> Doc {
        let text = (1..=lines)
            .map(|n| format!("line {n}"))
            .collect::<Vec<_>>()
            .join("\n");
        doc(vec![
            para("before"),
            Block::Code {
                language: None,
                text,
                highlight: None,
            },
        ])
    }

    fn toggles(flow: &Flow) -> Vec<(u32, bool)> {
        flow.rows
            .iter()
            .flat_map(|row| row.runs.iter())
            .filter_map(|run| match run.role {
                Role::Toggle { id, expanded } => Some((id, expanded)),
                _ => None,
            })
            .collect()
    }

    fn code_rows(flow: &Flow) -> usize {
        flow.rows.iter().filter(|row| row.code.is_some()).count()
    }

    fn collapsing() -> Look {
        Look {
            collapse_code: true,
            ..Look::default()
        }
    }

    #[test]
    fn a_long_code_block_is_collapsed_behind_a_toggle_by_default() {
        let flow = flatten_look(
            &long_block(6),
            &hide_all,
            &|_| false,
            &|_| false,
            collapsing(),
        );
        // Four lines, then the toggle row, which ends the box.
        assert_eq!(code_rows(&flow), COLLAPSED_CODE_LINES + 1);
        assert_eq!(toggles(&flow).len(), 1);
        let (id, expanded) = toggles(&flow)[0];
        assert!(!expanded);
        let codes: Vec<Code> = flow.rows.iter().filter_map(|row| row.code).collect();
        assert!(codes.iter().all(|code| code.id == id));
        assert!(!codes[COLLAPSED_CODE_LINES - 1].last);
        assert!(codes.last().is_some_and(|code| code.last && !code.first));
        // The toggle copies nothing.
        assert_eq!(flow.lines.last().map(copy_text).as_deref(), Some(""));
    }

    #[test]
    fn a_user_toggle_expands_a_collapsed_block_and_collapses_it_back() {
        let body = long_block(6);
        let flipped = flatten_look(&body, &hide_all, &|_| false, &|id| id == 0, collapsing());
        assert_eq!(code_rows(&flipped), 6 + 1);
        assert_eq!(toggles(&flipped), vec![(0, true)]);
        let back = flatten_look(&body, &hide_all, &|_| false, &|_| false, collapsing());
        assert_eq!(toggles(&back), vec![(0, false)]);
        assert_ne!(flipped, back);
    }

    #[test]
    fn the_expand_switch_starts_a_long_block_expanded() {
        let on = Look {
            expand_code: true,
            ..collapsing()
        };
        let flow = flatten_look(&long_block(6), &hide_all, &|_| false, &|_| false, on);
        assert_eq!(code_rows(&flow), 6 + 1);
        assert_eq!(toggles(&flow), vec![(0, true)]);
        // A toggle from the expanded state collapses the block.
        let flipped = flatten_look(&long_block(6), &hide_all, &|_| false, &|id| id == 0, on);
        assert_eq!(code_rows(&flipped), COLLAPSED_CODE_LINES + 1);
    }

    #[test]
    fn a_short_code_block_has_no_toggle() {
        let flow = flatten_look(
            &long_block(4),
            &hide_all,
            &|_| false,
            &|_| false,
            collapsing(),
        );
        assert_eq!(code_rows(&flow), 4);
        assert!(toggles(&flow).is_empty());
        assert!(
            flow.rows
                .last()
                .is_some_and(|row| row.code.is_some_and(|c| c.last))
        );
    }

    #[test]
    fn a_block_is_not_collapsed_when_the_look_does_not_collapse_code() {
        let flow = flatten(&long_block(6), &hide_all);
        assert_eq!(code_rows(&flow), 6);
        assert!(toggles(&flow).is_empty());
    }

    #[test]
    fn an_emoji_only_body_is_drawn_big() {
        let flow = flatten(&doc(vec![para("\u{1F980}")]), &hide_all);
        assert_eq!(flow.rows[0].size, TextSize::Big);
        let text = flatten(&doc(vec![para("hi")]), &hide_all);
        assert_eq!(text.rows[0].size, TextSize::Body);
    }

    #[test]
    fn the_big_emoji_switch_keeps_an_emoji_only_body_at_body_size() {
        let body = doc(vec![para("\u{1F980}")]);
        let off = Look {
            big_emoji: false,
            ..Look::default()
        };
        let flow = flatten_look(&body, &hide_all, &|_| false, &|_| false, off);
        assert_eq!(flow.rows[0].size, TextSize::Body);
        let on = flatten_look(&body, &hide_all, &|_| false, &|_| false, Look::default());
        assert_eq!(on.rows[0].size, TextSize::Big);
    }

    #[test]
    fn the_line_numbers_switch_numbers_the_code_lines_of_each_block() {
        let code = Block::Code {
            language: None,
            text: "a\nb\nc".to_owned(),
            highlight: None,
        };
        let body = doc(vec![code]);
        let numbered = flatten_look(&body, &hide_all, &|_| false, &|_| false, Look::default());
        let numbers: Vec<Option<u32>> = numbered
            .rows
            .iter()
            .map(|row| row.code.and_then(|code| code.number))
            .collect();
        assert_eq!(numbers, vec![Some(1), Some(2), Some(3)]);

        let plain = Look {
            line_numbers: false,
            ..Look::default()
        };
        let flow = flatten_look(&body, &hide_all, &|_| false, &|_| false, plain);
        assert!(
            flow.rows
                .iter()
                .all(|row| row.code.is_some_and(|c| c.number.is_none()))
        );
    }

    /// A code block with no language whose first line is a shebang, and its tokens.
    fn detected_block() -> Block {
        Block::Code {
            language: None,
            text: "#!/bin/bash\necho".to_owned(),
            highlight: Some(vec![
                vec![Segment {
                    text: "#!/bin/bash".to_owned(),
                    token: Token::Comment,
                }],
                vec![Segment {
                    text: "echo".to_owned(),
                    token: Token::Function,
                }],
            ]),
        }
    }

    #[test]
    fn the_syntax_detection_switch_highlights_an_untagged_block() {
        let body = doc(vec![detected_block()]);
        let on = Look {
            syntax_detection: true,
            ..Look::default()
        };
        let flow = flatten_look(&body, &hide_all, &|_| false, &|_| false, on);
        assert!(flow.rows[1].code.is_some());
        let tokens: Vec<Token> = flow
            .rows
            .iter()
            .flat_map(|row| row.runs.iter().map(|run| run.token))
            .collect();
        assert!(tokens.contains(&Token::Comment));
        assert!(tokens.contains(&Token::Function));
    }

    #[test]
    fn the_syntax_detection_switch_off_draws_an_untagged_block_plain() {
        let body = doc(vec![detected_block()]);
        let flow = flatten_look(&body, &hide_all, &|_| false, &|_| false, Look::default());
        let tokens: Vec<Token> = flow
            .rows
            .iter()
            .flat_map(|row| row.runs.iter().map(|run| run.token))
            .collect();
        assert!(tokens.iter().all(|token| *token == Token::Plain));
    }

    fn custom_emoji(mxc: &str) -> Inline {
        Inline::Emoji {
            label: ":ok:".to_owned(),
            mxc: mxc.to_owned(),
        }
    }

    #[test]
    fn a_loaded_emoji_reserves_a_placeholder_and_copies_its_label() {
        let block = Block::Paragraph(vec![run("a "), custom_emoji("mxc://h/ok"), run(" b")]);
        let body = doc(vec![block]);
        let flow = flatten_with(&body, &hide_all, &|mxc| mxc == "mxc://h/ok");
        assert_eq!(flow.lines[0].text, format!("a {EMOJI_PLACEHOLDER} b"));
        assert_eq!(copy_text(&flow.lines[0]), "a :ok: b");
        let Role::Emoji { image, .. } = &flow.rows[0].runs[1].role else {
            panic!("not an emoji run");
        };
        assert!(image);
    }

    #[test]
    fn an_emoji_without_its_image_is_its_label_text() {
        let block = Block::Paragraph(vec![run("a "), custom_emoji("mxc://h/ok")]);
        let flow = flatten_with(&doc(vec![block]), &hide_all, &|_| false);
        assert_eq!(flow.lines[0].text, "a :ok:");
        assert_eq!(copy_text(&flow.lines[0]), "a :ok:");
    }

    #[test]
    fn a_loaded_image_changes_the_hash_of_the_flow() {
        let body = doc(vec![Block::Paragraph(vec![custom_emoji("mxc://h/ok")])]);
        let hash = |flow: &Flow| {
            let mut hasher = DefaultHasher::new();
            flow.hash(&mut hasher);
            hasher.finish()
        };
        let loading = flatten_with(&body, &hide_all, &|_| false);
        let loaded = flatten_with(&body, &hide_all, &|_| true);
        assert_ne!(hash(&loading), hash(&loaded));
    }

    #[test]
    fn rules_are_rows_without_text() {
        let flow = flatten(&doc(vec![Block::Rule]), &hide_all);
        assert_eq!(flow.rows.len(), 1);
        assert!(flow.rows[0].rule);
        assert_eq!(copy_text(&flow.lines[0]), "");
    }

    #[test]
    fn an_empty_doc_has_no_rows() {
        let flow = flatten(&Doc::default(), &hide_all);
        assert!(flow.rows.is_empty());
        assert!(flow.lines.is_empty());
    }

    #[test]
    fn the_hash_follows_the_revealed_spoilers() {
        let body = doc(vec![Block::Paragraph(vec![spoiler("x", 0)])]);
        let hash = |flow: &Flow| {
            let mut hasher = DefaultHasher::new();
            flow.hash(&mut hasher);
            hasher.finish()
        };
        let hidden = flatten(&body, &hide_all);
        assert_eq!(hash(&hidden), hash(&flatten(&body, &hide_all)));
        assert_ne!(hash(&hidden), hash(&flatten(&body, &|_| true)));
    }

    #[test]
    fn ordinal_markers_count_from_start_and_saturate() {
        assert_eq!(ordinal_marker(1, 0), "1.");
        assert_eq!(ordinal_marker(3, 1), "4.");
        assert_eq!(ordinal_marker(i64::MAX, 0), format!("{}.", i64::MAX));
        assert_eq!(ordinal_marker(i64::MAX, 1), format!("{}.", i64::MAX));
        assert_eq!(ordinal_marker(i64::MIN, 0), format!("{}.", i64::MIN));
    }
}
