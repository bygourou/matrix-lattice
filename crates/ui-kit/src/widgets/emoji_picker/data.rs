//! Emoji catalogue (W5.9): the emoji of the picker, and the lookups the picker and the
//! autocomplete (5.8) need. The data is the `emojibase-data` set bundled in `assets/emoji/`
//! (see `SOURCES.md` there), read once on first use: [`prewarm`] does it ahead of time.
//!
//! - Only the emoji the bundled colour font draws are kept: a base emoji that has a group, and a
//!   known version up to [`MAX_EMOJI_VERSION`]. An emoji or skin variant with no version is
//!   dropped too, since the version is what tells the font draws it. Components (hair, skin
//!   swatches) and the regional indicators (no group) are left out. A newer emoji would draw as
//!   an empty box.
//! - Skin tones: tone 1 (light) to 5 (dark), 0 for the default yellow. [`Emoji::glyph_for`]
//!   gives the single-person variant, or the base glyph when there is none.
//! - Search reads every GitHub shortcode (aliases included), the English name and the tags, with
//!   `_` read as a space and case ignored. Hits are ranked by how well they match, then by the
//!   emoji order. A query that is only spaces, `_` or colons is blank ([`is_blank`]).

use std::collections::HashMap;
use std::sync::LazyLock;

use serde::Deserialize;

use crate::t;

/// The newest Emoji version the bundled colour font draws (Twemoji, see `SOURCES.md`).
pub const MAX_EMOJI_VERSION: f32 = 14.0;

/// Number of skin tones: 1 (light) to 5 (dark).
pub const TONES: u8 = 5;

const EMOJI_JSON: &str = include_str!("../../../assets/emoji/data.json");
const SHORTCODES_JSON: &str = include_str!("../../../assets/emoji/shortcodes-github.json");

/// The picker's groups, in tab order. The variants are the groups of the Emojibase data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Group {
    SmileysEmotion,
    PeopleBody,
    AnimalsNature,
    FoodDrink,
    TravelPlaces,
    Activities,
    Objects,
    Symbols,
    Flags,
}

impl Group {
    /// Every group, in tab order.
    pub const ALL: [Group; 9] = [
        Group::SmileysEmotion,
        Group::PeopleBody,
        Group::AnimalsNature,
        Group::FoodDrink,
        Group::TravelPlaces,
        Group::Activities,
        Group::Objects,
        Group::Symbols,
        Group::Flags,
    ];

    /// The group of an Emojibase group number. Components (2) and anything unknown give `None`.
    fn from_number(number: u8) -> Option<Group> {
        Some(match number {
            0 => Group::SmileysEmotion,
            1 => Group::PeopleBody,
            3 => Group::AnimalsNature,
            4 => Group::FoodDrink,
            5 => Group::TravelPlaces,
            6 => Group::Activities,
            7 => Group::Objects,
            8 => Group::Symbols,
            9 => Group::Flags,
            _ => return None,
        })
    }

    /// The name of the group, in the active language.
    pub fn label(self) -> String {
        match self {
            Group::SmileysEmotion => t!("w5-emoji-group-smileys"),
            Group::PeopleBody => t!("w5-emoji-group-people"),
            Group::AnimalsNature => t!("w5-emoji-group-animals"),
            Group::FoodDrink => t!("w5-emoji-group-food"),
            Group::TravelPlaces => t!("w5-emoji-group-travel"),
            Group::Activities => t!("w5-emoji-group-activities"),
            Group::Objects => t!("w5-emoji-group-objects"),
            Group::Symbols => t!("w5-emoji-group-symbols"),
            Group::Flags => t!("w5-emoji-group-flags"),
        }
    }

    /// Position in [`Group::ALL`].
    fn index(self) -> usize {
        self as usize
    }
}

/// One emoji of the catalogue. A base emoji, with its single-person skin tone variants.
#[derive(Debug, Clone, PartialEq)]
pub struct Emoji {
    /// The emoji as drawn, with the default yellow.
    pub glyph: String,
    /// The English name from the data, for example "waving hand".
    pub label: String,
    /// The main GitHub shortcode without colons (`wave`, `thumbs_up`, `+1`).
    pub shortcode: String,
    /// The group of the picker the emoji is listed in.
    pub group: Group,
    /// The emoji order of the data: the order of the grid inside a group.
    pub order: u32,
    /// The text emoticons of the emoji (`:)`, `xD`), as the data lists them. The composer turns
    /// them into the emoji (see [`by_emoticon`]).
    pub emoticons: Vec<String>,
    /// The folded texts the search matches.
    keys: SearchKeys,
    /// The variant of tone 1 to 5 at index 0 to 4, when the emoji has one.
    skins: [Option<String>; 5],
}

/// The texts a query is matched against, folded (see [`fold`]).
#[derive(Debug, Clone, PartialEq)]
struct SearchKeys {
    /// Every GitHub shortcode of the emoji, aliases included, the main one first.
    shortcodes: Vec<String>,
    label: String,
    tags: Vec<String>,
}

impl Emoji {
    /// The glyph for a skin tone: 0 is the default, 1 to 5 the tones (light to dark). A tone
    /// the emoji has no variant for gives the default glyph.
    pub fn glyph_for(&self, tone: u8) -> &str {
        match tone {
            1..=TONES => self.skins[usize::from(tone) - 1]
                .as_deref()
                .unwrap_or(&self.glyph),
            _ => &self.glyph,
        }
    }

    /// How well the emoji matches `query` (a [`normalise`]d query): 0 for a shortcode equal to
    /// it, 1 for a shortcode starting with it, 2 for the name or a tag starting with it, 3 for a
    /// part of one of them. The best match over every shortcode counts. `None` for no match.
    fn tier(&self, query: &str) -> Option<u8> {
        let keys = &self.keys;
        if keys.shortcodes.iter().any(|name| name == query) {
            return Some(0);
        }
        if keys.shortcodes.iter().any(|name| name.starts_with(query)) {
            return Some(1);
        }
        if keys.label.starts_with(query) || keys.tags.iter().any(|tag| tag.starts_with(query)) {
            return Some(2);
        }
        let inside = keys.shortcodes.iter().any(|name| name.contains(query))
            || keys.label.contains(query)
            || keys.tags.iter().any(|tag| tag.contains(query));
        inside.then_some(3)
    }
}

/// Folds text for matching: lower case, with `_` read as a space.
fn fold(text: &str) -> String {
    text.to_lowercase().replace('_', " ")
}

/// The query as it is matched: folded, then the spaces and the colons at its ends taken off.
fn normalise(query: &str) -> String {
    fold(query)
        .trim_matches(|c: char| c == ':' || c.is_whitespace())
        .to_owned()
}

/// Whether a query asks for nothing: empty, or only spaces, `_` and colons. A blank query shows
/// the tab, not search hits. Same rule as [`normalise`] giving an empty text.
pub fn is_blank(query: &str) -> bool {
    query
        .chars()
        .all(|c| c == '_' || c == ':' || c.is_whitespace())
}

#[derive(Deserialize)]
struct RawEmoji {
    label: String,
    hexcode: String,
    emoji: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    group: Option<u8>,
    #[serde(default)]
    order: Option<u32>,
    /// Missing: the emoji is dropped (see [`is_drawn`]).
    #[serde(default)]
    version: Option<f32>,
    #[serde(default)]
    skins: Vec<RawSkin>,
    /// The text emoticons: one, or several.
    #[serde(default)]
    emoticon: Option<Shortcode>,
}

#[derive(Deserialize)]
struct RawSkin {
    emoji: String,
    /// Missing: the variant is dropped (see [`is_drawn`]).
    #[serde(default)]
    version: Option<f32>,
    #[serde(default)]
    tone: Option<Tone>,
}

/// The tone of a skin variant: one number for a single person, a list for a group.
#[derive(Deserialize)]
#[serde(untagged)]
enum Tone {
    One(u8),
    Many(serde::de::IgnoredAny),
}

/// The GitHub shortcodes of an emoji: one, or several (the first is the main one).
#[derive(Deserialize)]
#[serde(untagged)]
enum Shortcode {
    One(String),
    Many(Vec<String>),
}

impl Shortcode {
    /// Every name of the emoji, the main one first.
    fn names(&self) -> Vec<&str> {
        match self {
            Shortcode::One(name) => vec![name.as_str()],
            Shortcode::Many(names) => names.iter().map(String::as_str).collect(),
        }
    }
}

/// Whether the font draws an emoji of this version: a known version up to
/// [`MAX_EMOJI_VERSION`].
fn is_drawn(version: Option<f32>) -> bool {
    version.is_some_and(|version| version <= MAX_EMOJI_VERSION)
}

/// The key of a glyph in the indexes: without the variation selector U+FE0F, so the bare and the
/// fully qualified forms of an emoji find the same entry.
fn glyph_key(glyph: &str) -> String {
    glyph.chars().filter(|&c| c != '\u{FE0F}').collect()
}

/// The parsed catalogue and its indexes.
#[derive(Default)]
struct Catalogue {
    /// Every kept emoji, in order.
    emoji: Vec<Emoji>,
    /// Per group ([`Group::ALL`] order), the indexes into `emoji`, in order.
    groups: Vec<Vec<usize>>,
    /// Every glyph (base and skin variants) to its emoji index and tone (0 for the base).
    by_glyph: HashMap<String, (usize, u8)>,
    /// The folded shortcode to its emoji index.
    by_shortcode: HashMap<String, usize>,
    /// The text emoticon (case kept, `xD` and `XD` are two) to the default glyph of its emoji.
    by_emoticon: HashMap<String, String>,
}

impl Catalogue {
    /// A catalogue with no emoji, and one empty list per group, so every lookup still answers.
    fn empty() -> Self {
        Self {
            groups: vec![Vec::new(); Group::ALL.len()],
            ..Self::default()
        }
    }
}

static CATALOGUE: LazyLock<Catalogue> = LazyLock::new(|| load_from(EMOJI_JSON, SHORTCODES_JSON));

/// Parses the catalogue now, so the first picker opens without the work. Call it off the UI
/// thread at startup (for example in `spawn_blocking`). Without it, the first [`State::new`]
/// parses the bundled data itself (a few milliseconds).
///
/// [`State::new`]: super::State::new
pub fn prewarm() {
    LazyLock::force(&CATALOGUE);
}

/// Loads a catalogue from the two data files. A file that does not parse gives an empty
/// catalogue (the error is logged). The data is bundled and tested, so this does not happen; the
/// picker then shows nothing rather than crashing.
fn load_from(emoji_json: &str, shortcodes_json: &str) -> Catalogue {
    parse(emoji_json, shortcodes_json).unwrap_or_else(|err| {
        tracing::error!("emoji data: {err}");
        Catalogue::empty()
    })
}

fn parse(emoji_json: &str, shortcodes_json: &str) -> Result<Catalogue, serde_json::Error> {
    let raw: Vec<RawEmoji> = serde_json::from_str(emoji_json)?;
    let shortcodes: HashMap<String, Shortcode> = serde_json::from_str(shortcodes_json)?;

    let mut emoji: Vec<Emoji> = Vec::new();
    for entry in raw {
        let Some(group) = entry.group.and_then(Group::from_number) else {
            continue;
        };
        if !is_drawn(entry.version) {
            continue;
        }
        let mut skins: [Option<String>; 5] = Default::default();
        for skin in entry.skins {
            if !is_drawn(skin.version) {
                continue;
            }
            if let Some(Tone::One(tone @ 1..=TONES)) = skin.tone {
                skins[usize::from(tone) - 1] = Some(skin.emoji);
            }
        }
        let mut names: Vec<String> = shortcodes
            .get(&entry.hexcode)
            .map_or_else(Vec::new, |found| {
                found.names().into_iter().map(str::to_owned).collect()
            });
        let shortcode = names
            .first()
            .cloned()
            .unwrap_or_else(|| entry.label.replace(' ', "_"));
        if names.is_empty() {
            names.push(shortcode.clone());
        }
        let keys = SearchKeys {
            shortcodes: names.iter().map(|name| fold(name)).collect(),
            label: fold(&entry.label),
            tags: entry.tags.iter().map(|tag| fold(tag)).collect(),
        };
        let emoticons = entry.emoticon.as_ref().map_or_else(Vec::new, |found| {
            found.names().into_iter().map(str::to_owned).collect()
        });
        emoji.push(Emoji {
            glyph: entry.emoji,
            label: entry.label,
            shortcode,
            group,
            order: entry.order.unwrap_or(u32::MAX),
            emoticons,
            keys,
            skins,
        });
    }
    emoji.sort_by_key(|entry| entry.order);

    let mut catalogue = Catalogue::empty();
    for (index, entry) in emoji.iter().enumerate() {
        catalogue.groups[entry.group.index()].push(index);
        catalogue
            .by_glyph
            .entry(glyph_key(&entry.glyph))
            .or_insert((index, 0));
        for (position, skin) in entry.skins.iter().enumerate() {
            if let Some(skin) = skin {
                let tone = u8::try_from(position + 1).unwrap_or(0);
                catalogue
                    .by_glyph
                    .entry(glyph_key(skin))
                    .or_insert((index, tone));
            }
        }
        for name in &entry.keys.shortcodes {
            catalogue.by_shortcode.entry(name.clone()).or_insert(index);
        }
        for emoticon in &entry.emoticons {
            catalogue
                .by_emoticon
                .entry(emoticon.clone())
                .or_insert_with(|| entry.glyph.clone());
        }
    }
    catalogue.emoji = emoji;
    Ok(catalogue)
}

/// The emoji of a group of `catalogue`, in order. A group with no entry gives nothing.
fn group_of(catalogue: &Catalogue, group: Group) -> impl Iterator<Item = &Emoji> + '_ {
    catalogue
        .groups
        .get(group.index())
        .into_iter()
        .flatten()
        .filter_map(|&index| catalogue.emoji.get(index))
}

/// The emoji of a group, in order.
pub fn group(group: Group) -> impl Iterator<Item = &'static Emoji> {
    group_of(&CATALOGUE, group)
}

/// The emoji matching `query`, best matches first (shortcode, then name and tags, then part of
/// them), in order within a rank. Empty for a blank query (see [`is_blank`]). A leading or
/// trailing `:` is ignored.
pub fn search(query: &str) -> Vec<&'static Emoji> {
    let query = normalise(query);
    if query.is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<(u8, &'static Emoji)> = CATALOGUE
        .emoji
        .iter()
        .filter_map(|entry| entry.tier(&query).map(|tier| (tier, entry)))
        .collect();
    hits.sort_by_key(|(tier, entry)| (*tier, entry.order));
    hits.into_iter().map(|(_, entry)| entry).collect()
}

/// The emoji with the given shortcode, an alias included, without colons (`:wave:` and `wave`
/// both work).
pub fn by_shortcode(name: &str) -> Option<&'static Emoji> {
    let key = normalise(name);
    CATALOGUE
        .by_shortcode
        .get(&key)
        .map(|&index| &CATALOGUE.emoji[index])
}

/// The default glyph of the emoji a text emoticon stands for (`:)` gives the slightly smiling
/// face). The match is exact: the case counts, and the caller passes the text without spaces.
pub fn by_emoticon(token: &str) -> Option<&'static str> {
    CATALOGUE.by_emoticon.get(token).map(String::as_str)
}

/// The emoji of a glyph, base or skin variant, with the glyph as the catalogue holds it.
/// `None` for text the catalogue does not know.
pub fn lookup(glyph: &str) -> Option<(&'static Emoji, &'static str)> {
    let &(index, tone) = CATALOGUE.by_glyph.get(glyph_key(glyph).as_str())?;
    let emoji = &CATALOGUE.emoji[index];
    Some((emoji, emoji.glyph_for(tone)))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const WAVING_HAND: &str = "\u{1F44B}";
    const LIGHT_SKIN_TONE: &str = "\u{1F3FB}";
    const SHAKING_FACE: &str = "\u{1FAE8}";
    const REGIONAL_INDICATOR_A: &str = "\u{1F1E6}";

    /// A small data file, one entry per kind the filter must keep or drop.
    fn sample() -> serde_json::Value {
        json!([
            {"label": "grinning face", "hexcode": "1F600", "emoji": "\u{1F600}",
             "group": 0, "order": 1, "version": 1.0, "tags": ["face"]},
            {"label": "shaking face", "hexcode": "1FAE8", "emoji": SHAKING_FACE,
             "group": 0, "order": 2, "version": 15.0},
            {"label": "waving hand", "hexcode": "1F44B", "emoji": WAVING_HAND,
             "group": 1, "order": 3, "version": 0.6, "skins": [
                {"emoji": "\u{1F44B}\u{1F3FB}", "version": 1.0, "tone": 1},
                {"emoji": "\u{1F44B}\u{1F3FF}", "version": 15.0, "tone": 5}
             ]},
            {"label": "no version", "hexcode": "1F60A", "emoji": "\u{1F60A}",
             "group": 0, "order": 4},
            {"label": "light skin tone", "hexcode": "1F3FB", "emoji": LIGHT_SKIN_TONE,
             "group": 2, "order": 5, "version": 1.0},
            {"label": "regional indicator a", "hexcode": "1F1E6",
             "emoji": REGIONAL_INDICATOR_A, "order": 6, "version": 2.0},
            {"label": "face with fourteen", "hexcode": "1F634", "emoji": "\u{1F634}",
             "group": 0, "order": 7, "version": 14.0},
            {"label": "thumbs up", "hexcode": "1F44D", "emoji": "\u{1F44D}\u{FE0F}",
             "group": 1, "order": 8, "version": 0.6, "skins": [
                {"emoji": "\u{1F44D}\u{1F3FD}", "version": 15.0, "tone": 3}
             ]}
        ])
    }

    #[test]
    fn the_filters_keep_only_what_the_font_draws() {
        let catalogue = parse(&sample().to_string(), "{}").expect("the sample parses");
        let labels: Vec<&str> = catalogue.emoji.iter().map(|e| e.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "grinning face",
                "waving hand",
                "face with fourteen",
                "thumbs up"
            ]
        );
        for dropped in [SHAKING_FACE, LIGHT_SKIN_TONE, REGIONAL_INDICATOR_A] {
            assert!(!catalogue.by_glyph.contains_key(dropped), "{dropped}");
        }
    }

    #[test]
    fn a_skin_variant_newer_than_the_font_is_dropped() {
        let catalogue = parse(&sample().to_string(), "{}").expect("the sample parses");
        let hand = catalogue
            .emoji
            .iter()
            .find(|e| e.label == "waving hand")
            .expect("the waving hand is kept");
        assert_eq!(hand.glyph_for(1), "\u{1F44B}\u{1F3FB}");
        assert_eq!(hand.glyph_for(5), WAVING_HAND);
        assert!(!catalogue.by_glyph.contains_key("\u{1F44B}\u{1F3FF}"));
        let thumbs = catalogue
            .emoji
            .iter()
            .find(|e| e.label == "thumbs up")
            .expect("the thumbs up is kept");
        assert_eq!(thumbs.glyph_for(3), "\u{1F44D}\u{FE0F}");
    }

    #[test]
    fn the_bundled_catalogue_keeps_the_drawable_emoji_only() {
        assert!(CATALOGUE.emoji.len() > 1500, "{}", CATALOGUE.emoji.len());
        for entry in &CATALOGUE.emoji {
            assert!(
                !entry.shortcode.is_empty(),
                "{} has no shortcode",
                entry.label
            );
        }
        for glyph in [SHAKING_FACE, LIGHT_SKIN_TONE, REGIONAL_INDICATOR_A] {
            assert!(lookup(glyph).is_none(), "{glyph}");
        }
    }

    #[test]
    fn a_broken_file_gives_an_empty_catalogue_with_every_group() {
        for (emoji_json, shortcodes_json) in [("[", "{}"), ("[]", "{")] {
            let broken = load_from(emoji_json, shortcodes_json);
            assert!(broken.emoji.is_empty());
            assert_eq!(broken.groups.len(), Group::ALL.len());
            for group in Group::ALL {
                assert_eq!(group_of(&broken, group).count(), 0, "{group:?}");
            }
            assert!(broken.by_glyph.is_empty());
        }
    }

    #[test]
    fn every_group_has_emoji() {
        assert_eq!(Group::ALL.len(), 9);
        for tab in Group::ALL {
            assert!(group(tab).next().is_some(), "{tab:?} is empty");
        }
    }

    #[test]
    fn groups_list_their_own_emoji_in_order() {
        let orders: Vec<u32> = group(Group::Flags).map(|entry| entry.order).collect();
        assert!(orders.windows(2).all(|pair| pair[0] <= pair[1]));
        assert!(group(Group::Flags).all(|entry| entry.group == Group::Flags));
    }

    #[test]
    fn skin_variants_follow_the_tone() {
        let (hand, _) = lookup(WAVING_HAND).expect("the waving hand is in the catalogue");
        assert_eq!(hand.glyph_for(0), WAVING_HAND);
        assert_eq!(hand.glyph_for(3), "\u{1F44B}\u{1F3FD}");
        assert_eq!(hand.glyph_for(9), WAVING_HAND);
    }

    #[test]
    fn lookup_finds_base_and_skin_glyphs() {
        let (base, glyph) = lookup(WAVING_HAND).expect("base");
        assert_eq!(base.shortcode, "wave");
        assert_eq!(glyph, WAVING_HAND);
        let (same, skin) = lookup("\u{1F44B}\u{1F3FD}").expect("skin");
        assert_eq!(same.shortcode, "wave");
        assert_eq!(skin, "\u{1F44B}\u{1F3FD}");
        assert!(lookup("not an emoji").is_none());
    }

    #[test]
    fn lookup_ignores_the_variation_selector() {
        let (bare, _) = lookup("\u{1F44D}").expect("thumbs up without U+FE0F");
        let (qualified, _) = lookup("\u{1F44D}\u{FE0F}").expect("thumbs up with U+FE0F");
        assert_eq!(bare.label, "thumbs up");
        assert_eq!(qualified.label, "thumbs up");
    }

    #[test]
    fn shortcodes_resolve_with_or_without_colons() {
        assert_eq!(
            by_shortcode("wave").map(|e| e.glyph.as_str()),
            Some(WAVING_HAND)
        );
        assert_eq!(
            by_shortcode(":wave:").map(|e| e.glyph.as_str()),
            Some(WAVING_HAND)
        );
        assert_eq!(
            by_shortcode("thumbsup").map(|e| e.label.as_str()),
            Some("thumbs up")
        );
        assert_eq!(
            by_shortcode("+1").map(|e| e.label.as_str()),
            Some("thumbs up")
        );
        assert!(by_shortcode("no_such_shortcode").is_none());
    }

    #[test]
    fn search_matches_every_github_alias() {
        // The main shortcode of thumbs up is "+1"; "thumbsup" is an alias.
        let by_alias = search("thumbsup");
        assert_eq!(
            by_alias.first().map(|e| e.label.as_str()),
            Some("thumbs up")
        );
        assert_eq!(by_alias.first().map(|e| e.shortcode.as_str()), Some("+1"));
        assert_eq!(
            search("+1").first().map(|e| e.label.as_str()),
            Some("thumbs up")
        );
        assert_eq!(
            search("smiley").first().map(|e| e.glyph.as_str()),
            Some("\u{1F603}")
        );
    }

    #[test]
    fn search_ranks_the_shortcode_first() {
        let hits = search("smile");
        assert_eq!(hits.first().map(|e| e.shortcode.as_str()), Some("smile"));
        assert!(hits.iter().all(|e| e.tier("smile").is_some()));
    }

    #[test]
    fn search_is_case_blind_and_reads_underscores_as_spaces() {
        let plain = search("thumbs up");
        assert_eq!(search("THUMBS_UP").len(), plain.len());
        assert!(plain.iter().any(|e| e.label == "thumbs up"));
        assert_eq!(
            search(":smile:").first().map(|e| e.shortcode.as_str()),
            Some("smile")
        );
    }

    #[test]
    fn blank_queries_are_blank_whatever_the_spaces_colons_and_underscores() {
        for query in ["", "   ", ":", "_", " _ : ", "::", "\t"] {
            assert!(is_blank(query), "{query:?}");
            assert!(normalise(query).is_empty(), "{query:?}");
            assert!(search(query).is_empty(), "{query:?}");
        }
        for query in ["a", " smile ", "_smile", ":wave:"] {
            assert!(!is_blank(query), "{query:?}");
            assert!(!search(query).is_empty(), "{query:?}");
        }
    }

    #[test]
    fn unknown_queries_find_nothing() {
        assert!(search("zzqxqz").is_empty());
    }

    #[test]
    fn text_emoticons_map_to_their_emoji() {
        assert_eq!(by_emoticon(":)"), Some("\u{1F642}"));
        assert_eq!(by_emoticon("xD"), by_emoticon("XD"));
        assert!(by_emoticon("xD").is_some());
        assert!(by_emoticon("no emoticon").is_none());
        assert!(by_emoticon("a").is_none());
    }

    #[test]
    fn a_text_emoticon_of_a_kept_emoji_is_mapped_once_per_token() {
        let data = json!([
            {"label": "slightly smiling face", "hexcode": "1F642", "emoji": "\u{1F642}",
             "group": 0, "order": 1, "version": 1.0, "emoticon": ":)"},
            {"label": "grinning squinting face", "hexcode": "1F606", "emoji": "\u{1F606}",
             "group": 0, "order": 2, "version": 1.0, "emoticon": ["xD", "XD"]},
            {"label": "newer", "hexcode": "1FAE8", "emoji": SHAKING_FACE,
             "group": 0, "order": 3, "version": 15.0, "emoticon": ":shake:"}
        ]);
        let catalogue = parse(&data.to_string(), "{}").expect("the sample parses");
        assert_eq!(
            catalogue.by_emoticon.get(":)").map(String::as_str),
            Some("\u{1F642}")
        );
        assert_eq!(
            catalogue.by_emoticon.get("XD").map(String::as_str),
            Some("\u{1F606}")
        );
        assert!(!catalogue.by_emoticon.contains_key(":shake:"));
        assert_eq!(catalogue.emoji[0].emoticons, [":)"]);
    }

    #[test]
    fn group_labels_are_not_empty() {
        for group in Group::ALL {
            assert!(!group.label().is_empty(), "{group:?}");
        }
    }
}
