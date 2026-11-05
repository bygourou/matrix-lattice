//! Fixtures of the rich text page (5.5a): sanitised HTML bodies, as core puts them in
//! `formatted_html`. Plain data, no network.

/// The body of a fixture. Unknown names give the `simple` body.
pub fn body(fixture: &str) -> String {
    match fixture {
        "blocks" => BLOCKS,
        "long" => LONG,
        "hostile" => HOSTILE,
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
