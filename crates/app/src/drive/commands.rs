//! The commands of the drive socket and their short text replies.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::PoisonError;
use std::time::{Duration, Instant};

use iced::{Point, Rectangle, Size, Theme, Vector};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::UnixStream;
use tokio::sync::mpsc::UnboundedSender;
use ui::drive::dump::{self, Kind, Node};
use ui::drive::emulator::{Emulator, Event};
use ui::drive::iced_test::core::keyboard::key::{Named, NativeCode, Physical};
use ui::drive::iced_test::core::keyboard::{self, Modifiers};
use ui::drive::iced_test::core::{self, SmolStr, mouse};
use ui::drive::iced_test::futures::futures::StreamExt as _;
use ui::drive::iced_test::futures::futures::channel::mpsc;
use ui::drive::iced_test::program::Program;
use ui::drive::iced_test::simulator;
use ui::host::HostEvent;
use ui::widgets::toast::ACCESSIBLE_PREFIX;

use super::host::Fakes;

mod parse;
mod seen;

use parse::*;
use seen::*;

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

/// The headless app, its event stream, and what the commands need.
pub struct Driver<P: Program> {
    emu: Emulator<P>,
    program: P,
    pub events: mpsc::Receiver<Event<P>>,
    fakes: Fakes,
    /// The events of the desktop: the tray menu, a second launch.
    host: UnboundedSender<HostEvent>,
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
        host: UnboundedSender<HostEvent>,
        shots: PathBuf,
    ) -> Self {
        Self {
            emu,
            program,
            events,
            fakes,
            host,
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
            "mclick" => self.press(rest, mouse::Button::Middle, "mclick").await,
            "cclick" => self.ctrl_click(rest).await,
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
            "scroll" => self.scroll(rest, false).await,
            "hscroll" => self.scroll(rest, true).await,
            "pick" => self.pick(rest),
            "drop" => self.drop_file(rest).await,
            "host" => self.host_event(rest).await,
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
                "ERR unknown command {other:?} (tree find click rclick mclick cclick hover drag type key wait gone scroll hscroll shot pick drop host notifications clipboard resize sleep quit)"
            ),
        }
    }

    /// `host lock|toggle|show`, or `host link <url>`: an event of the tray or of a second launch.
    async fn host_event(&mut self, args: &[String]) -> String {
        let event = match (args.first().map(String::as_str), args.get(1)) {
            (Some("lock"), None) => HostEvent::Lock,
            (Some("toggle"), None) => HostEvent::ToggleWindow,
            (Some("show"), None) => HostEvent::ShowWindow,
            (Some("link"), Some(url)) => HostEvent::DeepLinks(vec![url.clone()]),
            _ => return "ERR usage: host lock|toggle|show, or host link <url>".to_owned(),
        };
        let head = format!("OK host {}", args.join(" "));
        if self.host.send(event).is_err() {
            return "ERR the app does not listen".to_owned();
        }
        self.act(head, Vec::new()).await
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

    /// `cclick`: a left click with Ctrl held.
    async fn ctrl_click(&mut self, args: &[String]) -> String {
        let modifiers = |held| core::Event::Keyboard(keyboard::Event::ModifiersChanged(held));
        match self.locate(args, "cclick") {
            Ok((at, head)) => {
                // The app hears of the key by a subscription: before the click, as with a hand.
                self.emu
                    .dispatch(&self.program, &[modifiers(Modifiers::CTRL)]);
                self.pump(IDLE, SETTLE_CAP).await;
                let mut events = click_at(at, mouse::Button::Left);
                events.push(modifiers(Modifiers::default()));
                self.act(head, events).await
            }
            Err(err) => err,
        }
    }

    /// `click` (left), `rclick` (right) and `mclick` (middle): the press, then the settle.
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
    /// the largest scrollable on screen. `hscroll` turns it sideways (positive left).
    async fn scroll(&mut self, args: &[String], sideways: bool) -> String {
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
                delta: match sideways {
                    true => mouse::ScrollDelta::Lines { x: dy, y: 0.0 },
                    false => mouse::ScrollDelta::Lines { x: 0.0, y: dy },
                },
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

#[cfg(test)]
mod tests;
