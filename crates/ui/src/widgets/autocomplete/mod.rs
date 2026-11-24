//! Autocomplete popup (W5 5.8): the list of completions offered while the user types a `@` user,
//! a `#` room, a `:` emoji or a `/` command. [`trigger::detect`] finds the completion under the
//! caret, [`State`] keeps the choices and the keyboard choice, and [`view`] draws the list.
//!
//! The app drives it. After each change of the composer (text or caret) it calls
//! [`State::on_text`] with the text and the caret, then reads [`State::take_outbox`]:
//! - [`Out::Query`] asks for the completions of a user, room or command query. The app answers
//!   with [`State::set_suggestions`] (an answer for another query is ignored). Emoji are answered
//!   by the built-in [`provider::emoji`] at once and never asked for.
//! - [`Out::Accepted`] is a choice: the app applies it to the composer with [`apply`].
//!
//! The app passes [`State::routing`] to `composer::State::set_autocomplete` after each change. The
//! composer then sends the keys here as [`Message::Key`] (the app drains them with
//! `composer::State::take_autocomplete_keys` and gives them to [`State::update`]): Escape while the
//! popup is open, and with rows also Up, Down, Shift+Tab, Tab and Enter, which choose, accept or
//! dismiss instead of moving the caret or sending. Without rows, Enter still sends.
//!
//! Escape closes the popup until the trigger changes: typing more in the same token (the same
//! start and kind) keeps it closed. A choice made by a click is [`Message::Pick`]. The answers of
//! users and rooms are cut to [`MAX_ROWS`] rows. A `:` query takes at most [`MAX_ROWS`] standard
//! emoji, then at most [`MAX_CUSTOM_ROWS`] custom ones, and a bare `:` takes none. A command answer
//! keeps every row: the popup
//! shows [`MAX_ROWS`] of them at a time, and the other rows are reached by Up and Down (the window
//! follows the chosen row) or by the mouse wheel ([`Message::ScrollBy`] and
//! [`Message::ScrollPixels`]), which moves the window and keeps the chosen row in it.
//!
//! Accessibility (5.13): the popup has no screen-reader announcement and no focus of its own yet,
//! so it is only reachable from the composer's keys and mouse.

pub mod trigger;
mod view;

use std::ops::Range;

use lattice_core::api::MxcUri;
use lattice_core::api::timeline::Emoticon;

use crate::widgets::composer;
use crate::widgets::emoji_picker::data::search;

pub use trigger::{Kind, Trigger, detect};
pub use view::view;

/// The most rows the popup shows at a time, and the most a user, room or emoji answer keeps.
pub const MAX_ROWS: usize = 8;

/// The most custom emoji (of the image packs) the `:` suggestions add after the standard ones.
pub const MAX_CUSTOM_ROWS: usize = 10;

/// The height of a row in px, nominal: a pixel wheel delta moves the window by one row per
/// `ROW_HEIGHT` px.
pub const ROW_HEIGHT: f32 = 48.0;

/// What the row shows before its label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Leading {
    /// Nothing (commands).
    None,
    /// An emoji, drawn as text.
    Glyph(String),
    /// The avatar of a user or a room, from its id, name and picture (`None` when unset).
    Avatar {
        id: String,
        name: Option<String>,
        mxc: Option<MxcUri>,
    },
}

/// One completion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// The text that replaces the trigger: the display name of a user (`Alice`), a room ID
    /// (`!general:example.org`), an emoji glyph, `/shrug`.
    pub text: String,
    /// The main line of the row.
    pub label: String,
    /// The second line of the row (the id, the shortcode, the description). Empty for none.
    pub detail: String,
    /// What the row shows before its label.
    pub leading: Leading,
    /// The user ID behind a user row, so that the app can link the inserted text to the user.
    pub mention: Option<String>,
    /// The custom emoji behind a custom emoji row, so that the app can record it as used.
    pub emoticon: Option<Emoticon>,
}

impl Item {
    /// An item with no detail and no leading element.
    pub fn new(text: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            label: label.into(),
            detail: String::new(),
            leading: Leading::None,
            mention: None,
            emoticon: None,
        }
    }

    /// The same item, the custom emoji `emoticon`.
    pub fn with_emoticon(mut self, emoticon: Emoticon) -> Self {
        self.emoticon = Some(emoticon);
        self
    }

    /// The same item with `detail` as its second line.
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }

    /// The same item with `leading` before its label.
    pub fn with_leading(mut self, leading: Leading) -> Self {
        self.leading = leading;
        self
    }

    /// The same item, a mention of the user `id`.
    pub fn with_mention(mut self, id: impl Into<String>) -> Self {
        self.mention = Some(id.into());
        self
    }
}

/// The answer to an [`Out::Query`]: the completions of `query` for `kind`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestions {
    pub kind: Kind,
    pub query: String,
    pub items: Vec<Item>,
}

/// The built-in provider of emoji. It needs no answer from the app.
pub mod provider {
    use lattice_core::api::timeline::Emoticon;

    use super::{Item, Leading, MAX_CUSTOM_ROWS, MAX_ROWS, search};

    /// The emoji matching `query` (a shortcode, possibly partial), best matches first, at most
    /// [`MAX_ROWS`]. Each row inserts the glyph and shows the shortcode.
    pub fn emoji(query: &str) -> Vec<Item> {
        search(query)
            .into_iter()
            .take(MAX_ROWS)
            .map(|emoji| {
                Item::new(emoji.glyph.as_str(), emoji.label.as_str())
                    .with_detail(format!(":{}:", emoji.shortcode))
                    .with_leading(Leading::Glyph(emoji.glyph.clone()))
            })
            .collect()
    }

    /// The custom emoji of `emoticons` whose shortcode contains `query`, ignoring case, in the
    /// order given, at most [`MAX_CUSTOM_ROWS`]. Each row inserts `:shortcode:` and keeps its
    /// emoticon, so that the app can record it.
    pub fn custom(emoticons: &[Emoticon], query: &str) -> Vec<Item> {
        // A bare `:` offers no custom row, as the standard provider offers no emoji for it.
        if query.is_empty() {
            return Vec::new();
        }
        let needle = query.to_lowercase();
        emoticons
            .iter()
            .filter(|emoticon| emoticon.shortcode.to_lowercase().contains(&needle))
            .take(MAX_CUSTOM_ROWS)
            .map(|emoticon| {
                Item::new(
                    format!(":{}:", emoticon.shortcode),
                    emoticon.shortcode.as_str(),
                )
                .with_emoticon(emoticon.clone())
            })
            .collect()
    }
}

/// A key of the popup, sent by the composer while it is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// The row above (wraps to the last).
    Up,
    /// The row below (wraps to the first).
    Down,
    /// Accept the chosen row (Tab or Enter).
    Accept,
    /// Close the popup (Escape).
    Dismiss,
}

/// Input to [`State::update`].
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    /// A key of the composer (see [`Key`]).
    Key(Key),
    /// A click on row `index`: choose it and accept it.
    Pick(usize),
    /// The mouse wheel over the popup, in rows (negative: up). Moves the window; the chosen row
    /// stays in it.
    ScrollBy(isize),
    /// A pixel wheel delta over the popup, in px (negative: up). Carried over between events, one
    /// row per [`ROW_HEIGHT`] px, so that a fling moves the window by a few rows at a time.
    ScrollPixels(f32),
}

/// What the app must act on. Read with [`State::take_outbox`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Out {
    /// The completions of `query` are wanted for `kind`: answer with [`State::set_suggestions`].
    Query { kind: Kind, query: String },
    /// The user chose `item` for `trigger`: apply it with [`apply`].
    /// (Boxed: an [`Item`] with its emoticon is large next to the other variant.)
    Accepted { trigger: Trigger, item: Box<Item> },
}

/// Which keys the composer sends to the popup. See [`State::routing`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Routing {
    /// The popup is closed: every key keeps its composer meaning.
    #[default]
    Closed,
    /// The popup is open without rows: only Escape goes to it, so Enter still sends.
    EscapeOnly,
    /// The popup is open with rows: Up, Down, Tab, Shift+Tab, Enter and Escape go to it.
    Navigation,
}

impl Routing {
    /// Whether the popup takes `key` under this routing.
    pub fn takes(self, key: Key) -> bool {
        match self {
            Routing::Closed => false,
            Routing::EscapeOnly => key == Key::Dismiss,
            Routing::Navigation => true,
        }
    }
}

/// The popup: the trigger under the caret, its rows, the chosen row and the outbox.
#[derive(Debug, Default)]
pub struct State {
    trigger: Option<Trigger>,
    items: Vec<Item>,
    /// Whether the rows of the trigger are known: emoji at once, the others after
    /// [`State::set_suggestions`]. Until then, the popup shows no rows.
    answered: bool,
    selected: usize,
    /// The index of the first row shown: the window of [`MAX_ROWS`] rows.
    first: usize,
    /// The start and the kind of the trigger Escape closed. The popup stays closed while the
    /// trigger has the same start and kind.
    dismissed: Option<(usize, Kind)>,
    /// The pixel wheel delta not yet turned into rows (see [`Message::ScrollPixels`]).
    wheel_px: f32,
    /// Set when the `:` emoji suggestions are off (see [`State::set_emoji_suggestions`]): a `:`
    /// trigger then opens no popup. `false` by default, so suggestions are on until the prefs
    /// turn them off.
    emoji_off: bool,
    /// The custom emoji the `:` suggestions offer after the standard ones (see
    /// [`State::set_custom_emoji`]).
    custom: Vec<Emoticon>,
    outbox: Vec<Out>,
}

impl State {
    /// Turns the `:` emoji suggestions on or off. Off, a `:` trigger opens no popup, and an open
    /// emoji popup closes; `@`, `#` and `/` are unaffected.
    pub fn set_emoji_suggestions(&mut self, on: bool) {
        self.emoji_off = !on;
        if self.emoji_off && self.trigger.as_ref().is_some_and(|t| t.kind == Kind::Emoji) {
            self.close();
        }
    }

    /// The trigger under the caret, when the popup is shown.
    pub fn trigger(&self) -> Option<&Trigger> {
        self.trigger.as_ref()
    }

    /// The rows, best first.
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// The index of the chosen row.
    pub fn selected(&self) -> usize {
        self.selected
    }

    /// The indexes of the rows the popup shows: at most [`MAX_ROWS`], from the first one in view.
    pub fn visible(&self) -> Range<usize> {
        let end = (self.first + MAX_ROWS).min(self.items.len());
        self.first.min(end)..end
    }

    /// Whether the popup is shown, rows or not (an empty answer shows "no results").
    pub fn is_open(&self) -> bool {
        self.trigger.is_some()
    }

    /// Whether the composer must send its navigation keys here: the popup is open with rows.
    /// Without rows (none yet, or none found) the keys keep their composer meaning, so Enter
    /// still sends.
    pub fn wants_keys(&self) -> bool {
        self.trigger.is_some() && !self.items.is_empty()
    }

    /// The keys the composer must send here (see [`Routing`]).
    pub fn routing(&self) -> Routing {
        if self.wants_keys() {
            Routing::Navigation
        } else if self.is_open() {
            Routing::EscapeOnly
        } else {
            Routing::Closed
        }
    }

    /// Reads the composer after a change: `text` with the caret at byte `caret`. Finds the
    /// trigger, asks for its rows when they are not known, and closes the popup when there is
    /// none. The same trigger with the same query keeps its rows.
    pub fn on_text(&mut self, text: &str, caret: usize) {
        let detected = detect(text, caret).filter(|t| !(self.emoji_off && t.kind == Kind::Emoji));
        let key = detected
            .as_ref()
            .map(|trigger| (trigger.range.start, trigger.kind));
        self.dismissed = self.dismissed.filter(|closed| Some(*closed) == key);
        let next = match detected {
            Some(trigger) if self.dismissed.is_none() => Some(trigger),
            _ => None,
        };
        if self.trigger == next {
            return;
        }
        let same_query = match (&self.trigger, &next) {
            (Some(old), Some(new)) => old.kind == new.kind && old.query == new.query,
            _ => false,
        };
        if same_query {
            self.trigger = next;
            return;
        }

        self.close();
        match next {
            None => {}
            Some(trigger) if trigger.kind == Kind::Emoji => {
                self.items = self.emoji_items(&trigger.query);
                self.answered = true;
                self.trigger = Some(trigger);
            }
            Some(trigger) => {
                self.outbox.push(Out::Query {
                    kind: trigger.kind,
                    query: trigger.query.clone(),
                });
                self.trigger = Some(trigger);
            }
        }
    }

    /// Gives the custom emoji of the room's image packs. The `:` suggestions offer the ones whose
    /// shortcode matches, after the standard emoji. An open `:` popup is refreshed at once.
    pub fn set_custom_emoji(&mut self, emoticons: Vec<Emoticon>) {
        self.custom = emoticons;
        if let Some(trigger) = &self.trigger
            && trigger.kind == Kind::Emoji
        {
            self.items = self.emoji_items(&trigger.query);
            // The chosen row and the window stay where they are when the rows still reach them.
            self.selected = self.selected.min(self.items.len().saturating_sub(1));
            self.first = self.first.min(self.items.len().saturating_sub(MAX_ROWS));
            self.follow_selection();
        }
    }

    /// The rows of a `:` trigger for `query`: the standard emoji, then the custom ones.
    fn emoji_items(&self, query: &str) -> Vec<Item> {
        let mut items = provider::emoji(query);
        items.extend(provider::custom(&self.custom, query));
        items
    }

    /// The answer to an [`Out::Query`]. Kept only when it is for the trigger's current kind and
    /// query: an answer that arrives after the text moved on is ignored. A command answer keeps
    /// every row, the popup shows them a window at a time; the other answers are cut to
    /// [`MAX_ROWS`].
    pub fn set_suggestions(&mut self, suggestions: Suggestions) {
        let current = match &self.trigger {
            Some(trigger) => trigger,
            None => return,
        };
        if current.kind != suggestions.kind || current.query != suggestions.query {
            return;
        }
        let mut items = suggestions.items;
        if suggestions.kind != Kind::Command {
            items.truncate(MAX_ROWS);
        }
        self.items = items;
        self.answered = true;
        self.selected = 0;
        self.first = 0;
    }

    /// Closes the popup. It stays closed until the trigger changes (the text moves on to another
    /// token or the caret leaves it).
    pub fn dismiss(&mut self) {
        if let Some(trigger) = &self.trigger {
            self.dismissed = Some((trigger.range.start, trigger.kind));
        }
        self.close();
    }

    /// Applies a message. Keys other than Escape, and picks, only act while [`State::wants_keys`].
    pub fn update(&mut self, message: Message) {
        match message {
            Message::Key(Key::Dismiss) => self.dismiss(),
            Message::Key(Key::Up) if self.wants_keys() => {
                let len = self.items.len();
                self.selected = (self.selected + len - 1) % len;
                self.follow_selection();
            }
            Message::Key(Key::Down) if self.wants_keys() => {
                self.selected = (self.selected + 1) % self.items.len();
                self.follow_selection();
            }
            Message::Key(Key::Accept) if self.wants_keys() => self.accept(),
            Message::Pick(index) if self.wants_keys() && index < self.items.len() => {
                self.selected = index;
                self.accept();
            }
            Message::ScrollBy(rows) if self.wants_keys() => self.scroll_window(rows),
            Message::ScrollPixels(px) if self.wants_keys() && px.is_finite() => {
                self.wheel_px += px;
                let rows = (self.wheel_px / ROW_HEIGHT).trunc();
                self.wheel_px -= rows * ROW_HEIGHT;
                self.scroll_window(rows as isize);
            }
            _ => {}
        }
    }

    /// Moves the window so that the chosen row is in it.
    fn follow_selection(&mut self) {
        if self.selected < self.first {
            self.first = self.selected;
        } else if self.selected >= self.first + MAX_ROWS {
            self.first = self.selected + 1 - MAX_ROWS;
        }
    }

    /// Moves the window by `rows` (negative: up), never past the last row. The chosen row is
    /// moved into the window when the window leaves it, so Enter and Tab never take a row the
    /// popup does not draw.
    fn scroll_window(&mut self, rows: isize) {
        let last_first = self.items.len().saturating_sub(MAX_ROWS);
        self.first = self.first.saturating_add_signed(rows).min(last_first);
        let shown = self.visible();
        if !shown.is_empty() {
            self.selected = self.selected.clamp(shown.start, shown.end - 1);
        }
    }

    /// The events since the last call, oldest first.
    pub fn take_outbox(&mut self) -> Vec<Out> {
        std::mem::take(&mut self.outbox)
    }

    /// Sends the chosen row as [`Out::Accepted`] and closes the popup.
    fn accept(&mut self) {
        let Some(item) = self.items.get(self.selected).cloned() else {
            return;
        };
        let Some(trigger) = self.trigger.take() else {
            return;
        };
        self.close();
        self.outbox.push(Out::Accepted {
            trigger,
            item: Box::new(item),
        });
    }

    /// Forgets the rows and the choice, and leaves the trigger as it is.
    fn close(&mut self) {
        self.items.clear();
        self.answered = false;
        self.selected = 0;
        self.first = 0;
        self.wheel_px = 0.0;
        self.trigger = None;
    }
}

/// Replaces the trigger's text in the composer with `item`, then a space, so that the caret ends
/// after it. Same as [`apply_with`] without the trailing colon.
pub fn apply(composer: &mut composer::State, trigger: &Trigger, item: &Item) -> bool {
    apply_with(composer, trigger, item, false)
}

/// Like [`apply`]. With `insert_trailing_colon`, a user mention that starts the message (only
/// whitespace before its trigger) is followed by `: ` instead of a space, as element-web does.
/// Returns `false` (and changes nothing) when the text of the trigger is no longer at its range
/// (a stale choice), or when the composer refuses the change (it is disabled).
pub fn apply_with(
    composer: &mut composer::State,
    trigger: &Trigger,
    item: &Item,
    insert_trailing_colon: bool,
) -> bool {
    let text = composer.text();
    if text.get(trigger.range.clone()) != Some(trigger.text.as_str()) {
        return false;
    }
    let starts_message = text
        .get(..trigger.range.start)
        .is_some_and(|before| before.trim().is_empty());
    let separator = if insert_trailing_colon && trigger.kind == Kind::User && starts_message {
        ": "
    } else {
        " "
    };
    composer.replace_range(trigger.range.clone(), &format!("{}{separator}", item.text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::composer::{Decoration, Severity, Stroke};
    use iced::widget::text_editor::{Action, Motion};
    use lattice_core::api::MxcUri;

    fn users(names: &[&str]) -> Vec<Item> {
        names
            .iter()
            .map(|name| Item::new(format!("@{name}:example.org"), *name))
            .collect()
    }

    fn query(kind: Kind, query: &str) -> Suggestions {
        Suggestions {
            kind,
            query: query.to_owned(),
            items: Vec::new(),
        }
    }

    /// The composer-side text after a `on_text` at its end.
    fn type_at_end(state: &mut State, text: &str) {
        state.on_text(text, text.len());
    }

    #[test]
    fn a_user_trigger_asks_for_its_query_and_shows_no_rows_yet() {
        let mut state = State::default();
        type_at_end(&mut state, "hi @al");
        assert!(state.is_open());
        assert!(!state.wants_keys());
        assert_eq!(
            state.take_outbox(),
            vec![Out::Query {
                kind: Kind::User,
                query: "al".to_owned()
            }]
        );
    }

    #[test]
    fn an_answer_for_the_current_query_shows_rows() {
        let mut state = State::default();
        type_at_end(&mut state, "@al");
        let _ = state.take_outbox();
        state.set_suggestions(Suggestions {
            items: users(&["alice", "alfred"]),
            ..query(Kind::User, "al")
        });
        assert!(state.wants_keys());
        assert_eq!(state.items().len(), 2);
        assert_eq!(state.selected(), 0);
    }

    #[test]
    fn an_answer_for_an_older_query_is_ignored() {
        let mut state = State::default();
        type_at_end(&mut state, "@a");
        type_at_end(&mut state, "@al");
        let _ = state.take_outbox();
        state.set_suggestions(Suggestions {
            items: users(&["alice", "albert", "anna"]),
            ..query(Kind::User, "a")
        });
        assert!(state.items().is_empty());
        assert!(!state.wants_keys());
    }

    #[test]
    fn an_answer_for_another_kind_is_ignored() {
        let mut state = State::default();
        type_at_end(&mut state, "@al");
        let _ = state.take_outbox();
        state.set_suggestions(Suggestions {
            items: users(&["alice"]),
            ..query(Kind::Room, "al")
        });
        assert!(state.items().is_empty());
    }

    #[test]
    fn an_answer_with_no_trigger_is_ignored() {
        let mut state = State::default();
        state.set_suggestions(Suggestions {
            items: users(&["alice"]),
            ..query(Kind::User, "")
        });
        assert!(!state.is_open());
        assert!(!state.wants_keys());
    }

    fn open_with_twelve_users() -> State {
        let mut state = State::default();
        type_at_end(&mut state, "@");
        let _ = state.take_outbox();
        let names: Vec<String> = (0..12).map(|i| format!("user{i}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        state.set_suggestions(Suggestions {
            items: users(&refs),
            ..query(Kind::User, "")
        });
        state
    }

    /// A popup open on `/` with twelve commands `/cmd0` to `/cmd11`.
    fn open_with_twelve_commands() -> State {
        let mut state = State::default();
        type_at_end(&mut state, "/");
        let _ = state.take_outbox();
        let items = (0..12)
            .map(|i| Item::new(format!("/cmd{i}"), format!("cmd{i}")))
            .collect();
        state.set_suggestions(Suggestions {
            items,
            ..query(Kind::Command, "")
        });
        state
    }

    #[test]
    fn user_answers_are_cut_to_max_rows() {
        let state = open_with_twelve_users();
        assert_eq!(state.items().len(), MAX_ROWS);
        assert_eq!(state.visible(), 0..MAX_ROWS);
    }

    #[test]
    fn every_command_row_is_kept_and_a_window_is_shown() {
        let state = open_with_twelve_commands();
        assert_eq!(state.items().len(), 12);
        assert_eq!(state.visible(), 0..MAX_ROWS);
    }

    #[test]
    fn selection_past_visible_rows_scrolls() {
        let mut state = open_with_twelve_commands();
        for _ in 0..MAX_ROWS {
            state.update(Message::Key(Key::Down));
        }
        assert_eq!(state.selected(), MAX_ROWS);
        assert_eq!(
            state.visible(),
            1..MAX_ROWS + 1,
            "the chosen row is in view"
        );
        // Up back to the first row, then once more: it wraps to the last row and the window
        // follows it to the bottom.
        for _ in 0..=MAX_ROWS {
            state.update(Message::Key(Key::Up));
        }
        assert_eq!(state.selected(), 11);
        assert_eq!(state.visible(), 12 - MAX_ROWS..12);
    }

    #[test]
    fn the_wheel_moves_the_window_and_the_choice_stays_in_it() {
        let mut state = open_with_twelve_commands();
        state.update(Message::ScrollBy(3));
        assert_eq!(state.visible(), 3..11);
        assert_eq!(
            state.selected(),
            3,
            "row 0 left the window, so the choice moved in"
        );
        state.update(Message::ScrollBy(100));
        assert_eq!(state.visible(), 4..12, "never past the last row");
        assert_eq!(state.selected(), 4);
        state.update(Message::ScrollBy(-100));
        assert_eq!(state.visible(), 0..MAX_ROWS);
        assert_eq!(state.selected(), 4, "a row still in view keeps the choice");
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn enter_after_the_wheel_takes_a_drawn_row() {
        let mut state = open_with_twelve_commands();
        state.update(Message::ScrollBy(3));
        state.update(Message::Key(Key::Accept));
        let outbox = state.take_outbox();
        assert!(
            matches!(
                outbox.as_slice(),
                [Out::Accepted { item, .. }] if item.label == "cmd3"
            ),
            "{outbox:?}"
        );
    }

    #[test]
    fn the_pixel_wheel_steps_one_row_per_row_height() {
        let mut state = open_with_twelve_commands();
        state.update(Message::ScrollPixels(ROW_HEIGHT * 0.5));
        assert_eq!(state.visible(), 0..MAX_ROWS, "half a row is kept for later");
        state.update(Message::ScrollPixels(ROW_HEIGHT * 0.5));
        assert_eq!(state.visible(), 1..MAX_ROWS + 1);
        state.update(Message::ScrollPixels(ROW_HEIGHT * 2.5));
        assert_eq!(state.visible(), 3..MAX_ROWS + 3, "a fling moves a few rows");
        state.update(Message::ScrollPixels(-ROW_HEIGHT * 10.0));
        assert_eq!(state.visible(), 0..MAX_ROWS);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn a_pixel_delta_that_is_not_finite_is_ignored() {
        let mut state = open_with_twelve_commands();
        state.update(Message::ScrollPixels(f32::NAN));
        assert_eq!(state.visible(), 0..MAX_ROWS);
    }

    #[test]
    fn an_empty_answer_is_open_without_keys() {
        let mut state = State::default();
        type_at_end(&mut state, "@zz");
        let _ = state.take_outbox();
        state.set_suggestions(query(Kind::User, "zz"));
        assert!(state.is_open());
        assert!(!state.wants_keys());
        state.update(Message::Key(Key::Accept));
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn emoji_are_answered_at_once_by_the_built_in_provider() {
        let mut state = State::default();
        type_at_end(&mut state, "ok :wa");
        assert!(state.wants_keys());
        assert!(state.take_outbox().is_empty(), "no query for emoji");
        assert!(state.items().len() <= MAX_ROWS);
        assert!(state.items().iter().any(|item| item.detail == ":wave:"));
    }

    #[test]
    fn the_emoji_provider_inserts_the_glyph() {
        let items = provider::emoji("wave");
        let first = items.first().expect("a match");
        assert_eq!(glyph_of(first), Some(first.text.as_str()));
        assert_eq!(first.detail, ":wave:");
    }

    /// The glyph of an emoji row, when it has one.
    fn glyph_of(item: &Item) -> Option<&str> {
        match &item.leading {
            Leading::Glyph(glyph) => Some(glyph.as_str()),
            _ => None,
        }
    }

    #[test]
    fn the_emoji_provider_is_capped() {
        assert!(provider::emoji("a").len() <= MAX_ROWS);
        assert!(provider::emoji("").is_empty());
    }

    fn emoticon(shortcode: &str) -> Emoticon {
        Emoticon {
            shortcode: shortcode.to_owned(),
            mxc: MxcUri::from(format!("mxc://h/{shortcode}")),
            body: None,
        }
    }

    #[test]
    fn autocomplete_offers_custom_after_standard() {
        let mut state = State::default();
        state.set_custom_emoji(vec![emoticon("waveparrot")]);
        type_at_end(&mut state, "ok :wave");
        let items = state.items();
        let custom_at = items
            .iter()
            .position(|item| item.emoticon.is_some())
            .expect("a custom row");
        assert!(custom_at > 0, "the standard emoji come first");
        assert!(
            items[..custom_at]
                .iter()
                .all(|item| item.emoticon.is_none())
        );
        assert_eq!(items[custom_at].text, ":waveparrot:");
    }

    #[test]
    fn custom_rows_are_capped_and_refresh_an_open_popup() {
        let mut state = State::default();
        type_at_end(&mut state, "ok :zorb");
        assert!(state.items().is_empty());
        let many: Vec<Emoticon> = (0..15).map(|n| emoticon(&format!("zorb{n}"))).collect();
        state.set_custom_emoji(many);
        let custom = state
            .items()
            .iter()
            .filter(|i| i.emoticon.is_some())
            .count();
        assert_eq!(custom, MAX_CUSTOM_ROWS);
    }

    #[test]
    fn a_bare_colon_offers_no_custom_row() {
        let mut state = State::default();
        state.set_custom_emoji(vec![emoticon("zorbcat")]);
        type_at_end(&mut state, "ok :");
        assert!(state.items().iter().all(|item| item.emoticon.is_none()));
    }

    #[test]
    fn refreshing_custom_rows_keeps_the_chosen_row_in_range() {
        let mut state = State::default();
        let many: Vec<Emoticon> = (0..15).map(|n| emoticon(&format!("zorb{n}"))).collect();
        state.set_custom_emoji(many);
        type_at_end(&mut state, "ok :zorb");
        for _ in 0..3 {
            state.update(Message::Key(Key::Down));
        }
        assert_eq!(state.selected(), 3);
        state.set_custom_emoji(vec![emoticon("zorb0"), emoticon("zorb1")]);
        assert_eq!(state.items().len(), 2);
        assert_eq!(state.selected(), 1, "the chosen row is the last one left");
        assert!(state.visible().contains(&state.selected()));
    }

    #[test]
    fn autocomplete_accept_custom_records_emoticon() {
        let mut state = State::default();
        state.set_custom_emoji(vec![emoticon("zorbcat")]);
        let mut composer = composer::State::new();
        composer.set_text("hi :zorb");
        let caret = composer.text().len();
        state.on_text(&composer.text(), caret);
        let index = state
            .items()
            .iter()
            .position(|item| item.emoticon.is_some())
            .expect("a custom row");
        state.update(Message::Pick(index));
        let outbox = state.take_outbox();
        let [Out::Accepted { trigger, item }] = outbox.as_slice() else {
            panic!("one acceptance expected, got {outbox:?}");
        };
        assert_eq!(item.emoticon, Some(emoticon("zorbcat")));
        assert!(apply(&mut composer, trigger, item));
        assert!(
            composer.text().starts_with("hi :zorbcat:"),
            "{}",
            composer.text()
        );
    }

    #[test]
    fn a_command_asks_for_its_query_with_an_empty_one_allowed() {
        let mut state = State::default();
        type_at_end(&mut state, "/");
        assert_eq!(
            state.take_outbox(),
            vec![Out::Query {
                kind: Kind::Command,
                query: String::new()
            }]
        );
    }

    #[test]
    fn down_and_up_wrap_around() {
        let mut state = open_with_three_users();
        state.update(Message::Key(Key::Up));
        assert_eq!(state.selected(), 2);
        state.update(Message::Key(Key::Down));
        assert_eq!(state.selected(), 0);
        state.update(Message::Key(Key::Down));
        state.update(Message::Key(Key::Down));
        assert_eq!(state.selected(), 2);
        state.update(Message::Key(Key::Down));
        assert_eq!(state.selected(), 0);
    }

    fn open_with_three_users() -> State {
        let mut state = State::default();
        type_at_end(&mut state, "@a");
        let _ = state.take_outbox();
        state.set_suggestions(Suggestions {
            items: users(&["alice", "alfred", "albert"]),
            ..query(Kind::User, "a")
        });
        state
    }

    #[test]
    fn accept_sends_the_chosen_row_and_closes() {
        let mut state = open_with_three_users();
        state.update(Message::Key(Key::Down));
        state.update(Message::Key(Key::Accept));
        assert!(!state.is_open());
        let outbox = state.take_outbox();
        let [Out::Accepted { trigger, item }] = outbox.as_slice() else {
            panic!("one acceptance expected, got {outbox:?}");
        };
        assert_eq!(trigger.range, 0..2);
        assert_eq!(item.text, "@alfred:example.org");
    }

    #[test]
    fn a_pick_chooses_that_row() {
        let mut state = open_with_three_users();
        state.update(Message::Pick(2));
        let outbox = state.take_outbox();
        let [Out::Accepted { item, .. }] = outbox.as_slice() else {
            panic!("one acceptance expected, got {outbox:?}");
        };
        assert_eq!(item.label, "albert");
    }

    #[test]
    fn a_pick_out_of_range_does_nothing() {
        let mut state = open_with_three_users();
        state.update(Message::Pick(9));
        assert!(state.wants_keys());
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn navigation_keys_do_nothing_without_rows() {
        let mut state = State::default();
        type_at_end(&mut state, "@zz");
        let _ = state.take_outbox();
        state.update(Message::Key(Key::Up));
        state.update(Message::Key(Key::Down));
        assert_eq!(state.selected(), 0);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn escape_closes_and_the_same_token_stays_closed() {
        let mut state = open_with_three_users();
        state.update(Message::Key(Key::Dismiss));
        assert!(!state.is_open());
        type_at_end(&mut state, "@alic");
        assert!(!state.is_open(), "typing in the same token keeps it closed");
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn a_new_trigger_after_a_dismissal_opens_again() {
        let mut state = open_with_three_users();
        state.update(Message::Key(Key::Dismiss));
        type_at_end(&mut state, "@alice @b");
        assert!(state.is_open());
        assert_eq!(
            state.take_outbox(),
            vec![Out::Query {
                kind: Kind::User,
                query: "b".to_owned()
            }]
        );
    }

    #[test]
    fn the_dismissal_ends_when_the_token_is_gone() {
        let mut state = open_with_three_users();
        state.update(Message::Key(Key::Dismiss));
        type_at_end(&mut state, "hi");
        type_at_end(&mut state, "hi @a");
        assert!(state.is_open());
    }

    #[test]
    fn dismiss_is_a_no_op_when_closed() {
        let mut state = State::default();
        state.dismiss();
        assert!(!state.is_open());
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn moving_the_caret_within_the_same_query_keeps_the_rows() {
        let mut state = open_with_three_users();
        state.update(Message::Key(Key::Down));
        state.on_text("@alice", 2);
        assert!(state.wants_keys());
        assert_eq!(state.items().len(), 3);
        assert_eq!(state.selected(), 1, "the choice is kept");
        assert!(state.take_outbox().is_empty(), "no new query");
    }

    #[test]
    fn leaving_the_trigger_closes_the_popup() {
        let mut state = open_with_three_users();
        type_at_end(&mut state, "@a ");
        assert!(!state.is_open());
    }

    #[test]
    fn accepting_applies_the_text_with_a_trailing_space() {
        let mut composer = composer::State::new();
        composer.set_text("hello @al");
        let mut state = State::default();
        let caret = composer.text().len();
        state.on_text(&composer.text(), caret);
        let _ = state.take_outbox();
        state.set_suggestions(Suggestions {
            items: users(&["alice"]),
            ..query(Kind::User, "al")
        });
        state.update(Message::Key(Key::Accept));
        let outbox = state.take_outbox();
        let [Out::Accepted { trigger, item }] = outbox.as_slice() else {
            panic!("one acceptance expected, got {outbox:?}");
        };
        assert!(apply(&mut composer, trigger, item));
        assert_eq!(composer.text(), "hello @alice:example.org ");
        assert_eq!(composer.caret_byte(), composer.text().len());
    }

    #[test]
    fn applying_to_a_disabled_composer_changes_nothing() {
        let mut composer = composer::State::new();
        composer.set_text("@al");
        composer.set_enabled(false);
        let trigger = Trigger {
            kind: Kind::User,
            range: 0..3,
            text: "@al".to_owned(),
            query: "al".to_owned(),
        };
        assert!(!apply(
            &mut composer,
            &trigger,
            &Item::new("@alice:x", "alice")
        ));
        assert_eq!(composer.text(), "@al");
    }

    /// The trigger the caret is in at the end of `text`, as the popup saw it.
    fn trigger_at_end(text: &str) -> Trigger {
        detect(text, text.len()).expect("a trigger")
    }

    #[test]
    fn a_stale_choice_changes_nothing() {
        let mut composer = composer::State::new();
        composer.set_text("hello @al");
        let trigger = trigger_at_end("hello @al");
        // The text moved on after the choice was made: the range now holds another name.
        composer.set_text("hello @bo");
        assert!(!apply(
            &mut composer,
            &trigger,
            &Item::new("@alice:x", "alice")
        ));
        assert_eq!(composer.text(), "hello @bo");
    }

    #[test]
    fn routing_takes_only_what_it_should() {
        assert!(!Routing::Closed.takes(Key::Dismiss));
        assert!(!Routing::Closed.takes(Key::Accept));
        assert!(Routing::EscapeOnly.takes(Key::Dismiss));
        assert!(!Routing::EscapeOnly.takes(Key::Accept));
        assert!(!Routing::EscapeOnly.takes(Key::Up));
        assert!(Routing::Navigation.takes(Key::Up));
        assert!(Routing::Navigation.takes(Key::Dismiss));
    }

    #[test]
    fn routing_follows_the_rows_and_the_trigger() {
        let mut state = State::default();
        assert_eq!(state.routing(), Routing::Closed);
        type_at_end(&mut state, "@zz");
        let _ = state.take_outbox();
        assert_eq!(state.routing(), Routing::EscapeOnly, "open without rows");
        state.set_suggestions(query(Kind::User, "zz"));
        assert_eq!(state.routing(), Routing::EscapeOnly, "an empty answer");
        state.update(Message::Key(Key::Dismiss));
        assert_eq!(state.routing(), Routing::Closed);
        let state = open_with_three_users();
        assert_eq!(state.routing(), Routing::Navigation);
    }

    #[test]
    fn escape_closes_a_popup_with_no_rows() {
        let mut state = State::default();
        type_at_end(&mut state, "@zz");
        let _ = state.take_outbox();
        state.set_suggestions(query(Kind::User, "zz"));
        state.update(Message::Key(Key::Dismiss));
        assert!(!state.is_open());
    }

    #[test]
    fn a_dismissal_is_kept_per_kind_at_the_same_start() {
        let mut state = open_with_three_users();
        state.update(Message::Key(Key::Dismiss));
        // The same start, another kind: the `#` room popup opens again.
        type_at_end(&mut state, "#al");
        assert!(state.is_open());
        assert_eq!(
            state.take_outbox(),
            vec![Out::Query {
                kind: Kind::Room,
                query: "al".to_owned()
            }]
        );
    }

    #[test]
    fn accepting_in_the_middle_of_a_word_replaces_the_whole_word() {
        let mut composer = composer::State::new();
        composer.set_text("hi @alice");
        // Move the caret from the end to `hi @a|lice`.
        for _ in 0..4 {
            let _ = composer.update(composer::Message::Edit(Action::Move(Motion::Left)));
        }
        let caret = composer.caret_byte();
        assert_eq!(caret, 5);
        let mut state = State::default();
        state.on_text(&composer.text(), caret);
        let _ = state.take_outbox();
        state.set_suggestions(Suggestions {
            items: users(&["alice"]),
            ..query(Kind::User, "a")
        });
        state.update(Message::Key(Key::Accept));
        let outbox = state.take_outbox();
        let [Out::Accepted { trigger, item }] = outbox.as_slice() else {
            panic!("one acceptance expected, got {outbox:?}");
        };
        assert!(apply(&mut composer, trigger, item));
        assert_eq!(composer.text(), "hi @alice:example.org ");
        assert_eq!(composer.caret_byte(), composer.text().len());
    }

    #[test]
    fn undo_after_a_choice_is_one_step() {
        let mut composer = composer::State::new();
        composer.set_text("hello @al");
        let trigger = trigger_at_end("hello @al");
        assert!(apply(
            &mut composer,
            &trigger,
            &Item::new("@alice:example.org", "alice")
        ));
        assert_eq!(composer.text(), "hello @alice:example.org ");
        let _ = composer.update(composer::Message::Undo);
        assert_eq!(composer.text(), "hello @al");
    }

    #[test]
    fn a_choice_moves_the_decorations_after_it() {
        let mut composer = composer::State::new();
        composer.set_text("x @al y");
        let spell = Decoration {
            id: 1,
            range: 6..7,
            severity: Severity::Error,
            stroke: Stroke::Squiggly,
            tooltip: None,
        };
        composer
            .set_decorations("spell", vec![spell])
            .expect("valid");
        let trigger = detect("x @al y", 5).expect("a trigger");
        assert_eq!(trigger.range, 2..5);
        let item = Item::new("@alice:example.org", "alice");
        assert!(apply(&mut composer, &trigger, &item));
        let shift = item.text.len() + 1 - "@al".len();
        assert_eq!(composer.text(), "x @alice:example.org  y");
        assert_eq!(composer.decorations("spell")[0].range, 6 + shift..7 + shift);
    }

    #[test]
    fn an_emoji_accepted_in_the_middle_of_the_text_keeps_the_rest() {
        let mut composer = composer::State::new();
        composer.set_text("ok :wa b");
        let _ = composer.update(composer::Message::Edit(Action::Move(Motion::Left)));
        let _ = composer.update(composer::Message::Edit(Action::Move(Motion::Left)));
        let caret = composer.caret_byte();
        assert_eq!(caret, 6);
        let mut state = State::default();
        state.on_text(&composer.text(), caret);
        let glyph = state.items().first().expect("a match").text.clone();
        state.update(Message::Key(Key::Accept));
        let outbox = state.take_outbox();
        let [Out::Accepted { trigger, item }] = outbox.as_slice() else {
            panic!("one acceptance expected, got {outbox:?}");
        };
        assert!(apply(&mut composer, trigger, item));
        assert_eq!(composer.text(), format!("ok {glyph}  b"));
        assert_eq!(composer.caret_byte(), "ok ".len() + glyph.len() + 1);
    }

    #[test]
    fn colon_trigger_ignored_when_emoji_suggestions_off() {
        let mut state = State::default();
        state.set_emoji_suggestions(false);
        state.on_text("hi :wa", 6);
        assert!(!state.is_open());
        assert!(state.take_outbox().is_empty());
        // The other triggers still open their popup.
        state.on_text("hi @al", 6);
        assert!(matches!(
            state.take_outbox().as_slice(),
            [Out::Query {
                kind: Kind::User,
                ..
            }]
        ));
        assert!(state.is_open());
    }

    #[test]
    fn turning_emoji_suggestions_off_closes_an_open_emoji_popup() {
        let mut state = State::default();
        state.on_text("hi :wa", 6);
        assert!(state.is_open());
        state.set_emoji_suggestions(false);
        assert!(!state.is_open());
        state.set_emoji_suggestions(true);
        state.on_text("hi :wa", 6);
        assert!(state.is_open());
    }

    #[test]
    fn mention_at_start_gets_trailing_colon() {
        let mut composer = composer::State::new();
        composer.set_text("@al");
        let trigger = trigger_at_end("@al");
        let item = Item::new("@alice:example.org", "alice");
        assert!(apply_with(&mut composer, &trigger, &item, true));
        assert_eq!(composer.text(), "@alice:example.org: ");
    }

    #[test]
    fn mention_mid_text_gets_space_only() {
        let mut composer = composer::State::new();
        composer.set_text("hi @al");
        let trigger = trigger_at_end("hi @al");
        let item = Item::new("@alice:example.org", "alice");
        assert!(apply_with(&mut composer, &trigger, &item, true));
        assert_eq!(composer.text(), "hi @alice:example.org ");
    }

    #[test]
    fn trailing_colon_is_off_when_the_pref_is_off() {
        let mut composer = composer::State::new();
        composer.set_text("@al");
        let trigger = trigger_at_end("@al");
        let item = Item::new("@alice:example.org", "alice");
        assert!(apply_with(&mut composer, &trigger, &item, false));
        assert_eq!(composer.text(), "@alice:example.org ");
    }
}
