//! Room key export and import (4.9): encrypted key file with a passphrase.

use std::path::PathBuf;

use matrix_sdk::Client;
use matrix_sdk::encryption::{KeyExportError, RoomKeyImportError};

use crate::api::crypto::{CryptoEvt, SecretString};
use crate::api::{Area, ErrorKind, Event, RequestId};
use crate::ctx::CoreCtx;

use super::CryptoError;

/// Handles `CryptoCmd::ExportRoomKeys`: writes every room key of this device to `path`.
///
/// An existing file at `path` is overwritten without asking: the UI must confirm the overwrite
/// before it sends the command.
pub(super) async fn export(
    request: RequestId,
    path: String,
    passphrase: SecretString,
    ctx: &CoreCtx,
) {
    let Some(client) = client_or_report(request, ctx) else {
        return;
    };
    let outcome = client
        .encryption()
        .export_room_keys(PathBuf::from(path), passphrase.expose(), |_| true)
        .await;
    match outcome {
        Ok(()) => ctx.emit(Event::Crypto(CryptoEvt::RoomKeysExported { request })),
        Err(err) => {
            tracing::warn!(error = %err, "room key export failed");
            ctx.error(Area::Crypto, Some(request), export_error_kind(err));
        }
    }
}

/// Handles `CryptoCmd::ImportRoomKeys`: reads the key file at `path` and stores its keys.
pub(super) async fn import(
    request: RequestId,
    path: String,
    passphrase: SecretString,
    ctx: &CoreCtx,
) {
    let Some(client) = client_or_report(request, ctx) else {
        return;
    };
    let outcome = client
        .encryption()
        .import_room_keys(PathBuf::from(path), passphrase.expose())
        .await;
    match outcome {
        Ok(result) => ctx.emit(Event::Crypto(CryptoEvt::RoomKeysImported {
            request,
            imported: saturating_u64(result.imported_count),
            total: saturating_u64(result.total_count),
        })),
        Err(err) => {
            tracing::warn!(error = %err, "room key import failed");
            ctx.error(Area::Crypto, Some(request), import_error_kind(&err));
        }
    }
}

/// The logged-in client, or an error event for `request` when there is none.
fn client_or_report(request: RequestId, ctx: &CoreCtx) -> Option<Client> {
    let client = ctx.client();
    if client.is_none() {
        ctx.error(Area::Crypto, Some(request), CryptoError::NoClient.kind());
    }
    client
}

/// The category the UI shows for a failed import. A wrong passphrase or a corrupt file is a
/// `Crypto` failure; a missing file is `NotFound`. The message of other IO errors carries no
/// passphrase.
///
/// The SDK reads the file inside its decrypt step, so a read error arrives as
/// `Export(KeyExportError::Io)`, not as `Io`: both are mapped the same way.
fn import_error_kind(err: &RoomKeyImportError) -> ErrorKind {
    match err {
        RoomKeyImportError::Io(io) | RoomKeyImportError::Export(KeyExportError::Io(io)) => {
            io_error_kind(io)
        }
        RoomKeyImportError::Export(_)
        | RoomKeyImportError::SerdeJson(_)
        | RoomKeyImportError::StoreClosed
        | RoomKeyImportError::CryptoStore(_) => ErrorKind::Crypto,
    }
}

/// The category the UI shows for a failed export. The SDK writes the file itself, so a write
/// failure (missing directory, permission denied) arrives as `matrix_sdk::Error::Io` and is
/// mapped like an import read error; anything else goes through `CryptoError`.
fn export_error_kind(err: matrix_sdk::Error) -> ErrorKind {
    if let matrix_sdk::Error::Io(io) = &err {
        return io_error_kind(io);
    }
    CryptoError::from(err).kind()
}

/// `NotFound` for a missing file, otherwise the IO message (it names no path or passphrase).
fn io_error_kind(err: &std::io::Error) -> ErrorKind {
    match err.kind() {
        std::io::ErrorKind::NotFound => ErrorKind::NotFound,
        _ => ErrorKind::Other(err.to_string()),
    }
}

/// A key count as the contract's `u64`; a count that does not fit is clamped.
fn saturating_u64(count: usize) -> u64 {
    u64::try_from(count).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use super::*;
    use crate::Core;
    use crate::api::{Command, CryptoCmd};
    use crate::test_util::{self, await_event};

    use super::super::test_support::{AccountData, ctx_with_client, drain, logged_in};

    fn path_in(dir: &Path, name: &str) -> String {
        dir.join(name).to_string_lossy().into_owned()
    }

    #[test]
    fn import_error_kind_table() {
        let json_error = serde_json::from_str::<u8>("x").err().unwrap();
        let cases = [
            (
                RoomKeyImportError::Export(matrix_sdk::encryption::KeyExportError::InvalidMac),
                ErrorKind::Crypto,
            ),
            (RoomKeyImportError::StoreClosed, ErrorKind::Crypto),
            (RoomKeyImportError::SerdeJson(json_error), ErrorKind::Crypto),
            (
                RoomKeyImportError::Io(std::io::Error::from(std::io::ErrorKind::NotFound)),
                ErrorKind::NotFound,
            ),
            (
                RoomKeyImportError::Export(KeyExportError::Io(std::io::Error::from(
                    std::io::ErrorKind::NotFound,
                ))),
                ErrorKind::NotFound,
            ),
            (
                RoomKeyImportError::Export(KeyExportError::Io(std::io::Error::from(
                    std::io::ErrorKind::PermissionDenied,
                ))),
                ErrorKind::Other(
                    std::io::Error::from(std::io::ErrorKind::PermissionDenied).to_string(),
                ),
            ),
            (
                RoomKeyImportError::Io(std::io::Error::from(std::io::ErrorKind::PermissionDenied)),
                ErrorKind::Other(
                    std::io::Error::from(std::io::ErrorKind::PermissionDenied).to_string(),
                ),
            ),
        ];

        for (err, expected) in cases {
            assert_eq!(import_error_kind(&err), expected, "{err}");
        }
    }

    #[test]
    fn saturating_u64_keeps_small_counts() {
        assert_eq!(saturating_u64(0), 0);
        assert_eq!(saturating_u64(42), 42);
    }

    #[tokio::test]
    async fn export_fails_without_client() {
        let dir = tempfile::tempdir().unwrap();
        let handle = Core::start(test_util::test_config(dir.path()));
        let mut rx = handle.subscribe();
        let request = RequestId::next();

        handle
            .send(Command::Crypto(CryptoCmd::ExportRoomKeys {
                request,
                path: path_in(dir.path(), "keys.txt"),
                passphrase: SecretString::from("pw"),
            }))
            .unwrap();
        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Error { area: Area::Crypto, request: Some(got), .. } if *got == request)
        })
        .await;

        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Crypto,
                request: Some(request),
                kind: ErrorKind::Auth,
            })
        );
    }

    #[tokio::test]
    async fn import_fails_without_client() {
        let dir = tempfile::tempdir().unwrap();
        let handle = Core::start(test_util::test_config(dir.path()));
        let mut rx = handle.subscribe();
        let request = RequestId::next();

        handle
            .send(Command::Crypto(CryptoCmd::ImportRoomKeys {
                request,
                path: path_in(dir.path(), "keys.txt"),
                passphrase: SecretString::from("pw"),
            }))
            .unwrap();
        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Error { area: Area::Crypto, request: Some(got), .. } if *got == request)
        })
        .await;

        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Crypto,
                request: Some(request),
                kind: ErrorKind::Auth,
            })
        );
    }

    #[tokio::test]
    async fn export_then_import_of_an_empty_store_reports_zero() {
        let dir = tempfile::tempdir().unwrap();
        let file = path_in(dir.path(), "keys.txt");
        let (_server, client, _data) = logged_in(AccountData::default()).await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
        let export_request = RequestId::next();

        export(export_request, file.clone(), SecretString::from("pw"), &ctx).await;

        assert_eq!(
            drain(&mut rx),
            vec![Event::Crypto(CryptoEvt::RoomKeysExported {
                request: export_request,
            })]
        );
        assert!(Path::new(&file).exists(), "no key file written");

        let (_other_server, other, _other_data) = logged_in(AccountData::default()).await;
        let (other_ctx, mut other_rx) = ctx_with_client(dir.path(), Some(other));
        let import_request = RequestId::next();

        import(import_request, file, SecretString::from("pw"), &other_ctx).await;

        // The first device holds no room keys, so the file is empty and nothing is moved.
        // Key transfer between two devices is covered by the W9 two-client e2e suite.
        assert_eq!(
            drain(&mut other_rx),
            vec![Event::Crypto(CryptoEvt::RoomKeysImported {
                request: import_request,
                imported: 0,
                total: 0,
            })]
        );
    }

    #[tokio::test]
    async fn import_with_wrong_passphrase_fails_with_crypto() {
        let dir = tempfile::tempdir().unwrap();
        let file = path_in(dir.path(), "keys.txt");
        let (_server, client, _data) = logged_in(AccountData::default()).await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
        export(
            RequestId::next(),
            file.clone(),
            SecretString::from("right"),
            &ctx,
        )
        .await;
        drain(&mut rx);
        let request = RequestId::next();

        import(request, file, SecretString::from("wrong"), &ctx).await;

        assert_eq!(
            drain(&mut rx),
            vec![Event::Error {
                area: Area::Crypto,
                request: Some(request),
                kind: ErrorKind::Crypto,
            }]
        );
    }

    #[tokio::test]
    async fn export_into_missing_directory_fails_with_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client, _data) = logged_in(AccountData::default()).await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
        let request = RequestId::next();

        export(
            request,
            path_in(dir.path(), "no-such-dir/keys.txt"),
            SecretString::from("pw"),
            &ctx,
        )
        .await;

        assert_eq!(
            drain(&mut rx),
            vec![Event::Error {
                area: Area::Crypto,
                request: Some(request),
                kind: ErrorKind::NotFound,
            }]
        );
    }

    #[tokio::test]
    async fn export_overwrites_an_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = path_in(dir.path(), "keys.txt");
        std::fs::write(&file, "old contents").unwrap();
        let (_server, client, _data) = logged_in(AccountData::default()).await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
        let request = RequestId::next();

        export(request, file.clone(), SecretString::from("pw"), &ctx).await;

        assert_eq!(
            drain(&mut rx),
            vec![Event::Crypto(CryptoEvt::RoomKeysExported { request })]
        );
        let written = std::fs::read_to_string(&file).unwrap();
        assert_ne!(written, "old contents", "the file was not overwritten");
        assert!(!written.is_empty(), "the overwritten file is empty");
    }

    #[tokio::test]
    async fn import_missing_file_fails_with_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client, _data) = logged_in(AccountData::default()).await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
        let request = RequestId::next();

        import(
            request,
            path_in(dir.path(), "missing.txt"),
            SecretString::from("pw"),
            &ctx,
        )
        .await;

        assert_eq!(
            drain(&mut rx),
            vec![Event::Error {
                area: Area::Crypto,
                request: Some(request),
                kind: ErrorKind::NotFound,
            }]
        );
    }
}
