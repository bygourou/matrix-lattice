//! Parsing the driver's command lines: the words of a line (`tokenize`), the arguments of each command
//! (`parse_*`, an `Err` carries the usage text) and the key names (`parse_key`).

use super::*;

pub(super) fn parse_key(name: &str) -> Option<keyboard::Key> {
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

/// Whether the line is a `tree` command. The client quotes every word (`"tree" "40"`), so the
/// command is the first word, not the start of the line.
pub(super) fn is_tree_command(line: &str) -> bool {
    tokenize(line)
        .first()
        .is_some_and(|word| word.as_str() == "tree")
}

/// Splits a command line into words: double quotes group, `\"`, `\\` and `\n` are escapes.
pub(super) fn tokenize(line: &str) -> Vec<String> {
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
pub(super) enum Target {
    /// A point of the window, in pixels.
    Point(Point),
    /// The `nth` (from 1) text that `query` names, see [`matching`].
    Text { query: String, nth: usize },
}

/// `click`/`rclick`/`hover` arguments: `X Y`, or `"text" [nth]` (`"#input" [nth]` for an input).
pub(super) fn parse_target(args: &[String], verb: &str) -> Result<Target, String> {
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
pub(super) fn parse_drag(args: &[String]) -> Result<(Point, Point), String> {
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
pub(super) fn parse_wait(args: &[String]) -> Result<(String, f64), String> {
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
pub(super) fn parse_scroll(args: &[String]) -> Result<(f32, Option<Point>), String> {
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
pub(super) fn parse_paths(args: &[String]) -> Result<Vec<PathBuf>, String> {
    if args.is_empty() {
        return Err("usage: pick <path>...".to_owned());
    }
    Ok(args.iter().map(PathBuf::from).collect())
}

/// `drop` arguments: exactly one file.
pub(super) fn parse_drop(args: &[String]) -> Result<PathBuf, String> {
    match args {
        [path] => Ok(PathBuf::from(path)),
        _ => Err("usage: drop <path>".to_owned()),
    }
}

/// `clipboard` arguments: nothing (read) or the text to set.
pub(super) fn parse_clipboard(args: &[String]) -> Result<Option<String>, String> {
    match args {
        [] => Ok(None),
        [text] => Ok(Some(text.clone())),
        _ => Err("usage: clipboard [text]".to_owned()),
    }
}

/// `resize` arguments: the width and the height, in logical pixels.
pub(super) fn parse_size(args: &[String]) -> Result<Size, String> {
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
pub(super) fn parse_sleep(args: &[String]) -> Result<Duration, String> {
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
