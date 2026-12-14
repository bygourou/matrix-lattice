//! Parser of the sanitised HTML bodies (5.5a): html5ever's fragment parser builds a small arena
//! of nodes ([`Arena`], our own [`TreeSink`]), then [`Walk`] turns the nodes into a [`Doc`].
//!
//! [`parse`] never fails. Malformed markup gets the best effort of the HTML parser, and the
//! limits [`MAX_INPUT`], [`MAX_NODES`] and [`MAX_DEPTH`] bound what hostile input can cost:
//! the output is bounded by the input, and no recursion goes deeper than [`MAX_DEPTH`].
//!
//! Handled: `b strong i em s strike del u code a[href] p br h1-h6 blockquote ul ol[start] li
//! pre hr div span font`, and `pre > code.language-xxx`. A `font[color]` and a
//! `span[data-mx-color]` colour their text, a `data-mx-bg-color` their background (see
//! [`coloured`]); a colour that is not hex is ignored. `mx-reply`, `script` and `style` are skipped
//! with their content. Any other element renders its children. Links keep their `href` only
//! with the scheme `http`, `https`, `mailto` or `matrix`.
//!
//! 5.5b: `span[data-mx-spoiler]` is a spoiler (its text is numbered in document order); an `a`
//! to a matrix.to user, room or event is a pill; `img[data-mx-emoticon]` with an `mxc://` source
//! is a custom emoji, drawn as its `:name:` text (as plain text inside a spoiler or a link, so
//! that the link keeps its target). A `pre` in a spoiler is text, not a code
//! block, and a `pre` with a known language is highlighted here (see `highlight`). Other `img`
//! elements are skipped, their alt text kept.
//!
//! Plain text outside a link, an inline code and a code block is linked when it holds a URL
//! (see [`split_links`]): the URL is a link run, drawn and opened as an `a` would be.

use std::cell::{Cell, RefCell};

use html5ever::tendril::TendrilSink;
use html5ever::{ParseOpts, QualName, local_name, ns, parse_fragment};

use super::highlight::{highlight, highlight_detected};
use super::model::{Block, Doc, Inline, PillKind, Style};

mod arena;
mod urls;

pub(super) use urls::matrix_to_target;
use urls::*;
pub(crate) use urls::{find_urls, has_room_mention, may_hold_url};

/// Most bytes of HTML read (256 KiB). A longer body is cut at a char boundary.
const MAX_INPUT: usize = 256 * 1024;

/// Most nodes of the parsed tree, the document node included. The rest is dropped.
const MAX_NODES: usize = 5000;

/// Deepest element nesting. Deeper elements are flattened to their text.
const MAX_DEPTH: usize = 32;

/// Elements skipped with their content. Their text is never shown, whatever the markup
/// around them does: the HTML parser keeps some of them as raw text, others as elements.
const SKIPPED: [&str; 10] = [
    "mx-reply", "script", "style", "noscript", "title", "textarea", "template", "iframe",
    "noembed", "xmp",
];

/// Schemes a link may have. Any other link keeps its text and loses its target.
const LINK_SCHEMES: [&str; 4] = ["http", "https", "mailto", "matrix"];

/// Parses a sanitised HTML body into a [`Doc`]. Never fails.
///
/// Parsing highlights the code blocks with a known language (or, without one, a first-line
/// header such as a shebang), and the first highlight loads the
/// syntaxes, which takes a noticeable time (see [`prewarm`](super::prewarm)). So a caller parses
/// off the UI thread, and caches the `Doc` per event: the view draws a `Doc` without parsing.
pub fn parse(html: &str) -> Doc {
    parse_mentions(html, false)
}

/// Parses like [`parse`]. When `room_mention` is set, the message mentions the room: its whole
/// `@room` words in the text are pills (see [`room_mentions`]), as a link to a room is.
pub fn parse_mentions(html: &str, room_mention: bool) -> Doc {
    let nodes = build(html);
    Walk {
        nodes: &nodes,
        spoilers: Cell::new(0),
    }
    .document(room_mention)
}

/// The arena of the parsed tree of `html`, at most [`MAX_NODES`] long.
fn build(html: &str) -> Vec<Node> {
    let context = QualName::new(None, ns!(html), local_name!("body"));
    parse_fragment(
        Arena::new(),
        ParseOpts::default(),
        context,
        Vec::new(),
        false,
    )
    .one(truncate(html))
}

/// `html` cut to [`MAX_INPUT`] bytes, at a char boundary.
fn truncate(html: &str) -> &str {
    if html.len() <= MAX_INPUT {
        return html;
    }
    let mut end = MAX_INPUT;
    while !html.is_char_boundary(end) {
        end -= 1;
    }
    &html[..end]
}

/// Index of a node in the arena. The sink hands these out as its handles.
type Id = usize;

/// The document node.
const DOCUMENT: Id = 0;

/// A node that is never attached: what the sink hands out once [`MAX_NODES`] is reached.
const DROPPED: Id = 1;

/// One node of the parsed tree.
struct Node {
    kind: Kind,
    parent: Option<Id>,
    children: Vec<Id>,
}

enum Kind {
    Document,
    Element {
        name: QualName,
        attrs: Vec<(String, String)>,
    },
    Text(String),
    /// Comments, processing instructions and the dropped node: no content.
    Other,
}

/// The arena the tree builder writes into. Its nodes are the output of the parse.
struct Arena {
    nodes: RefCell<Vec<Node>>,
}

impl Arena {
    fn new() -> Self {
        let node = |kind| Node {
            kind,
            parent: None,
            children: Vec::new(),
        };
        Self {
            nodes: RefCell::new(vec![node(Kind::Document), node(Kind::Other)]),
        }
    }

    /// A new node, or [`DROPPED`] once the arena is full.
    fn alloc(&self, kind: Kind) -> Id {
        let mut nodes = self.nodes.borrow_mut();
        if nodes.len() >= MAX_NODES {
            return DROPPED;
        }
        nodes.push(Node {
            kind,
            parent: None,
            children: Vec::new(),
        });
        nodes.len() - 1
    }
}

/// The character style, link and spoiler of the text being read, and whether the text is
/// verbatim (the code of a block read as its children): verbatim text makes no links.
#[derive(Debug, Clone, Default)]
struct Ctx {
    style: Style,
    link: Option<String>,
    spoiler: Option<u32>,
    verbatim: bool,
    /// The message mentions the room: `@room` in the text is a pill.
    room_mention: bool,
}

/// A copy of `ctx` with the style changed by `change`.
fn with(ctx: &Ctx, change: impl FnOnce(&mut Style)) -> Ctx {
    let mut next = ctx.clone();
    change(&mut next.style);
    next
}

/// The blocks of one container, and the inline run of the paragraph being read.
#[derive(Default)]
struct Flow {
    blocks: Vec<Block>,
    inlines: Vec<Inline>,
}

impl Flow {
    /// Ends the paragraph being read. Its inlines become a block, without the spaces and
    /// breaks at its end. Nothing is added when the paragraph is blank.
    fn close(&mut self) {
        let mut inlines = std::mem::take(&mut self.inlines);
        trim_end(&mut inlines);
        if !inlines.is_empty() {
            self.blocks.push(Block::Paragraph(inlines));
        }
    }

    /// Ends the paragraph and returns the blocks.
    fn finish(mut self) -> Vec<Block> {
        self.close();
        self.blocks
    }

    /// Whether the paragraph being read ends with a space, or has no text yet, so that a space
    /// added now would be a leading one. A pill or an emoji is not blank.
    fn ends_blank(&self) -> bool {
        match self.inlines.last() {
            None | Some(Inline::Break) => true,
            Some(Inline::Text { text, .. }) => text.ends_with(' '),
            Some(Inline::Pill { .. } | Inline::Emoji { .. }) => false,
        }
    }

    /// Appends text. ASCII whitespace runs become one space, as in HTML outside `pre`.
    fn text(&mut self, text: &str, ctx: &Ctx) {
        let mut out = String::with_capacity(text.len());
        let mut pending = false;
        for ch in text.chars() {
            if ch.is_ascii_whitespace() {
                pending = true;
                continue;
            }
            if pending {
                out.push(' ');
                pending = false;
            }
            out.push(ch);
        }
        if pending {
            out.push(' ');
        }
        if out.starts_with(' ') && self.ends_blank() {
            out.remove(0);
        }
        if ctx.link.is_some() || ctx.verbatim || ctx.style.code {
            self.push_text(out, ctx);
            return;
        }
        for (run, href) in split_links(&out) {
            let Some(href) = href else {
                self.push_plain(run, ctx);
                continue;
            };
            // A permalink in plain text is a pill, as an `a` to it is (not under a spoiler).
            let permalink = ctx
                .spoiler
                .is_none()
                .then(|| matrix_to_target(&href))
                .flatten();
            match permalink {
                Some((kind, _)) => self.pill(kind, run.to_owned(), href),
                None => self.push_text(
                    run.to_owned(),
                    &Ctx {
                        link: Some(href),
                        ..ctx.clone()
                    },
                ),
            }
        }
    }

    /// Appends plain text, which is no link. With a room mention, each `@room` in it is a pill,
    /// unless it is under a spoiler.
    fn push_plain(&mut self, text: &str, ctx: &Ctx) {
        if !ctx.room_mention || ctx.spoiler.is_some() {
            self.push_text(text.to_owned(), ctx);
            return;
        }
        for (run, mention) in room_mentions(text) {
            if mention {
                self.pill(PillKind::RoomMention, run.to_owned(), String::new());
            } else {
                self.push_text(run.to_owned(), ctx);
            }
        }
    }

    /// Appends text as it is, in the style of `ctx`, merged into the last run when that has the
    /// same style, link and spoiler. Nothing is added to an empty text.
    fn push_text(&mut self, text: String, ctx: &Ctx) {
        if text.is_empty() {
            return;
        }
        if let Some(Inline::Text {
            text: last,
            style,
            link,
            spoiler,
        }) = self.inlines.last_mut()
            && *style == ctx.style
            && link.as_deref() == ctx.link.as_deref()
            && *spoiler == ctx.spoiler
        {
            last.push_str(&text);
            return;
        }
        self.inlines.push(Inline::Text {
            text,
            style: ctx.style,
            link: ctx.link.clone(),
            spoiler: ctx.spoiler,
        });
    }

    fn line_break(&mut self) {
        self.inlines.push(Inline::Break);
    }

    fn pill(&mut self, kind: PillKind, label: String, href: String) {
        self.inlines.push(Inline::Pill { kind, label, href });
    }

    fn emoji(&mut self, label: String, mxc: String) {
        self.inlines.push(Inline::Emoji { label, mxc });
    }
}

/// Drops the trailing breaks and spaces of a paragraph. A pill or an emoji ends the trim.
fn trim_end(inlines: &mut Vec<Inline>) {
    loop {
        match inlines.last_mut() {
            Some(Inline::Break) => {
                inlines.pop();
            }
            Some(Inline::Text { text, .. }) => {
                let kept = text.trim_end_matches(' ').len();
                if kept == 0 {
                    inlines.pop();
                } else {
                    text.truncate(kept);
                    break;
                }
            }
            Some(Inline::Pill { .. } | Inline::Emoji { .. }) | None => break,
        }
    }
}

/// The nodes of a parsed tree, read into a [`Doc`].
struct Walk<'a> {
    nodes: &'a [Node],
    /// Spoilers numbered so far: the id of the next one.
    spoilers: Cell<u32>,
}

impl Walk<'_> {
    fn document(&self, room_mention: bool) -> Doc {
        let mut flow = Flow::default();
        let ctx = Ctx {
            room_mention,
            ..Ctx::default()
        };
        self.children(DOCUMENT, 0, &ctx, &mut flow);
        Doc::new(flow.finish(), self.spoilers.get())
    }

    /// The id of a new spoiler. Ids count up from zero, so they are unique in a body.
    fn new_spoiler(&self) -> u32 {
        let id = self.spoilers.get();
        self.spoilers.set(id.saturating_add(1));
        id
    }

    /// Reads the children of `id`, which is at element depth `depth`.
    fn children(&self, id: Id, depth: usize, ctx: &Ctx, flow: &mut Flow) {
        let Some(node) = self.nodes.get(id) else {
            return;
        };
        for &child in &node.children {
            self.node(child, depth + 1, ctx, flow);
        }
    }

    /// Reads one node, at element depth `depth` if it is an element.
    fn node(&self, id: Id, depth: usize, ctx: &Ctx, flow: &mut Flow) {
        match self.nodes.get(id).map(|node| &node.kind) {
            Some(Kind::Text(text)) => flow.text(text, ctx),
            Some(Kind::Element { .. }) => self.element(id, depth, ctx, flow),
            Some(Kind::Document | Kind::Other) | None => {}
        }
    }

    fn element(&self, id: Id, depth: usize, ctx: &Ctx, flow: &mut Flow) {
        let Some((local, attrs)) = self.element_info(id) else {
            return;
        };
        if SKIPPED.contains(&local) {
            return;
        }
        if depth > MAX_DEPTH {
            self.flatten(id, ctx, flow);
            return;
        }
        match local {
            "b" | "strong" => self.children(id, depth, &with(ctx, |s| s.bold = true), flow),
            "i" | "em" => self.children(id, depth, &with(ctx, |s| s.italic = true), flow),
            "s" | "strike" | "del" => {
                self.children(id, depth, &with(ctx, |s| s.strike = true), flow);
            }
            "u" => self.children(id, depth, &with(ctx, |s| s.underline = true), flow),
            "code" => self.children(id, depth, &with(ctx, |s| s.code = true), flow),
            "a" => {
                let href = attr(attrs, "href").and_then(safe_href);
                let pill = href
                    .as_deref()
                    .filter(|_| ctx.spoiler.is_none() && !self.has_spoiler(id))
                    .and_then(matrix_to_target);
                match (pill, href) {
                    (Some((kind, target)), Some(href)) => {
                        let label = self.raw_text(id);
                        let label = label.split_ascii_whitespace().collect::<Vec<_>>().join(" ");
                        let label = if label.is_empty() { target } else { label };
                        flow.pill(kind, label, href);
                    }
                    (_, Some(href)) => {
                        let link_ctx = Ctx {
                            link: Some(href),
                            ..ctx.clone()
                        };
                        self.children(id, depth, &link_ctx, flow);
                    }
                    (_, None) => self.children(id, depth, ctx, flow),
                }
            }
            "br" => flow.line_break(),
            "img" => match attr(attrs, "src").filter(|src| src.starts_with("mxc://")) {
                Some(mxc) if attr(attrs, "data-mx-emoticon").is_some() => {
                    let label = [attr(attrs, "alt"), attr(attrs, "title")]
                        .into_iter()
                        .flatten()
                        .map(str::trim)
                        .find(|label| !label.is_empty())
                        .unwrap_or(":emoji:");
                    if ctx.spoiler.is_some() || ctx.link.is_some() {
                        // Under a spoiler the emoji is hidden with its text. In a link it is text
                        // too, so that the link keeps its target: an emoji has no link of its own.
                        flow.text(label, ctx);
                    } else {
                        flow.emoji(label.to_owned(), mxc.to_owned());
                    }
                }
                _ => {
                    if let Some(alt) = attr(attrs, "alt") {
                        flow.text(alt, ctx);
                    }
                }
            },
            "p" | "div" | "li" => {
                flow.close();
                self.children(id, depth, ctx, flow);
                flow.close();
            }
            "h1" => self.heading(id, depth, 1, ctx, flow),
            "h2" => self.heading(id, depth, 2, ctx, flow),
            "h3" => self.heading(id, depth, 3, ctx, flow),
            "h4" => self.heading(id, depth, 4, ctx, flow),
            "h5" => self.heading(id, depth, 5, ctx, flow),
            "h6" => self.heading(id, depth, 6, ctx, flow),
            "blockquote" => self.quote(id, depth, ctx, flow),
            "ul" => self.list(id, depth, false, None, ctx, flow),
            "ol" => {
                let start = attr(attrs, "start").and_then(|value| value.trim().parse().ok());
                self.list(id, depth, true, start, ctx, flow);
            }
            "pre" => self.code_block(id, depth, ctx, flow),
            "hr" => {
                flow.close();
                flow.blocks.push(Block::Rule);
            }
            // A spoiler inside a spoiler is the outer one: its text is hidden either way.
            "span" if ctx.spoiler.is_none() && attr(attrs, "data-mx-spoiler").is_some() => {
                let inner = Ctx {
                    spoiler: Some(self.new_spoiler()),
                    ..ctx.clone()
                };
                self.children(id, depth, &inner, flow);
            }
            "font" | "span" => self.children(id, depth, &coloured(ctx, attrs), flow),
            // Any element this reader does not know: its children, as they are.
            _ => self.children(id, depth, ctx, flow),
        }
    }

    /// The local name and attributes of an element.
    fn element_info(&self, id: Id) -> Option<(&str, &[(String, String)])> {
        match &self.nodes.get(id)?.kind {
            Kind::Element { name, attrs } => {
                let local: &str = &name.local;
                Some((local, attrs.as_slice()))
            }
            _ => None,
        }
    }

    /// Past [`MAX_DEPTH`]: the text below `id` as inline runs in the style of `ctx`, with `br`
    /// kept as a line break. Block structure and inner styles are lost there. Iterative, so
    /// the depth of the tree cannot exhaust the stack.
    fn flatten(&self, id: Id, ctx: &Ctx, flow: &mut Flow) {
        // Each node with the spoiler it is in: spoilers stay hidden past the depth limit too.
        let mut stack = vec![(id, ctx.spoiler)];
        while let Some((current, spoiler)) = stack.pop() {
            let Some(node) = self.nodes.get(current) else {
                continue;
            };
            match &node.kind {
                Kind::Text(text) => flow.text(
                    text,
                    &Ctx {
                        spoiler,
                        ..ctx.clone()
                    },
                ),
                Kind::Element { attrs, .. } => {
                    let Some((local, _)) = self.element_info(current) else {
                        continue;
                    };
                    if SKIPPED.contains(&local) {
                        continue;
                    }
                    if local == "br" {
                        flow.line_break();
                    }
                    let spoiler = match spoiler {
                        None if attr(attrs, "data-mx-spoiler").is_some() => {
                            Some(self.new_spoiler())
                        }
                        inside => inside,
                    };
                    stack.extend(node.children.iter().rev().map(|&child| (child, spoiler)));
                }
                Kind::Document | Kind::Other => {}
            }
        }
    }

    /// Whether a spoiler lies anywhere below `id`, or is `id`. Iterative, as the other walks.
    fn has_spoiler(&self, id: Id) -> bool {
        let mut stack = vec![id];
        while let Some(current) = stack.pop() {
            let Some(node) = self.nodes.get(current) else {
                continue;
            };
            if let Kind::Element { attrs, .. } = &node.kind
                && attr(attrs, "data-mx-spoiler").is_some()
            {
                return true;
            }
            stack.extend(node.children.iter().copied());
        }
        false
    }

    fn heading(&self, id: Id, depth: usize, level: u8, ctx: &Ctx, flow: &mut Flow) {
        flow.close();
        let start = flow.blocks.len();
        self.children(id, depth, ctx, flow);
        flow.close();
        // The paragraphs the heading made become headings; any other block stays as it is.
        for block in &mut flow.blocks[start..] {
            if let Block::Paragraph(inlines) = block {
                let inlines = std::mem::take(inlines);
                *block = Block::Heading { level, inlines };
            }
        }
    }

    fn quote(&self, id: Id, depth: usize, ctx: &Ctx, flow: &mut Flow) {
        flow.close();
        let mut inner = Flow::default();
        self.children(id, depth, ctx, &mut inner);
        let blocks = inner.finish();
        if !blocks.is_empty() {
            flow.blocks.push(Block::Quote(blocks));
        }
    }

    /// A list: each `li` is an item. Text between the items is layout and is left out; other
    /// content outside an `li` joins the item before it, or starts one.
    fn list(
        &self,
        id: Id,
        depth: usize,
        ordered: bool,
        start: Option<i64>,
        ctx: &Ctx,
        flow: &mut Flow,
    ) {
        flow.close();
        let Some(node) = self.nodes.get(id) else {
            return;
        };
        let mut items: Vec<Vec<Block>> = Vec::new();
        let mut current: Option<Flow> = None;
        for &child in &node.children {
            let is_item = self
                .element_info(child)
                .is_some_and(|(local, _)| local == "li");
            if is_item {
                if let Some(done) = current.take() {
                    items.push(done.finish());
                }
                let mut item = Flow::default();
                self.children(child, depth + 1, ctx, &mut item);
                current = Some(item);
                continue;
            }
            if self.is_blank_text(child) {
                continue;
            }
            let item = current.get_or_insert_with(Flow::default);
            self.node(child, depth + 1, ctx, item);
        }
        if let Some(done) = current.take() {
            items.push(done.finish());
        }
        if !items.is_empty() {
            flow.blocks.push(Block::List {
                ordered,
                start,
                items,
            });
        }
    }

    /// `pre`: all its text as a block, whitespace kept. The language comes from a `code` child
    /// with a `language-xxx` class, when there is one.
    fn code_block(&self, id: Id, depth: usize, ctx: &Ctx, flow: &mut Flow) {
        flow.close();
        if ctx.spoiler.is_none() && self.has_spoiler(id) {
            // A spoiler inside the block: the block is read as its children, so the spoiler
            // stays hidden. Its whitespace is not kept, and its text is verbatim: no links.
            self.children(
                id,
                depth,
                &Ctx {
                    verbatim: true,
                    ..ctx.clone()
                },
                flow,
            );
            flow.close();
            return;
        }
        let code = self.nodes.get(id).and_then(|node| {
            node.children.iter().copied().find(|&child| {
                self.element_info(child)
                    .is_some_and(|(local, _)| local == "code")
            })
        });
        let language = code
            .and_then(|code| self.element_info(code))
            .and_then(|(_, attrs)| attr(attrs, "class"))
            .and_then(language_of);
        let raw = self.raw_text(id);
        // A newline right after `<pre>` and one right before `</pre>` are not content.
        let text = raw.strip_prefix('\n').unwrap_or(&raw);
        let text = text.strip_suffix('\n').unwrap_or(text);
        if text.trim().is_empty() {
            return;
        }
        if ctx.spoiler.is_some() {
            // Under a spoiler the code is hidden text, not a block: it stays in the paragraph,
            // as one run, its newlines kept. One spoiler then reads as one placeholder.
            flow.push_text(text.to_owned(), ctx);
            flow.close();
            return;
        }
        // A block with no language is looked at for a first-line header (a shebang); the view
        // draws it highlighted only when the switch is on.
        let highlighted = match language.as_deref() {
            Some(name) => highlight(name, text),
            None => highlight_detected(text),
        };
        flow.blocks.push(Block::Code {
            language,
            text: text.to_owned(),
            highlight: highlighted,
        });
    }

    /// Whether `id` is a text node of only whitespace.
    fn is_blank_text(&self, id: Id) -> bool {
        matches!(
            self.nodes.get(id).map(|node| &node.kind),
            Some(Kind::Text(text)) if text.trim_ascii().is_empty()
        )
    }

    /// The text below `id` as it is written: whitespace kept, `br` as a newline, skipped
    /// elements left out. Iterative, so a deep tree cannot exhaust the stack.
    fn raw_text(&self, id: Id) -> String {
        let mut out = String::new();
        let mut stack = vec![id];
        while let Some(current) = stack.pop() {
            let Some(node) = self.nodes.get(current) else {
                continue;
            };
            match &node.kind {
                Kind::Text(text) => out.push_str(text),
                Kind::Element { .. } => {
                    let Some((local, _)) = self.element_info(current) else {
                        continue;
                    };
                    if SKIPPED.contains(&local) {
                        continue;
                    }
                    if local == "br" {
                        out.push('\n');
                    }
                }
                Kind::Document | Kind::Other => {}
            }
            stack.extend(node.children.iter().rev());
        }
        out
    }
}

/// `ctx` with the colours of a `font` or `span`: `color` (or `data-mx-color`) is the text colour,
/// `data-mx-bg-color` the background. A colour that is not hex is ignored, and an element without
/// colours keeps those of its parent.
fn coloured(ctx: &Ctx, attrs: &[(String, String)]) -> Ctx {
    let text = attr(attrs, "color")
        .or_else(|| attr(attrs, "data-mx-color"))
        .and_then(hex_colour);
    let background = attr(attrs, "data-mx-bg-color").and_then(hex_colour);
    Ctx {
        style: Style {
            fg: text.or(ctx.style.fg),
            bg: background.or(ctx.style.bg),
            ..ctx.style
        },
        ..ctx.clone()
    }
}

/// The colour of `#rgb` or `#rrggbb` as its red, green and blue, `None` for any other value.
fn hex_colour(value: &str) -> Option<[u8; 3]> {
    let hex = value.strip_prefix('#')?;
    let digits = hex
        .chars()
        .map(|ch| ch.to_digit(16))
        .collect::<Option<Vec<u32>>>()?;
    let [red, green, blue] = match digits.as_slice() {
        [r, g, b] => [r * 17, g * 17, b * 17],
        [r1, r2, g1, g2, b1, b2] => [r1 * 16 + r2, g1 * 16 + g2, b1 * 16 + b2],
        _ => return None,
    };
    Some([
        u8::try_from(red).ok()?,
        u8::try_from(green).ok()?,
        u8::try_from(blue).ok()?,
    ])
}

/// The value of attribute `name`.
fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

/// The language of a `class` attribute: its `language-xxx` class, without the prefix.
fn language_of(class: &str) -> Option<String> {
    class
        .split_ascii_whitespace()
        .find_map(|name| name.strip_prefix("language-"))
        .filter(|language| !language.is_empty())
        .map(str::to_owned)
}

/// The href when its scheme is one of [`LINK_SCHEMES`]. Control characters and surrounding
/// spaces are dropped first, as browsers do, so `java\tscript:` is not a way round the check.
fn safe_href(href: &str) -> Option<String> {
    let cleaned: String = href.chars().filter(|ch| !ch.is_ascii_control()).collect();
    let cleaned = cleaned.trim().to_owned();
    let (scheme, _) = cleaned.split_once(':')?;
    let well_formed = !scheme.is_empty()
        && scheme
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.'));
    if !well_formed {
        return None;
    }
    let scheme = scheme.to_ascii_lowercase();
    LINK_SCHEMES.contains(&scheme.as_str()).then_some(cleaned)
}

#[cfg(test)]
mod tests;
