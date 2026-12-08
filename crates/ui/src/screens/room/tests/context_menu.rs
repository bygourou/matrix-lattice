//! The message context menu of a right click, through the room's whole view: the timeline's stack,
//! its virtual list and the message rows, as the drive's `rclick` reaches them.
use super::*;
use crate::screens::{call, extras};
use iced::{Point, mouse};

/// The events of a pointer move onto `at`, as the drive's `hover` sends them.
fn hover(at: Point) -> Vec<iced::Event> {
    vec![iced::Event::Mouse(mouse::Event::CursorMoved {
        position: at,
    })]
}

/// The events of a right click at `at`, as the drive's `rclick` sends them: the pointer moves,
/// a frame is drawn, then the press and the release.
fn right_click(at: Point) -> Vec<iced::Event> {
    vec![
        iced::Event::Mouse(mouse::Event::CursorMoved { position: at }),
        iced::Event::Window(iced::window::Event::RedrawRequested(
            iced::time::Instant::now(),
        )),
        iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)),
        iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Right)),
    ]
}

/// A room with the one message `$one` loaded, joined and with its timeline reset.
fn room_with_message() -> State {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let _ = state.on_diff(ListDiff::Reset(vec![message_item("$one")]));
    state
}

/// A composer of 300 pixels under the timeline, as the app lays it out: the bottom message sits
/// above the composer and inside the timeline's viewport.
pub(super) fn composer<'a>() -> Element<'a, app::Message> {
    iced::widget::space().height(300.0).into()
}

/// A frame drawn, as the app draws one: the rows are measured and their reports applied.
pub(super) fn settle(state: &mut State, ext: &Extensions, ctx: &ExtCtx<'_>) {
    for _ in 0..3 {
        let messages: Vec<app::Message> = {
            let mut sim = iced_test::simulator(state.view(ext, ctx, composer(), false, None));
            let _ = sim.simulate([iced::Event::Window(iced::window::Event::RedrawRequested(
                iced::time::Instant::now(),
            ))]);
            sim.into_messages().collect()
        };
        apply(state, messages);
    }
}

/// The room's messages from `messages` are applied to `state`, as the app does.
fn apply(state: &mut State, messages: Vec<app::Message>) {
    for message in messages {
        if let app::Message::Room(room) = message {
            let _ = state.update(room);
        }
    }
}

/// Whether a hover and a right click on the message `$one` of `state` emit an `OpenMenu`.
fn right_click_opens_menu(state: &mut State, on_pill: bool) -> bool {
    right_click_opens_menu_under(state, on_pill, false)
}

/// [`right_click_opens_menu`] with the composer popup open over the timeline when `popup` is set.
fn right_click_opens_menu_under(state: &mut State, on_pill: bool, popup: bool) -> bool {
    let ext = Extensions::default();
    let extras = extras::State::default();
    let call = call::State;
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    settle(state, &ext, &ctx);
    let body = {
        let mut sim = iced_test::simulator(state.view(&ext, &ctx, composer(), popup, None));
        sim.find("Hello").expect("the message is shown").bounds()
    };
    let pill = {
        let mut sim = iced_test::simulator(state.view(&ext, &ctx, composer(), popup, None));
        sim.find("Jump to latest")
            .ok()
            .map(|target| target.bounds())
    };
    let target = match (on_pill, pill) {
        (true, Some(pill)) => pill,
        _ => body,
    };
    let at = Point::new(
        target.x + target.width / 2.0,
        target.y + target.height / 2.0,
    );
    // The pointer comes onto the row first: the row's hover shows its bar.
    let entered: Vec<app::Message> = {
        let mut sim = iced_test::simulator(state.view(&ext, &ctx, composer(), popup, None));
        sim.point_at(at);
        let _ = sim.simulate(hover(at));
        sim.into_messages().collect()
    };
    apply(state, entered);
    let messages: Vec<app::Message> = {
        let mut sim = iced_test::simulator(state.view(&ext, &ctx, composer(), popup, None));
        // The simulator reads its cursor from `point_at`, not from the events (the drive's
        // emulator follows the events), so the pointer is put where the events move it.
        sim.point_at(at);
        let _ = sim.simulate(right_click(at));
        sim.into_messages().collect()
    };
    messages.iter().any(|message| {
        matches!(
            message,
            app::Message::Room(Message::Action(actions::Message::OpenMenu { .. }))
        )
    })
}

/// A composer popup (a mention or emoji list) over the timeline hides the hover bars, not the
/// context menu: a row hovered under the popup still opens its menu on a right click.
#[test]
fn right_click_under_a_composer_popup_emits_open_menu() {
    let mut state = room_with_message();
    assert!(
        right_click_opens_menu_under(&mut state, false, true),
        "with a composer popup open, a right click on the message emits no OpenMenu"
    );
}

/// The height of the simulator's window (its default size).
const SCREEN_HEIGHT: f32 = 768.0;

/// A timeline item of one image message `id`, with no media loaded yet.
fn image_item(id: &str) -> TimelineItem {
    use lattice_core::api::MxcUri;
    use lattice_core::api::media::MediaRef;
    use lattice_core::api::timeline::{ImageInfo, MessageContent, MessageKind, TimelineContent};
    let mut picture = message_item(id);
    if let TimelineItemKind::Event(event) = &mut picture.kind {
        // Own, as the live picture is: its menu then has Edit and Remove too, and runs longer.
        event.is_own = true;
        event.content = TimelineContent::Message(MessageContent {
            body: "photo.png".to_owned(),
            formatted_html: None,
            kind: MessageKind::Image(ImageInfo {
                source: MediaRef {
                    uri: MxcUri::from("mxc://lattice.test/photo"),
                    source_json: "{}".to_owned(),
                },
                thumbnail: None,
                width: Some(640),
                height: Some(480),
                blurhash: None,
                mimetype: None,
            }),
        });
    }
    picture
}

/// The extras with the SaveMessage feature on, as the settings switch it.
fn with_save_message() -> extras::State {
    use lattice_core::api::{Command, Event, ExtrasCmd, ExtrasEvt, FeatureId};
    let mut extras = extras::State::default();
    extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: Vec::new(),
    }));
    let _ = extras.update(extras::Message::Toggle(FeatureId::SaveMessage, true));
    let request = match extras.take_outbox().as_slice() {
        [
            Command::Extras(ExtrasCmd::SetFeature {
                request,
                feature: FeatureId::SaveMessage,
                enabled: true,
            }),
        ] => *request,
        other => panic!("expected one SetFeature, got {other:?}"),
    };
    extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: Some(request),
        enabled: vec![FeatureId::SaveMessage],
    }));
    extras
}

/// The right-click menu of an image message lists Save message, as the text menus do: the
/// picture is a button, so the right press reaches the row's menu like a text row's does.
#[test]
fn image_message_right_click_menu_has_save_message() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let _ = state.on_diff(ListDiff::Reset(vec![image_item("$photo")]));
    let ext = Extensions::new();
    let extras = with_save_message();
    let call = call::State;
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    settle(&mut state, &ext, &ctx);
    let bounds = {
        let mut sim = iced_test::simulator(state.view(&ext, &ctx, composer(), false, None));
        sim.find("Alice").expect("the image row is shown").bounds()
    };
    let at = Point::new(
        bounds.x + bounds.width / 2.0,
        bounds.y + bounds.height / 2.0,
    );
    let entered: Vec<app::Message> = {
        let mut sim = iced_test::simulator(state.view(&ext, &ctx, composer(), false, None));
        sim.point_at(at);
        let _ = sim.simulate(hover(at));
        sim.into_messages().collect()
    };
    apply(&mut state, entered);
    let opened: Vec<app::Message> = {
        let mut sim = iced_test::simulator(state.view(&ext, &ctx, composer(), false, None));
        sim.point_at(at);
        let _ = sim.simulate(right_click(at));
        sim.into_messages().collect()
    };
    assert!(
        opened.iter().any(|message| matches!(
            message,
            app::Message::Room(Message::Action(actions::Message::OpenMenu { .. }))
        )),
        "a right click on the image emits no OpenMenu"
    );
    apply(&mut state, opened);
    let mut sim = iced_test::simulator(state.view(&ext, &ctx, composer(), false, None));
    // The menu scrolls at MAX_HEIGHT unless it may grow to the window: Save message is the last
    // entry, so the capped list leaves it below the window (the "..." menu shows it).
    let save = sim
        .find("Save message")
        .expect("the image's right-click menu has a Save message entry")
        .bounds();
    assert!(
        save.y + save.height <= SCREEN_HEIGHT,
        "Save message is cut off below the window, at y {}",
        save.y
    );
}

#[test]
fn right_click_on_a_message_emits_open_menu() {
    let mut state = room_with_message();
    assert!(
        right_click_opens_menu(&mut state, false),
        "a right click on the message emits no OpenMenu"
    );
}

/// The timeline scrolled up to a loaded message: its "Jump to latest" pill is shown, as the QA
/// testers had it, and the pill's layer lies over the message rows.
#[test]
fn right_click_on_a_message_with_the_jump_pill_shown_emits_open_menu() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let _ = state.on_diff(ListDiff::Reset(vec![
        message_item("$one"),
        message_item("$two"),
    ]));
    state.take_outbox();
    let _ = state.jump_to(RoomId::from("!design:lattice.test"), EventId::from("$one"));
    assert_eq!(state.list.anchor(), Anchor::Free);
    assert!(
        right_click_opens_menu(&mut state, false),
        "with the jump pill shown, a right click on the message emits no OpenMenu"
    );
}

#[test]
fn opening_the_menu_of_a_message_shows_its_entries() {
    let mut state = room_with_message();
    let _ = state.update(Message::Action(actions::Message::OpenMenu {
        target: target("$one"),
        at: Point::new(40.0, 40.0),
    }));
    let ext = Extensions::default();
    let extras = extras::State::default();
    let call = call::State;
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    let mut sim = iced_test::simulator(state.view(&ext, &ctx, composer(), false, None));
    assert!(
        sim.find("Reply").is_ok(),
        "the menu of a message shows no entries once opened"
    );
}

#[test]
fn right_click_over_the_jump_pill_on_a_message_emits_open_menu() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let _ = state.on_diff(ListDiff::Reset(vec![
        message_item("$one"),
        message_item("$two"),
    ]));
    state.take_outbox();
    let _ = state.jump_to(RoomId::from("!design:lattice.test"), EventId::from("$one"));
    assert!(
        right_click_opens_menu(&mut state, true),
        "a right click over the jump pill, on the message under it, emits no OpenMenu"
    );
}
