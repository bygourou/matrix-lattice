//! The HTML sanitiser of message bodies, shared by the received bodies (`item.rs`) and the
//! sent ones (`compose.rs`).

use std::borrow::Cow;

/// The default policy plus what the Matrix HTML subset needs:
/// - a custom emoji is an `img` named by its `mxc://` source and marked with `data-mx-emoticon`
///   (MSC2545);
/// - `font` and `span` keep their colours (`color`, `data-mx-color`, `data-mx-bg-color`), and
///   `span` its `data-mx-spoiler`;
/// - `code` keeps its `language-xxx` class, which picks the syntax of a code block.
///
/// A colour must be hex (`#rgb` or `#rrggbb`), and a class other than `language-xxx` is dropped.
pub(super) fn builder() -> ammonia::Builder<'static> {
    let mut builder = ammonia::Builder::default();
    builder
        .add_tags(["font"])
        .add_tag_attributes("img", ["data-mx-emoticon"])
        .add_tag_attributes("font", ["color", "data-mx-color", "data-mx-bg-color"])
        .add_tag_attributes(
            "span",
            ["data-mx-color", "data-mx-bg-color", "data-mx-spoiler"],
        )
        .add_tag_attributes("code", ["class"])
        .add_url_schemes(["mxc"])
        .attribute_filter(matrix_attribute);
    builder
}

/// The value of an attribute the policy keeps, `None` to drop it: a colour must be hex, and the
/// classes of `code` are only its `language-xxx` ones.
fn matrix_attribute<'v>(element: &str, attribute: &str, value: &'v str) -> Option<Cow<'v, str>> {
    match (element, attribute) {
        ("code", "class") => {
            let languages: Vec<&str> = value
                .split_ascii_whitespace()
                .filter(|class| {
                    class
                        .strip_prefix("language-")
                        .is_some_and(|name| !name.is_empty())
                })
                .collect();
            (!languages.is_empty()).then(|| Cow::Owned(languages.join(" ")))
        }
        (_, "color" | "data-mx-color" | "data-mx-bg-color") => {
            is_hex_colour(value).then_some(Cow::Borrowed(value))
        }
        _ => Some(Cow::Borrowed(value)),
    }
}

/// Whether `value` is a hex colour: `#rgb` or `#rrggbb`.
fn is_hex_colour(value: &str) -> bool {
    let Some(hex) = value.strip_prefix('#') else {
        return false;
    };
    matches!(hex.len(), 3 | 6) && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// `html` sanitised with the shared policy. Also used by the chat export.
pub(crate) fn sanitize(html: &str) -> String {
    builder().clean(html).to_string()
}

#[cfg(test)]
mod tests {
    use super::sanitize;

    #[test]
    fn code_keeps_its_language_class() {
        let html = sanitize(r#"<pre><code class="language-python">def f(): pass</code></pre>"#);
        assert!(html.contains(r#"<code class="language-python">"#), "{html}");
    }

    #[test]
    fn code_keeps_only_language_classes() {
        let html = sanitize(r#"<code class="evil language-rust language- other">x</code>"#);
        assert!(html.contains(r#"class="language-rust""#), "{html}");
        assert!(!html.contains("evil") && !html.contains("other"), "{html}");
        let none = sanitize(r#"<code class="evil">x</code>"#);
        assert!(!none.contains("class="), "{none}");
    }

    #[test]
    fn element_colours_are_kept() {
        let html = sanitize(
            r##"<font color="#ff0000">a</font><span data-mx-color="#00ff00" data-mx-bg-color="#abc">b</span>"##,
        );
        assert!(
            html.contains(r##"<font color="#ff0000">a</font>"##),
            "{html}"
        );
        assert!(html.contains(r##"data-mx-color="#00ff00""##), "{html}");
        assert!(html.contains(r##"data-mx-bg-color="#abc""##), "{html}");
    }

    #[test]
    fn colours_that_are_not_hex_are_dropped() {
        let html = sanitize(
            r##"<font color="red">a</font><span data-mx-color="url(x)">b</span><font color="#12">c</font>"##,
        );
        assert!(!html.contains("color="), "{html}");
        assert!(
            html.contains('a') && html.contains('b') && html.contains('c'),
            "{html}"
        );
    }

    #[test]
    fn spoiler_attribute_is_kept() {
        let html = sanitize(r#"<span data-mx-spoiler>secret</span>"#);
        assert!(html.contains("data-mx-spoiler"), "{html}");
    }
}
