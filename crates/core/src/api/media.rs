//! Media contract: media download/upload and thumbnails (W3). Owned by one workstream; append-only.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{MxcUri, RequestId};

/// Where a media file lives: opaque to the UI, handed back to [`MediaCmd::Fetch`].
/// Timeline items carry one per image, file, avatar or thumbnail.
#[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MediaRef {
    /// The `mxc://` URI (of the ciphertext for encrypted media).
    pub uri: MxcUri,
    /// The SDK `MediaSource` as JSON. Plain data for the UI, parsed only by the core.
    pub source_json: String,
}

// `source_json` holds the AES key and IV of encrypted media: never print it.
impl std::fmt::Debug for MediaRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MediaRef")
            .field("uri", &self.uri)
            .finish_non_exhaustive()
    }
}

/// Size asked for a thumbnail; the server may answer with another size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ThumbnailSize {
    /// Wanted width in pixels.
    pub width: u32,
    /// Wanted height in pixels.
    pub height: u32,
    /// Crop to the exact size instead of scaling to fit.
    pub crop: bool,
}

/// Commands for the media area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum MediaCmd {
    /// Health check: the area handler answers [`MediaEvt::Pong`] with the same request.
    Ping {
        /// Echoed back in the answer.
        request: RequestId,
    },
    /// Downloads (and decrypts) a file or a thumbnail into the disk cache; answers
    /// [`MediaEvt::Fetched`].
    Fetch {
        /// Echoed back in the answer.
        request: RequestId,
        /// What to download.
        source: MediaRef,
        /// `None` for the full file.
        thumbnail: Option<ThumbnailSize>,
    },
    /// Decodes a blurhash to RGBA pixels; answers [`MediaEvt::Blurhash`].
    DecodeBlurhash {
        /// Echoed back in the answer.
        request: RequestId,
        /// The blurhash string.
        hash: String,
        /// Output width in pixels.
        width: u32,
        /// Output height in pixels.
        height: u32,
    },
}

/// Events from the media area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum MediaEvt {
    /// Answer to [`MediaCmd::Ping`].
    Pong {
        /// The request being answered.
        request: RequestId,
    },
    /// Answer to [`MediaCmd::Fetch`]: the file is in the cache, read it from `path`.
    Fetched {
        /// The request being answered.
        request: RequestId,
        /// Cache file; stays valid until evicted by the size bound.
        path: PathBuf,
    },
    /// Answer to [`MediaCmd::DecodeBlurhash`].
    Blurhash {
        /// The request being answered.
        request: RequestId,
        /// Width in pixels.
        width: u32,
        /// Height in pixels.
        height: u32,
        /// `width * height * 4` bytes, RGBA.
        rgba: Vec<u8>,
    },
}
