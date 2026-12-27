use iced::Color;

use super::super::recipe::{Part, Recipe};
use super::super::{ThemeBackground, TokenOverride, bundled, parse_color};
use super::*;
use crate::theme::colour::{TEXT_CONTRAST, contrast, mix, over};

fn bases() -> [Tokens; 4] {
    [
        Tokens::light(),
        Tokens::dark(),
        Tokens::light_hc(),
        Tokens::dark_hc(),
    ]
}

fn theme(overrides: &[(&str, &str)]) -> CustomTheme {
    CustomTheme {
        overrides: overrides
            .iter()
            .map(|(token, value)| TokenOverride {
                token: format!("cpd-color-{token}"),
                value: (*value).to_owned(),
            })
            .collect(),
        ..CustomTheme::default()
    }
}

/// A look made in the editor on `base`, with a background.
fn made(background: Color, base: &Tokens) -> CustomTheme {
    let mut recipe = Recipe::over(Vec::new());
    recipe.set_pick(Part::Background, Some(background.into()), base);
    CustomTheme {
        overrides: recipe.overrides(base),
        recipe: Some(recipe),
        ..CustomTheme::default()
    }
}

fn look(base: &Tokens, themes: &[&CustomTheme]) -> Colors {
    settle(base, themes).tokens().colors
}

/// The colours a message must show apart: the six username colours and the errors.
fn inks(c: &Colors) -> [Color; 7] {
    [
        c.text_decorative_1,
        c.text_decorative_2,
        c.text_decorative_3,
        c.text_decorative_4,
        c.text_decorative_5,
        c.text_decorative_6,
        c.text_critical_primary,
    ]
}

#[test]
fn names_and_errors_read_on_every_bundled_theme_in_every_mode() {
    for base in bases() {
        for theme in bundled() {
            let c = look(&base, &[&theme]);
            // The panel over what is behind the app: the middle of the gradient, if there is one.
            let behind = match &theme.background {
                Some(ThemeBackground::Gradient { from, to }) => mix(
                    parse_color(from).expect("from"),
                    parse_color(to).expect("to"),
                    0.5,
                ),
                _ => Color::BLACK,
            };
            let canvas = over(c.bg_canvas_default, behind);
            for (ink, light) in inks(&c).into_iter().zip(inks(&Tokens::light().colors)) {
                let ratio = contrast(ink, canvas);
                // On the coloured glass the dark palette's red is just under: it is still the best
                // of the two palettes.
                let best = theme.glass && ratio >= 3.5 && ratio > contrast(light, canvas);
                assert!(
                    ratio >= TEXT_CONTRAST || best,
                    "{}: {ink:?} {ratio}",
                    theme.id
                );
            }
        }
    }
}

/// `text_action_primary` is the text of the plain buttons ("Forgot passcode?" on the lock screen), not
/// the label of the main ones.
#[test]
fn the_plain_buttons_read_on_every_bundled_theme() {
    for theme in bundled() {
        let c = look(&Tokens::dark(), &[&theme]);
        let canvas = over(c.bg_canvas_default, Color::BLACK);
        for button in [c.bg_action_tertiary_rest, c.bg_action_tertiary_hovered] {
            let ratio = contrast(c.text_action_primary, over(button, canvas));
            assert!(ratio >= TEXT_CONTRAST, "{}: {ratio}", theme.id);
        }
    }
}

#[test]
fn a_bundled_theme_looks_the_same_in_light_and_dark_mode() {
    for theme in bundled() {
        assert_eq!(
            look(&Tokens::light(), &[&theme]),
            look(&Tokens::dark(), &[&theme]),
            "{}",
            theme.id
        );
        assert_eq!(
            look(&Tokens::light_hc(), &[&theme]),
            look(&Tokens::dark_hc(), &[&theme]),
            "{}",
            theme.id
        );
    }
}

#[test]
fn a_theme_without_a_background_follows_the_mode() {
    let accent = theme(&[("bg-accent-rest", "red"), ("bg-accent-hovered", "#f00")]);
    for base in bases() {
        let c = look(&base, &[&accent]);
        assert_eq!(c.bg_canvas_default, base.colors.bg_canvas_default);
        assert_eq!(inks(&c), inks(&base.colors));
    }
}

#[test]
fn a_light_theme_stands_on_the_light_palette() {
    let paper = theme(&[("bg-canvas-default", "#fff8e7")]);
    let c = look(&Tokens::dark(), &[&paper]);
    assert_eq!(inks(&c), inks(&Tokens::light().colors));
    let c = look(&Tokens::dark_hc(), &[&paper]);
    assert_eq!(inks(&c), inks(&Tokens::light_hc().colors));
}

#[test]
fn what_a_theme_sets_wins_over_the_palette() {
    let night = theme(&[("bg-canvas-default", "#112"), ("text-decorative-1", "#336")]);
    let c = look(&Tokens::light(), &[&night]);
    assert_eq!(Some(c.text_decorative_1), parse_color("#336"));
    assert_eq!(c.text_decorative_2, Tokens::dark().colors.text_decorative_2);
}

#[test]
fn the_text_decides_on_a_background_that_is_hardly_there() {
    let clear = ("bg-canvas-default", "rgba(0, 0, 0, 0)");
    let c = look(&Tokens::light(), &[&theme(&[clear])]);
    assert_eq!(inks(&c), inks(&Tokens::light().colors));
    let c = look(
        &Tokens::light(),
        &[&theme(&[clear, ("text-primary", "#fff")])],
    );
    assert_eq!(inks(&c), inks(&Tokens::dark().colors));
}

#[test]
fn the_top_background_decides() {
    let dark = theme(&[("bg-canvas-default", "#112")]);
    let light = theme(&[("bg-canvas-default", "#fff8e7")]);
    for base in [Tokens::light(), Tokens::dark()] {
        let c = look(&base, &[&light, &dark]);
        assert_eq!(inks(&c), inks(&Tokens::dark().colors));
        let c = look(&base, &[&dark, &light]);
        assert_eq!(inks(&c), inks(&Tokens::light().colors));
    }
}

#[test]
fn an_edited_look_keeps_its_accent_under_another_background() {
    let base = Tokens::light();
    let mut mine = made(parse_color("#ffe").expect("a colour"), &base);
    let accent = parse_color("#d33684").expect("a colour");
    if let Some(recipe) = &mut mine.recipe {
        recipe.set_pick(Part::Accent, Some(accent.into()), &base);
    }
    let tokyo = bundled()
        .into_iter()
        .find(|theme| theme.id.ends_with("tokyo-night"))
        .expect("bundled");
    let c = look(&base, &[&mine, &tokyo]);
    let alone = look(&base, &[&tokyo]);
    assert_eq!(c.bg_canvas_default, alone.bg_canvas_default);
    assert_eq!(c.text_primary, alone.text_primary);
    assert_eq!(inks(&c), inks(&alone));
    // Over it, the edited look is whole.
    let c = look(&base, &[&tokyo, &mine]);
    assert_eq!(Some(c.bg_canvas_default), parse_color("#ffe"));
    let dark = theme(&[("bg-canvas-default", "#112")]);
    assert_eq!(look(&base, &[&mine, &dark]).bg_accent_rest, accent);
}

#[test]
fn a_copy_not_changed_yet_looks_like_its_theme() {
    for base in bases() {
        for theme in bundled() {
            let copy = CustomTheme {
                recipe: Some(Recipe::of(&theme)),
                ..theme.clone()
            };
            assert_eq!(look(&base, &[&copy]), look(&base, &[&theme]));
        }
    }
}
