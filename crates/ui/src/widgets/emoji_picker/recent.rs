//! Recently used emoji (W5.9): the glyphs the user picked, most recent first, at most [`CAP`].
//! The picker's first tab shows them.
//!
//! Persistence belongs to the caller (the settings of W6): it stores the list as strings and
//! gives it back to [`load`], which keeps only the glyphs the catalogue knows.

use super::data;

/// Most glyphs kept.
pub const CAP: usize = 36;

/// The stored glyphs, checked: known emoji only (skin variants included), no repeats, at most
/// [`CAP`], in the stored order.
pub fn load(stored: &[String]) -> Vec<String> {
    let mut recent: Vec<String> = Vec::new();
    for glyph in stored {
        if recent.len() >= CAP {
            break;
        }
        let Some((_, canonical)) = data::lookup(glyph) else {
            continue;
        };
        if !recent.iter().any(|kept| kept.as_str() == canonical) {
            recent.push(canonical.to_owned());
        }
    }
    recent
}

/// Puts `glyph` first. A glyph already in the list moves to the front; the list stays at most
/// [`CAP`] long. An unknown glyph is left out.
pub fn push(recent: &mut Vec<String>, glyph: &str) {
    let Some((_, canonical)) = data::lookup(glyph) else {
        return;
    };
    recent.retain(|kept| kept.as_str() != canonical);
    recent.insert(0, canonical.to_owned());
    recent.truncate(CAP);
}

#[cfg(test)]
mod tests {
    use super::*;

    const WAVING_HAND: &str = "\u{1F44B}";
    const JOY: &str = "\u{1F602}";

    fn owned(glyphs: &[&str]) -> Vec<String> {
        glyphs.iter().map(|glyph| (*glyph).to_owned()).collect()
    }

    #[test]
    fn load_drops_unknown_text_and_repeats() {
        let stored = owned(&[WAVING_HAND, "not an emoji", JOY, WAVING_HAND]);
        assert_eq!(load(&stored), owned(&[WAVING_HAND, JOY]));
    }

    #[test]
    fn load_keeps_skin_variants() {
        let stored = owned(&["\u{1F44B}\u{1F3FD}"]);
        assert_eq!(load(&stored), stored);
    }

    #[test]
    fn load_caps_the_list() {
        let stored: Vec<String> = data::group(data::Group::SmileysEmotion)
            .take(CAP + 10)
            .map(|entry| entry.glyph.clone())
            .collect();
        assert_eq!(load(&stored).len(), CAP);
    }

    #[test]
    fn push_puts_the_glyph_first() {
        let mut recent = owned(&[JOY]);
        push(&mut recent, WAVING_HAND);
        assert_eq!(recent, owned(&[WAVING_HAND, JOY]));
    }

    #[test]
    fn push_moves_a_repeat_to_the_front() {
        let mut recent = owned(&[WAVING_HAND, JOY]);
        push(&mut recent, JOY);
        assert_eq!(recent, owned(&[JOY, WAVING_HAND]));
    }

    #[test]
    fn push_caps_the_list_and_ignores_unknown_glyphs() {
        let mut recent: Vec<String> = Vec::new();
        for entry in data::group(data::Group::FoodDrink).take(CAP + 5) {
            push(&mut recent, &entry.glyph);
        }
        assert_eq!(recent.len(), CAP);
        let before = recent.clone();
        push(&mut recent, "not an emoji");
        assert_eq!(recent, before);
    }
}
