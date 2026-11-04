//! `--dump`: the widget tree of a laid-out page, one line per widget, in traversal order.
//!
//! Widgets come from iced's `Operation` visitor. It reports containers, texts, text inputs
//! (value and focus) and scrollables (offset). A button is a `container` holding its label
//! as a `text`: iced does not report buttons, so `button` and `[disabled]` never appear.

use std::any::Any;
use std::fmt::Write as _;

use iced::advanced::widget::operation::{Focusable, Scrollable, TextInput};
use iced::advanced::widget::{Id, Operation};
use iced::{Rectangle, Theme, Vector};
use iced_test::runtime::user_interface::UserInterface;

use super::Renderer;

/// Node lines printed before the `… N more` line.
pub const MAX_LINES: usize = 120;

/// The kind of a node, as printed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Container,
    Text,
    TextInput,
    Scrollable,
    Other,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Container => "container",
            Kind::Text => "text",
            Kind::TextInput => "text_input",
            Kind::Scrollable => "scrollable",
            Kind::Other => "other",
        }
    }
}

/// One widget of the tree.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub kind: Kind,
    /// Nesting depth; the root is 0.
    pub depth: usize,
    /// Text content (`text`) or value (`text_input`).
    pub label: Option<String>,
    pub bounds: Rectangle,
    pub focused: bool,
    /// Scroll offset of a `scrollable`.
    pub offset: Option<Vector>,
}

/// Collects the nodes of a laid-out UI, in traversal order.
#[derive(Default)]
struct Collect {
    depth: usize,
    nodes: Vec<Node>,
}

impl Collect {
    fn push(&mut self, kind: Kind, label: Option<String>, bounds: Rectangle) -> &mut Node {
        self.nodes.push(Node {
            kind,
            depth: self.depth,
            label,
            bounds,
            focused: false,
            offset: None,
        });
        let index = self.nodes.len() - 1;
        &mut self.nodes[index]
    }
}

impl Operation for Collect {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        self.depth += 1;
        operate(self);
        self.depth -= 1;
    }

    fn container(&mut self, _id: Option<&Id>, bounds: Rectangle) {
        self.push(Kind::Container, None, bounds);
    }

    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        bounds: Rectangle,
        _content_bounds: Rectangle,
        translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        self.push(Kind::Scrollable, None, bounds).offset = Some(translation);
    }

    fn text_input(&mut self, _id: Option<&Id>, bounds: Rectangle, state: &mut dyn TextInput) {
        self.push(Kind::TextInput, Some(state.text().to_owned()), bounds);
    }

    /// A text input reports itself and then its focus, with the same bounds: the focus
    /// belongs to the node just pushed.
    fn focusable(&mut self, _id: Option<&Id>, bounds: Rectangle, state: &mut dyn Focusable) {
        let focused = state.is_focused();
        let follows_input = matches!(
            self.nodes.last(),
            Some(node) if node.kind == Kind::TextInput && node.bounds == bounds
        );
        if follows_input {
            if let Some(node) = self.nodes.last_mut() {
                node.focused = focused;
            }
        } else {
            self.push(Kind::Other, None, bounds).focused = focused;
        }
    }

    fn text(&mut self, _id: Option<&Id>, bounds: Rectangle, text: &str) {
        self.push(Kind::Text, Some(text.to_owned()), bounds);
    }

    fn custom(&mut self, _id: Option<&Id>, bounds: Rectangle, _state: &mut dyn Any) {
        self.push(Kind::Other, None, bounds);
    }
}

/// The nodes of the UI, in traversal order.
pub(super) fn collect<M>(
    ui: &mut UserInterface<'_, M, Theme, Renderer>,
    renderer: &Renderer,
) -> Vec<Node> {
    let mut collect = Collect::default();
    ui.operate(renderer, &mut collect);
    collect.nodes
}

/// The printed tree: one line per node, indented two spaces per depth, then `… N more`
/// when the tree is longer than [`MAX_LINES`].
pub(super) fn text(nodes: &[Node]) -> String {
    let mut out = String::new();
    for node in nodes.iter().take(MAX_LINES) {
        out.push_str(&line(node));
        out.push('\n');
    }
    if nodes.len() > MAX_LINES {
        let _ = writeln!(out, "… {} more", nodes.len() - MAX_LINES);
    }
    out
}

fn line(node: &Node) -> String {
    let mut line = " ".repeat(node.depth * 2);
    line.push_str(node.kind.name());
    if let Some(label) = &node.label {
        let _ = write!(line, " {label:?}");
    }
    let bounds = node.bounds;
    let _ = write!(
        line,
        " [{},{} {}x{}]",
        px(bounds.x),
        px(bounds.y),
        px(bounds.width),
        px(bounds.height)
    );
    if let Some(offset) = node.offset {
        let _ = write!(line, " offset={},{}", px(offset.x), px(offset.y));
    }
    if node.focused {
        line.push_str(" [focused]");
    }
    line
}

/// Whole logical pixels, so the output does not depend on sub-pixel layout noise.
fn px(value: f32) -> i64 {
    value.round() as i64
}

#[cfg(test)]
mod tests {
    use super::super::fake::Fake;
    use super::super::transcript;
    use super::MAX_LINES;

    #[test]
    fn dump_shows_button_and_text_labels() {
        let out = transcript(&mut Fake { rows: 0 }, None).expect("dump");
        assert!(out.starts_with("container "), "{out}");
        assert!(out.contains("text \"Save\" ["), "{out}");
        assert!(out.contains("text \"Hello\" ["), "{out}");
    }

    #[test]
    fn dump_is_stable_between_runs() {
        let first = transcript(&mut Fake { rows: 3 }, None).expect("dump");
        let second = transcript(&mut Fake { rows: 3 }, None).expect("dump");
        assert_eq!(first, second);
    }

    #[test]
    fn dump_caps_long_output() {
        let out = transcript(&mut Fake { rows: 300 }, None).expect("dump");
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), MAX_LINES + 1, "{out}");
        // 1 column + 1 button + its text + "Hello" + 300 rows.
        assert_eq!(lines[MAX_LINES], "… 184 more");
    }
}
