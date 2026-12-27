//! A headless runtime for an iced program, for the drive harness.
//!
//! It follows `iced_test::Emulator` (tasks and subscriptions run for real, no window) and adds
//! what a driver needs and the stock one keeps private: raw event injection (keys with
//! modifiers, wheel, resize), access to the laid-out UI with its widget state (focus, scroll
//! offsets), a working clipboard, and an exit flag.

use iced::advanced::renderer::Headless as _;
use iced_test::core::{self, Element, Size, clipboard, mouse, renderer, widget, window};
use iced_test::futures::futures::StreamExt as _;
use iced_test::futures::futures::channel::mpsc;
use iced_test::futures::futures::stream;
use iced_test::futures::futures::task::{Context, Poll, noop_waker_ref};
use iced_test::futures::{Executor as _, Runtime, subscription};
use iced_test::program::Program;
use iced_test::runtime::{self, Task, UserInterface, task, user_interface};

/// What the emulator asks its owner to perform: see [`Emulator::perform`].
pub type Event<P> = runtime::Action<<P as Program>::Message>;

/// The most frames [`Emulator::frames`] runs in a row.
const MAX_FRAMES: usize = 16;

/// A headless runtime of the program `P`.
pub struct Emulator<P: Program> {
    state: P::State,
    runtime: Runtime<P::Executor, mpsc::Sender<Event<P>>, Event<P>>,
    renderer: P::Renderer,
    size: Size,
    window: window::Id,
    cursor: mouse::Cursor,
    clipboard: Clip,
    cache: user_interface::Cache,
    exited: bool,
}

/// Why the emulator could not start.
#[derive(Debug, thiserror::Error)]
pub enum StartError {
    /// The executor of the program could not be created.
    #[error("cannot create the executor: {0}")]
    Executor(String),
    /// No headless renderer is available.
    #[error("cannot create the renderer: {0}")]
    Renderer(String),
}

impl<P: Program + 'static> Emulator<P> {
    /// Boots `program` at `size` (logical pixels). Events arrive on `sender`'s receiver; each
    /// goes to [`Self::perform`]. Must not be called from inside a running async task: the
    /// renderer is created with a blocking call.
    pub fn new(
        sender: mpsc::Sender<Event<P>>,
        program: &P,
        size: Size,
    ) -> Result<Self, StartError> {
        let settings = program.settings();
        let executor = P::Executor::new().map_err(|err| StartError::Executor(err.to_string()))?;
        let renderer = executor
            .block_on(P::Renderer::new(
                settings.default_font,
                settings.default_text_size,
                None,
            ))
            .ok_or_else(|| StartError::Renderer("no backend".to_owned()))?;
        let runtime = Runtime::new(executor, sender);
        let (state, task) = runtime.enter(|| program.boot());
        let mut emulator = Self {
            state,
            runtime,
            renderer,
            size,
            window: window::Id::unique(),
            cursor: mouse::Cursor::Unavailable,
            clipboard: Clip::default(),
            cache: user_interface::Cache::default(),
            exited: false,
        };
        emulator.resubscribe(program);
        emulator.run_task(program, task);
        Ok(emulator)
    }

    /// Whether the program asked to exit.
    pub fn exited(&self) -> bool {
        self.exited
    }

    /// The window size, in logical pixels.
    pub fn size(&self) -> Size {
        self.size
    }

    /// The text the program last wrote to the clipboard, or the one set by [`Self::set_clipboard`].
    pub fn clipboard(&self) -> Option<&str> {
        self.clipboard.0.as_deref()
    }

    /// Replaces the clipboard content.
    pub fn set_clipboard(&mut self, text: String) {
        self.clipboard.0 = Some(text);
    }

    /// Resizes the window and tells the program.
    pub fn resize(&mut self, program: &P, size: Size) {
        self.size = size;
        self.dispatch(
            program,
            &[core::Event::Window(window::Event::Resized(size))],
        );
    }

    /// Runs `task` and feeds its output back through the event channel. The widget operations it
    /// has at once (a scroll, a focus) are done before the next frame, as in a window: else a list
    /// would draw, and report, the offset of before its scroll.
    fn run_task(&mut self, program: &P, task: Task<P::Message>) {
        let Some(stream) = task::into_stream(task) else {
            return;
        };
        let mut stream = stream.fuse();
        let mut context = Context::from_waker(noop_waker_ref());
        let mut operations = Vec::new();
        let mut others = Vec::new();
        loop {
            match self.runtime.enter(|| stream.poll_next_unpin(&mut context)) {
                Poll::Ready(Some(runtime::Action::Widget(operation))) => operations.push(operation),
                Poll::Ready(Some(action)) => others.push(action),
                Poll::Ready(None) | Poll::Pending => break,
            }
        }
        // What is left goes on in the background, after what is there already.
        self.runtime.run(stream::iter(others).chain(stream).boxed());
        for operation in operations {
            self.operate(program, operation);
        }
    }

    fn resubscribe(&mut self, program: &P) {
        let subscription = self.runtime.enter(|| {
            program
                .subscription(&self.state)
                .map(runtime::Action::Output)
        });
        self.runtime.track(subscription::into_recipes(subscription));
    }

    /// Sends one message to the program.
    pub fn update(&mut self, program: &P, message: P::Message) {
        let task = self
            .runtime
            .enter(|| program.update(&mut self.state, message));
        self.resubscribe(program);
        self.run_task(program, task);
    }

    /// Performs an event of the runtime.
    pub fn perform(&mut self, program: &P, event: Event<P>) {
        match event {
            runtime::Action::Output(message) => self.update(program, message),
            runtime::Action::Widget(operation) => self.operate(program, operation),
            runtime::Action::Clipboard(action) => match action {
                runtime::clipboard::Action::Read { channel, .. } => {
                    let _ = channel.send(self.clipboard.0.clone());
                }
                runtime::clipboard::Action::Write { contents, .. } => {
                    self.clipboard.0 = Some(contents)
                }
            },
            runtime::Action::Window(action) => self.window_action(action),
            runtime::Action::Exit => self.exited = true,
            // Fonts are loaded globally by the owner; system, image and reload do nothing here.
            _ => {}
        }
    }

    fn operate(&mut self, program: &P, operation: Box<dyn widget::Operation>) {
        let cache = std::mem::take(&mut self.cache);
        let mut ui = UserInterface::build(
            program.view(&self.state, self.window),
            self.size,
            cache,
            &mut self.renderer,
        );
        let mut next = Some(operation);
        while let Some(mut current) = next.take() {
            ui.operate(&self.renderer, &mut current);
            if let widget::operation::Outcome::Chain(more) = current.finish() {
                next = Some(more);
            }
        }
        self.cache = ui.into_cache();
    }

    fn window_action(&mut self, action: runtime::window::Action) {
        use runtime::window::Action;
        match action {
            Action::Open(id, _settings, sender) => {
                self.window = id;
                let _ = sender.send(id);
            }
            Action::GetOldest(sender) | Action::GetLatest(sender) => {
                let _ = sender.send(Some(self.window));
            }
            Action::GetSize(_, sender) => {
                let _ = sender.send(self.size);
            }
            Action::GetMaximized(_, sender) => {
                let _ = sender.send(false);
            }
            Action::GetMinimized(_, sender) => {
                let _ = sender.send(None);
            }
            Action::GetPosition(_, sender) => {
                let _ = sender.send(Some(core::Point::ORIGIN));
            }
            Action::GetScaleFactor(_, sender) => {
                let _ = sender.send(1.0);
            }
            Action::GetMode(_, sender) => {
                let _ = sender.send(window::Mode::Windowed);
            }
            _ => {}
        }
    }

    /// Delivers raw events to the UI, then the messages they produce to the program.
    pub fn dispatch(&mut self, program: &P, events: &[core::Event]) {
        for event in events {
            if let core::Event::Mouse(mouse::Event::CursorMoved { position }) = event {
                self.cursor = mouse::Cursor::Available(*position);
            }
        }
        let cache = std::mem::take(&mut self.cache);
        let mut ui = UserInterface::build(
            program.view(&self.state, self.window),
            self.size,
            cache,
            &mut self.renderer,
        );
        let mut messages = Vec::new();
        let (_, statuses) = ui.update(
            events,
            self.cursor,
            &mut self.renderer,
            &mut self.clipboard,
            &mut messages,
        );
        self.cache = ui.into_cache();
        // The subscriptions of the program (a window's `listen_with`: file drops, shortcuts) see the
        // events as a window delivers them, with the status the widgets gave each one.
        for (event, status) in events.iter().zip(statuses) {
            self.runtime.broadcast(subscription::Event::Interaction {
                window: self.window,
                event: event.clone(),
                status,
            });
        }
        let task = self.runtime.enter(|| {
            Task::batch(
                messages
                    .into_iter()
                    .map(|message| program.update(&mut self.state, message)),
            )
        });
        self.resubscribe(program);
        self.run_task(program, task);
    }

    /// Gives the UI frames (redraw requests) until no frame produces a message, at most
    /// [`MAX_FRAMES`]. A window redraws after every state change; here nothing does, so widgets
    /// that report from a redraw (the timeline's row sensors, which measure the rows and keep
    /// the list at the bottom) would only get one frame per inspection and fall behind the
    /// state. Returns whether any frame produced a message.
    pub fn frames(&mut self, program: &P) -> bool {
        let mut any = false;
        for _ in 0..MAX_FRAMES {
            let cache = std::mem::take(&mut self.cache);
            let mut ui = UserInterface::build(
                program.view(&self.state, self.window),
                self.size,
                cache,
                &mut self.renderer,
            );
            let mut messages = Vec::new();
            let _ = ui.update(
                &[core::Event::Window(window::Event::RedrawRequested(
                    core::time::Instant::now(),
                ))],
                self.cursor,
                &mut self.renderer,
                &mut self.clipboard,
                &mut messages,
            );
            self.cache = ui.into_cache();
            if messages.is_empty() {
                break;
            }
            any = true;
            let task = self.runtime.enter(|| {
                Task::batch(
                    messages
                        .into_iter()
                        .map(|message| program.update(&mut self.state, message)),
                )
            });
            self.resubscribe(program);
            self.run_task(program, task);
        }
        any
    }

    /// Lays the view out with the widget state of the live UI and calls `f` on it, with the
    /// renderer. Like a window, it first gives the UI a frame (a redraw request): widgets that
    /// lay out their content while drawing (the timelines) have it then. The UI is not drawn.
    pub fn inspect<R>(
        &mut self,
        program: &P,
        f: impl FnOnce(&mut UserInterface<'_, P::Message, P::Theme, P::Renderer>, &P::Renderer) -> R,
    ) -> R {
        self.frames(program);
        let cache = std::mem::take(&mut self.cache);
        let mut ui = UserInterface::build(
            program.view(&self.state, self.window),
            self.size,
            cache,
            &mut self.renderer,
        );
        let _ = ui.update(
            &[core::Event::Window(window::Event::RedrawRequested(
                core::time::Instant::now(),
            ))],
            self.cursor,
            &mut self.renderer,
            &mut self.clipboard,
            &mut Vec::new(),
        );
        let out = f(&mut ui, &self.renderer);
        self.cache = ui.into_cache();
        out
    }

    /// The current view, borrowed from the state.
    pub fn view(&self, program: &P) -> Element<'_, P::Message, P::Theme, P::Renderer> {
        program.view(&self.state, self.window)
    }

    /// Draws the window and returns the pixels (RGBA8, `size` logical pixels at scale 1).
    pub fn screenshot(&mut self, program: &P) -> (Size<u32>, Vec<u8>) {
        let theme = program
            .theme(&self.state, self.window)
            .unwrap_or_else(|| <P::Theme as core::theme::Base>::default(core::theme::Mode::Light));
        let style = program.style(&self.state, &theme);
        let cache = std::mem::take(&mut self.cache);
        let mut ui = UserInterface::build(
            program.view(&self.state, self.window),
            self.size,
            cache,
            &mut self.renderer,
        );
        let _ = ui.update(
            &[core::Event::Window(window::Event::RedrawRequested(
                core::time::Instant::now(),
            ))],
            self.cursor,
            &mut self.renderer,
            &mut self.clipboard,
            &mut Vec::new(),
        );
        ui.draw(
            &mut self.renderer,
            &theme,
            &renderer::Style {
                text_color: style.text_color,
            },
            self.cursor,
        );
        self.cache = ui.into_cache();
        let physical = Size::new(
            self.size.width.round() as u32,
            self.size.height.round() as u32,
        );
        let rgba = self
            .renderer
            .screenshot(physical, 1.0, style.background_color);
        (physical, rgba)
    }
}

/// The clipboard of the emulated window: text only.
#[derive(Default)]
struct Clip(Option<String>);

impl clipboard::Clipboard for Clip {
    fn read(&self, _kind: clipboard::Kind) -> Option<String> {
        self.0.clone()
    }

    fn write(&mut self, _kind: clipboard::Kind, contents: String) {
        self.0 = Some(contents);
    }
}
