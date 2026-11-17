//! The `source_json` of unencrypted media named by its `mxc://` URI alone (a custom emoji). It is
//! the SDK's `MediaSource::Plain`, serialised here, so that the UI never writes SDK JSON.

use matrix_sdk::ruma::OwnedMxcUri;
use matrix_sdk::ruma::events::room::MediaSource;

use crate::api::MxcUri;

/// The `source_json` of the unencrypted media at `uri`. An invalid URI is kept as written: its
/// fetch fails like any bad source.
pub(crate) fn plain_source_json(uri: &MxcUri) -> String {
    let source = MediaSource::Plain(OwnedMxcUri::from(uri.as_str()));
    // Serialising a plain source cannot fail; an empty string would fail the fetch the same way.
    serde_json::to_string(&source).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_source_json_is_the_sdk_plain_source() {
        let json = plain_source_json(&MxcUri::from("mxc://example.org/emoji"));
        let source: MediaSource = serde_json::from_str(&json).unwrap();
        assert!(
            matches!(&source, MediaSource::Plain(uri) if uri.as_str() == "mxc://example.org/emoji"),
            "{json}"
        );
    }
}
