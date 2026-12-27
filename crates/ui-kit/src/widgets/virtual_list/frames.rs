//! The list in a window: its real scrollable and row sensors, frame after frame, with the scrolls
//! it asks for. The rows are lower than the list guesses, as most rows of a chat are.

use iced::advanced::renderer::Headless;
use iced::advanced::{clipboard, mouse, widget::operation::Outcome};
use iced::widget::space;
use iced::{Element, Event, Length, Point, Renderer, Size, Task, window};
use iced_test::futures::futures::{StreamExt, executor::block_on};
use iced_test::runtime::user_interface::{Cache, UserInterface};
use iced_test::runtime::{Action, task};

use super::{Anchor, Message, State, virtual_list};

const SIZE: Size = Size::new(400.0, 600.0);
/// What iced scrolls for one line of the wheel.
const NOTCH: f32 = 60.0;
/// The height of most rows, and of the few high ones the list sees first.
const LOW: f32 = 26.0;
const HIGH: f32 = 62.0;

struct Window {
    /// The items are the heights of their rows.
    state: State<f32>,
    cache: Cache,
    renderer: Renderer,
    /// The offset the scrollable reported last.
    reported: f32,
}

impl Window {
    fn new(state: State<f32>) -> Self {
        let renderer = block_on(<Renderer as Headless>::new(
            iced::Font::DEFAULT,
            16.0.into(),
            None,
        ))
        .expect("a headless renderer");
        let mut window = Self {
            state,
            cache: Cache::default(),
            renderer,
            reported: 0.0,
        };
        window.settle();
        window
    }

    /// Gives `events` to the widgets, then their messages to the list, then runs its scrolls.
    /// Returns whether there was any message.
    fn send(&mut self, events: &[Event]) -> bool {
        let mut messages = Vec::new();
        let mut ui = UserInterface::build(
            view(&self.state),
            SIZE,
            std::mem::take(&mut self.cache),
            &mut self.renderer,
        );
        let _ = ui.update(
            events,
            mouse::Cursor::Available(Point::new(200.0, 300.0)),
            &mut self.renderer,
            &mut clipboard::Null,
            &mut messages,
        );
        self.cache = ui.into_cache();
        let any = !messages.is_empty();
        let mut tasks = Vec::new();
        for message in messages {
            if let Message::Scrolled(viewport) = &message {
                self.reported = viewport.absolute_offset().y;
            }
            tasks.push(self.state.update(message));
        }
        for task in tasks {
            self.run(task);
        }
        any
    }

    fn run(&mut self, task: Task<Message>) {
        let Some(stream) = task::into_stream(task) else {
            return;
        };
        for action in block_on(stream.collect::<Vec<_>>()) {
            let Action::Widget(mut operation) = action else {
                continue;
            };
            let mut ui = UserInterface::build(
                view(&self.state),
                SIZE,
                std::mem::take(&mut self.cache),
                &mut self.renderer,
            );
            loop {
                ui.operate(&self.renderer, &mut operation);
                match operation.finish() {
                    Outcome::Chain(next) => operation = next,
                    _ => break,
                }
            }
            self.cache = ui.into_cache();
        }
    }

    fn frame(&mut self) -> bool {
        self.send(&[Event::Window(window::Event::RedrawRequested(
            std::time::Instant::now(),
        ))])
    }

    fn settle(&mut self) {
        for _ in 0..50 {
            if !self.frame() {
                return;
            }
        }
        panic!("the list never settles");
    }

    /// Scrolls the wheel `times` before the next frame, up when `delta` is positive.
    fn wheel(&mut self, delta: f32, times: usize) {
        let event = Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0.0, y: delta },
        });
        self.send(&vec![event; times]);
        self.frame();
    }

    /// How far `scroll` moves the rows down on screen.
    fn moved(&mut self, scroll: impl FnOnce(&mut Self)) -> f32 {
        let row = self.state.top_anchor().0;
        let top = |state: &State<f32>| state.heights.offset_of(row) - state.offset;
        let before = top(&self.state);
        scroll(self);
        self.settle();
        assert_eq!(self.reported, self.state.offset, "the list knows its place");
        top(&self.state) - before
    }
}

fn view(state: &State<f32>) -> Element<'_, Message> {
    virtual_list(
        state,
        |height| space().width(Length::Fill).height(*height).into(),
        |message| message,
    )
}

#[track_caller]
fn assert_near(moved: f32, expected: f32) {
    assert!((moved - expected).abs() < 1.0, "{moved} for {expected}");
}

/// A room of 900 messages at its newest ones, which are high.
fn room() -> Window {
    let mut rows = vec![LOW; 900];
    rows[888..].fill(HIGH);
    let window = Window::new(State::timeline(rows));
    assert_eq!(window.state.anchor(), Anchor::Bottom);
    window
}

/// A plain list whose first rows are high, scrolled far from them.
fn plain() -> Window {
    let mut rows = vec![LOW; 900];
    rows[..12].fill(HIGH);
    let mut window = Window::new(State::new(rows));
    let task = window.state.scroll_to(880);
    window.run(task);
    window.settle();
    window
}

#[test]
fn a_notch_from_the_end_moves_by_a_notch() {
    let mut window = room();
    assert_near(window.moved(|w| w.wheel(NOTCH, 1)), NOTCH);
    assert_eq!(window.state.anchor(), Anchor::Free);
    assert_near(window.moved(|w| w.wheel(NOTCH, 1)), NOTCH);
}

#[test]
fn fast_notches_move_by_their_sum() {
    for mut window in [room(), plain()] {
        let up = window.moved(|w| (0..20).for_each(|_| w.wheel(NOTCH, 2)));
        assert_near(up, 40.0 * NOTCH);
        let down = window.moved(|w| (0..10).for_each(|_| w.wheel(-NOTCH, 2)));
        assert_near(down, -20.0 * NOTCH);
    }
}

#[test]
fn the_small_steps_of_a_touchpad_are_all_kept() {
    for mut window in [room(), plain()] {
        // The first step leaves the end by more than what still counts as the end.
        let up = window.moved(|w| (0..200).for_each(|_| w.wheel(5.0, 1)));
        assert_near(up, 1000.0);
        let down = window.moved(|w| (0..150).for_each(|_| w.wheel(-3.0, 1)));
        assert_near(down, -450.0);
    }
}
