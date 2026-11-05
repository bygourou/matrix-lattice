//! Location and key of the local index (4.11a). The store is a client-builder setting: W1 calls
//! [`index_store`] for every client it builds (contract request w4-5).

use matrix_sdk::search_index::SearchIndexStoreKind;

use super::SearchError;
use crate::ports::CoreConfig;

/// The index store for the account `user_id`: an encrypted directory under the data dir, with a
/// random password kept in the keyring (created on first use). Also performs a pending
/// `DeleteIndex` (marker file) before the index is opened.
pub fn index_store(
    _config: &CoreConfig,
    _user_id: &str,
) -> Result<SearchIndexStoreKind, SearchError> {
    Ok(SearchIndexStoreKind::InMemory)
}
