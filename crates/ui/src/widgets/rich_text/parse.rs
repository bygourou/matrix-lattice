//! Parser of the sanitised HTML bodies (5.5a): html5ever's fragment parser builds a small arena
//! of nodes ([`Arena`], our own [`TreeSink`]), then [`Walk`] turns the nodes into a [`Doc`].
//!
//! [`parse`] never fails. Malformed markup gets the best effort of the HTML parser, and the
//! limits [`MAX_INPUT`], [`MAX_NODES`] and [`MAX_DEPTH`] bound what hostile input can cost:
//! the output is bounded by the input, and no recursion goes deeper than [`MAX_DEPTH`].
//!
//! Handled: `b strong i em s strike del u code a[href] p br h1-h6 blockquote ul ol[start] li
//! pre hr div span`, and `pre > code.language-xxx`. `mx-reply`, `script` and `style` are skipped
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

use std::borrow::Cow;
use std::cell::{Cell, RefCell};

use html5ever::tendril::TendrilSink;
use html5ever::tree_builder::{ElemName, ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::{
    Attribute, LocalName, Namespace, ParseOpts, QualName, local_name, ns, parse_fragment,
};

use super::highlight::{highlight, highlight_detected};
use super::model::{Block, Doc, Inline, PillKind, Style};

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
    let nodes = build(html);
    Walk {
        nodes: &nodes,
        spoilers: Cell::new(0),
    }
    .document()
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

/// The name of an element, as the tree builder asks for it.
#[derive(Debug)]
struct Name(QualName);

impl ElemName for Name {
    fn ns(&self) -> &Namespace {
        &self.0.ns
    }

    fn local_name(&self) -> &LocalName {
        &self.0.local
    }
}

impl TreeSink for Arena {
    type Handle = Id;
    type Output = Vec<Node>;
    type ElemName<'a> = Name;

    fn finish(self) -> Vec<Node> {
        self.nodes.into_inner()
    }

    fn parse_error(&self, _msg: Cow<'static, str>) {}

    fn get_document(&self) -> Id {
        DOCUMENT
    }

    fn elem_name<'a>(&'a self, target: &'a Id) -> Name {
        let nodes = self.nodes.borrow();
        match nodes.get(*target).map(|node| &node.kind) {
            Some(Kind::Element { name, .. }) => Name(name.clone()),
            // Only elements have names, and the tree builder asks for elements only.
            _ => Name(QualName::new(None, ns!(html), local_name!("span"))),
        }
    }

    fn create_element(&self, name: QualName, attrs: Vec<Attribute>, _: ElementFlags) -> Id {
        self.alloc(Kind::Element {
            name,
            attrs: attr_pairs(attrs),
        })
    }

    fn create_comment(&self, _text: html5ever::tendril::StrTendril) -> Id {
        self.alloc(Kind::Other)
    }

    fn create_pi(
        &self,
        _target: html5ever::tendril::StrTendril,
        _data: html5ever::tendril::StrTendril,
    ) -> Id {
        self.alloc(Kind::Other)
    }

    fn append(&self, parent: &Id, child: NodeOrText<Id>) {
        let mut nodes = self.nodes.borrow_mut();
        match child {
            NodeOrText::AppendNode(node) => attach(&mut nodes, *parent, node),
            NodeOrText::AppendText(text) => append_text(&mut nodes, *parent, &text),
        }
    }

    fn append_based_on_parent_node(&self, element: &Id, prev_element: &Id, child: NodeOrText<Id>) {
        let has_parent = self
            .nodes
            .borrow()
            .get(*element)
            .is_some_and(|node| node.parent.is_some());
        if has_parent {
            self.append_before_sibling(element, child);
        } else {
            self.append(prev_element, child);
        }
    }

    fn append_doctype_to_document(
        &self,
        _name: html5ever::tendril::StrTendril,
        _public_id: html5ever::tendril::StrTendril,
        _system_id: html5ever::tendril::StrTendril,
    ) {
    }

    fn get_template_contents(&self, target: &Id) -> Id {
        // Templates are never flagged (`ElementFlags::default`), so this is not reached; the
        // element itself is the best answer if it ever is.
        *target
    }

    fn same_node(&self, x: &Id, y: &Id) -> bool {
        x == y
    }

    fn set_quirks_mode(&self, _mode: QuirksMode) {}

    fn append_before_sibling(&self, sibling: &Id, new_node: NodeOrText<Id>) {
        let mut nodes = self.nodes.borrow_mut();
        let Some(parent) = nodes.get(*sibling).and_then(|node| node.parent) else {
            return;
        };
        match new_node {
            NodeOrText::AppendNode(node) => {
                if node == *sibling || is_within(&nodes, parent, node) || node == DROPPED {
                    return;
                }
                detach(&mut nodes, node);
                if let Some(index) = position(&nodes, parent, *sibling) {
                    insert_child(&mut nodes, parent, index, node);
                }
            }
            NodeOrText::AppendText(text) => {
                let Some(index) = position(&nodes, parent, *sibling) else {
                    return;
                };
                let previous = index
                    .checked_sub(1)
                    .and_then(|before| nodes.get(parent)?.children.get(before).copied());
                if let Some(previous) = previous
                    && let Some(Kind::Text(existing)) = nodes.get_mut(previous).map(|n| &mut n.kind)
                {
                    existing.push_str(&text);
                    return;
                }
                if nodes.len() >= MAX_NODES {
                    return;
                }
                let id = nodes.len();
                nodes.push(Node {
                    kind: Kind::Text(text.to_string()),
                    parent: Some(parent),
                    children: Vec::new(),
                });
                insert_child(&mut nodes, parent, index, id);
            }
        }
    }

    fn add_attrs_if_missing(&self, target: &Id, attrs: Vec<Attribute>) {
        let mut nodes = self.nodes.borrow_mut();
        if let Some(Kind::Element {
            attrs: existing, ..
        }) = nodes.get_mut(*target).map(|node| &mut node.kind)
        {
            for (key, value) in attr_pairs(attrs) {
                if !existing.iter().any(|(name, _)| *name == key) {
                    existing.push((key, value));
                }
            }
        }
    }

    fn remove_from_parent(&self, target: &Id) {
        detach(&mut self.nodes.borrow_mut(), *target);
    }

    fn reparent_children(&self, node: &Id, new_parent: &Id) {
        let mut nodes = self.nodes.borrow_mut();
        if *new_parent == DROPPED || is_within(&nodes, *new_parent, *node) {
            return;
        }
        let Some(children) = nodes
            .get_mut(*node)
            .map(|node| std::mem::take(&mut node.children))
        else {
            return;
        };
        for child in children {
            if let Some(moved) = nodes.get_mut(child) {
                moved.parent = Some(*new_parent);
            }
            if let Some(parent) = nodes.get_mut(*new_parent) {
                parent.children.push(child);
            }
        }
    }
}

/// The attributes as (name, value) pairs of text.
fn attr_pairs(attrs: Vec<Attribute>) -> Vec<(String, String)> {
    attrs
        .into_iter()
        .map(|attr| {
            let name: &str = &attr.name.local;
            (name.to_owned(), attr.value.to_string())
        })
        .collect()
}

/// Whether `id` is `ancestor` or lies below it. Also answers yes on a cycle, so that a cycle
/// is never built.
fn is_within(nodes: &[Node], id: Id, ancestor: Id) -> bool {
    let mut cursor = Some(id);
    let mut steps = 0;
    while let Some(current) = cursor {
        if current == ancestor {
            return true;
        }
        steps += 1;
        if steps > nodes.len() {
            return true;
        }
        cursor = nodes.get(current).and_then(|node| node.parent);
    }
    false
}

/// Removes `child` from its parent, if it has one.
fn detach(nodes: &mut [Node], child: Id) {
    let Some(parent) = nodes.get_mut(child).and_then(|node| node.parent.take()) else {
        return;
    };
    if let Some(parent) = nodes.get_mut(parent) {
        parent.children.retain(|&id| id != child);
    }
}

/// Makes `child` the last child of `parent`.
fn attach(nodes: &mut [Node], parent: Id, child: Id) {
    if parent == DROPPED || child == DROPPED || is_within(nodes, parent, child) {
        return;
    }
    detach(nodes, child);
    if let Some(parent_node) = nodes.get_mut(parent) {
        parent_node.children.push(child);
    }
    if let Some(child_node) = nodes.get_mut(child) {
        child_node.parent = Some(parent);
    }
}

/// Appends text to `parent`: merged into the last child when that is text too.
fn append_text(nodes: &mut Vec<Node>, parent: Id, text: &str) {
    if parent == DROPPED {
        return;
    }
    let last = nodes
        .get(parent)
        .and_then(|node| node.children.last().copied());
    if let Some(last) = last
        && let Some(Kind::Text(existing)) = nodes.get_mut(last).map(|node| &mut node.kind)
    {
        existing.push_str(text);
        return;
    }
    if nodes.len() >= MAX_NODES {
        return;
    }
    let id = nodes.len();
    nodes.push(Node {
        kind: Kind::Text(text.to_owned()),
        parent: Some(parent),
        children: Vec::new(),
    });
    attach(nodes, parent, id);
}

/// The index of `child` among the children of `parent`.
fn position(nodes: &[Node], parent: Id, child: Id) -> Option<usize> {
    nodes
        .get(parent)?
        .children
        .iter()
        .position(|&id| id == child)
}

/// Inserts `child` at `index` among the children of `parent`.
fn insert_child(nodes: &mut [Node], parent: Id, index: usize, child: Id) {
    if let Some(parent_node) = nodes.get_mut(parent) {
        parent_node.children.insert(index, child);
    }
    if let Some(child_node) = nodes.get_mut(child) {
        child_node.parent = Some(parent);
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
                self.push_text(run.to_owned(), ctx);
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
    fn document(&self) -> Doc {
        let mut flow = Flow::default();
        self.children(DOCUMENT, 0, &Ctx::default(), &mut flow);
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
            // `span`, and any element this reader does not know: its children, as they are.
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

/// The prefixes a plain-text URL starts with. The scheme part is case-insensitive.
const URL_PREFIXES: [&str; 3] = ["https://", "http://", "www."];

/// Punctuation a plain-text URL does not end with: it closes the sentence.
const URL_TRAILING_PUNCTUATION: &[char] = &['.', ',', ';', ':', '!', '?', '\'', '"'];

/// Splits `text` into its runs: a URL is a run with its href (`www.` gets `https://`), and the
/// text between the URLs is a run without one. Empty text gives one empty run.
fn split_links(text: &str) -> Vec<(&str, Option<String>)> {
    let mut runs = Vec::new();
    let mut plain = 0;
    for (start, _) in text.char_indices() {
        if start < plain || !is_word_start(text, start) {
            continue;
        }
        let Some((url, href)) = url_at(&text[start..]) else {
            continue;
        };
        if start > plain {
            runs.push((&text[plain..start], None));
        }
        runs.push((url, Some(href)));
        plain = start + url.len();
    }
    runs.push((&text[plain..], None));
    runs
}

/// Whether `text` may hold a plain-text URL: one byte scan, without the word-by-word parse. Most
/// bodies hold none, and the timeline asks for the links of every row on each diff.
pub(crate) fn may_hold_url(text: &str) -> bool {
    text.as_bytes()
        .windows(4)
        .any(|window| window.eq_ignore_ascii_case(b"www.") || window.eq_ignore_ascii_case(b"http"))
}

/// The hrefs of the URLs in `text`, in order, as [`split_links`] finds them (`www.` gets
/// `https://`). The link previews use it, so a body and its previews agree on what a link is.
pub(crate) fn find_urls(text: &str) -> Vec<String> {
    // Most bodies hold no link: one byte scan tells so, without the word-by-word parse. The
    // timeline asks for the links of every row on each diff.
    let has_prefix = text
        .as_bytes()
        .windows(4)
        .any(|window| window.eq_ignore_ascii_case(b"www.") || window.eq_ignore_ascii_case(b"http"));
    if !has_prefix {
        return Vec::new();
    }
    split_links(text)
        .into_iter()
        .filter_map(|(_, href)| href)
        .collect()
}

/// Whether `start` is the start of a word: the text begins there, or the char before it is not
/// a letter or a digit (in any script).
fn is_word_start(text: &str, start: usize) -> bool {
    text[..start]
        .chars()
        .next_back()
        .is_none_or(|ch| !ch.is_alphanumeric())
}

/// The URL that `rest` starts with, as its text and its href. `None` when `rest` does not start
/// with a URL prefix, or when the URL has nothing after its prefix, or when its href is not safe.
fn url_at(rest: &str) -> Option<(&str, String)> {
    let prefix: &str = URL_PREFIXES.into_iter().find(|prefix| {
        rest.get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
    })?;
    let end = rest
        .find(|ch: char| ch.is_whitespace() || ch == '<')
        .unwrap_or(rest.len());
    let url = trim_url(&rest[..end], prefix.len())?;
    let href = if prefix == "www." {
        format!("https://{url}")
    } else {
        url.to_owned()
    };
    safe_href(&href).map(|href| (url, href))
}

/// `candidate` without the punctuation it ends with, and without a closing `)` or `]` that has
/// no opener in it. `None` when nothing but the `prefix_len` bytes of the prefix are left.
/// One pass from the end: the brackets are counted once, and each unmatched closer taken off
/// lowers its count.
fn trim_url(candidate: &str, prefix_len: usize) -> Option<&str> {
    let mut parens = (
        candidate.matches('(').count(),
        candidate.matches(')').count(),
    );
    let mut brackets = (
        candidate.matches('[').count(),
        candidate.matches(']').count(),
    );
    let mut url = candidate;
    while let Some(ch) = url.chars().next_back() {
        match ch {
            ')' if parens.1 > parens.0 => parens.1 -= 1,
            ']' if brackets.1 > brackets.0 => brackets.1 -= 1,
            _ if is_trailing_url_char(ch) => {}
            _ => break,
        }
        url = &url[..url.len() - ch.len_utf8()];
    }
    (url.len() > prefix_len).then_some(url)
}

/// Whether a plain-text URL does not end with `ch`: the ASCII punctuation of
/// [`URL_TRAILING_PUNCTUATION`], a non-ASCII symbol such as an emoji, or a `>` that closes an
/// `<url>` wrapper (a URL never holds a `<`, so a `>` at its end has no opener).
fn is_trailing_url_char(ch: char) -> bool {
    URL_TRAILING_PUNCTUATION.contains(&ch) || ch == '>' || (!ch.is_ascii() && !ch.is_alphanumeric())
}

/// The kind and target id of a matrix.to link to a user, a room or an event:
/// `https://matrix.to/#/<id>[/<event>][?via=...]`. `None` for any other link.
pub(super) fn matrix_to_target(href: &str) -> Option<(PillKind, String)> {
    let rest = href.strip_prefix("https://matrix.to/#/")?;
    let path = rest.split('?').next()?;
    // The path is split on its raw `/`, then each part is decoded: an escaped `%2F` inside a
    // part stays inside it, and cannot make a new part (an event) out of the id.
    let mut parts = path.split('/');
    let id = percent_decode(parts.next()?)?;
    // A second part must decode, and it is the event when it starts with `$`.
    let event = match parts.next() {
        None => false,
        Some(part) => percent_decode(part)?.starts_with('$'),
    };
    let kind = match id.chars().next()? {
        '@' if !event => PillKind::User,
        '#' | '!' if event => PillKind::Event,
        '#' | '!' => PillKind::Room,
        _ => return None,
    };
    // A matrix id is `sigil localpart:server`, and has no `/` of its own.
    (id.contains(':') && !id.contains('/')).then_some((kind, id))
}

/// `text` with its `%XX` escapes decoded. `None` for an escape that is not two hex digits
/// (`%`, `%+1`, `%é`), or for bytes that are not UTF-8.
fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let digits = bytes.get(index + 1..index + 3)?;
            if !digits.iter().all(u8::is_ascii_hexdigit) {
                return None;
            }
            let hex = std::str::from_utf8(digits).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests;
