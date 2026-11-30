//! Rich-text model adaptor (F66a): a pure wrapper around `wysiwyg::ComposerModel`, with no
//! screen wiring. The composer's text editor keeps a plain `String` (the "display" text); this
//! module keeps the model in step with it and gives back the display text with style ranges.
//!
//! Offsets. The model is `ComposerModel<String>`, so model offsets are UTF-8 bytes of the model
//! text. The display text is built from the model's literal HTML (see [`RichModel::display`]),
//! and it differs from the model text in these cases:
//! - list markers (`• `, `N. `, two more spaces per nesting level) exist in the display only.
//!   They map to nothing: a display offset inside a marker maps to the start of its item text,
//!   and a model offset at an item start maps to the end of the marker;
//! - paragraphs and list items are separated by `\n`. A `\n` the model also counts (between
//!   sibling blocks) maps to one model byte. A `\n` it does not count (a block after inline text)
//!   maps to nothing;
//! - a mention pill shows its text but is one model character. A display offset inside a pill
//!   maps to its start or its end, and an edit that touches a pill replaces all of it;
//! - no-break spaces are spaces: `&nbsp;` in the HTML, and a typed U+00A0, are one byte. A lone
//!   `&nbsp;` in a block is an empty block, unless the model's length says it holds a space (then
//!   the first such blocks hold the spaces, as the model cannot tell which one does).
//!
//! So offsets on text are exact, while offsets inside a marker or a pill are approximations.
//! [`RichModel::sync_text`] takes its edit on char boundaries (common prefix and suffix are whole
//! chars).
//!
//! Nothing here panics on user input: HTML is parsed with `set_content_from_html`, and the
//! model's panicking getters (`from_html`, `clear`, the markdown getters) are not used.

use std::ops::Range;

use wysiwyg::{ActionState as WysiwygState, ComposerAction, ComposerModel, LinkAction, Location};

/// Error for content that the model refuses (invalid HTML).
#[derive(Debug, thiserror::Error)]
pub enum RichError {
    #[error("invalid HTML for the composer model: {0}")]
    Html(String),
}

/// State of one action in the toolbar, as the UI sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionState {
    /// The action can be applied.
    Enabled,
    /// The selection is already inside this format (toggle it off).
    Reversed,
    /// The action cannot be applied here (empty undo stack, inside a code block...).
    Disabled,
}

/// Toolbar state for every action the composer shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActionStates {
    pub bold: ActionState,
    pub italic: ActionState,
    pub strike_through: ActionState,
    pub underline: ActionState,
    pub inline_code: ActionState,
    pub quote: ActionState,
    pub code_block: ActionState,
    pub ordered_list: ActionState,
    pub unordered_list: ActionState,
    pub indent: ActionState,
    pub unindent: ActionState,
    pub link: ActionState,
    pub undo: ActionState,
    pub redo: ActionState,
}

/// Kind of a styled range of the display text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StyleKind {
    Bold,
    Italic,
    Strike,
    Underline,
    Code,
    Link,
    Quote,
    /// A `• ` or `1. ` marker that exists in the display only.
    ListMarker,
}

/// A styled range of the display text, in UTF-8 bytes (`start..end`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Style {
    pub start: usize,
    pub end: usize,
    pub kind: StyleKind,
}

/// What the link button does at the selection (Element's link action).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkState {
    /// A new link around the selection, which is not empty: the dialog asks for the URL.
    Create,
    /// A new link with its text: the selection is empty, so the dialog asks for both.
    CreateWithText,
    /// The selection is in a link to this URL: the dialog edits it.
    Edit(String),
    /// No link here (inside a code block or a mention).
    Disabled,
}

/// Mentions in the message, as `m.mentions` needs them. Sorted, without duplicates.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Mentions {
    pub user_ids: Vec<String>,
    pub room_ids: Vec<String>,
    pub room_aliases: Vec<String>,
    pub has_at_room: bool,
}

/// The display state after [`RichModel::sync_text`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Synced {
    /// The display text. The editor text must be replaced by it: it can differ from the text
    /// that was typed (list markers, pills, no-break spaces).
    pub text: String,
    /// Style ranges of `text`.
    pub styles: Vec<Style>,
    /// Caret position in `text`, as a display offset.
    pub caret: usize,
    /// The display ranges of the mention pills, in text order (each one is one model character).
    pub pills: Vec<Range<usize>>,
}

/// A run of non-blank characters longer than this is a long word: edits inside it wait for the
/// model (see [`RichModel::sync_text`]).
const LONG_WORD: usize = 64;

/// The rich-text model the composer drives. See the module docs for the offset rules.
pub struct RichModel {
    model: ComposerModel<String>,
    /// Rendering of `model`. Rebuilt after each change of the content (see `refresh`).
    cache: Rendered,
    /// The editor text the model has not been given yet (see [`LONG_WORD`]): `None` while the
    /// model is in step with the editor. Every change of the model, and every read of its
    /// content, catches up first.
    lag: Option<String>,
}

impl Default for RichModel {
    fn default() -> Self {
        Self::new()
    }
}

impl RichModel {
    /// An empty model.
    pub fn new() -> Self {
        Self {
            model: ComposerModel::new(),
            cache: walk("", 0),
            lag: None,
        }
    }

    /// A model holding the given HTML (as produced by [`RichModel::message_html`]).
    /// Undo history starts empty.
    pub fn from_html(html: &str) -> Result<Self, RichError> {
        let mut model = Self::new();
        model
            .model
            .set_content_from_html(&html.to_string())
            .map_err(|e| RichError::Html(format!("{e:?}")))?;
        model.refresh();
        Ok(model)
    }

    /// True when the model has no text (structure alone does not count).
    pub fn is_empty(&self) -> bool {
        self.lag.is_none() && self.cache.model_len == 0
    }

    /// Applies a plain-text edit made in the editor and returns the display state.
    ///
    /// `old` must be the text the editor held after the previous call (or the text of
    /// [`RichModel::display`]), and `new` the editor text after the edit. The changed range is
    /// found by common prefix and suffix and replaced in the model in one step (one undo step).
    /// A `\n` in the inserted text starts a new paragraph or list item. A typed no-break space
    /// is stored as a space.
    ///
    /// The editor text must be replaced by [`Synced::text`], and its caret set to
    /// [`Synced::caret`]: the rebuilt display can differ from `new`.
    pub fn sync_text(&mut self, old: &str, new: &str) -> Synced {
        let new = new.replace('\u{a0}', " ");
        let (prefix, suffix) = common_affixes(old, &new);
        let new_part = &new[prefix..new.len() - suffix];
        // The model costs time in the square of the word it edits (wysiwyg re-reads the text from
        // the word's start on every grapheme of it, on every edit): a 2000-letter word took
        // minutes to type. Inside such a word of an unstyled text, the model is given the whole
        // run at once, when something needs it, instead of each key.
        if self.defers(&new, prefix, new_part) {
            let caret = prefix + new_part.len();
            self.lag = Some(new.clone());
            return Synced {
                text: new,
                styles: Vec::new(),
                caret,
                pills: Vec::new(),
            };
        }
        self.catch_up();
        self.apply(old, &new);
        let (text, styles) = self.display();
        Synced {
            text,
            styles,
            caret: self.caret(),
            pills: self.cache.pills(),
        }
    }

    /// Whether the edit of the text to `new` (`part` inserted at `at`, whatever it replaced) can
    /// wait: it is made of non-blank characters inside a run of more than [`LONG_WORD`] of them,
    /// and the text has no style and no pill, so the display is the text.
    fn defers(&self, new: &str, at: usize, part: &str) -> bool {
        if !self.cache.styles.is_empty()
            || self.cache.segs.iter().any(|seg| seg.atomic)
            || part.chars().any(char::is_whitespace)
        {
            return false;
        }
        let before = new[..at]
            .chars()
            .rev()
            .take_while(|c| !c.is_whitespace())
            .take(LONG_WORD)
            .count();
        let after = new[at + part.len()..]
            .chars()
            .take_while(|c| !c.is_whitespace())
            .take(LONG_WORD)
            .count();
        before + part.chars().count() + after > LONG_WORD
    }

    /// Gives the model the text it lags behind (see [`LONG_WORD`]), as one edit.
    fn catch_up(&mut self) {
        if let Some(text) = self.lag.take() {
            let old = self.cache.text.clone();
            self.apply(&old, &text);
        }
    }

    /// The model with the text it lags behind: itself, or a copy that has caught up.
    fn caught_up(&self) -> std::borrow::Cow<'_, ComposerModel<String>> {
        match &self.lag {
            None => std::borrow::Cow::Borrowed(&self.model),
            Some(text) => {
                let mut copy = Self {
                    model: self.model.clone(),
                    cache: walk("", 0),
                    lag: None,
                };
                copy.refresh();
                copy.apply(&self.cache.text, text);
                std::borrow::Cow::Owned(copy.model)
            }
        }
    }

    /// Replaces the model's text `old` (what its cache shows) by `new`, as one edit.
    fn apply(&mut self, old: &str, new: &str) {
        let (prefix, suffix) = common_affixes(old, new);
        let old_end = old.len() - suffix;
        let new_part = &new[prefix..new.len() - suffix];
        if prefix != old_end || !new_part.is_empty() {
            let (start, end) = self.cache.to_model_range(prefix, old_end);
            // wysiwyg inserts at the selection (its newline path ignores the range), so the
            // range is selected first.
            self.model
                .select(Location::from(start), Location::from(end));
            self.model.replace_text(new_part.to_string());
            self.refresh();
        }
    }

    /// Selects a display range (the cursor is at `end`).
    pub fn select(&mut self, start: usize, end: usize) {
        self.catch_up();
        let (a, b) = self.cache.to_model_range(start.min(end), start.max(end));
        self.model.select(Location::from(a), Location::from(b));
    }

    pub fn bold(&mut self) {
        self.catch_up();
        self.model.bold();
        self.refresh();
    }

    pub fn italic(&mut self) {
        self.catch_up();
        self.model.italic();
        self.refresh();
    }

    pub fn strike_through(&mut self) {
        self.catch_up();
        self.model.strike_through();
        self.refresh();
    }

    pub fn underline(&mut self) {
        self.catch_up();
        self.model.underline();
        self.refresh();
    }

    pub fn inline_code(&mut self) {
        self.catch_up();
        self.model.inline_code();
        self.refresh();
    }

    pub fn quote(&mut self) {
        self.catch_up();
        self.model.quote();
        self.refresh();
    }

    pub fn code_block(&mut self) {
        self.catch_up();
        self.model.code_block();
        self.refresh();
    }

    pub fn ordered_list(&mut self) {
        self.catch_up();
        self.model.ordered_list();
        self.refresh();
    }

    pub fn unordered_list(&mut self) {
        self.catch_up();
        self.model.unordered_list();
        self.refresh();
    }

    pub fn indent(&mut self) {
        self.catch_up();
        self.model.indent();
        self.refresh();
    }

    pub fn unindent(&mut self) {
        self.catch_up();
        self.model.unindent();
        self.refresh();
    }

    /// Links the selection to `url` (a scheme is added when missing).
    pub fn set_link(&mut self, url: &str) {
        self.catch_up();
        self.model.set_link(url.to_string(), Vec::new());
        self.refresh();
    }

    /// Links the selection to `url`, replacing the selection by `text` first (the link dialog
    /// with no selection).
    pub fn set_link_with_text(&mut self, url: &str, text: &str) {
        self.catch_up();
        self.model
            .set_link_with_text(url.to_string(), text.to_string(), Vec::new());
        self.refresh();
    }

    /// What the link button does at the selection.
    pub fn link_state(&self) -> LinkState {
        // The toolbar greys the link button where links cannot be made: the dialog does not open.
        if self.action_states().link == ActionState::Disabled {
            return LinkState::Disabled;
        }
        match self.model.get_link_action() {
            LinkAction::CreateWithText => LinkState::CreateWithText,
            LinkAction::Create => LinkState::Create,
            LinkAction::Edit(url) => LinkState::Edit(url),
            LinkAction::Disabled => LinkState::Disabled,
        }
    }

    /// Replaces the display text `start..end` by a mention pill: a link to `url` showing `label`,
    /// as one model edit. Returns `false`, and changes no text, when the model refuses it (inside
    /// a link or a code block, or an invalid matrix URI).
    pub fn insert_mention(&mut self, start: usize, end: usize, url: &str, label: &str) -> bool {
        self.catch_up();
        let before = self.cache.text.clone();
        self.select(start, end);
        self.model
            .insert_mention(url.to_string(), label.to_string(), Vec::new());
        self.refresh();
        self.cache.text != before
    }

    /// The display ranges of the mention pills, in text order.
    pub fn pills(&self) -> Vec<Range<usize>> {
        self.cache.pills()
    }

    pub fn remove_links(&mut self) {
        self.catch_up();
        self.model.remove_links();
        self.refresh();
    }

    pub fn undo(&mut self) {
        self.catch_up();
        self.model.undo();
        self.refresh();
    }

    pub fn redo(&mut self) {
        self.catch_up();
        self.model.redo();
        self.refresh();
    }

    /// The state of every toolbar action at the current selection.
    pub fn action_states(&self) -> ActionStates {
        let states = self.model.action_states();
        let get = |action: ComposerAction| convert_state(states.get(&action));
        ActionStates {
            bold: get(ComposerAction::Bold),
            italic: get(ComposerAction::Italic),
            strike_through: get(ComposerAction::StrikeThrough),
            underline: get(ComposerAction::Underline),
            inline_code: get(ComposerAction::InlineCode),
            quote: get(ComposerAction::Quote),
            code_block: get(ComposerAction::CodeBlock),
            ordered_list: get(ComposerAction::OrderedList),
            unordered_list: get(ComposerAction::UnorderedList),
            indent: get(ComposerAction::Indent),
            unindent: get(ComposerAction::Unindent),
            link: get(ComposerAction::Link),
            undo: get(ComposerAction::Undo),
            redo: get(ComposerAction::Redo),
        }
    }

    /// The display text and its style ranges (byte ranges in that text).
    pub fn display(&self) -> (String, Vec<Style>) {
        (self.cache.text.clone(), self.cache.styles.clone())
    }

    /// Display offset (UTF-8 bytes of [`RichModel::display`]) to model offset.
    pub fn to_model_offset(&self, display: usize) -> usize {
        self.cache.to_model(display)
    }

    /// Model offset to display offset. Inverse of [`RichModel::to_model_offset`] on text.
    #[allow(clippy::wrong_self_convention)] // the name is the one the composer uses
    pub fn from_model_offset(&self, model: usize) -> usize {
        self.cache.display_of(model)
    }

    /// The message body as HTML, or `None` when the model is empty.
    pub fn message_html(&self) -> Option<String> {
        if self.is_empty() {
            None
        } else {
            Some(self.caught_up().get_content_as_message_html())
        }
    }

    /// The plain text of the model (no markers, one `\n` per block boundary).
    pub fn plain_text(&self) -> String {
        // A text that lags has no style and no pill, so its display is its plain text: no model
        // is run for it, as this is asked on every key.
        if let Some(text) = &self.lag {
            return text.clone();
        }
        self.model.get_content_as_plain_text()
    }

    /// Mentions in the content, for `m.mentions`.
    pub fn mentions(&self) -> Mentions {
        let state = self.caught_up().get_mentions_state();
        let sorted = |set: std::collections::HashSet<String>| {
            let mut v: Vec<String> = set.into_iter().collect();
            v.sort();
            v
        };
        Mentions {
            user_ids: sorted(state.user_ids),
            room_ids: sorted(state.room_ids),
            room_aliases: sorted(state.room_aliases),
            has_at_room: state.has_at_room_mention,
        }
    }

    /// Rebuilds the cached rendering. Called after each change of the content.
    fn refresh(&mut self) {
        let html = self.model.get_content_as_html();
        let mut rendered = walk(&html, 0);
        // A lone `&nbsp;` is an empty block or a space. The model's own length says how many of
        // them are spaces.
        let total = self.model.get_current_state().dom.text_len();
        if total > rendered.model_len {
            let spaces = (total - rendered.model_len).min(rendered.placeholders);
            rendered = walk(&html, spaces);
        }
        self.cache = rendered;
    }

    /// Display offset of the cursor (the end of the model selection).
    pub fn caret(&self) -> usize {
        let (_, end) = self.model.get_selection();
        self.cache.display_of(usize::from(end))
    }
}

fn convert_state(state: Option<&WysiwygState>) -> ActionState {
    match state {
        Some(WysiwygState::Enabled) => ActionState::Enabled,
        Some(WysiwygState::Reversed) => ActionState::Reversed,
        Some(WysiwygState::Disabled) | None => ActionState::Disabled,
    }
}

/// Byte lengths of the common prefix and of the common suffix of `old` and `new`. Both are
/// made of whole chars, and the suffix never overlaps the prefix.
fn common_affixes(old: &str, new: &str) -> (usize, usize) {
    let mut prefix = 0;
    for (a, b) in old.chars().zip(new.chars()) {
        if a != b {
            break;
        }
        prefix += a.len_utf8();
    }
    let max_suffix = old.len().min(new.len()) - prefix;
    let mut suffix = 0;
    for (a, b) in old.chars().rev().zip(new.chars().rev()) {
        if a != b || suffix + a.len_utf8() > max_suffix {
            break;
        }
        suffix += a.len_utf8();
    }
    (prefix, suffix)
}

/// One piece of the display text and the model range it stands for.
/// Text pieces have equal lengths on both sides; marker and virtual pieces have an empty model
/// range. An atomic piece (a mention pill) is one model character whatever its display length.
#[derive(Debug, Clone, Copy)]
struct Seg {
    d0: usize,
    d1: usize,
    m0: usize,
    m1: usize,
    atomic: bool,
}

struct Rendered {
    text: String,
    styles: Vec<Style>,
    segs: Vec<Seg>,
    model_len: usize,
    /// Lone non-breaking spaces (`&nbsp;` alone in a block) seen by the walk.
    placeholders: usize,
}

impl Rendered {
    fn to_model(&self, display: usize) -> usize {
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
    fn to_model_range(&self, start: usize, end: usize) -> (usize, usize) {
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
    fn pills(&self) -> Vec<Range<usize>> {
        self.segs
            .iter()
            .filter(|s| s.atomic && s.d1 > s.d0)
            .map(|s| s.d0..s.d1)
            .collect()
    }

    fn display_of(&self, model: usize) -> usize {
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
enum ListKind {
    Bullet,
    Numbered,
}

/// Per-block state: what the block already holds, to place separators.
#[derive(Default)]
struct Block {
    seen_block: bool,
    seen_inline: bool,
    list: Option<ListKind>,
    counter: u32,
}

/// An open element of the HTML: its style (if any) and where its display text starts.
struct Open {
    name: String,
    style: Option<StyleKind>,
    start: usize,
    block: bool,
}

struct Walker {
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
fn walk(html: &str, spaces: usize) -> Rendered {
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
fn tag_end(html: &str, lt: usize) -> Option<usize> {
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
fn is_pill(raw: &str) -> bool {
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
fn decode(raw: &str) -> String {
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

fn entity(name: &str) -> Option<char> {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Replaces the whole display text by `new`, with the cursor at its end.
    fn edit(m: &mut RichModel, new: &str) -> Synced {
        let old = m.display().0;
        m.sync_text(&old, new)
    }

    fn html(m: &RichModel) -> String {
        m.model.get_content_as_html()
    }

    /// Runs a model action the adaptor has no method for, then rebuilds the cache.
    fn act(m: &mut RichModel, f: impl FnOnce(&mut ComposerModel<String>)) {
        f(&mut m.model);
        m.refresh();
    }

    /// Inserts a user mention pill at the cursor.
    fn user_pill(m: &mut RichModel) {
        act(m, |c| {
            c.insert_mention(
                "https://matrix.to/#/@alice:example.org".to_string(),
                "@alice".to_string(),
                Vec::new(),
            );
        });
    }

    /// Types `text` one char at a time, as the keyboard does, and returns the last display.
    fn type_each(m: &mut RichModel, text: &str) -> Synced {
        let mut shown = m.display().0;
        let mut last = None;
        for c in text.chars() {
            let mut next = shown.clone();
            next.push(c);
            last = Some(m.sync_text(&shown, &next));
            shown = next;
        }
        last.expect("some text")
    }

    #[test]
    fn long_word_typing_gives_the_same_html_as_a_paste() {
        let text = format!("hi {}", "x".repeat(300));
        let mut typed = RichModel::new();
        let synced = type_each(&mut typed, &text);
        assert_eq!(synced.text, text);
        assert_eq!(synced.caret, text.len());
        let mut pasted = RichModel::new();
        edit(&mut pasted, &text);
        assert_eq!(typed.message_html(), pasted.message_html());
        assert_eq!(typed.plain_text(), text);
        assert!(!typed.is_empty());
    }

    #[test]
    fn long_word_edits_catch_up_before_the_model_is_used() {
        let word = "y".repeat(100);
        let mut m = RichModel::new();
        type_each(&mut m, &word);
        // Backspace twice inside the long word, then bold the whole text.
        let shown = m.display().0;
        let mut cut = word.clone();
        cut.truncate(98);
        let synced = m.sync_text(&shown, &cut);
        assert_eq!((synced.text.as_str(), synced.caret), (cut.as_str(), 98));
        m.select(0, 98);
        m.bold();
        assert_eq!(html(&m), format!("<strong>{cut}</strong>"));
    }

    #[test]
    fn short_words_go_to_the_model_at_once() {
        let mut m = RichModel::new();
        type_each(&mut m, "word word word word");
        assert!(m.lag.is_none());
        assert_eq!(html(&m), "word word word word");
    }

    #[test]
    fn typing_appends_text() {
        let mut m = RichModel::new();
        edit(&mut m, "hello");
        let synced = edit(&mut m, "hello world");
        assert_eq!(m.display().0, "hello world");
        assert_eq!(synced.text, "hello world");
        assert_eq!(synced.caret, 11);
    }

    #[test]
    fn delete_in_middle() {
        let mut m = RichModel::new();
        edit(&mut m, "abcdef");
        edit(&mut m, "abef");
        assert_eq!(m.display().0, "abef");
    }

    #[test]
    fn replace_selection() {
        let mut m = RichModel::new();
        edit(&mut m, "hello world");
        edit(&mut m, "hello there");
        assert_eq!(m.display().0, "hello there");
    }

    #[test]
    fn paste_newline_makes_paragraph() {
        let mut m = RichModel::new();
        edit(&mut m, "ab");
        edit(&mut m, "ab\ncd");
        assert_eq!(m.display().0, "ab\ncd");
        assert_eq!(m.plain_text().trim_end(), "ab\ncd");
    }

    #[test]
    fn bold_selection_sets_html_strong() {
        let mut m = RichModel::new();
        edit(&mut m, "hello world");
        m.select(0, 5);
        m.bold();
        assert!(
            html(&m).contains("<strong>hello</strong> world"),
            "{}",
            html(&m)
        );
    }

    #[test]
    fn toggle_bold_twice_removes() {
        let mut m = RichModel::new();
        edit(&mut m, "hello world");
        m.select(0, 5);
        m.bold();
        m.bold();
        assert!(!html(&m).contains("<strong>"), "{}", html(&m));
        assert_eq!(m.display().0, "hello world");
    }

    #[test]
    fn reversed_state_inside_bold() {
        let mut m = RichModel::new();
        edit(&mut m, "hello world");
        m.select(0, 5);
        m.bold();
        m.select(1, 3);
        assert_eq!(m.action_states().bold, ActionState::Reversed);
    }

    #[test]
    fn list_toggle_displays_marker() {
        let mut m = RichModel::new();
        edit(&mut m, "a");
        m.unordered_list();
        assert_eq!(m.display().0, "• a");
        assert_eq!(m.plain_text().trim_end(), "a");
    }

    #[test]
    fn display_styles_cover_bold_range() {
        let mut m = RichModel::new();
        edit(&mut m, "hello world");
        m.select(0, 5);
        m.bold();
        let (text, styles) = m.display();
        assert_eq!(text, "hello world");
        assert!(styles.contains(&Style {
            start: 0,
            end: 5,
            kind: StyleKind::Bold,
        }));
    }

    #[test]
    fn multibyte_edit_keeps_char_boundaries() {
        let mut m = RichModel::new();
        edit(&mut m, "aé😀b");
        assert_eq!(m.display().0, "aé😀b");
        // Deleting the emoji (4 bytes) must not split any char.
        edit(&mut m, "aéb");
        assert_eq!(m.display().0, "aéb");
        // Offsets after "aé" (3 bytes) are the same on both sides.
        assert_eq!(m.to_model_offset(3), 3);
        assert_eq!(m.from_model_offset(3), 3);
        edit(&mut m, "aé😀b");
        assert_eq!(m.display().0, "aé😀b");
        assert_eq!(m.from_model_offset(m.to_model_offset(7)), 7);
    }

    #[test]
    fn empty_is_none_html() {
        let m = RichModel::new();
        assert!(m.is_empty());
        assert_eq!(m.message_html(), None);
        let mut m = RichModel::new();
        edit(&mut m, "x");
        assert!(!m.is_empty());
        assert!(m.message_html().is_some());
    }

    #[test]
    fn undo_restores() {
        let mut m = RichModel::new();
        edit(&mut m, "abc");
        edit(&mut m, "abcd");
        m.undo();
        assert_eq!(m.display().0, "abc");
    }

    #[test]
    fn typing_after_pill() {
        let mut m = RichModel::new();
        edit(&mut m, "hi ");
        user_pill(&mut m);
        // wysiwyg adds a space after an inserted mention.
        assert_eq!(m.display().0, "hi @alice ");
        let synced = edit(&mut m, "hi @alice x");
        assert_eq!(synced.text, "hi @alice x");
        assert_eq!(synced.caret, 11);
        assert_eq!(
            m.mentions().user_ids,
            vec!["@alice:example.org".to_string()]
        );
    }

    #[test]
    fn deleting_pill_removes_it_whole() {
        let mut m = RichModel::new();
        edit(&mut m, "hi ");
        user_pill(&mut m);
        let synced = edit(&mut m, "hi ");
        assert_eq!(synced.text, "hi ");
        assert_eq!(synced.caret, 3);
        assert!(m.mentions().user_ids.is_empty());
    }

    #[test]
    fn backspace_inside_pill_removes_whole_pill() {
        let mut m = RichModel::new();
        edit(&mut m, "hi ");
        user_pill(&mut m);
        let synced = edit(&mut m, "hi @alic");
        assert_eq!(synced.text, "hi ");
        assert!(m.mentions().user_ids.is_empty());
    }

    #[test]
    fn at_room_pill_counts_as_one_and_mentions() {
        let mut m = RichModel::new();
        edit(&mut m, "hi ");
        act(&mut m, |c| {
            c.insert_at_room_mention(Vec::new());
        });
        assert_eq!(m.display().0, "hi @room ");
        assert!(m.mentions().has_at_room);
        let synced = edit(&mut m, "hi @room x");
        assert_eq!(synced.text, "hi @room x");
        assert_eq!(synced.caret, 10);
    }

    #[test]
    fn trailing_and_double_spaces_survive() {
        for text in ["a ", "a  b", " "] {
            let mut m = RichModel::new();
            edit(&mut m, text);
            assert_eq!(m.display().0, text);
            assert_eq!(m.to_model_offset(text.len()), text.len());
        }
    }

    #[test]
    fn typed_nbsp_is_a_space() {
        let mut m = RichModel::new();
        let synced = edit(&mut m, "a\u{a0}b");
        assert_eq!(synced.text, "a b");
        assert_eq!(m.display().0, "a b");
    }

    #[test]
    fn quoted_gt_in_attribute_does_not_end_tag() {
        let m = RichModel::from_html(r#"<p><a href="https://example.org/?a=>b">link</a></p>"#)
            .expect("valid html");
        let (text, styles) = m.display();
        assert_eq!(text, "link");
        assert!(styles.contains(&Style {
            start: 0,
            end: 4,
            kind: StyleKind::Link,
        }));
    }

    #[test]
    fn nested_list_is_indented() {
        let m = RichModel::from_html("<ul><li>a<ul><li>b</li></ul></li></ul>").expect("valid html");
        assert_eq!(m.display().0, "• a\n  • b");
        // The item's block holds the text, so the separator before "b" is counted.
        assert_eq!(m.to_model_offset(12), 2);
        assert_eq!(m.from_model_offset(m.to_model_offset(12)), 12);
    }

    #[test]
    fn code_block_is_a_code_style() {
        let m = RichModel::from_html("<pre><code>let x;\nlet y;</code></pre>").expect("valid html");
        let (text, styles) = m.display();
        assert_eq!(text, "let x;\nlet y;");
        assert!(styles.contains(&Style {
            start: 0,
            end: 13,
            kind: StyleKind::Code,
        }));
    }

    #[test]
    fn blockquote_is_a_quote_style() {
        let mut m = RichModel::new();
        edit(&mut m, "quoted");
        m.quote();
        let (text, styles) = m.display();
        assert_eq!(text, "quoted");
        assert!(styles.contains(&Style {
            start: 0,
            end: 6,
            kind: StyleKind::Quote,
        }));
    }

    #[test]
    fn entities_are_decoded() {
        let m = RichModel::from_html("<p>a &amp; b &lt;c&gt; &quot;q&quot; &#65;&#x42;</p>")
            .expect("valid html");
        assert_eq!(m.display().0, "a & b <c> \"q\" AB");
        assert_eq!(decode("&#65;&#x42;&bogus; &amp"), "AB&bogus; &amp");
        assert_eq!(decode("&nbsp;x\u{a0}"), " x ");
    }

    #[test]
    fn caret_after_enter_in_list_is_on_new_item() {
        let mut m = RichModel::new();
        edit(&mut m, "a");
        m.unordered_list();
        act(&mut m, |c| {
            c.enter();
        });
        assert_eq!(m.display().0, "• a\n• ");
        assert_eq!(m.caret(), 10);
    }

    #[test]
    fn invalid_html_is_an_error() {
        assert!(matches!(
            RichModel::from_html("a</span>"),
            Err(RichError::Html(_))
        ));
    }

    #[test]
    fn message_html_round_trips() {
        let mut m = RichModel::new();
        edit(&mut m, "hello world");
        m.select(0, 5);
        m.bold();
        let message = m.message_html().expect("non-empty");
        let back = RichModel::from_html(&message).expect("valid html");
        assert_eq!(back.display(), m.display());
    }

    /// A model with `text` selected in full, after `format` was applied to it.
    fn formatted(text: &str, format: impl FnOnce(&mut RichModel)) -> RichModel {
        let mut m = RichModel::new();
        edit(&mut m, text);
        m.select(0, text.len());
        format(&mut m);
        m
    }

    #[test]
    fn bulleted_list_html_and_plain() {
        let m = formatted("one", RichModel::unordered_list);
        assert_eq!(m.message_html().as_deref(), Some("<ul><li>one</li></ul>"));
        assert_eq!(m.plain_text().trim_end(), "one");
        assert_eq!(m.display().0, "• one");
    }

    #[test]
    fn numbered_list_html_and_plain() {
        let m = formatted("one", RichModel::ordered_list);
        assert_eq!(m.message_html().as_deref(), Some("<ol><li>one</li></ol>"));
        assert_eq!(m.plain_text().trim_end(), "one");
        assert_eq!(m.display().0, "1. one");
    }

    #[test]
    fn inline_code_html_and_plain() {
        let m = formatted("x", RichModel::inline_code);
        assert_eq!(m.message_html().as_deref(), Some("<code>x</code>"));
        assert_eq!(m.plain_text().trim_end(), "x");
    }

    #[test]
    fn code_block_html_and_plain() {
        let m = formatted("x", RichModel::code_block);
        assert_eq!(
            m.message_html().as_deref(),
            Some("<pre><code>x</code></pre>")
        );
        assert_eq!(m.plain_text().trim_end(), "x");
    }

    #[test]
    fn quote_html_and_plain() {
        let m = formatted("x", RichModel::quote);
        assert_eq!(
            m.message_html().as_deref(),
            Some("<blockquote>x</blockquote>")
        );
        assert_eq!(m.plain_text().trim_end(), "x");
    }

    #[test]
    fn link_with_text_html_and_plain() {
        let mut m = RichModel::new();
        edit(&mut m, "see ");
        m.select(4, 4);
        m.set_link_with_text("https://example.org", "docs");
        assert_eq!(
            m.message_html().as_deref(),
            Some("see <a href=\"https://example.org\">docs</a>")
        );
        assert_eq!(m.plain_text().trim_end(), "see docs");
    }

    #[test]
    fn link_state_offers_text_only_without_a_selection() {
        let mut m = RichModel::new();
        edit(&mut m, "see docs");
        m.select(4, 4);
        assert_eq!(m.link_state(), LinkState::CreateWithText);
        m.select(4, 8);
        assert_eq!(m.link_state(), LinkState::Create);
        m.set_link("https://example.org");
        m.select(5, 6);
        assert_eq!(
            m.link_state(),
            LinkState::Edit("https://example.org".to_owned())
        );
    }

    #[test]
    fn mention_pill_html_plain_and_range() {
        let mut m = RichModel::new();
        edit(&mut m, "hi @al");
        assert!(m.insert_mention(3, 6, "https://matrix.to/#/@alice:example.org", "@alice"));
        let message = m.message_html().expect("not empty");
        // The space after a pill is a no-break space in the message HTML (as Element's serializer
        // writes it).
        assert_eq!(
            message,
            "hi <a href=\"https://matrix.to/#/@alice:example.org\">@alice</a>\u{a0}"
        );
        assert_eq!(m.plain_text().trim_end(), "hi @alice");
        assert_eq!(m.pills(), vec![3..9]);
        assert_eq!(
            m.mentions().user_ids,
            vec!["@alice:example.org".to_string()]
        );
    }

    #[test]
    fn mention_refused_inside_a_code_block_changes_nothing() {
        let mut m = formatted("@al", RichModel::code_block);
        assert!(!m.insert_mention(0, 3, "https://matrix.to/#/@alice:example.org", "@alice"));
        assert_eq!(m.display().0, "@al");
        assert!(m.pills().is_empty());
    }
}
