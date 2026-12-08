use super::*;

/// Replaces the whole display text by `new`, with the cursor at its end.
fn edit(m: &mut RichModel, new: &str) -> Synced {
    let old = m.display().0;
    m.sync_text(&old, new)
}

fn html(m: &RichModel) -> String {
    m.model.get_content_as_html()
}

/// Runs a model action the adaptor has no method for, then rebuilds the cache.
fn act(m: &mut RichModel, f: impl FnOnce(&mut ComposerModel<String>)) {
    f(&mut m.model);
    m.refresh();
}

/// Inserts a user mention pill at the cursor.
fn user_pill(m: &mut RichModel) {
    act(m, |c| {
        c.insert_mention(
            "https://matrix.to/#/@alice:example.org".to_string(),
            "@alice".to_string(),
            Vec::new(),
        );
    });
}

/// Types `text` one char at a time, as the keyboard does, and returns the last display.
fn type_each(m: &mut RichModel, text: &str) -> Synced {
    let mut shown = m.display().0;
    let mut last = None;
    for c in text.chars() {
        let mut next = shown.clone();
        next.push(c);
        last = Some(m.sync_text(&shown, &next));
        shown = next;
    }
    last.expect("some text")
}

#[test]
fn long_word_typing_gives_the_same_html_as_a_paste() {
    let text = format!("hi {}", "x".repeat(300));
    let mut typed = RichModel::new();
    let synced = type_each(&mut typed, &text);
    assert_eq!(synced.text, text);
    assert_eq!(synced.caret, text.len());
    let mut pasted = RichModel::new();
    edit(&mut pasted, &text);
    assert_eq!(typed.message_html(), pasted.message_html());
    assert_eq!(typed.plain_text(), text);
    assert!(!typed.is_empty());
}

#[test]
fn long_word_edits_catch_up_before_the_model_is_used() {
    let word = "y".repeat(100);
    let mut m = RichModel::new();
    type_each(&mut m, &word);
    // Backspace twice inside the long word, then bold the whole text.
    let shown = m.display().0;
    let mut cut = word.clone();
    cut.truncate(98);
    let synced = m.sync_text(&shown, &cut);
    assert_eq!((synced.text.as_str(), synced.caret), (cut.as_str(), 98));
    m.select(0, 98);
    m.bold();
    assert_eq!(html(&m), format!("<strong>{cut}</strong>"));
}

#[test]
fn mentions_of_a_lagging_long_word_are_those_of_the_caught_up_model() {
    let mut m = RichModel::new();
    type_each(&mut m, &format!("hi @room {}", "y".repeat(100)));
    assert!(m.lag.is_some(), "the long word waits for the model");
    let lagging = m.mentions();
    m.catch_up();
    assert_eq!(lagging, m.mentions());
    assert_eq!(lagging, Mentions::default());
}

#[test]
fn short_words_go_to_the_model_at_once() {
    let mut m = RichModel::new();
    type_each(&mut m, "word word word word");
    assert!(m.lag.is_none());
    assert_eq!(html(&m), "word word word word");
}

#[test]
fn typing_appends_text() {
    let mut m = RichModel::new();
    edit(&mut m, "hello");
    let synced = edit(&mut m, "hello world");
    assert_eq!(m.display().0, "hello world");
    assert_eq!(synced.text, "hello world");
    assert_eq!(synced.caret, 11);
}

#[test]
fn delete_in_middle() {
    let mut m = RichModel::new();
    edit(&mut m, "abcdef");
    edit(&mut m, "abef");
    assert_eq!(m.display().0, "abef");
}

#[test]
fn replace_selection() {
    let mut m = RichModel::new();
    edit(&mut m, "hello world");
    edit(&mut m, "hello there");
    assert_eq!(m.display().0, "hello there");
}

#[test]
fn paste_newline_makes_paragraph() {
    let mut m = RichModel::new();
    edit(&mut m, "ab");
    edit(&mut m, "ab\ncd");
    assert_eq!(m.display().0, "ab\ncd");
    assert_eq!(m.plain_text().trim_end(), "ab\ncd");
}

#[test]
fn bold_selection_sets_html_strong() {
    let mut m = RichModel::new();
    edit(&mut m, "hello world");
    m.select(0, 5);
    m.bold();
    assert!(
        html(&m).contains("<strong>hello</strong> world"),
        "{}",
        html(&m)
    );
}

#[test]
fn toggle_bold_twice_removes() {
    let mut m = RichModel::new();
    edit(&mut m, "hello world");
    m.select(0, 5);
    m.bold();
    m.bold();
    assert!(!html(&m).contains("<strong>"), "{}", html(&m));
    assert_eq!(m.display().0, "hello world");
}

#[test]
fn reversed_state_inside_bold() {
    let mut m = RichModel::new();
    edit(&mut m, "hello world");
    m.select(0, 5);
    m.bold();
    m.select(1, 3);
    assert_eq!(m.action_states().bold, ActionState::Reversed);
}

#[test]
fn list_toggle_displays_marker() {
    let mut m = RichModel::new();
    edit(&mut m, "a");
    m.unordered_list();
    assert_eq!(m.display().0, "• a");
    assert_eq!(m.plain_text().trim_end(), "a");
}

#[test]
fn display_styles_cover_bold_range() {
    let mut m = RichModel::new();
    edit(&mut m, "hello world");
    m.select(0, 5);
    m.bold();
    let (text, styles) = m.display();
    assert_eq!(text, "hello world");
    assert!(styles.contains(&Style {
        start: 0,
        end: 5,
        kind: StyleKind::Bold,
    }));
}

#[test]
fn multibyte_edit_keeps_char_boundaries() {
    let mut m = RichModel::new();
    edit(&mut m, "aé😀b");
    assert_eq!(m.display().0, "aé😀b");
    // Deleting the emoji (4 bytes) must not split any char.
    edit(&mut m, "aéb");
    assert_eq!(m.display().0, "aéb");
    // Offsets after "aé" (3 bytes) are the same on both sides.
    assert_eq!(m.to_model_offset(3), 3);
    assert_eq!(m.from_model_offset(3), 3);
    edit(&mut m, "aé😀b");
    assert_eq!(m.display().0, "aé😀b");
    assert_eq!(m.from_model_offset(m.to_model_offset(7)), 7);
}

#[test]
fn empty_is_none_html() {
    let m = RichModel::new();
    assert!(m.is_empty());
    assert_eq!(m.message_html(), None);
    let mut m = RichModel::new();
    edit(&mut m, "x");
    assert!(!m.is_empty());
    assert!(m.message_html().is_some());
}

#[test]
fn undo_restores() {
    let mut m = RichModel::new();
    edit(&mut m, "abc");
    edit(&mut m, "abcd");
    m.undo();
    assert_eq!(m.display().0, "abc");
}

#[test]
fn typing_after_pill() {
    let mut m = RichModel::new();
    edit(&mut m, "hi ");
    user_pill(&mut m);
    // wysiwyg adds a space after an inserted mention.
    assert_eq!(m.display().0, "hi @alice ");
    let synced = edit(&mut m, "hi @alice x");
    assert_eq!(synced.text, "hi @alice x");
    assert_eq!(synced.caret, 11);
    assert_eq!(
        m.mentions().user_ids,
        vec!["@alice:example.org".to_string()]
    );
}

#[test]
fn deleting_pill_removes_it_whole() {
    let mut m = RichModel::new();
    edit(&mut m, "hi ");
    user_pill(&mut m);
    let synced = edit(&mut m, "hi ");
    assert_eq!(synced.text, "hi ");
    assert_eq!(synced.caret, 3);
    assert!(m.mentions().user_ids.is_empty());
}

#[test]
fn backspace_inside_pill_removes_whole_pill() {
    let mut m = RichModel::new();
    edit(&mut m, "hi ");
    user_pill(&mut m);
    let synced = edit(&mut m, "hi @alic");
    assert_eq!(synced.text, "hi ");
    assert!(m.mentions().user_ids.is_empty());
}

#[test]
fn at_room_pill_counts_as_one_and_mentions() {
    let mut m = RichModel::new();
    edit(&mut m, "hi ");
    act(&mut m, |c| {
        c.insert_at_room_mention(Vec::new());
    });
    assert_eq!(m.display().0, "hi @room ");
    assert!(m.mentions().has_at_room);
    let synced = edit(&mut m, "hi @room x");
    assert_eq!(synced.text, "hi @room x");
    assert_eq!(synced.caret, 10);
}

#[test]
fn trailing_and_double_spaces_survive() {
    for text in ["a ", "a  b", " "] {
        let mut m = RichModel::new();
        edit(&mut m, text);
        assert_eq!(m.display().0, text);
        assert_eq!(m.to_model_offset(text.len()), text.len());
    }
}

#[test]
fn typed_nbsp_is_a_space() {
    let mut m = RichModel::new();
    let synced = edit(&mut m, "a\u{a0}b");
    assert_eq!(synced.text, "a b");
    assert_eq!(m.display().0, "a b");
}

#[test]
fn quoted_gt_in_attribute_does_not_end_tag() {
    let m = RichModel::from_html(r#"<p><a href="https://example.org/?a=>b">link</a></p>"#)
        .expect("valid html");
    let (text, styles) = m.display();
    assert_eq!(text, "link");
    assert!(styles.contains(&Style {
        start: 0,
        end: 4,
        kind: StyleKind::Link,
    }));
}

#[test]
fn nested_list_is_indented() {
    let m = RichModel::from_html("<ul><li>a<ul><li>b</li></ul></li></ul>").expect("valid html");
    assert_eq!(m.display().0, "• a\n  • b");
    // The item's block holds the text, so the separator before "b" is counted.
    assert_eq!(m.to_model_offset(12), 2);
    assert_eq!(m.from_model_offset(m.to_model_offset(12)), 12);
}

#[test]
fn code_block_is_a_code_style() {
    let m = RichModel::from_html("<pre><code>let x;\nlet y;</code></pre>").expect("valid html");
    let (text, styles) = m.display();
    assert_eq!(text, "let x;\nlet y;");
    assert!(styles.contains(&Style {
        start: 0,
        end: 13,
        kind: StyleKind::Code,
    }));
}

#[test]
fn blockquote_is_a_quote_style() {
    let mut m = RichModel::new();
    edit(&mut m, "quoted");
    m.quote();
    let (text, styles) = m.display();
    assert_eq!(text, "quoted");
    assert!(styles.contains(&Style {
        start: 0,
        end: 6,
        kind: StyleKind::Quote,
    }));
}

#[test]
fn entities_are_decoded() {
    let m = RichModel::from_html("<p>a &amp; b &lt;c&gt; &quot;q&quot; &#65;&#x42;</p>")
        .expect("valid html");
    assert_eq!(m.display().0, "a & b <c> \"q\" AB");
    assert_eq!(decode("&#65;&#x42;&bogus; &amp"), "AB&bogus; &amp");
    assert_eq!(decode("&nbsp;x\u{a0}"), " x ");
}

#[test]
fn caret_after_enter_in_list_is_on_new_item() {
    let mut m = RichModel::new();
    edit(&mut m, "a");
    m.unordered_list();
    act(&mut m, |c| {
        c.enter();
    });
    assert_eq!(m.display().0, "• a\n• ");
    assert_eq!(m.caret(), 10);
}

#[test]
fn invalid_html_is_an_error() {
    assert!(matches!(
        RichModel::from_html("a</span>"),
        Err(RichError::Html(_))
    ));
}

#[test]
fn message_html_round_trips() {
    let mut m = RichModel::new();
    edit(&mut m, "hello world");
    m.select(0, 5);
    m.bold();
    let message = m.message_html().expect("non-empty");
    let back = RichModel::from_html(&message).expect("valid html");
    assert_eq!(back.display(), m.display());
}

/// A model with `text` selected in full, after `format` was applied to it.
fn formatted(text: &str, format: impl FnOnce(&mut RichModel)) -> RichModel {
    let mut m = RichModel::new();
    edit(&mut m, text);
    m.select(0, text.len());
    format(&mut m);
    m
}

#[test]
fn bulleted_list_html_and_plain() {
    let m = formatted("one", RichModel::unordered_list);
    assert_eq!(m.message_html().as_deref(), Some("<ul><li>one</li></ul>"));
    assert_eq!(m.plain_text().trim_end(), "one");
    assert_eq!(m.display().0, "• one");
}

#[test]
fn numbered_list_html_and_plain() {
    let m = formatted("one", RichModel::ordered_list);
    assert_eq!(m.message_html().as_deref(), Some("<ol><li>one</li></ol>"));
    assert_eq!(m.plain_text().trim_end(), "one");
    assert_eq!(m.display().0, "1. one");
}

#[test]
fn inline_code_html_and_plain() {
    let m = formatted("x", RichModel::inline_code);
    assert_eq!(m.message_html().as_deref(), Some("<code>x</code>"));
    assert_eq!(m.plain_text().trim_end(), "x");
}

#[test]
fn code_block_html_and_plain() {
    let m = formatted("x", RichModel::code_block);
    assert_eq!(
        m.message_html().as_deref(),
        Some("<pre><code>x</code></pre>")
    );
    assert_eq!(m.plain_text().trim_end(), "x");
}

#[test]
fn quote_html_and_plain() {
    let m = formatted("x", RichModel::quote);
    assert_eq!(
        m.message_html().as_deref(),
        Some("<blockquote>x</blockquote>")
    );
    assert_eq!(m.plain_text().trim_end(), "x");
}

#[test]
fn link_with_text_html_and_plain() {
    let mut m = RichModel::new();
    edit(&mut m, "see ");
    m.select(4, 4);
    m.set_link_with_text("https://example.org", "docs");
    assert_eq!(
        m.message_html().as_deref(),
        Some("see <a href=\"https://example.org\">docs</a>")
    );
    assert_eq!(m.plain_text().trim_end(), "see docs");
}

#[test]
fn link_state_offers_text_only_without_a_selection() {
    let mut m = RichModel::new();
    edit(&mut m, "see docs");
    m.select(4, 4);
    assert_eq!(m.link_state(), LinkState::CreateWithText);
    m.select(4, 8);
    assert_eq!(m.link_state(), LinkState::Create);
    m.set_link("https://example.org");
    m.select(5, 6);
    assert_eq!(
        m.link_state(),
        LinkState::Edit("https://example.org".to_owned())
    );
}

#[test]
fn mention_pill_html_plain_and_range() {
    let mut m = RichModel::new();
    edit(&mut m, "hi @al");
    assert!(m.insert_mention(3, 6, "https://matrix.to/#/@alice:example.org", "@alice"));
    let message = m.message_html().expect("not empty");
    // The space after a pill is a no-break space in the message HTML (as Element's serializer
    // writes it).
    assert_eq!(
        message,
        "hi <a href=\"https://matrix.to/#/@alice:example.org\">@alice</a>\u{a0}"
    );
    assert_eq!(m.plain_text().trim_end(), "hi @alice");
    assert_eq!(m.pills(), vec![3..9]);
    assert_eq!(
        m.mentions().user_ids,
        vec!["@alice:example.org".to_string()]
    );
}

#[test]
fn picked_at_room_replaces_the_typed_prefix_with_a_pill() {
    let mut m = RichModel::new();
    edit(&mut m, "hi @ro");
    assert!(m.insert_at_room(3, 6));
    assert_eq!(m.pills().len(), 1, "{:?}", m.display().0);
    assert!(m.mentions().has_at_room);
}

#[test]
fn mention_refused_inside_a_code_block_changes_nothing() {
    let mut m = formatted("@al", RichModel::code_block);
    assert!(!m.insert_mention(0, 3, "https://matrix.to/#/@alice:example.org", "@alice"));
    assert_eq!(m.display().0, "@al");
    assert!(m.pills().is_empty());
}

#[test]
fn underline_html_and_plain_is_u_not_del() {
    let m = formatted("word", RichModel::underline);
    assert_eq!(m.message_html().as_deref(), Some("<u>word</u>"));
    assert_eq!(m.plain_text().trim_end(), "word");
    assert_eq!(m.display().0, "word");
    assert!(m.display().1.iter().any(|s| s.kind == StyleKind::Underline));
}

/// Every rich toolbar button, applied to "word": the HTML it sends opens its own tag, no tag
/// reaches the plain text or the composer's display as text.
#[test]
fn every_toolbar_button_sends_its_own_tag_not_text() {
    type Format = fn(&mut RichModel);
    let cases: [(&str, Format, &str); 9] = [
        ("bold", RichModel::bold, "<strong>word</strong>"),
        ("italic", RichModel::italic, "<em>word</em>"),
        (
            "strikethrough",
            RichModel::strike_through,
            "<del>word</del>",
        ),
        ("underline", RichModel::underline, "<u>word</u>"),
        ("inline code", RichModel::inline_code, "<code>word</code>"),
        (
            "code block",
            RichModel::code_block,
            "<pre><code>word</code></pre>",
        ),
        ("quote", RichModel::quote, "<blockquote>word</blockquote>"),
        (
            "ordered list",
            RichModel::ordered_list,
            "<ol><li>word</li></ol>",
        ),
        (
            "bulleted list",
            RichModel::unordered_list,
            "<ul><li>word</li></ul>",
        ),
    ];
    for (button, format, expected) in cases {
        let m = formatted("word", format);
        assert_eq!(m.message_html().as_deref(), Some(expected), "{button}");
        assert_eq!(
            m.plain_text().trim_end(),
            "word",
            "{button}: no tag in the plain text"
        );
        assert!(
            !m.display().0.contains('<'),
            "{button}: no tag shown in the composer"
        );
    }
}
