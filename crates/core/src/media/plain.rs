//! Guard that `MediaRef::plain`'s hand-built `source_json` equals the SDK's `MediaSource::Plain`.

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::events::room::MediaSource;

    use crate::api::media::MediaRef;
    use crate::api::MxcUri;

    #[test]
    fn plain_source_json_is_the_sdk_plain_source() {
        let json = MediaRef::plain(MxcUri::from("mxc://example.org/emoji")).source_json;
        let source: MediaSource = serde_json::from_str(&json).unwrap();
        assert!(
            matches!(&source, MediaSource::Plain(uri) if uri.as_str() == "mxc://example.org/emoji"),
            "{json}"
        );
    }
}
