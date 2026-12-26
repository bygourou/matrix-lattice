use iced::keyboard::{Location, Modifiers, key};
use iced_test::simulator::Simulator;

use super::*;

#[derive(Clone, Debug, PartialEq)]
enum Message {
    Moved(f32, f32),
    Done,
}

/// An area 200 px wide and 100 px high, driven event by event.
fn bench(face: Face, at: Position) -> Simulator<'static, Message> {
    Simulator::with_size(
        iced::Settings::default(),
        Size::new(200.0, 100.0),
        pad(
            face,
            at,
            "Area",
            100.0,
            |(x, y)| Message::Moved(x, y),
            Message::Done,
        ),
    )
}

fn press() -> Event {
    Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
}

fn release() -> Event {
    Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
}

fn frame() -> Event {
    Event::Window(window::Event::RedrawRequested(iced::time::Instant::now()))
}

fn move_to(sim: &mut Simulator<'_, Message>, x: f32, y: f32) {
    let position = Point::new(x, y);
    sim.point_at(position);
    sim.simulate([Event::Mouse(mouse::Event::CursorMoved { position })]);
}

fn key(named: Named, modifiers: Modifiers) -> Event {
    Event::Keyboard(keyboard::Event::KeyPressed {
        key: Key::Named(named),
        modified_key: Key::Named(named),
        physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
        location: Location::Standard,
        modifiers,
        text: None,
        repeat: false,
    })
}

#[test]
fn a_drag_is_told_once_per_frame_and_ends_with_done() {
    let mut sim = bench(Face::Square { hue: 0.0 }, (0.0, 0.0));
    move_to(&mut sim, 20.0, 50.0);
    sim.simulate([press()]);
    // Many moves in one frame: one message, the last position.
    for x in 0..50 {
        move_to(&mut sim, 50.0 + x as f32, 50.0);
    }
    move_to(&mut sim, 100.0, 25.0);
    sim.simulate([frame(), frame()]);
    // Out of the area: the handle stays at the edge.
    move_to(&mut sim, 900.0, -50.0);
    sim.simulate([release(), frame()]);
    let messages: Vec<Message> = sim.into_messages().collect();
    assert_eq!(
        messages,
        [
            Message::Moved(0.5, 0.75),
            Message::Moved(1.0, 1.0),
            Message::Done
        ]
    );
}

#[test]
fn moves_without_a_press_do_nothing() {
    let mut sim = bench(Face::Hues, (0.2, 0.5));
    move_to(&mut sim, 20.0, 50.0);
    move_to(&mut sim, 120.0, 50.0);
    sim.simulate([frame(), release()]);
    assert_eq!(sim.into_messages().count(), 0);
}

#[test]
fn the_arrows_move_a_focused_area_only() {
    let mut sim = bench(Face::Hues, (0.5, 0.5));
    sim.simulate([key(Named::ArrowRight, Modifiers::empty())]);
    // A click focuses it.
    move_to(&mut sim, 100.0, 50.0);
    sim.simulate([press(), release()]);
    sim.simulate([
        key(Named::ArrowRight, Modifiers::empty()),
        key(Named::ArrowLeft, Modifiers::SHIFT),
        key(Named::End, Modifiers::empty()),
        key(Named::Tab, Modifiers::empty()),
    ]);
    let moved: Vec<f32> = sim
        .into_messages()
        .filter_map(|message| match message {
            Message::Moved(x, _) => Some((x * 100.0).round() / 100.0),
            Message::Done => None,
        })
        .collect();
    assert_eq!(moved, [0.5, 0.51, 0.4, 1.0]);
}

#[test]
fn a_slider_gives_whole_values_of_its_range() {
    let mut sim = Simulator::with_size(
        iced::Settings::default(),
        Size::new(200.0, 100.0),
        slider("Amount", 15..=80, 15, Some, None),
    );
    let position = Point::new(100.0, 10.0);
    sim.point_at(position);
    sim.simulate([press(), release()]);
    let messages: Vec<Option<u8>> = sim.into_messages().collect();
    assert_eq!(messages, [Some(48), None]);
}
