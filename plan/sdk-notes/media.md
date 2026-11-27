# matrix-sdk 0.19.1 — used by W3 (3.6, 3.7)

**Contents** (line ranges in this file):
- 10-13 intro  ·  14-25 Access
- 27-97 Download (3.6)  ·  99-116 Upload (3.7)
- 118-190 Sending an attachment (3.7, Room path)  ·  192-212 Timeline send path (3.7, UI path)
- 214-216 Cancel (3.7)  ·  218-228 Pitfalls
- 230-233 Not in matrix-sdk 0.19.1  ·  235-248 Test support

Source paths are relative to `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/`.
`Result<T>` in matrix-sdk is `Result<T, matrix_sdk::Error>`. Paths: `matrix_sdk::...`,
`matrix_sdk::ruma::...` (ruma re-export), `matrix_sdk_ui::timeline::...` (timeline API).

## Access

```rust
pub fn media(&self) -> Media                                  // Client, client/mod.rs:928
```
3.6/3.7 — no public constructor for `Media`: always call `client.media()`.

```rust
#[derive(Debug, Clone)]
pub struct Media { /* private: client: Client */ }           // media.rs:67
```
3.6/3.7 — `Clone`; holds the `Client` privately.

## Download (3.6)

```rust
pub async fn get_media_content(&self, request: &MediaRequestParameters, use_cache: bool) -> Result<Vec<u8>>   // media.rs:431
```
3.6 — main download call; decrypts `Encrypted` sources itself (see Pitfalls).

```rust
#[cfg(not(target_family = "wasm"))]
pub async fn get_media_file(&self, request: &MediaRequestParameters, filename: Option<String>, content_type: &Mime, use_cache: bool, temp_dir: Option<String>) -> Result<MediaFileHandle>   // media.rs:356
```
3.6 — writes a temp file (for export/open); it is deleted when the handle drops, so keep the handle alive. `temp_dir: None` = global temp dir.

```rust
pub fn path(&self) -> &Path                                   // MediaFileHandle, media.rs:88
```
3.6 — path of the temp file owned by `MediaFileHandle`.

```rust
pub async fn get_thumbnail(&self, event_content: &impl MediaEventContent, settings: MediaThumbnailSettings, use_cache: bool) -> Result<Option<Vec<u8>>>   // media.rs:575
```
3.6 — thumbnail of an event's media. `Ok(None)` = the content has no thumbnail source (not an error). `settings` is a request, the server may return another size.

```rust
pub async fn remove_media_content(&self, request: &MediaRequestParameters) -> Result<()>   // media.rs:493
pub async fn remove_media_content_for_uri(&self, uri: &MxcUri) -> Result<()>              // media.rs, right after the line above
```
3.6 — evict one request key, or every cached entry for one mxc URI.

```rust
pub async fn set_media_retention_policy(&self, policy: MediaRetentionPolicy) -> Result<()>   // media.rs:710
pub async fn media_retention_policy(&self) -> Result<MediaRetentionPolicy>                   // media.rs:716
```
3.6 — bounds the SDK media store via `max_cache_size: Option<u64>` (base `media/store/media_retention_policy.rs:57`). See Pitfalls.

```rust
pub struct MediaRequestParameters {                           // matrix-sdk-base-0.19.1/src/media/mod.rs:130
    pub source: MediaSource,
    pub format: MediaFormat,
}
impl MediaRequestParameters { pub fn uri(&self) -> &MxcUri }  // same file
```
3.6 — the request key. `uri()` gives the mxc URI for plain and encrypted sources (use it for our cache key).

```rust
pub enum MediaFormat {                                        // matrix-sdk-base-0.19.1/src/media/mod.rs:46
    File,
    Thumbnail(MediaThumbnailSettings),
}
```
3.6 — `File` = full file, `Thumbnail` = resized copy; different formats are different cache keys.

```rust
pub struct MediaThumbnailSettings {                           // matrix-sdk-base-0.19.1/src/media/mod.rs:65
    pub method: Method,       // ruma::api::client::media::get_content_thumbnail::v3::Method
    pub width: UInt,
    pub height: UInt,
    pub animated: bool,
}
pub fn with_method(method: Method, width: UInt, height: UInt) -> Self   // same file
pub fn new(width: UInt, height: UInt) -> Self                           // same file: Scale, animated = false
```
3.6 — `new` = `Scale` (keeps aspect). `Method` (ruma-common-0.20.2/src/media.rs:14): `Crop` (exact box) or `Scale`. `UInt` = `ruma::UInt`, `UInt::new(u64) -> Option<UInt>` (js_int-0.2.2).

```rust
pub enum MediaSource {        // NOT in matrix-sdk: ruma::events::room::MediaSource (ruma-events-0.35.2/src/room.rs:59)
    Plain(OwnedMxcUri),              // unencrypted, field `url`
    Encrypted(Box<EncryptedFile>),   // encrypted, field `file` (url + key/iv/hashes)
}
```
3.6 — import as `matrix_sdk::ruma::events::room::MediaSource` (matrix-sdk `media.rs:38` uses the same path). Always match on it; never assume `Plain`.

## Upload (3.7)

```rust
pub fn upload(&self, content_type: &Mime, data: Vec<u8>, request_config: Option<RequestConfig>) -> SendMediaUploadRequest   // media.rs:213
```
3.7 — raw upload to `/media/upload`. `request_config: None` = timeout chosen from the data size. `Mime` = crate `mime`.

```rust
impl IntoFuture for SendMediaUploadRequest {                  // client/futures.rs (IntoFuture impl near line 222)
    type Output = Result<media::create_content::v3::Response, Error>;   // response field: content_uri
}
```
3.7 — **the size check is here**: `Error::Media(MediaError::MediaTooLargeToUpload { max, current })` is returned before any request is sent (`MediaError` at media.rs:136).

```rust
pub async fn load_or_fetch_max_upload_size(&self) -> Result<UInt>   // Client, client/mod.rs:3690
```
3.7 — the `/media/config` limit (`upload_size`) — this is how to read it in 0.19.1. Cached per `Client`; uses `/_matrix/client/v1/media/config` if supported, else `/_matrix/media/v3/config`.

## Sending an attachment (3.7, Room path)

```rust
pub fn send_attachment<'a>(&'a self, filename: impl Into<String>, content_type: &'a Mime, data: Vec<u8>, config: AttachmentConfig) -> SendAttachment<'a>   // Room, room/mod.rs:2689
```
3.7 — uploads via `Media::upload` (room/mod.rs:3048, so the size check applies) then sends the event. `.await` = `Result<send_message_event::v3::Response>` (room/futures.rs:305).

```rust
pub struct SendAttachment<'a> { /* private */ }               // room/futures.rs:254
pub fn with_send_progress_observable(self, send_progress: SharedObservable<TransmissionProgress>) -> Self   // room/futures.rs:287
pub fn store_in_cache(self) -> Self                           // room/futures.rs:299
```
3.7 — progress: create the `eyeball::SharedObservable<TransmissionProgress>` yourself, pass it in, and subscribe to your clone. This type has no `subscribe_to_send_progress`. `store_in_cache()` makes a later fetch of the same bytes a cache hit.

```rust
pub struct TransmissionProgress { pub current: usize, pub total: usize }   // matrix_sdk::TransmissionProgress (lib.rs:83; http_client/mod.rs:236)
```
3.7 — request-body bytes sent / total. Derives `Clone, Copy, Debug, Default`.

```rust
pub struct AttachmentConfig {                                 // matrix-sdk-0.19.1/src/attachment.rs:182 (Room; derives Debug, Default)
    pub txn_id: Option<OwnedTransactionId>,
    pub info: Option<AttachmentInfo>,
    pub thumbnail: Option<Thumbnail>,
    pub caption: Option<TextMessageEventContent>,
    pub mentions: Option<Mentions>,
    pub reply: Option<Reply>,                                 // matrix_sdk::room::reply::Reply
    // ... read attachment.rs:182 for the remaining fields
}
```
3.7 — Room path config. Read the full struct before use: only the first fields are listed here.

```rust
pub struct AttachmentConfig {                                 // matrix-sdk-ui-0.19.1/src/timeline/mod.rs:216 (Timeline; all fields pub)
    pub txn_id: Option<OwnedTransactionId>,
    pub info: Option<AttachmentInfo>,
    pub thumbnail: Option<Thumbnail>,
    pub caption: Option<TextMessageEventContent>,
    pub mentions: Option<Mentions>,
    pub in_reply_to: Option<OwnedEventId>,
    pub extra_content: Option<serde_json::Map<String, serde_json::Value>>,
}
```
3.7 — `matrix_sdk_ui::timeline::AttachmentConfig`: reply is `in_reply_to` only. Use it on the timeline path.

```rust
pub enum AttachmentInfo {                                     // attachment.rs:84
    Image(BaseImageInfo), Video(BaseVideoInfo), Audio(BaseAudioInfo), File(BaseFileInfo), Voice(BaseAudioInfo),
}
```
3.7 — `Image` for images; the other variants belong to the other 3.7 kinds.

```rust
pub struct BaseImageInfo {                                    // attachment.rs:34 (derives Clone, Debug, Default)
    pub height: Option<UInt>,
    pub width: Option<UInt>,
    pub size: Option<UInt>,
    pub blurhash: Option<String>,
    pub is_animated: Option<bool>,
}
```
3.7 — dimensions and blurhash go here. The SDK does not compute blurhash: compute it in core with the `blurhash` crate (declared in `crates/core/Cargo.toml`), decoding with `image`.

```rust
pub struct Thumbnail {                                        // attachment.rs:154
    pub data: Vec<u8>,
    pub content_type: mime::Mime,
    pub height: UInt,
    pub width: UInt,
    pub size: UInt,                                           // byte length of `data`
}
```
3.7 — thumbnail we produce (resize with `image`). `into_parts()` (attachment.rs:169) hands it to the SDK, which uploads it.

## Timeline send path (3.7, UI path)

```rust
pub fn send_attachment(&self, source: impl Into<AttachmentSource>, mime_type: Mime, config: AttachmentConfig) -> SendAttachment<'_>   // Timeline, matrix-sdk-ui-0.19.1/src/timeline/mod.rs:691
```
3.7 — UI entry point; `source` takes bytes or a path (`From<P: Into<PathBuf>>` exists).

```rust
pub enum AttachmentSource {                                   // matrix-sdk-ui-0.19.1/src/timeline/mod.rs:1059
    Data { bytes: Vec<u8>, filename: String },
    File(PathBuf),
}
```
3.7 — `Data` for in-memory bytes, `File` for a path.

```rust
pub struct SendAttachment<'a> { /* private */ }               // matrix-sdk-ui-0.19.1/src/timeline/futures.rs:12
pub fn use_send_queue(self) -> Self                           // same file — EXPERIMENTAL
pub fn subscribe_to_send_progress(&self) -> eyeball::Subscriber<TransmissionProgress>   // same file
```
3.7 — the progress hook on the timeline path (no observable to pass in). `use_send_queue` is enabled per D30 (docs/decisions.md). `.await` = `Result<(), Error>`.

## Cancel (3.7)

No cancel method on `SendAttachment` (both crates), `SendMediaUploadRequest` or `Media` (grepped 0.19.1). Cancel = drop the future (or abort the task that awaits it).

## Pitfalls

- **Encrypted vs plain.** `MediaSource::Encrypted` carries the key: `get_media_content` and `get_thumbnail` download and decrypt it (media.rs ~823–850, `e2e-encryption` feature, on by default in matrix-sdk). `Plain` is returned as-is. Never log or persist the `EncryptedFile`.
- **Local echo URIs.** `mxc://send-queue.localhost/<txn>` is read from the SDK store with `MediaFormat::File` whatever format was asked (media.rs ~430). Only relevant with the send queue.
- **SDK media cache vs ours.** `use_cache: true` writes into the SDK media store, bounded only by `MediaRetentionPolicy::max_cache_size`. Our LRU (3.6) is separate: using both stores the same bytes twice. Decide per call and record it in the MR notes. `get_media_file` adds a temp copy on top of either cache.
- **Thumbnail sizes and methods.** `new(w, h)` = `Scale`; `with_method(Method::Crop, w, h)` = exact box. `width`/`height` are requests, not guarantees. The SDK does not resize our upload thumbnails: pass the real `width`/`height`/`size`.
- **Video thumbnails.** The SDK does not extract video frames: "no thumbnail" = `thumbnail: None`.
- **Size limit.** Read `load_or_fetch_max_upload_size()` (cached per `Client`). The check is in `SendMediaUploadRequest::into_future`, so every path awaiting `Media::upload` (including `Room::send_attachment`) is covered.
- **What we send now (F45a).** `timeline/attachment.rs` refuses a file over the limit up front (`TimelineError::FileTooLarge`). For an `image/*` upload (not SVG, at most 20 MiB) it decodes on a blocking task: width, height, a blurhash (4×3 from a 32×32 preview) and, when wider than 800 or taller than 600, a thumbnail fitted in 800×600 (PNG with alpha, JPEG q80 otherwise), kept only when smaller than the original. Video, audio and files: no thumbnail.
- **Mime types.** The SDK sends `content_type.essence_str()` (media.rs ~225).
- **Errors.** Everything is `matrix_sdk::Error`; media cases are `Error::Media(MediaError::...)`. Map them to `thiserror` variants in `core`.

## Not in matrix-sdk 0.19.1

- `Media::get_media_config` — NOT FOUND. Use `Client::load_or_fetch_max_upload_size()` (client/mod.rs:3690).
- `Client::get_media_preview_config` — NOT FOUND. The only `media_preview_config` API is the user setting in account data, `Account::get_media_preview_config_event_content(&self) -> Result<Option<MediaPreviewConfigEventContent>>` (account.rs:1369). It is not the server upload limit: do not use it for 3.7.

## Test support

Behind `#[cfg(any(test, feature = "testing"))]` (matrix-sdk lib.rs:108). Methods on `MatrixMockServer` (test_utils/mocks/mod.rs:160; `impl` blocks at lines 185 and 338):

```rust
pub fn mock_upload(&self) -> MockEndpoint<'_, UploadEndpoint>                    // mocks/mod.rs:628 (POST /_matrix/media/v3/upload)
pub fn mock_media_allocated_upload(&self, server_name: &str, media_id: &str) -> MockEndpoint<'_, MediaAllocatedUploadEndpoint>   // :1526
pub fn mock_authenticated_media_config(&self) -> MockEndpoint<'_, AuthenticatedMediaConfigEndpoint>   // :1462 (GET /_matrix/client/v1/media/config)
pub fn mock_media_config(&self) -> MockEndpoint<'_, MediaConfigEndpoint>        // :1471 (GET /_matrix/media/v3/config)
pub fn mock_media_download(&self) -> MockEndpoint<'_, MediaDownloadEndpoint>    // :1538
pub fn mock_media_thumbnail(&self, resize_method: Method, width: u16, height: u16, animated: bool) -> MockEndpoint<'_, MediaThumbnailEndpoint>   // :1545
pub fn mock_media_preview(&self) -> MockEndpoint<'_, MediaPreviewEndpoint>      // :1571
```
Gotcha: `MediaConfigEndpoint::ok(max_upload_size: UInt)` (mocks/mod.rs:4436) and `AuthenticatedMediaConfigEndpoint::ok(max_upload_size: UInt)` (:4417) set the limit. `load_or_fetch_max_upload_size` caches it per client: one test client = one value.
