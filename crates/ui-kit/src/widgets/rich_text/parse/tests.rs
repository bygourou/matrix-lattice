use super::*;

/// The inlines of the first paragraph, which must be one.
fn first_runs(doc: &Doc) -> &[Inline] {
    match doc.blocks.first() {
        Some(Block::Paragraph(inlines)) => inlines,
        other => panic!("expected a paragraph first, got {other:?}"),
    }
}

/// A run as (text, bold, italic, strike, underline, code, link).
type Run = (String, bool, bool, bool, bool, bool, Option<String>);

/// Each run of the first paragraph, as a [`Run`].
fn runs(doc: &Doc) -> Vec<Run> {
    first_runs(doc)
        .iter()
        .map(|inline| match inline {
            Inline::Text {
                text, style, link, ..
            } => (
                text.clone(),
                style.bold,
                style.italic,
                style.strike,
                style.underline,
                style.code,
                link.clone(),
            ),
            Inline::Break => ("<br>".to_owned(), false, false, false, false, false, None),
            Inline::Pill { label, .. } => (
                format!("<pill {label}>"),
                false,
                false,
                false,
                false,
                false,
                None,
            ),
            Inline::Emoji { label, .. } => (
                format!("<emoji {label}>"),
                false,
                false,
                false,
                false,
                false,
                None,
            ),
        })
        .collect()
}

fn plain(html: &str) -> String {
    parse(html).plain_text()
}

fn text_run(text: &str) -> Inline {
    Inline::Text {
        text: text.to_owned(),
        style: Style::default(),
        link: None,
        spoiler: None,
    }
}

#[test]
fn empty_and_whitespace_only_input_is_an_empty_doc() {
    assert!(parse("").is_empty());
    assert!(parse("   \n\t ").is_empty());
    assert!(parse("<p> </p><br><span> </span>").is_empty());
}

#[test]
fn plain_text_is_a_single_paragraph() {
    assert_eq!(
        parse("hello world"),
        Doc::new(vec![Block::Paragraph(vec![text_run("hello world")])], 0)
    );
}

#[test]
fn bold_and_strong_are_bold() {
    for html in ["<b>x</b>", "<strong>x</strong>"] {
        let out = runs(&parse(html));
        assert_eq!(out.len(), 1, "{html}");
        assert!(out[0].1 && !out[0].2, "{html}: {out:?}");
    }
}

#[test]
fn italic_and_em_are_italic() {
    for html in ["<i>x</i>", "<em>x</em>"] {
        let out = runs(&parse(html));
        assert!(out[0].2 && !out[0].1, "{html}: {out:?}");
    }
}

#[test]
fn strike_tags_are_struck() {
    for html in ["<s>x</s>", "<strike>x</strike>", "<del>x</del>"] {
        let out = runs(&parse(html));
        assert!(out[0].3, "{html}: {out:?}");
    }
}

#[test]
fn u_is_underlined_and_code_is_code() {
    let out = runs(&parse("<u>a</u><code>b</code>"));
    assert_eq!(out[0].0, "a");
    assert!(out[0].4);
    assert_eq!(out[1].0, "b");
    assert!(out[1].5 && !out[1].4);
}

#[test]
fn nested_tags_flatten_into_one_run_style() {
    let out = runs(&parse("<b>a <i>b <s>c</s></i></b>"));
    assert_eq!(out.len(), 3, "{out:?}");
    assert_eq!(
        out[0],
        ("a ".to_owned(), true, false, false, false, false, None)
    );
    assert_eq!(
        out[1],
        ("b ".to_owned(), true, true, false, false, false, None)
    );
    assert_eq!(
        out[2],
        ("c".to_owned(), true, true, true, false, false, None)
    );
}

#[test]
fn adjacent_runs_of_equal_style_merge() {
    let out = runs(&parse("<b>a</b><b>b</b>c"));
    assert_eq!(out.len(), 2, "{out:?}");
    assert_eq!(out[0].0, "ab");
    assert!(out[0].1);
    assert_eq!(out[1].0, "c");
    assert!(!out[1].1);
}

#[test]
fn links_keep_http_https_mailto_and_matrix_targets() {
    for href in [
        "https://example.org/a?b=c",
        "http://example.org",
        "mailto:someone@example.org",
        "matrix:roomid/abc:example.org",
        "HTTPS://EXAMPLE.ORG",
    ] {
        let html = format!("<a href=\"{href}\">go</a>");
        let out = runs(&parse(&html));
        assert_eq!(out[0].6.as_deref(), Some(href), "{html}");
    }
}

#[test]
fn links_with_other_schemes_keep_their_text_only() {
    for href in [
        "javascript:alert(1)",
        "data:text/html,hi",
        "file:///etc/passwd",
        "/relative/path",
        "example.org",
    ] {
        let html = format!("<a href=\"{href}\">click</a>");
        let out = runs(&parse(&html));
        assert_eq!(out.len(), 1, "{html}");
        assert_eq!(out[0].0, "click");
        assert_eq!(out[0].6, None, "{html} kept its target");
    }
}

#[test]
fn a_control_character_does_not_hide_a_bad_scheme() {
    let out = runs(&parse("<a href=\"java\tscript:alert(1)\">x</a>"));
    assert_eq!(out[0].6, None);
}

#[test]
fn a_link_without_href_keeps_its_text() {
    let out = runs(&parse("<a name=\"top\">top</a>"));
    assert_eq!(
        out,
        vec![("top".to_owned(), false, false, false, false, false, None)]
    );
}

#[test]
fn link_style_is_kept_inside_the_link() {
    let out = runs(&parse("<a href=\"https://x.y\"><b>bold</b> plain</a>"));
    assert_eq!(out[0].0, "bold");
    assert!(out[0].1);
    assert_eq!(out[0].6.as_deref(), Some("https://x.y"));
    assert_eq!(out[1].0, " plain");
    assert_eq!(out[1].6.as_deref(), Some("https://x.y"));
}

#[test]
fn whitespace_runs_collapse_to_one_space() {
    assert_eq!(plain("a   b\n\n\tc"), "a b c");
}

#[test]
fn whitespace_between_tags_collapses_once() {
    let out = runs(&parse("<b>a</b>   <i>b</i>"));
    assert_eq!(out[0].0, "a");
    assert_eq!(out[1].0, " ");
    assert_eq!(out[2].0, "b");
}

#[test]
fn non_breaking_space_is_not_collapsed() {
    assert_eq!(plain("a\u{a0}\u{a0}b"), "a\u{a0}\u{a0}b");
}

#[test]
fn paragraphs_are_blocks_and_their_edges_are_trimmed() {
    let doc = parse("<p>  one  </p><p>two</p>");
    assert_eq!(
        doc.blocks,
        vec![
            Block::Paragraph(vec![text_run("one")]),
            Block::Paragraph(vec![text_run("two")]),
        ]
    );
}

#[test]
fn text_directly_under_the_body_is_an_implicit_paragraph() {
    let doc = parse("loose <p>block</p> tail");
    assert_eq!(
        doc.blocks,
        vec![
            Block::Paragraph(vec![text_run("loose")]),
            Block::Paragraph(vec![text_run("block")]),
            Block::Paragraph(vec![text_run("tail")]),
        ]
    );
}

#[test]
fn br_is_a_break_and_trailing_breaks_are_dropped() {
    let out = runs(&parse("one<br>two<br>"));
    assert_eq!(out.len(), 3, "{out:?}");
    assert_eq!(out[0].0, "one");
    assert_eq!(out[1].0, "<br>");
    assert_eq!(out[2].0, "two");
}

#[test]
fn a_leading_break_is_kept() {
    let out = runs(&parse("<br>text"));
    assert_eq!(out[0].0, "<br>");
    assert_eq!(out[1].0, "text");
}

#[test]
fn headings_take_their_level() {
    for level in 1..=6u8 {
        let html = format!("<h{level}>Title</h{level}>");
        assert_eq!(
            parse(&html).blocks,
            vec![Block::Heading {
                level,
                inlines: vec![text_run("Title")],
            }],
            "{html}"
        );
    }
}

#[test]
fn a_heading_keeps_its_inline_styles() {
    let doc = parse("<h2>a <em>b</em></h2>");
    match &doc.blocks[0] {
        Block::Heading { level: 2, inlines } => {
            assert_eq!(inlines.len(), 2);
            assert!(matches!(&inlines[1], Inline::Text { style, .. } if style.italic));
        }
        other => panic!("not a heading: {other:?}"),
    }
}

#[test]
fn blockquote_holds_blocks() {
    let doc = parse("<blockquote><p>a</p>b</blockquote>");
    assert_eq!(
        doc.blocks,
        vec![Block::Quote(vec![
            Block::Paragraph(vec![text_run("a")]),
            Block::Paragraph(vec![text_run("b")]),
        ])]
    );
}

#[test]
fn empty_blockquote_is_left_out() {
    assert!(parse("<blockquote> </blockquote>").is_empty());
}

#[test]
fn unordered_list_items() {
    let doc = parse("<ul><li>one</li><li>two</li></ul>");
    assert_eq!(
        doc.blocks,
        vec![Block::List {
            ordered: false,
            start: None,
            items: vec![
                vec![Block::Paragraph(vec![text_run("one")])],
                vec![Block::Paragraph(vec![text_run("two")])],
            ],
        }]
    );
}

#[test]
fn ordered_list_keeps_its_start() {
    let doc = parse("<ol start=\"5\"><li>a</li></ol>");
    assert!(matches!(
        &doc.blocks[0],
        Block::List {
            ordered: true,
            start: Some(5),
            ..
        }
    ));
    let doc = parse("<ol><li>a</li></ol>");
    assert!(matches!(
        &doc.blocks[0],
        Block::List {
            ordered: true,
            start: None,
            ..
        }
    ));
    let doc = parse("<ol start=\"nope\"><li>a</li></ol>");
    assert!(matches!(&doc.blocks[0], Block::List { start: None, .. }));
}

#[test]
fn nested_lists_sit_inside_their_item() {
    let doc = parse("<ul><li>outer<ul><li>inner</li></ul></li></ul>");
    let Block::List { items, .. } = &doc.blocks[0] else {
        panic!("not a list: {:?}", doc.blocks);
    };
    assert_eq!(items.len(), 1);
    assert_eq!(items[0][0], Block::Paragraph(vec![text_run("outer")]));
    assert!(matches!(&items[0][1], Block::List { items, .. } if items.len() == 1));
}

#[test]
fn whitespace_between_items_adds_no_item() {
    let doc = parse("<ul>\n  <li>a</li>\n  <li>b</li>\n</ul>");
    let Block::List { items, .. } = &doc.blocks[0] else {
        panic!("not a list");
    };
    assert_eq!(items.len(), 2);
}

#[test]
fn a_list_without_items_is_left_out() {
    assert!(parse("<ul></ul><ol> </ol>").is_empty());
}

#[test]
fn pre_is_a_code_block_with_its_whitespace() {
    let doc = parse("<pre>fn main() {\n    run();\n}</pre>");
    assert_eq!(
        doc.blocks,
        vec![Block::Code {
            language: None,
            text: "fn main() {\n    run();\n}".to_owned(),
            highlight: None,
        }]
    );
}

#[test]
fn code_inside_pre_gives_the_language_and_its_highlight() {
    let doc = parse("<pre><code class=\"language-rust extra\">let x = 1;\n</code></pre>");
    let Block::Code {
        language,
        text,
        highlight,
    } = &doc.blocks[0]
    else {
        panic!("not a code block: {:?}", doc.blocks);
    };
    assert_eq!(language.as_deref(), Some("rust"));
    assert_eq!(text, "let x = 1;");
    assert!(highlight.is_some());
}

#[test]
fn code_of_an_unknown_language_is_not_highlighted() {
    let doc = parse("<pre><code class=\"language-nosuch\">x</code></pre>");
    assert!(matches!(
        &doc.blocks[0],
        Block::Code {
            highlight: None,
            ..
        }
    ));
}

#[test]
fn code_class_without_language_prefix_gives_none() {
    let doc = parse("<pre><code class=\"hljs\">x</code></pre>");
    assert!(matches!(&doc.blocks[0], Block::Code { language: None, .. }));
    let doc = parse("<pre><code class=\"language-\">x</code></pre>");
    assert!(matches!(&doc.blocks[0], Block::Code { language: None, .. }));
}

#[test]
fn pre_keeps_br_as_a_newline() {
    let doc = parse("<pre>a<br>b</pre>");
    assert!(matches!(&doc.blocks[0], Block::Code { text, .. } if text == "a\nb"));
}

#[test]
fn blank_pre_is_left_out() {
    assert!(parse("<pre>  \n</pre>").is_empty());
}

#[test]
fn hr_is_a_rule() {
    let doc = parse("<p>a</p><hr><p>b</p>");
    assert_eq!(
        doc.blocks,
        vec![
            Block::Paragraph(vec![text_run("a")]),
            Block::Rule,
            Block::Paragraph(vec![text_run("b")]),
        ]
    );
}

#[test]
fn div_breaks_the_paragraph_and_span_does_not() {
    let doc = parse("<div>one</div><div>two</div>");
    assert_eq!(doc.blocks.len(), 2);
    let doc = parse("one<span> two</span>");
    assert_eq!(doc.blocks.len(), 1);
    assert_eq!(doc.plain_text(), "one two");
}

#[test]
fn unknown_elements_render_their_children() {
    assert_eq!(
        plain("<font color=\"x\">old <blink>tags</blink></font>"),
        "old tags"
    );
}

#[test]
fn mx_reply_is_skipped_with_its_content() {
    let html = "<mx-reply><blockquote><a href=\"https://matrix.to/#/x\">In reply to</a> old</blockquote></mx-reply>Answer";
    assert_eq!(plain(html), "Answer");
}

#[test]
fn script_and_style_content_is_skipped() {
    assert_eq!(plain("a<script>alert(1)</script><style>p{}</style>b"), "ab");
}

#[test]
fn img_gives_its_alt_text_only() {
    assert_eq!(
        plain("a <img src=\"mxc://x/y\" alt=\"smile\"> b"),
        "a smile b"
    );
    assert_eq!(plain("a<img src=\"mxc://x/y\">b"), "ab");
}

#[test]
fn stray_closing_tags_are_ignored() {
    assert_eq!(plain("a</b></i>b"), "ab");
}

#[test]
fn a_stray_closing_p_still_ends_a_paragraph() {
    // The HTML parser turns `</p>` with no open `p` into an empty paragraph.
    assert_eq!(plain("a</p>b"), "a\nb");
}

#[test]
fn unclosed_tags_end_with_their_block() {
    let doc = parse("<b>bold<p>next");
    assert!(
        matches!(&doc.blocks[0], Block::Paragraph(inlines) if matches!(&inlines[0], Inline::Text { style, .. } if style.bold))
    );
    assert_eq!(doc.plain_text(), "bold\nnext");
}

#[test]
fn misnested_tags_still_give_text_in_order() {
    assert_eq!(plain("<b><i>x</b>y</i>z"), "xyz");
}

#[test]
fn an_unclosed_p_chain_gives_one_paragraph_each() {
    let doc = parse("<p>a<p>b<p>c");
    assert_eq!(doc.blocks.len(), 3);
}

#[test]
fn deep_nesting_is_flattened_to_text() {
    let html = format!("{}deep{}", "<b>".repeat(100), "</b>".repeat(100));
    let doc = parse(&html);
    assert_eq!(doc.plain_text(), "deep");
}

#[test]
fn deep_nested_quotes_do_not_exhaust_the_stack() {
    let html = format!(
        "{}bottom{}",
        "<blockquote>".repeat(3000),
        "</blockquote>".repeat(3000)
    );
    let doc = parse(&html);
    assert_eq!(doc.plain_text(), "bottom");
    let mut depth = 0;
    let mut cursor = &doc.blocks;
    while let Some(Block::Quote(inner)) = cursor.first() {
        depth += 1;
        cursor = inner;
    }
    assert!(depth <= MAX_DEPTH, "quotes nest {depth} deep");
}

#[test]
fn many_nodes_are_capped() {
    let html = "<i>a</i>".repeat(10_000);
    let nodes = build(&html);
    assert!(nodes.len() <= MAX_NODES, "{} nodes", nodes.len());
    let text = parse(&html).plain_text();
    assert!(!text.is_empty());
    assert!(text.len() <= MAX_NODES, "{} letters kept", text.len());
}

#[test]
fn a_leading_space_in_href_is_trimmed_before_the_scheme_check() {
    let out = runs(&parse("<a href=\"  https://example.org\">x</a>"));
    assert_eq!(out[0].6.as_deref(), Some("https://example.org"));
    let out = runs(&parse("<a href=\" javascript:alert(1)\">x</a>"));
    assert_eq!(out[0].6, None);
}

#[test]
fn list_start_at_the_top_of_i64_is_kept() {
    let doc = parse("<ol start=\"9223372036854775807\"><li>a</li><li>b</li></ol>");
    assert!(matches!(
        &doc.blocks[0],
        Block::List { start: Some(start), .. } if *start == i64::MAX
    ));
}

#[test]
fn nested_lists_near_and_past_the_depth_limit_keep_their_text() {
    for levels in [MAX_DEPTH - 1, MAX_DEPTH, MAX_DEPTH + 1, 2 * MAX_DEPTH] {
        let html = format!(
            "{}deep{}",
            "<ul><li>".repeat(levels),
            "</li></ul>".repeat(levels)
        );
        let text = parse(&html).plain_text();
        assert!(text.ends_with("deep"), "{levels} levels: {text:?}");
    }
}

#[test]
fn a_break_past_the_depth_limit_stays_a_line_break() {
    let html = format!("{}a<br>b{}", "<b>".repeat(40), "</b>".repeat(40));
    assert_eq!(plain(&html), "a\nb");
}

#[test]
fn elements_past_the_depth_limit_keep_their_text_but_not_skipped_content() {
    let html = format!(
        "{}x<script>bad()</script>y{}",
        "<span>".repeat(40),
        "</span>".repeat(40)
    );
    assert_eq!(plain(&html), "xy");
}

#[test]
fn skipped_elements_give_no_text() {
    for tag in [
        "noscript", "title", "textarea", "template", "iframe", "noembed", "xmp",
    ] {
        let html = format!("<{tag}>hidden</{tag}>visible");
        assert_eq!(plain(&html), "visible", "{tag}");
    }
}

#[test]
fn pre_with_a_code_child_keeps_all_its_text() {
    assert_eq!(plain("<pre><code>a</code>b</pre>"), "ab");
    assert_eq!(plain("<pre>a<code>b</code></pre>"), "ab");
}

#[test]
fn a_newline_right_after_pre_is_not_content() {
    let doc = parse("<pre>\nx</pre>");
    assert!(matches!(&doc.blocks[0], Block::Code { text, .. } if text == "x"));
}

#[test]
fn long_input_is_cut_and_stays_valid() {
    let html = "é".repeat(MAX_INPUT);
    let text = parse(&html).plain_text();
    assert!(text.len() <= MAX_INPUT);
    assert!(text.chars().all(|ch| ch == 'é'));
    assert!(!text.is_empty());
}

#[test]
fn cut_input_is_a_prefix_of_the_body() {
    let body = format!("{}tail", "x".repeat(MAX_INPUT));
    let text = plain(&body);
    assert!(!text.contains("tail"));
}

#[test]
fn truncate_keeps_char_boundaries() {
    let mut html = "a".repeat(MAX_INPUT - 1);
    html.push('€');
    assert_eq!(truncate(&html).len(), MAX_INPUT - 1);
}

#[test]
fn long_unbroken_word_is_kept_whole() {
    let word = "x".repeat(5000);
    assert_eq!(plain(&format!("<p>{word}</p>")), word);
}

#[test]
fn cjk_and_emoji_survive() {
    assert_eq!(plain("<p>日本語 🦀 é</p>"), "日本語 🦀 é");
}

#[test]
fn plain_text_joins_blocks_with_newlines() {
    let doc = parse("<h1>T</h1><ul><li>a</li><li>b</li></ul><hr><pre>c</pre>");
    assert_eq!(doc.plain_text(), "T\na\nb\nc");
}

#[test]
fn plain_text_of_a_break_is_a_newline() {
    assert_eq!(plain("one<br>two"), "one\ntwo");
}

#[test]
fn spoilers_are_numbered_in_document_order() {
    let doc = parse("<span data-mx-spoiler>a</span> b <span data-mx-spoiler>c</span>");
    assert_eq!(doc.spoiler_count, 2);
    let inlines = first_runs(&doc);
    assert!(matches!(&inlines[0], Inline::Text { text, spoiler: Some(0), .. } if text == "a"));
    assert!(matches!(&inlines[1], Inline::Text { spoiler: None, .. }));
    assert!(matches!(
        inlines.last(),
        Some(Inline::Text { text, spoiler: Some(1), .. }) if text == "c"
    ));
}

#[test]
fn a_hidden_spoiler_reads_as_the_placeholder() {
    let doc = parse("x <span data-mx-spoiler>secret</span>");
    assert_eq!(doc.plain_text(), "x secret");
    assert_eq!(doc.plain_text_hiding_spoilers(), "x [spoiler]");
}

#[test]
fn a_spoiler_past_the_depth_limit_stays_hidden() {
    let html = format!(
        "{}<span data-mx-spoiler>secret</span>{}",
        "<b>".repeat(40),
        "</b>".repeat(40)
    );
    let doc = parse(&html);
    assert_eq!(doc.spoiler_count, 1);
    assert_eq!(doc.plain_text_hiding_spoilers(), "[spoiler]");
}

#[test]
fn a_pre_under_a_spoiler_is_hidden_text_not_a_block() {
    let doc = parse("<span data-mx-spoiler><pre>x\ny</pre></span>");
    assert!(
        !doc.blocks
            .iter()
            .any(|block| matches!(block, Block::Code { .. }))
    );
    assert_eq!(doc.plain_text_hiding_spoilers(), "[spoiler]");
}

#[test]
fn nested_spoilers_read_as_one_placeholder() {
    let doc = parse("<span data-mx-spoiler>a<span data-mx-spoiler>b</span></span>");
    assert_eq!(doc.spoiler_count, 1);
    assert_eq!(doc.plain_text_hiding_spoilers(), "[spoiler]");
    assert_eq!(doc.plain_text(), "ab");
}

#[test]
fn spoilers_inside_a_blockquote_and_a_list_are_hidden() {
    let html = "<blockquote><p><span data-mx-spoiler>q</span></p></blockquote>\
        <ul><li><span data-mx-spoiler>l</span></li></ul>";
    let doc = parse(html);
    assert_eq!(doc.spoiler_count, 2);
    assert_eq!(doc.plain_text_hiding_spoilers(), "[spoiler]\n[spoiler]");
    assert_eq!(doc.plain_text(), "q\nl");
}

#[test]
fn a_link_with_an_emoji_keeps_the_link() {
    let out = runs(&parse(
        "<a href=\"https://example.org/x\">hi <img data-mx-emoticon src=\"mxc://x/ok\" alt=\":ok:\"></a>",
    ));
    assert!(out.iter().all(|run| run.0 != "<emoji :ok:>"), "{out:?}");
    assert!(
        out.iter()
            .any(|run| run.0.contains(":ok:") && run.6.as_deref() == Some("https://example.org/x")),
        "{out:?}"
    );
}

#[test]
fn a_spoiler_inside_a_pre_stays_hidden() {
    let doc = parse("a<pre>b<span data-mx-spoiler>c</span></pre>");
    assert!(
        !doc.blocks
            .iter()
            .any(|block| matches!(block, Block::Code { .. }))
    );
    assert_eq!(doc.plain_text_hiding_spoilers(), "a\nb[spoiler]");
}

#[test]
fn matrix_to_links_are_pills() {
    let doc = parse("<a href=\"https://matrix.to/#/@alice:example.org\">Alice</a>");
    assert!(matches!(
        first_runs(&doc),
        [Inline::Pill { kind: PillKind::User, label, href }]
            if label == "Alice" && href == "https://matrix.to/#/@alice:example.org"
    ));
}

#[test]
fn matrix_to_rooms_aliases_and_events_are_pills() {
    let room =
        parse("<a href=\"https://matrix.to/#/%23room%3Aexample.org?via=example.org\">room</a>");
    assert!(matches!(
        first_runs(&room),
        [Inline::Pill { kind: PillKind::Room, label, .. }] if label == "room"
    ));
    let alias = parse("<a href=\"https://matrix.to/#/#room:example.org\"></a>");
    assert!(matches!(
        first_runs(&alias),
        [Inline::Pill { kind: PillKind::Room, label, .. }] if label == "#room:example.org"
    ));
    let event =
        parse("<a href=\"https://matrix.to/#/!room:example.org/%24event:example.org\">e</a>");
    assert!(matches!(
        first_runs(&event),
        [Inline::Pill {
            kind: PillKind::Event,
            ..
        }]
    ));
}

#[test]
fn matrix_to_room_ids_without_a_server_are_pills() {
    let room = parse("<a href=\"https://matrix.to/#/!S9HXabc123?via=example.org\">room</a>");
    assert!(matches!(
        first_runs(&room),
        [Inline::Pill {
            kind: PillKind::Room,
            ..
        }]
    ));
    let event = parse("<a href=\"https://matrix.to/#/!S9HXabc123/%24event:example.org\">e</a>");
    assert!(matches!(
        first_runs(&event),
        [Inline::Pill {
            kind: PillKind::Event,
            ..
        }]
    ));
}

#[test]
fn other_links_are_not_pills() {
    for href in [
        "https://example.org/#/@alice:example.org",
        "https://matrix.to/#/@alice",
        "https://matrix.to/#/#room",
        "https://matrix.to/#/!",
        "https://matrix.to/#/x:example.org",
    ] {
        let html = format!("<a href=\"{href}\">x</a>");
        let out = runs(&parse(&html));
        assert_eq!(out[0].6.as_deref(), Some(href), "{html}");
    }
}

#[test]
fn malformed_matrix_to_links_are_plain_links() {
    for href in [
        "https://matrix.to/#/@a%:s",
        "https://matrix.to/#/@a%é:s",
        "https://matrix.to/#/@a%+1:s",
        "https://matrix.to/#/@alice:example.org/$e",
        "http://matrix.to/#/@alice:example.org",
        "https://matrix.to/#/!room:example.org%2F$event:example.org",
        "https://matrix.to/#/!room:example.org/%",
        "https://matrix.to/#/!room:example.org/%+4",
    ] {
        let html = format!("<a href=\"{href}\">x</a>");
        let out = runs(&parse(&html));
        assert_eq!(out.len(), 1, "{html}: {out:?}");
        assert_eq!(out[0].0, "x", "{html}");
        assert_eq!(
            out[0].6.as_deref(),
            Some(href),
            "{html} is not a plain link"
        );
    }
}

#[test]
fn an_escaped_slash_does_not_make_an_event() {
    // `%2F` is part of the id, not a separator: the id has a `/`, so it is no pill.
    let doc = parse("<a href=\"https://matrix.to/#/!r:s%2F%24e\">x</a>");
    assert!(matches!(first_runs(&doc), [Inline::Text { .. }]));
}

#[test]
fn percent_decode_takes_exactly_two_hex_digits() {
    assert_eq!(percent_decode("%24ev").as_deref(), Some("$ev"));
    assert_eq!(percent_decode("%2f").as_deref(), Some("/"));
    assert_eq!(percent_decode("%+1"), None);
    assert_eq!(percent_decode("%4"), None);
    assert_eq!(percent_decode("%"), None);
    assert_eq!(percent_decode("%é"), None);
    assert_eq!(percent_decode("%zz"), None);
    assert_eq!(percent_decode("%FF"), None);
}

#[test]
fn a_pill_inside_a_spoiler_is_a_hidden_link() {
    let doc = parse("<span data-mx-spoiler><a href=\"https://matrix.to/#/@a:b\">A</a></span>");
    assert!(matches!(
        first_runs(&doc),
        [Inline::Text { text, spoiler: Some(0), .. }] if text == "A"
    ));
}

#[test]
fn custom_emoji_is_an_emoji_inline() {
    let doc = parse("<img data-mx-emoticon src=\"mxc://x/ok\" alt=\":ok:\" title=\"ok\">");
    assert!(matches!(
        first_runs(&doc),
        [Inline::Emoji { label, mxc }] if label == ":ok:" && mxc == "mxc://x/ok"
    ));
    let titled = parse("<img data-mx-emoticon src=\"mxc://x/ok\" title=\":t:\">");
    assert!(matches!(
        first_runs(&titled),
        [Inline::Emoji { label, .. }] if label == ":t:"
    ));
    let bare = parse("<img data-mx-emoticon src=\"mxc://x/ok\">");
    assert!(matches!(
        first_runs(&bare),
        [Inline::Emoji { label, .. }] if label == ":emoji:"
    ));
    assert!(doc.is_emoji_only());
}

#[test]
fn emoji_images_without_an_mxc_source_keep_their_alt_text() {
    assert_eq!(
        plain("<img data-mx-emoticon src=\"https://x/ok.png\" alt=\":ok:\">"),
        ":ok:"
    );
}

#[test]
fn a_custom_emoji_under_a_spoiler_is_hidden_text() {
    let doc = parse(
        "<span data-mx-spoiler><img data-mx-emoticon src=\"mxc://x/ok\" alt=\":ok:\"></span>",
    );
    assert!(doc.emoji_mxc_uris().is_empty());
    assert!(matches!(
        first_runs(&doc),
        [Inline::Text { text, spoiler: Some(0), .. }] if text == ":ok:"
    ));
}

#[test]
fn known_code_blocks_carry_their_highlight() {
    let doc = parse("<pre><code class=\"language-rust\">let x = 1;</code></pre>");
    assert!(matches!(
        &doc.blocks[0],
        Block::Code { highlight: Some(lines), .. } if lines.len() == 1
    ));
}

/// The text colour and the background of a run, as red, green and blue each.
type Colours = (Option<[u8; 3]>, Option<[u8; 3]>);

/// The colours of the run whose text is `text`, if there is one.
fn colours_of(doc: &Doc, text: &str) -> Option<Colours> {
    first_runs(doc).iter().find_map(|inline| match inline {
        Inline::Text {
            text: run, style, ..
        } if run == text => Some((style.fg, style.bg)),
        _ => None,
    })
}

#[test]
fn font_colour_reaches_its_run() {
    let doc = parse(r##"<font color="#f00">red</font> <font color="#0f0">green</font>"##);
    assert_eq!(colours_of(&doc, "red"), Some((Some([255, 0, 0]), None)));
    assert_eq!(colours_of(&doc, "green"), Some((Some([0, 255, 0]), None)));
}

#[test]
fn span_data_mx_colours_reach_their_run() {
    let doc = parse(
        r##"<span data-mx-color="#0f0" data-mx-bg-color="#abc">g</span><span data-mx-bg-color="#123">b</span>"##,
    );
    assert_eq!(
        colours_of(&doc, "g"),
        Some((Some([0, 255, 0]), Some([0xaa, 0xbb, 0xcc])))
    );
    assert_eq!(
        colours_of(&doc, "b"),
        Some((None, Some([0x11, 0x22, 0x33])))
    );
}

#[test]
fn colour_that_is_not_hex_is_ignored() {
    let doc = parse(
        r##"<font color="red">a</font><font color="#12">b</font><span data-mx-color="url(x)">c</span>"##,
    );
    assert!(first_runs(&doc).iter().all(|inline| match inline {
        Inline::Text { style, .. } => style.fg.is_none() && style.bg.is_none(),
        _ => true,
    }));
    assert_eq!(doc.plain_text(), "abc");
}

#[test]
fn colour_is_kept_inside_a_nested_element() {
    let doc = parse(r##"<font color="#f00"><b>bold</b></font>"##);
    let inlines = first_runs(&doc);
    assert!(inlines.iter().any(|inline| matches!(
        inline,
        Inline::Text { text, style, .. } if text == "bold" && style.bold && style.fg == Some([255, 0, 0])
    )));
}

/// The tokens of the first code block, as (text, token) segments of its first line.
fn first_line_tokens(doc: &Doc) -> Vec<(String, super::super::model::Token)> {
    match doc.blocks.first() {
        Some(Block::Code {
            highlight: Some(lines),
            ..
        }) => lines[0]
            .iter()
            .map(|segment| (segment.text.clone(), segment.token))
            .collect(),
        other => panic!("expected a highlighted code block, got {other:?}"),
    }
}

#[test]
fn element_python_block_is_highlighted() {
    use super::super::model::Token;
    let doc = parse("<pre><code class=\"language-python\">def f(x):\n    return x\n</code></pre>");
    assert!(matches!(
        &doc.blocks[0],
        Block::Code { language: Some(language), highlight: Some(lines), .. }
            if language == "python" && lines.len() == 2
    ));
    let tokens = first_line_tokens(&doc);
    assert!(
        tokens.contains(&("def".to_owned(), Token::Keyword)),
        "{tokens:?}"
    );
}

#[test]
fn element_rust_and_js_blocks_are_highlighted() {
    use super::super::model::Token;
    let rust = parse("<pre><code class=\"language-rust\">let s = \"a\";</code></pre>");
    let tokens = first_line_tokens(&rust);
    assert!(
        tokens.contains(&("let".to_owned(), Token::Keyword)),
        "{tokens:?}"
    );
    assert!(
        tokens.contains(&("\"a\"".to_owned(), Token::String)),
        "{tokens:?}"
    );

    let js = parse("<pre><code class=\"language-js\">const n = 42;</code></pre>");
    let tokens = first_line_tokens(&js);
    assert!(
        tokens.contains(&("const".to_owned(), Token::Keyword)),
        "{tokens:?}"
    );
    assert!(
        tokens.contains(&("42".to_owned(), Token::Number)),
        "{tokens:?}"
    );
}

#[test]
fn block_without_language_stays_plain() {
    use super::super::model::Token;
    let doc = parse("<pre><code>x = 42\n</code></pre>");
    let Block::Code {
        language,
        highlight,
        ..
    } = &doc.blocks[0]
    else {
        panic!("expected a code block, got {:?}", doc.blocks[0]);
    };
    assert_eq!(language, &None);
    assert!(highlight.as_ref().is_none_or(|lines| {
        lines
            .iter()
            .flatten()
            .all(|segment| segment.token == Token::Plain)
    }));
}

#[test]
fn plain_url_becomes_link_in_text() {
    let out = runs(&parse("see HTTPS://example.org/a now"));
    assert_eq!(out.len(), 3, "{out:?}");
    assert_eq!(out[0].0, "see ");
    assert_eq!(out[0].6, None);
    assert_eq!(out[1].0, "HTTPS://example.org/a");
    assert_eq!(out[1].6.as_deref(), Some("HTTPS://example.org/a"));
    assert_eq!(out[2].0, " now");
    assert_eq!(out[2].6, None);
}

#[test]
fn url_trailing_punctuation_is_trimmed() {
    let out = runs(&parse("Visit https://example.org/page. Then"));
    assert_eq!(out[1].0, "https://example.org/page");
    assert_eq!(
        out[2],
        (". Then".to_owned(), false, false, false, false, false, None)
    );
    let out = runs(&parse("https://example.org/a?!"));
    assert_eq!(out.len(), 2, "{out:?}");
    assert_eq!(out[0].0, "https://example.org/a");
    assert_eq!(out[0].6.as_deref(), Some("https://example.org/a"));
    assert_eq!(out[1].0, "?!");
}

#[test]
fn url_closing_paren_kept_when_balanced() {
    let out = runs(&parse("(https://en.wikipedia.org/wiki/Rust_(language))"));
    assert_eq!(out.len(), 3, "{out:?}");
    assert_eq!(out[0].0, "(");
    assert_eq!(out[1].0, "https://en.wikipedia.org/wiki/Rust_(language)");
    assert_eq!(out[2].0, ")");
}

#[test]
fn www_url_gets_https_href() {
    let out = runs(&parse("www.example.org/x"));
    assert_eq!(out.len(), 1, "{out:?}");
    assert_eq!(out[0].0, "www.example.org/x");
    assert_eq!(out[0].6.as_deref(), Some("https://www.example.org/x"));
}

#[test]
fn url_inside_link_is_not_split() {
    let out = runs(&parse("<a href=\"https://a.org\">https://b.org/x</a>"));
    assert_eq!(out.len(), 1, "{out:?}");
    assert_eq!(out[0].0, "https://b.org/x");
    assert_eq!(out[0].6.as_deref(), Some("https://a.org"));
}

#[test]
fn url_inside_code_is_not_linked() {
    let out = runs(&parse("<code>https://a.org</code>"));
    assert_eq!(out.len(), 1, "{out:?}");
    assert_eq!(out[0].6, None);
    assert!(out[0].5);
    let doc = parse("<pre>https://a.org</pre>");
    assert!(matches!(&doc.blocks[0], Block::Code { text, .. } if text == "https://a.org"));
    let out = runs(&parse(
        "<span data-mx-spoiler><pre>https://a.org</pre></span>",
    ));
    assert!(out.iter().all(|run| run.6.is_none()), "{out:?}");
}

#[test]
fn plain_permalink_becomes_pill() {
    let doc = parse("ping https://matrix.to/#/@alice:example.org please");
    let inlines = first_runs(&doc);
    assert_eq!(inlines.len(), 3, "{inlines:?}");
    assert!(matches!(
        &inlines[1],
        Inline::Pill { kind: PillKind::User, label, href }
            if label == "https://matrix.to/#/@alice:example.org"
                && href == "https://matrix.to/#/@alice:example.org"
    ));
}

/// A URL split by markup links only its first part; the rest is plain or styled text.
#[test]
fn url_split_by_markup_links_first_part() {
    let out = runs(&parse("https://exa<b>mple</b>.org"));
    assert_eq!(out.len(), 3, "{out:?}");
    assert_eq!(out[0].0, "https://exa");
    assert_eq!(out[0].6.as_deref(), Some("https://exa"));
    assert_eq!(out[1].0, "mple");
    assert!(out[1].1, "{out:?}");
    assert_eq!(out[1].6, None);
    assert_eq!(out[2].0, ".org");
    assert_eq!(out[2].6, None);
}

#[test]
fn url_trailing_emoji_is_trimmed() {
    let out = runs(&parse("see https://x.org/a🙂 ok"));
    assert_eq!(out.len(), 3, "{out:?}");
    assert_eq!(out[1].0, "https://x.org/a");
    assert_eq!(out[1].6.as_deref(), Some("https://x.org/a"));
    assert_eq!(out[2].0, "🙂 ok");
    assert_eq!(out[2].6, None);
}

#[test]
fn non_ascii_before_url_is_safe() {
    let out = runs(&parse("é https://x"));
    assert_eq!(out.len(), 2, "{out:?}");
    assert_eq!(out[0].0, "é ");
    assert_eq!(out[1].0, "https://x");
    assert_eq!(out[1].6.as_deref(), Some("https://x"));
}

#[test]
fn bare_scheme_is_not_linked() {
    let out = runs(&parse("https://"));
    assert_eq!(out.len(), 1, "{out:?}");
    assert_eq!(out[0].6, None);
}

#[test]
fn bare_www_is_not_linked() {
    let out = runs(&parse("www."));
    assert_eq!(out.len(), 1, "{out:?}");
    assert_eq!(out[0].6, None);
}

#[test]
fn url_in_angle_brackets_leaves_the_bracket() {
    let out = runs(&parse("see &lt;https://x.org/a&gt; ok"));
    assert_eq!(out.len(), 3, "{out:?}");
    assert_eq!(out[0].0, "see <");
    assert_eq!(out[1].0, "https://x.org/a");
    assert_eq!(out[1].6.as_deref(), Some("https://x.org/a"));
    assert_eq!(out[2].0, "> ok");
}

#[test]
fn may_hold_url_rules_out_bodies_without_a_prefix_and_keeps_every_case() {
    assert!(!may_hold_url(""));
    assert!(!may_hold_url("htt"));
    assert!(!may_hold_url("no link here, only words"));
    assert!(may_hold_url("see HTTPS://X.ORG"));
    assert!(may_hold_url("Www.x.org"));
    assert!(may_hold_url("é http://x.org"));
    assert!(find_urls("plain text").is_empty());
}

#[test]
fn find_urls_lists_the_hrefs_of_the_plain_text_links() {
    assert_eq!(
        find_urls("a www.x.org/p. and HTTPS://y.org/q), <b.org>"),
        vec!["https://www.x.org/p", "HTTPS://y.org/q"]
    );
}

/// The room-mention pills of the first paragraph, as their labels.
fn room_pills(doc: &Doc) -> Vec<String> {
    first_runs(doc)
        .iter()
        .filter_map(|inline| match inline {
            Inline::Pill {
                kind: PillKind::RoomMention,
                label,
                ..
            } => Some(label.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn room_mention_is_a_pill_only_when_flagged() {
    let flagged = parse_mentions("<p>hi @room!</p>", true);
    assert_eq!(room_pills(&flagged), vec!["@room".to_owned()]);
    assert!(
        first_runs(&flagged)
            .iter()
            .any(|inline| matches!(inline, Inline::Text { text, .. } if text == "hi ")),
        "the text before the mention is kept"
    );
    // A body that does not mention the room is drawn as text, as before.
    let unflagged = parse_mentions("<p>hi @room!</p>", false);
    assert!(room_pills(&unflagged).is_empty());
    assert!(room_pills(&parse("<p>hi @room!</p>")).is_empty());
}

#[test]
fn room_mention_needs_a_whole_word() {
    for html in [
        "<p>@roomie</p>",
        "<p>x@room</p>",
        "<p>@room:example.org</p>",
        "<p>@room_1</p>",
    ] {
        assert!(room_pills(&parse_mentions(html, true)).is_empty(), "{html}");
    }
}

#[test]
fn room_mention_in_formatted_and_plain_text_is_a_pill() {
    assert_eq!(
        room_pills(&parse_mentions("<p><b>@room</b></p>", true)).len(),
        1
    );
    assert_eq!(
        room_pills(&parse_mentions("<p>@room, @room.</p>", true)).len(),
        2
    );
}

#[test]
fn room_mention_is_not_a_pill_in_a_link_a_code_or_a_spoiler() {
    let link = parse_mentions(r#"<p><a href="https://x.org">@room</a></p>"#, true);
    assert!(room_pills(&link).is_empty());
    let code = parse_mentions("<p><code>@room</code></p>", true);
    assert!(room_pills(&code).is_empty());
    let spoiler = parse_mentions(r#"<p><span data-mx-spoiler>@room</span></p>"#, true);
    assert!(room_pills(&spoiler).is_empty());
}
