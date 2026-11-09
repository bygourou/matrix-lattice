//! `--dump`: the widget tree of a laid-out page, one line per widget, in traversal order.
//!
//! Widgets come from iced's `Operation` visitor. It reports containers, texts, text inputs
//! (value and focus), scrollables (offset) and the accessible labels of labelled widgets
//! (D27: a `label "…"` line, printed just before the widget it names). A button is a
//! `container` holding its label as a `text`: iced does not report buttons, so `button` and
//! `[disabled]` never appear.

use std::any::Any;
use std::fmt::Write as _;

use iced::advanced::widget::operation::{Focusable, Scrollable, TextInput};
use iced::advanced::widget::{Id, Operation};
use iced::{Rectangle, Theme, Vector};
use iced_test::runtime::user_interface::UserInterface;
use ui::widgets::accessible::AccessibleLabel;

use super::Renderer;

/// Node lines printed before the `… N more` line, unless the caller asks for another cap.
pub const DEFAULT_MAX_LINES: usize = 400;

/// The kind of a node, as printed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Container,
    Text,
    TextInput,
    Scrollable,
    Label,
    Other,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Container => "container",
            Kind::Text => "text",
            Kind::TextInput => "text_input",
            Kind::Scrollable => "scrollable",
            Kind::Label => "label",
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
    /// Text content (`text`), value (`text_input`) or accessible name (`label`).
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

    /// The accessible label of a labelled widget (D27) is a `label` line; any other custom
    /// state is an `other` line.
    fn custom(&mut self, _id: Option<&Id>, bounds: Rectangle, state: &mut dyn Any) {
        match state.downcast_ref::<AccessibleLabel>() {
            Some(label) => {
                self.push(Kind::Label, Some(label.0.clone()), bounds);
            }
            None => {
                self.push(Kind::Other, None, bounds);
            }
        }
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

/// The printed tree: one line per node, indented two spaces per depth, then a `… N more` line
/// when the tree is longer than `max_lines` nodes. `max_lines == 0` prints every node.
pub(super) fn text(nodes: &[Node], max_lines: usize) -> String {
    let shown = if max_lines == 0 {
        nodes.len()
    } else {
        max_lines.min(nodes.len())
    };
    let mut out = String::new();
    for node in nodes.iter().take(shown) {
        out.push_str(&line(node));
        out.push('\n');
    }
    if shown < nodes.len() {
        let _ = writeln!(
            out,
            "… {} more (raise the cap with --max-lines N, 0 for all)",
            nodes.len() - shown
        );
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
    use iced::{Rectangle, Size};

    use iced::Element;
    use ui::widgets::accessible::labelled;

    use super::super::fake::Fake;
    use super::super::{transcript, transcript_capped};
    use super::{DEFAULT_MAX_LINES, Kind, Node, text};
    use crate::registry::{PageMsg, PageView};

    #[test]
    fn dump_shows_button_and_text_labels() {
        let out = transcript(&mut Fake { rows: 0 }, None).expect("dump");
        assert!(out.starts_with("container "), "{out}");
        assert!(out.contains("text \"Save\" ["), "{out}");
        assert!(out.contains("text \"Hello\" ["), "{out}");
    }

    /// A page whose only widget is a text with the accessible label `Send`.
    struct Labelled;

    impl PageView for Labelled {
        fn view(&self) -> Element<'_, PageMsg> {
            labelled(iced::widget::text("x"), "Send")
        }
    }

    #[test]
    fn dump_shows_accessible_label() {
        let out = transcript(&mut Labelled, None).expect("dump");
        let lines: Vec<&str> = out.lines().map(str::trim_start).collect();
        let at = lines
            .iter()
            .position(|line| line.starts_with("label \"Send\" ["))
            .unwrap_or_else(|| panic!("no label line in:\n{out}"));
        assert!(lines[at + 1].starts_with("text \"x\" ["), "{out}");
    }

    #[test]
    fn dump_is_stable_between_runs() {
        let first = transcript(&mut Fake { rows: 3 }, None).expect("dump");
        let second = transcript(&mut Fake { rows: 3 }, None).expect("dump");
        assert_eq!(first, second);
    }

    /// `count` text nodes, `line 0` to `line <count - 1>`, for the cap tests.
    fn line_nodes(count: usize) -> Vec<Node> {
        (0..count)
            .map(|index| Node {
                kind: Kind::Text,
                depth: 0,
                label: Some(format!("line {index}")),
                bounds: Rectangle::with_size(Size::new(1.0, 1.0)),
                focused: false,
                offset: None,
            })
            .collect()
    }

    #[test]
    fn default_cap_truncates_a_longer_tree_to_400_lines() {
        let out = transcript(&mut Fake { rows: 300 }, None).expect("dump");
        assert!(
            !out.contains("more ("),
            "300 rows fit in the default cap:\n{out}"
        );

        let total = transcript_capped(&mut Fake { rows: 500 }, None, 0)
            .expect("dump")
            .lines()
            .count();
        assert!(
            total > DEFAULT_MAX_LINES,
            "{total} nodes is not over the cap"
        );
        let out = transcript(&mut Fake { rows: 500 }, None).expect("dump");
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), DEFAULT_MAX_LINES + 1, "{out}");
        let notice = format!(
            "… {} more (raise the cap with --max-lines N, 0 for all)",
            total - DEFAULT_MAX_LINES
        );
        assert_eq!(lines[DEFAULT_MAX_LINES], notice);
    }

    #[test]
    fn truncation_keeps_the_cap_and_says_how_to_raise_it() {
        let nodes = line_nodes(9);
        let out = text(&nodes, 5);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 6, "{out}");
        assert_eq!(lines[0], "text \"line 0\" [0,0 1x1]");
        assert_eq!(
            lines[5],
            "… 4 more (raise the cap with --max-lines N, 0 for all)"
        );
    }

    #[test]
    fn zero_cap_prints_every_node_without_a_notice() {
        let nodes = line_nodes(9);
        let out = text(&nodes, 0);
        assert_eq!(out.lines().count(), nodes.len(), "{out}");
        assert!(!out.contains("more ("), "{out}");
    }

    #[test]
    fn cap_at_or_above_the_node_count_prints_everything() {
        let nodes = line_nodes(2);
        assert_eq!(text(&nodes, nodes.len()).lines().count(), nodes.len());
        assert!(!text(&nodes, nodes.len() + 3).contains("more ("));
    }
}
