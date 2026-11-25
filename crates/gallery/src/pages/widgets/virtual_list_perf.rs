//! Frame timings of the virtualised list (W5.4c), interim until the criterion bench of
//! w5-3. A frame is what the app does per redraw, on the headless tiny-skia renderer at
//! 800 x 600: build the view, lay it out, deliver the redraw (the sensors measure the rows),
//! draw, and read the pixels back. The phases are timed apart, so the table shows where the
//! time goes. Scrolls between frames are not timed (they are the input, not the frame).
//!
//! Ignored tests, release only (debug numbers are meaningless):
//! `tools/cargo test --release -p gallery virtual_list_perf -- --ignored --nocapture`

use std::sync::Once;
use std::time::Instant as WallClock;

use anyhow::anyhow;
use iced::advanced::clipboard::Null;
use iced::advanced::graphics::text::font_system;
use iced::advanced::renderer::{self, Headless};
use iced::mouse::{self, ScrollDelta};
use iced::time::Instant;
use iced::widget::scrollable::Viewport;
use iced::widget::{column, text};
use iced::{Color, Element, Event, Font, Pixels, Point, Size, Theme, window};
use iced_test::runtime::user_interface::{Cache, UserInterface};
use ui::theme::{active, active_iced_theme, fonts};
use ui::widgets::virtual_list::{self, Message, State};

use crate::fixtures::widgets::virtual_list::{Row, rows};
use crate::registry::PageMsg;

type Renderer = iced::Renderer;

/// Window of the timings, the headless gallery's default size.
const WIDTH: u32 = 800;
const HEIGHT: u32 = 600;
/// Frames measured per scroll sweep, spread from the top to the end of the list.
const POSITIONS: usize = 500;
/// Frames measured for the timeline at the bottom.
const TIMELINE_FRAMES: usize = 300;
/// Frames run before measuring, so the sensors have measured the rows on screen.
const WARM_FRAMES: usize = 20;
/// A wheel distance longer than any list: it scrolls to an end.
const FAR: f32 = 1.0e9;

/// Loads the bundled fonts into the process-wide font system (as the harness does), so the
/// text is shaped with the same fonts as in the app.
fn load_fonts() -> anyhow::Result<()> {
    static LOADED: Once = Once::new();
    let mut system = font_system()
        .write()
        .map_err(|_| anyhow!("font system lock poisoned"))?;
    LOADED.call_once(|| {
        for bytes in fonts::bundled() {
            system.load_font(bytes);
        }
    });
    Ok(())
}

/// Time spent in each phase of one frame, in milliseconds.
#[derive(Debug, Default, Clone, Copy)]
struct Phases {
    /// Building the list's element (the rows of the visible range).
    view: f64,
    /// Laying the element out (`UserInterface::build`).
    layout: f64,
    /// Delivering the redraw event: the sensors report the rows they show.
    redraw: f64,
    /// Recording the primitives (`UserInterface::draw`).
    draw: f64,
    /// Rasterising and reading the pixels back (`Renderer::screenshot`).
    raster: f64,
}

impl Phases {
    fn total(&self) -> f64 {
        self.view + self.layout + self.redraw + self.draw + self.raster
    }
}

/// The headless renderer and the widget state kept between frames, as the app keeps them.
struct Harness {
    renderer: Renderer,
    cache: Cache,
    theme: Theme,
    canvas: Color,
    /// Last viewport the list reported, if any.
    viewport: Option<Viewport>,
}

impl Harness {
    fn new() -> anyhow::Result<Self> {
        load_fonts()?;
        let renderer = iced::futures::executor::block_on(Renderer::new(
            Font::DEFAULT,
            Pixels(16.0),
            Some("tiny-skia"),
        ))
        .ok_or_else(|| anyhow!("no tiny-skia renderer available"))?;
        Ok(Self {
            renderer,
            cache: Cache::default(),
            theme: active_iced_theme(),
            canvas: active().colors.bg_canvas_default,
            viewport: None,
        })
    }

    /// The offset of the list, from its last viewport report (0 before the first one).
    fn offset(&self) -> f32 {
        self.viewport
            .map_or(0.0, |viewport| viewport.absolute_offset().y)
    }

    /// Wheels the list by `dy` pixels (positive is down), as the user would, and applies the
    /// report it makes to `state`. A scroll the list does not move for produces no report.
    fn scroll(&mut self, state: &mut State<Row>, dy: f32) -> anyhow::Result<()> {
        let wheel = Event::Mouse(mouse::Event::WheelScrolled {
            delta: ScrollDelta::Pixels { x: 0.0, y: -dy },
        });
        let cursor = mouse::Cursor::Available(Point::new(WIDTH as f32 / 2.0, HEIGHT as f32 / 2.0));
        let mut ui = UserInterface::build(
            virtual_list::virtual_list(state, row_view, PageMsg::new),
            size(),
            std::mem::take(&mut self.cache),
            &mut self.renderer,
        );
        let mut messages = Vec::new();
        let _ = ui.update(
            std::slice::from_ref(&wheel),
            cursor,
            &mut self.renderer,
            &mut Null,
            &mut messages,
        );
        self.cache = ui.into_cache();
        self.apply(state, &messages);
        Ok(())
    }

    /// One frame of the list, timed phase by phase. Returns the phases and the messages the
    /// frame produced, for [`Harness::apply`].
    fn frame(&mut self, state: &State<Row>) -> (Phases, Vec<PageMsg>) {
        let mut phases = Phases::default();
        let start = WallClock::now();
        let element = virtual_list::virtual_list(state, row_view, PageMsg::new);
        let built = WallClock::now();
        phases.view = millis(start, built);

        let mut ui = UserInterface::build(
            element,
            size(),
            std::mem::take(&mut self.cache),
            &mut self.renderer,
        );
        let laid_out = WallClock::now();
        phases.layout = millis(built, laid_out);

        let redraw = Event::Window(window::Event::RedrawRequested(Instant::now()));
        let mut messages = Vec::new();
        let _ = ui.update(
            std::slice::from_ref(&redraw),
            mouse::Cursor::Unavailable,
            &mut self.renderer,
            &mut Null,
            &mut messages,
        );
        let redrawn = WallClock::now();
        phases.redraw = millis(laid_out, redrawn);

        let style = renderer::Style {
            text_color: self.theme.palette().text,
        };
        ui.draw(
            &mut self.renderer,
            &self.theme,
            &style,
            mouse::Cursor::Unavailable,
        );
        let drawn = WallClock::now();
        phases.draw = millis(redrawn, drawn);

        let pixels = self
            .renderer
            .screenshot(Size::new(WIDTH, HEIGHT), 1.0, self.canvas);
        std::hint::black_box(&pixels);
        phases.raster = millis(drawn, WallClock::now());

        self.cache = ui.into_cache();
        (phases, messages)
    }

    /// Applies the list's messages to `state`. Its follow-up tasks are dropped: there is no
    /// runtime, and the frame cost does not depend on them.
    fn apply(&mut self, state: &mut State<Row>, messages: &[PageMsg]) {
        for message in messages {
            if let Some(list) = message.downcast::<Message>() {
                if let Message::Scrolled(viewport) = list {
                    self.viewport = Some(*viewport);
                }
                let _task = state.update(list.clone());
            }
        }
    }

    /// Frames of the plain list at `POSITIONS` offsets, from the top to the end, each one
    /// after a wheel scroll to its offset (untimed).
    fn plain_sweep(&mut self, state: &mut State<Row>) -> anyhow::Result<Vec<Phases>> {
        self.scroll(state, -FAR)?;
        self.scroll(state, FAR)?;
        let max = self
            .viewport
            .map(|viewport| viewport.content_bounds().height - viewport.bounds().height)
            .ok_or_else(|| anyhow!("the list reported no viewport"))?;
        self.scroll(state, -FAR)?;

        let mut phases = Vec::with_capacity(POSITIONS);
        for step in 1..=POSITIONS {
            let target = max * step as f32 / POSITIONS as f32;
            self.scroll(state, target - self.offset())?;
            let (frame, messages) = self.frame(state);
            self.apply(state, &messages);
            phases.push(frame);
        }
        Ok(phases)
    }

    /// Frames of the timeline at its bottom. Each one is preceded by a wheel scroll to the
    /// end (untimed), which the app gets from its snap-to-end task.
    fn timeline_frames(
        &mut self,
        state: &mut State<Row>,
        count: usize,
    ) -> anyhow::Result<Vec<Phases>> {
        let mut phases = Vec::with_capacity(count);
        for _ in 0..count {
            self.scroll(state, FAR)?;
            let (frame, messages) = self.frame(state);
            self.apply(state, &messages);
            phases.push(frame);
        }
        Ok(phases)
    }
}

fn size() -> Size {
    Size::new(WIDTH as f32, HEIGHT as f32)
}

/// One row: title and body.
fn row_view(row: &Row) -> Element<'_, PageMsg> {
    column![text(row.title.as_str()), text(row.body.as_str())].into()
}

fn millis(from: WallClock, to: WallClock) -> f64 {
    to.duration_since(from).as_secs_f64() * 1e3
}

/// Prints the table line of a scenario: mean, p95 and max of the frame totals, then the
/// phases (mean and max) so the slow one is visible.
fn report(name: &str, frames: &[Phases]) {
    let line = |label: &str, mut samples: Vec<f64>| {
        samples.sort_by(f64::total_cmp);
        let n = samples.len();
        let mean = samples.iter().sum::<f64>() / n as f64;
        let p95 = samples[((n as f64 * 0.95).ceil() as usize).clamp(1, n) - 1];
        let max = samples[n - 1];
        println!("{label:<28} n={n:<4} mean {mean:>9.3} ms  p95 {p95:>9.3} ms  max {max:>9.3} ms");
    };
    let column = |pick: fn(&Phases) -> f64| frames.iter().map(pick).collect::<Vec<f64>>();
    line(name, frames.iter().map(Phases::total).collect());
    line("  view", column(|p| p.view));
    line("  layout", column(|p| p.layout));
    line("  redraw (sensors)", column(|p| p.redraw));
    line("  draw", column(|p| p.draw));
    line("  raster + readback", column(|p| p.raster));
}

#[test]
#[ignore = "timing: run in release with --ignored --nocapture"]
fn plain_scroll_frames() -> anyhow::Result<()> {
    let _serial = crate::harness::serial();
    let mut harness = Harness::new()?;
    let mut state = State::new(rows("long"));
    // Warm-up sweep: every row on the way is measured, as after a first scroll.
    harness.plain_sweep(&mut state)?;
    let frames = harness.plain_sweep(&mut state)?;
    report("plain_scroll_frames", &frames);
    Ok(())
}

#[test]
#[ignore = "timing: run in release with --ignored --nocapture"]
fn timeline_bottom_frame() -> anyhow::Result<()> {
    let _serial = crate::harness::serial();
    let mut harness = Harness::new()?;
    let mut state = State::timeline(rows("timeline_long"));
    harness.timeline_frames(&mut state, WARM_FRAMES)?;
    let frames = harness.timeline_frames(&mut state, TIMELINE_FRAMES)?;
    report("timeline_bottom_frame", &frames);
    Ok(())
}
