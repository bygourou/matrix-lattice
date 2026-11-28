//! The widget tree of a laid-out UI, one line per widget, in traversal order: the dump of
//! `tools/ui-dump` (gallery) and of `tools/drive` (the live app, W15).
//!
//! Widgets come from iced's `Operation` visitor. It reports containers, texts, text inputs
//! (value and focus), scrollables (offset) and the accessible labels of labelled widgets
//! (D27: a `label "…"` line, printed just before the widget it names). A button is a
//! `container` holding its label as a `text`. An icon-only button carries the `IconOnly` mark (a
//! `button` line with its glyph's bounds): iced reports neither buttons nor svgs. Bounds are
//! there, so an agent can `click X Y` a button without text.

use std::any::Any;
use std::fmt::Write as _;

use iced::advanced::widget::operation::{Focusable, Scrollable, TextInput};
use iced::advanced::widget::{Id, Operation};
use iced::{Rectangle, Theme, Vector};
use iced_test::runtime::user_interface::UserInterface;

use crate::widgets::accessible::{AccessibleLabel, IconOnly, OverlayLayer};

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
    Button,
    /// The start of an overlay (a modal) layer: the nodes after it are the topmost layer.
    Overlay,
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
            Kind::Button => "button",
            Kind::Overlay => "overlay",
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
    /// The bounds of the last accessible label, until a text: an icon button inside them is
    /// named by that `label` line, so it gets no line of its own.
    label_box: Option<Rectangle>,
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
        self.label_box = None;
        self.push(Kind::Text, Some(text.to_owned()), bounds);
    }

    /// The accessible label of a labelled widget (D27) is a `label` line; any other custom
    /// state is an `other` line.
    fn custom(&mut self, _id: Option<&Id>, bounds: Rectangle, state: &mut dyn Any) {
        if let Some(label) = state.downcast_ref::<AccessibleLabel>() {
            self.label_box = Some(bounds);
            self.push(Kind::Label, Some(label.0.clone()), bounds);
        } else if state.is::<OverlayLayer>() {
            self.push(Kind::Overlay, None, bounds);
        } else if state.is::<IconOnly>() {
            let named = self
                .label_box
                .is_some_and(|label| label.contains(bounds.center()));
            if !named {
                self.push(Kind::Button, None, bounds);
            }
        } else {
            self.push(Kind::Other, None, bounds);
        }
    }
}

/// The nodes of the UI, in traversal order.
pub fn collect<M, R: iced::advanced::Renderer>(
    ui: &mut UserInterface<'_, M, Theme, R>,
    renderer: &R,
) -> Vec<Node> {
    let mut collect = Collect::default();
    ui.operate(renderer, &mut collect);
    collect.nodes
}

/// The printed tree: one line per node, indented two spaces per depth, then a `… N more` line
/// when the tree is longer than `max_lines` nodes. `max_lines == 0` prints every node.
pub fn text(nodes: &[Node], max_lines: usize) -> String {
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

    use super::{DEFAULT_MAX_LINES, Kind, Node, text};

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
    fn default_cap_is_400_nodes() {
        assert_eq!(DEFAULT_MAX_LINES, 400);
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

    #[test]
    fn an_icon_only_button_is_a_button_line_with_its_bounds() {
        use iced::advanced::widget::Operation as _;

        use crate::widgets::accessible::IconOnly;

        let bounds = Rectangle::new(iced::Point::new(4.0, 6.0), Size::new(16.0, 16.0));
        let mut collect = super::Collect::default();
        collect.custom(None, bounds, &mut IconOnly);
        let out = text(&collect.nodes, 0);
        assert_eq!(out, "button [4,6 16x16]\n", "{out}");
        assert_eq!(collect.nodes[0].kind, Kind::Button);
        assert_eq!(collect.nodes[0].label, None);
    }

    #[test]
    fn a_labelled_icon_button_is_only_its_label_line() {
        use iced::advanced::widget::Operation as _;

        use crate::widgets::accessible::{AccessibleLabel, IconOnly};

        let bounds = Rectangle::new(iced::Point::new(4.0, 6.0), Size::new(32.0, 32.0));
        let mut collect = super::Collect::default();
        collect.custom(None, bounds, &mut AccessibleLabel("Add".to_owned()));
        collect.container(None, bounds);
        collect.custom(None, bounds, &mut IconOnly);
        let out = text(&collect.nodes, 0);
        assert_eq!(
            out, "label \"Add\" [4,6 32x32]\ncontainer [4,6 32x32]\n",
            "{out}"
        );
    }
}
