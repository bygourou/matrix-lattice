//! The text the composer sends, changed on its way out (the Clean URLs mod, W10 6.4; lives here because the composer folder is W6's): the tracking
//! parameters of the links are removed. Pure text work: every byte outside the removed parameters
//! stays as typed. The text replacement rules (W10 6.10) are compiled here too: `compile` turns the
//! rules of the account into [`CompiledRule`]s, and `replace` applies them outside code.
//!
//! Anchors: `^` and `$` in a rule match at the start and at the end of each non-code part of the
//! text, not of the whole message. Code is protected in every format, Plain included: a backtick run
//! is never rewritten (see `segments`).

use std::fmt;

use lattice_core::api::extras::TextRule;
use regex::{Regex, RegexBuilder};

/// The size cap of a compiled regular expression, for its program and for its lazy DFA.
const REGEX_LIMIT: usize = 1 << 20;
/// The longest text the replacement returns, code included; a longer result leaves the text
/// unchanged.
pub const MAX_OUTPUT_BYTES: usize = 64 * 1024;
/// The text a regular expression is run on to find an empty match: a word boundary, a line break
/// and a non-word character, where `\b`, `^`, `$` and `x*` all match.
const EMPTY_PROBE: &str = "a b\n_c";

/// Why a rule cannot be used. The UI shows its own localized text for each reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleError {
    /// The pattern is empty.
    Empty,
    /// The pattern matches an empty text: it would insert the replacement everywhere.
    EmptyMatch,
    /// The expression is too large for the size caps.
    TooBig,
    /// The expression is not a valid regular expression.
    Syntax,
}

/// A text replacement rule ready to apply: its pattern is compiled.
#[derive(Clone)]
pub struct CompiledRule {
    matcher: Matcher,
    /// The length of the pattern, in characters (for `Debug` only).
    pattern_len: usize,
    replacement: String,
}

/// Its `Debug` prints the lengths and the kind only, never the texts the user wrote.
impl fmt::Debug for CompiledRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CompiledRule")
            .field("regex", &matches!(self.matcher, Matcher::Regex(_)))
            .field("pattern_len", &self.pattern_len)
            .field("replacement_len", &self.replacement.chars().count())
            .finish()
    }
}

/// How a rule finds its matches.
#[derive(Clone)]
enum Matcher {
    /// The text as typed, every occurrence.
    Plain(String),
    /// A regular expression; `$1` in the replacement is its group.
    Regex(Regex),
}

impl CompiledRule {
    /// `text` with every match replaced.
    fn apply(&self, text: &str) -> String {
        match &self.matcher {
            Matcher::Plain(pattern) => text.replace(pattern.as_str(), &self.replacement),
            Matcher::Regex(regex) => regex
                .replace_all(text, self.replacement.as_str())
                .into_owned(),
        }
    }
}

/// The enabled rules of `rules`, compiled in list order, and the rules that cannot be used: each
/// with its ID and the reason. A pattern that is empty, a regular expression that does not compile
/// or that matches an empty text is reported and left out. Disabled rules are neither kept nor
/// reported.
pub fn compile(rules: &[TextRule]) -> (Vec<CompiledRule>, Vec<(u64, RuleError)>) {
    let mut compiled = Vec::new();
    let mut failed = Vec::new();
    for rule in rules.iter().filter(|rule| rule.enabled) {
        let replacement = rule.replacement.0.clone();
        let pattern_len = rule.pattern.0.chars().count();
        if !rule.regex {
            if rule.pattern.0.is_empty() {
                failed.push((rule.id, RuleError::Empty));
                continue;
            }
            compiled.push(CompiledRule {
                matcher: Matcher::Plain(rule.pattern.0.clone()),
                pattern_len,
                replacement,
            });
            continue;
        }
        match regex_of(&rule.pattern.0) {
            Ok(regex) => compiled.push(CompiledRule {
                matcher: Matcher::Regex(regex),
                pattern_len,
                replacement,
            }),
            Err(reason) => failed.push((rule.id, reason)),
        }
    }
    (compiled, failed)
}

/// The regular expression of a pattern, within the size caps. A pattern that matches an empty text
/// is refused: it would insert the replacement everywhere. The probe finds the empty matches of
/// `\b`, `^`, `$` and of `x*`-like patterns, which the empty text alone does not show.
fn regex_of(pattern: &str) -> Result<Regex, RuleError> {
    if pattern.is_empty() {
        return Err(RuleError::Empty);
    }
    let regex = RegexBuilder::new(pattern)
        .size_limit(REGEX_LIMIT)
        .dfa_size_limit(REGEX_LIMIT)
        .build()
        .map_err(|err| match err {
            regex::Error::CompiledTooBig(_) => RuleError::TooBig,
            _ => RuleError::Syntax,
        })?;
    if regex.is_match("") || regex.find_iter(EMPTY_PROBE).any(|found| found.is_empty()) {
        return Err(RuleError::EmptyMatch);
    }
    Ok(regex)
}

/// The reason a pattern cannot be used as a regular expression, `None` when it can. The settings
/// form checks the pattern with it before the rule is sent.
pub fn check_pattern(pattern: &str) -> Option<RuleError> {
    regex_of(pattern).err()
}

/// `text` with the rules applied in order, each to the result of the previous one. The code (fenced
/// blocks and inline spans, see `segments`) is left as typed, in every format. When the result would
/// be longer than 64 KiB, code included, the text comes back unchanged.
pub fn replace(text: &str, rules: &[CompiledRule]) -> String {
    if rules.is_empty() {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    for (code, part) in segments(text) {
        if code {
            out.push_str(part);
            if out.len() > MAX_OUTPUT_BYTES {
                return text.to_owned();
            }
            continue;
        }
        let mut current = part.to_owned();
        for rule in rules {
            current = rule.apply(&current);
            if out.len() + current.len() > MAX_OUTPUT_BYTES {
                return text.to_owned();
            }
        }
        out.push_str(&current);
    }
    out
}

/// `text` with the rules applied (see [`replace`]), then with its tracking parameters removed when
/// `clean` is set. The composer applies it to each piece of a message it sends as typed.
pub fn outgoing(text: &str, rules: &[CompiledRule], clean: bool) -> String {
    let replaced = replace(text, rules);
    if clean {
        clean_urls(&replaced)
    } else {
        replaced
    }
}

/// The text cut into parts: `true` for the code, `false` for the rest. Backticks follow CommonMark:
/// a run of `n` backticks opens code that closes at the next run of exactly `n` backticks. A run
/// with no such partner is literal text. A run of three
/// or more at the start of a line (up to three spaces of indent) opens a fenced block instead: it
/// runs to the next run of the same length, or to the end of the text when there is none.
fn segments(text: &str) -> Vec<(bool, &str)> {
    let mut parts = Vec::new();
    let mut plain_from = 0;
    let mut at = 0;
    while let Some(offset) = text[at..].find('`') {
        let open = at + offset;
        let run = backtick_run(text, open);
        let fence = run >= 3 && starts_line(text, open);
        let close = match next_run_end(text, open + run, run) {
            Some(end) => end,
            None if fence => text.len(),
            None => {
                at = open + run;
                continue;
            }
        };
        parts.push((false, &text[plain_from..open]));
        parts.push((true, &text[open..close]));
        plain_from = close;
        at = close;
    }
    parts.push((false, &text[plain_from..]));
    parts.retain(|(_, part)| !part.is_empty());
    parts
}

/// The number of backticks in the run that starts at `start`.
fn backtick_run(text: &str, start: usize) -> usize {
    text.as_bytes()[start..]
        .iter()
        .take_while(|&&byte| byte == b'`')
        .count()
}

/// The byte offset just after the first run of exactly `run` backticks found at or after `from`.
fn next_run_end(text: &str, from: usize, run: usize) -> Option<usize> {
    let mut at = from;
    while let Some(offset) = text[at..].find('`') {
        let start = at + offset;
        let len = backtick_run(text, start);
        if len == run {
            return Some(start + len);
        }
        at = start + len;
    }
    None
}

/// Whether `open` starts a line, after at most three spaces of indent.
fn starts_line(text: &str, open: usize) -> bool {
    let line_start = text[..open].rfind('\n').map_or(0, |i| i + 1);
    let indent = &text[line_start..open];
    indent.len() <= 3 && indent.bytes().all(|byte| byte == b' ')
}

/// The parameters removed from every link, by lowercase name. The `utm_` ones are removed too, by
/// prefix (see [`is_tracking`]).
const TRACKING_PARAMS: &[&str] = &[
    "fbclid",
    "gclid",
    "gclsrc",
    "dclid",
    "msclkid",
    "twclid",
    "igshid",
    "igsh",
    "mc_eid",
    "mc_cid",
    "_hsenc",
    "_hsmi",
    "yclid",
    "ttclid",
    "ref_src",
    "ref_url",
    "s_cid",
    "vero_id",
    "oly_enc_id",
    "oly_anon_id",
    "__s",
    "wickedid",
    "spm",
    "scid",
    "trk",
    "trkid",
];

/// The hosts whose `si` parameter (the share id) is removed. Elsewhere `si` is kept.
const SI_HOSTS: &[&str] = &[
    "youtube.com",
    "youtu.be",
    "open.spotify.com",
    "spotify.link",
];

/// The host that the links to Matrix rooms and users go through: its links are never changed.
const MATRIX_TO: &str = "matrix.to";

/// `text` with the tracking parameters removed from each of its `http://` and `https://` links.
/// Links to `matrix.to` are left as they are, and so is the rest of the text.
pub fn clean_urls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = find_link(rest) {
        out.push_str(&rest[..start]);
        let from_link = &rest[start..];
        // A link ends at a space or at a closing delimiter; punctuation at its end is the sentence's.
        let end = from_link.find(is_link_end).unwrap_or(from_link.len());
        let link = from_link[..end].trim_end_matches(is_trailing_punctuation);
        out.push_str(&clean_link(link));
        rest = &from_link[link.len()..];
    }
    out.push_str(rest);
    out
}

/// The byte offset of the first link scheme in `text`, in any case.
fn find_link(text: &str) -> Option<usize> {
    // Lowercasing ASCII keeps the byte offsets of `text`.
    let lower = text.to_ascii_lowercase();
    ["http://", "https://"]
        .iter()
        .filter_map(|scheme| lower.find(scheme))
        .min()
}

/// Whether `c` ends a link.
fn is_link_end(c: char) -> bool {
    c.is_whitespace() || matches!(c, ')' | '>' | ']' | '"' | '\'')
}

/// Whether `c` is punctuation that ends a sentence when it closes a link.
fn is_trailing_punctuation(c: char) -> bool {
    matches!(c, '.' | ',' | ';' | ':' | '!' | '?')
}

/// `link` without its tracking parameters. A link with nothing to remove comes back unchanged.
fn clean_link(link: &str) -> String {
    let (address, fragment) = match link.find('#') {
        Some(at) => link.split_at(at),
        None => (link, ""),
    };
    let Some((base, query)) = address.split_once('?') else {
        return link.to_owned();
    };
    let host = host_of(base);
    if host == MATRIX_TO {
        return link.to_owned();
    }
    let params: Vec<&str> = query.split('&').collect();
    let kept: Vec<&str> = params
        .iter()
        .copied()
        .filter(|param| !is_tracking(param, &host))
        .collect();
    if kept.len() == params.len() {
        return link.to_owned();
    }
    let mut cleaned = base.to_owned();
    if !kept.is_empty() {
        cleaned.push('?');
        cleaned.push_str(&kept.join("&"));
    }
    cleaned.push_str(fragment);
    cleaned
}

/// The host of a link, in lowercase, without the user, the port and the brackets of an IPv6
/// address.
fn host_of(url: &str) -> String {
    let after_scheme = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    let host_port = authority.rsplit('@').next().unwrap_or_default();
    let host = match host_port.strip_prefix('[') {
        Some(ipv6) => ipv6.split(']').next().unwrap_or_default(),
        None => host_port.split(':').next().unwrap_or_default(),
    };
    host.to_ascii_lowercase()
}

/// Whether the query parameter `param` (`name=value`, or `name` alone) is a tracking one on
/// `host`.
fn is_tracking(param: &str, host: &str) -> bool {
    let name = param
        .split('=')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if name.starts_with("utm_") || TRACKING_PARAMS.contains(&name.as_str()) {
        return true;
    }
    name == "si"
        && SI_HOSTS
            .iter()
            .any(|h| host == *h || host.ends_with(&format!(".{h}")))
}

#[cfg(test)]
mod tests {
    use super::clean_urls;

    #[test]
    fn strips_utm_and_fbclid() {
        assert_eq!(
            clean_urls("see https://example.com/page?utm_source=news&fbclid=abc123&id=7"),
            "see https://example.com/page?id=7"
        );
        assert_eq!(
            clean_urls("https://example.com/page?id=7&UTM_Content=x&gclid=9"),
            "https://example.com/page?id=7"
        );
    }

    #[test]
    fn keeps_other_params_in_order() {
        assert_eq!(
            clean_urls("https://shop.example/item?b=2&utm_medium=x&a=1&GCLID=9&c=%20x"),
            "https://shop.example/item?b=2&a=1&c=%20x"
        );
    }

    #[test]
    fn drops_question_mark_when_empty() {
        assert_eq!(
            clean_urls("https://example.com/a?gclid=1&msclkid=2"),
            "https://example.com/a"
        );
        assert_eq!(
            clean_urls("https://example.com/?utm_source=a"),
            "https://example.com/"
        );
    }

    #[test]
    fn keeps_fragment() {
        assert_eq!(
            clean_urls("https://example.com/a?utm_source=x#section-2"),
            "https://example.com/a#section-2"
        );
        assert_eq!(
            clean_urls("https://e.com/?id=1&gclid=2#top"),
            "https://e.com/?id=1#top"
        );
    }

    #[test]
    fn si_only_on_youtube_and_spotify() {
        assert_eq!(
            clean_urls("https://youtu.be/abc?si=XYZ"),
            "https://youtu.be/abc"
        );
        assert_eq!(
            clean_urls("https://youtube.com/watch?v=1&si=XYZ"),
            "https://youtube.com/watch?v=1"
        );
        assert_eq!(
            clean_urls("https://open.spotify.com/track/1?si=Q"),
            "https://open.spotify.com/track/1"
        );
        assert_eq!(
            clean_urls("https://example.com/?si=keep"),
            "https://example.com/?si=keep"
        );
    }

    #[test]
    fn leaves_matrix_to_untouched() {
        let link = "https://matrix.to/#/!room:example.org?via=example.org&utm_source=x";
        assert_eq!(clean_urls(link), link);
        let query = "https://matrix.to/?utm_source=x";
        assert_eq!(clean_urls(query), query);
    }

    #[test]
    fn handles_markdown_link_and_trailing_punctuation() {
        assert_eq!(
            clean_urls(
                "[docs](https://example.com/a?utm_source=x&id=2) and https://example.com/b?fbclid=1. Done?"
            ),
            "[docs](https://example.com/a?id=2) and https://example.com/b. Done?"
        );
        assert_eq!(
            clean_urls("Is it https://example.com/c?gclid=5?"),
            "Is it https://example.com/c?"
        );
    }

    #[test]
    fn plain_text_without_links_is_identical() {
        let text = "hello, world! utm_source=x is not a link: see fbclid=1 & gclid\nnext line";
        assert_eq!(clean_urls(text), text);
    }

    #[test]
    fn multiple_links() {
        assert_eq!(
            clean_urls("a https://x.com/?utm_a=1&id=2 b http://y.org/?gclid=3 c"),
            "a https://x.com/?id=2 b http://y.org/ c"
        );
    }
}

#[cfg(test)]
mod replace_tests {
    use lattice_core::api::extras::{RuleText, TextRule};

    use std::time::{Duration, Instant};

    use super::{CompiledRule, RuleError, check_pattern, compile, replace};

    fn rule(id: u64, pattern: &str, replacement: &str, regex: bool) -> TextRule {
        TextRule {
            id,
            pattern: RuleText(pattern.to_owned()),
            replacement: RuleText(replacement.to_owned()),
            regex,
            enabled: true,
        }
    }

    /// The enabled rules that compile, applied to `text`.
    fn apply(text: &str, rules: &[TextRule]) -> String {
        let (compiled, failed) = compile(rules);
        assert!(failed.is_empty(), "{failed:?}");
        replace(text, &compiled)
    }

    #[test]
    fn plain_replaces_all_occurrences() {
        let rules = [rule(1, "teh", "the", false)];
        assert_eq!(apply("teh cat, teh dog", &rules), "the cat, the dog");
    }

    #[test]
    fn plain_is_case_sensitive_and_literal() {
        let rules = [rule(1, "a.b", "$1", false)];
        assert_eq!(apply("A.B a.b axb", &rules), "A.B $1 axb");
    }

    #[test]
    fn regex_with_groups() {
        let rules = [rule(1, r"(\d+)kg", "$1 kilograms", true)];
        assert_eq!(
            apply("12kg and 7kg", &rules),
            "12 kilograms and 7 kilograms"
        );
    }

    #[test]
    fn invalid_regex_is_reported_and_skipped() {
        let rules = [
            rule(7, "(unclosed", "x", true),
            rule(8, "teh", "the", false),
        ];
        let (compiled, failed) = compile(&rules);
        assert_eq!(compiled.len(), 1);
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0], (7, RuleError::Syntax));
        assert_eq!(replace("teh", &compiled), "the");
    }

    #[test]
    fn empty_plain_pattern_refused() {
        let (compiled, failed) = compile(&[rule(9, "", "x", false)]);
        assert!(compiled.is_empty());
        assert_eq!(failed, [(9, RuleError::Empty)]);
        assert_eq!(check_pattern(""), Some(RuleError::Empty));
    }

    #[test]
    fn empty_match_probe_refuses_word_boundary() {
        assert_eq!(check_pattern(r"\b"), Some(RuleError::EmptyMatch));
        assert_eq!(check_pattern(r"^"), Some(RuleError::EmptyMatch));
        assert_eq!(check_pattern(r"\bfoo\b"), None);
    }

    #[test]
    fn backticks_follow_commonmark_runs() {
        let rules = [rule(1, "teh", "the", false)];
        assert_eq!(
            apply("a ` teh ```\nteh\n```", &rules),
            "a ` the ```\nteh\n```"
        );
        assert_eq!(
            apply("use the ` key, then ```teh```", &rules),
            "use the ` key, then ```teh```"
        );
        assert_eq!(apply("``teh` teh", &rules), "``the` the");
        assert_eq!(apply("``teh`` teh", &rules), "``teh`` the");
    }

    #[test]
    fn debug_shows_lengths_not_texts() {
        let (compiled, _) = compile(&[rule(1, "secret", "hidden text", false)]);
        let shown = format!("{:?}", compiled[0]);
        assert!(!shown.contains("secret"), "{shown}");
        assert!(!shown.contains("hidden"), "{shown}");
        assert!(shown.contains("pattern_len: 6"), "{shown}");
        assert!(shown.contains("replacement_len: 11"), "{shown}");
    }

    #[test]
    fn hundred_rules_over_sixty_kib_is_quick() {
        let rules: Vec<TextRule> = (0..100)
            .map(|i| rule(i, &format!("zz{i:03}"), &format!("yy{i:03}"), false))
            .collect();
        let (compiled, failed) = compile(&rules);
        assert!(failed.is_empty());
        let mut text = String::new();
        let mut i = 0;
        while text.len() < 60 * 1024 {
            text.push_str(&format!("zz{:03} ", i % 100));
            i += 1;
        }
        let started = Instant::now();
        let out = replace(&text, &compiled);
        let elapsed = started.elapsed();
        assert_eq!(out.len(), text.len());
        assert!(!out.contains("zz"));
        assert!(elapsed < Duration::from_millis(500), "took {elapsed:?}");
    }

    #[test]
    fn rules_apply_in_order() {
        let rules = [rule(1, "a", "b", false), rule(2, "b", "c", false)];
        assert_eq!(apply("a", &rules), "c");
        let reversed = [rule(2, "b", "c", false), rule(1, "a", "b", false)];
        assert_eq!(apply("a", &reversed), "b");
    }

    #[test]
    fn code_blocks_and_spans_untouched() {
        let rules = [rule(1, "teh", "the", false)];
        assert_eq!(
            apply("teh `teh` teh ```\nteh\n``` teh", &rules),
            "the `teh` the ```\nteh\n``` the"
        );
        assert_eq!(apply("```teh", &rules), "```teh");
        assert_eq!(apply("a ` teh", &rules), "a ` the");
    }

    #[test]
    fn empty_match_regex_skipped() {
        let rules = [rule(3, "x*", "-", true)];
        let (compiled, failed) = compile(&rules);
        assert!(compiled.is_empty());
        assert_eq!(failed.len(), 1);
        assert_eq!(replace("abc", &compiled), "abc");
    }

    #[test]
    fn size_cap_returns_input() {
        let rules = [rule(1, "a", &"b".repeat(1000), false)];
        let text = "a".repeat(100);
        assert_eq!(apply(&text, &rules), text);
    }

    #[test]
    fn huge_regex_refused() {
        let rules = [rule(4, "(a{1000}){1000}", "x", true)];
        let (compiled, failed) = compile(&rules);
        assert!(compiled.is_empty());
        assert_eq!(failed.len(), 1);
    }

    #[test]
    fn disabled_rule_ignored() {
        let mut disabled = rule(5, "teh", "the", false);
        disabled.enabled = false;
        let (compiled, failed) = compile(&[disabled]);
        assert!(compiled.is_empty());
        assert!(failed.is_empty());
        assert_eq!(replace("teh", &compiled), "teh");
        assert_eq!(replace("teh", &[] as &[CompiledRule]), "teh");
    }
}
