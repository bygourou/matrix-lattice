//! Emoji picker (W5.9): a popover panel of emoji, with a search field, a tab per group plus
//! "Frequently used", a skin tone choice, and a footer that names the emoji under the pointer.
//!
//! - [`State`] holds the query, the tab, the skin tone, the recent glyphs and the list.
//!   [`State::update`] applies a [`Message`] and returns the task of the list (the list goes
//!   back to the top on a new tab or query).
//! - What the user chose comes out of [`State::take_outbox`]: [`Out::Picked`] with the glyph
//!   (already moved to the front of the recent list), or [`Out::Closed`] on Escape. The screen
//!   closes the panel and inserts the glyph.
//! - Keyboard: the search field takes the focus ([`State::focus`]). Enter picks the first
//!   result of a search, Escape closes ([`State::subscription`]). Buttons take no keyboard focus
//!   (D24), so the tabs, the cells and the tones are pointer only for now (W5.13).
//! - The grid is a [`virtual_list`] of rows of [`COLUMNS`] cells: only the visible rows are
//!   drawn, so the catalogue stays smooth to scroll.
//! - The strings, the tone swatches and the footer are made when the state changes, not per
//!   frame. The catalogue is parsed on first use: call [`prewarm`] off the UI thread at startup,
//!   otherwise the first [`State::new`] parses it.
//! - Data and the recent list: see [`data`] and [`recent`].
//! - The image packs of the room (custom emoji) get one tab each, after "Frequently used". The
//!   owner gives the packs with [`State::set_packs`] and the images with the `images` argument
//!   of [`view`]; a custom emoji without its image yet is drawn as its `:shortcode:` text.

pub mod data;
pub mod recent;
mod view;

use iced::widget;
use iced::widget::image::Handle;
use iced::widget::operation;
use iced::{Element, Subscription, Task, event, keyboard};
use lattice_core::api::ListDiff;
use lattice_core::api::timeline::{Emoticon, ImagePack};

pub use data::{Emoji, Group, prewarm};
pub use view::{HEIGHT, WIDTH};

use crate::t;
use crate::widgets::dropdown;
use crate::widgets::virtual_list;

/// Cells in one row of the grid.
pub const COLUMNS: usize = 8;

/// Stable ID of the search field of the default picker, so the app can focus it (see
/// [`State::focus`]). A picker built with [`State::with_field_id`] has its own.
const FIELD_ID: &str = "w5-emoji-search";

/// The waving hand, the emoji the skin tone swatches show.
const HAND: &str = "\u{1F44B}";

/// The quick reactions of Element, shown under "Frequently used" until the user has picked
/// an emoji. Not stored: the list only holds what the user chose.
const DEFAULT_RECENT: [&str; 8] = [
    "\u{1F44D}",
    "\u{1F44E}",
    "\u{1F604}",
    "\u{1F389}",
    "\u{1F615}",
    "\u{2764}\u{FE0F}",
    "\u{1F680}",
    "\u{1F440}",
];

/// A tab of the picker: the recent glyphs, or one group of the catalogue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    /// "Frequently used": the recent glyphs.
    Recent,
    /// One group of the catalogue.
    Group(Group),
    /// One image pack of the room: its index in the packs given to [`State::set_packs`].
    Pack(usize),
}

/// One cell of the grid: the emoji, and the glyph it is drawn with (its skin tone, or the
/// glyph stored for a recent one).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cell {
    pub emoji: &'static Emoji,
    pub glyph: &'static str,
}

impl Cell {
    /// The cell of `emoji` in skin tone `tone` (0 for the default).
    fn of(emoji: &'static Emoji, tone: u8) -> Self {
        Self {
            emoji,
            glyph: emoji.glyph_for(tone),
        }
    }
}

/// One entry of the grid: a standard emoji, or a custom emoji of an image pack.
#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    Standard(Cell),
    Custom(Emoticon),
}

/// One row of the grid: up to [`COLUMNS`] entries.
pub type Line = Vec<Entry>;

/// Messages of the picker. The view sends them; [`State::update`] applies them.
#[derive(Debug, Clone)]
pub enum Message {
    /// The search field changed. The text is the whole query.
    Search(String),
    /// Enter in the search field: picks the first result of a search.
    Submit,
    /// A tab was chosen. Clears the query.
    Select(Category),
    /// A standard cell was clicked.
    Pick(Cell),
    /// A custom cell was clicked.
    PickCustom(Emoticon),
    /// The pointer entered (`Some`) or left (`None`) a standard cell.
    Hover(Option<Cell>),
    /// The pointer entered a custom cell: its shortcode, for the footer.
    HoverCustom(String),
    /// A skin tone was chosen: 0 for the default, 1 to 5 for the tones.
    Tone(u8),
    /// A message of the grid.
    List(virtual_list::Message),
    /// Escape: close the picker.
    Escape,
}

/// What the picker reports to the screen. Taken with [`State::take_outbox`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Out {
    /// The user chose this glyph (in the skin tone shown).
    Picked(String),
    /// The user chose this custom emoji.
    PickedCustom(Emoticon),
    /// The user closed the picker without a choice.
    Closed,
}

/// The strings and the glyphs the view draws, made once when the state is built.
#[derive(Debug)]
struct Labels {
    search: String,
    no_results: String,
    recent_empty: String,
    select_hint: String,
    recent_tab: String,
    /// The tab names, in [`Group::ALL`] order.
    groups: [String; 9],
    /// One swatch per tone, 0 (the default) to [`data::TONES`].
    swatches: Vec<Swatch>,
}

impl Labels {
    fn new() -> Self {
        let hand = data::lookup(HAND).map(|(emoji, _)| emoji);
        Self {
            search: t!("w5-emoji-search"),
            no_results: t!("w5-emoji-no-results"),
            recent_empty: t!("w5-emoji-recent-empty"),
            select_hint: t!("w5-emoji-select-hint"),
            recent_tab: t!("w5-emoji-recent"),
            groups: Group::ALL.map(Group::label),
            swatches: (0..=data::TONES)
                .map(|tone| Swatch {
                    tone,
                    glyph: hand.map_or(HAND, |emoji| emoji.glyph_for(tone)),
                    label: tone_label(tone),
                })
                .collect(),
        }
    }
}

/// A skin tone swatch of the footer.
#[derive(Debug)]
struct Swatch {
    tone: u8,
    /// The hand in the tone.
    glyph: &'static str,
    /// The name of the tone, shown as a tooltip.
    label: String,
}

/// The footer: the emoji under the pointer, or the hint when there is none.
#[derive(Debug, Default)]
struct Footer {
    glyph: &'static str,
    label: String,
}

/// The state of the picker.
#[derive(Debug)]
pub struct State {
    query: String,
    category: Category,
    tone: u8,
    recent: Vec<String>,
    /// The image packs of the room, one tab each.
    packs: Vec<ImagePack>,
    hovered: Option<Cell>,
    /// The shortcode of the custom emoji under the pointer.
    hovered_custom: Option<String>,
    labels: Labels,
    footer: Footer,
    list: virtual_list::State<Line>,
    outbox: Vec<Out>,
    /// The id of the search field.
    field_id: widget::Id,
}

impl State {
    /// A picker showing the "Frequently used" tab, with the stored recent glyphs (checked by
    /// [`recent::load`]) or, when there are none, the default quick reactions; and the default
    /// skin tone. Its search field has the default id.
    pub fn new(recent: &[String]) -> Self {
        Self::with_field_id(recent, field_id())
    }

    /// Like [`State::new`], with the search field given `field_id`, so that a second picker on
    /// screen can be focused on its own (see [`State::focus`]).
    pub fn with_field_id(recent: &[String], field_id: widget::Id) -> Self {
        let mut state = Self {
            query: String::new(),
            category: Category::Recent,
            tone: 0,
            recent: recent::load(recent),
            packs: Vec::new(),
            hovered: None,
            hovered_custom: None,
            labels: Labels::new(),
            footer: Footer::default(),
            list: virtual_list::State::new(Vec::new()),
            outbox: Vec::new(),
            field_id,
        };
        state.refresh_footer();
        state.rebuild();
        state
    }

    /// The search text (empty when the tabs are shown).
    pub fn query(&self) -> &str {
        &self.query
    }

    /// The tab shown.
    pub fn category(&self) -> Category {
        self.category
    }

    /// The skin tone chosen: 0 for the default, 1 to 5 for the tones.
    pub fn tone(&self) -> u8 {
        self.tone
    }

    /// The recent glyphs, most recent first.
    pub fn recent(&self) -> &[String] {
        &self.recent
    }

    /// The emoji under the pointer, if any.
    pub fn hovered(&self) -> Option<&'static Emoji> {
        self.hovered.map(|cell| cell.emoji)
    }

    /// The image packs shown, one tab each, in the order given.
    pub fn packs(&self) -> &[ImagePack] {
        &self.packs
    }

    /// Replaces the image packs of the room. A pack tab that no longer exists falls back to
    /// "Frequently used". The list keeps its scroll position.
    pub fn set_packs(&mut self, packs: Vec<ImagePack>) {
        self.packs = packs;
        if let Category::Pack(index) = self.category
            && index >= self.packs.len()
        {
            self.category = Category::Recent;
        }
        self.rebuild();
    }

    /// The grid: its rows, and the list state that scrolls them.
    pub fn list(&self) -> &virtual_list::State<Line> {
        &self.list
    }

    /// The task that gives this picker's search field the keyboard focus. The app runs it when
    /// the picker opens.
    pub fn focus(&self) -> Task<Message> {
        operation::focus(self.field_id.clone())
    }

    /// The id of this picker's search field.
    pub fn field_id(&self) -> widget::Id {
        self.field_id.clone()
    }

    /// The keyboard of the picker: Escape, whatever widget has the focus. The app keeps it
    /// while the picker is open.
    pub fn subscription(&self) -> Subscription<Message> {
        event::listen_with(key_message)
    }

    /// The reports since the last call, oldest first.
    pub fn take_outbox(&mut self) -> Vec<Out> {
        std::mem::take(&mut self.outbox)
    }

    /// Applies a message. The returned task moves the grid (back to the top after a new tab
    /// or query).
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Search(query) => {
                self.query = query;
                self.rebuild();
                self.list.scroll_to(0).map(Message::List)
            }
            Message::Submit => {
                if data::is_blank(&self.query) {
                    return Task::none();
                }
                let first = self.list.items().first().and_then(|line| line.first());
                match first.cloned() {
                    Some(Entry::Standard(cell)) => self.pick(cell),
                    Some(Entry::Custom(emoticon)) => self.pick_custom(emoticon),
                    None => {}
                }
                Task::none()
            }
            Message::Select(category) => {
                self.category = category;
                self.query.clear();
                self.rebuild();
                self.list.scroll_to(0).map(Message::List)
            }
            Message::Pick(cell) => {
                self.pick(cell);
                Task::none()
            }
            Message::PickCustom(emoticon) => {
                self.pick_custom(emoticon);
                Task::none()
            }
            Message::Hover(hovered) => {
                self.hovered = hovered;
                self.hovered_custom = None;
                self.refresh_footer();
                Task::none()
            }
            Message::HoverCustom(shortcode) => {
                self.hovered = None;
                self.hovered_custom = Some(shortcode);
                self.refresh_footer();
                Task::none()
            }
            Message::Tone(tone) => {
                if tone <= data::TONES {
                    // A hovered group cell follows the tone, as the grid redraws it. A recent
                    // cell keeps the glyph it was saved with.
                    if let Some(cell) = self.hovered.as_mut()
                        && cell.glyph == cell.emoji.glyph_for(self.tone)
                    {
                        cell.glyph = cell.emoji.glyph_for(tone);
                    }
                    self.tone = tone;
                    self.refresh_footer();
                    self.rebuild();
                }
                Task::none()
            }
            Message::List(message) => {
                if matches!(message, virtual_list::Message::Scrolled(_)) {
                    self.grid_moved();
                }
                self.list.update(message).map(Message::List)
            }
            Message::Escape => {
                self.outbox.push(Out::Closed);
                Task::none()
            }
        }
    }

    /// Records a pick: the glyph goes to the front of the recent list, and is reported.
    fn pick(&mut self, cell: Cell) {
        recent::push(&mut self.recent, cell.glyph);
        self.outbox.push(Out::Picked(cell.glyph.to_owned()));
        self.grid_moved();
        self.rebuild();
    }

    /// Records a pick of a custom emoji: it is reported, not kept in the recent list.
    fn pick_custom(&mut self, emoticon: Emoticon) {
        self.outbox.push(Out::PickedCustom(emoticon));
        self.grid_moved();
    }

    /// The grid moved under the pointer (a pick, a scroll): the emoji under it is no longer
    /// known, so the footer shows the hint until the pointer enters a cell again.
    fn grid_moved(&mut self) {
        self.hovered = None;
        self.hovered_custom = None;
        self.refresh_footer();
    }

    /// Sets the footer from the hovered emoji (or custom shortcode) and the tone.
    fn refresh_footer(&mut self) {
        self.footer = match (self.hovered, &self.hovered_custom) {
            (Some(cell), _) => Footer {
                glyph: cell.glyph,
                label: t!("w5-emoji-shortcode", name = cell.emoji.shortcode.as_str()),
            },
            (None, Some(shortcode)) => Footer {
                glyph: "",
                label: t!("w5-emoji-shortcode", name = shortcode.as_str()),
            },
            (None, None) => Footer {
                glyph: "",
                label: self.labels.select_hint.clone(),
            },
        };
    }

    /// Rebuilds the rows for the query, the tab, the tone and the recent list. The list keeps
    /// its scroll position; the caller moves it when the content is new.
    fn rebuild(&mut self) {
        let rows = self.rows();
        self.list.apply_diff(ListDiff::Reset(rows));
    }

    /// The rows of the grid: the search hits when there is a query, else the tab's emoji.
    fn rows(&self) -> Vec<Line> {
        let entries: Vec<Entry> = if data::is_blank(&self.query) {
            match self.category {
                Category::Recent => {
                    let glyphs: Vec<&str> = if self.recent.is_empty() {
                        DEFAULT_RECENT.to_vec()
                    } else {
                        self.recent.iter().map(String::as_str).collect()
                    };
                    glyphs
                        .into_iter()
                        .filter_map(data::lookup)
                        .map(|(emoji, glyph)| Entry::Standard(Cell { emoji, glyph }))
                        .collect()
                }
                Category::Group(group) => data::group(group)
                    .map(|emoji| Entry::Standard(Cell::of(emoji, self.tone)))
                    .collect(),
                Category::Pack(index) => self
                    .packs
                    .get(index)
                    .map(|pack| pack.emoticons.iter().cloned().map(Entry::Custom).collect())
                    .unwrap_or_default(),
            }
        } else {
            let mut hits: Vec<Entry> = data::search(&self.query)
                .into_iter()
                .map(|emoji| Entry::Standard(Cell::of(emoji, self.tone)))
                .collect();
            hits.extend(self.custom_hits().map(Entry::Custom));
            hits
        };
        entries.chunks(COLUMNS).map(<[Entry]>::to_vec).collect()
    }

    /// The custom emoji of every pack whose shortcode contains the query, ignoring case.
    fn custom_hits(&self) -> impl Iterator<Item = Emoticon> + '_ {
        let needle = self.query.trim().to_lowercase();
        self.packs
            .iter()
            .flat_map(|pack| pack.emoticons.iter())
            .filter(move |emoticon| emoticon.shortcode.to_lowercase().contains(&needle))
            .cloned()
    }
}

/// The name of a skin tone (0 is the default).
fn tone_label(tone: u8) -> String {
    match tone {
        1 => t!("w5-emoji-tone-1"),
        2 => t!("w5-emoji-tone-2"),
        3 => t!("w5-emoji-tone-3"),
        4 => t!("w5-emoji-tone-4"),
        5 => t!("w5-emoji-tone-5"),
        _ => t!("w5-emoji-tone-default"),
    }
}

/// The stable ID of the search field.
pub(crate) fn field_id() -> widget::Id {
    widget::Id::new(FIELD_ID)
}

/// The panel. Its Escape is captured here, so the dialog under the picker stays open when
/// the picker closes on Escape (its subscription, see [`State::subscription`]). `images` gives
/// the loaded image of a custom emoji or pack avatar by `mxc://` URI (`None` draws the text).
pub fn view<'a>(state: &'a State, images: &dyn Fn(&str) -> Option<Handle>) -> Element<'a, Message> {
    dropdown::capture_escape(view::view(state, images), true)
}

/// The keyboard of the picker: Escape closes it.
fn key_message(
    event: iced::Event,
    _status: event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    let iced::Event::Keyboard(keyboard::Event::KeyPressed {
        key: keyboard::Key::Named(keyboard::key::Named::Escape),
        ..
    }) = event
    else {
        return None;
    };
    Some(Message::Escape)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_core::api::MxcUri;

    const WAVING_HAND: &str = "\u{1F44B}";

    /// A lookup that has no image: the custom emoji are drawn as their text.
    fn no_images(_: &str) -> Option<iced::widget::image::Handle> {
        None
    }

    fn cells(state: &State) -> Vec<Cell> {
        state
            .list()
            .items()
            .iter()
            .flatten()
            .filter_map(|entry| match entry {
                Entry::Standard(cell) => Some(*cell),
                Entry::Custom(_) => None,
            })
            .collect()
    }

    fn customs(state: &State) -> Vec<Emoticon> {
        state
            .list()
            .items()
            .iter()
            .flatten()
            .filter_map(|entry| match entry {
                Entry::Standard(_) => None,
                Entry::Custom(emoticon) => Some(emoticon.clone()),
            })
            .collect()
    }

    fn pack(name: &str, shortcodes: &[&str]) -> ImagePack {
        ImagePack {
            id: format!("room/{name}"),
            name: name.to_owned(),
            avatar: None,
            emoticons: shortcodes
                .iter()
                .map(|code| Emoticon {
                    shortcode: (*code).to_owned(),
                    mxc: MxcUri::from(format!("mxc://h/{code}")),
                    body: None,
                })
                .collect(),
        }
    }

    fn picked(state: &mut State) -> Vec<Out> {
        state.take_outbox()
    }

    #[test]
    fn starts_on_the_recent_tab_with_the_stored_glyphs() {
        let stored = vec![WAVING_HAND.to_owned(), "not an emoji".to_owned()];
        let state = State::new(&stored);
        assert_eq!(state.category(), Category::Recent);
        assert_eq!(state.recent(), [WAVING_HAND.to_owned()]);
        assert_eq!(cells(&state).len(), 1);
    }

    #[test]
    fn an_empty_recent_tab_shows_the_default_quick_reactions() {
        let state = State::new(&[]);
        let expected: Vec<&str> = DEFAULT_RECENT
            .iter()
            .filter_map(|glyph| data::lookup(glyph))
            .map(|(_, canonical)| canonical)
            .collect();
        assert_eq!(
            expected.len(),
            DEFAULT_RECENT.len(),
            "all are in the catalogue"
        );
        let shown: Vec<&str> = cells(&state).iter().map(|cell| cell.glyph).collect();
        assert_eq!(shown, expected);
        assert!(state.recent().is_empty(), "the defaults are not stored");
    }

    #[test]
    fn stored_recent_glyphs_replace_the_defaults() {
        let stored = vec![WAVING_HAND.to_owned()];
        let state = State::new(&stored);
        let shown: Vec<&str> = cells(&state).iter().map(|cell| cell.glyph).collect();
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0], WAVING_HAND);
    }

    #[test]
    fn a_group_tab_lists_its_emoji_in_rows_of_columns() {
        let mut state = State::new(&[]);
        let _ = state.update(Message::Select(Category::Group(Group::Flags)));
        let count = data::group(Group::Flags).count();
        assert_eq!(cells(&state).len(), count);
        assert!(
            state
                .list()
                .items()
                .iter()
                .all(|line| line.len() <= COLUMNS)
        );
        assert_eq!(state.list().items().len(), count.div_ceil(COLUMNS));
    }

    #[test]
    fn a_search_shows_the_hits_and_a_blank_one_the_tab() {
        let mut state = State::new(&[]);
        let _ = state.update(Message::Select(Category::Group(Group::PeopleBody)));
        let tab = cells(&state).len();

        let _ = state.update(Message::Search("smile".to_owned()));
        let hits = data::search("smile");
        assert_eq!(cells(&state).len(), hits.len());
        assert_eq!(state.query(), "smile");

        let _ = state.update(Message::Search("zzqxqz".to_owned()));
        assert!(state.list().items().is_empty());

        for blank in [" ", "_", " _ : "] {
            let _ = state.update(Message::Search(blank.to_owned()));
            assert_eq!(cells(&state).len(), tab, "{blank:?} shows the tab");
        }
        let _ = state.update(Message::Select(Category::Recent));
        assert!(state.query().is_empty());
    }

    #[test]
    fn a_pick_is_reported_and_moves_to_the_recent_tab() {
        let mut state = State::new(&[]);
        let _ = state.update(Message::Select(Category::Group(Group::PeopleBody)));
        let first = cells(&state)[0];
        let _ = state.update(Message::Pick(first));
        assert_eq!(
            picked(&mut state),
            vec![Out::Picked(first.glyph.to_owned())]
        );
        assert_eq!(state.recent(), [first.glyph.to_owned()]);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn a_tone_changes_the_glyphs_of_a_group() {
        let mut state = State::new(&[]);
        let _ = state.update(Message::Select(Category::Group(Group::PeopleBody)));
        let _ = state.update(Message::Tone(3));
        assert_eq!(state.tone(), 3);
        let hand = cells(&state)
            .into_iter()
            .find(|cell| cell.emoji.glyph == WAVING_HAND)
            .expect("the waving hand is in people");
        assert_eq!(hand.glyph, "\u{1F44B}\u{1F3FD}");
    }

    #[test]
    fn a_tone_out_of_range_is_ignored() {
        let mut state = State::new(&[]);
        let _ = state.update(Message::Tone(6));
        assert_eq!(state.tone(), 0);
    }

    #[test]
    fn a_recent_glyph_keeps_its_tone() {
        let stored = vec!["\u{1F44B}\u{1F3FD}".to_owned()];
        let mut state = State::new(&stored);
        let _ = state.update(Message::Tone(5));
        assert_eq!(cells(&state)[0].glyph, "\u{1F44B}\u{1F3FD}");
    }

    #[test]
    fn submit_picks_the_first_hit_of_a_search_only() {
        let mut state = State::new(&[]);
        let _ = state.update(Message::Submit);
        assert!(picked(&mut state).is_empty());

        let _ = state.update(Message::Select(Category::Group(Group::PeopleBody)));
        let _ = state.update(Message::Search(" _ ".to_owned()));
        let _ = state.update(Message::Submit);
        assert!(picked(&mut state).is_empty(), "a blank query picks nothing");

        let _ = state.update(Message::Search("smile".to_owned()));
        let first = cells(&state)[0];
        let _ = state.update(Message::Submit);
        assert_eq!(
            picked(&mut state),
            vec![Out::Picked(first.glyph.to_owned())]
        );
    }

    #[test]
    fn escape_closes_the_picker() {
        let mut state = State::new(&[]);
        let _ = state.update(Message::Escape);
        assert_eq!(picked(&mut state), vec![Out::Closed]);
    }

    #[test]
    fn escape_on_the_panel_is_captured_so_the_dialog_stays_open() {
        let state = State::new(&[]);
        let (element, seen) = dropdown::EscapeSpy::wrap(view(&state, &no_images));
        let mut sim = iced_test::simulator(element);
        let _ = sim.tap_key(keyboard::Key::Named(keyboard::key::Named::Escape));
        assert_eq!(*seen.borrow(), vec![true]);
    }

    #[test]
    fn hover_names_the_emoji_under_the_pointer() {
        let mut state = State::new(&[]);
        let emoji = data::search("smile")[0];
        let _ = state.update(Message::Hover(Some(Cell::of(emoji, 0))));
        assert_eq!(state.hovered(), Some(emoji));
        assert_eq!(state.footer.glyph, emoji.glyph_for(0));
        assert!(state.footer.label.contains(emoji.shortcode.as_str()));
        let _ = state.update(Message::Hover(None));
        assert_eq!(state.hovered(), None);
        assert!(state.footer.glyph.is_empty());
    }

    #[test]
    fn the_footer_follows_the_tone_of_the_hovered_emoji() {
        let mut state = State::new(&[]);
        let hand = data::lookup(WAVING_HAND).map(|(emoji, _)| emoji);
        let _ = state.update(Message::Hover(hand.map(|emoji| Cell::of(emoji, 0))));
        let _ = state.update(Message::Tone(2));
        assert_eq!(state.footer.glyph, "\u{1F44B}\u{1F3FC}");
    }

    /// X13: a dark-tone glyph kept in the recents is drawn dark in the grid; hovering it must
    /// name the same glyph in the footer, not the default one for the current tone.
    #[test]
    fn the_footer_shows_the_glyph_of_the_hovered_recent_cell() {
        let dark = "\u{1F44D}\u{1F3FF}";
        let mut state = State::new(&[dark.to_owned()]);
        assert_eq!(state.tone(), 0);
        let cell = cells(&state)[0];
        assert_eq!(cell.glyph, dark, "the grid draws the stored glyph");
        let _ = state.update(Message::Hover(Some(cell)));
        assert_eq!(state.footer.glyph, dark, "the preview matches the cell");
    }

    #[test]
    fn a_pick_clears_the_hovered_emoji() {
        let mut state = State::new(&[]);
        let _ = state.update(Message::Select(Category::Group(Group::PeopleBody)));
        let first = cells(&state)[0];
        let _ = state.update(Message::Hover(Some(first)));
        let _ = state.update(Message::Pick(first));
        assert_eq!(state.hovered(), None);
        assert!(state.footer.glyph.is_empty());
    }

    #[test]
    fn a_scroll_clears_the_hovered_emoji() {
        let mut state = State::new(&[]);
        let _ = state.update(Message::Select(Category::Group(Group::PeopleBody)));
        let first = cells(&state)[0];
        let _ = state.update(Message::Hover(Some(first)));
        state.grid_moved();
        assert_eq!(state.hovered(), None);
        assert!(state.footer.glyph.is_empty());
    }

    #[test]
    fn every_tone_has_a_name_and_a_swatch() {
        let state = State::new(&[]);
        assert_eq!(state.labels.swatches.len(), usize::from(data::TONES) + 1);
        for swatch in &state.labels.swatches {
            assert!(!swatch.label.is_empty(), "tone {}", swatch.tone);
            assert!(!swatch.glyph.is_empty(), "tone {}", swatch.tone);
        }
    }

    #[test]
    fn picker_pack_tab_lists_images() {
        let mut state = State::new(&[]);
        state.set_packs(vec![pack("Cats", &["zorbcat", "zorbdog"])]);
        let _ = state.update(Message::Select(Category::Pack(0)));
        assert_eq!(
            customs(&state),
            vec![
                Emoticon {
                    shortcode: "zorbcat".to_owned(),
                    mxc: MxcUri::from("mxc://h/zorbcat"),
                    body: None,
                },
                Emoticon {
                    shortcode: "zorbdog".to_owned(),
                    mxc: MxcUri::from("mxc://h/zorbdog"),
                    body: None,
                },
            ]
        );
        assert!(cells(&state).is_empty());
    }

    #[test]
    fn a_pack_tab_that_disappears_falls_back_to_recent() {
        let mut state = State::new(&[]);
        state.set_packs(vec![pack("A", &["a"]), pack("B", &["b"])]);
        let _ = state.update(Message::Select(Category::Pack(1)));
        state.set_packs(vec![pack("A", &["a"])]);
        assert_eq!(state.category(), Category::Recent);
    }

    #[test]
    fn picker_pick_custom_emits_out() {
        let mut state = State::new(&[]);
        state.set_packs(vec![pack("Cats", &["zorbcat"])]);
        let _ = state.update(Message::Select(Category::Pack(0)));
        let emoticon = customs(&state).remove(0);
        let _ = state.update(Message::PickCustom(emoticon.clone()));
        assert_eq!(picked(&mut state), vec![Out::PickedCustom(emoticon)]);
        assert!(state.recent().is_empty(), "a custom pick is not a glyph");
    }

    #[test]
    fn picker_search_finds_custom_shortcode() {
        let mut state = State::new(&[]);
        state.set_packs(vec![pack("Cats", &["zorbcat"])]);
        let _ = state.update(Message::Search("ORBC".to_owned()));
        assert_eq!(customs(&state).len(), 1);
        assert_eq!(customs(&state)[0].shortcode, "zorbcat");
        let _ = state.update(Message::Submit);
        assert_eq!(
            picked(&mut state),
            vec![Out::PickedCustom(customs(&state)[0].clone())]
        );
    }

    #[test]
    fn hover_names_a_custom_emoji_and_a_standard_one_clears_it() {
        let mut state = State::new(&[]);
        let _ = state.update(Message::HoverCustom("zorbcat".to_owned()));
        assert!(state.footer.label.contains("zorbcat"));
        assert!(state.footer.glyph.is_empty());
        let emoji = data::search("smile")[0];
        let _ = state.update(Message::Hover(Some(Cell::of(emoji, 0))));
        assert_eq!(state.hovered(), Some(emoji));
        assert!(!state.footer.label.contains("zorbcat"));
    }

    #[test]
    fn the_grid_draws_only_part_of_a_large_group() {
        let mut state = State::new(&[]);
        let _ = state.update(Message::Select(Category::Group(Group::PeopleBody)));
        let range = state.list().visible_range();
        assert!(range.end <= state.list().items().len());
        assert!(range.len() < state.list().items().len());
    }
}
