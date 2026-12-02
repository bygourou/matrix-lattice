use super::*;

fn node(kind: Kind, depth: usize, y: f32, offset: Option<Vector>) -> Node {
    Node {
        kind,
        depth,
        label: Some("row".to_owned()),
        bounds: Rectangle::new(Point::new(0.0, y), Size::new(100.0, 20.0)),
        focused: false,
        offset,
    }
}

#[test]
fn rows_of_a_scrolled_list_are_seen_where_they_are_drawn() {
    // A timeline at the bottom: content laid out 900 px down, scrolled by 900.
    let mut list = node(Kind::Scrollable, 0, 100.0, Some(Vector::new(0.0, 900.0)));
    list.bounds.height = 400.0;
    let nodes = [
        list,
        node(Kind::Text, 1, 1000.0, None),
        node(Kind::Text, 1, 100.0, None),
    ];
    let seen = visible(&nodes, Size::new(800.0, 600.0));
    let rows: Vec<_> = seen
        .iter()
        .filter(|s| s.is_text())
        .map(|s| s.rect.y)
        .collect();
    // The row at 1000 is on screen at 100; the one laid out at 100 is scrolled out.
    assert_eq!(rows, [100.0]);
}

#[test]
fn words_quotes_and_escapes() {
    assert_eq!(
        tokenize("click \"say \\\"hi\\\"\" 2\n"),
        ["click", "say \"hi\"", "2"]
    );
    assert_eq!(tokenize("type \"\""), ["type", ""]);
    assert_eq!(tokenize("  tree   5 "), ["tree", "5"]);
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|w| (*w).to_owned()).collect()
}

#[test]
fn wait_and_gone_take_a_text_and_seconds() {
    assert_eq!(
        parse_wait(&words(&["Welcome"])),
        Ok(("Welcome".to_owned(), 10.0))
    );
    assert_eq!(parse_wait(&words(&["x", "2.5"])), Ok(("x".to_owned(), 2.5)));
    assert!(parse_wait(&words(&["x", "soon"])).is_err());
    assert!(parse_wait(&words(&["x", "-1"])).is_err());
    assert!(parse_wait(&[]).is_err());
    assert!(parse_wait(&words(&["x", "1", "2"])).is_err());
}

#[test]
fn scroll_takes_lines_and_an_optional_point() {
    assert_eq!(parse_scroll(&words(&["-3"])), Ok((-3.0, None)));
    assert_eq!(
        parse_scroll(&words(&["2", "10", "20"])),
        Ok((2.0, Some(Point::new(10.0, 20.0))))
    );
    assert!(parse_scroll(&words(&["up"])).is_err());
    assert!(parse_scroll(&words(&["1", "2"])).is_err());
}

#[test]
fn pick_takes_one_or_more_paths() {
    assert!(parse_paths(&[]).is_err());
    assert_eq!(
        parse_paths(&words(&["a.png", "b b.png"])),
        Ok(vec![PathBuf::from("a.png"), PathBuf::from("b b.png")])
    );
}

#[test]
fn drop_takes_exactly_one_path() {
    assert_eq!(parse_drop(&words(&["a.png"])), Ok(PathBuf::from("a.png")));
    assert!(parse_drop(&words(&["a", "b"])).is_err());
    assert!(parse_drop(&[]).is_err());
}

#[test]
fn clipboard_reads_without_text_and_sets_with_it() {
    assert_eq!(parse_clipboard(&[]), Ok(None));
    assert_eq!(parse_clipboard(&words(&[""])), Ok(Some(String::new())));
    assert_eq!(parse_clipboard(&words(&["hi"])), Ok(Some("hi".to_owned())));
    assert!(parse_clipboard(&words(&["a", "b"])).is_err());
}

#[test]
fn resize_takes_two_sizes() {
    assert_eq!(
        parse_size(&words(&["800", "600"])),
        Ok(Size::new(800.0, 600.0))
    );
    assert!(parse_size(&words(&["0", "600"])).is_err());
    assert!(parse_size(&words(&["800"])).is_err());
    assert!(parse_size(&words(&["wide", "600"])).is_err());
}

#[test]
fn sleep_takes_milliseconds_up_to_thirty_seconds() {
    assert_eq!(
        parse_sleep(&words(&["500"])),
        Ok(Duration::from_millis(500))
    );
    assert!(parse_sleep(&words(&["30001"])).is_err());
    assert!(parse_sleep(&words(&["x"])).is_err());
    assert!(parse_sleep(&[]).is_err());
}

#[test]
fn only_new_toasts_are_reported() {
    let mut shown = words(&["a"]);
    assert_eq!(fresh_toasts(&mut shown, words(&["a", "b"])), words(&["b"]));
    assert_eq!(shown, words(&["a", "b"]));
    assert!(fresh_toasts(&mut shown, words(&["b"])).is_empty());
    let mut twice = words(&["a", "a"]);
    assert!(fresh_toasts(&mut twice, words(&["a"])).is_empty());
    assert_eq!(twice, words(&["a"]));
}

#[test]
fn a_toast_is_a_labelled_node_with_the_prefix() {
    let seen = |kind, label: &str| Seen {
        kind,
        label: Some(label.to_owned()),
        rect: Rectangle::new(Point::ORIGIN, Size::new(1.0, 1.0)),
        focused: false,
        offset_y: None,
    };
    let toast = seen(Kind::Label, &format!("{ACCESSIBLE_PREFIX}Saved"));
    assert_eq!(toast.toast(), Some("Saved"));
    assert!(
        !toast.is_text(),
        "a toast is listed as a toast, not as text"
    );
    assert_eq!(seen(Kind::Label, "Close").toast(), None);
    assert!(seen(Kind::Label, "Close").is_text());
    assert_eq!(seen(Kind::Text, "toast: x").toast(), None);
}

#[test]
fn click_rclick_and_hover_take_a_text_or_a_point() {
    let text = |query: &str, nth: usize| -> Result<Target, String> {
        Ok(Target::Text {
            query: query.to_owned(),
            nth,
        })
    };
    assert_eq!(
        parse_target(&words(&["General"]), "rclick"),
        text("General", 1)
    );
    assert_eq!(
        parse_target(&words(&["Send", "2"]), "click"),
        text("Send", 2)
    );
    assert_eq!(
        parse_target(&words(&["#input", "1"]), "click"),
        text("#input", 1)
    );
    assert_eq!(
        parse_target(&words(&["906", "180"]), "hover"),
        Ok(Target::Point(Point::new(906.0, 180.0)))
    );
    assert!(parse_target(&words(&["Send", "0"]), "click").is_err());
    assert!(parse_target(&words(&["Send", "first"]), "click").is_err());
    assert!(parse_target(&words(&["a", "b", "c"]), "hover").is_err());
    assert!(parse_target(&[], "rclick").is_err());
}

#[test]
fn tree_is_the_first_word_quoted_or_not() {
    assert!(is_tree_command("\"tree\" \"40\"\n"));
    assert!(is_tree_command("tree 5\n"));
    assert!(!is_tree_command("\"click\" \"tree\"\n"));
}

#[test]
fn shot_numbers_come_from_the_file_prefix() {
    assert_eq!(shot_number("007-login.png"), Some(7));
    assert_eq!(shot_number("123.png"), Some(123));
    assert_eq!(shot_number("x.png"), None);
    assert_eq!(shot_number(""), None);
}

#[test]
fn drag_takes_two_points() {
    assert_eq!(
        parse_drag(&words(&["1", "2", "3", "4"])),
        Ok((Point::new(1.0, 2.0), Point::new(3.0, 4.0)))
    );
    assert!(parse_drag(&words(&["1", "2", "3"])).is_err());
    assert!(parse_drag(&words(&["1", "2", "3", "x"])).is_err());
}
