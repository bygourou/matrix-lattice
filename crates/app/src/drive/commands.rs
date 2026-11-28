//! The commands of the drive socket and their short text replies.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::PoisonError;
use std::time::{Duration, Instant};

use iced::{Point, Rectangle, Size, Theme, Vector};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::UnixStream;
use ui::drive::dump::{self, Kind, Node};
use ui::drive::emulator::{Emulator, Event};
use ui::drive::iced_test::core::keyboard::key::{Named, NativeCode, Physical};
use ui::drive::iced_test::core::keyboard::{self, Modifiers};
use ui::drive::iced_test::core::{self, SmolStr, mouse};
use ui::drive::iced_test::futures::futures::StreamExt as _;
use ui::drive::iced_test::futures::futures::channel::mpsc;
use ui::drive::iced_test::program::Program;
use ui::drive::iced_test::simulator;
use ui::widgets::toast::ACCESSIBLE_PREFIX;

use super::host::Fakes;

/// A reply is at most this many lines.
const MAX_LINES: usize = 20;
/// The most rounds of "handle ready events, redraw" before a command goes on.
const CATCH_UP_ROUNDS: usize = 16;

/// The UI is settled after this long without an event.
const IDLE: Duration = Duration::from_millis(150);
/// A command never waits longer than this for the UI to settle.
const SETTLE_CAP: Duration = Duration::from_secs(3);
/// A hover sends frames this far apart, `HOVER_FRAMES` times: iced shows a tooltip after half a
/// second of rest, so the frames last longer than that.
const HOVER_FRAME: Duration = Duration::from_millis(100);
const HOVER_FRAMES: usize = 8;
/// A drag moves the pointer in this many steps.
const DRAG_STEPS: u8 = 5;

/// A widget that is on screen: its kind, label and the part of its bounds that is visible.
struct Seen {
    kind: Kind,
    label: Option<String>,
    rect: Rectangle,
    focused: bool,
    offset_y: Option<f32>,
}

impl Seen {
    fn is_text(&self) -> bool {
        matches!(self.kind, Kind::Text | Kind::Label | Kind::TextInput)
            && self.toast().is_none()
            && self.label.as_ref().is_some_and(|label| !label.is_empty())
    }

    /// The text of a toast card, from its accessible name ([`ACCESSIBLE_PREFIX`]).
    fn toast(&self) -> Option<&str> {
        if self.kind != Kind::Label {
            return None;
        }
        self.label.as_deref()?.strip_prefix(ACCESSIBLE_PREFIX)
    }

    fn text(&self) -> &str {
        self.label.as_deref().unwrap_or_default()
    }

    fn at(&self) -> String {
        let r = self.rect;
        format!(
            "@{},{} {}x{}",
            r.x.round(),
            r.y.round(),
            r.width.round(),
            r.height.round()
        )
    }
}

/// The widgets of `nodes` that are on screen, clipped by the window and by the scrollables
/// around them.
fn visible(nodes: &[Node], size: Size) -> Vec<Seen> {
    let window = Rectangle::new(Point::ORIGIN, size);
    // The scrollables around the current node: depth, clip on screen, and the content shift.
    // iced reports the widgets of a scrollable's content where they are laid out, before the
    // scroll offset: on screen they are `translation` higher.
    let mut clips: Vec<(usize, Rectangle, Vector)> = Vec::new();
    let mut out = Vec::new();
    for node in nodes {
        while clips.last().is_some_and(|(depth, ..)| *depth >= node.depth) {
            clips.pop();
        }
        let shift = clips
            .iter()
            .fold(Vector::new(0.0, 0.0), |sum, (.., by)| sum + *by);
        let mut rect = Some(window);
        for (_, clip, _) in &clips {
            rect = rect.and_then(|r| r.intersection(clip));
        }
        let bounds = Rectangle {
            x: node.bounds.x - shift.x,
            y: node.bounds.y - shift.y,
            ..node.bounds
        };
        let own = rect.and_then(|r| r.intersection(&bounds));
        if node.kind == Kind::Scrollable {
            clips.push((node.depth, bounds, node.offset.unwrap_or_default()));
        }
        if let Some(rect) = own.filter(|r| r.width > 0.0 && r.height > 0.0) {
            out.push(Seen {
                kind: node.kind,
                label: node.label.clone(),
                rect,
                focused: node.focused,
                offset_y: node.offset.map(|offset| offset.y),
            });
        }
    }
    out
}

/// The headless app, its event stream, and what the commands need.
pub struct Driver<P: Program> {
    emu: Emulator<P>,
    program: P,
    pub events: mpsc::Receiver<Event<P>>,
    fakes: Fakes,
    shots: PathBuf,
    shot_count: usize,
    notified: usize,
    /// The toasts of the last reply: a reply names only the ones that are new.
    toasts_shown: Vec<String>,
    quit: bool,
}

impl<P> Driver<P>
where
    P: Program<Theme = Theme> + 'static,
{
    pub fn new(
        emu: Emulator<P>,
        program: P,
        events: mpsc::Receiver<Event<P>>,
        fakes: Fakes,
        shots: PathBuf,
    ) -> Self {
        Self {
            emu,
            program,
            events,
            fakes,
            shot_count: last_shot_number(&shots),
            shots,
            notified: 0,
            toasts_shown: Vec::new(),
            quit: false,
        }
    }

    pub fn perform(&mut self, event: Event<P>) {
        self.emu.perform(&self.program, event);
    }

    /// Handles the events that are ready and redraws, until the UI has caught up with the state
    /// (a frame can ask for a scroll, which comes back as an event, and so on).
    pub fn frames(&mut self) {
        for _ in 0..CATCH_UP_ROUNDS {
            let mut busy = false;
            while let Ok(event) = self.events.try_recv() {
                self.emu.perform(&self.program, event);
                busy = true;
            }
            busy |= self.emu.frames(&self.program);
            if !busy {
                return;
            }
        }
    }

    pub fn exited(&self) -> bool {
        self.quit || self.emu.exited()
    }

    /// Reads one command line, runs it, writes the reply. `true` when the app must quit.
    pub async fn serve_connection(&mut self, stream: UnixStream) -> bool {
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        let read = tokio::time::timeout(Duration::from_secs(5), reader.read_line(&mut line)).await;
        if !matches!(read, Ok(Ok(n)) if n > 0) {
            return false;
        }
        let mut reply = self.run(&line).await;
        if !reply.ends_with('\n') {
            reply.push('\n');
        }
        let mut stream = reader.into_inner();
        let _ = stream.write_all(reply.as_bytes()).await;
        let _ = stream.shutdown().await;
        self.exited()
    }

    /// Runs one command line and returns its reply, with the toasts that appeared since the last one.
    async fn run(&mut self, line: &str) -> String {
        let mut reply = self.command(line).await;
        if !reply.ends_with('\n') {
            reply.push('\n');
        }
        let seen = self.seen();
        for text in fresh_toasts(&mut self.toasts_shown, toasts_on(&seen)) {
            let _ = writeln!(reply, "toast: {:?}", clip(&text));
        }
        // `tree N` asks for N nodes: its own limit applies, not the reply cap.
        if is_tree_command(line) {
            return reply;
        }
        cap_lines(reply)
    }

    async fn command(&mut self, line: &str) -> String {
        self.frames();
        let args = tokenize(line);
        let Some(command) = args.first() else {
            return "ERR empty command".to_owned();
        };
        let rest = &args[1..];
        match command.as_str() {
            "tree" => self.tree(rest.first().and_then(|n| n.parse().ok()).unwrap_or(60)),
            "click" => self.press(rest, mouse::Button::Left, "click").await,
            "rclick" => self.press(rest, mouse::Button::Right, "rclick").await,
            "hover" => self.hover(rest).await,
            "drag" => self.drag(rest).await,
            "type" => match rest.first() {
                Some(_) if !self.seen().iter().any(|s| s.focused) => self.no_focus(),
                Some(text) => {
                    let events: Vec<_> = simulator::typewrite(text).collect();
                    let head = format!("OK type {} chars", text.chars().count());
                    self.act(head, events).await
                }
                None => "ERR usage: type \"text\"".to_owned(),
            },
            "key" => self.key(rest).await,
            "wait" => self.wait_for(rest, true).await,
            "gone" => self.wait_for(rest, false).await,
            "find" => self.find(rest),
            "scroll" => self.scroll(rest).await,
            "pick" => self.pick(rest),
            "drop" => self.drop_file(rest).await,
            "notifications" => self.notifications(),
            "clipboard" => self.clipboard(rest),
            "resize" => self.resize(rest).await,
            "sleep" => self.sleep(rest).await,
            "shot" => self.shot(rest.first().map(String::as_str)),
            "quit" => {
                self.quit = true;
                "OK bye".to_owned()
            }
            other => format!(
                "ERR unknown command {other:?} (tree find click rclick hover drag type key wait gone scroll shot pick drop notifications clipboard resize sleep quit)"
            ),
        }
    }

    /// The reply of `type` when nothing has the focus: the visible inputs, to pick one from.
    fn no_focus(&mut self) -> String {
        let seen = self.seen();
        let mut out =
            String::from("ERR no focused input: click \"#input\" or the composer first\n");
        let inputs: Vec<&Seen> = seen.iter().filter(|s| s.kind == Kind::TextInput).collect();
        if inputs.is_empty() {
            out.push_str("visible inputs: none\n");
        } else {
            out.push_str("visible inputs:\n");
            for input in inputs.iter().take(MAX_LINES - 2) {
                let _ = writeln!(out, "input {:?} {}", clip(input.text()), input.at());
            }
        }
        cap_lines(out)
    }

    fn seen(&mut self) -> Vec<Seen> {
        let size = self.emu.size();
        let nodes = self.emu.inspect(&self.program, dump::collect);
        visible(&nodes, size)
    }

    fn texts(&mut self) -> Vec<String> {
        let mut seen = HashSet::new();
        self.seen()
            .into_iter()
            .filter(Seen::is_text)
            .map(|s| s.text().to_owned())
            .filter(|text| seen.insert(text.clone()))
            .collect()
    }

    /// Handles events until none came for [`IDLE`], or `cap` passed.
    async fn pump(&mut self, idle: Duration, cap: Duration) {
        let start = Instant::now();
        loop {
            let left = cap.saturating_sub(start.elapsed());
            if left.is_zero() {
                return;
            }
            match tokio::time::timeout(idle.min(left), self.events.next()).await {
                Ok(Some(event)) => {
                    self.emu.perform(&self.program, event);
                    self.frames();
                }
                _ => return,
            }
        }
    }

    /// Sends `events` to the UI, waits for it to settle and describes what changed.
    async fn act(&mut self, head: String, events: Vec<core::Event>) -> String {
        let before = self.texts();
        self.emu.dispatch(&self.program, &events);
        self.pump(IDLE, SETTLE_CAP).await;
        self.report(head, &before)
    }

    fn report(&mut self, head: String, before: &[String]) -> String {
        let seen = self.seen();
        let mut after: Vec<String> = Vec::new();
        let mut unique = HashSet::new();
        for s in seen.iter().filter(|s| s.is_text()) {
            if unique.insert(s.text().to_owned()) {
                after.push(s.text().to_owned());
            }
        }
        let was: HashSet<&String> = before.iter().collect();
        let is: HashSet<&String> = after.iter().collect();
        let appeared: Vec<&String> = after.iter().filter(|t| !was.contains(t)).collect();
        let gone: Vec<&String> = before.iter().filter(|t| !is.contains(t)).collect();
        let mut out = head;
        out.push('\n');
        list(&mut out, "+", &appeared);
        list(&mut out, "-", &gone);
        let notes = self
            .fakes
            .notifications
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        for note in notes.iter().skip(self.notified).take(3) {
            let _ = writeln!(out, "notification: {}", clip(note));
        }
        self.notified = notes.len();
        if let Some(input) = seen.iter().find(|s| s.focused && s.kind == Kind::TextInput) {
            let _ = writeln!(out, "focus: input {:?} {}", clip(input.text()), input.at());
        }
        cap_lines(out)
    }

    fn tree(&mut self, max: usize) -> String {
        let size = self.emu.size();
        let seen = self.seen();
        let mut out = format!("window {}x{}\n", size.width, size.height);
        let shown: Vec<&Seen> = seen
            .iter()
            .filter(|s| {
                s.is_text() || matches!(s.kind, Kind::Scrollable | Kind::TextInput | Kind::Button)
            })
            .collect();
        for s in shown.iter().take(max) {
            let line = match s.kind {
                Kind::TextInput => format!(
                    "input {:?} {}{}",
                    s.text(),
                    s.at(),
                    if s.focused { " [focused]" } else { "" }
                ),
                Kind::Scrollable => {
                    format!("scroll {} offset={}", s.at(), s.offset_y.unwrap_or(0.0))
                }
                Kind::Button => format!("button (icon) {}", s.at()),
                Kind::Label => format!("label {:?} {}", s.text(), s.at()),
                _ => format!("text {:?} {}", s.text(), s.at()),
            };
            out.push_str(&line);
            out.push('\n');
        }
        if shown.len() > max {
            let _ = writeln!(out, "… {} more (tree N)", shown.len() - max);
        }
        out
    }

    /// `click` (left) and `rclick` (right): the press, then the settle.
    async fn press(&mut self, args: &[String], button: mouse::Button, verb: &str) -> String {
        match self.locate(args, verb) {
            Ok((at, head)) => self.act(head, click_at(at, button)).await,
            Err(err) => err,
        }
    }

    /// `hover "text" [nth]` or `hover X Y`: the pointer rests there, the frames come for the
    /// tooltips, and the reply lists what appeared.
    async fn hover(&mut self, args: &[String]) -> String {
        let (at, head) = match self.locate(args, "hover") {
            Ok(found) => found,
            Err(err) => return err,
        };
        let before = self.texts();
        self.emu
            .dispatch(&self.program, &[cursor_moved(at), redraw()]);
        for _ in 0..HOVER_FRAMES {
            self.emu.dispatch(&self.program, &[redraw()]);
            self.listen(HOVER_FRAME).await;
        }
        self.pump(IDLE, SETTLE_CAP).await;
        self.report(head, &before)
    }

    /// `drag X1 Y1 X2 Y2`: a left press at the first point, the pointer moved in steps to the
    /// second, then the release.
    async fn drag(&mut self, args: &[String]) -> String {
        let (from, to) = match parse_drag(args) {
            Ok(points) => points,
            Err(err) => return format!("ERR {err}"),
        };
        let mut events = vec![
            cursor_moved(from),
            redraw(),
            core::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        ];
        for step in 1..=DRAG_STEPS {
            let t = f32::from(step) / f32::from(DRAG_STEPS);
            events.push(cursor_moved(Point::new(
                from.x + (to.x - from.x) * t,
                from.y + (to.y - from.y) * t,
            )));
        }
        events.push(core::Event::Mouse(mouse::Event::ButtonReleased(
            mouse::Button::Left,
        )));
        let head = format!("OK drag {},{} to {},{}", from.x, from.y, to.x, to.y);
        self.act(head, events).await
    }

    /// Where a pointer command goes, and the head of its reply: the point, or the centre of the
    /// nth text that matches (`#input`: the nth text input). `Err` is the reply for a miss.
    fn locate(&mut self, args: &[String], verb: &str) -> Result<(Point, String), String> {
        let (query, nth) = match parse_target(args, verb)? {
            Target::Point(at) => {
                return Ok((at, format!("OK {verb} {},{}", at.x, at.y)));
            }
            Target::Text { query, nth } => (query, nth),
        };
        let seen = self.seen();
        // With an overlay open, only its widgets are reachable: a click on the background would
        // hit the scrim and close the overlay without a sign.
        let reach = in_reach(&seen);
        let found = candidates(reach, &query);
        let Some(target) = found.get(nth - 1) else {
            let mut out = if found.is_empty() && !candidates(&seen, &query).is_empty() {
                format!("ERR no text {query:?} on screen (behind overlay)\n")
            } else if found.is_empty() {
                format!("ERR no text {query:?} on screen\n")
            } else {
                format!(
                    "ERR only {} match(es) for {query:?}, asked #{nth}\n",
                    found.len()
                )
            };
            out.push_str(&closest(&seen, &query));
            return Err(cap_lines(out));
        };
        let at = target.rect.center();
        let head = format!(
            "OK {verb} {query:?} #{nth} of {} at {},{}",
            found.len(),
            at.x.round(),
            at.y.round()
        );
        Ok((at, head))
    }

    async fn key(&mut self, args: &[String]) -> String {
        let Some(name) = args.first() else {
            return "ERR usage: key <name> [ctrl|shift|alt|cmd]...".to_owned();
        };
        let mut modifiers = Modifiers::default();
        for m in &args[1..] {
            match m.to_lowercase().as_str() {
                "ctrl" | "control" => modifiers |= Modifiers::CTRL,
                "shift" => modifiers |= Modifiers::SHIFT,
                "alt" => modifiers |= Modifiers::ALT,
                "cmd" | "logo" | "super" => modifiers |= Modifiers::LOGO,
                other => return format!("ERR unknown modifier {other:?} (ctrl shift alt cmd)"),
            }
        }
        let Some(key) = parse_key(name) else {
            return format!(
                "ERR unknown key {name:?} (enter escape tab backspace delete up down left right home end pageup pagedown space, or one character)"
            );
        };
        let press = core::Event::Keyboard(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key.clone(),
            physical_key: Physical::Unidentified(NativeCode::Unidentified),
            location: keyboard::Location::Standard,
            modifiers,
            repeat: false,
            text: None,
        });
        let release = core::Event::Keyboard(keyboard::Event::KeyReleased {
            key: key.clone(),
            modified_key: key,
            physical_key: Physical::Unidentified(NativeCode::Unidentified),
            location: keyboard::Location::Standard,
            modifiers,
        });
        self.act(
            format!("OK key {}", args.join("+")),
            vec![
                core::Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)),
                press,
                release,
                core::Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::default())),
            ],
        )
        .await
    }

    /// `wait "text" [secs]` (`present`) or `gone "text" [secs]` (not `present`): polls the screen.
    async fn wait_for(&mut self, args: &[String], present: bool) -> String {
        let (query, secs) = match parse_wait(args) {
            Ok(parsed) => parsed,
            Err(err) => return format!("ERR {err}"),
        };
        let start = Instant::now();
        loop {
            let seen = self.seen();
            let on_screen = seen
                .iter()
                .any(|s| s.is_text() && s.text().contains(query.as_str()));
            if on_screen == present {
                let word = if present { "on screen" } else { "gone" };
                return format!(
                    "OK {query:?} {word} after {} ms",
                    start.elapsed().as_millis()
                );
            }
            if start.elapsed().as_secs_f64() >= secs {
                let state = if present {
                    "not on screen"
                } else {
                    "still on screen"
                };
                let mut out = format!("ERR {query:?} {state} after {secs} s\n");
                out.push_str(&closest(&seen, &query));
                return cap_lines(out);
            }
            self.pump(Duration::from_millis(100), Duration::from_millis(250))
                .await;
        }
    }

    fn find(&mut self, args: &[String]) -> String {
        let Some(query) = args.first() else {
            return "ERR usage: find \"text\"".to_owned();
        };
        let seen = self.seen();
        let found = matching(&seen, query);
        let mut out = format!("OK find {query:?}: {} match(es)\n", found.len());
        for s in found.iter().take(8) {
            let _ = writeln!(out, "  {} {:?}", s.at(), clip(s.text()));
        }
        if found.is_empty() {
            out.push_str(&closest(&seen, query));
        }
        cap_lines(out)
    }

    /// `scroll DY [X Y]`: a wheel turn of DY lines (positive up, negative down) at X Y, or over
    /// the largest scrollable on screen.
    async fn scroll(&mut self, args: &[String]) -> String {
        let (dy, at) = match parse_scroll(args) {
            Ok(parsed) => parsed,
            Err(err) => return format!("ERR {err}"),
        };
        let at = at.unwrap_or_else(|| self.scroll_target());
        let events = vec![
            core::Event::Mouse(mouse::Event::CursorMoved { position: at }),
            core::Event::Window(core::window::Event::RedrawRequested(
                core::time::Instant::now(),
            )),
            core::Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Lines { x: 0.0, y: dy },
            }),
        ];
        let head = format!("OK scroll {dy} at {},{}", at.x.round(), at.y.round());
        self.act(head, events).await
    }

    /// The middle of the largest scrollable on screen, or of the window when there is none.
    fn scroll_target(&mut self) -> Point {
        let size = self.emu.size();
        let seen = self.seen();
        seen.iter()
            .filter(|s| s.kind == Kind::Scrollable)
            .max_by(|a, b| {
                (a.rect.width * a.rect.height).total_cmp(&(b.rect.width * b.rect.height))
            })
            .map_or_else(
                || Rectangle::new(Point::ORIGIN, size).center(),
                |s| s.rect.center(),
            )
    }

    /// `pick <path>...`: the next file dialog answers with these files.
    fn pick(&mut self, args: &[String]) -> String {
        let paths = match parse_paths(args) {
            Ok(paths) => paths,
            Err(err) => return format!("ERR {err}"),
        };
        if let Some(missing) = paths.iter().find(|p| !p.is_file()) {
            return format!("ERR no such file {}", missing.display());
        }
        let count = paths.len();
        self.fakes
            .picks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(paths);
        format!("OK the next file dialog answers with {count} file(s)")
    }

    /// `drop <path>`: the file is dropped on the window.
    async fn drop_file(&mut self, args: &[String]) -> String {
        let path = match parse_drop(args) {
            Ok(path) => path,
            Err(err) => return format!("ERR {err}"),
        };
        if !path.is_file() {
            return format!("ERR no such file {}", path.display());
        }
        let head = format!("OK dropped {}", path.display());
        let event = core::Event::Window(core::window::Event::FileDropped(path));
        self.act(head, vec![event]).await
    }

    /// `notifications`: the notifications recorded since the last call, then cleared.
    fn notifications(&mut self) -> String {
        let notes = std::mem::take(
            &mut *self
                .fakes
                .notifications
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        self.notified = 0;
        if notes.is_empty() {
            return "OK no notifications".to_owned();
        }
        let mut out = format!("OK {} notification(s), now cleared\n", notes.len());
        for note in &notes {
            let _ = writeln!(out, "notification: {}", clip(note));
        }
        cap_lines(out)
    }

    /// `clipboard [text]`: reads the clipboard, or sets it to `text`.
    fn clipboard(&mut self, args: &[String]) -> String {
        match parse_clipboard(args) {
            Err(err) => format!("ERR {err}"),
            Ok(None) => match self.emu.clipboard() {
                Some(text) => format!("OK clipboard: {:?}", clip_to(text, 200)),
                None => "OK clipboard is empty".to_owned(),
            },
            Ok(Some(text)) => {
                let chars = text.chars().count();
                self.emu.set_clipboard(text);
                format!("OK clipboard set ({chars} chars)")
            }
        }
    }

    /// `resize W H`: the window takes the new size, then the UI settles.
    async fn resize(&mut self, args: &[String]) -> String {
        let size = match parse_size(args) {
            Ok(size) => size,
            Err(err) => return format!("ERR {err}"),
        };
        let before = self.texts();
        self.emu.resize(&self.program, size);
        self.pump(IDLE, SETTLE_CAP).await;
        self.report(format!("OK resize {}x{}", size.width, size.height), &before)
    }

    /// `sleep MS`: lets the app run for MS milliseconds, then describes what changed.
    async fn sleep(&mut self, args: &[String]) -> String {
        let span = match parse_sleep(args) {
            Ok(span) => span,
            Err(err) => return format!("ERR {err}"),
        };
        let before = self.texts();
        self.listen(span).await;
        self.report(format!("OK slept {} ms", span.as_millis()), &before)
    }

    /// Handles the events of the app for `span`.
    async fn listen(&mut self, span: Duration) {
        let end = Instant::now() + span;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            match tokio::time::timeout(left, self.events.next()).await {
                Ok(Some(event)) => {
                    self.emu.perform(&self.program, event);
                    self.frames();
                }
                _ => return,
            }
        }
    }

    fn shot(&mut self, label: Option<&str>) -> String {
        self.shot_count += 1;
        let name: String = label
            .unwrap_or_default()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let file = if name.is_empty() {
            format!("{:03}.png", self.shot_count)
        } else {
            format!("{:03}-{name}.png", self.shot_count)
        };
        let path = self.shots.join(file);
        let (size, rgba) = self.emu.screenshot(&self.program);
        let written = ui::drive::encode_png(size.width, size.height, &rgba)
            .map_err(|err| err.to_string())
            .and_then(|png| std::fs::write(&path, png).map_err(|err| err.to_string()));
        match written {
            Ok(()) => path.display().to_string(),
            Err(err) => format!("ERR cannot write the shot: {err}"),
        }
    }
}

/// The widgets a query matches: text inputs for `#input`, else the texts that contain it.
fn candidates<'a>(seen: &'a [Seen], query: &str) -> Vec<&'a Seen> {
    if query == "#input" {
        seen.iter().filter(|s| s.kind == Kind::TextInput).collect()
    } else {
        matching(seen, query)
    }
}

/// The widgets a pointer command can reach: when an overlay (a modal) is open, the ones after its
/// marker, which is the topmost layer. The layers before it are under the scrim.
fn in_reach(seen: &[Seen]) -> &[Seen] {
    match seen.iter().rposition(|s| s.kind == Kind::Overlay) {
        Some(at) => &seen[at + 1..],
        None => seen,
    }
}

/// The number of a shot file (`NNN-label.png`), from its first three digits.
fn shot_number(file: &str) -> Option<usize> {
    file.get(..3)?.parse().ok()
}

/// The last shot number in `dir`, so that the numbering goes on after a restart.
fn last_shot_number(dir: &std::path::Path) -> usize {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| shot_number(entry.file_name().to_str()?))
        .max()
        .unwrap_or(0)
}

/// A press and release of `button` at `at`, after the pointer moved there.
fn click_at(at: Point, button: mouse::Button) -> Vec<core::Event> {
    vec![
        cursor_moved(at),
        // Widgets that decide hover and visibility while drawing need a frame before the press.
        redraw(),
        core::Event::Mouse(mouse::Event::ButtonPressed(button)),
        core::Event::Mouse(mouse::Event::ButtonReleased(button)),
    ]
}

fn cursor_moved(at: Point) -> core::Event {
    core::Event::Mouse(mouse::Event::CursorMoved { position: at })
}

/// A frame of the window, as the platform sends one.
fn redraw() -> core::Event {
    core::Event::Window(core::window::Event::RedrawRequested(
        core::time::Instant::now(),
    ))
}

fn parse_key(name: &str) -> Option<keyboard::Key> {
    let named = match name.to_lowercase().as_str() {
        "enter" | "return" => Named::Enter,
        "escape" | "esc" => Named::Escape,
        "tab" => Named::Tab,
        "backspace" => Named::Backspace,
        "delete" | "del" => Named::Delete,
        "up" => Named::ArrowUp,
        "down" => Named::ArrowDown,
        "left" => Named::ArrowLeft,
        "right" => Named::ArrowRight,
        "home" => Named::Home,
        "end" => Named::End,
        "pageup" => Named::PageUp,
        "pagedown" => Named::PageDown,
        "space" => Named::Space,
        _ => {
            let mut chars = name.chars();
            return match (chars.next(), chars.next()) {
                (Some(c), None) => Some(keyboard::Key::Character(SmolStr::new(
                    c.to_lowercase().to_string(),
                ))),
                _ => None,
            };
        }
    };
    Some(keyboard::Key::Named(named))
}

/// The on-screen texts `query` names: the exact matches, else the ones that contain it (ignoring case).
fn matching<'a>(seen: &'a [Seen], query: &str) -> Vec<&'a Seen> {
    let exact: Vec<&Seen> = seen
        .iter()
        .filter(|s| s.is_text() && s.text() == query)
        .collect();
    if !exact.is_empty() {
        return exact;
    }
    let needle = query.to_lowercase();
    seen.iter()
        .filter(|s| s.is_text() && s.text().to_lowercase().contains(&needle))
        .collect()
}

/// The toasts on screen, by their text.
fn toasts_on(seen: &[Seen]) -> Vec<String> {
    seen.iter()
        .filter_map(|s| s.toast().map(str::to_owned))
        .collect()
}

/// The toasts of `now` that are not in `shown` (the last reply's), and `now` becomes `shown`.
fn fresh_toasts(shown: &mut Vec<String>, now: Vec<String>) -> Vec<String> {
    let mut before = std::mem::take(shown);
    let mut fresh = Vec::new();
    for text in &now {
        match before.iter().position(|old| old == text) {
            Some(at) => {
                before.swap_remove(at);
            }
            None => fresh.push(text.clone()),
        }
    }
    *shown = now;
    fresh
}

/// Up to five on-screen texts that look like `query`, as a reply line.
fn closest(seen: &[Seen], query: &str) -> String {
    let words: Vec<String> = query
        .to_lowercase()
        .split_whitespace()
        .filter(|w| w.chars().count() >= 3)
        .map(str::to_owned)
        .collect();
    let texts: Vec<&str> = seen
        .iter()
        .filter(|s| s.is_text())
        .map(Seen::text)
        .collect();
    let mut picked: Vec<&str> = Vec::new();
    for text in texts.iter().copied() {
        let lower = text.to_lowercase();
        if picked.len() < 5
            && !picked.contains(&text)
            && words.iter().any(|w| lower.contains(w.as_str()))
        {
            picked.push(text);
        }
    }
    if picked.is_empty() {
        for text in texts.iter().copied() {
            if picked.len() < 5 && !picked.contains(&text) {
                picked.push(text);
            }
        }
    }
    let shown: Vec<String> = picked.iter().map(|t| format!("{:?}", clip(t))).collect();
    format!("closest: {}\n", shown.join(" | "))
}

fn list(out: &mut String, sign: &str, texts: &[&String]) {
    if texts.is_empty() {
        return;
    }
    let shown: Vec<String> = texts
        .iter()
        .take(8)
        .map(|t| format!("{:?}", clip(t)))
        .collect();
    let more = texts.len().saturating_sub(8);
    let _ = write!(out, "{sign} {}", shown.join(" | "));
    if more > 0 {
        let _ = write!(out, " (+{more} more)");
    }
    out.push('\n');
}

/// A text cut to 60 characters.
fn clip(text: &str) -> String {
    clip_to(text, 60)
}

/// A text on one line, cut to `max` characters (the last one is `…`).
fn clip_to(text: &str, max: usize) -> String {
    let one_line = text.replace('\n', " ");
    if one_line.chars().count() > max {
        let cut: String = one_line.chars().take(max.saturating_sub(1)).collect();
        format!("{cut}…")
    } else {
        one_line
    }
}

fn cap_lines(text: String) -> String {
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() <= MAX_LINES {
        return text;
    }
    let mut out = lines[..MAX_LINES - 1].join("\n");
    let _ = write!(out, "\n… {} more lines", lines.len() - (MAX_LINES - 1));
    out
}

/// Whether the line is a `tree` command. The client quotes every word (`"tree" "40"`), so the
/// command is the first word, not the start of the line.
fn is_tree_command(line: &str) -> bool {
    tokenize(line)
        .first()
        .is_some_and(|word| word.as_str() == "tree")
}

/// Splits a command line into words: double quotes group, `\"`, `\\` and `\n` are escapes.
fn tokenize(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut started = false;
    let mut quoted = false;
    let mut chars = line.trim_end_matches(['\n', '\r']).chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('n') => current.push('\n'),
                Some(other) => current.push(other),
                None => current.push('\\'),
            },
            '"' => {
                quoted = !quoted;
                started = true;
            }
            c if c.is_whitespace() && !quoted => {
                if started {
                    words.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            c => {
                current.push(c);
                started = true;
            }
        }
    }
    if started {
        words.push(current);
    }
    words
}

/// Where a pointer command (`click`, `rclick`, `hover`) goes.
#[derive(Debug, Clone, PartialEq)]
enum Target {
    /// A point of the window, in pixels.
    Point(Point),
    /// The `nth` (from 1) text that `query` names, see [`matching`].
    Text { query: String, nth: usize },
}

/// `click`/`rclick`/`hover` arguments: `X Y`, or `"text" [nth]` (`"#input" [nth]` for an input).
fn parse_target(args: &[String], verb: &str) -> Result<Target, String> {
    if let [x, y] = args
        && let (Ok(x), Ok(y)) = (x.parse::<f32>(), y.parse::<f32>())
    {
        return Ok(Target::Point(Point::new(x, y)));
    }
    match args {
        [query] => Ok(Target::Text {
            query: query.clone(),
            nth: 1,
        }),
        [query, count] => {
            let nth = count
                .parse::<usize>()
                .ok()
                .filter(|n| *n >= 1)
                .ok_or_else(|| format!("not a match number (1 or more): {count:?}"))?;
            Ok(Target::Text {
                query: query.clone(),
                nth,
            })
        }
        _ => Err(format!(
            "usage: {verb} \"text\" [nth] | {verb} X Y | {verb} \"#input\" [nth]"
        )),
    }
}

/// `drag` arguments: the two points, `X1 Y1 X2 Y2`.
fn parse_drag(args: &[String]) -> Result<(Point, Point), String> {
    const USAGE: &str = "usage: drag X1 Y1 X2 Y2";
    let [x1, y1, x2, y2] = args else {
        return Err(USAGE.to_owned());
    };
    let number = |text: &String| {
        text.parse::<f32>()
            .ok()
            .filter(|n| n.is_finite())
            .ok_or_else(|| format!("not a number: {text:?}"))
    };
    Ok((
        Point::new(number(x1)?, number(y1)?),
        Point::new(number(x2)?, number(y2)?),
    ))
}

/// `wait`/`gone` arguments: the text, and the seconds to wait (10 when none is given).
fn parse_wait(args: &[String]) -> Result<(String, f64), String> {
    const USAGE: &str = "usage: wait \"text\" [secs]";
    let (query, secs) = match args {
        [query] => (query, None),
        [query, secs] => (query, Some(secs)),
        _ => return Err(USAGE.to_owned()),
    };
    let secs = match secs {
        None => 10.0,
        Some(text) => text
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite() && *n >= 0.0)
            .ok_or_else(|| format!("not a number of seconds: {text:?}"))?,
    };
    Ok((query.clone(), secs))
}

/// `scroll DY [X Y]` arguments: the lines (positive up, negative down) and the point, if given.
fn parse_scroll(args: &[String]) -> Result<(f32, Option<Point>), String> {
    const USAGE: &str = "usage: scroll DY [X Y]";
    let number = |text: &String| {
        text.parse::<f32>()
            .ok()
            .filter(|n| n.is_finite())
            .ok_or_else(|| format!("not a number: {text:?}"))
    };
    match args {
        [dy] => Ok((number(dy)?, None)),
        [dy, x, y] => Ok((number(dy)?, Some(Point::new(number(x)?, number(y)?)))),
        _ => Err(USAGE.to_owned()),
    }
}

/// `pick` arguments: one or more files.
fn parse_paths(args: &[String]) -> Result<Vec<PathBuf>, String> {
    if args.is_empty() {
        return Err("usage: pick <path>...".to_owned());
    }
    Ok(args.iter().map(PathBuf::from).collect())
}

/// `drop` arguments: exactly one file.
fn parse_drop(args: &[String]) -> Result<PathBuf, String> {
    match args {
        [path] => Ok(PathBuf::from(path)),
        _ => Err("usage: drop <path>".to_owned()),
    }
}

/// `clipboard` arguments: nothing (read) or the text to set.
fn parse_clipboard(args: &[String]) -> Result<Option<String>, String> {
    match args {
        [] => Ok(None),
        [text] => Ok(Some(text.clone())),
        _ => Err("usage: clipboard [text]".to_owned()),
    }
}

/// `resize` arguments: the width and the height, in logical pixels.
fn parse_size(args: &[String]) -> Result<Size, String> {
    const USAGE: &str = "usage: resize W H";
    let [w, h] = args else {
        return Err(USAGE.to_owned());
    };
    let dimension = |text: &String| {
        text.parse::<f32>()
            .ok()
            .filter(|n| (1.0..=8192.0).contains(n))
            .ok_or_else(|| format!("not a size: {text:?}"))
    };
    Ok(Size::new(dimension(w)?, dimension(h)?))
}

/// `sleep` arguments: milliseconds, at most 30 000.
fn parse_sleep(args: &[String]) -> Result<Duration, String> {
    const USAGE: &str = "usage: sleep MS (at most 30000)";
    let [text] = args else {
        return Err(USAGE.to_owned());
    };
    let ms: u64 = text
        .parse()
        .map_err(|_| format!("not a number of milliseconds: {text:?}"))?;
    if ms > 30_000 {
        return Err(USAGE.to_owned());
    }
    Ok(Duration::from_millis(ms))
}

#[cfg(test)]
mod tests {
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
}
