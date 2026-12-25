//! The settings of a mod, kept as JSON under one key of the `settings` table: no migration, and a
//! new field only needs a default.

use std::marker::PhantomData;

use serde::Serialize;
use serde::de::DeserializeOwned;

use super::*;

/// Where a mod keeps its settings `T`: a `const` of its file.
///
/// ```ignore
/// const SETTINGS: ModSettings<TranslateSettings> = ModSettings::new("mod.translate.settings");
/// let settings = SETTINGS.read(store)?;
/// SETTINGS.write(store, &settings)?;
/// ```
///
/// Give `T` a `Default` and `#[serde(default)]`, so a store written before a field was added still
/// reads. No secret goes there: keys and tokens are in the keyring (`http::store_key`).
pub(in crate::extras) struct ModSettings<T> {
    key: &'static str,
    value: PhantomData<fn() -> T>,
}

impl<T: Serialize + DeserializeOwned + Default> ModSettings<T> {
    /// The settings kept under `key`, `mod.<mod>.<what>`. The key never changes once shipped.
    pub(in crate::extras) const fn new(key: &'static str) -> Self {
        Self {
            key,
            value: PhantomData,
        }
    }

    /// The stored settings. The defaults when none were stored or when they cannot be read.
    pub(in crate::extras) fn read(&self, store: &ExtrasStore) -> Result<T, ExtrasError> {
        let Some(json) = store.with_conn(|conn| setting_on(conn, self.key))? else {
            return Ok(T::default());
        };
        Ok(serde_json::from_str(&json).unwrap_or_else(|err| {
            // The category only: the error text can quote the value.
            tracing::warn!(key = self.key, category = ?err.classify(), "mod settings unreadable");
            T::default()
        }))
    }

    /// Stores the settings.
    pub(in crate::extras) fn write(
        &self,
        store: &ExtrasStore,
        value: &T,
    ) -> Result<(), ExtrasError> {
        store.set_setting(self.key, &serde_json::to_string(value)?)
    }
}
