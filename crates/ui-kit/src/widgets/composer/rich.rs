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

mod html;
mod ops;
mod sync;

use html::*;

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
    ///
    /// Read from the model as it is, not from `caught_up`: a text the model lags behind has no
    /// mention node (a mention is an atomic piece, and `defers` only lags a text without one), so
    /// the model in step with the last edit has the same mentions. Rebuilding the lagging text here
    /// would replay a long word a second time per send.
    pub fn mentions(&self) -> Mentions {
        let state = self.model.get_mentions_state();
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
}

fn convert_state(state: Option<&WysiwygState>) -> ActionState {
    match state {
        Some(WysiwygState::Enabled) => ActionState::Enabled,
        Some(WysiwygState::Reversed) => ActionState::Reversed,
        Some(WysiwygState::Disabled) | None => ActionState::Disabled,
    }
}

#[cfg(test)]
mod tests;
