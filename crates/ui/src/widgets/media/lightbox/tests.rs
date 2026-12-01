use super::*;

fn size(width: f32, height: f32) -> Size {
    Size::new(width, height)
}

fn v(x: f32, y: f32) -> Vector {
    Vector::new(x, y)
}

fn picture() -> Picture {
    Picture {
        source: MediaRef {
            uri: lattice_core::api::MxcUri::from("mxc://lattice.test/cat"),
            source_json: String::new(),
        },
        name: "cat.png".to_owned(),
        sender: "Ada".to_owned(),
        timestamp_ms: 0,
        declared: Some((2000, 1000)),
        blurhash: None,
        preview: None,
        forward: None,
    }
}

fn solid(width: u32, height: u32) -> Decoded {
    let handle = Handle::from_rgba(1, 1, vec![0, 0, 0, 255]);
    let player = Player::new(vec![Frame {
        handle,
        delay: Duration::from_millis(100),
    }]);
    Decoded::new(player.expect("one frame"), (width, height))
}

/// A lightbox whose picture is decoded, with a viewport of `viewport`.
fn ready(natural: (u32, u32), viewport: Size) -> Lightbox {
    let mut lightbox = Lightbox::new(picture(), RequestId::next());
    let request = lightbox.request();
    lightbox.update(Message::Viewport(viewport));
    lightbox.update(Message::Decoded {
        request,
        decoded: Some(solid(natural.0, natural.1)),
    });
    lightbox
}

#[test]
fn the_timeline_preview_is_the_placeholder_before_the_full_file() {
    let preview = Handle::from_rgba(1, 1, vec![9, 9, 9, 255]);
    let mut with_preview = picture();
    with_preview.blurhash = Some("LEHV6nWB2yk8pyo0adR*.7kCMdnj".to_owned());
    with_preview.preview = Some(preview.clone());
    let lightbox = Lightbox::new(with_preview, RequestId::next());
    assert_eq!(lightbox.status(), Status::Loading);
    assert_eq!(lightbox.placeholder, Some(preview));

    let blurred = Lightbox::new(
        Picture {
            preview: None,
            ..picture()
        },
        RequestId::next(),
    );
    assert!(blurred.placeholder.is_none(), "no blurhash, no preview");
}

#[test]
fn a_wide_picture_fits_the_width_of_a_tall_window() {
    let scale = fit_scale((2000, 1000), size(400.0, 800.0));
    assert!((scale - 0.2).abs() < 1e-6);
    let rect = picture_rect(
        fit_view((2000, 1000), size(400.0, 800.0)),
        (2000, 1000),
        size(400.0, 800.0),
    );
    assert!((rect.width - 400.0).abs() < 1e-3);
    assert!((rect.height - 200.0).abs() < 1e-3);
    assert!((rect.y - 300.0).abs() < 1e-3, "centred vertically");
}

#[test]
fn a_tall_picture_fits_the_height_of_a_wide_window() {
    let scale = fit_scale((1000, 4000), size(800.0, 400.0));
    assert!((scale - 0.1).abs() < 1e-6);
    let rect = picture_rect(
        fit_view((1000, 4000), size(800.0, 400.0)),
        (1000, 4000),
        size(800.0, 400.0),
    );
    assert!((rect.height - 400.0).abs() < 1e-3);
    assert!((rect.x - 350.0).abs() < 1e-3, "centred horizontally");
}

#[test]
fn a_small_picture_is_not_enlarged_by_the_fit() {
    assert_eq!(fit_scale((100, 50), size(800.0, 600.0)), 1.0);
    assert_eq!(
        fit_scale((0, 0), size(800.0, 600.0)),
        1.0,
        "a zero side counts as one"
    );
}

#[test]
fn an_empty_area_fits_at_full_size() {
    assert_eq!(fit_scale((2000, 1000), size(0.0, 0.0)), 1.0);
}

#[test]
fn a_zoom_about_a_point_keeps_the_point_under_it() {
    let natural = (4000, 3000);
    let viewport = size(800.0, 600.0);
    let view = View {
        scale: 1.0,
        pan: v(0.0, 0.0),
    };
    let at = v(100.0, -50.0);
    let zoomed = zoom_about(view, 2.0, at, natural, viewport);
    assert_eq!(zoomed.scale, 2.0);
    assert_eq!(zoomed.pan, v(-100.0, 50.0));
    // The picture point under `at` before the zoom: (at - pan) / scale from the centre.
    let point = v(
        (at.x - view.pan.x) / view.scale,
        (at.y - view.pan.y) / view.scale,
    );
    let after = v(
        zoomed.pan.x + point.x * zoomed.scale,
        zoomed.pan.y + point.y * zoomed.scale,
    );
    assert!((after.x - at.x).abs() < 1e-3 && (after.y - at.y).abs() < 1e-3);
}

#[test]
fn a_zoom_out_stops_at_the_fit_and_a_zoom_in_at_the_maximum() {
    let natural = (2000, 1000);
    let viewport = size(400.0, 800.0);
    let fit = fit_view(natural, viewport);
    let out = zoom_about(fit, 0.5, v(0.0, 0.0), natural, viewport);
    assert!((out.scale - fit.scale).abs() < 1e-6);
    let mut view = fit;
    for _ in 0..40 {
        view = zoom_about(view, ZOOM_STEP, v(0.0, 0.0), natural, viewport);
    }
    assert_eq!(view.scale, MAX_SCALE);
}

#[test]
fn the_pan_is_clamped_to_the_overflow_of_the_picture() {
    // 1000 px picture at 100% in a 400 px window: 300 px either side.
    let clamped = clamp_pan(v(500.0, -10.0), (1000, 1000), 1.0, size(400.0, 400.0));
    assert_eq!(clamped, v(300.0, -10.0));
    // A picture smaller than the window cannot be panned.
    let small = clamp_pan(v(40.0, 40.0), (100, 100), 1.0, size(400.0, 400.0));
    assert_eq!(small, v(0.0, 0.0));
}

#[test]
fn the_double_click_toggles_between_fit_and_full_size() {
    let natural = (2000, 1000);
    let viewport = size(400.0, 800.0);
    let fit = fit_view(natural, viewport);
    let full = toggled_fit(fit, natural, viewport);
    assert_eq!(full.scale, 1.0);
    assert_eq!(full.pan, v(0.0, 0.0));
    let back = toggled_fit(
        View {
            scale: 1.0,
            pan: v(30.0, 0.0),
        },
        natural,
        viewport,
    );
    assert!((back.scale - fit.scale).abs() < 1e-6);
    assert_eq!(back.pan, v(0.0, 0.0));
}

#[test]
fn the_wheel_zooms_the_decoded_picture_about_the_cursor() {
    let mut lightbox = ready((4000, 3000), size(800.0, 600.0));
    lightbox.update(Message::Zoom {
        at: v(100.0, 0.0),
        factor: 2.0,
    });
    let shown = lightbox
        .shown(size(800.0, 600.0))
        .expect("a decoded picture");
    assert!((shown.scale - 2.0 * fit_scale((4000, 3000), size(800.0, 600.0))).abs() < 1e-4);
    assert!(shown.pan.x < 0.0, "the picture moves away from the cursor");
}

#[test]
fn a_drag_pans_only_a_picture_larger_than_the_window() {
    let mut lightbox = ready((4000, 3000), size(800.0, 600.0));
    lightbox.update(Message::Pan(v(50.0, 0.0)));
    assert_eq!(
        lightbox.shown(size(800.0, 600.0)).expect("shown").pan,
        v(0.0, 0.0),
        "at the fit"
    );
    lightbox.update(Message::ZoomIn);
    lightbox.update(Message::Pan(v(50.0, 0.0)));
    assert_eq!(
        lightbox.shown(size(800.0, 600.0)).expect("shown").pan.x,
        50.0
    );
}

#[test]
fn a_loading_picture_takes_no_zoom_until_it_is_decoded() {
    let mut lightbox = Lightbox::new(picture(), RequestId::next());
    lightbox.update(Message::Viewport(size(800.0, 600.0)));
    lightbox.update(Message::ZoomIn);
    assert_eq!(lightbox.status(), Status::Loading);
    assert!(lightbox.view.is_none(), "no zoom while loading");
}

#[test]
fn an_answer_of_another_request_is_ignored() {
    let mut lightbox = Lightbox::new(picture(), RequestId::next());
    lightbox.update(Message::Decoded {
        request: RequestId::next(),
        decoded: Some(solid(1, 1)),
    });
    assert_eq!(lightbox.status(), Status::Loading);
    lightbox.update(Message::Failed(RequestId::next()));
    assert_eq!(lightbox.status(), Status::Loading);
}

#[test]
fn a_failed_decode_or_fetch_shows_the_failure() {
    let mut lightbox = Lightbox::new(picture(), RequestId::next());
    let request = lightbox.request();
    lightbox.update(Message::Decoded {
        request,
        decoded: None,
    });
    assert_eq!(lightbox.status(), Status::Failed);
    let mut lightbox = Lightbox::new(picture(), request);
    lightbox.update(Message::Failed(request));
    assert_eq!(lightbox.status(), Status::Failed);
}

#[test]
fn the_turns_cycle_through_the_four_quarters() {
    let mut lightbox = Lightbox::new(picture(), RequestId::next());
    assert_eq!(lightbox.quarter_turns, 0);
    lightbox.update(Message::RotateRight);
    assert_eq!(lightbox.quarter_turns, 1);
    lightbox.update(Message::RotateLeft);
    lightbox.update(Message::RotateLeft);
    assert_eq!(
        lightbox.quarter_turns, 3,
        "left from 0 is three quarters right"
    );
    lightbox.update(Message::RotateRight);
    assert_eq!(lightbox.quarter_turns, 0, "a full turn is back to 0");
    for _ in 0..4 {
        lightbox.update(Message::RotateRight);
    }
    assert_eq!(lightbox.quarter_turns, 0);
}

#[test]
fn an_odd_turn_swaps_the_sides_of_the_picture() {
    assert_eq!(oriented((2000, 1000), 0), (2000, 1000));
    assert_eq!(oriented((2000, 1000), 1), (1000, 2000));
    assert_eq!(oriented((2000, 1000), 2), (2000, 1000));
    assert_eq!(oriented((2000, 1000), 3), (1000, 2000));
}

#[test]
fn a_turned_picture_fits_its_turned_sides() {
    let window = size(800.0, 400.0);
    let mut lightbox = ready((2000, 1000), window);
    let plain = lightbox.picture_area(window).expect("decoded");
    assert!((plain.width - 800.0).abs() < 1e-3 && (plain.height - 400.0).abs() < 1e-3);
    lightbox.update(Message::RotateRight);
    let turned = lightbox.picture_area(window).expect("decoded");
    assert!((turned.width - 200.0).abs() < 1e-3, "the sides are swapped");
    assert!((turned.height - 400.0).abs() < 1e-3);
    assert!((turned.x - 300.0).abs() < 1e-3, "still centred");
}

#[test]
fn the_unturned_frame_covers_the_turned_area() {
    let area = Rectangle {
        x: 100.0,
        y: 50.0,
        width: 200.0,
        height: 400.0,
    };
    assert_eq!(unturned(area, 0), area);
    assert_eq!(unturned(area, 2), area);
    let frame = unturned(area, 1);
    assert_eq!((frame.width, frame.height), (400.0, 200.0));
    assert_eq!(
        (frame.x + frame.width / 2.0, frame.y + frame.height / 2.0),
        (200.0, 250.0),
        "the same centre"
    );
}

#[test]
fn the_r_key_turns_right() {
    let press = iced::Event::Keyboard(keyboard::Event::KeyPressed {
        key: Key::Character("r".into()),
        modified_key: Key::Character("r".into()),
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers: iced::keyboard::Modifiers::empty(),
        text: None,
        repeat: false,
    });
    assert!(matches!(
        key_shortcut(press, iced::event::Status::Ignored, window::Id::unique()),
        Some(Message::RotateRight)
    ));
}

#[test]
fn the_date_follows_the_clock_of_the_account() {
    let lightbox = Lightbox::new(picture(), RequestId::next());
    assert_eq!(lightbox.clock(), ClockFormat::H24, "24-hour by default");
    assert_eq!(lightbox.with_twelve_hour(true).clock(), ClockFormat::H12);
}

#[test]
fn the_keys_zoom_and_the_modified_keys_do_not() {
    use iced::keyboard::Modifiers;
    let press = |text: &str, modifiers: Modifiers| {
        iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Character(text.into()),
            modified_key: Key::Character(text.into()),
            physical_key: keyboard::key::Physical::Unidentified(
                keyboard::key::NativeCode::Unidentified,
            ),
            location: keyboard::Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        })
    };
    let status = iced::event::Status::Ignored;
    let id = window::Id::unique();
    assert!(matches!(
        key_shortcut(press("+", Modifiers::empty()), status, id),
        Some(Message::ZoomIn)
    ));
    assert!(matches!(
        key_shortcut(press("=", Modifiers::empty()), status, id),
        Some(Message::ZoomIn)
    ));
    assert!(matches!(
        key_shortcut(press("-", Modifiers::empty()), status, id),
        Some(Message::ZoomOut)
    ));
    assert!(key_shortcut(press("-", Modifiers::CTRL), status, id).is_none());
    assert!(key_shortcut(press("a", Modifiers::empty()), status, id).is_none());
}
