use super::*;

use super::super::flow::{EMOJI_PLACEHOLDER, Look, flatten, flatten_look};
use super::super::model::{Block, Doc, Inline};

#[test]
fn scroll_stays_within_the_overflow() {
    assert_eq!(clamp_scroll(-5.0, 100.0, 40.0), 0.0);
    assert_eq!(clamp_scroll(70.0, 100.0, 40.0), 60.0);
    assert_eq!(clamp_scroll(30.0, 100.0, 40.0), 30.0);
    assert_eq!(clamp_scroll(10.0, 20.0, 40.0), 0.0);
}

/// A widget over one paragraph of plain text.
fn widget(text: &str, key: u64) -> DocWidget<'static, ()> {
    let block = Block::Paragraph(vec![Inline::Text {
        text: text.to_owned(),
        style: Style::default(),
        link: None,
        spoiler: None,
    }]);
    let flow = flatten(&Doc::new(vec![block], 0), &|_| false);
    DocWidget::new(
        flow,
        key,
        Arc::new(Tokens::default()),
        Some(Box::new(|_: Target| ())),
        BTreeMap::new(),
    )
}

#[test]
fn a_wheel_scrolls_only_the_code_block_under_the_pointer() {
    let mut state = State::default();
    state.geometry.boxes.push(CodeBox {
        id: 0,
        rect: Rectangle::new(Point::new(0.0, 0.0), Size::new(100.0, 50.0)),
        content: 300.0,
    });
    let bounds = Rectangle::new(Point::new(0.0, 0.0), Size::new(800.0, 600.0));
    let inside = mouse::Cursor::Available(Point::new(10.0, 10.0));
    let outside = mouse::Cursor::Available(Point::new(300.0, 300.0));
    let sideways = mouse::ScrollDelta::Lines { x: -1.0, y: 0.0 };
    let vertical = mouse::ScrollDelta::Lines { x: 0.0, y: -1.0 };
    // Off the block, and a vertical wheel without Shift, go on to the timeline.
    assert!(!scroll_code(&mut state, 8.0, bounds, outside, sideways));
    assert!(!scroll_code(&mut state, 8.0, bounds, inside, vertical));
    // A Shift wheel scrolls the block, and so does a sideways one.
    state.modifiers = keyboard::Modifiers::SHIFT;
    assert!(scroll_code(&mut state, 8.0, bounds, inside, vertical));
    state.modifiers = keyboard::Modifiers::empty();
    assert!(scroll_code(&mut state, 8.0, bounds, inside, sideways));
    assert_eq!(state.code_scroll.get(&0), Some(&(2.0 * LINE_STEP)));
    // The block shows 84 px of its 300 px of content, so the last offset is 216 and it stops.
    let far = mouse::ScrollDelta::Pixels { x: -1000.0, y: 0.0 };
    assert!(scroll_code(&mut state, 8.0, bounds, inside, far));
    assert!(!scroll_code(&mut state, 8.0, bounds, inside, far));
}

#[test]
fn a_hidden_spoiler_draws_no_glyphs() {
    assert_eq!(
        glyph_color(&Role::Hidden(0), Color::BLACK),
        Color::TRANSPARENT
    );
    assert_eq!(glyph_color(&Role::Text, Color::BLACK), Color::BLACK);
}

#[test]
fn a_new_document_clears_the_selection_and_the_code_scroll() {
    let mut state = State::default();
    let first = widget("alpha", 1);
    first.prepare(&mut state, 300.0);
    state.selection = Some(select_all(&first.flow.lines));
    state.code_scroll.insert(0, 20.0);
    widget("beta", 2).prepare(&mut state, 300.0);
    assert_eq!(state.selection, None);
    assert!(state.code_scroll.is_empty());
}

#[test]
fn a_selection_survives_a_width_change_and_cuts_the_rows_again() {
    let mut state = State::default();
    let doc = widget("alpha beta gamma", 1);
    doc.prepare(&mut state, 300.0);
    let selection = select_all(&doc.flow.lines);
    state.selection = Some(selection);
    doc.prepare(&mut state, 60.0);
    assert_eq!(state.selection, Some(selection));
    let built = state.built.as_ref().expect("built");
    assert_eq!(built.rows[0].cuts, vec![0, 16]);
    assert_eq!(built.width, 60.0);
}

#[test]
fn an_unbounded_width_is_the_natural_width_of_the_rows() {
    let mut state = State::default();
    let doc = widget("a line long enough that a narrow column would wrap it", 1);
    let natural = doc.natural_width(&mut state);
    assert!(natural > 100.0, "natural width {natural}");
    // The text fits in that width without wrapping: one row high.
    doc.prepare(&mut state, natural);
    let one_line = state.geometry.height;
    doc.prepare(&mut state, 60.0);
    assert!(state.geometry.height > one_line);
}

/// The pieces of the first row of a paragraph holding a user pill, drawn with `look`.
fn pill_pieces(look: Look) -> Vec<Piece> {
    let pill = Block::Paragraph(vec![
        Inline::Pill {
            kind: super::super::model::PillKind::User,
            label: "Alice".to_owned(),
            href: "https://matrix.to/#/@alice:example.org".to_owned(),
        },
        Inline::Text {
            text: " hi".to_owned(),
            style: Style::default(),
            link: None,
            spoiler: None,
        },
    ]);
    let flow = flatten_look(
        &Doc::new(vec![pill], 0),
        &|_| false,
        &|_| false,
        &|_| false,
        look,
    );
    spans_of(
        &Tokens::default(),
        &flow.rows[0],
        &[],
        14.0,
        &BTreeMap::new(),
    )
    .1
}

#[test]
fn a_room_mention_pill_is_drawn_as_a_chip_without_a_target() {
    // The `@room` of a message that mentions the room: the accent-subtle chip of every pill,
    // and no link under it to open.
    let pill = Block::Paragraph(vec![Inline::Pill {
        kind: super::super::model::PillKind::RoomMention,
        label: "@room".to_owned(),
        href: String::new(),
    }]);
    let flow = flatten_look(
        &Doc::new(vec![pill], 0),
        &|_| false,
        &|_| false,
        &|_| false,
        Look::default(),
    );
    let (_, pieces) = spans_of(
        &Tokens::default(),
        &flow.rows[0],
        &[],
        14.0,
        &BTreeMap::new(),
    );
    assert_eq!(pieces.len(), 1, "no avatar placeholder before the chip");
    assert!(pieces[0].target.is_none(), "{:?}", pieces[0].target);
    assert_eq!(
        pieces[0].background,
        Some(Tokens::default().colors.bg_accent_subtle)
    );
}

#[test]
fn a_pill_avatar_is_a_badge_over_its_placeholder_when_the_switch_is_on() {
    let pieces = pill_pieces(Look::default());
    let badge = pieces[0].badge.as_ref().expect("the avatar of the pill");
    assert_eq!(pieces[0].range, 0..EMOJI_PLACEHOLDER.len());
    let tokens = Tokens::default();
    let (background, foreground) =
        avatar::decorative_pair(&tokens, avatar::colour_index("@alice:example.org"));
    assert_eq!(badge.background, background);
    assert_eq!(badge.foreground, foreground);
    // The label of the pill follows its avatar, and carries no badge.
    assert!(pieces[1].badge.is_none());
    assert_eq!(
        pieces[1].target,
        Some(Target::Href(
            "https://matrix.to/#/@alice:example.org".to_owned()
        ))
    );
}

#[test]
fn no_pill_has_an_avatar_when_the_switch_is_off() {
    let look = Look {
        pill_avatar: false,
        ..Look::default()
    };
    assert!(pill_pieces(look).iter().all(|piece| piece.badge.is_none()));
}

#[test]
fn a_toggle_is_drawn_with_its_label_and_clicks_its_block() {
    let code = Block::Code {
        language: None,
        text: (1..=6)
            .map(|n| format!("line {n}"))
            .collect::<Vec<_>>()
            .join("\n"),
        highlight: None,
    };
    let look = Look {
        collapse_code: true,
        ..Look::default()
    };
    let flow = flatten_look(
        &Doc::new(vec![code], 0),
        &|_| false,
        &|_| false,
        &|_| false,
        look,
    );
    let toggle_row = flow.rows.last().expect("the toggle row");
    let Some(Role::Toggle { id, expanded }) = toggle_row.runs.first().map(|run| &run.role) else {
        panic!("the last row is the toggle");
    };
    assert!(!expanded);
    let (spans, pieces) = spans_of(&Tokens::default(), toggle_row, &[], 14.0, &BTreeMap::new());
    assert_eq!(&*spans[0].text, toggle_label(false));
    assert_eq!(pieces[0].target, Some(Target::CodeToggle(*id)));
    assert_ne!(toggle_label(true), toggle_label(false));
}

/// The text and font of each span of one paragraph of `inlines`, with its pieces.
fn paragraph_spans(inlines: Vec<Inline>) -> (Vec<(String, Option<iced::Font>)>, Vec<Piece>) {
    let flow = flatten(&Doc::new(vec![Block::Paragraph(inlines)], 0), &|_| false);
    let (spans, pieces) = spans_of(
        &Tokens::default(),
        &flow.rows[0],
        &[],
        14.0,
        &BTreeMap::new(),
    );
    let texts = spans
        .iter()
        .map(|span| (String::from(&*span.text), span.font))
        .collect();
    (texts, pieces)
}

fn plain(text: &str, link: Option<&str>) -> Inline {
    Inline::Text {
        text: text.to_owned(),
        style: Style::default(),
        link: link.map(str::to_owned),
        spoiler: None,
    }
}

#[test]
fn emoji_runs_are_drawn_in_the_emoji_font_and_the_text_around_them_is_not() {
    let (spans, _) = paragraph_spans(vec![plain("hi 👍🏽 ok", None)]);
    let emoji: Vec<(String, bool)> = spans
        .into_iter()
        .map(|(text, font)| (text, font == Some(fonts::EMOJI)))
        .collect();
    assert_eq!(
        emoji,
        vec![
            ("hi ".to_owned(), false),
            ("👍🏽".to_owned(), true),
            (" ok".to_owned(), false),
        ]
    );
}

#[test]
fn a_zwj_family_and_a_flag_are_one_emoji_span_each() {
    let family = "👨\u{200D}👩\u{200D}👧";
    let flag = "🇫🇷";
    let (spans, _) = paragraph_spans(vec![plain(&format!("{family}{flag}"), None)]);
    let texts: Vec<&str> = spans.iter().map(|(text, _)| text.as_str()).collect();
    assert_eq!(texts, vec![family, flag]);
    assert!(spans.iter().all(|(_, font)| *font == Some(fonts::EMOJI)));
}

#[test]
fn a_link_keeps_its_target_on_each_fragment_of_its_emoji() {
    let url = "https://example.org/x";
    let (spans, pieces) = paragraph_spans(vec![plain("a🦀b", Some(url))]);
    assert_eq!(spans.len(), 3);
    assert_eq!(pieces.len(), spans.len());
    assert_eq!(spans[1].1, Some(fonts::EMOJI));
    // The pieces still say where each span is: they cover the run byte for byte.
    let ranges: Vec<_> = pieces.iter().map(|piece| piece.range.clone()).collect();
    assert_eq!(ranges, vec![0..1, 1..5, 5..6]);
    assert!(
        pieces
            .iter()
            .all(|piece| piece.target == Some(Target::Href(url.to_owned())))
    );
}

#[test]
fn text_without_emoji_is_one_span_in_the_text_font() {
    let (spans, pieces) = paragraph_spans(vec![plain("plain text", None)]);
    assert_eq!(spans.len(), 1);
    assert_eq!(pieces.len(), 1);
    assert_ne!(spans[0].1, Some(fonts::EMOJI));
}

/// The relative luminance of a colour, as WCAG defines it.
fn luminance(colour: Color) -> f32 {
    let linear = |v: f32| {
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(colour.r) + 0.7152 * linear(colour.g) + 0.0722 * linear(colour.b)
}

/// The WCAG contrast ratio of two colours, from 1 to 21.
fn contrast(a: Color, b: Color) -> f32 {
    let (x, y) = (luminance(a), luminance(b));
    let (light, dark) = if x > y { (x, y) } else { (y, x) };
    (light + 0.05) / (dark + 0.05)
}

#[test]
fn code_tokens_are_distinct_and_readable_in_both_themes() {
    use super::super::model::Token;
    let tokens = [
        Token::Keyword,
        Token::String,
        Token::Number,
        Token::Function,
        Token::Type,
        Token::Comment,
    ];
    for theme in [Tokens::light(), Tokens::dark()] {
        // The code background is the darker of the two greys a block can sit on: the worst case.
        let background = theme.colors.bg_subtle_secondary;
        for (index, &token) in tokens.iter().enumerate() {
            let colour = super::helpers::token_color(&theme, token);
            let ratio = contrast(colour, background);
            assert!(
                ratio >= 4.5,
                "{token:?} is {ratio:.2}:1 on the code background"
            );
            for &other in &tokens[index + 1..] {
                assert_ne!(
                    colour,
                    super::helpers::token_color(&theme, other),
                    "{token:?} and {other:?} share a colour"
                );
            }
        }
    }
}
