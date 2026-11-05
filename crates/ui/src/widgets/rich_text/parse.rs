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
//! Hooks for 5.5b, not implemented here: spoilers (`data-mx-spoiler`), pills (matrix.to
//! links) and custom emoji (`img[data-mx-emoticon]`). An `img` is skipped, its alt text kept.

use std::borrow::Cow;
use std::cell::RefCell;

use html5ever::tendril::TendrilSink;
use html5ever::tree_builder::{ElemName, ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::{
    Attribute, LocalName, Namespace, ParseOpts, QualName, local_name, ns, parse_fragment,
};

use super::model::{Block, Doc, Inline, Style};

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
pub fn parse(html: &str) -> Doc {
    let nodes = build(html);
    Walk { nodes: &nodes }.document()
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

/// The character style and link of the text being read.
#[derive(Debug, Clone, Default)]
struct Ctx {
    style: Style,
    link: Option<String>,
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
    /// added now would be a leading one.
    fn ends_blank(&self) -> bool {
        match self.inlines.last() {
            None | Some(Inline::Break) => true,
            Some(Inline::Text { text, .. }) => text.ends_with(' '),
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
        if out.is_empty() {
            return;
        }
        if let Some(Inline::Text { text, style, link }) = self.inlines.last_mut()
            && *style == ctx.style
            && link.as_deref() == ctx.link.as_deref()
        {
            text.push_str(&out);
            return;
        }
        self.inlines.push(Inline::Text {
            text: out,
            style: ctx.style,
            link: ctx.link.clone(),
        });
    }

    fn line_break(&mut self) {
        self.inlines.push(Inline::Break);
    }
}

/// Drops the trailing breaks and spaces of a paragraph.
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
            None => break,
        }
    }
}

/// The nodes of a parsed tree, read into a [`Doc`].
struct Walk<'a> {
    nodes: &'a [Node],
}

impl Walk<'_> {
    fn document(&self) -> Doc {
        let mut flow = Flow::default();
        self.children(DOCUMENT, 0, &Ctx::default(), &mut flow);
        Doc {
            blocks: flow.finish(),
        }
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
        // 5.5b hooks, not implemented yet: a `span` with `data-mx-spoiler` (spoiler), an `a`
        // to a matrix.to link (pill) and `img[data-mx-emoticon]` (custom emoji). Today they
        // read as a transparent span, a plain link and an image with its alt text.
        match local {
            "b" | "strong" => self.children(id, depth, &with(ctx, |s| s.bold = true), flow),
            "i" | "em" => self.children(id, depth, &with(ctx, |s| s.italic = true), flow),
            "s" | "strike" | "del" => {
                self.children(id, depth, &with(ctx, |s| s.strike = true), flow);
            }
            "u" => self.children(id, depth, &with(ctx, |s| s.underline = true), flow),
            "code" => self.children(id, depth, &with(ctx, |s| s.code = true), flow),
            "a" => {
                let link_ctx = match attr(attrs, "href").and_then(safe_href) {
                    Some(href) => Ctx {
                        style: ctx.style,
                        link: Some(href),
                    },
                    None => ctx.clone(),
                };
                self.children(id, depth, &link_ctx, flow);
            }
            "br" => flow.line_break(),
            "img" => {
                if let Some(alt) = attr(attrs, "alt") {
                    flow.text(alt, ctx);
                }
            }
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
            "pre" => self.code_block(id, flow),
            "hr" => {
                flow.close();
                flow.blocks.push(Block::Rule);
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
        let mut stack = vec![id];
        while let Some(current) = stack.pop() {
            let Some(node) = self.nodes.get(current) else {
                continue;
            };
            match &node.kind {
                Kind::Text(text) => flow.text(text, ctx),
                Kind::Element { .. } => {
                    let Some((local, _)) = self.element_info(current) else {
                        continue;
                    };
                    if SKIPPED.contains(&local) {
                        continue;
                    }
                    if local == "br" {
                        flow.line_break();
                    }
                    stack.extend(node.children.iter().rev());
                }
                Kind::Document | Kind::Other => {}
            }
        }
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
    fn code_block(&self, id: Id, flow: &mut Flow) {
        flow.close();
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
        flow.blocks.push(Block::Code {
            language,
            text: text.to_owned(),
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The inlines of the first paragraph, which must be one.
    fn first_runs(doc: &Doc) -> &[Inline] {
        match doc.blocks.first() {
            Some(Block::Paragraph(inlines)) => inlines,
            other => panic!("expected a paragraph first, got {other:?}"),
        }
    }

    /// A run as (text, bold, italic, strike, underline, code, link).
    type Run = (String, bool, bool, bool, bool, bool, Option<String>);

    /// Each run of the first paragraph, as a [`Run`].
    fn runs(doc: &Doc) -> Vec<Run> {
        first_runs(doc)
            .iter()
            .map(|inline| match inline {
                Inline::Text { text, style, link } => (
                    text.clone(),
                    style.bold,
                    style.italic,
                    style.strike,
                    style.underline,
                    style.code,
                    link.clone(),
                ),
                Inline::Break => ("<br>".to_owned(), false, false, false, false, false, None),
            })
            .collect()
    }

    fn plain(html: &str) -> String {
        parse(html).plain_text()
    }

    fn text_run(text: &str) -> Inline {
        Inline::Text {
            text: text.to_owned(),
            style: Style::default(),
            link: None,
        }
    }

    #[test]
    fn empty_and_whitespace_only_input_is_an_empty_doc() {
        assert!(parse("").is_empty());
        assert!(parse("   \n\t ").is_empty());
        assert!(parse("<p> </p><br><span> </span>").is_empty());
    }

    #[test]
    fn plain_text_is_a_single_paragraph() {
        assert_eq!(
            parse("hello world"),
            Doc {
                blocks: vec![Block::Paragraph(vec![text_run("hello world")])]
            }
        );
    }

    #[test]
    fn bold_and_strong_are_bold() {
        for html in ["<b>x</b>", "<strong>x</strong>"] {
            let out = runs(&parse(html));
            assert_eq!(out.len(), 1, "{html}");
            assert!(out[0].1 && !out[0].2, "{html}: {out:?}");
        }
    }

    #[test]
    fn italic_and_em_are_italic() {
        for html in ["<i>x</i>", "<em>x</em>"] {
            let out = runs(&parse(html));
            assert!(out[0].2 && !out[0].1, "{html}: {out:?}");
        }
    }

    #[test]
    fn strike_tags_are_struck() {
        for html in ["<s>x</s>", "<strike>x</strike>", "<del>x</del>"] {
            let out = runs(&parse(html));
            assert!(out[0].3, "{html}: {out:?}");
        }
    }

    #[test]
    fn u_is_underlined_and_code_is_code() {
        let out = runs(&parse("<u>a</u><code>b</code>"));
        assert_eq!(out[0].0, "a");
        assert!(out[0].4);
        assert_eq!(out[1].0, "b");
        assert!(out[1].5 && !out[1].4);
    }

    #[test]
    fn nested_tags_flatten_into_one_run_style() {
        let out = runs(&parse("<b>a <i>b <s>c</s></i></b>"));
        assert_eq!(out.len(), 3, "{out:?}");
        assert_eq!(
            out[0],
            ("a ".to_owned(), true, false, false, false, false, None)
        );
        assert_eq!(
            out[1],
            ("b ".to_owned(), true, true, false, false, false, None)
        );
        assert_eq!(
            out[2],
            ("c".to_owned(), true, true, true, false, false, None)
        );
    }

    #[test]
    fn adjacent_runs_of_equal_style_merge() {
        let out = runs(&parse("<b>a</b><b>b</b>c"));
        assert_eq!(out.len(), 2, "{out:?}");
        assert_eq!(out[0].0, "ab");
        assert!(out[0].1);
        assert_eq!(out[1].0, "c");
        assert!(!out[1].1);
    }

    #[test]
    fn links_keep_http_https_mailto_and_matrix_targets() {
        for href in [
            "https://example.org/a?b=c",
            "http://example.org",
            "mailto:someone@example.org",
            "matrix:roomid/abc:example.org",
            "HTTPS://EXAMPLE.ORG",
        ] {
            let html = format!("<a href=\"{href}\">go</a>");
            let out = runs(&parse(&html));
            assert_eq!(out[0].6.as_deref(), Some(href), "{html}");
        }
    }

    #[test]
    fn links_with_other_schemes_keep_their_text_only() {
        for href in [
            "javascript:alert(1)",
            "data:text/html,hi",
            "file:///etc/passwd",
            "/relative/path",
            "example.org",
        ] {
            let html = format!("<a href=\"{href}\">click</a>");
            let out = runs(&parse(&html));
            assert_eq!(out.len(), 1, "{html}");
            assert_eq!(out[0].0, "click");
            assert_eq!(out[0].6, None, "{html} kept its target");
        }
    }

    #[test]
    fn a_control_character_does_not_hide_a_bad_scheme() {
        let out = runs(&parse("<a href=\"java\tscript:alert(1)\">x</a>"));
        assert_eq!(out[0].6, None);
    }

    #[test]
    fn a_link_without_href_keeps_its_text() {
        let out = runs(&parse("<a name=\"top\">top</a>"));
        assert_eq!(
            out,
            vec![("top".to_owned(), false, false, false, false, false, None)]
        );
    }

    #[test]
    fn link_style_is_kept_inside_the_link() {
        let out = runs(&parse("<a href=\"https://x.y\"><b>bold</b> plain</a>"));
        assert_eq!(out[0].0, "bold");
        assert!(out[0].1);
        assert_eq!(out[0].6.as_deref(), Some("https://x.y"));
        assert_eq!(out[1].0, " plain");
        assert_eq!(out[1].6.as_deref(), Some("https://x.y"));
    }

    #[test]
    fn whitespace_runs_collapse_to_one_space() {
        assert_eq!(plain("a   b\n\n\tc"), "a b c");
    }

    #[test]
    fn whitespace_between_tags_collapses_once() {
        let out = runs(&parse("<b>a</b>   <i>b</i>"));
        assert_eq!(out[0].0, "a");
        assert_eq!(out[1].0, " ");
        assert_eq!(out[2].0, "b");
    }

    #[test]
    fn non_breaking_space_is_not_collapsed() {
        assert_eq!(plain("a\u{a0}\u{a0}b"), "a\u{a0}\u{a0}b");
    }

    #[test]
    fn paragraphs_are_blocks_and_their_edges_are_trimmed() {
        let doc = parse("<p>  one  </p><p>two</p>");
        assert_eq!(
            doc.blocks,
            vec![
                Block::Paragraph(vec![text_run("one")]),
                Block::Paragraph(vec![text_run("two")]),
            ]
        );
    }

    #[test]
    fn text_directly_under_the_body_is_an_implicit_paragraph() {
        let doc = parse("loose <p>block</p> tail");
        assert_eq!(
            doc.blocks,
            vec![
                Block::Paragraph(vec![text_run("loose")]),
                Block::Paragraph(vec![text_run("block")]),
                Block::Paragraph(vec![text_run("tail")]),
            ]
        );
    }

    #[test]
    fn br_is_a_break_and_trailing_breaks_are_dropped() {
        let out = runs(&parse("one<br>two<br>"));
        assert_eq!(out.len(), 3, "{out:?}");
        assert_eq!(out[0].0, "one");
        assert_eq!(out[1].0, "<br>");
        assert_eq!(out[2].0, "two");
    }

    #[test]
    fn a_leading_break_is_kept() {
        let out = runs(&parse("<br>text"));
        assert_eq!(out[0].0, "<br>");
        assert_eq!(out[1].0, "text");
    }

    #[test]
    fn headings_take_their_level() {
        for level in 1..=6u8 {
            let html = format!("<h{level}>Title</h{level}>");
            assert_eq!(
                parse(&html).blocks,
                vec![Block::Heading {
                    level,
                    inlines: vec![text_run("Title")],
                }],
                "{html}"
            );
        }
    }

    #[test]
    fn a_heading_keeps_its_inline_styles() {
        let doc = parse("<h2>a <em>b</em></h2>");
        match &doc.blocks[0] {
            Block::Heading { level: 2, inlines } => {
                assert_eq!(inlines.len(), 2);
                assert!(matches!(&inlines[1], Inline::Text { style, .. } if style.italic));
            }
            other => panic!("not a heading: {other:?}"),
        }
    }

    #[test]
    fn blockquote_holds_blocks() {
        let doc = parse("<blockquote><p>a</p>b</blockquote>");
        assert_eq!(
            doc.blocks,
            vec![Block::Quote(vec![
                Block::Paragraph(vec![text_run("a")]),
                Block::Paragraph(vec![text_run("b")]),
            ])]
        );
    }

    #[test]
    fn empty_blockquote_is_left_out() {
        assert!(parse("<blockquote> </blockquote>").is_empty());
    }

    #[test]
    fn unordered_list_items() {
        let doc = parse("<ul><li>one</li><li>two</li></ul>");
        assert_eq!(
            doc.blocks,
            vec![Block::List {
                ordered: false,
                start: None,
                items: vec![
                    vec![Block::Paragraph(vec![text_run("one")])],
                    vec![Block::Paragraph(vec![text_run("two")])],
                ],
            }]
        );
    }

    #[test]
    fn ordered_list_keeps_its_start() {
        let doc = parse("<ol start=\"5\"><li>a</li></ol>");
        assert!(matches!(
            &doc.blocks[0],
            Block::List {
                ordered: true,
                start: Some(5),
                ..
            }
        ));
        let doc = parse("<ol><li>a</li></ol>");
        assert!(matches!(
            &doc.blocks[0],
            Block::List {
                ordered: true,
                start: None,
                ..
            }
        ));
        let doc = parse("<ol start=\"nope\"><li>a</li></ol>");
        assert!(matches!(&doc.blocks[0], Block::List { start: None, .. }));
    }

    #[test]
    fn nested_lists_sit_inside_their_item() {
        let doc = parse("<ul><li>outer<ul><li>inner</li></ul></li></ul>");
        let Block::List { items, .. } = &doc.blocks[0] else {
            panic!("not a list: {:?}", doc.blocks);
        };
        assert_eq!(items.len(), 1);
        assert_eq!(items[0][0], Block::Paragraph(vec![text_run("outer")]));
        assert!(matches!(&items[0][1], Block::List { items, .. } if items.len() == 1));
    }

    #[test]
    fn whitespace_between_items_adds_no_item() {
        let doc = parse("<ul>\n  <li>a</li>\n  <li>b</li>\n</ul>");
        let Block::List { items, .. } = &doc.blocks[0] else {
            panic!("not a list");
        };
        assert_eq!(items.len(), 2);
    }

    #[test]
    fn a_list_without_items_is_left_out() {
        assert!(parse("<ul></ul><ol> </ol>").is_empty());
    }

    #[test]
    fn pre_is_a_code_block_with_its_whitespace() {
        let doc = parse("<pre>fn main() {\n    run();\n}</pre>");
        assert_eq!(
            doc.blocks,
            vec![Block::Code {
                language: None,
                text: "fn main() {\n    run();\n}".to_owned(),
            }]
        );
    }

    #[test]
    fn code_inside_pre_gives_the_language() {
        let doc = parse("<pre><code class=\"language-rust extra\">let x = 1;\n</code></pre>");
        assert_eq!(
            doc.blocks,
            vec![Block::Code {
                language: Some("rust".to_owned()),
                text: "let x = 1;".to_owned(),
            }]
        );
    }

    #[test]
    fn code_class_without_language_prefix_gives_none() {
        let doc = parse("<pre><code class=\"hljs\">x</code></pre>");
        assert!(matches!(&doc.blocks[0], Block::Code { language: None, .. }));
        let doc = parse("<pre><code class=\"language-\">x</code></pre>");
        assert!(matches!(&doc.blocks[0], Block::Code { language: None, .. }));
    }

    #[test]
    fn pre_keeps_br_as_a_newline() {
        let doc = parse("<pre>a<br>b</pre>");
        assert!(matches!(&doc.blocks[0], Block::Code { text, .. } if text == "a\nb"));
    }

    #[test]
    fn blank_pre_is_left_out() {
        assert!(parse("<pre>  \n</pre>").is_empty());
    }

    #[test]
    fn hr_is_a_rule() {
        let doc = parse("<p>a</p><hr><p>b</p>");
        assert_eq!(
            doc.blocks,
            vec![
                Block::Paragraph(vec![text_run("a")]),
                Block::Rule,
                Block::Paragraph(vec![text_run("b")]),
            ]
        );
    }

    #[test]
    fn div_breaks_the_paragraph_and_span_does_not() {
        let doc = parse("<div>one</div><div>two</div>");
        assert_eq!(doc.blocks.len(), 2);
        let doc = parse("one<span> two</span>");
        assert_eq!(doc.blocks.len(), 1);
        assert_eq!(doc.plain_text(), "one two");
    }

    #[test]
    fn unknown_elements_render_their_children() {
        assert_eq!(
            plain("<font color=\"x\">old <blink>tags</blink></font>"),
            "old tags"
        );
    }

    #[test]
    fn mx_reply_is_skipped_with_its_content() {
        let html = "<mx-reply><blockquote><a href=\"https://matrix.to/#/x\">In reply to</a> old</blockquote></mx-reply>Answer";
        assert_eq!(plain(html), "Answer");
    }

    #[test]
    fn script_and_style_content_is_skipped() {
        assert_eq!(plain("a<script>alert(1)</script><style>p{}</style>b"), "ab");
    }

    #[test]
    fn img_gives_its_alt_text_only() {
        assert_eq!(
            plain("a <img src=\"mxc://x/y\" alt=\"smile\"> b"),
            "a smile b"
        );
        assert_eq!(plain("a<img src=\"mxc://x/y\">b"), "ab");
    }

    #[test]
    fn stray_closing_tags_are_ignored() {
        assert_eq!(plain("a</b></i>b"), "ab");
    }

    #[test]
    fn a_stray_closing_p_still_ends_a_paragraph() {
        // The HTML parser turns `</p>` with no open `p` into an empty paragraph.
        assert_eq!(plain("a</p>b"), "a\nb");
    }

    #[test]
    fn unclosed_tags_end_with_their_block() {
        let doc = parse("<b>bold<p>next");
        assert!(
            matches!(&doc.blocks[0], Block::Paragraph(inlines) if matches!(&inlines[0], Inline::Text { style, .. } if style.bold))
        );
        assert_eq!(doc.plain_text(), "bold\nnext");
    }

    #[test]
    fn misnested_tags_still_give_text_in_order() {
        assert_eq!(plain("<b><i>x</b>y</i>z"), "xyz");
    }

    #[test]
    fn an_unclosed_p_chain_gives_one_paragraph_each() {
        let doc = parse("<p>a<p>b<p>c");
        assert_eq!(doc.blocks.len(), 3);
    }

    #[test]
    fn deep_nesting_is_flattened_to_text() {
        let html = format!("{}deep{}", "<b>".repeat(100), "</b>".repeat(100));
        let doc = parse(&html);
        assert_eq!(doc.plain_text(), "deep");
    }

    #[test]
    fn deep_nested_quotes_do_not_exhaust_the_stack() {
        let html = format!(
            "{}bottom{}",
            "<blockquote>".repeat(3000),
            "</blockquote>".repeat(3000)
        );
        let doc = parse(&html);
        assert_eq!(doc.plain_text(), "bottom");
        let mut depth = 0;
        let mut cursor = &doc.blocks;
        while let Some(Block::Quote(inner)) = cursor.first() {
            depth += 1;
            cursor = inner;
        }
        assert!(depth <= MAX_DEPTH, "quotes nest {depth} deep");
    }

    #[test]
    fn many_nodes_are_capped() {
        let html = "<i>a</i>".repeat(10_000);
        let nodes = build(&html);
        assert!(nodes.len() <= MAX_NODES, "{} nodes", nodes.len());
        let text = parse(&html).plain_text();
        assert!(!text.is_empty());
        assert!(text.len() <= MAX_NODES, "{} letters kept", text.len());
    }

    #[test]
    fn a_leading_space_in_href_is_trimmed_before_the_scheme_check() {
        let out = runs(&parse("<a href=\"  https://example.org\">x</a>"));
        assert_eq!(out[0].6.as_deref(), Some("https://example.org"));
        let out = runs(&parse("<a href=\" javascript:alert(1)\">x</a>"));
        assert_eq!(out[0].6, None);
    }

    #[test]
    fn list_start_at_the_top_of_i64_is_kept() {
        let doc = parse("<ol start=\"9223372036854775807\"><li>a</li><li>b</li></ol>");
        assert!(matches!(
            &doc.blocks[0],
            Block::List { start: Some(start), .. } if *start == i64::MAX
        ));
    }

    #[test]
    fn nested_lists_near_and_past_the_depth_limit_keep_their_text() {
        for levels in [MAX_DEPTH - 1, MAX_DEPTH, MAX_DEPTH + 1, 2 * MAX_DEPTH] {
            let html = format!(
                "{}deep{}",
                "<ul><li>".repeat(levels),
                "</li></ul>".repeat(levels)
            );
            let text = parse(&html).plain_text();
            assert!(text.ends_with("deep"), "{levels} levels: {text:?}");
        }
    }

    #[test]
    fn a_break_past_the_depth_limit_stays_a_line_break() {
        let html = format!("{}a<br>b{}", "<b>".repeat(40), "</b>".repeat(40));
        assert_eq!(plain(&html), "a\nb");
    }

    #[test]
    fn elements_past_the_depth_limit_keep_their_text_but_not_skipped_content() {
        let html = format!(
            "{}x<script>bad()</script>y{}",
            "<span>".repeat(40),
            "</span>".repeat(40)
        );
        assert_eq!(plain(&html), "xy");
    }

    #[test]
    fn skipped_elements_give_no_text() {
        for tag in [
            "noscript", "title", "textarea", "template", "iframe", "noembed", "xmp",
        ] {
            let html = format!("<{tag}>hidden</{tag}>visible");
            assert_eq!(plain(&html), "visible", "{tag}");
        }
    }

    #[test]
    fn pre_with_a_code_child_keeps_all_its_text() {
        assert_eq!(plain("<pre><code>a</code>b</pre>"), "ab");
        assert_eq!(plain("<pre>a<code>b</code></pre>"), "ab");
    }

    #[test]
    fn a_newline_right_after_pre_is_not_content() {
        let doc = parse("<pre>\nx</pre>");
        assert!(matches!(&doc.blocks[0], Block::Code { text, .. } if text == "x"));
    }

    #[test]
    fn long_input_is_cut_and_stays_valid() {
        let html = "é".repeat(MAX_INPUT);
        let text = parse(&html).plain_text();
        assert!(text.len() <= MAX_INPUT);
        assert!(text.chars().all(|ch| ch == 'é'));
        assert!(!text.is_empty());
    }

    #[test]
    fn cut_input_is_a_prefix_of_the_body() {
        let body = format!("{}tail", "x".repeat(MAX_INPUT));
        let text = plain(&body);
        assert!(!text.contains("tail"));
    }

    #[test]
    fn truncate_keeps_char_boundaries() {
        let mut html = "a".repeat(MAX_INPUT - 1);
        html.push('€');
        assert_eq!(truncate(&html).len(), MAX_INPUT - 1);
    }

    #[test]
    fn long_unbroken_word_is_kept_whole() {
        let word = "x".repeat(5000);
        assert_eq!(plain(&format!("<p>{word}</p>")), word);
    }

    #[test]
    fn cjk_and_emoji_survive() {
        assert_eq!(plain("<p>日本語 🦀 é</p>"), "日本語 🦀 é");
    }

    #[test]
    fn plain_text_joins_blocks_with_newlines() {
        let doc = parse("<h1>T</h1><ul><li>a</li><li>b</li></ul><hr><pre>c</pre>");
        assert_eq!(doc.plain_text(), "T\na\nb\nc");
    }

    #[test]
    fn plain_text_of_a_break_is_a_newline() {
        assert_eq!(plain("one<br>two"), "one\ntwo");
    }
}
