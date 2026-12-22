use super::*;

#[test]
fn an_open_ime_with_an_empty_preedit_is_not_a_composition() {
    assert!(!preedit_is_open(None));
    assert!(!preedit_is_open(Some(&input_method::Preedit::new())));
}

#[test]
fn a_preedit_with_text_is_a_composition() {
    let preedit = input_method::Preedit {
        content: "a".to_owned(),
        selection: None,
        text_size: None,
    };
    assert!(preedit_is_open(Some(&preedit)));
}

fn mark(shape: MarkShape) -> Mark {
    Mark {
        source: "pills",
        id: 1,
        range: 0..5,
        color: Color::BLACK,
        shape,
    }
}

#[test]
fn a_chip_is_one_rounded_quad_over_its_segment() {
    let fill = Color::WHITE;
    let rect = Rectangle::new(Point::new(10.0, 20.0), Size::new(40.0, 18.0));
    let quads = mark_quads(&mark(MarkShape::Chip { fill, radius: 4.0 }), rect);
    assert_eq!(
        quads,
        vec![MarkQuad {
            bounds: rect,
            radius: 4.0,
            color: fill,
        }]
    );
}

#[test]
fn an_underline_sits_on_the_bottom_edge_of_its_segment() {
    let rect = Rectangle::new(Point::new(10.0, 20.0), Size::new(40.0, 18.0));
    let quads = mark_quads(&mark(MarkShape::Underline), rect);
    assert_eq!(
        quads,
        vec![MarkQuad {
            bounds: Rectangle::new(Point::new(10.0, 36.5), Size::new(40.0, UNDERLINE_THICKNESS),),
            radius: 0.0,
            color: Color::BLACK,
        }]
    );
}

#[test]
fn a_strike_is_a_line_through_the_middle_of_its_segment() {
    let rect = Rectangle::new(Point::new(10.0, 20.0), Size::new(40.0, 18.0));
    let quads = mark_quads(&mark(MarkShape::Strike), rect);
    assert_eq!(
        quads,
        vec![MarkQuad {
            bounds: Rectangle::new(
                Point::new(10.0, 28.25),
                Size::new(40.0, UNDERLINE_THICKNESS),
            ),
            radius: 0.0,
            color: Color::BLACK,
        }]
    );
}

#[test]
fn cleared_styles_reset_every_line_before_the_draws_stop() {
    // Styles on: the lines keep their formats.
    assert!(stays_styled(false, 0, 40));
    // Styles cleared: the draw showed the first 20 lines of 40, so the rest keeps its formats.
    assert!(stays_styled(true, 20, 40));
    // Styles cleared and the last line reached: nothing is left to reset.
    assert!(!stays_styled(true, 40, 40));
}

fn style(start: usize, end: usize, kind: StyleKind) -> rich::Style {
    rich::Style { start, end, kind }
}

fn emphasis(of: &[StyleKind]) -> Emphasis {
    of.iter().fold(Emphasis::default(), |sum, kind| {
        sum.merge(Emphasis::of(*kind))
    })
}

#[test]
fn no_style_or_no_text_gives_no_spans() {
    assert!(line_spans(&[], "abc", 0).is_empty());
    assert!(line_spans(&[style(0, 3, StyleKind::Bold)], "", 0).is_empty());
    assert!(line_spans(&[style(0, 2, StyleKind::Strike)], "ab", 0).is_empty());
    assert!(line_spans(&[style(0, 2, StyleKind::Underline)], "ab", 0).is_empty());
}

#[test]
fn bold_covers_its_bytes_of_the_line() {
    let bold = emphasis(&[StyleKind::Bold]);
    assert_eq!(
        line_spans(&[style(3, 5, StyleKind::Bold)], "ab cd", 0),
        vec![(3..5, bold)]
    );
}

#[test]
fn overlapping_bold_and_italic_merge_where_both_cover() {
    let styles = [style(0, 6, StyleKind::Bold), style(2, 4, StyleKind::Italic)];
    assert_eq!(
        line_spans(&styles, "abcdef", 0),
        vec![
            (0..2, emphasis(&[StyleKind::Bold])),
            (2..4, emphasis(&[StyleKind::Bold, StyleKind::Italic])),
            (4..6, emphasis(&[StyleKind::Bold])),
        ]
    );
}

#[test]
fn multibyte_ranges_are_byte_offsets_of_the_line() {
    // The line starts at byte 10 of the text; "本語" is bytes 6..9 of the line.
    let styles = [style(16, 19, StyleKind::Bold)];
    assert_eq!(
        line_spans(&styles, "日本語", 10),
        vec![(6..9, emphasis(&[StyleKind::Bold]))]
    );
}

#[test]
fn a_range_that_starts_inside_a_character_moves_down_to_its_start() {
    // Bytes 1..4 of "日本" begin inside 日 and end inside 本: they become 0..3.
    assert_eq!(
        line_spans(&[style(1, 4, StyleKind::Bold)], "日本", 0),
        vec![(0..3, emphasis(&[StyleKind::Bold]))]
    );
}

#[test]
fn a_range_across_two_lines_is_cut_for_each_line() {
    // The text is "ab\ncd"; bold on bytes 1..4 covers "b\nc".
    let styles = [style(1, 4, StyleKind::Bold)];
    let bold = emphasis(&[StyleKind::Bold]);
    assert_eq!(line_spans(&styles, "ab", 0), vec![(1..2, bold)]);
    assert_eq!(line_spans(&styles, "cd", 3), vec![(0..1, bold)]);
}

#[test]
fn the_highlighter_gives_each_line_its_own_spans() {
    let settings = vec![style(1, 4, StyleKind::Bold)];
    let mut highlighter = StyleHighlighter::new(&settings);
    let first: Vec<_> = highlighter.highlight_line("ab").collect();
    let second: Vec<_> = highlighter.highlight_line("cd").collect();
    let bold = emphasis(&[StyleKind::Bold]);
    assert_eq!(first, vec![(1..2, bold)]);
    assert_eq!(second, vec![(0..1, bold)]);
    assert_eq!(highlighter.current_line(), 2);
}

#[test]
fn emoji_are_marked_without_any_style_range() {
    // "ok " is 3 bytes, the flag 8 bytes.
    let mut highlighter = StyleHighlighter::new(&Vec::new());
    let spans: Vec<_> = highlighter
        .highlight_line("ok \u{1F1EB}\u{1F1F7}")
        .collect();
    assert_eq!(spans, vec![(3..11, Emphasis::of_emoji())]);
}

#[test]
fn emoji_inside_bold_keep_the_bold_and_take_the_emoji_font() {
    let styles = [style(0, 9, StyleKind::Bold)];
    // "a" then a thumbs up with a skin tone: 1 + 8 bytes.
    assert_eq!(
        line_spans(&styles, "a\u{1F44D}\u{1F3FD}", 0),
        vec![
            (0..1, emphasis(&[StyleKind::Bold])),
            (
                1..9,
                emphasis(&[StyleKind::Bold]).merge(Emphasis::of_emoji())
            ),
        ]
    );
    let colors = StyleColors::default();
    let format = Emphasis::of_emoji().format(Font::default(), &colors);
    assert_eq!(
        format.font.map(|font| font.family),
        Some(crate::theme::fonts::EMOJI.family)
    );
}

#[test]
fn plain_text_has_no_emoji_marks() {
    assert!(line_spans(&[], "plain text", 0).is_empty());
}

#[test]
fn a_link_colour_wins_over_the_muted_one_and_plain_text_has_no_format() {
    let colors = StyleColors {
        link: Color::BLACK,
        muted: Color::WHITE,
        text: Color::BLACK,
    };
    let base = Font::default();
    let link = emphasis(&[StyleKind::Link, StyleKind::Quote]).format(base, &colors);
    assert_eq!(
        link,
        highlighter::Format {
            color: Some(Color::BLACK),
            font: None,
        }
    );
    let quote = emphasis(&[StyleKind::ListMarker]).format(base, &colors);
    assert_eq!(quote.color, Some(Color::WHITE));
    assert_eq!(
        Emphasis::default().format(base, &colors),
        highlighter::Format::default()
    );
}

#[test]
fn bold_and_italic_change_the_font_and_code_is_monospace() {
    let colors = StyleColors::default();
    let base = Font::default();
    let both = emphasis(&[StyleKind::Bold, StyleKind::Italic]).format(base, &colors);
    assert_eq!(
        both.font,
        Some(Font {
            weight: Weight::Bold,
            style: FontStyle::Italic,
            ..base
        })
    );
    let code = emphasis(&[StyleKind::Code]).format(base, &colors);
    assert_eq!(
        code.font,
        Some(Font {
            family: Font::MONOSPACE.family,
            ..base
        })
    );
}

#[test]
fn underline_and_strike_are_marks_in_the_text_colour() {
    let colors = StyleColors {
        link: Color::BLACK,
        muted: Color::BLACK,
        text: Color::WHITE,
    };
    let styles = [
        style(0, 2, StyleKind::Bold),
        style(1, 3, StyleKind::Underline),
        style(4, 5, StyleKind::Strike),
    ];
    assert_eq!(
        style_marks(&styles, &colors),
        vec![
            Mark {
                source: STYLE_SOURCE,
                id: 1,
                range: 1..3,
                color: Color::WHITE,
                shape: MarkShape::Underline,
            },
            Mark {
                source: STYLE_SOURCE,
                id: 2,
                range: 4..5,
                color: Color::WHITE,
                shape: MarkShape::Strike,
            },
        ]
    );
}
