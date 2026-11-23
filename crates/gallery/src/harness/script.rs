//! `--script`: steps driven through the headless UI, one per line. Blank lines and `#`
//! comments are skipped. Steps:
//!
//! - `click "<label>"`: clicks the centre of the first text with that label (a button's
//!   label is its text). A button cannot be told apart from its label through iced's
//!   operations, so the click lands on the label, which the button covers. An empty text
//!   field has no text to find: `click "text_input"` clicks the first field instead;
//! - `hover "<label>"`: moves the cursor to the centre of that label, without clicking;
//! - `double "<label>"`: two clicks on the centre of that label (a word, in rich text);
//! - `drag "<from>" "<to>"`: presses at the centre of the first label, moves to the centre of
//!   the second and releases. A label must not contain `" "` (the two are split on it);
//! - `copy`: presses Ctrl+C (Cmd+C on macOS), then prints the clipboard as `clipboard: "…"`
//!   (`none` when it is empty);
//! - `type "<text>"`: types the text into the focused widget;
//! - `key <enter|tab|escape|up|down|backspace>`: presses and releases a key;
//! - `scroll <lines>`: wheel scroll by `lines` at the cursor (the last click, or the centre);
//! - `dump`: prints the widget tree.
//!
//! Each event of a step is delivered on its own, so the page sees one message at a time:
//! each message is printed as `msg: <text>` and given to `PageView::update`, then the lines
//! the page logged are printed. A click that produced no message prints `(no message)`.
//! The tree is printed after each step.

use std::fmt::Write as _;

use anyhow::{anyhow, bail};
use iced::advanced::clipboard::{Clipboard as _, Kind as ClipboardKind};
use iced::keyboard::key::Named;
use iced::{Event, Point, Rectangle, keyboard, mouse};
use iced_test::simulator::{click, tap_key, typewrite};

use super::dump::{self, Kind, Node};
use super::{Session, copy_events, viewport};
use crate::registry::PageView;

/// The label that addresses the first text field when no text has that label.
const FIELD: &str = "text_input";

/// One parsed step.
#[derive(Debug, Clone)]
pub enum Step {
    /// Prints the widget tree.
    Dump,
    /// An input, delivered to the page.
    Act(Action),
}

/// An input step.
#[derive(Debug, Clone)]
pub enum Action {
    Click(String),
    Hover(String),
    Double(String),
    Drag(String, String),
    Copy,
    Type(String),
    Key(Named),
    Scroll(f32),
}

/// Parses the script into `(line number, step)` pairs. Fails on the first bad line.
pub fn parse(text: &str) -> anyhow::Result<Vec<(usize, Step)>> {
    let mut steps = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let step =
            parse_step(line).map_err(|error| anyhow!("script line {}: {error}", index + 1))?;
        steps.push((index + 1, step));
    }
    Ok(steps)
}

fn parse_step(line: &str) -> anyhow::Result<Step> {
    let (command, rest) = match line.split_once(' ') {
        Some((command, rest)) => (command, rest.trim()),
        None => (line, ""),
    };
    let action = match command {
        "click" => Action::Click(quoted(rest)?),
        "hover" => Action::Hover(quoted(rest)?),
        "double" => Action::Double(quoted(rest)?),
        "drag" => {
            let (from, to) = two_quoted(rest)?;
            Action::Drag(from, to)
        }
        "copy" if rest.is_empty() => Action::Copy,
        "type" => Action::Type(quoted(rest)?),
        "key" => Action::Key(named_key(rest)?),
        "scroll" => Action::Scroll(
            rest.parse()
                .map_err(|_| anyhow!("scroll needs a number of lines, got `{rest}`"))?,
        ),
        "dump" if rest.is_empty() => return Ok(Step::Dump),
        _ => bail!("unknown step `{line}`"),
    };
    Ok(Step::Act(action))
}

fn quoted(rest: &str) -> anyhow::Result<String> {
    rest.strip_prefix('"')
        .and_then(|inner| inner.strip_suffix('"'))
        .map(str::to_owned)
        .ok_or_else(|| anyhow!("expected a \"quoted\" text, got `{rest}`"))
}

/// Two quoted texts, `"a" "b"`, split on the space between them.
fn two_quoted(rest: &str) -> anyhow::Result<(String, String)> {
    let (first, second) = rest
        .split_once("\" \"")
        .ok_or_else(|| anyhow!("expected two \"quoted\" texts, got `{rest}`"))?;
    Ok((
        quoted(&format!("{first}\""))?,
        quoted(&format!("\"{second}"))?,
    ))
}

fn named_key(name: &str) -> anyhow::Result<Named> {
    Ok(match name {
        "enter" => Named::Enter,
        "tab" => Named::Tab,
        "escape" => Named::Escape,
        "up" => Named::ArrowUp,
        "down" => Named::ArrowDown,
        "backspace" => Named::Backspace,
        _ => bail!("unknown key `{name}`; keys: enter, tab, escape, up, down, backspace"),
    })
}

/// Runs the steps on `page`. The transcript starts with the tree; each step adds its
/// messages and logged lines, then the tree.
pub(super) fn run(
    session: &mut Session,
    page: &mut dyn PageView,
    steps: &[(usize, Step)],
) -> anyhow::Result<String> {
    let mut out = session.dump(page.view());
    for (line, step) in steps {
        match step {
            Step::Dump => out.push_str(&session.dump(page.view())),
            Step::Act(action) => {
                let events = action_events(session, page, action)
                    .map_err(|error| anyhow!("script line {line}: {error}"))?;
                let mut produced = 0;
                for event in events {
                    session.follow(&event);
                    for message in session.dispatch(page, std::slice::from_ref(&event)) {
                        produced += 1;
                        let _ = writeln!(out, "msg: {}", message.text);
                        page.update(&message);
                        for entry in page.take_log() {
                            let _ = writeln!(out, "{entry}");
                        }
                    }
                }
                if matches!(action, Action::Click(_)) && produced == 0 {
                    out.push_str("(no message)\n");
                }
                if matches!(action, Action::Copy) {
                    match session.clipboard.read(ClipboardKind::Standard) {
                        Some(text) => {
                            let _ = writeln!(out, "clipboard: {text:?}");
                        }
                        None => out.push_str("clipboard: none\n"),
                    }
                }
                out.push_str(&session.dump(page.view()));
            }
        }
    }
    Ok(out)
}

/// The events of an input step. A click first moves the cursor to the target, then presses
/// and releases the button there.
fn action_events(
    session: &mut Session,
    page: &dyn PageView,
    action: &Action,
) -> anyhow::Result<Vec<Event>> {
    Ok(match action {
        Action::Click(label) => {
            let centre = click_target(session, page, label)?;
            session.cursor = mouse::Cursor::Available(centre);
            let mut events = vec![Event::Mouse(mouse::Event::CursorMoved { position: centre })];
            events.extend(click());
            events
        }
        Action::Hover(label) => {
            let centre = click_target(session, page, label)?;
            session.cursor = mouse::Cursor::Available(centre);
            vec![cursor_moved(centre)]
        }
        Action::Double(label) => {
            let centre = click_target(session, page, label)?;
            let mut events = vec![cursor_moved(centre)];
            events.extend(click());
            events.extend(click());
            events
        }
        Action::Drag(from, to) => {
            let start = click_target(session, page, from)?;
            let end = click_target(session, page, to)?;
            vec![
                cursor_moved(start),
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                cursor_moved(end),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            ]
        }
        Action::Copy => copy_events(),
        Action::Type(text) => typewrite(text).collect(),
        Action::Key(key) => tap_key(keyboard::Key::Named(*key), None).collect(),
        Action::Scroll(lines) => vec![Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Lines { x: 0.0, y: *lines },
        })],
    })
}

fn cursor_moved(position: Point) -> Event {
    Event::Mouse(mouse::Event::CursorMoved { position })
}

/// The centre of the first widget labelled `label` whose centre is inside the viewport.
fn click_target(session: &mut Session, page: &dyn PageView, label: &str) -> anyhow::Result<Point> {
    let mut ui = session.build(page.view());
    let nodes = dump::collect(&mut ui, &session.renderer);
    session.keep(ui);

    let texts = bounds_where(&nodes, |node| {
        node.kind == Kind::Text && node.label.as_deref() == Some(label)
    });
    let candidates = if texts.is_empty() && label == FIELD {
        bounds_where(&nodes, |node| node.kind == Kind::TextInput)
    } else {
        texts
    };
    if candidates.is_empty() {
        bail!("no button or text labelled {label:?}");
    }
    let viewport = Rectangle::with_size(viewport());
    candidates
        .iter()
        .map(|bounds| bounds.center())
        .find(|centre| viewport.contains(*centre))
        .ok_or_else(|| anyhow!("target {label:?} is outside the viewport"))
}

fn bounds_where(nodes: &[Node], wanted: impl Fn(&Node) -> bool) -> Vec<Rectangle> {
    nodes
        .iter()
        .filter(|node| wanted(node))
        .map(|node| node.bounds)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::fake::Fake;
    use super::super::transcript;
    use super::{Action, Step, parse};

    fn run(rows: usize, script: &str) -> anyhow::Result<String> {
        transcript(&mut Fake { rows }, Some(script))
    }

    #[test]
    fn script_click_prints_message() {
        let out = run(0, "click \"Save\"\n").expect("script");
        assert!(out.contains("msg: Saved\n"), "{out}");
        assert!(!out.contains("(no message)"), "{out}");
    }

    #[test]
    fn script_click_without_message_says_so() {
        let out = run(0, "click \"Hello\"\n").expect("script");
        assert!(out.contains("(no message)\n"), "{out}");
    }

    #[test]
    fn script_click_unknown_label_names_the_line() {
        let error = run(0, "dump\nclick \"Nope\"\n").expect_err("unknown label must fail");
        let text = error.to_string();
        assert!(text.contains("script line 2"), "{text}");
        assert!(text.contains("\"Nope\""), "{text}");
    }

    #[test]
    fn script_click_outside_viewport_names_the_line() {
        // 300 rows put "Row 299" far below the 600 px viewport.
        let error = run(300, "click \"Row 299\"\n").expect_err("outside viewport must fail");
        let text = error.to_string();
        assert!(text.contains("script line 1"), "{text}");
        assert!(
            text.contains("\"Row 299\" is outside the viewport"),
            "{text}"
        );
    }

    #[test]
    fn script_unknown_step_names_the_line() {
        let error = run(0, "dump\nfrobnicate\n").expect_err("unknown step must fail");
        assert!(error.to_string().contains("script line 2"), "{error}");
        assert!(parse("# comment\n\nkey tab\nspin 3\n").is_err());
    }

    #[test]
    fn parses_type_key_and_scroll() {
        let steps = parse("type \"a b\"\nkey enter\nscroll -3\n# note\n\ndump\n").expect("parse");
        assert_eq!(steps.len(), 4);
        assert_eq!(steps[0].0, 1);
        assert!(matches!(&steps[0].1, Step::Act(Action::Type(text)) if text == "a b"));
        assert!(matches!(steps[1].1, Step::Act(Action::Key(_))));
        assert!(matches!(steps[2].1, Step::Act(Action::Scroll(lines)) if lines == -3.0));
        assert!(matches!(steps[3].1, Step::Dump));
    }

    #[test]
    fn rejects_bad_arguments() {
        assert!(parse("type abc\n").is_err());
        assert!(parse("key nope\n").is_err());
        assert!(parse("scroll far\n").is_err());
        assert!(parse("dump now\n").is_err());
        assert!(parse("copy now\n").is_err());
        assert!(parse("drag \"a\"\n").is_err());
        assert!(parse("drag a b\n").is_err());
        assert!(parse("double word\n").is_err());
    }

    #[test]
    fn parses_double_drag_and_copy() {
        let steps =
            parse("double \"Release\"\ndrag \"Top line\" \"Bottom line\"\ncopy\n").expect("parse");
        assert!(matches!(&steps[0].1, Step::Act(Action::Double(label)) if label == "Release"));
        assert!(matches!(
            &steps[1].1,
            Step::Act(Action::Drag(from, to)) if from == "Top line" && to == "Bottom line"
        ));
        assert!(matches!(steps[2].1, Step::Act(Action::Copy)));
    }

    #[test]
    fn copy_prints_the_empty_clipboard() {
        let out = run(0, "copy\n").expect("script");
        assert!(out.contains("clipboard: none\n"), "{out}");
    }
}
