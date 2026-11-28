//! The commands of the drive socket and their short text replies.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use iced::{Point, Rectangle, Size, Theme};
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

use super::host::Fakes;

/// A reply is at most this many lines.
const MAX_LINES: usize = 20;
/// The UI is settled after this long without an event.
const IDLE: Duration = Duration::from_millis(150);
/// A command never waits longer than this for the UI to settle.
const SETTLE_CAP: Duration = Duration::from_secs(3);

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
            && self.label.as_ref().is_some_and(|label| !label.is_empty())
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
    let mut clips: Vec<(usize, Rectangle)> = Vec::new();
    let mut out = Vec::new();
    for node in nodes {
        while clips.last().is_some_and(|(depth, _)| *depth >= node.depth) {
            clips.pop();
        }
        let mut rect = Some(window);
        for (_, clip) in &clips {
            rect = rect.and_then(|r| r.intersection(clip));
        }
        let own = rect.and_then(|r| r.intersection(&node.bounds));
        if node.kind == Kind::Scrollable {
            clips.push((node.depth, node.bounds));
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
            shots,
            shot_count: 0,
            notified: 0,
            quit: false,
        }
    }

    pub fn perform(&mut self, event: Event<P>) {
        self.emu.perform(&self.program, event);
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

    async fn run(&mut self, line: &str) -> String {
        let args = tokenize(line);
        let Some(command) = args.first() else {
            return "ERR empty command".to_owned();
        };
        let rest = &args[1..];
        match command.as_str() {
            "tree" => self.tree(rest.first().and_then(|n| n.parse().ok()).unwrap_or(60)),
            "click" => self.click(rest).await,
            "type" => match rest.first() {
                Some(text) => {
                    let events: Vec<_> = simulator::typewrite(text).collect();
                    let head = format!("OK type {} chars", text.chars().count());
                    self.act(head, events).await
                }
                None => "ERR usage: type \"text\"".to_owned(),
            },
            "key" => self.key(rest).await,
            "wait" => self.wait(rest).await,
            "shot" => self.shot(rest.first().map(String::as_str)),
            "quit" => {
                self.quit = true;
                "OK bye".to_owned()
            }
            other => format!("ERR unknown command {other:?} (tree click type key wait shot quit)"),
        }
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
                Ok(Some(event)) => self.emu.perform(&self.program, event),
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
            .filter(|s| s.is_text() || s.kind == Kind::Scrollable || s.kind == Kind::TextInput)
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

    async fn click(&mut self, args: &[String]) -> String {
        let numbers: Vec<f32> = args.iter().filter_map(|a| a.parse().ok()).collect();
        if args.len() == 2 && numbers.len() == 2 {
            let at = Point::new(numbers[0], numbers[1]);
            return self
                .act(format!("OK click {},{}", at.x, at.y), click_at(at))
                .await;
        }
        let Some(query) = args.first() else {
            return "ERR usage: click \"text\" [nth] | click X Y | click \"#input\" [nth]"
                .to_owned();
        };
        let nth = args
            .get(1)
            .and_then(|n| n.parse::<usize>().ok())
            .unwrap_or(1)
            .max(1);
        let seen = self.seen();
        let found: Vec<&Seen> = if query == "#input" {
            seen.iter().filter(|s| s.kind == Kind::TextInput).collect()
        } else {
            let exact: Vec<&Seen> = seen
                .iter()
                .filter(|s| s.is_text() && s.text() == query)
                .collect();
            if exact.is_empty() {
                let needle = query.to_lowercase();
                seen.iter()
                    .filter(|s| s.is_text() && s.text().to_lowercase().contains(&needle))
                    .collect()
            } else {
                exact
            }
        };
        let Some(target) = found.get(nth - 1) else {
            let mut out = if found.is_empty() {
                format!("ERR no text {query:?} on screen\n")
            } else {
                format!(
                    "ERR only {} match(es) for {query:?}, asked #{nth}\n",
                    found.len()
                )
            };
            out.push_str(&closest(&seen, query));
            return cap_lines(out);
        };
        let at = target.rect.center();
        let head = format!(
            "OK click {query:?} #{nth} of {} at {},{}",
            found.len(),
            at.x.round(),
            at.y.round()
        );
        self.act(head, click_at(at)).await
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

    async fn wait(&mut self, args: &[String]) -> String {
        let Some(query) = args.first() else {
            return "ERR usage: wait \"text\" [secs]".to_owned();
        };
        let secs: f64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(10.0);
        let start = Instant::now();
        loop {
            let seen = self.seen();
            if seen
                .iter()
                .any(|s| s.is_text() && s.text().contains(query.as_str()))
            {
                return format!(
                    "OK {query:?} on screen after {} ms",
                    start.elapsed().as_millis()
                );
            }
            if start.elapsed().as_secs_f64() >= secs {
                let mut out = format!("ERR {query:?} not on screen after {secs} s\n");
                out.push_str(&closest(&seen, query));
                return cap_lines(out);
            }
            self.pump(Duration::from_millis(100), Duration::from_millis(250))
                .await;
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

fn click_at(at: Point) -> Vec<core::Event> {
    vec![
        core::Event::Mouse(mouse::Event::CursorMoved { position: at }),
        // Widgets that decide hover and visibility while drawing need a frame before the press.
        core::Event::Window(core::window::Event::RedrawRequested(
            core::time::Instant::now(),
        )),
        core::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        core::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
    ]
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
    let one_line = text.replace('\n', " ");
    if one_line.chars().count() > 60 {
        let cut: String = one_line.chars().take(59).collect();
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

#[cfg(test)]
mod tests {
    use super::tokenize;

    #[test]
    fn words_quotes_and_escapes() {
        assert_eq!(
            tokenize("click \"say \\\"hi\\\"\" 2\n"),
            ["click", "say \"hi\"", "2"]
        );
        assert_eq!(tokenize("type \"\""), ["type", ""]);
        assert_eq!(tokenize("  tree   5 "), ["tree", "5"]);
    }
}
