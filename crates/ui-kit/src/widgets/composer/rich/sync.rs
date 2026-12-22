//! Keeping the model in step with the editor text: `sync_text` replays a plain-text edit as one
//! model edit (see `LONG_WORD` for the deferred long words), `select` and `caret` map the cursor, and
//! `refresh` rebuilds the cache after each change.

use super::*;

impl RichModel {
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
    pub(super) fn defers(&self, new: &str, at: usize, part: &str) -> bool {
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
    pub(super) fn catch_up(&mut self) {
        if let Some(text) = self.lag.take() {
            let old = self.cache.text.clone();
            self.apply(&old, &text);
        }
    }

    /// The model with the text it lags behind: itself, or a copy that has caught up.
    pub(super) fn caught_up(&self) -> std::borrow::Cow<'_, ComposerModel<String>> {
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
    pub(super) fn apply(&mut self, old: &str, new: &str) {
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

    /// Rebuilds the cached rendering. Called after each change of the content.
    pub(super) fn refresh(&mut self) {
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
