use super::*;

fn typed(state: &mut State, text: &str) {
    for c in text.chars() {
        let _ = state.update(Message::Edit(Action::Edit(Edit::Insert(c))));
    }
}

fn motion(state: &mut State, motion: Motion) {
    let _ = state.update(Message::Edit(Action::Move(motion)));
}

fn paste(state: &mut State, text: &str) {
    let _ = state.update(Message::Edit(Action::Edit(Edit::Paste(Arc::new(
        text.to_owned(),
    )))));
}

#[test]
fn set_text_is_capped() {
    let mut state = State::new();
    state.set_text(&"a".repeat(MAX_BYTES + 10));
    assert_eq!(state.text().len(), MAX_BYTES);
}

#[test]
fn set_text_cuts_on_a_character_boundary() {
    let mut state = State::new();
    state.set_text(&"é".repeat(MAX_BYTES));
    let text = state.text();
    assert!(text.len() <= MAX_BYTES);
    assert!(text.len() >= MAX_BYTES - 1);
    assert!(text.chars().all(|c| c == 'é'));
}

#[test]
fn set_text_cut_drops_a_split_three_byte_character() {
    let mut state = State::new();
    state.set_text(&format!("{}日", "a".repeat(MAX_BYTES - 1)));
    assert_eq!(state.text(), "a".repeat(MAX_BYTES - 1));
    assert_eq!(state.len, MAX_BYTES - 1);
}

#[test]
fn set_text_puts_the_caret_at_the_end() {
    let mut state = State::new();
    state.set_text("abc");
    typed(&mut state, "d");
    assert_eq!(state.text(), "abcd");
}

#[test]
fn set_text_normalises_like_a_paste() {
    let mut state = State::new();
    state.set_text("a\r\nb\rc\u{7}d\u{0}\te");
    assert_eq!(state.text(), "a\nb\ncd\te");
    assert_eq!(state.len, state.text().len());
}

#[test]
fn set_text_keeps_bidi_format_controls() {
    let mut state = State::new();
    state.set_text("\u{202e}abc\u{200f}");
    assert_eq!(state.text(), "\u{202e}abc\u{200f}");
}

#[test]
fn paste_is_cut_at_the_cap() {
    let mut state = State::new();
    state.set_text(&"a".repeat(MAX_BYTES - 2));
    paste(&mut state, "bbbbb");
    assert_eq!(state.text().len(), MAX_BYTES);
    assert!(state.text().ends_with("bb"));
    assert!(!state.text().contains("bbb"));
}

#[test]
fn paste_that_splits_a_character_keeps_the_whole_characters() {
    let mut state = State::new();
    state.set_text(&"a".repeat(MAX_BYTES - 2));
    paste(&mut state, "日本");
    // Two bytes of room: no whole three-byte character fits.
    assert_eq!(state.len, MAX_BYTES - 2);
    assert_eq!(state.text().len(), MAX_BYTES - 2);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn typing_past_the_cap_is_refused() {
    let mut state = State::new();
    state.set_text(&"a".repeat(MAX_BYTES));
    typed(&mut state, "z");
    assert_eq!(state.text().len(), MAX_BYTES);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn a_three_byte_character_is_refused_with_two_bytes_of_room() {
    let mut state = State::new();
    state.set_text(&"a".repeat(MAX_BYTES - 2));
    typed(&mut state, "日");
    assert_eq!(state.len, MAX_BYTES - 2);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn the_length_follows_typing_deletion_and_undo() {
    let mut state = State::new();
    typed(&mut state, "héllo");
    assert_eq!(state.len, state.text().len());
    let _ = state.update(Message::Edit(Action::Edit(Edit::Backspace)));
    assert_eq!(state.len, state.text().len());
    let _ = state.update(Message::Undo);
    assert_eq!(state.len, state.text().len());
    let _ = state.update(Message::Redo);
    assert_eq!(state.len, state.text().len());
}

#[test]
fn typing_then_undo_undoes_the_whole_run() {
    let mut state = State::new();
    typed(&mut state, "abc");
    assert_eq!(state.text(), "abc");
    let _ = state.update(Message::Undo);
    assert_eq!(state.text(), "");
    let _ = state.update(Message::Redo);
    assert_eq!(state.text(), "abc");
}

#[test]
fn a_paste_is_one_undo_step() {
    let mut state = State::new();
    typed(&mut state, "ab");
    paste(&mut state, "cd");
    assert_eq!(state.text(), "abcd");
    let _ = state.update(Message::Undo);
    assert_eq!(state.text(), "ab");
    let _ = state.update(Message::Redo);
    assert_eq!(state.text(), "abcd");
}

#[test]
fn a_caret_move_splits_the_typing_run() {
    let mut state = State::new();
    typed(&mut state, "abc");
    motion(&mut state, Motion::Left);
    typed(&mut state, "x");
    assert_eq!(state.text(), "abxc");
    let _ = state.update(Message::Undo);
    assert_eq!(state.text(), "abc");
    let _ = state.update(Message::Undo);
    assert_eq!(state.text(), "");
}

#[test]
fn undo_restores_the_caret() {
    let mut state = State::new();
    typed(&mut state, "abc");
    motion(&mut state, Motion::Left);
    typed(&mut state, "x");
    let _ = state.update(Message::Undo);
    // The caret is back between "b" and "c", where "x" was typed.
    typed(&mut state, "y");
    assert_eq!(state.text(), "abyc");
}

#[test]
fn redo_restores_the_caret_too() {
    let mut state = State::new();
    typed(&mut state, "abc");
    motion(&mut state, Motion::Left);
    typed(&mut state, "x");
    let _ = state.update(Message::Undo);
    let _ = state.update(Message::Redo);
    typed(&mut state, "y");
    assert_eq!(state.text(), "abxyc");
}

#[test]
fn a_new_edit_clears_redo() {
    let mut state = State::new();
    typed(&mut state, "a");
    let _ = state.update(Message::Undo);
    typed(&mut state, "b");
    let _ = state.update(Message::Redo);
    assert_eq!(state.text(), "b");
}

#[test]
fn undo_and_redo_emit_text_changed() {
    let mut state = State::new();
    typed(&mut state, "a");
    state.take_outbox();
    let _ = state.update(Message::Undo);
    assert_eq!(state.take_outbox(), vec![Out::TextChanged]);
}

#[test]
fn undo_with_nothing_to_undo_emits_nothing() {
    let mut state = State::new();
    let _ = state.update(Message::Undo);
    let _ = state.update(Message::Redo);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn set_text_forgets_the_history() {
    let mut state = State::new();
    typed(&mut state, "a");
    state.set_text("b");
    let _ = state.update(Message::Undo);
    assert_eq!(state.text(), "b");
}

#[test]
fn edits_emit_text_changed_and_motions_do_not() {
    let mut state = State::new();
    typed(&mut state, "a");
    assert_eq!(state.take_outbox(), vec![Out::TextChanged]);
    motion(&mut state, Motion::Left);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn a_backspace_at_the_start_changes_nothing() {
    let mut state = State::new();
    let _ = state.update(Message::Edit(Action::Edit(Edit::Backspace)));
    assert!(state.take_outbox().is_empty());
    assert!(state.is_empty());
}

#[test]
fn set_text_and_clear_emit_nothing() {
    let mut state = State::new();
    state.set_text("draft");
    state.clear();
    assert!(state.take_outbox().is_empty());
    assert!(state.is_empty());
}

fn submitted(text: &str, format: TextFormat) -> Out {
    Out::Submit {
        text: text.into(),
        format,
        attachments: Vec::new(),
    }
}

fn png_attachment(name: &str) -> Attachment {
    Attachment::new(name, "image/png", attachments::png_bytes(4, 4))
}

/// What a send of `text` produces, from an empty composer in Markdown.
fn sent(text: &str) -> Vec<Out> {
    let mut state = State::new();
    state.set_text(text);
    let _ = state.update(Message::Submit);
    state.take_outbox()
}

#[test]
fn submit_sends_the_trimmed_text() {
    let mut state = State::new();
    state.set_text("  hi there \n");
    let _ = state.update(Message::Submit);
    assert_eq!(
        state.take_outbox(),
        vec![submitted("hi there", TextFormat::Markdown)]
    );
    assert_eq!(state.text(), "  hi there \n");
}

#[test]
fn markdown_is_the_default_and_the_preference_sets_the_format() {
    let mut state = State::new();
    assert_eq!(state.format(), TextFormat::Markdown);
    state.set_text("hi");
    let _ = state.update(Message::Submit);
    assert_eq!(
        state.take_outbox(),
        vec![submitted("hi", TextFormat::Markdown)]
    );
    state.set_format(TextFormat::Plain);
    state.set_text("hi");
    let _ = state.update(Message::Submit);
    assert_eq!(
        state.take_outbox(),
        vec![submitted("hi", TextFormat::Plain)]
    );
    state.set_format(TextFormat::Markdown);
    assert_eq!(state.format(), TextFormat::Markdown);
}

#[test]
fn plain_prefix_sends_plain_for_one_send_only() {
    let mut state = State::new();
    state.set_text("/plain *not bold*");
    let _ = state.update(Message::Submit);
    assert_eq!(
        state.take_outbox(),
        vec![submitted("*not bold*", TextFormat::Plain)]
    );
    assert_eq!(state.format(), TextFormat::Markdown);
    state.set_text("next");
    let _ = state.update(Message::Submit);
    assert_eq!(
        state.take_outbox(),
        vec![submitted("next", TextFormat::Markdown)]
    );
}

#[test]
fn markdown_prefix_overrides_the_plain_format() {
    let mut state = State::new();
    state.set_format(TextFormat::Plain);
    state.set_text("/markdown **bold**");
    let _ = state.update(Message::Submit);
    assert_eq!(
        state.take_outbox(),
        vec![submitted("**bold**", TextFormat::Markdown)]
    );
    assert_eq!(state.format(), TextFormat::Plain);
}

#[test]
fn a_prefix_is_literal_without_whitespace_in_lower_case_at_the_start() {
    for (text, literal) in [
        ("/plainly hi", "/plainly hi"),
        ("/me waves", "/me waves"),
        ("/plainfoo", "/plainfoo"),
        ("/PLAIN x", "/PLAIN x"),
        (" /plain x", "/plain x"),
        ("/Markdown x", "/Markdown x"),
    ] {
        assert_eq!(
            sent(text),
            vec![submitted(literal, TextFormat::Markdown)],
            "{text:?}"
        );
    }
}

#[test]
fn a_dangling_prefix_sends_nothing_and_keeps_the_composer() {
    for text in [
        "/plain",
        "/plain   ",
        "/plain\u{a0}",
        "/markdown\n",
        "/markdown",
    ] {
        let mut state = State::new();
        state.set_text(text);
        let _ = state.update(Message::Submit);
        assert!(state.take_outbox().is_empty(), "{text:?}");
        assert_eq!(state.text(), text, "{text:?}");
    }
}

#[test]
fn a_dangling_prefix_with_an_attachment_sends_an_empty_body() {
    let mut state = State::new();
    let _ = state
        .add_attachment(png_attachment("a.png"))
        .expect("added");
    state.set_text("/plain   ");
    let _ = state.update(Message::Submit);
    assert_eq!(
        state.take_outbox(),
        vec![Out::Submit {
            text: String::new(),
            format: TextFormat::Plain,
            attachments: vec![png_attachment("a.png")],
        }]
    );
}

#[test]
fn a_prefix_may_be_followed_by_a_line_break() {
    let mut state = State::new();
    state.set_text("/plain\nline");
    let _ = state.update(Message::Submit);
    assert_eq!(
        state.take_outbox(),
        vec![submitted("line", TextFormat::Plain)]
    );
}

#[test]
fn an_attachment_alone_is_a_send() {
    let mut state = State::new();
    let _ = state
        .add_attachment(png_attachment("a.png"))
        .expect("added");
    let _ = state.update(Message::Submit);
    assert_eq!(
        state.take_outbox(),
        vec![Out::Submit {
            text: String::new(),
            format: TextFormat::Markdown,
            attachments: vec![png_attachment("a.png")],
        }]
    );
    // The composer keeps the attachment until the app clears it.
    assert_eq!(state.attachments().len(), 1);
    state.clear();
    assert!(state.attachments().is_empty());
}

#[test]
fn at_most_ten_attachments_and_no_empty_ones() {
    let mut state = State::new();
    for i in 0..MAX_ATTACHMENTS {
        let _ = state
            .add_attachment(png_attachment(&format!("{i}.png")))
            .expect("added");
    }
    assert_eq!(
        state.add_attachment(png_attachment("extra.png")).err(),
        Some(AttachError::TooMany {
            max: MAX_ATTACHMENTS
        })
    );
    assert_eq!(state.attachments().len(), MAX_ATTACHMENTS);

    let mut state = State::new();
    let empty = Attachment::new("e", "text/plain", Vec::new());
    assert!(matches!(
        state.add_attachment(empty),
        Err(AttachError::Empty { .. })
    ));
    assert!(state.attachments().is_empty());
}

#[test]
fn duplicates_are_kept_and_sent_twice() {
    let mut state = State::new();
    let _ = state
        .add_attachment(png_attachment("a.png"))
        .expect("added");
    let _ = state
        .add_attachment(png_attachment("a.png"))
        .expect("added");
    assert_eq!(state.attachments().len(), 2);
    let _ = state.update(Message::Submit);
    let out = state.take_outbox();
    let Some(Out::Submit { attachments, .. }) = out.first() else {
        panic!("a submit was expected: {out:?}");
    };
    assert_eq!(attachments.len(), 2);
}

#[test]
fn the_total_of_the_attachments_is_capped() {
    let shared = Arc::new(vec![0; MAX_ATTACHMENT_BYTES]);
    let big = |name: &str| Attachment {
        name: name.to_owned(),
        mime: "application/octet-stream".to_owned(),
        data: Arc::clone(&shared),
        waiting: None,
    };
    let mut state = State::new();
    let _ = state.add_attachment(big("a")).expect("added");
    let _ = state.add_attachment(big("b")).expect("added");
    // Two of 100 MiB make exactly the total; one more byte does not fit.
    let one_byte = Attachment::new("c", "application/octet-stream", vec![1]);
    assert_eq!(
        state.add_attachment(one_byte).err(),
        Some(AttachError::TotalTooLarge {
            max: MAX_TOTAL_BYTES
        })
    );
    assert_eq!(state.attachments().len(), 2);
}

#[test]
fn clear_attachments_message_removes_all_and_keeps_text() {
    let mut state = State::new();
    let _ = state
        .add_attachment(png_attachment("a.png"))
        .expect("added");
    let _ = state
        .add_attachment(png_attachment("b.png"))
        .expect("added");
    state.set_text("hello");
    let _ = state.update(Message::ClearAttachments);
    assert!(state.attachments().is_empty());
    assert_eq!(state.text(), "hello");
}

#[test]
fn remove_attachment_returns_it_by_index() {
    let mut state = State::new();
    let _ = state
        .add_attachment(png_attachment("a.png"))
        .expect("added");
    let _ = state
        .add_attachment(png_attachment("b.png"))
        .expect("added");
    assert_eq!(
        state.remove_attachment(0).map(|a| a.name),
        Some("a.png".to_owned())
    );
    assert_eq!(state.remove_attachment(5), None);
    assert_eq!(state.attachments().len(), 1);
}

#[test]
fn attachment_messages_add_and_remove_while_enabled() {
    let mut state = State::new();
    let _ = state.update(Message::AttachmentAdded(png_attachment("a.png")));
    assert_eq!(state.attachments().len(), 1);
    let _ = state.update(Message::RemoveAttachment(0));
    assert!(state.attachments().is_empty());
}

#[test]
fn a_refused_attachment_is_reported_to_the_app() {
    let mut state = State::new();
    let empty = Attachment::new("e.txt", "text/plain", Vec::new());
    let _ = state.update(Message::AttachmentAdded(empty.clone()));
    assert_eq!(
        state.take_outbox(),
        vec![Out::AttachmentRejected(AttachError::Empty {
            name: "e.txt".to_owned()
        })]
    );
    assert!(state.attachments().is_empty());
}

#[test]
fn disabled_takes_no_attachments_and_no_paste_input() {
    let mut state = State::new();
    state.set_enabled(false);
    assert_eq!(
        state.add_attachment(png_attachment("a.png")).err(),
        Some(AttachError::Disabled)
    );
    let _ = state.update(Message::AttachmentAdded(png_attachment("a.png")));
    assert_eq!(
        state.take_outbox(),
        vec![Out::AttachmentRejected(AttachError::Disabled)]
    );
    assert!(state.attachments().is_empty());
    let _ = state.update(Message::PasteRequested);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn a_thumbnail_arrives_by_message_and_is_not_decoded_on_add() {
    let mut state = State::new();
    let attachment = png_attachment("a.png");
    let data = Arc::clone(&attachment.data);
    let _ = state.add_attachment(attachment).expect("added");
    let id = state.attachments.first().map(|chip| chip.id);
    assert!(state.attachments[0].thumbnail.is_none());
    let Some(id) = id else {
        panic!("the attachment was added");
    };
    let generation = state.attachments[0].thumbnail_generation;
    let _ = state.update(Message::ThumbnailReady {
        id,
        generation,
        thumbnail: attachments::thumbnail(data.as_slice()),
    });
    assert!(state.attachments[0].thumbnail.is_some());
}

#[test]
fn a_thumbnail_for_a_removed_attachment_is_ignored() {
    let mut state = State::new();
    let _ = state
        .add_attachment(png_attachment("a.png"))
        .expect("added");
    let _ = state
        .add_attachment(png_attachment("b.png"))
        .expect("added");
    let first = state.attachments[0].id;
    let first_generation = state.attachments[0].thumbnail_generation;
    let second = state.attachments[1].id;
    let second_generation = state.attachments[1].thumbnail_generation;
    let _ = state.update(Message::RemoveAttachment(0));
    let ready = Handle::from_rgba(1, 1, vec![0, 0, 0, 0]);
    let _ = state.update(Message::ThumbnailReady {
        id: first,
        generation: first_generation,
        thumbnail: Some(ready.clone()),
    });
    assert_eq!(state.attachments().len(), 1);
    assert!(state.attachments[0].thumbnail.is_none());
    let _ = state.update(Message::ThumbnailReady {
        id: second,
        generation: second_generation,
        thumbnail: Some(ready),
    });
    assert!(state.attachments[0].thumbnail.is_some());
}

#[test]
fn a_ready_thumbnail_is_added_without_a_task() {
    let mut state = State::new();
    let ready = Handle::from_rgba(1, 1, vec![0, 0, 0, 0]);
    state
        .with_thumbnail(png_attachment("a.png"), ready)
        .expect("added");
    assert!(state.attachments[0].thumbnail.is_some());
}

#[test]
fn paste_request_is_forwarded_to_the_app() {
    let mut state = State::new();
    let _ = state.update(Message::PasteRequested);
    assert_eq!(state.take_outbox(), vec![Out::PasteRequested]);
}

#[test]
fn pasted_text_is_normalised() {
    let mut state = State::new();
    paste(&mut state, "a\r\nb\rc\u{7}d\te\u{0}");
    assert_eq!(state.text(), "a\nb\ncd\te");
    assert_eq!(state.len, state.text().len());
}

#[test]
fn a_paste_of_only_control_characters_changes_nothing() {
    let mut state = State::new();
    paste(&mut state, "\u{7}\u{1b}");
    assert!(state.is_empty());
    assert!(state.take_outbox().is_empty());
}

#[test]
fn normalise_paste_keeps_newlines_and_tabs() {
    assert_eq!(normalise_paste("x\r\n\ty\n"), "x\n\ty\n");
    assert_eq!(normalise_paste("\u{200b}é"), "\u{200b}é");
}

#[test]
fn submit_blank_sends_nothing() {
    let mut state = State::new();
    state.set_text(" \n\t ");
    let _ = state.update(Message::Submit);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn submit_ends_the_typing_run() {
    let mut state = State::new();
    typed(&mut state, "ab");
    let _ = state.update(Message::Submit);
    typed(&mut state, "c");
    let _ = state.update(Message::Undo);
    assert_eq!(state.text(), "ab");
}

#[test]
fn edit_last_is_forwarded() {
    let mut state = State::new();
    let _ = state.update(Message::EditLast);
    assert_eq!(state.take_outbox(), vec![Out::EditLast]);
}

#[test]
fn edit_last_ends_the_typing_run() {
    let mut state = State::new();
    typed(&mut state, "ab");
    let _ = state.update(Message::EditLast);
    typed(&mut state, "c");
    let _ = state.update(Message::Undo);
    assert_eq!(state.text(), "ab");
}

#[test]
fn disabled_takes_no_input() {
    let mut state = State::new();
    state.set_text("kept");
    state.set_enabled(false);
    typed(&mut state, "x");
    let _ = state.update(Message::Undo);
    let _ = state.update(Message::Submit);
    let _ = state.update(Message::EditLast);
    assert_eq!(state.text(), "kept");
    assert!(state.take_outbox().is_empty());
    assert!(!state.is_enabled());
}

#[test]
fn cut_keeps_whole_characters() {
    assert_eq!(cut("abc", 10), "abc");
    assert_eq!(cut("abc", 2), "ab");
    assert_eq!(cut("éé", 3), "é");
    assert_eq!(cut("éé", 1), "");
    assert_eq!(cut("日本", 4), "日");
}

fn spelling(id: u64, range: Range<usize>) -> Decoration {
    Decoration {
        id,
        range,
        severity: Severity::Error,
        stroke: Stroke::Squiggly,
        tooltip: None,
    }
}

#[test]
fn decorations_are_set_checked_and_cleared_per_source() {
    let mut state = State::new();
    state.set_text("hello");
    assert_eq!(
        state.set_decorations("spell", vec![spelling(1, 3..9)]),
        Err(DecorationError::OutOfText { id: 1 })
    );
    assert!(state.decorations("spell").is_empty());
    state
        .set_decorations("spell", vec![spelling(1, 0..2)])
        .expect("valid");
    assert_eq!(state.decorations("spell").len(), 1);
    state.clear_decorations("spell");
    assert!(state.decorations("spell").is_empty());
}

#[test]
fn typing_moves_the_decorations_after_the_caret() {
    let mut state = State::new();
    state.set_text("abc def");
    state
        .set_decorations("spell", vec![spelling(1, 4..7)])
        .expect("valid");
    // The caret is at the end: typing there leaves the range alone.
    typed(&mut state, "!");
    assert_eq!(state.decorations("spell")[0].range, 4..7);
    // Typing at the start shifts it by the inserted bytes.
    motion(&mut state, Motion::DocumentStart);
    typed(&mut state, "xx");
    assert_eq!(state.text(), "xxabc def!");
    assert_eq!(state.decorations("spell")[0].range, 6..9);
}

#[test]
fn typing_inside_a_range_keeps_it_covering_the_text() {
    let mut state = State::new();
    state.set_text("abcdef");
    state
        .set_decorations("spell", vec![spelling(1, 1..5)])
        .expect("valid");
    motion(&mut state, Motion::DocumentStart);
    motion(&mut state, Motion::Right);
    motion(&mut state, Motion::Right);
    typed(&mut state, "Z");
    assert_eq!(state.text(), "abZcdef");
    assert_eq!(state.decorations("spell")[0].range, 1..6);
}

#[test]
fn deleting_the_decorated_text_drops_the_decoration() {
    let mut state = State::new();
    state.set_text("abcdef");
    state
        .set_decorations("spell", vec![spelling(1, 2..4)])
        .expect("valid");
    let _ = state.update(Message::Edit(Action::Select(Motion::DocumentStart)));
    let _ = state.update(Message::Edit(Action::Edit(Edit::Delete)));
    assert_eq!(state.text(), "");
    assert!(state.decorations("spell").is_empty());
}

#[test]
fn undo_moves_the_decorations_back() {
    let mut state = State::new();
    state.set_text("abc");
    state
        .set_decorations("spell", vec![spelling(1, 1..3)])
        .expect("valid");
    motion(&mut state, Motion::DocumentStart);
    paste(&mut state, "xx");
    assert_eq!(state.decorations("spell")[0].range, 3..5);
    let _ = state.update(Message::Undo);
    assert_eq!(state.text(), "abc");
    assert_eq!(state.decorations("spell")[0].range, 1..3);
}

#[test]
fn replace_range_replaces_the_text_and_moves_the_decorations() {
    let mut state = State::new();
    state.set_text("teh cat sat");
    state
        .set_decorations("spell", vec![spelling(1, 0..3), spelling(2, 8..11)])
        .expect("valid");
    assert!(state.replace_range(0..3, "the"));
    assert_eq!(state.text(), "the cat sat");
    // The decorated word was replaced, so its decoration is gone; the other one stays put.
    assert_eq!(state.decorations("spell").len(), 1);
    assert_eq!(state.decorations("spell")[0].id, 2);
    assert_eq!(state.decorations("spell")[0].range, 8..11);
    assert!(state.take_outbox().contains(&Out::TextChanged));
}

#[test]
fn replace_range_with_a_longer_text_moves_the_later_decorations() {
    let mut state = State::new();
    state.set_text("a bad b");
    state
        .set_decorations("spell", vec![spelling(1, 2..5), spelling(2, 6..7)])
        .expect("valid");
    assert!(state.replace_range(2..5, "good"));
    assert_eq!(state.text(), "a good b");
    // The replaced word loses its decoration; the later one moves by the difference.
    assert_eq!(state.decorations("spell").len(), 1);
    assert_eq!(state.decorations("spell")[0].id, 2);
    assert_eq!(state.decorations("spell")[0].range, 7..8);
}

#[test]
fn replace_range_is_one_undo_step() {
    let mut state = State::new();
    state.set_text("one two");
    assert!(state.replace_range(4..7, "2"));
    let _ = state.update(Message::Undo);
    assert_eq!(state.text(), "one two");
}

#[test]
fn replace_range_refuses_what_is_not_text() {
    let mut state = State::new();
    state.set_text("é!");
    assert!(!state.replace_range(1..2, "x"), "inside a character");
    assert!(!state.replace_range(0..9, "x"), "past the end");
    let (start, end) = (2, 1);
    assert!(!state.replace_range(start..end, "x"), "reversed");
    assert!(!state.replace_range(1..1, ""), "nothing to do");
    assert_eq!(state.text(), "é!");
    assert!(state.take_outbox().is_empty());
}

#[test]
fn replace_range_is_refused_while_disabled() {
    let mut state = State::new();
    state.set_text("abc");
    state.set_enabled(false);
    assert!(!state.replace_range(0..1, "x"));
    assert_eq!(state.text(), "abc");
}

#[test]
fn replace_range_with_empty_text_deletes() {
    let mut state = State::new();
    state.set_text("a-b");
    assert!(state.replace_range(1..2, ""));
    assert_eq!(state.text(), "ab");
    assert_eq!(state.len, 2);
}

#[test]
fn replace_range_with_empty_text_at_the_cap_drops_only_the_covered_decorations() {
    let mut state = State::new();
    state.set_text(&"x".repeat(1000));
    // The source is full: decoration i covers the byte 2i, the odd bytes are plain.
    let items = (0..MAX_DECORATIONS)
        .map(|i| spelling(i as u64 + 1, 2 * i..2 * i + 1))
        .collect();
    state
        .set_decorations("spell", items)
        .expect("500 is the cap");

    // Deleting byte 0 removes decoration 1, the only one it covers: removing text never
    // fails, even at the cap.
    assert!(state.replace_range(0..1, ""));
    let left = state.decorations("spell");
    assert_eq!(left.len(), MAX_DECORATIONS - 1);
    assert_eq!(left[0].id, 2);
    assert_eq!(left[0].range, 1..2);

    // A replacement of plain text moves every decoration and drops none.
    assert!(state.replace_range(0..1, "yy"));
    assert_eq!(state.decorations("spell").len(), MAX_DECORATIONS - 1);
    assert_eq!(state.decorations("spell")[0].range, 2..3);
}

/// A composer with `text` and the decorations `items` (id and range), all in "spell".
fn decorated_with(text: &str, items: &[(u64, Range<usize>)]) -> State {
    let mut state = State::new();
    state.set_text(text);
    let items = items
        .iter()
        .map(|(id, range)| spelling(*id, range.clone()))
        .collect();
    state.set_decorations("spell", items).expect("valid");
    state
}

/// The (id, range) of every decoration of "spell", in order.
fn ranges(state: &State) -> Vec<(u64, Range<usize>)> {
    state
        .decorations("spell")
        .iter()
        .map(|item| (item.id, item.range.clone()))
        .collect()
}

/// Puts the caret at byte `offset` of an ASCII text, from the start.
fn caret_at_ascii(state: &mut State, offset: usize) {
    motion(state, Motion::DocumentStart);
    for _ in 0..offset {
        motion(state, Motion::Right);
    }
}

/// "ab" before the edit, "hello" and the repeated "ll" on it, "world" after.
fn repeated_letters() -> State {
    decorated_with(
        "ab hello world",
        &[(1, 0..2), (2, 3..8), (3, 5..7), (4, 9..14)],
    )
}

#[test]
fn typing_inside_a_repeated_letter_moves_each_decoration_exactly() {
    let mut state = repeated_letters();
    caret_at_ascii(&mut state, 5);
    typed(&mut state, "l");
    assert_eq!(state.text(), "ab helllo world");
    // The inserted "l" is at 5: the decoration of "ll" moves past it, the others follow
    // the text they cover. A comparison of the texts would have put it at 7.
    assert_eq!(
        ranges(&state),
        vec![(1, 0..2), (2, 3..9), (3, 6..8), (4, 10..15)]
    );
}

#[test]
fn typing_over_a_selection_drops_the_decoration_it_replaces() {
    let mut state = repeated_letters();
    caret_at_ascii(&mut state, 5);
    let _ = state.update(Message::Edit(Action::Select(Motion::Right)));
    let _ = state.update(Message::Edit(Action::Select(Motion::Right)));
    typed(&mut state, "X");
    assert_eq!(state.text(), "ab heXo world");
    // The selected "ll" is replaced, so its decoration goes; "hello" and "world" follow.
    assert_eq!(ranges(&state), vec![(1, 0..2), (2, 3..7), (4, 8..13)]);
}

#[test]
fn typed_bracket_wraps_the_selection_when_surround_is_on() {
    let mut state = State::new();
    state.set_surround_with(true);
    typed(&mut state, "hello world");
    select_line(&mut state, 0, 5);
    typed(&mut state, "(");
    assert_eq!(state.text(), "(hello) world");
    // The wrapped text stays selected, between the markers.
    assert_eq!(state.selection_range(), 1..6);
    // The wrap is one undo step.
    let _ = state.update(Message::Undo);
    assert_eq!(state.text(), "hello world");
}

#[test]
fn typed_markup_character_wraps_the_selection_with_the_same_character() {
    let mut state = State::new();
    state.set_surround_with(true);
    typed(&mut state, "hello world");
    select_line(&mut state, 6, 11);
    typed(&mut state, "*");
    assert_eq!(state.text(), "hello *world*");
    assert_eq!(state.selection_range(), 7..12);
}

#[test]
fn typed_character_replaces_the_selection_when_surround_is_off() {
    let mut state = State::new();
    state.set_surround_with(false);
    typed(&mut state, "hello world");
    select_line(&mut state, 0, 5);
    typed(&mut state, "(");
    assert_eq!(state.text(), "( world");
}

#[test]
fn a_typed_emoticon_becomes_its_emoji_after_a_space_when_on() {
    let mut state = State::new();
    state.set_auto_replace_emoji(true);
    typed(&mut state, ":) ");
    assert_eq!(state.text(), "\u{1F642} ");
    assert_eq!(state.caret_byte(), "\u{1F642} ".len());
}

#[test]
fn a_typed_emoticon_becomes_its_emoji_before_a_line_break_when_on() {
    let mut state = State::new();
    state.set_auto_replace_emoji(true);
    typed(&mut state, ":)");
    let _ = state.update(Message::Edit(Action::Edit(Edit::Enter)));
    assert_eq!(state.text(), "\u{1F642}\n");
}

#[test]
fn a_typed_emoticon_is_kept_when_the_switch_is_off() {
    let mut state = State::new();
    state.set_auto_replace_emoji(false);
    typed(&mut state, ":) ");
    assert_eq!(state.text(), ":) ");
}

#[test]
fn an_emoticon_inside_a_word_is_kept() {
    let mut state = State::new();
    state.set_auto_replace_emoji(true);
    typed(&mut state, "a:) ");
    assert_eq!(state.text(), "a:) ");
}

#[test]
fn an_emoticon_after_a_space_is_replaced() {
    let mut state = State::new();
    state.set_auto_replace_emoji(true);
    typed(&mut state, "hi :) ");
    assert_eq!(state.text(), "hi \u{1F642} ");
}

#[test]
fn a_caret_alone_does_not_surround_even_when_on() {
    let mut state = State::new();
    state.set_surround_with(true);
    typed(&mut state, "hello");
    select_line(&mut state, 0, 0);
    typed(&mut state, "(");
    assert_eq!(state.text(), "(hello");
}

#[test]
fn backspace_in_a_run_of_letters_moves_each_decoration_exactly() {
    // "x aaa y": "x" before, "aa" and the middle "a" on the edit, "y" after.
    let mut state = decorated_with("x aaa y", &[(1, 0..1), (2, 2..4), (3, 3..4), (4, 6..7)]);
    caret_at_ascii(&mut state, 4);
    let _ = state.update(Message::Edit(Action::Edit(Edit::Backspace)));
    assert_eq!(state.text(), "x aa y");
    // The deleted byte is the middle "a" (3..4), which drops; "aa" shrinks; "y" moves.
    assert_eq!(ranges(&state), vec![(1, 0..1), (2, 2..3), (4, 5..6)]);
}

#[test]
fn offsets_count_lines_and_bytes() {
    assert_eq!(
        offset_of("ab\ncé\nd", Position { line: 1, column: 3 }),
        Some(6)
    );
    assert_eq!(offset_of("ab", Position { line: 1, column: 0 }), None);
}

#[test]
fn a_decoration_click_is_forwarded_as_an_out() {
    let mut state = State::new();
    let anchor = Rectangle::new(iced::Point::new(1.0, 2.0), iced::Size::new(3.0, 4.0));
    let _ = state.update(Message::DecorationClicked {
        source: "spell",
        id: 9,
        anchor,
    });
    assert_eq!(
        state.take_outbox(),
        vec![Out::DecorationClicked {
            source: "spell",
            id: 9,
            anchor,
        }]
    );
}

#[test]
fn position_of_counts_lines_and_bytes() {
    // "é" is two bytes: the byte after it is the third byte of line 1.
    assert_eq!(position_of("ab\ncé\nd", 6), Position { line: 1, column: 3 });
    assert_eq!(position_of("ab", 0), Position { line: 0, column: 0 });
}

#[test]
fn the_caret_byte_follows_the_caret() {
    let mut state = State::new();
    state.set_text("hé @al");
    assert_eq!(state.caret_byte(), 7);
    motion(&mut state, Motion::Left);
    assert_eq!(state.caret_byte(), 6);
    motion(&mut state, Motion::DocumentStart);
    assert_eq!(state.caret_byte(), 0);
}

#[test]
fn the_caret_byte_counts_bytes_across_lines() {
    let mut state = State::new();
    state.set_text("ab\ncé");
    assert_eq!(state.caret_byte(), "ab\ncé".len());
}

#[test]
fn escape_while_the_popup_is_open_keeps_the_text() {
    let mut state = State::new();
    state.set_text("hi @al");
    state.set_autocomplete(autocomplete::Routing::EscapeOnly);
    let _ = state.update(Message::Autocomplete(autocomplete::Key::Dismiss));
    assert_eq!(
        state.take_autocomplete_keys(),
        vec![autocomplete::Key::Dismiss]
    );
    assert_eq!(state.text(), "hi @al");
    assert!(state.take_outbox().is_empty());
}

#[test]
fn autocomplete_keys_are_queued_only_while_enabled() {
    let mut state = State::new();
    state.set_autocomplete(autocomplete::Routing::Navigation);
    let _ = state.update(Message::Autocomplete(autocomplete::Key::Accept));
    assert_eq!(
        state.take_autocomplete_keys(),
        vec![autocomplete::Key::Accept]
    );
    assert!(state.take_autocomplete_keys().is_empty());
    state.set_enabled(false);
    let _ = state.update(Message::Autocomplete(autocomplete::Key::Accept));
    assert!(state.take_autocomplete_keys().is_empty());
    assert!(state.take_outbox().is_empty());
}

#[test]
fn a_key_the_popup_does_not_take_is_not_queued() {
    let mut state = State::new();
    state.set_autocomplete(autocomplete::Routing::EscapeOnly);
    let _ = state.update(Message::Autocomplete(autocomplete::Key::Accept));
    assert!(state.take_autocomplete_keys().is_empty());
}

#[test]
fn a_closed_popup_queues_nothing() {
    let mut state = State::new();
    let _ = state.update(Message::Autocomplete(autocomplete::Key::Dismiss));
    assert!(state.take_autocomplete_keys().is_empty());
}

#[test]
fn closing_the_popup_drops_the_queued_keys() {
    let mut state = State::new();
    state.set_autocomplete(autocomplete::Routing::Navigation);
    let _ = state.update(Message::Autocomplete(autocomplete::Key::Down));
    state.set_autocomplete(autocomplete::Routing::Closed);
    assert!(state.take_autocomplete_keys().is_empty());
}

#[test]
fn the_queue_keeps_the_newest_keys_only() {
    let mut state = State::new();
    state.set_autocomplete(autocomplete::Routing::Navigation);
    let _ = state.update(Message::Autocomplete(autocomplete::Key::Dismiss));
    let _ = state.update(Message::Autocomplete(autocomplete::Key::Up));
    for _ in 0..MAX_AUTOCOMPLETE_KEYS - 1 {
        let _ = state.update(Message::Autocomplete(autocomplete::Key::Accept));
    }
    let keys = state.take_autocomplete_keys();
    assert_eq!(keys.len(), MAX_AUTOCOMPLETE_KEYS);
    assert_eq!(
        keys.first(),
        Some(&autocomplete::Key::Up),
        "the oldest is dropped"
    );
    assert_eq!(keys.last(), Some(&autocomplete::Key::Accept));
}

/// Selects `start..end` of the first line of the editor (columns in bytes).
fn select_line(state: &mut State, start: usize, end: usize) {
    state.content.move_to(Cursor {
        position: Position {
            line: 0,
            column: end,
        },
        selection: Some(Position {
            line: 0,
            column: start,
        }),
    });
}

#[test]
fn typing_in_rich_mode_keeps_model_in_step() {
    let mut state = State::new();
    state.set_rich(true);
    typed(&mut state, "hé");
    assert_eq!(state.text(), "hé");
    assert_eq!(state.plain_text(), "hé");
    assert!(state.rich_html().is_some());
    assert_eq!(state.caret_byte(), "hé".len());
}

#[test]
fn format_message_wraps_the_selection_in_markdown() {
    let mut state = State::new();
    typed(&mut state, "hello");
    select_line(&mut state, 0, 5);
    assert!(state.has_selection());
    let _ = state.update(Message::Format(FormatAction::Bold));
    assert_eq!(state.text(), "**hello**");
}

#[test]
fn has_selection_is_false_without_a_selection() {
    let mut state = State::new();
    typed(&mut state, "hello");
    assert!(!state.has_selection());
}

#[test]
fn bold_toggle_styles_selection() {
    let mut state = State::new();
    state.set_rich(true);
    typed(&mut state, "hello");
    select_line(&mut state, 0, 5);
    state.apply_rich(RichAction::Bold);
    assert_eq!(state.text(), "hello");
    assert!(
        state
            .styles()
            .iter()
            .any(|s| s.kind == rich::StyleKind::Bold && s.start == 0 && s.end == 5),
        "styles: {:?}",
        state.styles()
    );
    assert_eq!(
        state.rich_states().map(|s| s.bold),
        Some(rich::ActionState::Reversed)
    );
}

#[test]
fn undo_redo_use_model_in_rich_mode() {
    let mut state = State::new();
    state.set_rich(true);
    paste(&mut state, "abc");
    assert_eq!(state.text(), "abc");
    let _ = state.update(Message::Undo);
    assert_eq!(state.text(), "");
    let _ = state.update(Message::Redo);
    assert_eq!(state.text(), "abc");
    assert_eq!(state.plain_text(), "abc");
}

#[test]
fn submit_rich_sends_html_format() {
    let mut state = State::new();
    state.set_rich(true);
    typed(&mut state, "hi");
    let html = state.rich_html().expect("HTML of a non-empty model");
    let _ = state.update(Message::Submit);
    let outbox = state.take_outbox();
    assert_eq!(
        outbox.last(),
        Some(&Out::Submit {
            text: html,
            format: TextFormat::Html,
            attachments: Vec::new(),
        })
    );
    assert_eq!(
        state.text(),
        "hi",
        "the app clears the composer after the send"
    );
    assert!(state.is_rich());
    state.clear();
    assert_eq!(state.text(), "");
    assert!(state.is_rich());
}

#[test]
fn set_rich_off_keeps_plain_text() {
    let mut state = State::new();
    state.set_rich(true);
    typed(&mut state, "ab");
    select_line(&mut state, 0, 2);
    state.apply_rich(RichAction::Bold);
    state.set_rich(false);
    assert!(!state.is_rich());
    assert_eq!(state.text(), "ab");
    assert!(state.styles().is_empty());
    let _ = state.update(Message::Undo);
    assert_eq!(state.text(), "ab", "the mode switch is not an undo step");
}

#[test]
fn set_rich_html_invalid_keeps_state() {
    let mut state = State::new();
    typed(&mut state, "x");
    assert!(state.set_rich_html("a</span>").is_err());
    assert!(!state.is_rich());
    assert_eq!(state.text(), "x");
    assert!(state.rich_html().is_none());
}

#[test]
fn rich_list_toggle_emits_text_changed() {
    let mut state = State::new();
    state.set_rich(true);
    typed(&mut state, "a");
    let _ = state.take_outbox();
    state.apply_rich(RichAction::OrderedList);
    assert!(state.take_outbox().contains(&Out::TextChanged));
}

#[test]
fn rich_nbsp_replacing_a_space_keeps_the_editor_in_step() {
    let mut state = State::new();
    state.set_rich(true);
    typed(&mut state, "a b");
    let _ = state.take_outbox();
    // The model stores a no-break space as a space: the editor must show the space again.
    assert!(state.replace_range(1..2, "\u{a0}"));
    assert_eq!(state.text(), "a b");
}

/// Types `text` at the caret of the composer, as a paste does.
fn rich_type(state: &mut State, text: &str) {
    let _ = state.update(Message::Edit(Action::Edit(Edit::Paste(Arc::new(
        text.to_owned(),
    )))));
}

#[test]
fn rich_enter_continues_a_list_and_an_empty_item_leaves_it() {
    let mut state = State::new();
    state.set_rich(true);
    rich_type(&mut state, "one");
    state.apply_rich(RichAction::UnorderedList);
    let _ = state.update(Message::Edit(Action::Edit(Edit::Enter)));
    rich_type(&mut state, "two");
    assert_eq!(state.text(), "• one\n• two");
    // Enter on the empty item: it leaves the list, so no marker is left on the new line.
    let _ = state.update(Message::Edit(Action::Edit(Edit::Enter)));
    let _ = state.update(Message::Edit(Action::Edit(Edit::Enter)));
    let html = state.rich_html().expect("not empty");
    assert_eq!(html.matches("<li>").count(), 2, "{html}");
    assert!(!state.text().ends_with("• "), "{:?}", state.text());
}

#[test]
fn rich_tab_indents_a_list_item_and_shift_tab_outdents_it() {
    let mut state = State::new();
    state.set_rich(true);
    rich_type(&mut state, "one");
    state.apply_rich(RichAction::UnorderedList);
    let _ = state.update(Message::Edit(Action::Edit(Edit::Enter)));
    rich_type(&mut state, "two");
    // A top-level item cannot be outdented: Shift+Tab then keeps the focus.
    assert_eq!(state.rich_list_keys(), (true, false));
    let _ = state.update(Message::Edit(Action::Edit(Edit::Indent)));
    assert_eq!(state.text(), "• one\n  • two");
    // Nothing comes before "two" at its level, so it cannot be indented again.
    assert_eq!(state.rich_list_keys(), (false, true));
    let _ = state.update(Message::Edit(Action::Edit(Edit::Unindent)));
    assert_eq!(state.text(), "• one\n• two");
}

#[test]
fn rich_tab_keeps_the_focus_outside_a_list() {
    let mut state = State::new();
    state.set_rich(true);
    rich_type(&mut state, "plain");
    assert_eq!(state.rich_list_keys(), (false, false));
    state.set_rich(false);
    assert_eq!(state.rich_list_keys(), (false, false));
}

#[test]
fn rich_format_keys_apply_the_rich_actions() {
    let mut state = State::new();
    state.set_rich(true);
    rich_type(&mut state, "hello");
    select_line(&mut state, 0, 5);
    let _ = state.update(Message::Format(FormatAction::Bold));
    assert!(
        state
            .rich_html()
            .expect("not empty")
            .contains("<strong>hello</strong>")
    );
    select_line(&mut state, 0, 5);
    let _ = state.update(Message::Format(FormatAction::Code));
    assert!(state.rich_html().expect("not empty").contains("<code>"));
}

#[test]
fn rich_mention_is_one_pill_deleted_as_one_unit() {
    let mut state = State::new();
    state.set_rich(true);
    state.set_text("hi @al");
    let url = "https://matrix.to/#/@alice:example.org";
    assert!(state.insert_mention(3..6, url, "@alice"));
    assert_eq!(state.text(), "hi @alice ");
    assert_eq!(state.decorations(RICH_PILLS).len(), 1);
    assert_eq!(state.decorations(RICH_PILLS)[0].range, 3..9);
    // The space after the pill goes first, then one backspace inside the pill takes all of it.
    let _ = state.update(Message::Edit(Action::Edit(Edit::Backspace)));
    assert_eq!(state.text(), "hi @alice");
    let _ = state.update(Message::Edit(Action::Edit(Edit::Backspace)));
    assert_eq!(state.text(), "hi ");
    assert!(state.decorations(RICH_PILLS).is_empty());
    assert!(!state.rich_html().unwrap_or_default().contains("matrix.to"));
}

#[test]
fn rich_mention_needs_rich_mode_and_a_model_that_accepts_it() {
    let mut state = State::new();
    state.set_text("hi @al");
    assert!(!state.insert_mention(3..6, "https://matrix.to/#/@alice:example.org", "@alice"));
    assert_eq!(state.text(), "hi @al");
}

#[test]
fn rich_html_of_a_sent_message_reopens_as_the_same_html() {
    let html = "<ul><li>one</li></ul><p><a href=\"https://matrix.to/#/@alice:example.org\">Alice</a> <a href=\"https://example.org/\">docs</a></p>";
    let mut state = State::new();
    state.set_rich_html(html).expect("valid html");
    let sent = state.rich_html().expect("not empty");
    assert!(sent.contains("<a href=\"https://matrix.to/#/@alice:example.org\">Alice</a>"));
    assert_eq!(state.decorations(RICH_PILLS).len(), 1, "the pill is drawn");
    // The message opened for edit (or as a draft) is the message that was sent.
    let mut again = State::new();
    again.set_rich_html(&sent).expect("valid html");
    assert_eq!(again.rich_html().as_deref(), Some(sent.as_str()));
    assert_eq!(again.text(), state.text());
}

#[test]
fn rich_blank_submit_sends_nothing() {
    let mut state = State::new();
    state.set_rich(true);
    state.set_text(" \n\t ");
    let _ = state.update(Message::Submit);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn enter_in_list_makes_new_item() {
    let mut state = State::new();
    state.set_rich(true);
    state.apply_rich(RichAction::UnorderedList);
    typed(&mut state, "a");
    let _ = state.update(Message::Edit(Action::Edit(Edit::Enter)));
    typed(&mut state, "b");
    // The model ends a list item with a newline in its plain text.
    assert_eq!(state.plain_text().trim_end(), "a\nb");
    assert_eq!(state.text().lines().count(), 2);
    assert!(
        state
            .text()
            .lines()
            .nth(1)
            .is_some_and(|l| l.ends_with('b'))
    );
}

#[test]
fn clear_keeps_rich_mode() {
    let mut state = State::new();
    state.set_rich(true);
    typed(&mut state, "abc");
    state.clear();
    assert!(state.is_rich());
    assert_eq!(state.text(), "");
    assert_eq!(state.plain_text(), "");
    assert!(state.rich_html().is_none());
}

/// A PNG attachment of 8 by 8 pixels, which the image editor can edit.
fn editable_png(name: &str) -> Attachment {
    Attachment::new(name, "image/png", attachments::png_bytes(8, 8))
}

/// An edit that hides the whole 8 by 8 picture.
fn hide_all_edit() -> Arc<crate::image_edit::Edit> {
    Arc::new(crate::image_edit::Edit {
        marks: vec![Arc::new(crate::image_edit::Mark::Cover {
            area: Rectangle::new(iced::Point::ORIGIN, iced::Size::new(8.0, 8.0)),
            ink: crate::image_edit::Ink([0, 0, 0]),
        })],
        ..crate::image_edit::Edit::default()
    })
}

/// An edit that keeps the top-left 4 by 4 pixels.
fn crop_edit() -> Arc<crate::image_edit::Edit> {
    Arc::new(crate::image_edit::Edit {
        crop: Some(Rectangle::new(
            iced::Point::ORIGIN,
            iced::Size::new(4.0, 4.0),
        )),
        ..crate::image_edit::Edit::default()
    })
}

/// The RGBA size of a thumbnail handle.
fn thumbnail_size(handle: &Option<Handle>) -> Option<(u32, u32)> {
    match handle {
        Some(Handle::Rgba { width, height, .. }) => Some((*width, *height)),
        _ => None,
    }
}

/// The rendered file of `edit` on `original`, as the blocking task gives it.
fn rendered(original: &Attachment, edit: &crate::image_edit::Edit) -> Box<Rendered> {
    Box::new(crate::image_edit::codec::render(original, edit).expect("a rendered picture"))
}

/// The ticket of the first attachment waiting for its edited file.
fn waiting_ticket(state: &State) -> EditTicket {
    state.attachments[0]
        .attachment
        .waiting
        .expect("an edit is waiting")
}

#[test]
fn a_stale_original_thumbnail_is_dropped_during_the_render() {
    let mut state = State::new();
    let original = editable_png("private.png");
    let _ = state.add_attachment(original.clone()).expect("added");
    let id = state.attachments[0].id;
    let generation = state.attachments[0].thumbnail_generation;
    let stale = Handle::from_rgba(1, 1, vec![255, 0, 0, 255]);
    assert!(state.apply_edit(id, hide_all_edit()).is_some());
    let ticket = waiting_ticket(&state);
    // The answer of the original file arrives while the edited file is made.
    let _ = state.update(Message::ThumbnailReady {
        id,
        generation,
        thumbnail: Some(stale),
    });
    assert!(
        state.attachments[0].thumbnail.is_none(),
        "the original thumbnail must not show what was hidden"
    );
    let edit = hide_all_edit();
    let _ = state.update(Message::EditReady(ticket, Ok(rendered(&original, &edit))));
    assert_eq!(
        thumbnail_size(&state.attachments[0].thumbnail),
        Some((8, 8)),
        "the edited thumbnail is shown"
    );
}

#[test]
fn a_stale_original_thumbnail_is_dropped_after_the_render() {
    let mut state = State::new();
    let original = editable_png("private.png");
    let _ = state.add_attachment(original.clone()).expect("added");
    let id = state.attachments[0].id;
    let generation = state.attachments[0].thumbnail_generation;
    assert!(state.apply_edit(id, hide_all_edit()).is_some());
    let ticket = waiting_ticket(&state);
    let edit = hide_all_edit();
    let _ = state.update(Message::EditReady(ticket, Ok(rendered(&original, &edit))));
    assert_eq!(
        thumbnail_size(&state.attachments[0].thumbnail),
        Some((8, 8))
    );
    // The late answer of the original file must not replace the edited thumbnail.
    let stale = Handle::from_rgba(1, 1, vec![255, 0, 0, 255]);
    let _ = state.update(Message::ThumbnailReady {
        id,
        generation,
        thumbnail: Some(stale),
    });
    assert_eq!(
        thumbnail_size(&state.attachments[0].thumbnail),
        Some((8, 8)),
        "the edited thumbnail stays"
    );
}

#[test]
fn a_stale_original_thumbnail_is_dropped_after_a_second_edit() {
    let mut state = State::new();
    let original = editable_png("private.png");
    let _ = state.add_attachment(original.clone()).expect("added");
    let id = state.attachments[0].id;
    let generation = state.attachments[0].thumbnail_generation;
    let edit = hide_all_edit();
    assert!(state.apply_edit(id, Arc::clone(&edit)).is_some());
    let first = waiting_ticket(&state);
    let _ = state.update(Message::EditReady(first, Ok(rendered(&original, &edit))));
    // A second edit crops the picture: its thumbnail is smaller.
    let crop = crop_edit();
    assert!(state.apply_edit(id, Arc::clone(&crop)).is_some());
    let second = waiting_ticket(&state);
    let stale = Handle::from_rgba(1, 1, vec![255, 0, 0, 255]);
    let _ = state.update(Message::ThumbnailReady {
        id,
        generation,
        thumbnail: Some(stale),
    });
    assert!(state.attachments[0].thumbnail.is_none());
    let _ = state.update(Message::EditReady(second, Ok(rendered(&original, &crop))));
    assert_eq!(
        thumbnail_size(&state.attachments[0].thumbnail),
        Some((4, 4))
    );
    let _ = state.update(Message::ThumbnailReady {
        id,
        generation,
        thumbnail: Some(Handle::from_rgba(1, 1, vec![255, 0, 0, 255])),
    });
    assert_eq!(
        thumbnail_size(&state.attachments[0].thumbnail),
        Some((4, 4)),
        "the second edit's thumbnail stays"
    );
}

#[test]
fn a_stale_thumbnail_is_dropped_for_one_attachment_only() {
    let mut state = State::new();
    let original = editable_png("private.png");
    let other = editable_png("other.png");
    let _ = state.add_attachment(original.clone()).expect("added");
    let _ = state.add_attachment(other).expect("added");
    let first_id = state.attachments[0].id;
    let first_generation = state.attachments[0].thumbnail_generation;
    let second_id = state.attachments[1].id;
    let second_generation = state.attachments[1].thumbnail_generation;
    assert!(state.apply_edit(first_id, hide_all_edit()).is_some());
    let _ = state.update(Message::ThumbnailReady {
        id: first_id,
        generation: first_generation,
        thumbnail: Some(Handle::from_rgba(1, 1, vec![255, 0, 0, 255])),
    });
    assert!(state.attachments[0].thumbnail.is_none());
    let other_thumbnail = Handle::from_rgba(2, 2, vec![0, 255, 0, 255]);
    let _ = state.update(Message::ThumbnailReady {
        id: second_id,
        generation: second_generation,
        thumbnail: Some(other_thumbnail),
    });
    assert_eq!(
        thumbnail_size(&state.attachments[1].thumbnail),
        Some((2, 2)),
        "the other attachment still gets its thumbnail"
    );
}

#[test]
fn an_edited_file_is_checked_against_the_file_and_total_limits() {
    assert!(matches!(
        edits::check_edited_size("a.png", MAX_ATTACHMENT_BYTES, 0),
        Ok(())
    ));
    assert!(matches!(
        edits::check_edited_size("a.png", MAX_ATTACHMENT_BYTES + 1, 0),
        Err(AttachError::EditTooLarge { name, max })
            if name == "a.png" && max == MAX_ATTACHMENT_BYTES
    ));
    let other = MAX_TOTAL_BYTES - MAX_ATTACHMENT_BYTES;
    assert!(matches!(
        edits::check_edited_size("a.png", MAX_ATTACHMENT_BYTES, other),
        Ok(())
    ));
    assert!(matches!(
        edits::check_edited_size("a.png", MAX_ATTACHMENT_BYTES, other + 1),
        Err(AttachError::EditTotalTooLarge { max }) if max == MAX_TOTAL_BYTES
    ));
}

#[test]
fn an_edited_file_over_the_limits_enters_the_failed_state() {
    let mut state = State::new();
    let original = editable_png("private.png");
    let _ = state.add_attachment(original.clone()).expect("added");
    let id = state.attachments[0].id;
    assert!(state.apply_edit(id, hide_all_edit()).is_some());
    let ticket = waiting_ticket(&state);
    let big = Arc::new(vec![0u8; MAX_ATTACHMENT_BYTES + 1]);
    let oversized = Attachment {
        name: "private.png".to_owned(),
        mime: "image/png".to_owned(),
        data: Arc::clone(&big),
        waiting: None,
    };
    let made = Rendered {
        attachment: oversized,
        thumbnail: Handle::from_rgba(1, 1, vec![0, 0, 0, 0]),
    };
    let _ = state.take_outbox();
    let _ = state.update(Message::EditReady(ticket, Ok(Box::new(made))));
    assert!(matches!(
        state.attachments[0].edited,
        edits::Edited::Yes { failed: true, .. }
    ));
    assert_eq!(
        state.attachments[0].attachment.size(),
        0,
        "the original is not put back"
    );
    assert!(
        state
            .take_outbox()
            .contains(&Out::AttachmentRejected(AttachError::EditTooLarge {
                name: "private.png".to_owned(),
                max: MAX_ATTACHMENT_BYTES,
            }))
    );

    // With two big files beside it, an edited file that fits alone can pass the total limit.
    let mut state = State::new();
    let original = editable_png("private.png");
    let _ = state.add_attachment(original.clone()).expect("added");
    let id = state.attachments[0].id;
    let other = Attachment {
        name: "other.bin".to_owned(),
        mime: "application/octet-stream".to_owned(),
        data: Arc::clone(&big),
        waiting: None,
    };
    for _ in 0..2 {
        let next = state.next_id;
        state.next_id = state.next_id.wrapping_add(1);
        state.attachments.push(Chip::new(next, other.clone()));
    }
    assert!(state.apply_edit(id, hide_all_edit()).is_some());
    let ticket = waiting_ticket(&state);
    let made = Rendered {
        attachment: Attachment::new("private.png", "image/png", vec![1]),
        thumbnail: Handle::from_rgba(1, 1, vec![0, 0, 0, 0]),
    };
    let _ = state.take_outbox();
    let _ = state.update(Message::EditReady(ticket, Ok(Box::new(made))));
    assert!(matches!(
        state.attachments[0].edited,
        edits::Edited::Yes { failed: true, .. }
    ));
    assert_eq!(state.attachments[0].attachment.size(), 0);
    assert!(state.take_outbox().contains(&Out::AttachmentRejected(
        AttachError::EditTotalTooLarge {
            max: MAX_TOTAL_BYTES,
        }
    )));
}

#[test]
fn a_render_that_is_too_large_for_a_file_says_so_and_fails_the_edit() {
    let mut state = State::new();
    let _ = state
        .add_attachment(editable_png("private.png"))
        .expect("added");
    let id = state.attachments[0].id;
    assert!(state.apply_edit(id, hide_all_edit()).is_some());
    let ticket = waiting_ticket(&state);
    let _ = state.take_outbox();
    let _ = state.update(Message::EditReady(ticket, Err(Refusal::TooLarge)));
    assert!(matches!(
        state.attachments[0].edited,
        edits::Edited::Yes { failed: true, .. }
    ));
    assert_eq!(state.attachments[0].attachment.size(), 0);
    assert!(
        state
            .take_outbox()
            .contains(&Out::AttachmentRejected(AttachError::EditTooLarge {
                name: "private.png".to_owned(),
                max: MAX_ATTACHMENT_BYTES,
            }))
    );
}
