use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use super::super::select::{Pos, Selection, copy_text, selected_text};
use super::*;

fn run(text: &str) -> Inline {
    Inline::Text {
        text: text.to_owned(),
        style: Style::default(),
        link: None,
        spoiler: None,
    }
}

fn spoiler(text: &str, id: u32) -> Inline {
    Inline::Text {
        text: text.to_owned(),
        style: Style::default(),
        link: None,
        spoiler: Some(id),
    }
}

fn para(text: &str) -> Block {
    Block::Paragraph(vec![run(text)])
}

fn doc(blocks: Vec<Block>) -> Doc {
    Doc::new(blocks, 0)
}

fn hide_all(_: u32) -> bool {
    false
}

fn texts(flow: &Flow) -> Vec<String> {
    flow.lines.iter().map(|line| line.text.clone()).collect()
}

fn whole(flow: &Flow) -> Selection {
    let last = flow.lines.len().saturating_sub(1);
    Selection {
        anchor: Pos { line: 0, byte: 0 },
        focus: Pos {
            line: last,
            byte: flow.lines.get(last).map_or(0, |line| line.text.len()),
        },
    }
}

#[test]
fn a_paragraph_is_one_row_with_its_runs() {
    let flow = flatten(&doc(vec![para("hello")]), &hide_all);
    assert_eq!(flow.rows.len(), 1);
    assert_eq!(flow.rows[0].runs[0].text, "hello");
    assert_eq!(flow.rows[0].gap, Gap::None);
    assert_eq!(flow.lines[0].block, 0);
}

#[test]
fn breaks_split_a_paragraph_without_a_gap() {
    let block = Block::Paragraph(vec![run("one"), Inline::Break, run("two")]);
    let flow = flatten(&doc(vec![block]), &hide_all);
    assert_eq!(texts(&flow), vec!["one", "two"]);
    assert_eq!(flow.rows[1].gap, Gap::None);
}

#[test]
fn a_trailing_break_adds_no_row() {
    let block = Block::Paragraph(vec![run("a"), Inline::Break]);
    assert_eq!(texts(&flatten(&doc(vec![block]), &hide_all)), vec!["a"]);
}

#[test]
fn blocks_are_separated_by_large_gaps() {
    let flow = flatten(&doc(vec![para("a"), para("b")]), &hide_all);
    let gaps: Vec<Gap> = flow.rows.iter().map(|row| row.gap).collect();
    assert_eq!(gaps, vec![Gap::None, Gap::Large]);
    assert_eq!(flow.lines[1].block, 1);
}

#[test]
fn list_items_show_their_marker_on_their_first_row_only() {
    let list = Block::List {
        ordered: true,
        start: Some(3),
        items: vec![vec![para("a"), para("b")], vec![para("c")]],
    };
    let flow = flatten(&doc(vec![list]), &hide_all);
    assert_eq!(texts(&flow), vec!["a", "b", "c"]);
    let prefixes: Vec<&str> = flow.lines.iter().map(|l| l.prefix.as_str()).collect();
    assert_eq!(prefixes, vec!["3. ", "", "4. "]);
    let gaps: Vec<Gap> = flow.rows.iter().map(|row| row.gap).collect();
    assert_eq!(gaps, vec![Gap::None, Gap::Small, Gap::Small]);
}

#[test]
fn an_item_starting_with_a_nested_list_shows_both_markers_on_one_row() {
    let inner = Block::List {
        ordered: true,
        start: None,
        items: vec![vec![para("x")]],
    };
    let outer = Block::List {
        ordered: false,
        start: None,
        items: vec![vec![inner]],
    };
    let flow = flatten(&doc(vec![outer]), &hide_all);
    assert_eq!(flow.rows.len(), 1);
    assert_eq!(flow.lines[0].prefix, "\u{2022} 1. ");
    assert_eq!(flow.rows[0].frames.len(), 2);
}

#[test]
fn an_empty_item_still_has_a_marker_row() {
    let list = Block::List {
        ordered: false,
        start: None,
        items: vec![vec![]],
    };
    let flow = flatten(&doc(vec![list]), &hide_all);
    assert_eq!(flow.rows.len(), 1);
    assert_eq!(flow.lines[0].prefix, "\u{2022} ");
    assert!(flow.rows[0].runs.is_empty());
}

#[test]
fn quotes_get_their_own_ids() {
    let flow = flatten(
        &doc(vec![
            Block::Quote(vec![para("a")]),
            Block::Quote(vec![para("b")]),
        ]),
        &hide_all,
    );
    let ids: Vec<u32> = flow
        .rows
        .iter()
        .filter_map(|row| match row.frames.first() {
            Some(Frame::Quote(id)) => Some(*id),
            _ => None,
        })
        .collect();
    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1]);
}

#[test]
fn code_lines_are_rows_of_one_block() {
    let code = Block::Code {
        language: None,
        text: "fn a() {\n\n}".to_owned(),
        highlight: None,
    };
    let flow = flatten(&doc(vec![para("before"), code]), &hide_all);
    assert_eq!(flow.rows.len(), 4);
    let codes: Vec<Code> = flow.rows[1..].iter().filter_map(|row| row.code).collect();
    assert_eq!(codes.len(), 3);
    assert!(codes.iter().all(|c| c.id == codes[0].id));
    assert!(codes[0].first && !codes[0].last);
    assert!(!codes[2].first && codes[2].last);
    assert_eq!(flow.rows[1].gap, Gap::Large);
    assert_eq!(flow.rows[2].gap, Gap::None);
    assert!(flow.lines[1..].iter().all(|line| line.keep_empty));
    assert_eq!(flow.lines[2].text, "");
}

#[test]
fn highlighted_code_keeps_the_token_of_each_segment() {
    let code = Block::Code {
        language: Some("rust".to_owned()),
        text: "let x".to_owned(),
        highlight: Some(vec![vec![
            Segment {
                text: "let".to_owned(),
                token: Token::Keyword,
            },
            Segment {
                text: " x".to_owned(),
                token: Token::Plain,
            },
        ]]),
    };
    let flow = flatten(&doc(vec![code]), &hide_all);
    assert_eq!(flow.rows.len(), 1);
    let tokens: Vec<Token> = flow.rows[0].runs.iter().map(|r| r.token).collect();
    assert_eq!(tokens, vec![Token::Keyword, Token::Plain]);
    assert_eq!(flow.lines[0].text, "let x");
}

#[test]
fn a_hidden_spoiler_copies_its_placeholder_once() {
    let block = Block::Paragraph(vec![spoiler("secret", 0), spoiler(" more", 0), run("open")]);
    let flow = flatten(&doc(vec![block]), &hide_all);
    assert_eq!(flow.rows[0].runs[0].role, Role::Hidden(0));
    assert_eq!(flow.rows[0].runs[2].role, Role::Text);
    assert_eq!(copy_text(&flow.lines[0]), "[spoiler]open");
    let copied = selected_text(&flow.lines, whole(&flow));
    assert_eq!(copied, "[spoiler]open");
    assert!(!copied.contains("secret"));
}

#[test]
fn an_empty_run_does_not_split_a_hidden_spoiler() {
    let block = Block::Paragraph(vec![spoiler("secret", 0), run(""), spoiler(" more", 0)]);
    let flow = flatten(&doc(vec![block]), &hide_all);
    let copied = selected_text(&flow.lines, whole(&flow));
    assert_eq!(copied, "[spoiler]");
}

#[test]
fn a_revealed_spoiler_is_plain_text() {
    let block = Block::Paragraph(vec![spoiler("secret", 0)]);
    let flow = flatten(&doc(vec![block]), &|_| true);
    assert_eq!(flow.rows[0].runs[0].role, Role::Text);
    assert_eq!(copy_text(&flow.lines[0]), "secret");
}

#[test]
fn a_pill_copies_its_label() {
    let block = Block::Paragraph(vec![Inline::Pill {
        kind: super::super::model::PillKind::User,
        label: "Alice".to_owned(),
        href: "https://matrix.to/#/@alice:example.org".to_owned(),
    }]);
    let no_avatar = Look {
        pill_avatar: false,
        ..Look::default()
    };
    let flow = flatten_look(
        &doc(vec![block]),
        &hide_all,
        &|_| false,
        &|_| false,
        no_avatar,
    );
    assert_eq!(flow.lines[0].text, " Alice ");
    assert_eq!(copy_text(&flow.lines[0]), "Alice");
    assert!(flow.rows[0].runs[0].style.bold);
}

fn alice_pill() -> Block {
    Block::Paragraph(vec![Inline::Pill {
        kind: super::super::model::PillKind::User,
        label: "Alice".to_owned(),
        href: "https://matrix.to/#/@alice:example.org".to_owned(),
    }])
}

#[test]
fn a_pill_starts_with_an_avatar_naming_its_user_when_the_switch_is_on() {
    let flow = flatten(&doc(vec![alice_pill()]), &hide_all);
    let avatar = &flow.rows[0].runs[0];
    assert_eq!(
        avatar.role,
        Role::PillAvatar {
            href: "https://matrix.to/#/@alice:example.org".to_owned(),
            id: "@alice:example.org".to_owned(),
            name: "Alice".to_owned(),
        }
    );
    assert_eq!(avatar.text, EMOJI_PLACEHOLDER);
    assert!(matches!(flow.rows[0].runs[1].role, Role::Pill(_)));
    // The avatar copies nothing: the copy is the label alone.
    assert_eq!(copy_text(&flow.lines[0]), "Alice");
}

#[test]
fn a_pill_has_no_avatar_when_the_switch_is_off() {
    let off = Look {
        pill_avatar: false,
        ..Look::default()
    };
    let flow = flatten_look(
        &doc(vec![alice_pill()]),
        &hide_all,
        &|_| false,
        &|_| false,
        off,
    );
    assert_eq!(flow.rows[0].runs.len(), 1);
    assert!(
        !flow.rows[0]
            .runs
            .iter()
            .any(|run| matches!(run.role, Role::PillAvatar { .. }))
    );
}

#[test]
fn a_room_mention_pill_has_no_avatar_and_no_href() {
    // A room mention points at no target: even with the avatar switch on it is one run, copying
    // its label, carrying an empty href the doc widget draws without a click target.
    let block = Block::Paragraph(vec![Inline::Pill {
        kind: super::super::model::PillKind::RoomMention,
        label: "@room".to_owned(),
        href: String::new(),
    }]);
    let flow = flatten(&doc(vec![block]), &hide_all);
    assert_eq!(flow.rows[0].runs.len(), 1);
    assert_eq!(flow.rows[0].runs[0].text, " @room ");
    assert!(
        matches!(&flow.rows[0].runs[0].role, Role::Pill(href) if href.is_empty()),
        "{:?}",
        flow.rows[0].runs[0].role
    );
    assert_eq!(copy_text(&flow.lines[0]), "@room");
}

/// A code block of `lines` lines, after a paragraph.
fn long_block(lines: usize) -> Doc {
    let text = (1..=lines)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    doc(vec![
        para("before"),
        Block::Code {
            language: None,
            text,
            highlight: None,
        },
    ])
}

fn toggles(flow: &Flow) -> Vec<(u32, bool)> {
    flow.rows
        .iter()
        .flat_map(|row| row.runs.iter())
        .filter_map(|run| match run.role {
            Role::Toggle { id, expanded } => Some((id, expanded)),
            _ => None,
        })
        .collect()
}

fn code_rows(flow: &Flow) -> usize {
    flow.rows.iter().filter(|row| row.code.is_some()).count()
}

fn collapsing() -> Look {
    Look {
        collapse_code: true,
        ..Look::default()
    }
}

#[test]
fn a_long_code_block_is_collapsed_behind_a_toggle_by_default() {
    let flow = flatten_look(
        &long_block(6),
        &hide_all,
        &|_| false,
        &|_| false,
        collapsing(),
    );
    // Four lines, then the toggle row, which ends the box.
    assert_eq!(code_rows(&flow), COLLAPSED_CODE_LINES + 1);
    assert_eq!(toggles(&flow).len(), 1);
    let (id, expanded) = toggles(&flow)[0];
    assert!(!expanded);
    let codes: Vec<Code> = flow.rows.iter().filter_map(|row| row.code).collect();
    assert!(codes.iter().all(|code| code.id == id));
    assert!(!codes[COLLAPSED_CODE_LINES - 1].last);
    assert!(codes.last().is_some_and(|code| code.last && !code.first));
    // The toggle copies nothing.
    assert_eq!(flow.lines.last().map(copy_text).as_deref(), Some(""));
}

#[test]
fn a_user_toggle_expands_a_collapsed_block_and_collapses_it_back() {
    let body = long_block(6);
    let flipped = flatten_look(&body, &hide_all, &|_| false, &|id| id == 0, collapsing());
    assert_eq!(code_rows(&flipped), 6 + 1);
    assert_eq!(toggles(&flipped), vec![(0, true)]);
    let back = flatten_look(&body, &hide_all, &|_| false, &|_| false, collapsing());
    assert_eq!(toggles(&back), vec![(0, false)]);
    assert_ne!(flipped, back);
}

#[test]
fn the_expand_switch_starts_a_long_block_expanded() {
    let on = Look {
        expand_code: true,
        ..collapsing()
    };
    let flow = flatten_look(&long_block(6), &hide_all, &|_| false, &|_| false, on);
    assert_eq!(code_rows(&flow), 6 + 1);
    assert_eq!(toggles(&flow), vec![(0, true)]);
    // A toggle from the expanded state collapses the block.
    let flipped = flatten_look(&long_block(6), &hide_all, &|_| false, &|id| id == 0, on);
    assert_eq!(code_rows(&flipped), COLLAPSED_CODE_LINES + 1);
}

#[test]
fn a_short_code_block_has_no_toggle() {
    let flow = flatten_look(
        &long_block(4),
        &hide_all,
        &|_| false,
        &|_| false,
        collapsing(),
    );
    assert_eq!(code_rows(&flow), 4);
    assert!(toggles(&flow).is_empty());
    assert!(
        flow.rows
            .last()
            .is_some_and(|row| row.code.is_some_and(|c| c.last))
    );
}

#[test]
fn a_block_is_not_collapsed_when_the_look_does_not_collapse_code() {
    let flow = flatten(&long_block(6), &hide_all);
    assert_eq!(code_rows(&flow), 6);
    assert!(toggles(&flow).is_empty());
}

#[test]
fn an_emoji_only_body_is_drawn_big() {
    let flow = flatten(&doc(vec![para("\u{1F980}")]), &hide_all);
    assert_eq!(flow.rows[0].size, TextSize::Big);
    let text = flatten(&doc(vec![para("hi")]), &hide_all);
    assert_eq!(text.rows[0].size, TextSize::Body);
}

#[test]
fn the_big_emoji_switch_keeps_an_emoji_only_body_at_body_size() {
    let body = doc(vec![para("\u{1F980}")]);
    let off = Look {
        big_emoji: false,
        ..Look::default()
    };
    let flow = flatten_look(&body, &hide_all, &|_| false, &|_| false, off);
    assert_eq!(flow.rows[0].size, TextSize::Body);
    let on = flatten_look(&body, &hide_all, &|_| false, &|_| false, Look::default());
    assert_eq!(on.rows[0].size, TextSize::Big);
}

#[test]
fn the_line_numbers_switch_numbers_the_code_lines_of_each_block() {
    let code = Block::Code {
        language: None,
        text: "a\nb\nc".to_owned(),
        highlight: None,
    };
    let body = doc(vec![code]);
    let numbered = flatten_look(&body, &hide_all, &|_| false, &|_| false, Look::default());
    let numbers: Vec<Option<u32>> = numbered
        .rows
        .iter()
        .map(|row| row.code.and_then(|code| code.number))
        .collect();
    assert_eq!(numbers, vec![Some(1), Some(2), Some(3)]);

    let plain = Look {
        line_numbers: false,
        ..Look::default()
    };
    let flow = flatten_look(&body, &hide_all, &|_| false, &|_| false, plain);
    assert!(
        flow.rows
            .iter()
            .all(|row| row.code.is_some_and(|c| c.number.is_none()))
    );
}

/// A code block with no language whose first line is a shebang, and its tokens.
fn detected_block() -> Block {
    Block::Code {
        language: None,
        text: "#!/bin/bash\necho".to_owned(),
        highlight: Some(vec![
            vec![Segment {
                text: "#!/bin/bash".to_owned(),
                token: Token::Comment,
            }],
            vec![Segment {
                text: "echo".to_owned(),
                token: Token::Function,
            }],
        ]),
    }
}

#[test]
fn the_syntax_detection_switch_highlights_an_untagged_block() {
    let body = doc(vec![detected_block()]);
    let on = Look {
        syntax_detection: true,
        ..Look::default()
    };
    let flow = flatten_look(&body, &hide_all, &|_| false, &|_| false, on);
    assert!(flow.rows[1].code.is_some());
    let tokens: Vec<Token> = flow
        .rows
        .iter()
        .flat_map(|row| row.runs.iter().map(|run| run.token))
        .collect();
    assert!(tokens.contains(&Token::Comment));
    assert!(tokens.contains(&Token::Function));
}

#[test]
fn the_syntax_detection_switch_off_draws_an_untagged_block_plain() {
    let body = doc(vec![detected_block()]);
    let flow = flatten_look(&body, &hide_all, &|_| false, &|_| false, Look::default());
    let tokens: Vec<Token> = flow
        .rows
        .iter()
        .flat_map(|row| row.runs.iter().map(|run| run.token))
        .collect();
    assert!(tokens.iter().all(|token| *token == Token::Plain));
}

fn custom_emoji(mxc: &str) -> Inline {
    Inline::Emoji {
        label: ":ok:".to_owned(),
        mxc: mxc.to_owned(),
    }
}

#[test]
fn a_loaded_emoji_reserves_a_placeholder_and_copies_its_label() {
    let block = Block::Paragraph(vec![run("a "), custom_emoji("mxc://h/ok"), run(" b")]);
    let body = doc(vec![block]);
    let flow = flatten_with(&body, &hide_all, &|mxc| mxc == "mxc://h/ok");
    assert_eq!(flow.lines[0].text, format!("a {EMOJI_PLACEHOLDER} b"));
    assert_eq!(copy_text(&flow.lines[0]), "a :ok: b");
    let Role::Emoji { image, .. } = &flow.rows[0].runs[1].role else {
        panic!("not an emoji run");
    };
    assert!(image);
}

#[test]
fn an_emoji_without_its_image_is_its_label_text() {
    let block = Block::Paragraph(vec![run("a "), custom_emoji("mxc://h/ok")]);
    let flow = flatten_with(&doc(vec![block]), &hide_all, &|_| false);
    assert_eq!(flow.lines[0].text, "a :ok:");
    assert_eq!(copy_text(&flow.lines[0]), "a :ok:");
}

#[test]
fn a_loaded_image_changes_the_hash_of_the_flow() {
    let body = doc(vec![Block::Paragraph(vec![custom_emoji("mxc://h/ok")])]);
    let hash = |flow: &Flow| {
        let mut hasher = DefaultHasher::new();
        flow.hash(&mut hasher);
        hasher.finish()
    };
    let loading = flatten_with(&body, &hide_all, &|_| false);
    let loaded = flatten_with(&body, &hide_all, &|_| true);
    assert_ne!(hash(&loading), hash(&loaded));
}

#[test]
fn rules_are_rows_without_text() {
    let flow = flatten(&doc(vec![Block::Rule]), &hide_all);
    assert_eq!(flow.rows.len(), 1);
    assert!(flow.rows[0].rule);
    assert_eq!(copy_text(&flow.lines[0]), "");
}

#[test]
fn an_empty_doc_has_no_rows() {
    let flow = flatten(&Doc::default(), &hide_all);
    assert!(flow.rows.is_empty());
    assert!(flow.lines.is_empty());
}

#[test]
fn the_hash_follows_the_revealed_spoilers() {
    let body = doc(vec![Block::Paragraph(vec![spoiler("x", 0)])]);
    let hash = |flow: &Flow| {
        let mut hasher = DefaultHasher::new();
        flow.hash(&mut hasher);
        hasher.finish()
    };
    let hidden = flatten(&body, &hide_all);
    assert_eq!(hash(&hidden), hash(&flatten(&body, &hide_all)));
    assert_ne!(hash(&hidden), hash(&flatten(&body, &|_| true)));
}

#[test]
fn ordinal_markers_count_from_start_and_saturate() {
    assert_eq!(ordinal_marker(1, 0), "1.");
    assert_eq!(ordinal_marker(3, 1), "4.");
    assert_eq!(ordinal_marker(i64::MAX, 0), format!("{}.", i64::MAX));
    assert_eq!(ordinal_marker(i64::MAX, 1), format!("{}.", i64::MAX));
    assert_eq!(ordinal_marker(i64::MIN, 0), format!("{}.", i64::MIN));
}
