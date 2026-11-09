//! Location and key of the local index (4.11a). The store is a client-builder setting: W1 calls
//! [`index_store`] for every client it builds (contract request w4-5).

use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use matrix_sdk::ruma::TransactionId;
use matrix_sdk::search_index::SearchIndexStoreKind;

use super::SearchError;
use crate::ports::{CoreConfig, PortError};

/// Directory under the data dir holding one index directory per account.
const SEARCH_DIR: &str = "search";
/// Directory holding the marker files that ask for an index to be deleted before it is opened.
/// A user id never encodes to a name starting with `.` ([`encode_user_id`] escapes it), so this
/// name cannot be a user's index directory.
const PENDING_DIR: &str = ".delete-pending";
/// Keyring key prefix of the index password (`search-index:<user id>`).
const PASSWORD_KEY_PREFIX: &str = "search-index:";

/// The index store for the account `user_id`: an encrypted directory under the data dir, with a
/// random password kept in the keyring (created on first use). Also performs a pending
/// `DeleteIndex` (marker file) before the index is opened.
pub fn index_store(
    config: &CoreConfig,
    user_id: &str,
) -> Result<SearchIndexStoreKind, SearchError> {
    let dir = index_dir(config, user_id);
    if pending_marker(config, user_id).try_exists()? {
        remove_if_exists(&dir)?;
        config
            .secrets
            .delete(&password_key(user_id))
            .map_err(keyring_error)?;
        // The marker goes last: if the process stops earlier, the deletion is done again.
        remove_if_exists(&pending_marker(config, user_id))?;
    }
    fs::create_dir_all(&dir)?;
    let password = password(config, user_id)?;
    Ok(SearchIndexStoreKind::EncryptedDirectory(dir, password))
}

/// The directory holding the per-room indexes of `user_id` (`<data>/search/<encoded user>`).
/// Used by `manage.rs` to measure the index; not created here.
pub(super) fn index_dir(config: &CoreConfig, user_id: &str) -> PathBuf {
    search_root(config).join(encode_user_id(user_id))
}

/// Asks for the index of `user_id` to be deleted before it is next opened (marker file in
/// `<data>/search/.delete-pending/`; [`index_store`] honours it). Used by `DeleteIndex`.
pub(super) fn mark_for_deletion(config: &CoreConfig, user_id: &str) -> Result<(), SearchError> {
    fs::create_dir_all(pending_dir(config))?;
    fs::write(pending_marker(config, user_id), b"")?;
    Ok(())
}

fn search_root(config: &CoreConfig) -> PathBuf {
    config.data_dir.join(SEARCH_DIR)
}

fn pending_dir(config: &CoreConfig) -> PathBuf {
    search_root(config).join(PENDING_DIR)
}

fn pending_marker(config: &CoreConfig, user_id: &str) -> PathBuf {
    pending_dir(config).join(encode_user_id(user_id))
}

/// One path component for `user_id`: every byte outside `[A-Za-z0-9._-]` becomes `%XX`, so no
/// separator survives. A leading `.` is escaped too, so the name is never `.` or `..`. An empty
/// id gives `%`, which no other id can produce (a real `%` is always `%25`). The mapping is
/// injective: two ids never share a directory.
fn encode_user_id(user_id: &str) -> String {
    if user_id.is_empty() {
        return "%".to_owned();
    }
    let mut name = String::with_capacity(user_id.len());
    for (index, byte) in user_id.bytes().enumerate() {
        let kept = matches!(byte, b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-')
            || (byte == b'.' && index > 0);
        if kept {
            name.push(char::from(byte));
        } else {
            let _ = write!(name, "%{byte:02X}");
        }
    }
    name
}

fn password_key(user_id: &str) -> String {
    format!("{PASSWORD_KEY_PREFIX}{user_id}")
}

/// The stored password of `user_id`, or a new one stored in the keyring when there is none.
fn password(config: &CoreConfig, user_id: &str) -> Result<String, SearchError> {
    let key = password_key(user_id);
    let existing = config.secrets.get(&key).map_err(keyring_error)?;
    if let Some(existing) = existing.filter(|value| !value.is_empty()) {
        return Ok(existing);
    }
    let fresh = new_password();
    config.secrets.set(&key, &fresh).map_err(keyring_error)?;
    Ok(fresh)
}

/// 64 random characters: two `TransactionId::new()` strings. Each is a UUIDv4 (ruma-common,
/// `rand` feature), drawn from the OS CSPRNG through `getrandom` (or `rand`, also CSPRNG-based).
fn new_password() -> String {
    format!(
        "{}{}",
        TransactionId::new().as_str(),
        TransactionId::new().as_str()
    )
}

fn keyring_error(err: PortError) -> SearchError {
    SearchError::IndexUnreadable(err.to_string())
}

/// Removes a file or a directory tree; a missing path is not an error.
fn remove_if_exists(path: &Path) -> io::Result<()> {
    let result = if path.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    match result {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::ports::SecretStore;
    use crate::test_util::test_config;

    const ALICE: &str = "@alice:example.org";
    const BOB: &str = "@bob:example.org";

    /// A keyring that fails every call.
    #[derive(Debug)]
    struct BrokenKeyring;

    impl SecretStore for BrokenKeyring {
        fn get(&self, _key: &str) -> Result<Option<String>, PortError> {
            Err(PortError::Unavailable("no keyring".into()))
        }

        fn set(&self, _key: &str, _value: &str) -> Result<(), PortError> {
            Err(PortError::Unavailable("no keyring".into()))
        }

        fn delete(&self, _key: &str) -> Result<(), PortError> {
            Err(PortError::Unavailable("no keyring".into()))
        }
    }

    /// Directory and password of an encrypted store.
    fn encrypted(kind: SearchIndexStoreKind) -> (PathBuf, String) {
        match kind {
            SearchIndexStoreKind::EncryptedDirectory(dir, password) => (dir, password),
            _ => panic!("expected an encrypted directory store"),
        }
    }

    #[test]
    fn password_is_reused_on_second_call() {
        let dir = tempfile::tempdir().unwrap();
        let config = test_config(dir.path());

        let (first_dir, first) = encrypted(index_store(&config, ALICE).unwrap());
        let (second_dir, second) = encrypted(index_store(&config, ALICE).unwrap());

        assert_eq!(first_dir, second_dir);
        assert_eq!(first, second);
        assert_eq!(first.len(), 64);
        assert!(first_dir.is_dir());
    }

    #[test]
    fn different_users_get_different_dirs_and_passwords() {
        let dir = tempfile::tempdir().unwrap();
        let config = test_config(dir.path());

        let (alice_dir, alice) = encrypted(index_store(&config, ALICE).unwrap());
        let (bob_dir, bob) = encrypted(index_store(&config, BOB).unwrap());

        assert_ne!(alice_dir, bob_dir);
        assert_ne!(alice, bob);
    }

    #[test]
    fn hostile_user_id_stays_one_path_component() {
        let dir = tempfile::tempdir().unwrap();
        let config = test_config(dir.path());

        let index = index_dir(&config, "@a/../b:x");

        assert_eq!(index.parent(), Some(search_root(&config).as_path()));
        assert_eq!(
            index.file_name().and_then(|name| name.to_str()),
            Some("%40a%2F..%2Fb%3Ax")
        );
    }

    #[test]
    fn encoding_never_yields_dot_names_and_keeps_ids_apart() {
        assert_eq!(encode_user_id("."), "%2E");
        assert_eq!(encode_user_id(".."), "%2E.");
        assert_eq!(encode_user_id(""), "%");
        assert_eq!(encode_user_id("%"), "%25");
        assert_eq!(encode_user_id("a.b-c_d"), "a.b-c_d");
        assert_ne!(encode_user_id("%2F"), encode_user_id("/"));
    }

    #[test]
    fn pending_deletion_removes_index_and_rotates_password() {
        let dir = tempfile::tempdir().unwrap();
        let config = test_config(dir.path());
        let (index, old) = encrypted(index_store(&config, ALICE).unwrap());
        fs::write(index.join("stale"), b"old index").unwrap();

        mark_for_deletion(&config, ALICE).unwrap();
        let (new_index, new) = encrypted(index_store(&config, ALICE).unwrap());

        assert_eq!(new_index, index);
        assert!(!index.join("stale").exists(), "old index files survived");
        assert!(!pending_marker(&config, ALICE).exists(), "marker survived");
        assert_ne!(new, old, "password was not rotated");
    }

    #[test]
    fn mark_for_deletion_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let config = test_config(dir.path());

        mark_for_deletion(&config, ALICE).unwrap();
        mark_for_deletion(&config, ALICE).unwrap();

        assert!(pending_marker(&config, ALICE).is_file());
    }

    #[test]
    fn pending_marker_does_not_collide_with_a_user_id_ending_in_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let config = test_config(dir.path());
        let suffixed = format!("{ALICE}{PENDING_DIR}");
        let (index, _) = encrypted(index_store(&config, &suffixed).unwrap());
        fs::write(index.join("keep"), b"index of another user").unwrap();

        mark_for_deletion(&config, ALICE).unwrap();
        let (again, _) = encrypted(index_store(&config, &suffixed).unwrap());

        assert_eq!(
            pending_marker(&config, ALICE).parent(),
            Some(pending_dir(&config).as_path())
        );
        assert_ne!(
            pending_marker(&config, ALICE),
            index_dir(&config, &suffixed)
        );
        assert_eq!(again, index);
        assert!(
            index.join("keep").is_file(),
            "marker deleted another user's index"
        );
    }

    #[test]
    fn keyring_failure_maps_to_unreadable_index() {
        let dir = tempfile::tempdir().unwrap();
        let config = CoreConfig {
            secrets: Arc::new(BrokenKeyring),
            ..test_config(dir.path())
        };

        let result = index_store(&config, ALICE);

        assert!(
            matches!(result, Err(SearchError::IndexUnreadable(_))),
            "keyring failure was not mapped: {:?}",
            result.err()
        );
    }
}
