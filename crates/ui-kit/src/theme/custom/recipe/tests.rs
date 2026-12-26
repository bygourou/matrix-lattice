use super::*;
use crate::theme::colour::hex;
use crate::theme::custom::{bundled, from_json, to_json, to_shared_json};

fn bases() -> [Tokens; 4] {
    [
        Tokens::light(),
        Tokens::dark(),
        Tokens::light_hc(),
        Tokens::dark_hc(),
    ]
}

/// The look of `recipe` on `under`.
fn look(recipe: &Recipe, under: &Tokens) -> Colors {
    let theme = CustomTheme {
        recipe: Some(recipe.clone()),
        ..CustomTheme::default()
    };
    apply(under, &[&resolved(&theme, under)]).colors
}

fn empty() -> Recipe {
    Recipe::over(Vec::new())
}

fn picked(part: Part, colour: [u8; 3], under: &Tokens) -> Recipe {
    let mut recipe = empty();
    recipe.set_pick(part, Some(Pick(colour)), under);
    recipe
}

#[test]
fn a_theme_without_a_choice_looks_the_same_in_every_mode() {
    for theme in bundled() {
        let recipe = Recipe::of(&theme);
        assert!(recipe.is_empty());
        for base in bases() {
            assert_eq!(recipe.overrides(&base), theme.overrides, "{}", theme.id);
        }
    }
}

#[test]
fn a_choice_reset_gives_the_theme_back() {
    let base = Tokens::light();
    for theme in bundled() {
        let mut recipe = Recipe::of(&theme);
        for part in Part::ALL {
            recipe.set_pick(part, Some(Pick([200, 100, 50])), &base);
            assert_ne!(recipe.overrides(&base), theme.overrides);
            recipe.set_pick(part, None, &base);
        }
        recipe.set_contrast(Some(80));
        recipe.set_contrast(None);
        assert_eq!(recipe.overrides(&base), theme.overrides);
    }
}

#[test]
fn a_background_gives_the_same_look_in_both_modes() {
    for colour in [[0, 0, 0], [255, 255, 255], [128, 128, 128], [250, 240, 0]] {
        let light = picked(Part::Background, colour, &Tokens::light());
        let c = look(&light, &Tokens::light());
        assert_eq!(c.bg_canvas_default, Pick(colour).colour());
        assert!(contrast(c.text_primary, c.bg_canvas_default) >= TEXT_CONTRAST);
        // The text stays readable in the other mode too, on the same background.
        let c = look(&light, &Tokens::dark());
        assert_eq!(c.bg_canvas_default, Pick(colour).colour());
        assert!(contrast(c.text_primary, c.bg_canvas_default) >= TEXT_CONTRAST);
    }
}

#[test]
fn an_accent_alone_follows_the_light_and_dark_modes() {
    let recipe = picked(Part::Accent, [26, 35, 126], &Tokens::light());
    for base in bases() {
        let c = look(&recipe, &base);
        assert_eq!(c.bg_canvas_default, base.colors.bg_canvas_default);
        assert_eq!(c.text_primary, base.colors.text_primary);
        assert_eq!(hex(c.bg_action_primary_rest), "#1a237e");
        assert!(contrast(c.text_action_accent, c.bg_canvas_default) >= TEXT_CONTRAST);
        assert!(contrast(c.text_on_solid_primary, c.bg_action_primary_rest) >= TEXT_CONTRAST);
    }
}

#[test]
fn a_text_is_exact_where_it_was_chosen_and_readable_in_the_other_mode() {
    let brown = [70, 40, 20];
    let recipe = picked(Part::Text, brown, &Tokens::light());
    let c = look(&recipe, &Tokens::light());
    assert_eq!(c.text_primary, Pick(brown).colour());
    let c = look(&recipe, &Tokens::dark());
    assert!(contrast(c.text_primary, c.bg_canvas_default) >= TEXT_CONTRAST);
}

#[test]
fn a_choice_made_in_the_other_mode_keeps_the_shown_text() {
    let mut recipe = picked(Part::Text, [70, 40, 20], &Tokens::light());
    let dark = Tokens::dark();
    let shown = look(&recipe, &dark).text_primary;
    recipe.set_pick(Part::Accent, Some(Pick([200, 0, 0])), &dark);
    assert_eq!(look(&recipe, &dark).text_primary, shown);
}

#[test]
fn an_unreadable_text_is_kept_as_asked() {
    let base = Tokens::light();
    let mut recipe = picked(Part::Background, [255, 255, 255], &base);
    recipe.set_pick(Part::Text, Some(Pick([240, 240, 240])), &base);
    let c = look(&recipe, &base);
    assert_eq!(hex(c.text_primary), "#f0f0f0");
    // The quieter text and the lines stay visible.
    assert!(contrast(c.text_secondary, c.bg_canvas_default) >= 4.0);
    assert_ne!(hex(c.bg_subtle_primary), "#ffffff");
}

#[test]
fn an_accent_leaves_the_other_colours_of_a_theme() {
    let base = Tokens::dark();
    for theme in bundled() {
        let before = apply(&base, &[&theme]).colors;
        let mut recipe = Recipe::of(&theme);
        recipe.set_pick(Part::Accent, Some(Pick([214, 51, 132])), &base);
        let after = look(&recipe, &base);
        assert_eq!(after.bg_canvas_default, before.bg_canvas_default);
        assert_eq!(after.text_primary, before.text_primary);
        assert_eq!(after.text_link_external, before.text_link_external);
        assert_eq!(hex(after.bg_accent_rest), "#d63384");
    }
}

#[test]
fn a_hand_typed_token_wins_over_the_choices() {
    let base = Tokens::light();
    let mut recipe = picked(Part::Background, [20, 20, 40], &base);
    let typed = |token: &str| TokenOverride {
        token: token.to_owned(),
        value: "#ff0000".to_owned(),
    };
    recipe.manual = vec![typed("cpd-color-bg-canvas-default")];
    let c = look(&recipe, &base);
    assert_eq!(hex(c.bg_canvas_default), "#ff0000");
    // A scale colour gives its value to the tokens that follow it.
    recipe.manual = vec![typed("--cpd-color-gray-1400")];
    let c = look(&recipe, &base);
    assert_eq!(hex(c.text_primary), "#ff0000");
    assert_eq!(hex(c.icon_primary), "#ff0000");
}

#[test]
fn contrast_moves_the_panels_only() {
    let base = Tokens::light();
    let distance_at = |value: u8| {
        let mut recipe = empty();
        recipe.set_contrast(Some(value));
        let c = look(&recipe, &base);
        assert_eq!(c.bg_canvas_default, base.colors.bg_canvas_default);
        assert_eq!(c.text_primary, base.colors.text_primary);
        assert!(contrast(c.text_secondary, c.bg_subtle_primary) >= 4.4);
        contrast(c.bg_subtle_primary, c.bg_canvas_default)
    };
    assert!((distance_at(0) - 1.0).abs() < 0.01);
    assert!(distance_at(100) > distance_at(50) && distance_at(50) > distance_at(20));
}

#[test]
fn transparency_and_plain_change_the_panes() {
    let base = Tokens::dark();
    let glass = bundled()
        .into_iter()
        .find(|theme| theme.id == "bundled:vibrant-glass")
        .unwrap();
    let mut recipe = Recipe::of(&glass);
    recipe.set_transparency(Some(40));
    assert!((look(&recipe, &base).bg_canvas_default.a - 0.6).abs() < 0.01);
    recipe.set_transparency(None);
    recipe.set_pick(Part::Background, Some(Pick([30, 0, 60])), &base);
    assert!((look(&recipe, &base).bg_canvas_default.a - 0.5).abs() < 0.01);
    recipe.plain = true;
    assert_eq!(look(&recipe, &base).bg_canvas_default.a, 1.0);
}

#[test]
fn a_saved_recipe_reads_back_the_same() {
    let base = Tokens::light();
    let mut recipe = Recipe::of(&bundled()[1]);
    recipe.set_pick(Part::Background, Some(Pick([1, 2, 3])), &base);
    recipe.set_contrast(Some(70));
    let theme = CustomTheme {
        id: "x".to_owned(),
        name: "Mine".to_owned(),
        overrides: recipe.overrides(&base),
        recipe: Some(recipe),
        ..CustomTheme::default()
    };
    let text = to_json(&theme).unwrap();
    assert_eq!(from_json(&text).unwrap(), theme);
    let shared = from_json(&to_shared_json(&theme, "Mine").unwrap()).unwrap();
    assert_eq!(shared.recipe, theme.recipe);
    assert_eq!(shared.overrides, theme.overrides);
}

#[test]
fn a_shared_theme_has_no_path() {
    let theme = CustomTheme {
        id: "0123".to_owned(),
        overrides: bundled()[0].overrides.clone(),
        background: Some(crate::theme::custom::ThemeBackground::File(
            "/home/someone/themes/a.png".into(),
        )),
        ..CustomTheme::default()
    };
    let text = to_shared_json(&theme, "Mine").unwrap();
    assert!(
        !text.contains("someone") && !text.contains("0123"),
        "{text}"
    );
}

#[test]
fn a_recipe_from_outside_is_dropped_when_it_is_out_of_bounds() {
    let read = |recipe: &str| {
        let text = format!(
            r##"{{"id":"x","name":"x","overrides":[{{"token":"cpd-color-gray-100","value":"#000"}}],"recipe":{recipe}}}"##
        );
        from_json(&text).expect("the theme itself reads").recipe
    };
    assert!(read(r##"{"version":1,"accent":"#ff0000"}"##).is_some());
    let many = format!(
        r#"{{"version":1,"own":[{}]}}"#,
        vec![r#"{"token":"a","value":"b"}"#; MAX_TOKENS + 1].join(",")
    );
    for bad in [
        r##"{"version":2,"accent":"#ff0000"}"##,
        r#"{"version":1,"accent":"red"}"#,
        r#"{"version":1,"contrast":101}"#,
        r#"{"version":1,"contrast":-1}"#,
        r#"{"version":1,"transparency":100}"#,
        r#"{"version":1,"transparency":0}"#,
        r#""a text""#,
        "null",
        "[1,2]",
        many.as_str(),
    ] {
        assert!(read(bad).is_none(), "{:.60}", bad);
    }
}
