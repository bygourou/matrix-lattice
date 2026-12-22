//! Avatar (W5.3a): a user's or room's picture, or its initials on a decorative colour, with
//! an optional presence dot. Sizes and colours come from the active tokens ([`theme::active`]),
//! read once per [`Avatar::view`] call.
//!
//! Users are circles, rooms and spaces are rounded squares ([`Avatar::square`]). The image is
//! clipped to the shape; the presence dot sits at the bottom right, on a ring of the canvas
//! colour.

#[cfg(not(any(test, feature = "test-util")))]
use std::sync::atomic::{AtomicBool, Ordering};

use crate::theme::fonts::text;
use iced::alignment::{Horizontal, Vertical};
use iced::widget::{container, image, space, stack};
use iced::{Background, Border, Color, ContentFit, Element, Length, widget::image::Handle};

use core_api::MxcUri;

use crate::theme::{self, Tokens};
use crate::widgets::avatar_cache;

/// Whether the streamer mode (W10.7) is on: every avatar is drawn as a plain shape.
#[cfg(not(any(test, feature = "test-util")))]
static STREAMER: AtomicBool = AtomicBool::new(false);

/// Turns the streamer mode on or off for every avatar drawn from now on.
#[cfg(not(any(test, feature = "test-util")))]
pub fn set_streamer_mode(on: bool) {
    STREAMER.store(on, Ordering::Relaxed);
}

/// Whether the streamer mode is on.
#[cfg(not(any(test, feature = "test-util")))]
pub fn streamer_mode() -> bool {
    STREAMER.load(Ordering::Relaxed)
}

// Tests run in parallel and every app test flushes the flag: each test thread gets its own copy,
// so a test never sees the mode another one set. `test-util` gives ui's tests the same flag.
#[cfg(any(test, feature = "test-util"))]
thread_local! {
    static STREAMER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Turns the streamer mode on or off on this thread (tests).
#[cfg(any(test, feature = "test-util"))]
pub fn set_streamer_mode(on: bool) {
    STREAMER.with(|flag| flag.set(on));
}

/// Whether the streamer mode is on on this thread (tests).
#[cfg(any(test, feature = "test-util"))]
pub fn streamer_mode() -> bool {
    STREAMER.with(std::cell::Cell::get)
}

/// Extra-small size (px).
pub const XS: f32 = 16.0;
/// Small size (px).
pub const SM: f32 = 24.0;
/// Medium size (px), the default.
pub const MD: f32 = 32.0;
/// Large size (px).
pub const LG: f32 = 48.0;
/// Extra-large size (px).
pub const XL: f32 = 96.0;

/// Number of decorative colour pairs in the tokens (`bg_decorative_1..6`).
const DECORATIVE_COUNT: usize = 6;
/// FNV-1a 64-bit offset basis.
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
/// FNV-1a 64-bit prime.
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
/// Zero-width joiner: the next character belongs to the same glyph.
const ZWJ: char = '\u{200D}';
/// Regional indicators (flags are pairs of them).
const REGIONAL: std::ops::RangeInclusive<char> = '\u{1F1E6}'..='\u{1F1FF}';
/// Combining enclosing keycap.
const KEYCAP: char = '\u{20E3}';
/// Devanagari virama: the consonant after it joins the one before it.
const DEVANAGARI_VIRAMA: char = '\u{094D}';
/// Devanagari consonants (ka to ha).
const DEVANAGARI_CONSONANTS: std::ops::RangeInclusive<char> = '\u{0915}'..='\u{0939}';
/// Characters that extend the glyph before them: combining marks (Latin, Devanagari, Thai),
/// variation selectors, emoji skin tones and tag characters (subdivision flags).
const EXTENDING: [std::ops::RangeInclusive<char>; 9] = [
    '\u{0300}'..='\u{036F}',   // combining diacritical marks
    '\u{0900}'..='\u{0903}',   // Devanagari signs
    '\u{093A}'..='\u{094F}',   // Devanagari vowel signs and virama
    '\u{0E31}'..='\u{0E31}',   // Thai vowel sign mai han-akat
    '\u{0E34}'..='\u{0E3A}',   // Thai vowel signs and virama
    '\u{0E47}'..='\u{0E4E}',   // Thai tone marks and signs
    '\u{FE00}'..='\u{FE0F}',   // variation selectors
    '\u{1F3FB}'..='\u{1F3FF}', // emoji skin tone modifiers
    '\u{E0020}'..='\u{E007F}', // tag characters
];

/// Presence of a user, shown as a dot on the avatar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    /// Active on a client.
    Online,
    /// Not active.
    Offline,
    /// Away or busy.
    Unavailable,
}

/// An avatar: the image of `id`, or its initials on a decorative colour.
///
/// Build it with [`Avatar::new`] and the setters, then call [`Avatar::view`].
#[derive(Debug, Clone)]
pub struct Avatar {
    id: String,
    name: Option<String>,
    image: Option<Handle>,
    size: f32,
    presence: Option<Presence>,
    square: bool,
}

impl Avatar {
    /// An avatar for the user or room `id`, labelled by `name` when there is one. Medium
    /// size, a circle, no presence.
    pub fn new(id: &str, name: Option<&str>) -> Self {
        Self {
            id: id.to_owned(),
            name: name.map(str::to_owned),
            image: None,
            size: MD,
            presence: None,
            square: false,
        }
    }

    /// Shows `handle` instead of the initials. The image is clipped to the shape.
    pub fn image(mut self, handle: Handle) -> Self {
        self.image = Some(handle);
        self
    }

    /// Shows the picture of `uri` when it is loaded (see [`avatar_cache`]), else the initials.
    /// No URI gives the initials.
    pub fn mxc(mut self, uri: Option<&MxcUri>) -> Self {
        self.image = uri.and_then(|uri| avatar_cache::image(uri.as_str()));
        self
    }

    /// The width and height in pixels (see the size constants of this module).
    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    /// Shows a presence dot at the bottom right.
    pub fn presence(mut self, presence: Presence) -> Self {
        self.presence = Some(presence);
        self
    }

    /// A rounded square (rooms and spaces) instead of a circle (users).
    pub fn square(mut self) -> Self {
        self.square = true;
        self
    }

    /// Renders the avatar. The message type is free: an avatar sends nothing.
    pub fn view<'a, M: 'a>(self) -> Element<'a, M> {
        let tokens = theme::active();
        let radius = if self.square {
            tokens.radius.md
        } else {
            tokens.radius.full
        };
        let size = self.size;
        let body: Element<'a, M> = if streamer_mode() {
            // Neither the picture nor the initials: a plain shape, so the identity stays hidden.
            hidden_body(size, radius, tokens.colors.bg_subtle_primary)
        } else {
            match self.image {
                Some(handle) => image_body(handle, size, radius),
                None => {
                    let index = colour_index(&self.id);
                    let (fill, ink) = decorative_pair(&tokens, index);
                    let label = initials(&self.id, self.name.as_deref());
                    initials_body(&label, size, radius, fill, ink, &tokens)
                }
            }
        };
        match self.presence {
            None => body,
            Some(presence) => {
                let dot = presence_dot(presence, size, &tokens);
                let overlay = container(dot)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_x(Horizontal::Right)
                    .align_y(Vertical::Bottom);
                stack([body, overlay.into()])
                    .width(size)
                    .height(size)
                    .into()
            }
        }
    }
}

/// Diameter of the presence dot: a quarter of the avatar.
pub fn presence_diameter(size: f32) -> f32 {
    size * 0.25
}

/// Width of the ring around the presence dot: a sixteenth of the avatar, at least 1 px.
fn presence_ring(size: f32) -> f32 {
    (size / 16.0).max(1.0)
}

/// The initials of a user or room: the first letter of `name` (trimmed), else the first
/// letter of the local part of `id` (without its sigil `@`, `!`, `#` and the `:server`
/// suffix), uppercased. `?` when both are empty.
pub fn initials(id: &str, name: Option<&str>) -> String {
    let from_name = name.and_then(|name| first_grapheme(name.trim()));
    let from_id = || {
        let without_sigil = id.trim_start_matches(['@', '!', '#']);
        let local = without_sigil.split(':').next().unwrap_or("");
        first_grapheme(local)
    };
    from_name
        .or_else(from_id)
        .map(|grapheme| grapheme.to_uppercase())
        .unwrap_or_else(|| "?".to_owned())
}

/// The first user-perceived character of `text`: its first character, with the combining
/// marks, variation selectors, skin tones, joined emoji and flag pairs that follow it. An
/// approximation of a grapheme cluster, enough for one initial. `None` for blank text.
fn first_grapheme(text: &str) -> Option<String> {
    let chars: Vec<char> = text.trim_start().chars().collect();
    let first = *chars.first()?;
    if REGIONAL.contains(&first) && chars.get(1).is_some_and(|next| REGIONAL.contains(next)) {
        return Some(chars.iter().take(2).collect());
    }
    let mut end = 1;
    while let Some(&next) = chars.get(end) {
        if next == ZWJ {
            // The zero-width joiner glues the next character to this glyph. A blank after it
            // is not joined: the cluster stops before the joiner.
            match chars.get(end + 1) {
                Some(joined) if !joined.is_whitespace() => end += 2,
                _ => break,
            }
        } else if extends(next) || joins_after_virama(chars[end - 1], next) {
            end += 1;
        } else {
            break;
        }
    }
    Some(chars.iter().take(end).collect())
}

/// Whether `c` continues the glyph before it (see [`EXTENDING`]).
fn extends(c: char) -> bool {
    c == KEYCAP || EXTENDING.iter().any(|range| range.contains(&c))
}

/// Whether `next` is a Devanagari consonant that follows the virama `prev` (a conjunct such
/// as kssa, ka + virama + ssa): the two consonants form one glyph.
fn joins_after_virama(prev: char, next: char) -> bool {
    prev == DEVANAGARI_VIRAMA && DEVANAGARI_CONSONANTS.contains(&next)
}

/// The decorative colour index of `id`: FNV-1a of its bytes modulo the number of pairs.
/// Stable across runs and platforms (unlike the std hasher).
pub fn colour_index(id: &str) -> usize {
    let mut hash = FNV_OFFSET;
    for byte in id.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    (hash % DECORATIVE_COUNT as u64) as usize
}

/// The background and text colours of decorative pair `index` (taken modulo the count).
pub fn decorative_pair(tokens: &Tokens, index: usize) -> (Color, Color) {
    let colors = &tokens.colors;
    let pairs = [
        (colors.bg_decorative_1, colors.text_decorative_1),
        (colors.bg_decorative_2, colors.text_decorative_2),
        (colors.bg_decorative_3, colors.text_decorative_3),
        (colors.bg_decorative_4, colors.text_decorative_4),
        (colors.bg_decorative_5, colors.text_decorative_5),
        (colors.bg_decorative_6, colors.text_decorative_6),
    ];
    pairs[index % pairs.len()]
}

/// The presence dot colour.
fn presence_colour(presence: Presence, tokens: &Tokens) -> Color {
    let colors = &tokens.colors;
    match presence {
        Presence::Online => colors.bg_success_rest,
        Presence::Offline => colors.icon_tertiary,
        Presence::Unavailable => colors.text_warning_primary,
    }
}

/// The image, clipped to the shape.
fn image_body<'a, M: 'a>(handle: Handle, size: f32, radius: f32) -> Element<'a, M> {
    let picture = image(handle)
        .width(size)
        .height(size)
        .content_fit(ContentFit::Cover)
        .border_radius(radius);
    container(picture)
        .width(size)
        .height(size)
        .clip(true)
        .style(move |_| container::Style {
            border: Border {
                radius: radius.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into()
}

/// The initials on their decorative background, centred, at half the avatar size.
fn initials_body<'a, M: 'a>(
    label: &str,
    size: f32,
    radius: f32,
    fill: Color,
    ink: Color,
    tokens: &Tokens,
) -> Element<'a, M> {
    let font = crate::theme::fonts::weight(tokens.font.weight_semibold);
    let letters = text(label.to_owned())
        .size(size * 0.5)
        .font(font)
        .color(ink);
    container(letters)
        .width(size)
        .height(size)
        .align_x(Horizontal::Center)
        .align_y(Vertical::Center)
        .style(move |_| container::Style {
            background: Some(Background::Color(fill)),
            border: Border {
                radius: radius.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into()
}

/// The plain shape of a hidden avatar (streamer mode): no picture, no initials.
fn hidden_body<'a, M: 'a>(size: f32, radius: f32, fill: Color) -> Element<'a, M> {
    container(space())
        .width(size)
        .height(size)
        .style(move |_| container::Style {
            background: Some(Background::Color(fill)),
            border: Border {
                radius: radius.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into()
}

/// The presence dot: a filled circle with a ring of the canvas colour, so it reads over the
/// picture.
fn presence_dot<'a, M: 'a>(presence: Presence, size: f32, tokens: &Tokens) -> Element<'a, M> {
    let diameter = presence_diameter(size);
    let fill = presence_colour(presence, tokens);
    let ring = tokens.colors.bg_canvas_default;
    let ring_width = presence_ring(size);
    let radius = tokens.radius.full;
    container(space())
        .width(diameter)
        .height(diameter)
        .style(move |_| container::Style {
            background: Some(Background::Color(fill)),
            border: Border {
                color: ring,
                width: ring_width,
                radius: radius.into(),
            },
            ..container::Style::default()
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALICE: &str = "@alice:example.org";
    const ROOM: &str = "!room:example.org";
    const BOB: &str = "@bob:example.org";

    #[test]
    fn initials_from_display_name() {
        assert_eq!(initials(ALICE, Some("Émile Zola")), "É");
        assert_eq!(initials(ALICE, Some("  bob  ")), "B");
        assert_eq!(initials(ALICE, Some("李雷")), "李");
    }

    #[test]
    fn initials_keep_emoji_whole() {
        assert_eq!(initials(ALICE, Some("\u{1F98A} Fox")), "\u{1F98A}");
        // Red heart with its variation selector.
        assert_eq!(
            initials(ALICE, Some("\u{2764}\u{FE0F} Love")),
            "\u{2764}\u{FE0F}"
        );
        // Technologist: a ZWJ sequence.
        assert_eq!(
            initials(ALICE, Some("\u{1F469}\u{200D}\u{1F4BB} Dev")),
            "\u{1F469}\u{200D}\u{1F4BB}"
        );
        // French flag: a pair of regional indicators.
        assert_eq!(
            initials(ALICE, Some("\u{1F1EB}\u{1F1F7} Paris")),
            "\u{1F1EB}\u{1F1F7}"
        );
    }

    #[test]
    fn initials_fall_back_to_id_localpart() {
        assert_eq!(initials(ALICE, None), "A");
        assert_eq!(initials(ROOM, None), "R");
        assert_eq!(initials(ROOM, Some("   ")), "R");
        assert_eq!(initials("#general:example.org", None), "G");
    }

    #[test]
    fn initials_empty_name_and_id_gives_question_mark() {
        assert_eq!(initials("", None), "?");
        assert_eq!(initials("", Some("")), "?");
        assert_eq!(initials("@", Some("  ")), "?");
    }

    #[test]
    fn initials_local_part_stops_at_the_server_suffix() {
        assert_eq!(initials("@bob:example.org", None), "B");
        assert_eq!(initials("@:example.org", None), "?");
        assert_eq!(initials("!:example.org", Some("")), "?");
    }

    #[test]
    fn initials_keep_combining_marks_with_their_letter() {
        // e followed by a combining acute accent.
        assert_eq!(initials(ALICE, Some("e\u{0301}clair")), "E\u{0301}");
        // Devanagari: ki (vowel sign), kssa (virama and conjunct), ka with anusvara.
        assert_eq!(
            initials(ALICE, Some("\u{0915}\u{093F}")),
            "\u{0915}\u{093F}"
        );
        assert_eq!(
            initials(ALICE, Some("\u{0915}\u{094D}\u{0937}")),
            "\u{0915}\u{094D}\u{0937}"
        );
        assert_eq!(
            initials(ALICE, Some("\u{0915}\u{0902}")),
            "\u{0915}\u{0902}"
        );
        // Thai: ko with a vowel sign, a tone mark and the mai han-akat sign.
        assert_eq!(
            initials(ALICE, Some("\u{0E01}\u{0E34}")),
            "\u{0E01}\u{0E34}"
        );
        assert_eq!(
            initials(ALICE, Some("\u{0E01}\u{0E48}")),
            "\u{0E01}\u{0E48}"
        );
        assert_eq!(
            initials(ALICE, Some("\u{0E01}\u{0E31}")),
            "\u{0E01}\u{0E31}"
        );
    }

    #[test]
    fn initials_keep_emoji_modifiers_and_keycaps_whole() {
        // Thumbs up with a medium-dark skin tone.
        assert_eq!(
            initials(ALICE, Some("\u{1F44D}\u{1F3FD} Ok")),
            "\u{1F44D}\u{1F3FD}"
        );
        // Keycap one: digit, variation selector, combining keycap.
        assert_eq!(
            initials(ALICE, Some("1\u{FE0F}\u{20E3} one")),
            "1\u{FE0F}\u{20E3}"
        );
        // England subdivision flag: black flag, tags, cancel tag.
        assert_eq!(
            initials(
                ALICE,
                Some("\u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F} Eng")
            ),
            "\u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}"
        );
    }

    #[test]
    fn zero_width_joiner_does_not_join_a_blank() {
        // The joiner is dropped when no character follows it to join.
        assert_eq!(initials(ALICE, Some("\u{1F469}\u{200D} Dev")), "\u{1F469}");
        assert_eq!(initials(ALICE, Some("\u{1F469}\u{200D}")), "\u{1F469}");
    }

    #[test]
    fn avatar_colour_index_is_stable() {
        assert_eq!(colour_index(ALICE), 5);
        assert_eq!(colour_index(ROOM), 3);
        assert_eq!(colour_index(BOB), 0);
    }

    #[test]
    fn avatar_colour_index_in_range() {
        for n in 0..1_000 {
            let id = format!("@user{n}:example.org");
            assert!(colour_index(&id) < DECORATIVE_COUNT, "{id}");
        }
    }

    #[test]
    fn presence_dot_diameter_is_quarter_of_size() {
        for size in [XS, SM, MD, LG, XL] {
            assert_eq!(presence_diameter(size), size / 4.0);
        }
    }

    #[test]
    fn streamer_mode_flag_round_trips() {
        assert!(!streamer_mode());
        set_streamer_mode(true);
        assert!(streamer_mode());
        set_streamer_mode(false);
        assert!(!streamer_mode());
    }
}
