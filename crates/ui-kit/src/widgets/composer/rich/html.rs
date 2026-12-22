//! HTML to display: walks the model's literal HTML into the display text, its styles and the
//! display-to-model offset map (`Rendered`). Used by `RichModel` in the parent module.

use super::*;

/// One piece of the display text and the model range it stands for.
/// Text pieces have equal lengths on both sides; marker and virtual pieces have an empty model
/// range. An atomic piece (a mention pill) is one model character whatever its display length.
#[derive(Debug, Clone, Copy)]
pub(super) struct Seg {
    d0: usize,
    d1: usize,
    m0: usize,
    m1: usize,
    pub(super) atomic: bool,
}

pub(super) struct Rendered {
    pub(super) text: String,
    pub(super) styles: Vec<Style>,
    pub(super) segs: Vec<Seg>,
    pub(super) model_len: usize,
    /// Lone non-breaking spaces (`&nbsp;` alone in a block) seen by the walk.
    pub(super) placeholders: usize,
}

impl Rendered {
    pub(super) fn to_model(&self, display: usize) -> usize {
        for s in &self.segs {
            if display >= s.d0 && display < s.d1 {
                if s.atomic {
                    return if display == s.d0 { s.m0 } else { s.m1 };
                }
                return s.m0 + (display - s.d0).min(s.m1 - s.m0);
            }
        }
        self.model_len
    }

    /// Model range of a display range. A boundary inside a pill moves out of it, so an edit
    /// that touches a pill takes all of it.
    pub(super) fn to_model_range(&self, start: usize, end: usize) -> (usize, usize) {
        let mut a = self.to_model(start);
        let mut b = self.to_model(end);
        for s in self.segs.iter().filter(|s| s.atomic) {
            if start > s.d0 && start < s.d1 {
                a = s.m0;
            }
            if end > s.d0 && end < s.d1 {
                b = s.m1;
            }
        }
        (a, b)
    }

    /// The display ranges of the pills that are not empty.
    pub(super) fn pills(&self) -> Vec<Range<usize>> {
        self.segs
            .iter()
            .filter(|s| s.atomic && s.d1 > s.d0)
            .map(|s| s.d0..s.d1)
            .collect()
    }

    pub(super) fn display_of(&self, model: usize) -> usize {
        // The last match wins: at a block boundary the text after the boundary is preferred.
        let mut found = None;
        for s in &self.segs {
            if s.atomic {
                if model == s.m0 {
                    found = Some(s.d0);
                } else if model == s.m1 {
                    found = Some(s.d1);
                }
            } else if s.m1 > s.m0 {
                if (s.m0..=s.m1).contains(&model) {
                    found = Some(s.d0 + (model - s.m0));
                }
            } else if model == s.m0 {
                found = Some(s.d1);
            }
        }
        match found {
            Some(d) => d,
            None if model >= self.model_len => self.text.len(),
            None => 0,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ListKind {
    Bullet,
    Numbered,
}

/// Per-block state: what the block already holds, to place separators.
#[derive(Default)]
pub(super) struct Block {
    seen_block: bool,
    seen_inline: bool,
    list: Option<ListKind>,
    counter: u32,
}

/// An open element of the HTML: its style (if any) and where its display text starts.
pub(super) struct Open {
    name: String,
    style: Option<StyleKind>,
    start: usize,
    block: bool,
}

pub(super) struct Walker {
    text: String,
    styles: Vec<Style>,
    segs: Vec<Seg>,
    model_len: usize,
    open: Vec<Open>,
    /// Block nesting. The first entry is the document, never popped.
    blocks: Vec<Block>,
    /// Lone `&nbsp;` blocks that still have to be written as a space.
    spaces_left: usize,
    placeholders: usize,
}

/// Walks the literal HTML of the model (`get_content_as_html`) and builds the display text.
/// The first `spaces` lone `&nbsp;` blocks are written as a space (see `RichModel::refresh`).
pub(super) fn walk(html: &str, spaces: usize) -> Rendered {
    let mut w = Walker {
        text: String::new(),
        styles: Vec::new(),
        segs: Vec::new(),
        model_len: 0,
        open: Vec::new(),
        blocks: vec![Block::default()],
        spaces_left: spaces,
        placeholders: 0,
    };
    let mut i = 0;
    while let Some(off) = html[i..].find('<') {
        let lt = i + off;
        let Some(gt) = tag_end(html, lt) else {
            break;
        };
        let before_close = html[lt..].starts_with("</p>") || html[lt..].starts_with("</li>");
        w.text_node(&html[i..lt], before_close);
        let raw = &html[lt + 1..gt];
        i = gt + 1;
        match html[i..].find("</a>").filter(|_| is_pill(raw)) {
            Some(close) => {
                w.pill(&html[i..i + close]);
                i += close + "</a>".len();
            }
            None => w.tag(raw),
        }
    }
    w.text_node(&html[i..], false);
    while let Some(open) = w.open.pop() {
        w.finish(open);
    }
    Rendered {
        text: w.text,
        styles: w.styles,
        segs: w.segs,
        model_len: w.model_len,
        placeholders: w.placeholders,
    }
}

/// Index of the `>` that closes the tag starting at `lt`. A `>` inside a quoted attribute value
/// does not close the tag.
pub(super) fn tag_end(html: &str, lt: usize) -> Option<usize> {
    let mut quote = None;
    for (off, c) in html[lt..].char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, '>') => return Some(lt + off),
            _ => {}
        }
    }
    None
}

/// True for the opening tag of a mention pill (`<a ... data-mention-type=...>`).
pub(super) fn is_pill(raw: &str) -> bool {
    raw.split_whitespace().next() == Some("a") && raw.contains("data-mention-type")
}

impl Walker {
    fn text_node(&mut self, raw: &str, before_close: bool) {
        if raw.is_empty() {
            return;
        }
        // The model writes an empty paragraph or item as a lone non-breaking space.
        if before_close && (raw == "&nbsp;" || raw == "\u{a0}") {
            self.placeholders += 1;
            if self.spaces_left > 0 {
                self.spaces_left -= 1;
                self.emit_text(" ");
            }
            return;
        }
        self.emit_text(&decode(raw));
    }

    fn tag(&mut self, raw: &str) {
        let closing = raw.starts_with('/');
        let body = raw.trim_start_matches('/');
        let name: String = body
            .chars()
            .take_while(|c| !c.is_whitespace() && *c != '/')
            .collect::<String>()
            .to_ascii_lowercase();
        if closing {
            self.close(&name);
            return;
        }
        if name == "br" {
            self.emit_text("\n");
            return;
        }
        if raw.trim_end().ends_with('/') {
            return;
        }
        match name.as_str() {
            "p" | "pre" => self.open_block(name, None, None),
            "blockquote" => self.open_block(name, Some(StyleKind::Quote), None),
            "ul" => self.open_block(name, None, Some(ListKind::Bullet)),
            "ol" => self.open_block(name, None, Some(ListKind::Numbered)),
            "li" => self.open_item(name),
            "strong" | "b" => self.open_inline(name, StyleKind::Bold),
            "em" | "i" => self.open_inline(name, StyleKind::Italic),
            "del" | "s" | "strike" => self.open_inline(name, StyleKind::Strike),
            "u" => self.open_inline(name, StyleKind::Underline),
            "code" => self.open_inline(name, StyleKind::Code),
            "a" => self.open_inline(name, StyleKind::Link),
            _ => {}
        }
    }

    /// A mention pill: its display text stands for one model character.
    fn pill(&mut self, inner: &str) {
        let text = decode(inner);
        let d0 = self.text.len();
        self.text.push_str(&text);
        let m0 = self.model_len;
        self.model_len += 1;
        self.segs.push(Seg {
            d0,
            d1: self.text.len(),
            m0,
            m1: self.model_len,
            atomic: true,
        });
        self.mark_inline();
    }

    fn open_inline(&mut self, name: String, kind: StyleKind) {
        let start = self.text.len();
        self.open.push(Open {
            name,
            style: Some(kind),
            start,
            block: false,
        });
    }

    /// A block sibling after another block gets a counted `\n`. A block after inline text in
    /// the same parent gets an uncounted `\n`, so the display lines up with the model.
    fn separate(&mut self) {
        let (seen_block, seen_inline) = match self.blocks.last() {
            Some(parent) => (parent.seen_block, parent.seen_inline),
            None => (false, false),
        };
        if seen_block {
            self.push_raw("\n", true);
        } else if seen_inline {
            self.push_raw("\n", false);
        }
        if let Some(parent) = self.blocks.last_mut() {
            parent.seen_block = true;
        }
    }

    fn open_block(&mut self, name: String, style: Option<StyleKind>, list: Option<ListKind>) {
        self.separate();
        self.blocks.push(Block {
            list,
            ..Block::default()
        });
        let start = self.text.len();
        self.open.push(Open {
            name,
            style,
            start,
            block: true,
        });
    }

    fn open_item(&mut self, name: String) {
        self.separate();
        let numbered = match self.blocks.last_mut() {
            Some(parent) => match parent.list {
                Some(kind) => {
                    parent.counter += 1;
                    Some((kind, parent.counter))
                }
                None => None,
            },
            None => None,
        };
        self.blocks.push(Block::default());
        let start = self.text.len();
        self.open.push(Open {
            name,
            style: None,
            start,
            block: true,
        });
        let depth = self.blocks.iter().filter(|b| b.list.is_some()).count();
        let indent = "  ".repeat(depth.saturating_sub(1));
        let marker = match numbered {
            Some((ListKind::Numbered, n)) => format!("{indent}{n}. "),
            _ => format!("{indent}• "),
        };
        let marker_start = self.text.len();
        self.push_raw(&marker, false);
        self.styles.push(Style {
            start: marker_start,
            end: self.text.len(),
            kind: StyleKind::ListMarker,
        });
    }

    fn close(&mut self, name: &str) {
        if let Some(idx) = self.open.iter().rposition(|o| o.name == name) {
            while self.open.len() > idx {
                if let Some(open) = self.open.pop() {
                    self.finish(open);
                }
            }
        }
    }

    fn finish(&mut self, open: Open) {
        if let Some(kind) = open.style.filter(|_| self.text.len() > open.start) {
            self.styles.push(Style {
                start: open.start,
                end: self.text.len(),
                kind,
            });
        }
        if open.block && self.blocks.len() > 1 {
            self.blocks.pop();
        }
    }

    /// Appends display text. `counted` text is also model text (one model byte per byte).
    fn push_raw(&mut self, s: &str, counted: bool) {
        let d0 = self.text.len();
        self.text.push_str(s);
        let m0 = self.model_len;
        if counted {
            self.model_len += s.len();
        }
        self.segs.push(Seg {
            d0,
            d1: self.text.len(),
            m0,
            m1: self.model_len,
            atomic: false,
        });
    }

    fn emit_text(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        self.push_raw(s, true);
        self.mark_inline();
    }

    fn mark_inline(&mut self) {
        if let Some(parent) = self.blocks.last_mut() {
            parent.seen_inline = true;
        }
    }
}

/// Decodes the HTML entities the model can write, and turns no-break spaces into spaces (the
/// model counts a space as one byte). Unknown entities stay as they are.
pub(super) fn decode(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 1..];
        let decoded = after
            .find(';')
            .filter(|&end| end <= 10)
            .and_then(|end| entity(&after[..end]).map(|c| (c, end)));
        match decoded {
            Some((c, end)) => {
                out.push(c);
                rest = &after[end + 1..];
            }
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out.replace('\u{a0}', " ")
}

pub(super) fn entity(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some('\u{a0}'),
        _ => {
            let num = name.strip_prefix('#')?;
            let value = match num.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => num.parse().ok()?,
            };
            char::from_u32(value)
        }
    }
}
