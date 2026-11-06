//! Headless gallery modes, used by `tools/ui-dump` and `tools/shot`: the page is laid out
//! and driven without a window, on iced's tiny-skia renderer (CPU, no GPU needed).
//!
//! `iced_test::Simulator` is not used: it hard-wires `clipboard::Null` and builds its UI
//! once. The modes keep their own `UserInterface`, widget cache and memory clipboard.

mod dump;
mod render;
mod script;

pub use dump::DEFAULT_MAX_LINES;

use std::path::Path;

use anyhow::anyhow;
use iced::advanced::clipboard::{Clipboard, Kind};
use iced::advanced::renderer::Headless;
use iced::time::Instant;
use iced::{Element, Event, Font, Pixels, Point, Size, Theme, mouse, window};
use iced_test::runtime::user_interface::{Cache, UserInterface};

use crate::registry::{PageMsg, PageView};

type Renderer = iced::Renderer;

/// Logical size of the headless window, the same default as the windowed gallery's.
fn viewport() -> Size {
    Size::new(800.0, 600.0)
}

#[cfg(test)]
pub(crate) use render::pixels;

/// Serialises the tests that set the process-wide active tokens, so they do not race.
#[cfg(test)]
pub(crate) static ACTIVE_TOKENS: std::sync::Mutex<()> = std::sync::Mutex::new(());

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

/// Writes a PNG of `page`, 800 px wide, drawn with the active tokens.
pub fn shot(page: &dyn PageView, path: &Path) -> anyhow::Result<()> {
    render::shot(page, path)
}

/// Clipboard kept in memory, so scripts can copy and paste without a display.
#[derive(Default)]
struct MemClipboard(Option<String>);

impl Clipboard for MemClipboard {
    fn read(&self, _kind: Kind) -> Option<String> {
        self.0.clone()
    }

    fn write(&mut self, _kind: Kind, contents: String) {
        self.0 = Some(contents);
    }
}

/// One headless renderer, the widget state kept between builds, and the input state.
struct Session {
    renderer: Renderer,
    cache: Cache,
    size: Size,
    cursor: mouse::Cursor,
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
            renderer,
            cache: Cache::default(),
            size,
            cursor: mouse::Cursor::Available(centre),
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
        let redraw = Event::Window(window::Event::RedrawRequested(Instant::now()));
        let mut messages = Vec::new();
        let _ = ui.update(
            std::slice::from_ref(&redraw),
            mouse::Cursor::Unavailable,
            &mut self.renderer,
            &mut self.clipboard,
            &mut messages,
        );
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
