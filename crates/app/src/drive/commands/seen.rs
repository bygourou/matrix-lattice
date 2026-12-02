//! What the driver sees: the widgets of the dump that a query can reach (`Seen`, `visible`), how a
//! query matches them (`candidates`, `matching`), the toasts that are new since the last reply, and the
//! text of a lookup that found nothing (`closest`, `list`, `clip`).

use super::*;

/// A widget that is on screen: its kind, label and the part of its bounds that is visible.
pub(super) struct Seen {
    pub(super) kind: Kind,
    pub(super) label: Option<String>,
    pub(super) rect: Rectangle,
    pub(super) focused: bool,
    pub(super) offset_y: Option<f32>,
}

impl Seen {
    pub(super) fn is_text(&self) -> bool {
        matches!(self.kind, Kind::Text | Kind::Label | Kind::TextInput)
            && self.toast().is_none()
            && self.label.as_ref().is_some_and(|label| !label.is_empty())
    }

    /// The text of a toast card, from its accessible name ([`ACCESSIBLE_PREFIX`]).
    pub(super) fn toast(&self) -> Option<&str> {
        if self.kind != Kind::Label {
            return None;
        }
        self.label.as_deref()?.strip_prefix(ACCESSIBLE_PREFIX)
    }

    pub(super) fn text(&self) -> &str {
        self.label.as_deref().unwrap_or_default()
    }

    pub(super) fn at(&self) -> String {
        let r = self.rect;
        format!(
            "@{},{} {}x{}",
            r.x.round(),
            r.y.round(),
            r.width.round(),
            r.height.round()
        )
    }
}

/// The widgets of `nodes` that are on screen, clipped by the window and by the scrollables
/// around them.
pub(super) fn visible(nodes: &[Node], size: Size) -> Vec<Seen> {
    let window = Rectangle::new(Point::ORIGIN, size);
    // The scrollables around the current node: depth, clip on screen, and the content shift.
    // iced reports the widgets of a scrollable's content where they are laid out, before the
    // scroll offset: on screen they are `translation` higher.
    let mut clips: Vec<(usize, Rectangle, Vector)> = Vec::new();
    let mut out = Vec::new();
    for node in nodes {
        while clips.last().is_some_and(|(depth, ..)| *depth >= node.depth) {
            clips.pop();
        }
        let shift = clips
            .iter()
            .fold(Vector::new(0.0, 0.0), |sum, (.., by)| sum + *by);
        let mut rect = Some(window);
        for (_, clip, _) in &clips {
            rect = rect.and_then(|r| r.intersection(clip));
        }
        let bounds = Rectangle {
            x: node.bounds.x - shift.x,
            y: node.bounds.y - shift.y,
            ..node.bounds
        };
        let own = rect.and_then(|r| r.intersection(&bounds));
        if node.kind == Kind::Scrollable {
            clips.push((node.depth, bounds, node.offset.unwrap_or_default()));
        }
        if let Some(rect) = own.filter(|r| r.width > 0.0 && r.height > 0.0) {
            out.push(Seen {
                kind: node.kind,
                label: node.label.clone(),
                rect,
                focused: node.focused,
                offset_y: node.offset.map(|offset| offset.y),
            });
        }
    }
    out
}

/// The widgets a query matches: text inputs for `#input`, else the texts that contain it.
pub(super) fn candidates<'a>(seen: &'a [Seen], query: &str) -> Vec<&'a Seen> {
    if query == "#input" {
        seen.iter().filter(|s| s.kind == Kind::TextInput).collect()
    } else {
        matching(seen, query)
    }
}

/// The widgets a pointer command can reach: when an overlay (a modal) is open, the ones after its
/// marker, which is the topmost layer. The layers before it are under the scrim.
pub(super) fn in_reach(seen: &[Seen]) -> &[Seen] {
    match seen.iter().rposition(|s| s.kind == Kind::Overlay) {
        Some(at) => &seen[at + 1..],
        None => seen,
    }
}

/// The on-screen texts `query` names: the exact matches, else the ones that contain it (ignoring case).
pub(super) fn matching<'a>(seen: &'a [Seen], query: &str) -> Vec<&'a Seen> {
    let exact: Vec<&Seen> = seen
        .iter()
        .filter(|s| s.is_text() && s.text() == query)
        .collect();
    if !exact.is_empty() {
        return exact;
    }
    let needle = query.to_lowercase();
    seen.iter()
        .filter(|s| s.is_text() && s.text().to_lowercase().contains(&needle))
        .collect()
}

/// The toasts on screen, by their text.
pub(super) fn toasts_on(seen: &[Seen]) -> Vec<String> {
    seen.iter()
        .filter_map(|s| s.toast().map(str::to_owned))
        .collect()
}

/// The toasts of `now` that are not in `shown` (the last reply's), and `now` becomes `shown`.
pub(super) fn fresh_toasts(shown: &mut Vec<String>, now: Vec<String>) -> Vec<String> {
    let mut before = std::mem::take(shown);
    let mut fresh = Vec::new();
    for text in &now {
        match before.iter().position(|old| old == text) {
            Some(at) => {
                before.swap_remove(at);
            }
            None => fresh.push(text.clone()),
        }
    }
    *shown = now;
    fresh
}

/// Up to five on-screen texts that look like `query`, as a reply line.
pub(super) fn closest(seen: &[Seen], query: &str) -> String {
    let words: Vec<String> = query
        .to_lowercase()
        .split_whitespace()
        .filter(|w| w.chars().count() >= 3)
        .map(str::to_owned)
        .collect();
    let texts: Vec<&str> = seen
        .iter()
        .filter(|s| s.is_text())
        .map(Seen::text)
        .collect();
    let mut picked: Vec<&str> = Vec::new();
    for text in texts.iter().copied() {
        let lower = text.to_lowercase();
        if picked.len() < 5
            && !picked.contains(&text)
            && words.iter().any(|w| lower.contains(w.as_str()))
        {
            picked.push(text);
        }
    }
    if picked.is_empty() {
        for text in texts.iter().copied() {
            if picked.len() < 5 && !picked.contains(&text) {
                picked.push(text);
            }
        }
    }
    let shown: Vec<String> = picked.iter().map(|t| format!("{:?}", clip(t))).collect();
    format!("closest: {}\n", shown.join(" | "))
}

pub(super) fn list(out: &mut String, sign: &str, texts: &[&String]) {
    if texts.is_empty() {
        return;
    }
    let shown: Vec<String> = texts
        .iter()
        .take(8)
        .map(|t| format!("{:?}", clip(t)))
        .collect();
    let more = texts.len().saturating_sub(8);
    let _ = write!(out, "{sign} {}", shown.join(" | "));
    if more > 0 {
        let _ = write!(out, " (+{more} more)");
    }
    out.push('\n');
}

/// A text cut to 60 characters.
pub(super) fn clip(text: &str) -> String {
    clip_to(text, 60)
}

/// A text on one line, cut to `max` characters (the last one is `…`).
pub(super) fn clip_to(text: &str, max: usize) -> String {
    let one_line = text.replace('\n', " ");
    if one_line.chars().count() > max {
        let cut: String = one_line.chars().take(max.saturating_sub(1)).collect();
        format!("{cut}…")
    } else {
        one_line
    }
}

pub(super) fn cap_lines(text: String) -> String {
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() <= MAX_LINES {
        return text;
    }
    let mut out = lines[..MAX_LINES - 1].join("\n");
    let _ = write!(out, "\n… {} more lines", lines.len() - (MAX_LINES - 1));
    out
}
