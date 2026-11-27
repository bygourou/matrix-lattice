//! The HTML sanitiser of message bodies, shared by the received bodies (`item.rs`) and the
//! sent ones (`compose.rs`).

/// The default policy plus what the Matrix HTML subset needs: a custom emoji is an `img`
/// named by its `mxc://` source and marked with `data-mx-emoticon` (MSC2545).
pub(super) fn builder() -> ammonia::Builder<'static> {
    let mut builder = ammonia::Builder::default();
    builder
        .add_tag_attributes("img", ["data-mx-emoticon"])
        .add_url_schemes(["mxc"]);
    builder
}

/// `html` sanitised with the shared policy. Also used by the chat export.
pub(crate) fn sanitize(html: &str) -> String {
    builder().clean(html).to_string()
}
