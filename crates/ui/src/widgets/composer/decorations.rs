//! Decorations of the composer text (W5.6c): ranges that a source marks with a severity and a
//! stroke (solid, squiggly or chip). This module is the model only: no iced, no drawing. The view
//! turns severities into colours from the tokens, and the editor paints them (see `editor.rs`).
//!
//! Rules. A source owns its decorations; a set replaces all of them. A range is a byte range on
//! character boundaries, not empty, and inside the text. Ids are unique within a source. A source
//! holds at most [`CAP`] decorations. Tooltips are stored but not drawn yet: the composer has no
//! tooltip layer for marks.
//!
//! Edits. The composer does not tell the model what changed. [`change_between`] finds the one
//! changed region from the text before and after (common prefix and suffix), and [`map_range`]
//! moves a range across it. A range over deleted text is dropped, and typing at its edges does
//! not extend it. Inside a run of identical characters the change can be placed at any of the
//! equal positions; the result is still a valid range, but it may differ by one character.

use std::ops::Range;

/// Most decorations one source may hold.
pub const CAP: usize = 500;

/// How serious a decoration is. The colour comes from the tokens (see `view.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    Info,
}

/// How a decoration is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stroke {
    /// A straight line under the text.
    Solid,
    /// A zigzag line under the text.
    Squiggly,
    /// A filled rounded background behind the text, drawn under it, as a timeline pill is.
    Chip,
}

/// One decoration of a source.
#[derive(Debug, Clone, PartialEq)]
pub struct Decoration {
    pub id: u64,
    pub range: Range<usize>,
    pub severity: Severity,
    pub stroke: Stroke,
    /// The text of a tooltip. Stored for the app; not drawn yet.
    pub tooltip: Option<String>,
}

/// Why a set of decorations is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DecorationError {
    #[error("decoration {id} has an empty range")]
    Empty { id: u64 },
    #[error("decoration {id} is outside the text")]
    OutOfText { id: u64 },
    #[error("decoration {id} does not start or end on a character boundary")]
    NotOnCharBoundary { id: u64 },
    #[error("decoration id {id} is used twice")]
    DuplicateId { id: u64 },
    #[error("source {origin} sends {count} decorations, more than the cap of 500")]
    TooMany { origin: &'static str, count: usize },
}

/// The one region of the text that changed: `removed` bytes from `start` were replaced by
/// `inserted` bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Change {
    pub start: usize,
    pub removed: usize,
    pub inserted: usize,
}

/// The decorations of every source, in the order the sources first set them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Decorations {
    sources: Vec<(&'static str, Vec<Decoration>)>,
}

impl Decorations {
    /// Replaces the decorations of `source` with `items`, after checking them against `text`.
    /// An empty `items` clears the source. On error nothing changes.
    pub fn set(
        &mut self,
        source: &'static str,
        items: Vec<Decoration>,
        text: &str,
    ) -> Result<(), DecorationError> {
        if items.len() > CAP {
            return Err(DecorationError::TooMany {
                origin: source,
                count: items.len(),
            });
        }
        validate(&items, text)?;
        if items.is_empty() {
            self.clear(source);
            return Ok(());
        }
        match self.sources.iter_mut().find(|(name, _)| *name == source) {
            Some((_, held)) => *held = items,
            None => self.sources.push((source, items)),
        }
        Ok(())
    }

    /// Removes every decoration of `source`.
    pub fn clear(&mut self, source: &'static str) {
        self.sources.retain(|(name, _)| *name != source);
    }

    /// Whether no source holds a decoration.
    pub fn is_empty(&self) -> bool {
        self.sources.iter().all(|(_, held)| held.is_empty())
    }

    /// The decorations of `source`, in the order they were set.
    pub fn of(&self, source: &str) -> &[Decoration] {
        self.sources
            .iter()
            .find(|(name, _)| *name == source)
            .map_or(&[], |(_, held)| held.as_slice())
    }

    /// Every decoration, with its source.
    pub fn iter(&self) -> impl Iterator<Item = (&'static str, &Decoration)> {
        self.sources
            .iter()
            .flat_map(|(source, held)| held.iter().map(move |item| (*source, item)))
    }

    /// Moves every decoration across `change`, dropping those that no longer cover text.
    pub fn remap(&mut self, change: Change) {
        for (_, held) in &mut self.sources {
            held.retain_mut(|item| match map_range(item.range.clone(), change) {
                Some(range) => {
                    item.range = range;
                    true
                }
                None => false,
            });
        }
        self.sources.retain(|(_, held)| !held.is_empty());
    }
}

/// Checks `items` against `text`: ranges and ids. The cap is checked by [`Decorations::set`].
pub fn validate(items: &[Decoration], text: &str) -> Result<(), DecorationError> {
    let mut ids: Vec<u64> = Vec::with_capacity(items.len());
    for item in items {
        let Range { start, end } = item.range.clone();
        if start >= end {
            return Err(DecorationError::Empty { id: item.id });
        }
        if end > text.len() {
            return Err(DecorationError::OutOfText { id: item.id });
        }
        if !text.is_char_boundary(start) || !text.is_char_boundary(end) {
            return Err(DecorationError::NotOnCharBoundary { id: item.id });
        }
        if ids.contains(&item.id) {
            return Err(DecorationError::DuplicateId { id: item.id });
        }
        ids.push(item.id);
    }
    Ok(())
}

/// The one changed region between `old` and `new`: the common prefix and the common suffix are
/// kept, and the rest is the change.
pub fn change_between(old: &str, new: &str) -> Change {
    let (a, b) = (old.as_bytes(), new.as_bytes());

    let mut prefix = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    while !(old.is_char_boundary(prefix) && new.is_char_boundary(prefix)) {
        prefix -= 1;
    }

    let room = a.len().min(b.len()) - prefix;
    let mut suffix = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take(room)
        .take_while(|(x, y)| x == y)
        .count();
    while suffix > 0
        && !(old.is_char_boundary(a.len() - suffix) && new.is_char_boundary(b.len() - suffix))
    {
        suffix -= 1;
    }

    Change {
        start: prefix,
        removed: a.len() - prefix - suffix,
        inserted: b.len() - prefix - suffix,
    }
}

/// Where a range goes after `change`, or `None` when no text is left under it.
pub fn map_range(range: Range<usize>, change: Change) -> Option<Range<usize>> {
    let old_end = change.start + change.removed;
    let shift = |p: usize| p - change.removed + change.inserted;

    // A start inside the replaced text moves after the new text; an end inside it moves
    // before the new text. A start at the change itself moves with the text that follows it,
    // so typing right before a range does not extend it.
    let start = if range.start < change.start {
        range.start
    } else if range.start >= old_end {
        shift(range.start)
    } else {
        change.start + change.inserted
    };
    let end = if range.end <= change.start {
        range.end
    } else if range.end >= old_end {
        shift(range.end)
    } else {
        change.start
    };

    (start < end).then_some(start..end)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: u64, range: Range<usize>) -> Decoration {
        Decoration {
            id,
            range,
            severity: Severity::Error,
            stroke: Stroke::Squiggly,
            tooltip: None,
        }
    }

    #[test]
    fn a_valid_set_is_stored_per_source() {
        let mut store = Decorations::default();
        store
            .set("spell", vec![item(1, 0..2), item(2, 3..4)], "abcdef")
            .expect("valid");
        assert_eq!(store.of("spell").len(), 2);
        assert!(store.of("other").is_empty());
        assert_eq!(store.of("spell")[1].range, 3..4);
    }

    #[test]
    fn a_set_replaces_the_previous_decorations_of_its_source_only() {
        let mut store = Decorations::default();
        store.set("a", vec![item(1, 0..1)], "xyz").expect("valid");
        store.set("b", vec![item(1, 1..2)], "xyz").expect("valid");
        store.set("a", vec![item(9, 2..3)], "xyz").expect("valid");
        assert_eq!(store.of("a").len(), 1);
        assert_eq!(store.of("a")[0].id, 9);
        assert_eq!(store.of("b").len(), 1);
    }

    #[test]
    fn an_empty_set_clears_the_source() {
        let mut store = Decorations::default();
        store.set("a", vec![item(1, 0..1)], "x").expect("valid");
        store.set("a", Vec::new(), "x").expect("valid");
        assert!(store.is_empty());
    }

    #[test]
    fn empty_ranges_are_refused() {
        assert_eq!(
            validate(&[item(4, 2..2)], "abc"),
            Err(DecorationError::Empty { id: 4 })
        );
    }

    #[test]
    fn ranges_outside_the_text_are_refused() {
        assert_eq!(
            validate(&[item(4, 1..9)], "abc"),
            Err(DecorationError::OutOfText { id: 4 })
        );
    }

    #[test]
    fn ranges_inside_a_character_are_refused() {
        // "é" is two bytes: 0..1 splits it.
        assert_eq!(
            validate(&[item(5, 0..1)], "é"),
            Err(DecorationError::NotOnCharBoundary { id: 5 })
        );
        assert!(validate(&[item(5, 0..2)], "é").is_ok());
    }

    #[test]
    fn repeated_ids_in_one_set_are_refused() {
        assert_eq!(
            validate(&[item(1, 0..1), item(1, 1..2)], "abc"),
            Err(DecorationError::DuplicateId { id: 1 })
        );
    }

    #[test]
    fn a_source_is_capped_at_the_limit() {
        let text = "a".repeat(CAP + 1);
        let at_cap: Vec<Decoration> = (0..CAP as u64)
            .map(|id| item(id, id as usize..id as usize + 1))
            .collect();
        let mut store = Decorations::default();
        assert!(store.set("spell", at_cap.clone(), &text).is_ok());

        let mut over = at_cap;
        over.push(item(CAP as u64, CAP..CAP + 1));
        assert_eq!(
            store.set("spell", over, &text),
            Err(DecorationError::TooMany {
                origin: "spell",
                count: CAP + 1
            })
        );
        assert_eq!(store.of("spell").len(), CAP);
    }

    #[test]
    fn the_cap_is_per_source() {
        let text = "a".repeat(CAP + 1);
        let full: Vec<Decoration> = (0..CAP as u64)
            .map(|id| item(id, id as usize..id as usize + 1))
            .collect();
        let mut store = Decorations::default();
        store.set("spell", full.clone(), &text).expect("valid");
        store.set("links", full, &text).expect("valid");
        assert_eq!(store.iter().count(), 2 * CAP);
    }

    #[test]
    fn a_refused_set_leaves_the_store_unchanged() {
        let mut store = Decorations::default();
        store.set("a", vec![item(1, 0..1)], "abc").expect("valid");
        let before = store.clone();
        assert!(store.set("a", vec![item(2, 5..6)], "abc").is_err());
        assert_eq!(store, before);
    }

    #[test]
    fn change_between_finds_an_insertion() {
        assert_eq!(
            change_between("hello", "hello world"),
            Change {
                start: 5,
                removed: 0,
                inserted: 6
            }
        );
    }

    #[test]
    fn change_between_finds_a_deletion() {
        assert_eq!(
            change_between("abcdef", "abef"),
            Change {
                start: 2,
                removed: 2,
                inserted: 0
            }
        );
    }

    #[test]
    fn change_between_finds_a_replacement_and_no_change() {
        assert_eq!(
            change_between("one two", "one 2"),
            Change {
                start: 4,
                removed: 3,
                inserted: 1
            }
        );
        assert_eq!(
            change_between("same", "same"),
            Change {
                start: 4,
                removed: 0,
                inserted: 0
            }
        );
    }

    #[test]
    fn change_between_stays_on_character_boundaries() {
        // "é" and "è" share their first byte.
        let change = change_between("é", "è");
        assert_eq!(change.start, 0);
        assert!("é".is_char_boundary(change.start));
        assert!("è".is_char_boundary(change.start + change.inserted));
    }

    #[test]
    fn a_range_before_the_change_does_not_move() {
        let change = Change {
            start: 5,
            removed: 0,
            inserted: 3,
        };
        assert_eq!(map_range(0..4, change), Some(0..4));
        assert_eq!(map_range(0..5, change), Some(0..5));
    }

    #[test]
    fn a_range_after_the_change_moves_by_the_difference() {
        let change = Change {
            start: 1,
            removed: 2,
            inserted: 5,
        };
        assert_eq!(map_range(6..8, change), Some(9..11));
    }

    #[test]
    fn typing_right_before_or_after_a_range_does_not_extend_it() {
        let insertion_at_start = Change {
            start: 3,
            removed: 0,
            inserted: 2,
        };
        assert_eq!(map_range(3..6, insertion_at_start), Some(5..8));
        let insertion_at_end = Change {
            start: 6,
            removed: 0,
            inserted: 2,
        };
        assert_eq!(map_range(3..6, insertion_at_end), Some(3..6));
    }

    #[test]
    fn a_range_whose_text_is_deleted_is_dropped() {
        let change = Change {
            start: 2,
            removed: 4,
            inserted: 0,
        };
        assert_eq!(map_range(3..5, change), None);
    }

    #[test]
    fn a_range_that_partly_covers_a_replacement_keeps_the_rest() {
        let change = Change {
            start: 2,
            removed: 3,
            inserted: 1,
        };
        assert_eq!(map_range(0..4, change), Some(0..2));
        // Old bytes 5..8 are the text after the replaced 2..5: they now sit at 3..6.
        assert_eq!(map_range(4..8, change), Some(3..6));
    }

    #[test]
    fn remap_moves_every_source_and_drops_the_dead_ones() {
        let mut store = Decorations::default();
        store
            .set("a", vec![item(1, 0..2), item(2, 4..6)], "abcdefgh")
            .expect("valid");
        store
            .set("b", vec![item(7, 2..3)], "abcdefgh")
            .expect("valid");
        store.remap(Change {
            start: 2,
            removed: 1,
            inserted: 0,
        });
        assert_eq!(store.of("a")[0].range, 0..2);
        assert_eq!(store.of("a")[1].range, 3..5);
        assert!(store.of("b").is_empty());
        assert_eq!(store.iter().count(), 2);
    }
}
