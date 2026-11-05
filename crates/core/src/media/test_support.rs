//! Fixtures shared by the media tests: a mock media server, encrypted sources, and inspection
//! of the cache and of the answers.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_base::crypto::AttachmentEncryptor;
use serde_json::json;
use tokio::sync::broadcast;
use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, ResponseTemplate};

use crate::api::media::MediaRef;
use crate::api::{Area, Event, MediaEvt, MxcUri, RequestId};
use crate::ctx::CoreCtx;
use crate::test_util::{self, await_event};

/// The content the mock server serves for a plain download.
pub(super) const BYTES: &[u8] = b"\x89PNG fake image bytes";

/// A plain `MediaRef` for `mxc://example.org/<id>`.
pub(super) fn plain_ref(id: &str) -> MediaRef {
    MediaRef {
        uri: format!("mxc://example.org/{id}").into(),
        source_json: json!({ "url": format!("mxc://example.org/{id}") }).to_string(),
    }
}

/// Mounts the download and thumbnail endpoints, serving `BYTES`.
pub(super) async fn mount_download(server: &MatrixMockServer) {
    mount_body(server, BYTES.to_vec()).await;
}

/// Mounts the authenticated and legacy download and thumbnail endpoints, serving `body`.
pub(super) async fn mount_body(server: &MatrixMockServer, body: Vec<u8>) {
    Mock::given(method("GET"))
        .and(path_regex(
            r"^/_matrix/(client/v1|media/v3)/(media/)?(download|thumbnail)/",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_raw(body, "application/octet-stream"))
        .mount(server.server())
        .await;
}

/// An encrypted `MediaRef` for `uri` that hides `plain`, and the ciphertext the server holds.
pub(super) fn encrypted_ref(uri: &str, plain: &[u8]) -> (MediaRef, Vec<u8>) {
    let mut reader = std::io::Cursor::new(plain.to_vec());
    let mut encryptor = AttachmentEncryptor::new(&mut reader);
    let mut ciphertext = Vec::new();
    encryptor.read_to_end(&mut ciphertext).unwrap();
    let info = encryptor.finish();
    // The `file` of an encrypted source: the key material, plus the URL of the ciphertext.
    let mut file = serde_json::to_value(&info).unwrap();
    file["url"] = json!(uri);
    let source = MediaRef {
        uri: MxcUri::from(uri),
        source_json: json!({ "file": file }).to_string(),
    };
    (source, ciphertext)
}

/// Download and thumbnail requests the mock server received, as (path, query).
pub(super) async fn media_requests(server: &MatrixMockServer) -> Vec<(String, String)> {
    server
        .server()
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|req| {
            let path = req.url.path();
            path.contains("/download/") || path.contains("/thumbnail/")
        })
        .map(|req| {
            (
                req.url.path().to_owned(),
                req.url.query().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

/// A context with a logged-in client on `server` and a cache under `dir`.
pub(super) async fn ctx_with_client(
    server: &MatrixMockServer,
    dir: &Path,
) -> (CoreCtx, broadcast::Receiver<Event>) {
    let (tx, rx) = broadcast::channel(64);
    let ctx = CoreCtx::new(test_util::test_config(dir), tx);
    ctx.set_client(Some(server.client_builder().build().await));
    (ctx, rx)
}

/// Every file under `dir`, recursively. A missing directory has none.
pub(super) fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(current) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files
}

/// The answer to `request` (fetched, saved, or an error for it). None on timeout.
pub(super) async fn await_answer(
    rx: &mut broadcast::Receiver<Event>,
    request: RequestId,
) -> Option<Event> {
    await_event(rx, Duration::from_secs(5), move |evt| {
        matches!(
            evt,
            Event::Media(
                MediaEvt::Fetched { request: got, .. }
                | MediaEvt::FetchedBytes { request: got, .. }
                | MediaEvt::Saved { request: got, .. }
            ) | Event::Error {
                area: Area::Media,
                request: Some(got),
                ..
            } if *got == request
        )
    })
    .await
}

/// The cache path of a `Fetched` answer; panics on any other answer.
pub(super) fn fetched_path(evt: Option<Event>) -> PathBuf {
    let Some(Event::Media(MediaEvt::Fetched { path, .. })) = evt else {
        panic!("not a Fetched event: {evt:?}");
    };
    path
}

/// The bytes of a `FetchedBytes` answer; panics on any other answer.
pub(super) fn fetched_bytes(evt: Option<Event>) -> Vec<u8> {
    let Some(Event::Media(MediaEvt::FetchedBytes { bytes, .. })) = evt else {
        panic!("not a FetchedBytes event: {evt:?}");
    };
    bytes
}
