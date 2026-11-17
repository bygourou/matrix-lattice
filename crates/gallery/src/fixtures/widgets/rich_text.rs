//! Fixtures of the rich text page (5.5a, 5.5b): sanitised HTML bodies, as core puts them in
//! `formatted_html`. Plain data, no network.

use iced::widget::image::Handle;

/// The body of a fixture. Unknown names give the `simple` body.
pub fn body(fixture: &str) -> String {
    match fixture {
        "blocks" => BLOCKS,
        "long" => LONG,
        "hostile" => HOSTILE,
        "spoilers" => SPOILERS,
        "pills" => PILLS,
        "emoji" => EMOJI,
        "emoji_missing" => EMOJI_MISSING,
        "emoji_only" => EMOJI_ONLY,
        "code" => CODE,
        "empty" => "",
        _ => SIMPLE,
    }
    .to_owned()
}

const SIMPLE: &str = "<p><a href=\"https://example.org/docs\">The docs</a> say: Hello <b>bold</b>, \
    <i>italic</i>, <s>struck</s>, <u>underlined</u> and <code>code</code>. Or \
    <a href=\"mailto:team@example.org\">write to us</a>.</p>";

const BLOCKS: &str = "<h1>Release notes</h1>\
    <p>Version <strong>2.0</strong> is out.<br>Two changes to note:</p>\
    <ul><li>Faster room list</li><li>New <em>search</em> bar</li></ul>\
    <ol start=\"3\"><li>Third step</li><li>Fourth step</li></ol>\
    <blockquote><p>Quoted reply text.</p><p>A second quoted paragraph.</p></blockquote>\
    <pre><code class=\"language-rust\">fn main() {\n    println!(\"hello\");\n}</code></pre>\
    <hr>\
    <h3>Footnote</h3>\
    <p>Read <a href=\"https://example.org/notes\">the notes</a>.</p>";

const LONG: &str = "<p>Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod \
    tempor incididunt ut labore et dolore magna aliqua. Ut enim ad minim veniam, quis nostrud \
    exercitation ullamco laboris nisi ut aliquip ex ea commodo consequat. Duis aute irure dolor \
    in reprehenderit in voluptate velit esse cillum dolore eu fugiat nulla pariatur. Excepteur \
    sint occaecat cupidatat non proident, sunt in culpa qui officia deserunt mollit anim id est \
    laborum.</p>\
    <pre>let a_very_long_line_of_code = compute(alpha, beta, gamma); let another_line = \
    compute(delta, epsilon, zeta); let third_line = compute(eta, theta, iota); let fourth_line = \
    compute(kappa, lambda, mu); let fifth_line = compute(nu, xi, omicron);</pre>";

const HOSTILE: &str = "<script>alert(1)</script><style>body{}</style>\
    <p>Visible <a href=\"javascript:alert(1)\">bad link</a> and \
    <a href=\"data:text/html,hi\">data link</a>.</p>\
    <img src=\"https://example.org/x.png\" onerror=\"alert(1)\" alt=\"pic\">\
    <mx-reply><blockquote>Old quoted text</blockquote></mx-reply>\
    <div><span><b>unclosed <i>tags</div>";

/// Two spoilers. The first one starts the body, so a click at the top left reveals it.
const SPOILERS: &str = "<p><span data-mx-spoiler>secret one</span> then \
    <span data-mx-spoiler>secret <b>two</b></span>.</p>\
    <p>Not hidden: <a href=\"https://example.org/open\">a link</a>.</p>";

/// A pill to a user, to a room alias and to a room, and one to an event. The user pill starts
/// the body, so a click at the top left, on its label, reaches it.
const PILLS: &str = "<p><a href=\"https://matrix.to/#/@alice:example.org\">Alice</a> pinged \
    <a href=\"https://matrix.to/#/%23lattice:example.org\">#lattice</a>, see \
    <a href=\"https://matrix.to/#/!room:example.org?via=example.org\">the room</a>, and \
    <a href=\"https://matrix.to/#/!room:example.org/%24event:example.org\">this message</a>. \
    Also <a href=\"https://example.org/x\">a normal link</a>.</p>";

/// A custom emoji between words.
const EMOJI: &str = "<p>Hi <img data-mx-emoticon src=\"mxc://example.org/party\" alt=\":party:\"> \
    there</p>";

/// A custom emoji whose image does not load: its `:name:` text is drawn instead.
const EMOJI_MISSING: &str = "<p>Hi <img data-mx-emoticon src=\"mxc://example.org/missing\" \
    alt=\":missing:\"> there</p>";

/// The custom emoji URIs of `fixture` whose image is loaded (the others stay text).
pub fn loaded_emoji(fixture: &str) -> &'static [&'static str] {
    match fixture {
        "emoji" => &["mxc://example.org/party"],
        _ => &[],
    }
}

/// A yellow disc on a transparent square: the picture of a loaded custom emoji.
pub fn emoji_picture() -> Handle {
    const SIDE: u32 = 32;
    let mut rgba = Vec::with_capacity((SIDE * SIDE * 4) as usize);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let dx = x as f32 - 15.5;
            let dy = y as f32 - 15.5;
            let pixel = if dx * dx + dy * dy <= 14.0 * 14.0 {
                [255, 200, 0, 255]
            } else {
                [0, 0, 0, 0]
            };
            rgba.extend_from_slice(&pixel);
        }
    }
    Handle::from_rgba(SIDE, SIDE, rgba)
}

/// Emoji only: drawn big.
const EMOJI_ONLY: &str = "<p>\u{1F980} \u{1F389} \u{2764}\u{FE0F}</p>";

/// Code in three languages: Rust and Python are highlighted, the last one is not known.
const CODE: &str = "<pre><code class=\"language-rust\">fn main() {\n    let answer = 42; // the answer\n    println!(\"{answer}\");\n}</code></pre>\
    <pre><code class=\"language-python\">def add(a, b):\n    return a + b  # sum\n</code></pre>\
    <pre><code class=\"language-nosuch\">plain text here</code></pre>";
