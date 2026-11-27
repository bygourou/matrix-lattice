use super::*;

#[test]
fn themed_is_the_base_when_the_feature_is_off() {
    let mut state = loaded(&[user(true)]);
    state.feature_changed(false);
    let base = light();
    assert_eq!(state.themed(base.clone()), base);
}

#[test]
fn themed_is_the_base_without_an_enabled_theme() {
    let state = loaded(&[user(false)]);
    let base = light();
    assert_eq!(state.themed(base.clone()), base);
}

#[test]
fn an_enabled_theme_changes_its_token() {
    let state = loaded(&[user(true)]);
    let base = light();
    let tokens = state.themed(base.clone());
    assert_eq!(
        tokens.colors.bg_canvas_default,
        custom::parse_color("#111").expect("a colour")
    );
    assert_ne!(tokens, base);
}

#[test]
fn the_cached_stacking_equals_a_fresh_one() {
    let mut state = loaded(&[user(true)]);
    let base = light();
    let fresh = state.themed(base.clone());
    state.set_base_tokens(&base);
    assert_eq!(state.themed(base), fresh);
}

#[test]
fn glass_sets_the_panels_alpha() {
    let state = loaded(&[stored("user-g", "Glass", true, false, GLASS_JSON)]);
    let tokens = state.themed(light());
    assert_eq!(tokens.colors.bg_canvas_default.a, GLASS_ALPHA);
    assert_eq!(tokens.colors.bg_subtle_primary.a, GLASS_ALPHA);
    assert!(tokens.colors.bg_canvas_default.a < 1.0);
}

#[test]
fn glass_keeps_a_translucent_tokens_alpha() {
    const TRANSLUCENT_JSON: &str = r##"{"id":"user-t","name":"Translucent","glass":true,"overrides":[{"token":"cpd-color-bg-canvas-default","value":"rgba(34, 34, 34, 0.5)"}]}"##;
    let state = loaded(&[stored(
        "user-t",
        "Translucent",
        true,
        false,
        TRANSLUCENT_JSON,
    )]);
    let tokens = state.themed(light());
    assert!((tokens.colors.bg_canvas_default.a - 0.5).abs() < 1e-3);
}

#[test]
fn a_prepared_theme_with_its_background_is_glass() {
    let json = custom::to_json(&prepared().theme).expect("json");
    let state = loaded(&[with_background(
        stored("user-p", "Red", true, false, &json),
        "/data/red.jpg",
    )]);
    let tokens = state.themed(light());
    assert!(tokens.colors.bg_canvas_default.a < 1.0);
    assert_eq!(tokens.colors.bg_canvas_default.a, GLASS_ALPHA);
}
