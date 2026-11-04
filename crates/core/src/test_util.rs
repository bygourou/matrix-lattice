//! Helpers for tests: in-memory fakes of the [`ports`](crate::ports) traits.
//! Never used in production code.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use crate::ports::{CoreConfig, PortError, SecretStore, UrlOpener};

/// In-memory [`SecretStore`] for tests; never touches a real keyring.
#[derive(Debug, Default)]
pub struct MemorySecrets(Mutex<HashMap<String, String>>);

impl SecretStore for MemorySecrets {
    fn get(&self, key: &str) -> Result<Option<String>, PortError> {
        let map = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(map.get(key).cloned())
    }

    fn set(&self, key: &str, value: &str) -> Result<(), PortError> {
        let mut map = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        map.insert(key.to_owned(), value.to_owned());
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<(), PortError> {
        let mut map = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        map.remove(key);
        Ok(())
    }
}

/// [`UrlOpener`] that records the URLs instead of opening them.
#[derive(Debug, Default)]
pub struct RecordingOpener(Mutex<Vec<url::Url>>);

impl RecordingOpener {
    /// Returns every URL opened so far, in order.
    pub fn opened(&self) -> Vec<url::Url> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl UrlOpener for RecordingOpener {
    fn open(&self, url: &url::Url) -> Result<(), PortError> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(url.clone());
        Ok(())
    }
}

/// Builds a [`CoreConfig`] under `dir` (`dir/data`, `dir/cache`) with fresh fakes.
pub fn test_config(dir: &Path) -> CoreConfig {
    CoreConfig {
        data_dir: dir.join("data"),
        cache_dir: dir.join("cache"),
        secrets: Arc::new(MemorySecrets::default()),
        url_opener: Arc::new(RecordingOpener::default()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_secrets_set_get_delete() {
        let secrets = MemorySecrets::default();
        assert_eq!(secrets.get("user/key").unwrap(), None);
        secrets.set("user/key", "value").unwrap();
        assert_eq!(secrets.get("user/key").unwrap().as_deref(), Some("value"));
        secrets.delete("user/key").unwrap();
        assert_eq!(secrets.get("user/key").unwrap(), None);
        assert!(secrets.delete("user/key").is_ok());
    }

    #[test]
    fn recording_opener_records_urls() {
        let opener = RecordingOpener::default();
        let first = url::Url::parse("https://example.org/a").unwrap();
        let second = url::Url::parse("https://example.org/b").unwrap();
        opener.open(&first).unwrap();
        opener.open(&second).unwrap();
        assert_eq!(opener.opened(), vec![first, second]);
    }

    #[test]
    fn test_config_uses_subdirs() {
        let dir = Path::new("lattice-test-root");
        let config = test_config(dir);
        assert_eq!(config.data_dir, dir.join("data"));
        assert_eq!(config.cache_dir, dir.join("cache"));
    }
}
