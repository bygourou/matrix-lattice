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

impl MediaRef {
    /// Unencrypted media named by its `mxc://` URI alone, such as a custom emoji. `source_json` is
    /// the SDK's `MediaSource::Plain` JSON (`{"url": "<mxc>"}`). An invalid URI is kept as written:
    /// its fetch fails like any bad source.
    pub fn plain(uri: MxcUri) -> Self {
        let source_json = serde_json::json!({ "url": uri.as_str() }).to_string();
        Self { uri, source_json }
    }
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
    /// Saves the full file (decrypted if needed) to `destination`, on an explicit user
    /// action: the only way decrypted media reaches the disk; answers [`MediaEvt::Saved`].
    SaveTo {
        /// Echoed back in the answer.
        request: RequestId,
        /// What to save.
        source: MediaRef,
        /// Where to write it; an existing file is overwritten.
        destination: PathBuf,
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
    /// Asks the homeserver for the link preview of `url`; answers [`MediaEvt::UrlPreview`].
    UrlPreview {
        /// Echoed back in the answer.
        request: RequestId,
        /// The link to preview; only http and https links reach the server.
        url: String,
    },
    /// Fetches one raster map tile (an XYZ tile of the configured tile server) by its URL; answers
    /// [`MediaEvt::MapTile`]. Recent tiles are kept in memory and answered without network.
    MapTile {
        /// Echoed back in the answer.
        request: RequestId,
        /// The full tile URL: `https://`, or `http://` on a loopback host only.
        url: String,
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
    /// Answer to [`MediaCmd::Fetch`] for unencrypted media: the file is in the cache, read
    /// it from `path`. Encrypted media answers [`MediaEvt::FetchedBytes`] instead (D22).
    Fetched {
        /// The request being answered.
        request: RequestId,
        /// Cache file; stays valid until evicted by the size bound.
        path: PathBuf,
    },
    /// Answer to [`MediaCmd::Fetch`] for encrypted media: the decrypted content, in memory
    /// only. Nothing decrypted is written to disk (D22).
    FetchedBytes {
        /// The request being answered.
        request: RequestId,
        /// The decrypted file (or thumbnail).
        bytes: Vec<u8>,
    },
    /// Answer to [`MediaCmd::SaveTo`]: the file was written to `path`.
    Saved {
        /// The request being answered.
        request: RequestId,
        /// The destination, as given.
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
    /// Answer to [`MediaCmd::UrlPreview`]. `preview` is `None` when the link has nothing to
    /// show, or is not http or https.
    UrlPreview {
        /// The request being answered.
        request: RequestId,
        /// The link asked for.
        url: String,
        /// What the homeserver knows about the link, if anything.
        preview: Option<UrlPreview>,
    },
    /// Answer to [`MediaCmd::MapTile`]: the PNG, JPEG or WebP bytes of the tile, or why it failed.
    MapTile {
        /// The request being answered.
        request: RequestId,
        /// The image bytes, or the reason no image was fetched.
        result: Result<Vec<u8>, MapTileError>,
    },
}

/// The link preview of a URL, as the homeserver extracted it (OpenGraph-like).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UrlPreview {
    /// The link previewed.
    pub url: String,
    /// The page title (`og:title`).
    pub title: Option<String>,
    /// The page description (`og:description`).
    pub description: Option<String>,
    /// The site name (`og:site_name`).
    pub site_name: Option<String>,
    /// The preview image, unencrypted, as a plain media reference.
    pub image: Option<MediaRef>,
    /// Width of the image in pixels, when the server knows it.
    pub image_width: Option<u32>,
    /// Height of the image in pixels, when the server knows it.
    pub image_height: Option<u32>,
}

/// Why a map tile could not be fetched. Never carries the tile URL, which reveals the place.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MapTileError {
    /// The URL is not https, is http on a non-loopback host, or has credentials.
    InvalidUrl,
    /// No answer from the server: transport error, timeout, refused redirect, or no HTTP client.
    Network,
    /// The server answered with this HTTP status, which is not a success.
    Status(u16),
    /// The body is bigger than the tile size limit.
    TooLarge,
    /// The answer is not a PNG, JPEG or WebP image.
    NotAnImage,
}
