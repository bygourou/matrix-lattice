//! The flat form of a [`Doc`] (5.5c): the rows a rich text draws and a selection covers, without
//! iced types. A row is one line of text (a paragraph line, the first line of a list item, a code
//! line) or a rule. Its runs carry what the widget draws them with: the style, the syntax token and
//! the role (a link, a pill, a hidden spoiler). The containers a row sits in (block quotes, list
//! items) are its frames, outermost first.
//!
//! [`flatten`] is pure: the same doc and spoiler state give the same flow, and a flow hashes the
//! same, which is how the widget knows that its layout is still valid.

use super::model::{Block, Doc, HIDDEN, Inline, PillKind, Segment, Style, Token};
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
                Inline::Pill { kind, label, href } => {
                    // A room mention has no target, so no avatar of its own.
                    if self.pill_avatar && *kind != PillKind::RoomMention {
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
mod tests;
