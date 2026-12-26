//! Colour arithmetic of the theme editor and its picker: hue/saturation/value, hex text, WCAG
//! contrast, and the smallest move that makes a colour readable. Pure functions on [`Color`].

use iced::Color;

/// The contrast body text needs on its background (WCAG AA).
pub const TEXT_CONTRAST: f32 = 4.5;
/// The contrast an icon or the outline of a control needs (WCAG AA, non-text).
pub const SHAPE_CONTRAST: f32 = 3.0;
/// How many steps [`readable`] tries on the way to white and to black.
const STEPS: u8 = 64;

/// Pure white and pure black: the two ends [`readable`] moves to.
pub const WHITE: Color = Color::WHITE;
/// See [`WHITE`].
pub const BLACK: Color = Color::BLACK;

/// A colour as hue (0 to 360), saturation and value (0 to 1): the axes of the picker. It keeps the
/// hue of a grey, which red, green and blue cannot say.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hsv {
    /// Hue, in degrees.
    pub h: f32,
    /// Saturation.
    pub s: f32,
    /// Value (brightness).
    pub v: f32,
}

impl Hsv {
    /// The axes of `colour`. A grey has no hue: 0 is given.
    pub fn of(colour: Color) -> Self {
        let (r, g, b) = (colour.r, colour.g, colour.b);
        let max = r.max(g).max(b);
        let delta = max - r.min(g).min(b);
        let h = if delta <= f32::EPSILON {
            0.0
        } else if max == r {
            60.0 * ((g - b) / delta).rem_euclid(6.0)
        } else if max == g {
            60.0 * ((b - r) / delta + 2.0)
        } else {
            60.0 * ((r - g) / delta + 4.0)
        };
        let s = if max <= 0.0 { 0.0 } else { delta / max };
        Self { h, s, v: max }
    }

    /// As [`Hsv::of`], but what `colour` cannot say (the hue of a grey, the saturation of black) is
    /// taken from `self`, so the picker's handles do not jump.
    pub fn moved_to(self, colour: Color) -> Self {
        let next = Self::of(colour);
        Self {
            h: if next.s <= 0.0 { self.h } else { next.h },
            s: if next.v <= 0.0 { self.s } else { next.s },
            v: next.v,
        }
    }

    /// The colour, opaque.
    pub fn colour(self) -> Color {
        let h = self.h.rem_euclid(360.0) / 60.0;
        let (s, v) = (self.s.clamp(0.0, 1.0), self.v.clamp(0.0, 1.0));
        let c = v * s;
        let x = c * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
        let (r, g, b) = match h as u8 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = v - c;
        Color::from_rgb(r + m, g + m, b + m)
    }
}

/// `colour` without its transparency.
pub fn opaque(colour: Color) -> Color {
    Color { a: 1.0, ..colour }
}

/// `colour` with `alpha`.
pub fn with_alpha(colour: Color, alpha: f32) -> Color {
    Color { a: alpha, ..colour }
}

/// The colour `t` (0 to 1) of the way from `a` to `b`. The transparency of `a` is kept.
pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let part = |from: f32, to: f32| (from + (to - from) * t).clamp(0.0, 1.0);
    Color {
        r: part(a.r, b.r),
        g: part(a.g, b.g),
        b: part(a.b, b.b),
        a: a.a,
    }
}

/// `colour` seen over an opaque `below`.
pub fn over(colour: Color, below: Color) -> Color {
    opaque(mix(opaque(below), colour, colour.a))
}

/// The colour as `#rrggbb` (its transparency is not written).
pub fn hex(colour: Color) -> String {
    let [r, g, b, _] = colour.into_rgba8();
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// The colour rounded to the 8-bit channels it is stored with.
pub fn stored(colour: Color) -> Color {
    let [r, g, b, _] = colour.into_rgba8();
    Color::from_rgba8(r, g, b, colour.a)
}

/// The opaque colour a person typed or pasted: 3 or 6 hex digits with or without `#`, or any form a
/// theme file accepts ([`super::custom::parse_color`]).
pub fn typed(text: &str) -> Option<Color> {
    let text = text.trim();
    let digits = text.strip_prefix('#').unwrap_or(text);
    let colour = if matches!(digits.len(), 3 | 6) && digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        super::custom::parse_color(&format!("#{digits}"))
    } else {
        super::custom::parse_color(text)
    };
    colour.map(opaque)
}

/// The relative luminance of a colour (WCAG), from 0 to 1.
pub fn luminance(colour: Color) -> f32 {
    let linear = |c: f32| {
        if c <= 0.040_45 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(colour.r) + 0.7152 * linear(colour.g) + 0.0722 * linear(colour.b)
}

/// The contrast ratio of two colours (WCAG), from 1 to 21.
pub fn contrast(a: Color, b: Color) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Whether dark text reads better than light text on `background`.
pub fn is_light(background: Color) -> bool {
    contrast(BLACK, background) >= contrast(WHITE, background)
}

/// The lowest contrast of `colour` on any of `surfaces`.
fn worst(colour: Color, surfaces: &[Color]) -> f32 {
    let luminance_of = luminance(colour);
    surfaces
        .iter()
        .map(|surface| {
            let other = luminance(*surface);
            (luminance_of.max(other) + 0.05) / (luminance_of.min(other) + 0.05)
        })
        .fold(f32::INFINITY, f32::min)
}

/// `colour`, moved toward white or black by as little as gives a contrast of `target` on every one of
/// `surfaces`. A colour that has it already is given back as it is. When no colour has it (mid-grey
/// surfaces), the better of white and black.
pub fn readable(colour: Color, surfaces: &[Color], target: f32) -> Color {
    let colour = stored(opaque(colour));
    if worst(colour, surfaces) >= target {
        return colour;
    }
    let toward = |end: Color| {
        (1..=STEPS).find_map(|step| {
            let next = stored(mix(colour, end, f32::from(step) / f32::from(STEPS)));
            (worst(next, surfaces) >= target).then(|| (distance(next, colour), next))
        })
    };
    match (toward(WHITE), toward(BLACK)) {
        (Some(light), Some(dark)) => {
            if light.0 <= dark.0 {
                light.1
            } else {
                dark.1
            }
        }
        (Some(only), None) | (None, Some(only)) => only.1,
        (None, None) => {
            if worst(WHITE, surfaces) >= worst(BLACK, surfaces) {
                WHITE
            } else {
                BLACK
            }
        }
    }
}

/// How far apart two colours look, as a rough distance weighted by how the eye sees each channel
/// (0 to 1).
pub fn distance(a: Color, b: Color) -> f32 {
    let square = |x: f32, y: f32| (x - y) * (x - y);
    (0.3 * square(a.r, b.r) + 0.59 * square(a.g, b.g) + 0.11 * square(a.b, b.b)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color::from_rgb8(r, g, b)
    }

    #[test]
    fn hsv_round_trips_every_corner() {
        for colour in [
            rgb(0, 0, 0),
            rgb(255, 255, 255),
            rgb(255, 0, 0),
            rgb(255, 255, 0),
            rgb(0, 255, 0),
            rgb(0, 255, 255),
            rgb(0, 0, 255),
            rgb(255, 0, 255),
            rgb(26, 27, 38),
            rgb(122, 162, 247),
            rgb(200, 30, 31),
        ] {
            assert_eq!(hex(Hsv::of(colour).colour()), hex(colour));
        }
    }

    #[test]
    fn a_grey_keeps_the_hue_the_picker_had() {
        let blue = Hsv::of(rgb(0, 0, 255));
        assert_eq!(blue.moved_to(rgb(90, 90, 90)).h, 240.0);
        let black = blue.moved_to(rgb(0, 0, 0));
        assert_eq!((black.h, black.s, black.v), (240.0, 1.0, 0.0));
    }

    #[test]
    fn typed_accepts_hex_with_and_without_the_hash() {
        for text in ["#7aa2f7", "7aa2f7", " 7AA2F7 ", "rgb(122, 162, 247)"] {
            assert_eq!(typed(text), Some(rgb(122, 162, 247)), "{text}");
        }
        assert_eq!(typed("fff"), Some(rgb(255, 255, 255)));
        assert_eq!(typed("#11223344").map(|c| c.a), Some(1.0));
        for text in ["", "#", "7aa2f", "blue", "é7aa2f", "#ggg"] {
            assert_eq!(typed(text), None, "{text}");
        }
    }

    #[test]
    fn contrast_is_the_wcag_ratio() {
        assert!((contrast(BLACK, WHITE) - 21.0).abs() < 0.01);
        assert!((contrast(rgb(118, 118, 118), WHITE) - 4.54).abs() < 0.01);
    }

    #[test]
    fn readable_leaves_a_readable_colour_alone() {
        assert_eq!(
            readable(rgb(20, 20, 90), &[WHITE], TEXT_CONTRAST),
            rgb(20, 20, 90)
        );
    }

    #[test]
    fn readable_reaches_the_target_on_any_single_surface() {
        for grey in 0..=255u8 {
            for colour in [rgb(255, 0, 0), rgb(grey, grey, grey), rgb(0, 80, 255)] {
                let surface = rgb(grey, grey, grey);
                let out = readable(colour, &[surface], TEXT_CONTRAST);
                assert!(contrast(out, surface) >= TEXT_CONTRAST, "{grey} {out:?}");
            }
        }
    }

    #[test]
    fn readable_keeps_the_hue_when_it_can() {
        let out = Hsv::of(readable(rgb(120, 170, 255), &[WHITE], TEXT_CONTRAST));
        assert!((out.h - 217.0).abs() < 5.0, "{out:?}");
        assert!(out.s > 0.4, "{out:?}");
    }
}
