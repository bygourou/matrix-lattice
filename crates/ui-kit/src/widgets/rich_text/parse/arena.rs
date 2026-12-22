use super::*;

use html5ever::tree_builder::{ElemName, ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::{Attribute, LocalName, Namespace, QualName, local_name, ns};
use std::borrow::Cow;

/// The name of an element, as the tree builder asks for it.
#[derive(Debug)]
pub(super) struct Name(QualName);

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
pub(super) fn attr_pairs(attrs: Vec<Attribute>) -> Vec<(String, String)> {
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
pub(super) fn is_within(nodes: &[Node], id: Id, ancestor: Id) -> bool {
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
pub(super) fn detach(nodes: &mut [Node], child: Id) {
    let Some(parent) = nodes.get_mut(child).and_then(|node| node.parent.take()) else {
        return;
    };
    if let Some(parent) = nodes.get_mut(parent) {
        parent.children.retain(|&id| id != child);
    }
}

/// Makes `child` the last child of `parent`.
pub(super) fn attach(nodes: &mut [Node], parent: Id, child: Id) {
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
pub(super) fn append_text(nodes: &mut Vec<Node>, parent: Id, text: &str) {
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
pub(super) fn position(nodes: &[Node], parent: Id, child: Id) -> Option<usize> {
    nodes
        .get(parent)?
        .children
        .iter()
        .position(|&id| id == child)
}

/// Inserts `child` at `index` among the children of `parent`.
pub(super) fn insert_child(nodes: &mut [Node], parent: Id, index: usize, child: Id) {
    if let Some(parent_node) = nodes.get_mut(parent) {
        parent_node.children.insert(index, child);
    }
    if let Some(child_node) = nodes.get_mut(child) {
        child_node.parent = Some(parent);
    }
}
