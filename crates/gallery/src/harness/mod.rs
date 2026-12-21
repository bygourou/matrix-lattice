//! Headless gallery modes, used by `tools/ui-dump` and `tools/shot`: the page is laid out
//! and driven without a window, on iced's tiny-skia renderer (CPU, no GPU needed).
//!
//! `iced_test::Simulator` is not used: it hard-wires `clipboard::Null` and builds its UI
//! once. The modes keep their own `UserInterface`, widget cache and memory clipboard.

#[cfg(test)]
mod dump_tests;
mod render;
mod script;

use ui::drive::dump;
pub use ui::drive::dump::DEFAULT_MAX_LINES;

use std::path::Path;

use anyhow::anyhow;
use iced::advanced::clipboard::{Clipboard, Kind};
use iced::advanced::renderer::Headless;
use iced::time::Instant;
use iced::{Element, Event, Font, Pixels, Point, Size, Theme, keyboard, mouse, window};
use iced_test::runtime::user_interface::{Cache, UserInterface};

use crate::registry::{PageMsg, PageView};

type Renderer = iced::Renderer;

/// The window size `--size` asks for: dumps and shots then use exactly this size, as a real
/// window would, instead of 800 px wide and as tall as the content.
static WINDOW: std::sync::OnceLock<Size> = std::sync::OnceLock::new();

/// Sets the window size of the headless modes (`--size WxH`). Only the first call counts.
pub fn set_window(size: Size) {
    let _ = WINDOW.set(size);
}

/// The window size `--size` set, if any.
fn window() -> Option<Size> {
    WINDOW.get().copied()
}

/// Logical size of the headless window, the same default as the windowed gallery's.
pub(crate) fn viewport() -> Size {
    window().unwrap_or(Size::new(800.0, 600.0))
}

#[cfg(test)]
pub(crate) use render::pixels;

/// Loads the bundled fonts into the process-wide font system, so the headless renderer
/// finds Inter and Twemoji by family name (as the windowed app does through `font`).
fn load_bundled_fonts() -> anyhow::Result<()> {
    static LOADED: std::sync::Once = std::sync::Once::new();
    let mut system = iced::advanced::graphics::text::font_system()
        .write()
        .map_err(|_| anyhow!("font system lock poisoned"))?;
    LOADED.call_once(|| {
        for bytes in ui::theme::fonts::bundled() {
            system.load_font(bytes);
        }
    });
    Ok(())
}

/// Prints the widget tree of `page`, or the transcript of `script` run on it, with the default
/// cap of printed nodes. A script changes the page's state, hence the mutable page.
/// The binary calls [`transcript_capped`] (`--max-lines`); this form is for tests.
#[cfg(test)]
pub fn transcript(page: &mut dyn PageView, script: Option<&str>) -> anyhow::Result<String> {
    transcript_capped(page, script, dump::DEFAULT_MAX_LINES)
}

/// Like [`transcript`], printing at most `max_lines` nodes per tree (`0` prints them all).
pub fn transcript_capped(
    page: &mut dyn PageView,
    script: Option<&str>,
    max_lines: usize,
) -> anyhow::Result<String> {
    let mut session = Session::new(viewport())?;
    session.max_lines = max_lines;
    match script {
        None => Ok(session.dump(page.view())),
        Some(text) => script::run(&mut session, page, &script::parse(text)?),
    }
}

/// Like [`transcript`], in a window `size` big rather than the viewport.
#[cfg(test)]
pub fn transcript_in(page: &mut dyn PageView, size: Size) -> anyhow::Result<String> {
    let mut session = Session::new(size)?;
    session.max_lines = 0;
    Ok(session.dump(page.view()))
}

/// Writes a PNG of `page`, 800 px wide, drawn with the active tokens.
pub fn shot(page: &dyn PageView, path: &Path) -> anyhow::Result<()> {
    render::shot(page, path)
}

/// Writes a PNG of `page` after `script` has run on it, so the shot shows the state the script
/// leaves (a selection, a revealed spoiler). The script and the shot share one session, so the
/// widget state the script builds is the one drawn.
pub fn shot_scripted(page: &mut dyn PageView, script: &str, path: &Path) -> anyhow::Result<()> {
    let mut session = Session::new(viewport())?;
    script::run(&mut session, page, &script::parse(script)?)?;
    render::write_shot(&mut session, page, path)
}

/// The events of Ctrl+C (Cmd+C on macOS): the command modifier, then the C key.
pub(crate) fn copy_events() -> Vec<Event> {
    shortcut_events('c')
}

/// The events of the command shortcut `letter` (Cmd on macOS, Ctrl elsewhere): the modifier
/// goes down, the key is pressed, then the modifier is released, as a keyboard does.
pub(crate) fn shortcut_events(letter: char) -> Vec<Event> {
    let modifiers = keyboard::Modifiers::COMMAND;
    let key = keyboard::Key::Character(letter.to_string().into());
    vec![
        Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)),
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: keyboard::key::Physical::Unidentified(
                keyboard::key::NativeCode::Unidentified,
            ),
            location: keyboard::Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        }),
        Event::Keyboard(keyboard::Event::ModifiersChanged(
            keyboard::Modifiers::empty(),
        )),
    ]
}

/// Clipboards kept in memory, so scripts can copy and paste without a display. The standard
/// and the primary (selection) clipboards are kept apart, as on Linux.
#[derive(Default)]
struct MemClipboard {
    standard: Option<String>,
    primary: Option<String>,
}

impl Clipboard for MemClipboard {
    fn read(&self, kind: Kind) -> Option<String> {
        match kind {
            Kind::Standard => self.standard.clone(),
            Kind::Primary => self.primary.clone(),
        }
    }

    fn write(&mut self, kind: Kind, contents: String) {
        match kind {
            Kind::Standard => self.standard = Some(contents),
            Kind::Primary => self.primary = Some(contents),
        }
    }
}

/// Serialises the renders of the harness and every change of the process-wide render state: the
/// active tokens (`ui::theme::set_active`) and the streamer mode, which a page sets while its view
/// is built. Every [`Session`] holds it, and a test that sets the tokens holds it from the setting
/// to the render (see [`serial`]), so no render ever sees the tokens of another one.
static RENDERING: std::sync::Mutex<()> = std::sync::Mutex::new(());

thread_local! {
    /// How many [`Serial`] guards this thread holds: [`RENDERING`] is taken by the outermost one.
    static HELD: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Holds [`RENDERING`] for the life of the guard. Re-entrant on the same thread: a test holds it
/// while it renders, and the [`Session`] it renders with takes it again.
pub(crate) struct Serial {
    /// Only the outermost guard of the thread takes the lock.
    lock: Option<std::sync::MutexGuard<'static, ()>>,
}

/// Takes [`RENDERING`] (or, on this thread, counts one more holder); a poisoned lock is taken
/// anyway, since the lock only serialises.
pub(crate) fn serial() -> Serial {
    let outermost = HELD.with(|held| {
        let depth = held.get();
        held.set(depth + 1);
        depth == 0
    });
    let lock = outermost.then(|| {
        RENDERING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    });
    Serial { lock }
}

impl Drop for Serial {
    fn drop(&mut self) {
        HELD.with(|held| held.set(held.get() - 1));
        // A test that set other tokens gets the default back when it releases the lock, even when
        // it panicked, so one failure does not change the renders of the tests after it.
        if self.lock.is_some() && cfg!(test) {
            ui::theme::set_active(ui::theme::Tokens::default());
        }
    }
}

/// Holds the render lock for the life of a [`Session`]. Dropping it turns the streamer mode off,
/// so a page that turned it on does not leak it into the next render.
struct Rendering {
    _serial: Serial,
}

impl Drop for Rendering {
    fn drop(&mut self) {
        ui::widgets::avatar::set_streamer_mode(false);
    }
}

fn rendering() -> Rendering {
    Rendering { _serial: serial() }
}

/// One headless renderer, the widget state kept between builds, and the input state.
struct Session {
    /// Held for the whole render: see [`RENDERING`].
    _rendering: Rendering,
    renderer: Renderer,
    cache: Cache,
    size: Size,
    cursor: mouse::Cursor,
    /// Whether a script moved the pointer: the shot then draws the hover states under it.
    moved: bool,
    clipboard: MemClipboard,
    /// Nodes printed per tree before the `… N more` line; `0` prints all.
    max_lines: usize,
}

impl Session {
    fn new(size: Size) -> anyhow::Result<Self> {
        load_bundled_fonts()?;
        let renderer = iced::futures::executor::block_on(Renderer::new(
            Font::DEFAULT,
            Pixels(16.0),
            Some("tiny-skia"),
        ))
        .ok_or_else(|| anyhow!("no tiny-skia renderer available"))?;
        let centre = Point::new(size.width / 2.0, size.height / 2.0);
        Ok(Self {
            _rendering: rendering(),
            renderer,
            cache: Cache::default(),
            size,
            cursor: mouse::Cursor::Available(centre),
            moved: false,
            clipboard: MemClipboard::default(),
            max_lines: dump::DEFAULT_MAX_LINES,
        })
    }

    /// Builds the UI from `view`, reusing the widget state of the previous build. Focus,
    /// text cursor and scroll offset survive from one step to the next, as in the app.
    fn build<'a>(
        &mut self,
        view: Element<'a, PageMsg>,
    ) -> UserInterface<'a, PageMsg, Theme, Renderer> {
        UserInterface::build(
            view,
            self.size,
            std::mem::take(&mut self.cache),
            &mut self.renderer,
        )
    }

    /// Keeps the widget state of `ui` for the next build.
    fn keep(&mut self, ui: UserInterface<'_, PageMsg, Theme, Renderer>) {
        self.cache = ui.into_cache();
    }

    /// The widget tree of `view`, as text.
    fn dump(&mut self, view: Element<'_, PageMsg>) -> String {
        let mut ui = self.build(view);
        let text = dump::text(&dump::collect(&mut ui, &self.renderer), self.max_lines);
        self.keep(ui);
        text
    }

    /// Sends one redraw event to `ui`, as the windowed app does before it draws. Widgets take
    /// their status (enabled, hovered, focused) from that event: until it is processed they
    /// draw in the `Disabled` style, so a shot must not be drawn without it.
    fn settle(&mut self, ui: &mut UserInterface<'_, PageMsg, Theme, Renderer>) {
        // A first frame starts the animations (appear, hover fades), a second one a second later
        // ends them, so a shot shows the settled state, as a user sees it.
        let start = Instant::now();
        let mut messages = Vec::new();
        let cursor = self.draw_cursor();
        for now in [start, start + std::time::Duration::from_secs(1)] {
            let redraw = Event::Window(window::Event::RedrawRequested(now));
            let _ = ui.update(
                std::slice::from_ref(&redraw),
                cursor,
                &mut self.renderer,
                &mut self.clipboard,
                &mut messages,
            );
        }
    }

    /// The cursor a shot is drawn with: where a script left the pointer, else none, so an
    /// unscripted shot shows no hover state.
    fn draw_cursor(&self) -> mouse::Cursor {
        if self.moved {
            self.cursor
        } else {
            mouse::Cursor::Unavailable
        }
    }

    /// Moves the cursor to where a pointer move puts it, so the next event sees it there.
    fn follow(&mut self, event: &Event) {
        if let Event::Mouse(mouse::Event::CursorMoved { position }) = event {
            self.cursor = mouse::Cursor::Available(*position);
            self.moved = true;
        }
    }

    /// Delivers `events` to the UI built from the page's current view, and returns the
    /// messages they produced.
    fn dispatch(&mut self, page: &dyn PageView, events: &[Event]) -> Vec<PageMsg> {
        let mut ui = self.build(page.view());
        let mut messages = Vec::new();
        let _ = ui.update(
            events,
            self.cursor,
            &mut self.renderer,
            &mut self.clipboard,
            &mut messages,
        );
        self.keep(ui);
        messages
    }
}

/// Test helper: delivers `events` one at a time to `page`, the cursor following the pointer, and
/// returns the lines the page logged and the standard clipboard afterwards.
#[cfg(test)]
pub(crate) fn drive(
    page: &mut dyn PageView,
    events: &[Event],
) -> anyhow::Result<(Vec<String>, Option<String>)> {
    let (logged, session) = run_events(page, events)?;
    Ok((logged, session.clipboard.standard))
}

/// Test helper: like [`drive`], returns the primary (selection) clipboard afterwards.
#[cfg(test)]
pub(crate) fn drive_primary(
    page: &mut dyn PageView,
    events: &[Event],
) -> anyhow::Result<Option<String>> {
    let (_, session) = run_events(page, events)?;
    Ok(session.clipboard.primary)
}

/// Delivers `events` one at a time, in one session, and returns the logged lines and the session.
#[cfg(test)]
fn run_events(page: &mut dyn PageView, events: &[Event]) -> anyhow::Result<(Vec<String>, Session)> {
    let mut session = Session::new(viewport())?;
    let mut logged = Vec::new();
    for event in events {
        session.follow(event);
        for message in session.dispatch(page, std::slice::from_ref(event)) {
            page.update(&message);
            logged.extend(page.take_log());
        }
    }
    Ok((logged, session))
}

/// A test session over the gallery harness: keeps the widget state between builds, so a test
/// can check what survives an overlay's opening and closing, and deliver events to the page.
#[cfg(test)]
pub(crate) struct TestSession(Session);

#[cfg(test)]
impl TestSession {
    pub(crate) fn new(size: Size) -> anyhow::Result<Self> {
        Ok(Self(Session::new(size)?))
    }

    /// The laid-out widget tree of `page`, reusing the session's widget state.
    pub(crate) fn nodes(&mut self, page: &mut dyn PageView) -> Vec<dump::Node> {
        let mut ui = self.0.build(page.view());
        let nodes = dump::collect(&mut ui, &self.0.renderer);
        self.0.keep(ui);
        nodes
    }

    /// Delivers one event to `page`'s view, reusing the session's state.
    pub(crate) fn dispatch(&mut self, page: &dyn PageView, event: Event) -> Vec<PageMsg> {
        self.0.follow(&event);
        self.0.dispatch(page, std::slice::from_ref(&event))
    }
}

#[cfg(test)]
pub(crate) mod fake {
    //! A page that exists only in the tests: a button `Save` (sends `Saved`), a text
    //! `Hello`, then `rows` texts `Row <index>`.

    use iced::Element;
    use iced::widget::{button, column, text};

    use crate::registry::{PageMsg, PageView};

    pub struct Fake {
        pub rows: usize,
    }

    /// The messages of the fake page.
    #[derive(Debug, Clone)]
    pub enum FakeMsg {
        Saved,
    }

    impl PageView for Fake {
        fn view(&self) -> Element<'_, PageMsg> {
            let mut items: Vec<Element<'_, PageMsg>> = vec![
                button(text("Save"))
                    .on_press(PageMsg::new(FakeMsg::Saved))
                    .into(),
                text("Hello").into(),
            ];
            items.extend((0..self.rows).map(|row| text(format!("Row {row}")).into()));
            column(items).into()
        }
    }
}
