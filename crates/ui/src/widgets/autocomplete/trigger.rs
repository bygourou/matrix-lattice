//! Trigger detection of the autocomplete popup (W5 5.8): which completion is being typed around the
//! caret, and what the user has typed after its trigger character.
//!
//! The token is the run of non-whitespace text that ends at the caret, followed by the word
//! characters (letters, digits and `_`) after the caret. It is a trigger when it starts with:
//! - `@`: a user, the query is what is typed before the caret (any text, possibly empty);
//! - `#`: a room, the same;
//! - `:`: an emoji, the query is letters, digits, `_`, `+` and `-`, at least two characters (so
//!   `:D` is not a trigger). A complete `:wave:` is not one either. A closing `:` right after the
//!   caret is part of the token, so that accepting it leaves no stray colon;
//! - `/`: a command, only at the very start of the text, and the query is word characters
//!   (possibly empty).
//!
//! This follows element-web's rules (`\B@\S*`, `\B#\S*`, `(?:^|\s):[+-\w]*:?$` and `^\/\w*`), with
//! two differences: a trigger must start a token (after whitespace or at the start of the text),
//! so `a@b` is not one, and `@` and `#` may also follow an opening parenthesis (`(@al`).
//!
//! The completion replaces the whole token ([`Trigger::range`]), not only the part before the
//! caret: `hi @a|lice` accepted with `@alice:example.org` gives `hi @alice:example.org `.

use std::ops::Range;

/// The kind of completion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `@`: a user.
    User,
    /// `#`: a room.
    Room,
    /// `:`: an emoji.
    Emoji,
    /// `/`: a command.
    Command,
}

/// A completion being typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trigger {
    /// What is completed.
    pub kind: Kind,
    /// The bytes of the text the completion replaces: from the trigger character to the end of
    /// the token (see the module documentation).
    pub range: Range<usize>,
    /// The text of `range` when the trigger was detected. [`super::apply`] checks it still is in
    /// the composer before it replaces it.
    pub text: String,
    /// The text after the trigger character, up to the caret.
    pub query: String,
}

/// The trigger the caret is in, for `text` with the caret at byte `caret`. `None` when the caret
/// is not in a trigger, or when `caret` is not a character boundary inside the text.
pub fn detect(text: &str, caret: usize) -> Option<Trigger> {
    let before = text.get(..caret)?;
    let after = text.get(caret..)?;
    let start = before
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_whitespace())
        .map_or(0, |(at, c)| at + c.len_utf8());
    let token = &before[start..];
    // A user or a room may follow an opening parenthesis: the trigger is then after it.
    let lead = match token.strip_prefix('(') {
        Some(rest) if rest.starts_with(['@', '#']) => '('.len_utf8(),
        _ => 0,
    };
    let body = &token[lead..];
    let (kind, query) = match body.chars().next()? {
        '@' => (Kind::User, &body[1..]),
        '#' => (Kind::Room, &body[1..]),
        ':' if lead == 0 => {
            let query = &body[1..];
            if !is_emoji_query(query) {
                return None;
            }
            (Kind::Emoji, query)
        }
        '/' if start == 0 => {
            let query = &body[1..];
            if !query.chars().all(is_word) {
                return None;
            }
            (Kind::Command, query)
        }
        _ => return None,
    };

    let mut end = caret + after.find(|c| !is_word(c)).unwrap_or(after.len());
    if kind == Kind::Emoji && text.get(end..).is_some_and(|rest| rest.starts_with(':')) {
        end += 1;
    }
    let range = start + lead..end;
    Some(Trigger {
        kind,
        text: text.get(range.clone())?.to_owned(),
        range,
        query: query.to_owned(),
    })
}

/// Whether `c` is part of a word: a letter, a digit or `_`.
fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Whether `query` (the text after a `:`) can be an emoji shortcode: two or more characters, all
/// word characters, `+` or `-`.
fn is_emoji_query(query: &str) -> bool {
    query.chars().count() >= 2 && query.chars().all(|c| is_word(c) || matches!(c, '+' | '-'))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the tests compare: the kind, the range and the query of a trigger.
    type Found = (Kind, Range<usize>, String);

    fn found(text: &str, caret: usize) -> Option<Found> {
        detect(text, caret).map(|trigger| (trigger.kind, trigger.range, trigger.query))
    }

    /// The trigger at the end of `text`.
    fn at_end(text: &str) -> Option<Found> {
        found(text, text.len())
    }

    fn hit(kind: Kind, range: Range<usize>, query: &str) -> Option<Found> {
        Some((kind, range, query.to_owned()))
    }

    #[test]
    fn at_starts_a_user_query() {
        assert_eq!(at_end("@al"), hit(Kind::User, 0..3, "al"));
        assert_eq!(at_end("hi @al"), hit(Kind::User, 3..6, "al"));
    }

    #[test]
    fn a_bare_at_is_a_user_query_with_nothing_typed() {
        assert_eq!(at_end("@"), hit(Kind::User, 0..1, ""));
        assert_eq!(at_end("hi @"), hit(Kind::User, 3..4, ""));
    }

    #[test]
    fn a_user_query_may_hold_a_full_id() {
        assert_eq!(
            at_end("@alice:example.org"),
            hit(Kind::User, 0..18, "alice:example.org")
        );
    }

    #[test]
    fn hash_starts_a_room_query() {
        assert_eq!(at_end("#gen"), hit(Kind::Room, 0..4, "gen"));
        assert_eq!(at_end("see #"), hit(Kind::Room, 4..5, ""));
    }

    #[test]
    fn colon_starts_an_emoji_query() {
        assert_eq!(at_end(":th"), hit(Kind::Emoji, 0..3, "th"));
        assert_eq!(at_end("ok :wave"), hit(Kind::Emoji, 3..8, "wave"));
    }

    #[test]
    fn a_complete_emoji_is_not_a_trigger() {
        assert_eq!(at_end(":wave:"), None);
        assert_eq!(at_end("ok :wave: "), None);
    }

    #[test]
    fn emoji_queries_allow_plus_minus_and_underscore() {
        assert_eq!(at_end(":+1"), hit(Kind::Emoji, 0..3, "+1"));
        assert_eq!(at_end(":thumbs_up"), hit(Kind::Emoji, 0..10, "thumbs_up"));
        assert_eq!(at_end(":a-b"), hit(Kind::Emoji, 0..4, "a-b"));
    }

    #[test]
    fn an_emoji_query_needs_two_characters() {
        assert_eq!(at_end(":a"), None);
        assert_eq!(at_end(":D"), None);
        assert_eq!(at_end("ok :D"), None);
        assert_eq!(at_end(":éa"), hit(Kind::Emoji, 0..4, "éa"));
    }

    #[test]
    fn a_lone_colon_or_a_smiley_is_not_a_trigger() {
        assert_eq!(at_end(":"), None);
        assert_eq!(at_end("hi :"), None);
        assert_eq!(at_end(":)"), None);
        assert_eq!(at_end(":::"), None);
    }

    #[test]
    fn a_double_closing_colon_is_not_a_trigger() {
        assert_eq!(at_end(":wave::"), None);
    }

    #[test]
    fn a_colon_inside_a_word_is_not_a_trigger() {
        assert_eq!(at_end("12:30"), None);
        assert_eq!(at_end("https://example.org"), None);
    }

    #[test]
    fn a_trigger_must_start_a_token() {
        assert_eq!(at_end("a@b"), None);
        assert_eq!(at_end("a#b"), None);
        assert_eq!(at_end("((@al"), None);
        assert_eq!(at_end("(:wave"), None);
    }

    #[test]
    fn an_opening_parenthesis_may_precede_a_user_or_a_room() {
        assert_eq!(at_end("(@al"), hit(Kind::User, 1..4, "al"));
        assert_eq!(at_end("hi (#gen"), hit(Kind::Room, 4..8, "gen"));
    }

    #[test]
    fn a_slash_is_a_command_only_at_the_start() {
        assert_eq!(at_end("/"), hit(Kind::Command, 0..1, ""));
        assert_eq!(at_end("/sh"), hit(Kind::Command, 0..3, "sh"));
        assert_eq!(at_end("hi /sh"), None);
    }

    #[test]
    fn a_command_ends_at_the_first_space() {
        assert_eq!(at_end("/shrug hi"), None);
        assert_eq!(at_end("/shrug "), None);
    }

    #[test]
    fn a_command_query_is_word_characters_only() {
        assert_eq!(at_end("/a-b"), None);
        assert_eq!(at_end("/a_b"), hit(Kind::Command, 0..4, "a_b"));
    }

    #[test]
    fn a_command_after_a_line_break_is_not_one() {
        assert_eq!(at_end("hello\n/sh"), None);
    }

    #[test]
    fn a_trigger_on_a_second_line_is_found() {
        assert_eq!(at_end("one\n@al"), hit(Kind::User, 4..7, "al"));
    }

    #[test]
    fn whitespace_ends_the_token_before_the_caret() {
        assert_eq!(at_end("@al "), None);
        assert_eq!(at_end("@al\tb"), None);
    }

    #[test]
    fn the_caret_in_the_middle_of_a_token_uses_the_text_before_it_for_the_query() {
        let text = "hi @alice";
        assert_eq!(found(text, 5), hit(Kind::User, 3..9, "a"));
        // Right after the space, the token is empty: no trigger yet.
        assert_eq!(found(text, 3), None);
    }

    #[test]
    fn the_range_covers_the_word_after_the_caret() {
        // `hi @a|lice`: the whole word is replaced when the choice is applied.
        let trigger = detect("hi @alice", 5).expect("a trigger");
        assert_eq!(trigger.range, 3..9);
        assert_eq!(trigger.text, "@alice");
    }

    #[test]
    fn the_range_stops_at_a_symbol_after_the_caret() {
        let trigger = detect("@alice.x y", 3).expect("a trigger");
        assert_eq!(trigger.range, 0..6);
        assert_eq!(trigger.text, "@alice");
    }

    #[test]
    fn a_cjk_letter_after_the_caret_is_part_of_the_word() {
        let trigger = detect("@a字 x", 2).expect("a trigger");
        assert_eq!(trigger.text, "@a字");
        assert_eq!(trigger.range, 0..5);
    }

    #[test]
    fn an_emoji_after_the_caret_is_not_part_of_the_word() {
        let trigger = detect("@a😀 x", 2).expect("a trigger");
        assert_eq!(trigger.text, "@a");
        assert_eq!(trigger.range, 0..2);
    }

    #[test]
    fn a_closing_colon_after_an_emoji_caret_is_part_of_the_token() {
        let trigger = detect(":wave:x", 3).expect("a trigger");
        assert_eq!(trigger.text, ":wave:");
        assert_eq!(trigger.range, 0..6);
        assert_eq!(trigger.query, "wa");
    }

    #[test]
    fn a_space_after_an_emoji_caret_ends_the_token() {
        let trigger = detect(":wa ve:", 3).expect("a trigger");
        assert_eq!(trigger.text, ":wa");
        assert_eq!(trigger.range, 0..3);
    }

    #[test]
    fn the_caret_before_a_trigger_finds_none() {
        assert_eq!(found("hi @al", 2), None);
    }

    #[test]
    fn a_caret_off_a_character_boundary_finds_none() {
        assert_eq!(found("é@a", 1), None);
    }

    #[test]
    fn a_caret_past_the_end_finds_none() {
        assert_eq!(found("@a", 5), None);
    }

    #[test]
    fn an_empty_text_finds_none() {
        assert_eq!(at_end(""), None);
        assert_eq!(found("", 0), None);
    }

    #[test]
    fn a_non_ascii_name_is_a_query() {
        assert_eq!(at_end("@José"), hit(Kind::User, 0..6, "José"));
    }

    #[test]
    fn the_range_starts_after_a_multibyte_whitespace() {
        // A no-break space is whitespace too: the token starts after it.
        let text = "a\u{a0}@b";
        assert_eq!(at_end(text), hit(Kind::User, 3..5, "b"));
    }
}
