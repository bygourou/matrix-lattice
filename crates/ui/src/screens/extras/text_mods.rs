//! The text the composer sends, changed on its way out (the Clean URLs mod, W10 6.4; lives here because the composer folder is W6's): the tracking
//! parameters of the links are removed. Pure text work: every byte outside the removed parameters
//! stays as typed.

/// The parameters removed from every link, by lowercase name. The `utm_` ones are removed too, by
/// prefix (see [`is_tracking`]).
const TRACKING_PARAMS: &[&str] = &[
    "fbclid",
    "gclid",
    "gclsrc",
    "dclid",
    "msclkid",
    "twclid",
    "igshid",
    "igsh",
    "mc_eid",
    "mc_cid",
    "_hsenc",
    "_hsmi",
    "yclid",
    "ttclid",
    "ref_src",
    "ref_url",
    "s_cid",
    "vero_id",
    "oly_enc_id",
    "oly_anon_id",
    "__s",
    "wickedid",
    "spm",
    "scid",
    "trk",
    "trkid",
];

/// The hosts whose `si` parameter (the share id) is removed. Elsewhere `si` is kept.
const SI_HOSTS: &[&str] = &[
    "youtube.com",
    "youtu.be",
    "open.spotify.com",
    "spotify.link",
];

/// The host that the links to Matrix rooms and users go through: its links are never changed.
const MATRIX_TO: &str = "matrix.to";

/// `text` with the tracking parameters removed from each of its `http://` and `https://` links.
/// Links to `matrix.to` are left as they are, and so is the rest of the text.
pub fn clean_urls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = find_link(rest) {
        out.push_str(&rest[..start]);
        let from_link = &rest[start..];
        // A link ends at a space or at a closing delimiter; punctuation at its end is the sentence's.
        let end = from_link.find(is_link_end).unwrap_or(from_link.len());
        let link = from_link[..end].trim_end_matches(is_trailing_punctuation);
        out.push_str(&clean_link(link));
        rest = &from_link[link.len()..];
    }
    out.push_str(rest);
    out
}

/// The byte offset of the first link scheme in `text`, in any case.
fn find_link(text: &str) -> Option<usize> {
    // Lowercasing ASCII keeps the byte offsets of `text`.
    let lower = text.to_ascii_lowercase();
    ["http://", "https://"]
        .iter()
        .filter_map(|scheme| lower.find(scheme))
        .min()
}

/// Whether `c` ends a link.
fn is_link_end(c: char) -> bool {
    c.is_whitespace() || matches!(c, ')' | '>' | ']' | '"' | '\'')
}

/// Whether `c` is punctuation that ends a sentence when it closes a link.
fn is_trailing_punctuation(c: char) -> bool {
    matches!(c, '.' | ',' | ';' | ':' | '!' | '?')
}

/// `link` without its tracking parameters. A link with nothing to remove comes back unchanged.
fn clean_link(link: &str) -> String {
    let (address, fragment) = match link.find('#') {
        Some(at) => link.split_at(at),
        None => (link, ""),
    };
    let Some((base, query)) = address.split_once('?') else {
        return link.to_owned();
    };
    let host = host_of(base);
    if host == MATRIX_TO {
        return link.to_owned();
    }
    let params: Vec<&str> = query.split('&').collect();
    let kept: Vec<&str> = params
        .iter()
        .copied()
        .filter(|param| !is_tracking(param, &host))
        .collect();
    if kept.len() == params.len() {
        return link.to_owned();
    }
    let mut cleaned = base.to_owned();
    if !kept.is_empty() {
        cleaned.push('?');
        cleaned.push_str(&kept.join("&"));
    }
    cleaned.push_str(fragment);
    cleaned
}

/// The host of a link, in lowercase, without the user, the port and the brackets of an IPv6
/// address.
fn host_of(url: &str) -> String {
    let after_scheme = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    let host_port = authority.rsplit('@').next().unwrap_or_default();
    let host = match host_port.strip_prefix('[') {
        Some(ipv6) => ipv6.split(']').next().unwrap_or_default(),
        None => host_port.split(':').next().unwrap_or_default(),
    };
    host.to_ascii_lowercase()
}

/// Whether the query parameter `param` (`name=value`, or `name` alone) is a tracking one on
/// `host`.
fn is_tracking(param: &str, host: &str) -> bool {
    let name = param
        .split('=')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if name.starts_with("utm_") || TRACKING_PARAMS.contains(&name.as_str()) {
        return true;
    }
    name == "si"
        && SI_HOSTS
            .iter()
            .any(|h| host == *h || host.ends_with(&format!(".{h}")))
}

#[cfg(test)]
mod tests {
    use super::clean_urls;

    #[test]
    fn strips_utm_and_fbclid() {
        assert_eq!(
            clean_urls("see https://example.com/page?utm_source=news&fbclid=abc123&id=7"),
            "see https://example.com/page?id=7"
        );
        assert_eq!(
            clean_urls("https://example.com/page?id=7&UTM_Content=x&gclid=9"),
            "https://example.com/page?id=7"
        );
    }

    #[test]
    fn keeps_other_params_in_order() {
        assert_eq!(
            clean_urls("https://shop.example/item?b=2&utm_medium=x&a=1&GCLID=9&c=%20x"),
            "https://shop.example/item?b=2&a=1&c=%20x"
        );
    }

    #[test]
    fn drops_question_mark_when_empty() {
        assert_eq!(
            clean_urls("https://example.com/a?gclid=1&msclkid=2"),
            "https://example.com/a"
        );
        assert_eq!(
            clean_urls("https://example.com/?utm_source=a"),
            "https://example.com/"
        );
    }

    #[test]
    fn keeps_fragment() {
        assert_eq!(
            clean_urls("https://example.com/a?utm_source=x#section-2"),
            "https://example.com/a#section-2"
        );
        assert_eq!(
            clean_urls("https://e.com/?id=1&gclid=2#top"),
            "https://e.com/?id=1#top"
        );
    }

    #[test]
    fn si_only_on_youtube_and_spotify() {
        assert_eq!(
            clean_urls("https://youtu.be/abc?si=XYZ"),
            "https://youtu.be/abc"
        );
        assert_eq!(
            clean_urls("https://youtube.com/watch?v=1&si=XYZ"),
            "https://youtube.com/watch?v=1"
        );
        assert_eq!(
            clean_urls("https://open.spotify.com/track/1?si=Q"),
            "https://open.spotify.com/track/1"
        );
        assert_eq!(
            clean_urls("https://example.com/?si=keep"),
            "https://example.com/?si=keep"
        );
    }

    #[test]
    fn leaves_matrix_to_untouched() {
        let link = "https://matrix.to/#/!room:example.org?via=example.org&utm_source=x";
        assert_eq!(clean_urls(link), link);
        let query = "https://matrix.to/?utm_source=x";
        assert_eq!(clean_urls(query), query);
    }

    #[test]
    fn handles_markdown_link_and_trailing_punctuation() {
        assert_eq!(
            clean_urls(
                "[docs](https://example.com/a?utm_source=x&id=2) and https://example.com/b?fbclid=1. Done?"
            ),
            "[docs](https://example.com/a?id=2) and https://example.com/b. Done?"
        );
        assert_eq!(
            clean_urls("Is it https://example.com/c?gclid=5?"),
            "Is it https://example.com/c?"
        );
    }

    #[test]
    fn plain_text_without_links_is_identical() {
        let text = "hello, world! utm_source=x is not a link: see fbclid=1 & gclid\nnext line";
        assert_eq!(clean_urls(text), text);
    }

    #[test]
    fn multiple_links() {
        assert_eq!(
            clean_urls("a https://x.com/?utm_a=1&id=2 b http://y.org/?gclid=3 c"),
            "a https://x.com/?id=2 b http://y.org/ c"
        );
    }
}
