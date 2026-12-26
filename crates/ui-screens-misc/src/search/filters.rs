//! The filters of the message search (17.8, off by default): what is typed after `from:`, `in:`,
//! `has:`, `before:` or `after:` becomes a chip, picked from suggestions or read when the search
//! runs. Names are looked up by the core in what this device knows; a name of several people or
//! rooms is never guessed, the user chooses.

use core_api::search::{
    FilterLookup, FilterMatch, FilterTarget, FilterText, HasKind, SearchCmd, SearchFilters,
    SearchScope,
};
use core_api::{RequestId, RoomId, UserId};

use super::syntax::{self, Kind, Token, When};
use crate::t;
use crate::widgets::time::{local_zone, now_ms};

/// One filter in use, shown as a chip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Chip {
    /// Sent by this person. The name is the one shown.
    From { id: UserId, name: String },
    /// In this room.
    In { id: RoomId, name: String },
    /// Carrying this.
    Has(HasKind),
    /// Sent before this.
    Before(When),
    /// Sent at this moment or later.
    After(When),
}

/// Why the search does not run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// An operator without a value.
    NoValue(Kind),
    /// Not a date.
    Date(String),
    /// Not something `has:` knows.
    Has(String),
    /// Nobody of that name on this device. `here`: only the open room was looked in.
    Person { name: String, here: bool },
    /// No joined room of that name.
    Room(String),
    /// `in:this` without an open room.
    NoOpenRoom,
    /// The dates leave no time between them.
    EmptyRange,
    /// The lookup of a name failed.
    Lookup,
}

/// A suggestion: the filter it adds, and what tells it apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The filter it adds.
    pub chip: Chip,
    /// Its name.
    pub label: String,
    /// The user id, the room alias or the day behind the name.
    pub detail: Option<String>,
}

/// The suggestions under the field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Menu {
    /// The operator being completed.
    pub kind: Kind,
    /// The value they answer.
    value: String,
    /// The suggestions.
    pub rows: Vec<Row>,
    /// The row Enter picks.
    pub selected: usize,
    /// The arrows moved the choice: Enter picks it whatever is typed.
    moved: bool,
    /// There are more people or rooms than shown.
    pub more: bool,
    /// The search waits for this choice: several people or rooms have the name typed.
    pub asked: bool,
    /// Names are on their way: the rows may be of the value before.
    pub loading: bool,
}

/// Where the user searches from.
#[derive(Debug, Clone, Copy)]
pub struct Place<'a> {
    /// The open room: `in:this`.
    pub room: Option<&'a RoomId>,
    /// The search looks in that room only, so its people are the ones meant.
    pub only: bool,
}

/// A lookup of names in flight.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Lookup {
    request: RequestId,
    kind: Kind,
    value: String,
    here: bool,
    /// The search waits for it, not only the suggestions.
    runs: bool,
}

/// What the search does next, after the typed filters were read.
#[derive(Debug, PartialEq)]
pub enum Next {
    /// Every filter is a chip: search.
    Run,
    /// A name is being looked up: the search goes on with [`Filters::on_matches`].
    Wait(SearchCmd),
    /// The user must change or choose something first.
    Stop,
}

/// The filters: the chips, the suggestions and what is wrong.
#[derive(Debug, Default)]
pub struct Filters {
    /// The feature is on. Off, the search does not read any operator.
    enabled: bool,
    /// Who `me` is.
    me: Option<UserId>,
    chips: Vec<Chip>,
    menu: Option<Menu>,
    problem: Option<Problem>,
    lookup: Option<Lookup>,
}

impl Filters {
    /// Turns the filters on or off. Off, nothing is left of them. Returns whether it changed.
    pub fn set(&mut self, enabled: bool, me: Option<&UserId>) -> bool {
        if self.me.as_ref() != me {
            self.me = me.cloned();
        }
        let changed = self.enabled != enabled;
        if changed {
            self.clear();
            self.enabled = enabled;
        }
        changed
    }

    /// Whether the operators are read.
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Forgets every filter.
    pub fn clear(&mut self) {
        self.chips.clear();
        self.stop();
    }

    /// Forgets the suggestions, the lookup and the problem: the text changed, or the search closed.
    pub fn stop(&mut self) {
        self.menu = None;
        self.problem = None;
        self.lookup = None;
    }

    /// The filters in use.
    pub fn chips(&self) -> &[Chip] {
        &self.chips
    }

    /// The suggestions, when they are open.
    pub fn menu(&self) -> Option<&Menu> {
        self.menu.as_ref()
    }

    /// Why the last search did not run.
    pub fn problem(&self) -> Option<&Problem> {
        self.problem.as_ref()
    }

    /// Whether the search waits for a name.
    pub fn is_waiting(&self) -> bool {
        self.lookup.as_ref().is_some_and(|lookup| lookup.runs)
    }

    /// Whether a chip says in which rooms to search, whatever the scope is.
    pub fn has_rooms(&self) -> bool {
        self.chips
            .iter()
            .any(|chip| matches!(chip, Chip::In { .. }))
    }

    /// The filters for the core.
    pub fn to_api(&self) -> SearchFilters {
        let mut filters = SearchFilters::default();
        for chip in &self.chips {
            match chip {
                Chip::From { id, .. } => filters.from.push(id.clone()),
                Chip::In { id, .. } => filters.rooms.push(id.clone()),
                Chip::Has(kind) => filters.has.push(*kind),
                Chip::Before(when) => filters.before_ms = when.ms(&local_zone()),
                Chip::After(when) => filters.after_ms = when.ms(&local_zone()),
            }
        }
        filters
    }

    /// The text changed: a filter that a space just ended becomes a chip, and the suggestions
    /// follow the one being typed. Returns the names to look up, if any.
    pub fn typed(&mut self, text: &mut String, place: Place<'_>) -> Option<SearchCmd> {
        if !self.enabled {
            return None;
        }
        self.problem = None;
        self.lookup = None;
        let last = syntax::tokens(text).pop();
        if text.ends_with(char::is_whitespace)
            && let Some(done) = last
                .as_ref()
                .filter(|token| !token.open && text[token.range.end..].trim().is_empty())
            && let Known::Chip(chip) = self.read(done, place)
        {
            self.add(chip);
            *text = syntax::without(text, &done.range);
            self.menu = None;
            return None;
        }
        match last.filter(|token| token.open) {
            Some(token) => self.suggest(token, place),
            None => {
                self.menu = None;
                None
            }
        }
    }

    /// Opens the suggestions of the operator being typed. Names come from the core: the rows of the
    /// value before stay until then.
    fn suggest(&mut self, token: Token, place: Place<'_>) -> Option<SearchCmd> {
        let Token { kind, value, .. } = token;
        let rows = self.known_rows(kind, &value, place);
        let named = matches!(kind, Kind::From | Kind::In);
        let kept = self
            .menu
            .take()
            .filter(|menu| named && menu.kind == kind && !menu.asked);
        self.menu = Some(Menu {
            kind,
            value: value.clone(),
            rows: kept.map_or(rows, |menu| menu.rows),
            selected: 0,
            moved: false,
            more: false,
            asked: false,
            loading: named,
        });
        named.then(|| self.look_up(kind, value, place, false))
    }

    /// The suggestions of `kind` that need no lookup.
    fn known_rows(&self, kind: Kind, value: &str, place: Place<'_>) -> Vec<Row> {
        let typed = value.to_lowercase();
        let fits = |words: &[&str]| words.iter().any(|w| w.to_lowercase().starts_with(&typed));
        match kind {
            Kind::From => self
                .me_chip()
                .filter(|_| fits(&["me", &t!("mod-search-filters-me")]))
                .map(|chip| Row {
                    chip,
                    label: t!("mod-search-filters-me"),
                    detail: None,
                })
                .into_iter()
                .collect(),
            Kind::In => place
                .room
                .filter(|_| fits(&["this", &t!("w11-search-scope-room")]))
                .map(|id| Row {
                    chip: this_room(id),
                    label: t!("w11-search-scope-room"),
                    detail: None,
                })
                .into_iter()
                .collect(),
            Kind::Has => syntax::HAS
                .into_iter()
                .map(|kind| (kind, syntax::has_label(kind)))
                .filter(|(kind, label)| fits(&[syntax::has_word(*kind), label]))
                .map(|(kind, label)| Row {
                    chip: Chip::Has(kind),
                    label,
                    detail: None,
                })
                .collect(),
            Kind::Before | Kind::After => {
                let today = syntax::today(now_ms(), &local_zone());
                let chip = |when| match kind {
                    Kind::Before => Chip::Before(when),
                    _ => Chip::After(when),
                };
                let mut rows: Vec<Row> = syntax::preset_days(today)
                    .into_iter()
                    .filter(|(label, _)| fits(&[label]))
                    .map(|(label, day)| Row {
                        chip: chip(When::Day(day)),
                        label,
                        detail: Some(crate::widgets::time::format_day(day)),
                    })
                    .collect();
                if rows.is_empty()
                    && let Some(when) = syntax::parse_when(value, today)
                {
                    rows.push(Row {
                        chip: chip(when),
                        label: value.to_owned(),
                        detail: None,
                    });
                }
                rows
            }
        }
    }

    fn me_chip(&self) -> Option<Chip> {
        Some(Chip::From {
            id: self.me.clone()?,
            name: t!("mod-search-filters-me"),
        })
    }

    /// Asks the core for the people or the rooms named `value`.
    fn look_up(&mut self, kind: Kind, value: String, place: Place<'_>, runs: bool) -> SearchCmd {
        let request = RequestId::next();
        let only = match self
            .chips
            .iter()
            .filter(|c| matches!(c, Chip::In { .. }))
            .count()
        {
            0 => place.room.filter(|_| place.only).cloned(),
            // The people of the room chosen, or of every room when there are several.
            1 => self.chips.iter().find_map(|chip| match chip {
                Chip::In { id, .. } => Some(id.clone()),
                _ => None,
            }),
            _ => None,
        };
        self.lookup = Some(Lookup {
            request,
            kind,
            value: value.clone(),
            here: only.is_some(),
            runs,
        });
        SearchCmd::FindFilter {
            request,
            lookup: match kind {
                Kind::In => FilterLookup::Rooms,
                _ => FilterLookup::People,
            },
            text: FilterText(value),
            scope: only.map_or(SearchScope::AllRooms, SearchScope::Room),
        }
    }

    /// Reads a value that needs no lookup.
    fn read(&self, token: &Token, place: Place<'_>) -> Known {
        let value = token.value.as_str();
        let is = |words: &[&str]| {
            words
                .iter()
                .any(|w| w.to_lowercase() == value.to_lowercase())
        };
        let today = || syntax::today(now_ms(), &local_zone());
        let bad_date = || Known::Problem(Problem::Date(value.to_owned()));
        if value.is_empty() {
            return Known::Problem(Problem::NoValue(token.kind));
        }
        match token.kind {
            Kind::From if is(&["me", &t!("mod-search-filters-me")]) => {
                self.me_chip().map_or(Known::Name, Known::Chip)
            }
            Kind::From if is_id(value, '@') => Known::Chip(Chip::From {
                id: UserId::from(value),
                name: value.to_owned(),
            }),
            Kind::In if is(&["this", &t!("w11-search-scope-room")]) => match place.room {
                Some(id) => Known::Chip(this_room(id)),
                None => Known::Problem(Problem::NoOpenRoom),
            },
            Kind::From | Kind::In => Known::Name,
            Kind::Has => match syntax::parse_has(value) {
                Some(kind) => Known::Chip(Chip::Has(kind)),
                None => Known::Problem(Problem::Has(value.to_owned())),
            },
            Kind::Before => syntax::parse_when(value, today())
                .map_or_else(bad_date, |when| Known::Chip(Chip::Before(when))),
            Kind::After => syntax::parse_when(value, today())
                .map_or_else(bad_date, |when| Known::Chip(Chip::After(when))),
        }
    }

    /// Reads every filter typed in `text`, before a search. The ones read become chips and leave
    /// the text.
    pub fn resolve(&mut self, text: &mut String, place: Place<'_>) -> Next {
        self.stop();
        if !self.enabled {
            return Next::Run;
        }
        while let Some(token) = syntax::tokens(text).into_iter().next() {
            match self.read(&token, place) {
                Known::Chip(chip) => {
                    self.add(chip);
                    *text = syntax::without(text, &token.range);
                }
                Known::Problem(problem) => {
                    self.problem = Some(problem);
                    return Next::Stop;
                }
                Known::Name => {
                    return Next::Wait(self.look_up(token.kind, token.value, place, true));
                }
            }
        }
        let filters = self.to_api();
        if let (Some(after), Some(before)) = (filters.after_ms, filters.before_ms)
            && after >= before
        {
            self.problem = Some(Problem::EmptyRange);
            return Next::Stop;
        }
        Next::Run
    }

    /// The core answered a lookup. Returns whether the search can go on: call
    /// [`Self::resolve`] again.
    pub fn on_matches(
        &mut self,
        request: RequestId,
        matches: &[FilterMatch],
        more: bool,
        text: &mut String,
        place: Place<'_>,
    ) -> bool {
        let Some(lookup) = self.lookup.take_if(|lookup| lookup.request == request) else {
            return false;
        };
        let rows: Vec<Row> = matches.iter().map(row_of).collect();
        if !lookup.runs {
            let mut known = self.known_rows(lookup.kind, &lookup.value, place);
            known.extend(rows);
            if let Some(menu) = &mut self.menu {
                menu.rows = known;
                menu.selected = 0;
                menu.moved = false;
                menu.more = more;
                menu.loading = false;
            }
            return false;
        }
        let mut exact = matches.iter().filter(|found| found.exact);
        let only = match (exact.next(), exact.next()) {
            (Some(one), None) => Some(one),
            (None, _) if matches.len() == 1 => matches.first(),
            _ => None,
        };
        if let Some(found) = only {
            self.add(row_of(found).chip);
            take_token(text, lookup.kind);
            return true;
        }
        if rows.is_empty() {
            self.problem = Some(match lookup.kind {
                Kind::In => Problem::Room(lookup.value),
                _ => Problem::Person {
                    name: lookup.value,
                    here: lookup.here,
                },
            });
            return false;
        }
        self.menu = Some(Menu {
            kind: lookup.kind,
            value: lookup.value,
            rows,
            selected: 0,
            moved: false,
            more,
            asked: true,
            loading: false,
        });
        false
    }

    /// A lookup failed. Returns whether it was the one awaited.
    pub fn on_error(&mut self, request: RequestId) -> bool {
        let Some(lookup) = self.lookup.take_if(|lookup| lookup.request == request) else {
            return false;
        };
        if lookup.runs {
            self.problem = Some(Problem::Lookup);
        } else {
            self.menu = None;
        }
        true
    }

    /// The row Enter picks: the one the arrows chose, or the first one, unless the text is already
    /// a whole value (`@ann:example.org` is not the start of another id).
    pub fn row_for_enter(&self, text: &str, place: Place<'_>) -> Option<usize> {
        let menu = self.menu.as_ref().filter(|menu| !menu.loading)?;
        if menu.rows.is_empty() {
            return None;
        }
        if menu.moved || menu.asked {
            return Some(menu.selected);
        }
        let token = syntax::tokens(text).pop()?;
        let whole = matches!(self.read(&token, place), Known::Chip(_));
        (!whole).then_some(menu.selected)
    }

    /// Adds the filter of the suggestion `index`, and takes its text out. Returns whether there was
    /// one.
    pub fn pick(&mut self, index: usize, text: &mut String) -> bool {
        let Some(menu) = &self.menu else {
            return false;
        };
        let Some(row) = menu.rows.get(index) else {
            return false;
        };
        let (kind, chip, asked) = (menu.kind, row.chip.clone(), menu.asked);
        if asked {
            take_token(text, kind);
        } else if let Some(token) = syntax::tokens(text).pop().filter(|t| t.kind == kind) {
            *text = syntax::without(text, &token.range);
        }
        self.add(chip);
        self.stop();
        true
    }

    /// Moves the choice of the suggestions, around the ends.
    pub fn step(&mut self, down: bool) {
        let Some(menu) = &mut self.menu else { return };
        let count = menu.rows.len();
        if count == 0 {
            return;
        }
        menu.selected = (menu.selected + if down { 1 } else { count - 1 }) % count;
        menu.moved = true;
    }

    /// Closes the suggestions. Returns whether they were open.
    pub fn close_menu(&mut self) -> bool {
        self.lookup.take_if(|lookup| !lookup.runs);
        self.menu.take().is_some()
    }

    /// Takes the chip `index` away. Returns whether there was one.
    pub fn remove(&mut self, index: usize) -> bool {
        let known = index < self.chips.len();
        if known {
            self.chips.remove(index);
            self.stop();
        }
        known
    }

    /// Starts typing `kind`, at the end of `text`. An operator still without its value is replaced.
    pub fn start(&mut self, kind: Kind, text: &mut String, place: Place<'_>) -> Option<SearchCmd> {
        if let Some(token) = syntax::tokens(text).pop().filter(|t| t.value.is_empty()) {
            *text = syntax::without(text, &token.range);
        }
        if !text.is_empty() && !text.ends_with(char::is_whitespace) {
            text.push(' ');
        }
        text.push_str(kind.typed());
        self.stop();
        self.typed(text, place)
    }

    /// Adds a chip. A second date of the same side replaces the first, a repeated chip is dropped.
    fn add(&mut self, chip: Chip) {
        match &chip {
            Chip::Before(_) => self.chips.retain(|c| !matches!(c, Chip::Before(_))),
            Chip::After(_) => self.chips.retain(|c| !matches!(c, Chip::After(_))),
            Chip::From { id, .. } => self
                .chips
                .retain(|c| !matches!(c, Chip::From { id: known, .. } if known == id)),
            Chip::In { id, .. } => self
                .chips
                .retain(|c| !matches!(c, Chip::In { id: known, .. } if known == id)),
            Chip::Has(kind) => self.chips.retain(|c| *c != Chip::Has(*kind)),
        }
        self.chips.push(chip);
    }
}

/// What a typed value is, before any lookup.
enum Known {
    Chip(Chip),
    Problem(Problem),
    /// A name: the core knows who or what it is.
    Name,
}

/// Whether `value` is a whole Matrix id: the sigil, a name, a colon and a server.
fn is_id(value: &str, sigil: char) -> bool {
    value
        .strip_prefix(sigil)
        .and_then(|rest| rest.split_once(':'))
        .is_some_and(|(name, server)| !name.is_empty() && !server.is_empty())
}

fn this_room(id: &RoomId) -> Chip {
    Chip::In {
        id: id.clone(),
        name: t!("w11-search-scope-room"),
    }
}

fn row_of(found: &FilterMatch) -> Row {
    let name = found.name.clone();
    Row {
        label: name.clone(),
        detail: found.detail.clone(),
        chip: match &found.target {
            FilterTarget::Person(id) => Chip::From {
                id: id.clone(),
                name,
            },
            FilterTarget::Room(id) => Chip::In {
                id: id.clone(),
                name,
            },
        },
    }
}

/// Takes the first operator `kind` out of `text`: [`Filters::resolve`] reads them in order.
fn take_token(text: &mut String, kind: Kind) {
    if let Some(token) = syntax::tokens(text).into_iter().find(|t| t.kind == kind) {
        *text = syntax::without(text, &token.range);
    }
}
